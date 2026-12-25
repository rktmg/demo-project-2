// SPDX-License-Identifier: GPL-3.0-only
//! Running package tools without ever cutting dpkg off.
//!
//! A dpkg that is killed leaves packages that no longer start and that only a new download can
//! repair. So nothing here sends a signal to it: apt is asked to stop, which it does at the next
//! safe point, and only an installation script that hangs is ended. dpkg notes that as a failure
//! of the package and carries on.
use crate::tree;
use crate::{read_in_background, CommandSpec, Output, KEEP};
use droiddesk_core::{Error, IoContext, Result};
use std::collections::HashSet;
use std::os::fd::OwnedFd;
use std::process::Stdio;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Programs that change the package database.
const TOOLS: &[&str] = &[
    "apt",
    "apt-get",
    "aptitude",
    "dpkg",
    "dpkg.real",
    "unattended-upgr",
];
/// What dpkg starts for its own work. Everything else below it is an installation script.
const DPKG_PARTS: &[&str] = &["dpkg", "dpkg.real", "dpkg-deb", "dpkg-split", "tar", "rm"];
/// No output and no processor time for this long means that it hangs.
pub const HANGS: Duration = Duration::from_secs(300);
const HANGS_AFTER_CANCEL: Duration = Duration::from_secs(30);

fn is_dpkg(name: &str) -> bool {
    name == "dpkg" || name == "dpkg.real"
}

/// Notices when a group of processes has stopped working.
struct Watch {
    used: u64,
    since: Instant,
}

impl Watch {
    fn new() -> Self {
        Self {
            used: 0,
            since: Instant::now(),
        }
    }
    fn output(&mut self) {
        self.since = Instant::now();
    }
    /// How long nothing happened.
    fn idle(&mut self, pids: &[i32]) -> Duration {
        let used = tree::cpu_ticks(pids);
        if used != self.used {
            self.used = used;
            self.since = Instant::now();
        }
        self.since.elapsed()
    }
}

/// Runs a package tool to its end. When `cancelled` turns true, apt is asked to stop; the result
/// is an ordinary [`Output`] and only the package database tells what was still done.
pub fn run_package_tool(
    spec: &CommandSpec,
    cancelled: &dyn Fn() -> bool,
    on_output: &mut dyn FnMut(&[u8]),
) -> Result<Output> {
    let mut watch = Watch::new();
    let mut asked = false;
    follow(spec, on_output, &mut |pid, heard| {
        if heard {
            watch.output();
        }
        if !asked && cancelled() {
            asked = true;
            interrupt(&tree::with_descendants(pid));
        }
        let all = tree::with_descendants(pid);
        if watch.idle(&all) >= if asked { HANGS_AFTER_CANCEL } else { HANGS } {
            log::warn!("{} hangs", spec.name());
            unstick(&all);
            watch = Watch::new();
        }
    })
}

/// Runs a program that supervises a package tool as another user. `on_cancel` tells it to stop;
/// we wait for it in any case, because the work goes on without us.
pub fn run_supervised(
    spec: &CommandSpec,
    cancelled: &dyn Fn() -> bool,
    on_cancel: &dyn Fn(),
    on_output: &mut dyn FnMut(&[u8]),
) -> Result<Output> {
    let mut asked = false;
    follow(spec, on_output, &mut |_, _| {
        if !asked && cancelled() {
            asked = true;
            on_cancel();
        }
    })
}

/// Collects the output until the program ends. Calls `tick(pid, there was output)` meanwhile.
fn follow(
    spec: &CommandSpec,
    on_output: &mut dyn FnMut(&[u8]),
    tick: &mut dyn FnMut(i32, bool),
) -> Result<Output> {
    let (mut child, reader) = spec.spawn_merged(Stdio::null())?;
    let pid = child.id() as i32;
    let rx = read_in_background(reader);
    let mut kept: Vec<u8> = vec![];
    let mut take = |data: &[u8]| {
        on_output(data);
        kept.extend_from_slice(data);
        if kept.len() > KEEP {
            kept.drain(..kept.len() - KEEP);
        }
    };
    let mut last_tick = Instant::now();
    let mut heard = false;
    let status = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(data) => {
                take(&data);
                heard = true;
            }
            Err(e) => {
                if let Some(status) = child.try_wait().context("wait")? {
                    // A daemon may still hold the pipe; collect what is already there and leave.
                    while let Ok(data) = rx.recv_timeout(Duration::from_millis(100)) {
                        take(&data);
                    }
                    break status;
                }
                if e == RecvTimeoutError::Disconnected {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        if last_tick.elapsed() >= Duration::from_millis(if heard { 50 } else { 250 }) {
            tick(pid, std::mem::take(&mut heard));
            last_tick = Instant::now();
        }
    };
    log::debug!("{} finished: {status}", spec.name());
    Ok(Output {
        status,
        text: String::from_utf8_lossy(&kept).into_owned(),
    })
}

/// Asks every apt among `pids` to stop. While it downloads, it ends at once; while dpkg works, it
/// ends when dpkg is done with what it was given.
fn interrupt(pids: &[i32]) {
    for &pid in pids {
        let name = tree::name(pid);
        if TOOLS.contains(&name.as_str()) && !is_dpkg(&name) {
            tree::interrupt(pid);
        }
    }
}

/// Ends the installation scripts that dpkg waits for, or, if there is no dpkg, everything.
fn unstick(pids: &[i32]) {
    let dpkg: HashSet<i32> = pids
        .iter()
        .copied()
        .filter(|&p| is_dpkg(&tree::name(p)))
        .collect();
    let stuck: Vec<i32> = if dpkg.is_empty() {
        pids.to_vec()
    } else {
        let scripts = pids.iter().filter(|&&p| {
            tree::parent(p).is_some_and(|q| dpkg.contains(&q))
                && !DPKG_PARTS.contains(&tree::name(p).as_str())
        });
        scripts.flat_map(|&p| tree::with_descendants(p)).collect()
    };
    tree::terminate(&stuck, Duration::from_secs(5));
}

/// The package tools among `pids`, with everything they started.
pub fn package_work(pids: &[i32]) -> Vec<i32> {
    // One that has ended keeps its name until its parent takes notice.
    let tools = pids
        .iter()
        .copied()
        .filter(|&p| TOOLS.contains(&tree::name(p).as_str()) && tree::is_alive(p));
    let all: HashSet<i32> = tools.flat_map(tree::with_descendants).collect();
    all.into_iter().collect()
}

/// Before the processes that `list` finds are ended: lets package tools among them, such as an
/// `apt` that the user started in a terminal window, finish. An error means that one still works
/// after `limit`, and that it must not be touched.
pub fn finish_package_work(list: &dyn Fn() -> Vec<i32>, limit: Duration) -> Result<()> {
    const IDLE: Duration = Duration::from_secs(8);
    let start = Instant::now();
    let mut watch = Watch::new();
    let mut stage = 0;
    loop {
        let all = list();
        let work = package_work(&all);
        if work.is_empty() {
            return Ok(());
        }
        if stage == 0 {
            log::info!("waiting for a package tool");
            interrupt(&work);
            stage = 1;
        }
        if watch.idle(&work) >= IDLE {
            match stage {
                // It asks something in a window. Without the window it gives up by itself.
                1 => tree::terminate(
                    &all.iter()
                        .copied()
                        .filter(|p| !work.contains(p))
                        .collect::<Vec<_>>(),
                    Duration::from_secs(2),
                ),
                _ => unstick(&work),
            }
            stage += 1;
            watch = Watch::new();
        }
        if start.elapsed() >= limit {
            return Err(Error::NotReady(
                "a package operation is still running; it finishes by itself".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// One package operation at a time, across processes and restarts of the app. The lock goes away
/// with the process that holds it.
pub struct PackageLock(#[allow(dead_code)] OwnedFd);

impl PackageLock {
    /// Waits until `file` is free; `None` if `give_up` turned true before.
    pub fn wait(
        file: &std::path::Path,
        give_up: &dyn Fn() -> bool,
        on_wait: &mut dyn FnMut(),
    ) -> Result<Option<Self>> {
        let mut told = false;
        loop {
            if let Some(lock) = Self::try_new(file)? {
                return Ok(Some(lock));
            }
            if give_up() {
                return Ok(None);
            }
            if !std::mem::replace(&mut told, true) {
                on_wait();
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn try_new(file: &std::path::Path) -> Result<Option<Self>> {
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(file);
        let f = f.context(format!("open {}", file.display()))?;
        match rustix::fs::flock(&f, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(rustix::io::Errno::WOULDBLOCK) => return Ok(None),
            Err(e) => return Err(Error::io("lock package operations", e.into())),
        }
        f.set_len(0).context("write lock file")?;
        std::os::unix::fs::FileExt::write_all_at(&f, std::process::id().to_string().as_bytes(), 0)
            .context("write lock file")?;
        Ok(Some(Self(f.into())))
    }

    /// Process that holds the lock now.
    pub fn holder(file: &std::path::Path) -> Option<i32> {
        let f = std::fs::File::open(file).ok()?;
        match rustix::fs::flock(&f, rustix::fs::FlockOperation::NonBlockingLockShared) {
            Err(rustix::io::Errno::WOULDBLOCK) => {
                std::fs::read_to_string(file).ok()?.trim().parse().ok()
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// Programs that behave like apt and dpkg towards signals and are named like them.
    struct Tools(tempfile::TempDir);

    impl Tools {
        fn new() -> Self {
            let t = Self(tempfile::tempdir().unwrap());
            // `sh` run under another name: the kernel shows the name of the file.
            for name in ["apt-get", "dpkg", "dpkg-deb", "script"] {
                std::fs::copy("/bin/sh", t.dir().join(name)).unwrap();
            }
            t
        }
        fn dir(&self) -> &Path {
            self.0.path()
        }
        fn spec(&self, name: &str, script: &str) -> CommandSpec {
            CommandSpec::new(self.dir().join(name))
                .args(["-c", script])
                .env("PATH", "/usr/bin:/bin")
                .env("T", self.dir().display().to_string())
        }
        fn has(&self, file: &str) -> bool {
            self.dir().join(file).exists()
        }
    }

    fn later(ms: u64) -> impl Fn() -> bool {
        let at = Instant::now() + Duration::from_millis(ms);
        move || Instant::now() >= at
    }

    #[test]
    fn a_download_stops_at_once() {
        let t = Tools::new();
        let start = Instant::now();
        let out = run_package_tool(
            &t.spec("apt-get", "echo Get:1; while :; do sleep 0.1; done"),
            &later(200),
            &mut |_| {},
        )
        .unwrap();
        assert!(!out.success() && start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn dpkg_is_never_cut_off() {
        let t = Tools::new();
        // apt ignores the request while dpkg works, and dpkg does its work to the end.
        let apt = r#"trap 'touch $T/asked' INT; $T/dpkg -c 'trap "touch $T/hit" INT TERM HUP; for i in 1 2 3 4 5 6 7 8 9 10; do sleep 0.1; done; touch $T/done'; exit 0"#;
        let out = run_package_tool(&t.spec("apt-get", apt), &later(200), &mut |_| {}).unwrap();
        assert!(out.success() && t.has("asked") && t.has("done") && !t.has("hit"));
    }

    #[test]
    fn only_a_script_that_hangs_is_ended() {
        let t = Tools::new();
        let dpkg = "$T/script -c 'sleep 60; touch $T/late'; echo script gave $?; touch $T/recorded";
        let mut child = t.spec("dpkg", dpkg).command().spawn().unwrap();
        let pid = child.id() as i32;
        crate::wait_until(
            Duration::from_secs(5),
            Duration::from_millis(10),
            &crate::CancelToken::new(),
            || tree::with_descendants(pid).len() > 2,
        );
        unstick(&tree::with_descendants(pid));
        assert!(child.wait().unwrap().success(), "dpkg itself goes on");
        assert!(t.has("recorded") && !t.has("late"));
    }

    #[test]
    fn stopping_waits_for_package_tools() {
        let t = Tools::new();
        let script = "$T/dpkg -c 'for i in 1 2 3 4 5 6 7 8; do sleep 0.1; done; touch $T/done' & sleep 60 & wait";
        let mut session = t.spec("script", script).command().spawn().unwrap();
        let pid = session.id() as i32;
        crate::wait_until(
            Duration::from_secs(5),
            Duration::from_millis(10),
            &crate::CancelToken::new(),
            || !package_work(&tree::with_descendants(pid)).is_empty(),
        );
        let list = || tree::with_descendants(pid);
        assert!(
            finish_package_work(&list, Duration::from_millis(100)).is_err(),
            "never by force"
        );
        finish_package_work(&list, Duration::from_secs(20)).unwrap();
        assert!(t.has("done"));
        tree::kill_tree(pid, Duration::from_millis(100));
        session.wait().unwrap();
    }

    #[test]
    fn a_tool_that_asks_in_a_window_is_left_alone_with_its_question() {
        let t = Tools::new();
        // The "terminal" holds the other end of the pipe that dpkg reads from.
        let script = "sleep 60 | $T/dpkg -c 'read answer; touch $T/gave-up'; sleep 60";
        let mut session = t.spec("script", script).command().spawn().unwrap();
        let pid = session.id() as i32;
        crate::wait_until(
            Duration::from_secs(5),
            Duration::from_millis(10),
            &crate::CancelToken::new(),
            || !package_work(&tree::with_descendants(pid)).is_empty(),
        );
        let tool = package_work(&tree::with_descendants(pid));
        let all = tree::with_descendants(pid);
        finish_package_work(
            &|| all.iter().copied().filter(|&p| tree::is_alive(p)).collect(),
            Duration::from_secs(30),
        )
        .unwrap();
        assert!(t.has("gave-up") && tool.iter().all(|&p| !tree::is_alive(p)));
        session.wait().unwrap();
    }

    /// The shell of a terminal becomes the only command it is given.
    #[test]
    fn a_tool_that_is_our_own_child_can_end() {
        let t = Tools::new();
        let token = crate::CancelToken::new();
        let asked = token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            asked.cancel();
        });
        let start = Instant::now();
        let spec = t.spec(
            "dpkg",
            "for i in 1 2 3 4 5 6 7 8; do sleep 0.1; done; touch $T/done",
        );
        assert!(crate::run(&spec, &token, &mut |_| {})
            .unwrap_err()
            .is_cancelled());
        assert!(t.has("done") && start.elapsed() < Duration::from_secs(6));
    }

    #[test]
    fn one_operation_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("lock");
        assert_eq!(PackageLock::holder(&file), None);
        let first = PackageLock::wait(&file, &|| false, &mut || {})
            .unwrap()
            .unwrap();
        assert_eq!(PackageLock::holder(&file), Some(std::process::id() as i32));
        let waited = Arc::new(AtomicBool::new(false));
        let w = waited.clone();
        assert!(
            PackageLock::wait(&file, &|| waited.load(Ordering::SeqCst), &mut || w
                .store(true, Ordering::SeqCst))
            .unwrap()
            .is_none()
        );
        drop(first);
        assert_eq!(PackageLock::holder(&file), None);
        assert!(PackageLock::wait(&file, &|| true, &mut || {})
            .unwrap()
            .is_some());
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert!(mode & 0o400 != 0);
    }
}
