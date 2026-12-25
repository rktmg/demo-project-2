// SPDX-License-Identifier: GPL-3.0-only
//! Locating and probing the device's `su`.
//!
//! Only the helper executable is ever started through `su`; it does the privileged work in
//! Rust. No command text typed by a user or read from a file is handed to a root shell.
use droiddesk_core::text::shell_quote;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SU_PATHS: &[&str] = &[
    "/system/xbin/su",
    "/system/bin/su",
    "/sbin/su",
    "/su/bin/su",
    "/magisk/.core/bin/su",
    "/data/local/xbin/su",
    "/data/local/bin/su",
    "/system/sbin/su",
    "/vendor/bin/su",
    "/vendor/xbin/su",
    // KernelSU and APatch
    "/data/adb/ksu/bin/su",
    "/data/adb/ap/bin/su",
];

/// First `su` found in `PATH`, then in the well-known locations.
pub fn find_su() -> Option<PathBuf> {
    find_su_in(std::env::var_os("PATH").as_deref(), SU_PATHS)
}

fn find_su_in(path_var: Option<&OsStr>, fallbacks: &[&str]) -> Option<PathBuf> {
    let from_path = path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("su"));
    from_path
        .chain(fallbacks.iter().map(PathBuf::from))
        .find(|p| p.is_file())
}

/// Asks `su` for uid 0. This may show the superuser prompt, so allow time for an answer.
pub fn probe(su: &Path, timeout: Duration) -> bool {
    let child = Command::new(su)
        .args(["-c", "id -u"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
    child
        .wait_with_output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
}

/// The single string `su -c` expects, with every argument quoted.
pub fn command_line<S: AsRef<str>>(program: &Path, args: &[S]) -> String {
    let mut line = shell_quote(&program.to_string_lossy());
    for arg in args {
        line.push(' ');
        line.push_str(&shell_quote(arg.as_ref()));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake_su(body: &str) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let su = d.path().join("su");
        std::fs::write(&su, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&su, std::fs::Permissions::from_mode(0o755)).unwrap();
        (d, su)
    }

    #[test]
    fn granted_denied_and_hanging_su() {
        let (_a, granted) = fake_su("echo 0");
        assert!(probe(&granted, Duration::from_secs(5)));
        let (_b, denied) = fake_su("echo 'Permission denied' >&2; exit 1");
        assert!(!probe(&denied, Duration::from_secs(5)));
        let (_c, hanging) = fake_su("exec sleep 30");
        let start = Instant::now();
        assert!(!probe(&hanging, Duration::from_millis(200)));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn path_lookup_prefers_path_variable() {
        let (d, su) = fake_su("");
        assert_eq!(
            find_su_in(Some(d.path().as_os_str()), &["/bin/sh"]),
            Some(su)
        );
        assert_eq!(
            find_su_in(None, &["/nonexistent", "/bin/sh"]),
            Some("/bin/sh".into())
        );
        assert_eq!(find_su_in(None, &["/nonexistent"]), None);
    }

    #[test]
    fn command_line_is_fully_quoted() {
        assert_eq!(
            command_line(Path::new("/a b/h"), &["exec", "x'y"]),
            r#"'/a b/h' 'exec' 'x'"'"'y'"#
        );
    }
}
