// SPDX-License-Identifier: GPL-3.0-only
//! Child processes: streaming output, cancellation, timeouts and whole-tree termination.
#![forbid(unsafe_code)]

pub mod gentle;
pub mod tree;

use droiddesk_core::{Error, IoContext, Result};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub type Env = BTreeMap<String, String>;

/// Cloneable flag that stops the operation holding it.
#[derive(Clone, Default, Debug)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// What to run. The environment is always replaced, never inherited: Android's own
/// `LD_LIBRARY_PATH`/`PATH` must not leak into the Linux userspace.
#[derive(Clone, Debug)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Env,
    pub cwd: Option<PathBuf>,
    pub timeout: Option<Duration>,
    /// Set for a program that supervises others as another user, whom we cannot signal: it stops
    /// them when this file appears.
    pub cancel_file: Option<PathBuf>,
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: vec![],
            env: Env::new(),
            cwd: None,
            timeout: None,
            cancel_file: None,
        }
    }
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }
    pub fn args<S: Into<String>>(mut self, args: impl IntoIterator<Item = S>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }
    pub fn envs(mut self, env: &Env) -> Self {
        self.env
            .extend(env.iter().map(|(k, v)| (k.clone(), v.clone())));
        self
    }
    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }
    pub fn timeout(mut self, limit: Duration) -> Self {
        self.timeout = Some(limit);
        self
    }
    pub fn cancel_file(mut self, file: impl Into<PathBuf>) -> Self {
        self.cancel_file = Some(file.into());
        self
    }
    pub fn name(&self) -> String {
        self.program.file_name().map_or_else(
            || self.program.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args).env_clear().envs(&self.env);
        if let Some(dir) = &self.cwd {
            cmd.current_dir(dir);
        }
        // Own process group, so signals reach helpers that were forked and forgotten.
        cmd.process_group(0);
        cmd
    }

    /// Spawns with stdout and stderr merged into one pipe.
    fn spawn_merged(&self, stdin: Stdio) -> Result<(Child, std::fs::File)> {
        let (reader, writer) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)
            .map_err(|e| Error::io("pipe", e.into()))?;
        let err = writer.try_clone().context("dup pipe")?;
        let mut cmd = self.command();
        cmd.stdin(stdin).stdout(writer).stderr(err);
        let child = cmd
            .spawn()
            .context(format!("start {}", self.program.display()))?;
        // `cmd` still owns the write end; dropping it lets the reader see EOF.
        drop(cmd);
        Ok((child, reader.into()))
    }
}

/// Output kept for error messages and parsing. Everything is also streamed to the caller.
const KEEP: usize = 4 * 1024 * 1024;
/// How long a package tool may take to come to its end before we give up waiting for it.
pub const PACKAGES_LIMIT: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub text: String,
}

impl Output {
    pub fn success(&self) -> bool {
        self.status.success()
    }
    /// Turns a non-zero exit into an error that carries the output.
    pub fn check(self, program: &str) -> Result<String> {
        if self.success() {
            Ok(self.text)
        } else {
            Err(Error::Command {
                program: program.into(),
                status: self.status.code(),
                output: self.text,
            })
        }
    }
}

/// Where to deliver keyboard input for the running command.
#[derive(Clone, Default)]
pub struct StdinHandle(Arc<Mutex<Option<ChildStdin>>>);

impl StdinHandle {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<ChildStdin>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Sends one line; false when nothing is listening any more.
    pub fn send_line(&self, line: &str) -> bool {
        let mut slot = self.slot();
        let ok = slot
            .as_mut()
            .is_some_and(|s| writeln!(s, "{line}").and_then(|_| s.flush()).is_ok());
        if !ok {
            *slot = None;
        }
        ok
    }
    pub fn close(&self) {
        *self.slot() = None;
    }
    pub fn is_open(&self) -> bool {
        self.slot().is_some()
    }
}

/// Runs to completion, streaming merged output. Cancelling or timing out kills the whole tree,
/// except that a package tool in it finishes first.
pub fn run(
    spec: &CommandSpec,
    cancel: &CancelToken,
    on_output: &mut dyn FnMut(&[u8]),
) -> Result<Output> {
    run_inner(spec, cancel, None, on_output)
}

/// Like [`run`], with `stdin` connected to `handle` while the command is alive.
pub fn run_interactive(
    spec: &CommandSpec,
    cancel: &CancelToken,
    handle: &StdinHandle,
    on_output: &mut dyn FnMut(&[u8]),
) -> Result<Output> {
    run_inner(spec, cancel, Some(handle), on_output)
}

fn run_inner(
    spec: &CommandSpec,
    cancel: &CancelToken,
    handle: Option<&StdinHandle>,
    on_output: &mut dyn FnMut(&[u8]),
) -> Result<Output> {
    cancel.check()?;
    let stdin = if handle.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let (mut child, reader) = spec.spawn_merged(stdin)?;
    if let Some(handle) = handle {
        *handle.slot() = child.stdin.take();
    }
    let rx = read_in_background(reader);
    let mut asked = false;
    let deadline = spec.timeout.map(|t| Instant::now() + t);
    let mut kept: Vec<u8> = Vec::new();
    let mut take = |data: &[u8], on_output: &mut dyn FnMut(&[u8])| {
        on_output(data);
        kept.extend_from_slice(data);
        if kept.len() > KEEP {
            kept.drain(..kept.len() - KEEP);
        }
    };
    let result = loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(data) => take(&data, on_output),
            // All writers closed the pipe: the command is done or about to be.
            Err(RecvTimeoutError::Disconnected) => {
                if let Some(status) = child.try_wait().context("wait")? {
                    break Ok(status);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait().context("wait")? {
                    // A daemon may still hold the pipe; collect what is already there and leave.
                    while let Ok(data) = rx.recv_timeout(Duration::from_millis(100)) {
                        take(&data, on_output);
                    }
                    break Ok(status);
                }
            }
        }
        if cancel.is_cancelled() {
            match &spec.cancel_file {
                Some(file) if !asked => {
                    asked = true;
                    droiddesk_core::fsutil::write(file, "")?;
                }
                Some(_) => {}
                None => break Err(Error::Cancelled),
            }
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break Err(Error::other(format!(
                "{} did not finish in time",
                spec.name()
            )));
        }
    };
    if let Some(handle) = handle {
        handle.close();
    }
    if let (Some(file), true) = (&spec.cancel_file, asked) {
        droiddesk_core::fsutil::remove_any(file)?;
        result?;
        return Err(Error::Cancelled);
    }
    if result.is_err() {
        let pid = child.id() as i32;
        if let Err(e) = gentle::finish_package_work(&|| tree::with_descendants(pid), PACKAGES_LIMIT)
        {
            log::error!("{}: {e}", spec.name());
            return Err(e);
        }
        tree::kill_tree(child.id() as i32, Duration::from_millis(500));
        let _ = child.wait();
    }
    let status = result?;
    log::debug!("{} finished: {status}", spec.name());
    Ok(Output {
        status,
        text: String::from_utf8_lossy(&kept).into_owned(),
    })
}

fn read_in_background(mut reader: std::fs::File) -> mpsc::Receiver<Vec<u8>> {
    // Bounded, so a chatty child is throttled instead of filling memory.
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    rx
}

/// Runs and returns the output of a successful command.
pub fn capture(spec: &CommandSpec) -> Result<String> {
    run(spec, &CancelToken::new(), &mut |_| {})?.check(&spec.name())
}

/// Runs with `input` on stdin and waits.
pub fn feed(spec: &CommandSpec, input: &[u8]) -> Result<Output> {
    let handle = StdinHandle::default();
    let writer = handle.clone();
    let input = input.to_vec();
    let feeder = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(mut stdin) = writer.slot().take() {
                let _ = stdin.write_all(&input);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let out = run_interactive(spec, &CancelToken::new(), &handle, &mut |_| {});
    let _ = feeder.join();
    out
}

/// A long-lived child such as the desktop session or the D-Bus daemon.
pub struct Service {
    name: String,
    child: Mutex<Child>,
}

impl Service {
    /// Starts `spec`; output goes to the log, tagged with `name`.
    pub fn start(name: &str, spec: &CommandSpec) -> Result<Self> {
        let (child, mut reader) = spec.spawn_merged(Stdio::null())?;
        let tag = name.to_owned();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for line in String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                {
                    log::debug!("{tag}: {line}");
                }
            }
        });
        log::info!("{name} started (pid {})", child.id());
        Ok(Self {
            name: name.to_owned(),
            child: Mutex::new(child),
        })
    }

    pub fn pid(&self) -> i32 {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .id() as i32
    }

    pub fn is_running(&self) -> bool {
        matches!(
            self.child
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_wait(),
            Ok(None)
        )
    }

    /// Terminates the service with all of its descendants and reaps it.
    pub fn stop(&self) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(child.try_wait(), Ok(None)) {
            tree::kill_tree(child.id() as i32, Duration::from_millis(1500));
            let _ = child.kill();
        }
        let _ = child.wait();
        log::info!("{} stopped", self.name);
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Polls `ready` until it returns true or `limit` passes.
pub fn wait_until(
    limit: Duration,
    interval: Duration,
    cancel: &CancelToken,
    mut ready: impl FnMut() -> bool,
) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if ready() {
            return true;
        }
        if cancel.is_cancelled() || Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(interval);
    }
}

/// Describes how a process ended, for user-facing messages.
pub fn describe(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit code {code}"),
        (None, Some(signal)) => format!("signal {signal}"),
        _ => "unknown status".into(),
    }
}

/// Finds an executable by name in one directory.
pub fn which_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    droiddesk_core::fsutil::is_executable(&path).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> CommandSpec {
        CommandSpec::new("/bin/sh")
            .args(["-c", script])
            .env("PATH", "/usr/bin:/bin")
    }

    #[test]
    fn merges_streams_and_reports_status() {
        let mut seen = Vec::new();
        let out = run(
            &sh("echo out; echo err >&2; exit 3"),
            &CancelToken::new(),
            &mut |d| seen.extend_from_slice(d),
        )
        .unwrap();
        assert_eq!(out.text, "out\nerr\n");
        assert_eq!(seen, b"out\nerr\n");
        let err = out.check("sh").unwrap_err();
        assert!(matches!(
            err,
            Error::Command {
                status: Some(3),
                ..
            }
        ));
    }

    #[test]
    fn environment_is_not_inherited() {
        std::env::set_var("DD_LEAK", "1");
        assert_eq!(capture(&sh("echo ${DD_LEAK-clean}")).unwrap(), "clean\n");
    }

    #[test]
    fn cancel_kills_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        // The grandchild changes its session, so killing the process group alone is not enough.
        let spec = sh(&format!(
            "setsid sleep 60 & echo $! > {}; wait",
            pidfile.display()
        ));
        let token = CancelToken::new();
        let canceller = token.clone();
        let pf = pidfile.clone();
        let t = std::thread::spawn(move || {
            while std::fs::read_to_string(&pf).map_or(true, |s| s.trim().is_empty()) {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(100));
            canceller.cancel();
        });
        let start = Instant::now();
        assert!(run(&spec, &token, &mut |_| {}).unwrap_err().is_cancelled());
        t.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(10));
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(wait_until(
            Duration::from_secs(2),
            Duration::from_millis(20),
            &CancelToken::new(),
            || !tree::is_alive(pid)
        ));
    }

    #[test]
    fn a_supervisor_is_asked_instead_of_killed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cancel");
        let spec = sh(&format!(
            "while ! [ -e {} ]; do sleep 0.05; done; echo cleaned up",
            file.display()
        ))
        .cancel_file(&file);
        let token = CancelToken::new();
        let mut seen = vec![];
        let t = token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            t.cancel();
        });
        assert!(run(&spec, &token, &mut |d| seen.extend_from_slice(d))
            .unwrap_err()
            .is_cancelled());
        assert_eq!(seen, b"cleaned up\n");
        assert!(!file.exists());
    }

    #[test]
    fn timeout_is_enforced() {
        let start = Instant::now();
        let err = run(
            &sh("sleep 30").timeout(Duration::from_millis(200)),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("in time"));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_daemon_holding_the_pipe_does_not_block() {
        let start = Instant::now();
        let out = run(
            &sh("sleep 5 & echo started"),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(out.text, "started\n");
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn interactive_input_reaches_the_command() {
        let handle = StdinHandle::default();
        let sender = handle.clone();
        let t = std::thread::spawn(move || {
            while !sender.is_open() {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(sender.send_line("yes"));
        });
        let out = run_interactive(
            &sh("read a; echo got:$a"),
            &CancelToken::new(),
            &handle,
            &mut |_| {},
        )
        .unwrap();
        t.join().unwrap();
        assert_eq!(out.text, "got:yes\n");
        assert!(!handle.send_line("late"));
    }

    #[test]
    fn feed_sends_all_input() {
        let data = vec![b'x'; 300_000];
        let out = feed(&sh("wc -c"), &data).unwrap();
        assert_eq!(out.text.trim(), "300000");
    }

    #[test]
    fn service_lifecycle() {
        let s = Service::start("t", &sh("sleep 60 & wait")).unwrap();
        assert!(s.is_running());
        let pid = s.pid();
        s.stop();
        assert!(!s.is_running() && !tree::is_alive(pid));
    }

    #[test]
    fn missing_program_is_an_error() {
        assert!(run(
            &CommandSpec::new("/nonexistent/x"),
            &CancelToken::new(),
            &mut |_| {}
        )
        .is_err());
    }
}
