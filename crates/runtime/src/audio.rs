// SPDX-License-Identifier: GPL-3.0-only
//! Sound between Ubuntu and the phone.
//!
//! PulseAudio inside Ubuntu writes what it plays into one named pipe and reads the microphone from
//! another. Here is the other end. The phone's loudspeaker and microphone are open only while a
//! program really uses them.
use crate::platform::Platform;
use droiddesk_core::{AppPaths, Error, IoContext, Result};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::fs::{FileType, Mode, OFlags, CWD};
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 16 bit, little-endian, two channels.
pub const RATE: u32 = 48_000;
const BYTES_PER_SECOND: usize = RATE as usize * 4;
/// Sound that waits in a pipe, about 85 ms. The default of 64 KB would be heard as an echo.
const PIPE: usize = 16 * 1024;
/// 10 ms.
const CHUNK: usize = BYTES_PER_SECOND / 100;
/// After this time without sound the device is closed.
const IDLE: Duration = Duration::from_secs(2);

/// The loudspeaker, open. Dropping it closes it.
pub trait Speaker {
    /// Waits until the device took all of `samples`.
    fn play(&mut self, samples: &[u8]) -> Result<()>;
}

/// The microphone, open. Dropping it closes it.
pub trait Microphone {
    /// Waits for sound and fills `samples`.
    fn record(&mut self, samples: &mut [u8]) -> Result<()>;
}

/// The pipes as PulseAudio names them.
pub const PLAY: &str = "/tmp/pulse/play";
pub const RECORD: &str = "/tmp/pulse/record";

fn outside(paths: &AppPaths, inside: &str) -> PathBuf {
    paths.ubuntu_tmp().join(inside.trim_start_matches("/tmp/"))
}

/// Settings of PulseAudio.
pub fn configuration(microphone: bool) -> String {
    let mut text = format!(
        "load-module module-native-protocol-unix socket=/tmp/pulse/native auth-anonymous=1\n\
         load-module module-pipe-sink sink_name=phone file={PLAY} format=s16le rate={RATE} channels=2 sink_properties=device.description=Phone\n\
         set-default-sink phone\n"
    );
    if microphone {
        text.push_str(&format!(
            "load-module module-pipe-source source_name=microphone file={RECORD} format=s16le rate={RATE} channels=2 source_properties=device.description=Microphone\n\
             set-default-source microphone\n"
        ));
    }
    text + "load-module module-suspend-on-idle timeout=1\n"
}

/// Both directions, until it is dropped.
pub struct Audio {
    stop: Arc<AtomicBool>,
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Audio {
    /// Call it before PulseAudio starts, or while it runs.
    pub fn start(platform: Arc<dyn Platform>, microphone: bool) -> Result<Self> {
        let paths = platform.paths();
        let stop = Arc::new(AtomicBool::new(false));
        let play = pipe(&outside(&paths, PLAY))?;
        let (p, s) = (platform.clone(), stop.clone());
        spawn("audio-play", move || play_all(&play, &s, &|| p.speaker()))?;
        if microphone {
            let (record, s) = (outside(&paths, RECORD), stop.clone());
            spawn("audio-record", move || {
                // PulseAudio's module for this direction insists on creating the pipe itself.
                while !record.exists() && !s.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(500));
                }
                match open_pipe(&record) {
                    Ok(pipe) => record_all(&pipe, &s, &|| platform.microphone()),
                    Err(e) => log::warn!("{e}"),
                }
            })?;
        }
        Ok(Self { stop })
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
        .context(format!("start {name}"))
}

/// Creates a named pipe if there is none, and opens it.
fn pipe(path: &Path) -> Result<OwnedFd> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).context(format!("create {}", dir.display()))?;
    }
    let what = || format!("pipe {}", path.display());
    // One that is there belongs to a session that outlived the app.
    use std::os::unix::fs::FileTypeExt;
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_fifo()) {
        droiddesk_core::fsutil::remove_any(path)?;
        rustix::fs::mknodat(CWD, path, FileType::Fifo, Mode::from_raw_mode(0o600), 0)
            .map_err(|e| Error::io(what(), e.into()))?;
    }
    open_pipe(path)
}

/// Opens it in both directions, so that it stays usable when PulseAudio is started again.
fn open_pipe(path: &Path) -> Result<OwnedFd> {
    let what = || format!("pipe {}", path.display());
    let flags = OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd =
        rustix::fs::open(path, flags, Mode::empty()).map_err(|e| Error::io(what(), e.into()))?;
    if let Err(e) = rustix::pipe::fcntl_setpipe_size(&fd, PIPE) {
        log::warn!("{}: {e}", what());
    }
    Ok(fd)
}

/// Waits at most `limit`.
fn ready(fd: &OwnedFd, what: PollFlags, limit: Duration) -> bool {
    let limit = Timespec {
        tv_sec: limit.as_secs() as i64,
        tv_nsec: i64::from(limit.subsec_nanos()),
    };
    let mut fds = [PollFd::from_borrowed_fd(fd.as_fd(), what)];
    poll(&mut fds, Some(&limit)).is_ok_and(|n| n > 0)
}

fn play_all(pipe: &OwnedFd, stop: &AtomicBool, open: &dyn Fn() -> Result<Box<dyn Speaker>>) {
    let mut speaker: Option<Box<dyn Speaker>> = None;
    let mut heard = Instant::now();
    let mut failed: Option<Instant> = None;
    let mut buffer = [0; PIPE];
    // What is left of a sample that was cut in two.
    let mut rest = 0;
    while !stop.load(Ordering::SeqCst) {
        if !ready(pipe, PollFlags::IN, Duration::from_secs(1)) {
            if speaker.is_some() && heard.elapsed() > IDLE {
                speaker = None;
            }
            continue;
        }
        let Ok(n) = rustix::io::read(pipe, &mut buffer[rest..]) else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        heard = Instant::now();
        let filled = rest + n;
        let whole = filled - filled % 4;
        // Programs wait for their sound to be played. So without a device it still takes its time.
        let silent = |n: usize| {
            std::thread::sleep(Duration::from_secs_f64(n as f64 / BYTES_PER_SECOND as f64));
        };
        if speaker.is_none() && failed.is_none_or(|t| t.elapsed() > IDLE) {
            match open() {
                Ok(s) => (speaker, failed) = (Some(s), None),
                Err(e) => {
                    log::warn!("no sound: {e}");
                    failed = Some(Instant::now());
                }
            }
        }
        match &mut speaker {
            Some(s) => {
                if let Err(e) = s.play(&buffer[..whole]) {
                    // For example a headphone was pulled out. The next round opens it again.
                    log::info!("sound: {e}");
                    speaker = None;
                }
            }
            None => silent(whole),
        }
        buffer.copy_within(whole..filled, 0);
        rest = filled - whole;
    }
}

/// A full pipe means that no program listens. Once it is emptied, one does.
fn record_all(pipe: &OwnedFd, stop: &AtomicBool, open: &dyn Fn() -> Result<Box<dyn Microphone>>) {
    let mut microphone: Option<Box<dyn Microphone>> = None;
    let mut buffer = [0; CHUNK];
    let mut wanted = Instant::now();
    // Silence, which waits in the pipe until a program begins to listen.
    let fill = || while rustix::io::write(pipe, &[0; CHUNK]).is_ok() {};
    fill();
    while !stop.load(Ordering::SeqCst) {
        if microphone.is_none() {
            // `poll` reports a pipe only once a page of it is free.
            if ready(pipe, PollFlags::OUT, Duration::from_secs(1)) {
                match open() {
                    Ok(m) => (microphone, wanted) = (Some(m), Instant::now()),
                    Err(e) => {
                        log::warn!("no microphone: {e}");
                        fill();
                        std::thread::sleep(IDLE);
                    }
                }
            }
            continue;
        }
        if let Some(Err(e)) = microphone.as_mut().map(|m| m.record(&mut buffer)) {
            log::info!("microphone: {e}");
            microphone = None;
            fill();
            continue;
        }
        if rustix::io::write(pipe, &buffer).is_ok() {
            wanted = Instant::now();
        } else if wanted.elapsed() > IDLE {
            microphone = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Takes sound as fast as a real device, and breaks once like a headphone that is pulled out.
    #[derive(Default)]
    struct Device {
        played: Mutex<Vec<u8>>,
        opened: Mutex<Vec<bool>>,
    }
    struct Open(Arc<Device>, usize);
    impl Speaker for Open {
        fn play(&mut self, samples: &[u8]) -> Result<()> {
            assert_eq!(samples.len() % 4, 0, "samples stay whole");
            self.0.played.lock().unwrap().extend_from_slice(samples);
            self.1 += 1;
            Ok(())
        }
    }
    impl Microphone for Open {
        fn record(&mut self, samples: &mut [u8]) -> Result<()> {
            std::thread::sleep(Duration::from_millis(10));
            samples.fill(7);
            Ok(())
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            self.0.opened.lock().unwrap().push(false);
        }
    }
    fn open(d: &Arc<Device>) -> Open {
        d.opened.lock().unwrap().push(true);
        Open(d.clone(), 0)
    }

    #[test]
    fn everything_is_played_in_order_and_the_device_is_closed_afterwards() {
        let dir = tempfile::tempdir().unwrap();
        let fd = pipe(&dir.path().join("a/b")).unwrap();
        let writer = fd.try_clone().unwrap();
        let (device, stop) = (
            Arc::new(Device::default()),
            Arc::new(AtomicBool::new(false)),
        );
        let (d, s) = (device.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            play_all(&fd, &s, &|| Ok(Box::new(open(&d)) as Box<dyn Speaker>));
        });
        let sound: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut rest = &sound[..];
        // Pieces that cut samples in two.
        while !rest.is_empty() {
            match rustix::io::write(&writer, &rest[..rest.len().min(4099)]) {
                Ok(n) => rest = &rest[n..],
                Err(_) => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        assert!(*device.played.lock().unwrap() == sound);
        assert_eq!(*device.opened.lock().unwrap(), [true]);
        std::thread::sleep(IDLE + Duration::from_millis(1500));
        assert_eq!(*device.opened.lock().unwrap(), [true, false]);
        stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
    }

    #[test]
    fn the_microphone_is_open_only_while_somebody_listens() {
        let dir = tempfile::tempdir().unwrap();
        let fd = pipe(&dir.path().join("m")).unwrap();
        let reader = fd.try_clone().unwrap();
        let (device, stop) = (
            Arc::new(Device::default()),
            Arc::new(AtomicBool::new(false)),
        );
        let (d, s) = (device.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            record_all(&fd, &s, &|| Ok(Box::new(open(&d)) as Box<dyn Microphone>));
        });
        std::thread::sleep(Duration::from_millis(1500));
        assert!(device.opened.lock().unwrap().is_empty(), "nobody listens");
        let mut heard = false;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            let mut b = [0; CHUNK];
            if let Ok(n) = rustix::io::read(&reader, &mut b) {
                heard |= n > 0 && b[n - 1] == 7;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(heard && *device.opened.lock().unwrap() == [true]);
        std::thread::sleep(IDLE + Duration::from_secs(1));
        assert_eq!(*device.opened.lock().unwrap(), [true, false], "closed");
        stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
    }

    #[test]
    fn the_configuration_names_the_same_pipes() {
        let p = AppPaths::new("/f", "/c", "/l");
        assert_eq!(outside(&p, PLAY), Path::new("/f/tmp/u/pulse/play"));
        assert!(!configuration(false).contains("pipe-source"));
        assert!(configuration(true).contains(RECORD));
    }
}
