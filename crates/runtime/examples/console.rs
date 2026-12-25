// SPDX-License-Identifier: GPL-3.0-only
//! Drives the engine of the app from the command line, with a real PRoot, a real Ubuntu and a
//! real X server. For tests on a computer or in a virtual machine; see docs/TESTING.md.
//!
//! `console BASE COMMAND...` uses `BASE/app/files`, `BASE/app/cache` and the programs in
//! `BASE/lib`. Each command waits for its end and prints what the user would see.
use droiddesk_core::{AppPaths, DesktopEnv, Error, IoContext, Result};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_runtime::audio::{Microphone, Speaker};
use droiddesk_runtime::model::{SessionState, Task};
use droiddesk_runtime::platform::ReadSeek;
use droiddesk_runtime::{http::Http, DeviceInfo, Engine, Model, Platform};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Computer {
    base: PathBuf,
}

/// A loudspeaker that writes a file, and a microphone that hears a tone.
struct Sound(Option<std::fs::File>, u32);

impl Speaker for Sound {
    fn play(&mut self, samples: &[u8]) -> Result<()> {
        use std::io::Write;
        std::thread::sleep(Duration::from_secs_f64(samples.len() as f64 / 192_000.0));
        self.0
            .as_mut()
            .map_or(Ok(()), |f| f.write_all(samples))
            .context("sound")
    }
}

impl Microphone for Sound {
    fn record(&mut self, samples: &mut [u8]) -> Result<()> {
        std::thread::sleep(Duration::from_secs_f64(samples.len() as f64 / 192_000.0));
        for frame in samples.chunks_exact_mut(4) {
            let level = (f64::from(self.1) * 1000.0 * std::f64::consts::TAU / 48_000.0).sin();
            let level = ((level * 12_000.0) as i16).to_le_bytes();
            frame.copy_from_slice(&[level[0], level[1], level[0], level[1]]);
            self.1 = (self.1 + 1) % 48_000;
        }
        Ok(())
    }
}

impl Platform for Computer {
    fn paths(&self) -> AppPaths {
        let b = &self.base;
        AppPaths::new(b.join("app/files"), b.join("app/cache"), b.join("lib"))
    }
    fn asset(&self, name: &str) -> Result<Box<dyn ReadSeek>> {
        let file = self.base.join("assets").join(name);
        let file = std::fs::File::open(&file).context(format!("open {}", file.display()))?;
        Ok(Box::new(file))
    }
    fn version(&self) -> String {
        "99.0.0".into()
    }
    fn device(&self) -> DeviceInfo {
        DeviceInfo::default()
    }
    fn android_apps(&self) -> Vec<AndroidApp> {
        vec![AndroidApp {
            package: "com.android.chrome".into(),
            label: "Chrome".into(),
        }]
    }
    fn app_icon_png(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn launch_app(&self, package: &str) -> Result<()> {
        println!("ANDROID: open app {package}");
        Ok(())
    }
    fn open_setting(&self, id: &str) {
        println!("ANDROID: open setting {id}");
    }
    fn open_url(&self, url: &str) {
        println!("ANDROID: open {url}");
    }
    fn keep_alive(&self, _: bool) {}
    fn show_desktop(&self) {
        println!("ANDROID: show the desktop");
    }
    fn close_desktop(&self) {
        println!("ANDROID: close the desktop");
    }
    fn stop_x_server(&self) {}
    fn verify_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("not on Android"))
    }
    fn install_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("not on Android"))
    }
    fn speaker(&self) -> Result<Box<dyn Speaker>> {
        println!("ANDROID: loudspeaker open");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.base.join("app/cache/sound.raw"))
            .context("sound file")?;
        Ok(Box::new(Sound(Some(file), 0)))
    }
    fn microphone(&self) -> Result<Box<dyn Microphone>> {
        println!("ANDROID: microphone open");
        Ok(Box::new(Sound(None, 0)))
    }
    fn battery_unrestricted(&self) -> bool {
        true
    }
    fn request_battery_exemption(&self) {}
    fn is_home_app(&self) -> bool {
        false
    }
    fn request_home_role(&self) {}
    fn choose_other_home(&self) {}
    fn repaint(&self) {}
}

struct Log;
impl log::Log for Log {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        if r.level() <= log::Level::Warn {
            let text: String = r.args().to_string().chars().take(600).collect();
            println!("  {}: {text}", r.level());
        }
    }
    fn flush(&self) {}
}

fn wait(engine: &Engine, what: &str, seconds: u64, mut done: impl FnMut(&Model) -> bool) -> bool {
    let start = Instant::now();
    loop {
        if done(&engine.model()) {
            println!("[{:>6.1}s] {what}", start.elapsed().as_secs_f32());
            return true;
        }
        if start.elapsed().as_secs() >= seconds {
            println!("[{seconds:>4}  s] TIMEOUT: {what}");
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn notice(e: &Engine) -> String {
    let m = e.model();
    m.notice.as_ref().map_or_else(String::new, |n| {
        let text: String = n.text.chars().take(400).collect();
        format!("{:?}: {text}", n.tone)
    })
}

/// Prints each new step of a task once, without the counters.
fn follow(shown: &mut String, task: Option<&Task>) {
    let Some(t) = task else { return };
    if t.status != *shown {
        shown.clone_from(&t.status);
        if !shown.contains(" MB") && !shown.contains("Unpacking") {
            println!("    {:>3.0}% {shown}", t.fraction * 100.0);
        }
    }
}

fn setup_ended(e: &Engine) {
    let mut shown = String::new();
    wait(e, "setup ended", 6 * 3600, |m| {
        follow(&mut shown, m.setup.as_ref());
        m.setup_done || m.setup_error.is_some() || m.setup_question.is_some()
    });
    let m = e.model();
    println!(
        "setup: done {}, error {:?}, question {:?}, desktop {:?}",
        m.setup_done, m.setup_error, m.setup_question, m.desktop
    );
}

fn task_ended(e: &Engine) {
    let mut shown = String::new();
    wait(e, "task ended", 3000, |m| {
        follow(&mut shown, m.package_task.as_ref().map(|p| &p.task));
        m.package_task.is_none()
    });
    println!("result: {}", notice(e));
}

fn job_ended(e: &Engine) {
    std::thread::sleep(Duration::from_millis(100));
    wait(e, "job ended", 1500, |m| m.snapshot_busy.is_none());
    println!("result: {}", notice(e));
}

fn started(e: &Engine) {
    wait(e, "session decided", 120, |m| match m.session {
        SessionState::Starting => false,
        SessionState::Stopped => m.notice.is_some(),
        _ => true,
    });
    let session = e.model().session;
    println!("start: {session:?}; {}", notice(e));
}

fn main() {
    let _ = log::set_logger(&Log);
    log::set_max_level(log::LevelFilter::Debug);
    let mut args = std::env::args().skip(1);
    let base = PathBuf::from(args.next().expect("console BASE COMMAND..."));
    let e = Engine::new(Arc::new(Computer { base }), Http::new());
    // The state is known once the first look is over.
    e.model().device.model = "?".into();
    e.launch(false);
    wait(&e, "launched", 30, |m| m.device.model.is_empty());
    std::thread::sleep(Duration::from_millis(500));
    while let Some(command) = args.next() {
        let mut arg = || {
            args.next()
                .unwrap_or_else(|| panic!("{command} needs a value"))
        };
        println!("> {command}");
        e.model().notice = None;
        match command.as_str() {
            "setup" => {
                let desktop = DesktopEnv::from_id(&arg()).expect("xfce4, lxqt, mate or kde");
                e.dismiss_setup();
                e.start_setup(desktop);
                setup_ended(&e);
            }
            // Starts the setup and goes on with the next command after so many milliseconds.
            "setup-for" => {
                let desktop = DesktopEnv::from_id(&arg()).expect("a desktop");
                e.start_setup(desktop);
                std::thread::sleep(Duration::from_millis(arg().parse().expect("milliseconds")));
            }
            "cancel-setup" => {
                e.cancel_setup();
                setup_ended(&e);
            }
            "yes" => {
                e.answer_setup(true);
                setup_ended(&e);
            }
            "state" => {
                let m = e.model();
                println!(
                    "existing {:?}, half installed {}, desktop {:?}, {}, session {:?}, renderer {}\nasides {:?}\nold systems {:?}\nkept homes {:?}",
                    m.existing, m.is_half_installed(), m.desktop, m.system_label(), m.session,
                    m.renderer, m.asides, m.old_systems, m.kept_homes
                );
            }
            "start" => {
                e.start_session();
                started(&e);
            }
            "stop" => {
                e.stop_session();
                wait(&e, "stopped", 900, |m| m.session != SessionState::Stopping);
                let session = e.model().session;
                println!("stop: {session:?}; {}", notice(&e));
            }
            "restart" => {
                e.restart_session();
                wait(&e, "stopped", 900, |m| m.session == SessionState::Stopped);
                // On a phone the desktop's screen does this once it is shown.
                std::thread::sleep(Duration::from_millis(500));
                e.start_session();
                started(&e);
            }
            "sleep" => std::thread::sleep(Duration::from_millis(arg().parse().expect("number"))),
            "session-ends" => {
                wait(&e, "the end was noticed", 60, |m| {
                    m.session == SessionState::Stopped
                });
                println!("{}", notice(&e));
            }
            "install" => {
                e.install_package(&arg());
                task_ended(&e);
            }
            "install-until" => {
                e.install_package(&arg());
                let text = arg();
                wait(&e, &format!("the log has {text:?}"), 900, |m| {
                    let log = |t: &Task| t.log.as_str().contains(&text);
                    m.package_task.as_ref().is_none_or(|p| log(&p.task))
                });
            }
            "cancel" => {
                e.cancel_package_task();
                task_ended(&e);
            }
            "remove" => {
                e.remove_package(&arg());
                task_ended(&e);
            }
            "upgrade" => {
                e.upgrade_all();
                task_ended(&e);
            }
            "upgrades" => {
                e.check_upgrades(true);
                wait(&e, "checked", 300, |m| m.store.upgrades_checked);
                let m = e.model();
                let (n, error) = (m.store.upgrades.len(), &m.store.upgrades_error);
                println!("{n} upgrades, error {error:?}");
            }
            "history" => {
                for c in &e.model().store.history {
                    println!(
                        "{} {} -> {}, available {}",
                        c.name, c.from, c.to, c.available
                    );
                }
            }
            "back" => {
                let name = arg();
                let change = e
                    .model()
                    .store
                    .history
                    .iter()
                    .find(|c| c.name == name)
                    .cloned();
                match change {
                    Some(c) => {
                        e.go_back(&c);
                        task_ended(&e);
                    }
                    None => println!("{name} was not updated"),
                }
            }
            "repair" => {
                e.repair_packages();
                task_ended(&e);
            }
            "incomplete" => {
                e.load_installed();
                std::thread::sleep(Duration::from_secs(1));
                println!("incomplete: {:?}", e.model().store.incomplete);
            }
            "search" => {
                e.search_packages(&arg());
                std::thread::sleep(Duration::from_millis(200));
                wait(&e, "searched", 200, |m| !m.store.searching);
                let m = e.model();
                let names: Vec<_> = m.store.results.iter().take(5).map(|p| &p.name).collect();
                println!("{names:?} {:?}", m.store.error);
            }
            "term" => {
                e.terminal_submit(&arg());
                wait(&e, "command ended", 1500, |m| !m.terminal.running);
                println!("{}", e.model().terminal.log.as_str());
                e.terminal_clear();
            }
            "snapshot" => {
                e.create_snapshot();
                job_ended(&e);
                println!("{:?}", e.model().snapshots);
            }
            "restore" => {
                let name = e
                    .model()
                    .snapshots
                    .first()
                    .expect("a snapshot")
                    .name
                    .clone();
                e.restore_snapshot(&name);
                job_ended(&e);
            }
            "put-home-back" => {
                let name = e.model().kept_homes.first().expect("files").0.clone();
                e.put_home_back(&name);
                job_ended(&e);
            }
            "put-system-back" => {
                let name = e.model().asides.first().expect("a system").name.clone();
                e.put_system_back(&name);
                job_ended(&e);
            }
            "delete-system" => {
                let name = e.model().asides.first().expect("a system").name.clone();
                e.delete_system(&name);
                job_ended(&e);
            }
            "bring-over" => {
                let old = e
                    .model()
                    .old_systems
                    .first()
                    .expect("an old system")
                    .clone();
                e.bring_over(&old);
                job_ended(&e);
            }
            "delete-old" => {
                let old = e
                    .model()
                    .old_systems
                    .first()
                    .expect("an old system")
                    .clone();
                e.delete_old_system(old.kind);
                job_ended(&e);
            }
            "turned" => {
                e.desktop_turned();
                std::thread::sleep(Duration::from_secs(4));
            }
            "microphone" => e.toggle_microphone(),
            "storage" => {
                e.measure_storage();
                wait(&e, "measured", 300, |m| m.storage.is_some());
                println!("{:?}", e.model().storage);
            }
            // As when Android ends the app.
            "die" => {
                println!("the app is killed");
                let me = std::process::id() as i32;
                let me = rustix::process::Pid::from_raw(me).expect("a process");
                let _ = rustix::process::kill_process(me, rustix::process::Signal::KILL);
            }
            other => panic!("unknown command {other}"),
        }
    }
}
