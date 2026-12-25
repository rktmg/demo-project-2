// SPDX-License-Identifier: GPL-3.0-only
//! Running programs inside Ubuntu with PRoot, as an ordinary app.
//!
//! PRoot follows a program with `ptrace` and translates its paths, so that the app's folder looks
//! like the root of a Linux system. It needs no privilege. Inside, the user appears to be root,
//! which `apt` insists on; the kernel knows only the app's own user, who can do nothing else.
use crate::env;
use droiddesk_core::{fsutil, AppPaths, Error, IoContext, Result};
use droiddesk_process::{tree, CommandSpec};
use std::path::{Path, PathBuf};

/// Set for every PRoot process, never for what runs inside. Its value is the folder of the system.
pub const MARK: &str = "DROIDDESK_UBUNTU";

/// Files of `/proc` that Android hides from apps, with what is shown instead. Programs such as
/// `top` and Java stop without them. The numbers are made up and say "an idle machine".
const STAND_INS: &[(&str, &str)] = &[
    ("loadavg", "0.12 0.07 0.02 2/165 765\n"),
    ("uptime", "124.08 932.80\n"),
    (
        "version",
        "Linux version 6.8.0 (droiddesk@android) (gcc) #1 SMP PREEMPT_DYNAMIC\n",
    ),
    (
        "stat",
        "cpu  1957 0 2877 93280 262 342 254 87 0 0\ncpu0 31 0 226 12027 82 10 4 9 0 0\nintr 127541\nctxt 140223\nbtime 1700000000\nprocesses 772\nprocs_running 2\nprocs_blocked 0\n",
    ),
    (
        "vmstat",
        "nr_free_pages 1743136\nnr_mapped 45000\npgfault 1000000\npgmajfault 1000\n",
    ),
    ("sys/kernel/cap_last_cap", "40\n"),
    ("sys/kernel/overflowuid", "65534\n"),
    ("sys/kernel/overflowgid", "65534\n"),
    ("sys/fs/inotify/max_user_watches", "4096\n"),
];

/// Creates the folders and files outside of Ubuntu that [`command`] refers to.
pub fn prepare(paths: &AppPaths) -> Result<()> {
    for dir in [
        paths.x11_socket_dir(),
        paths.ubuntu_tmp().join("shm"),
        work_dir(paths),
        empty(paths),
    ] {
        std::fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
    }
    for (name, text) in STAND_INS {
        let file = paths.stand_ins().join(name);
        if std::fs::read(&file).ok().as_deref() != Some(text.as_bytes()) {
            fsutil::write(&file, text)?;
        }
    }
    Ok(())
}

/// PRoot's own temporary files.
fn work_dir(paths: &AppPaths) -> PathBuf {
    paths.cache.join("proot")
}

fn empty(paths: &AppPaths) -> PathBuf {
    paths.stand_ins().join("empty")
}

fn readable(file: &Path) -> bool {
    use std::io::Read;
    std::fs::File::open(file).is_ok_and(|mut f| f.read(&mut [0; 16]).is_ok_and(|n| n > 0))
}

/// What is visible inside besides Ubuntu's own files, as (outside, inside).
fn binds(paths: &AppPaths) -> Vec<(String, String)> {
    let show = |p: PathBuf| p.display().to_string();
    let same = |p: &str| (p.to_owned(), p.to_owned());
    let mut all = vec![same("/dev"), same("/proc"), same("/sys")];
    for (inside, outside) in [
        ("/dev/fd", "/proc/self/fd"),
        ("/dev/stdin", "/proc/self/fd/0"),
        ("/dev/stdout", "/proc/self/fd/1"),
        ("/dev/stderr", "/proc/self/fd/2"),
    ] {
        if !fsutil::lexists(Path::new(inside)) {
            all.push((outside.into(), inside.into()));
        }
    }
    for (name, _) in STAND_INS {
        let real = Path::new("/proc").join(name);
        if !readable(&real) {
            all.push((show(paths.stand_ins().join(name)), show(real)));
        }
    }
    // Android's SELinux is not Ubuntu's. Its tools must not see it, or they would try to use it.
    if Path::new("/sys/fs/selinux").exists() {
        all.push((show(empty(paths)), "/sys/fs/selinux".into()));
    }
    all.push((show(paths.ubuntu_tmp()), "/tmp".into()));
    all.push((show(paths.ubuntu_tmp().join("shm")), "/dev/shm".into()));
    all.push((show(paths.x11_socket_dir()), "/tmp/.X11-unix".into()));
    all
}

/// `argv` inside Ubuntu, in the folder `cwd`.
pub fn command_in(paths: &AppPaths, cwd: &str, extra: &env::Env, argv: &[&str]) -> CommandSpec {
    let root = paths.ubuntu().display().to_string();
    let mut spec = CommandSpec::new(paths.proot())
        .args([
            "--root-id",
            // Android lets no app make hard links.
            "--link2symlink",
            // The length of a link's target as programs see it, which dpkg compares.
            "-L",
            // Nothing outlives the program that was started, also if PRoot itself is killed.
            "--kill-on-exit",
        ])
        .arg(format!("--rootfs={root}"));
    for (outside, inside) in binds(paths) {
        spec = spec.arg(format!("--bind={outside}:{inside}"));
    }
    spec = spec
        .arg(format!("--cwd={cwd}"))
        .args(["/usr/bin/env", "-i"]);
    let mut inside = env::ubuntu();
    inside.extend(extra.clone());
    for (name, value) in inside {
        spec = spec.arg(format!("{name}={value}"));
    }
    spec.args(argv.iter().copied())
        .env("PROOT_LOADER", paths.proot_loader().display().to_string())
        .env("PROOT_TMP_DIR", work_dir(paths).display().to_string())
        .env(MARK, root)
}

pub fn command(paths: &AppPaths, argv: &[&str]) -> CommandSpec {
    command_in(paths, "/root", &env::Env::new(), argv)
}

/// All PRoot processes of this system with everything that runs in them, also those that an
/// earlier process of the app started.
pub fn running(paths: &AppPaths) -> Vec<i32> {
    tree::with_traced(&tree::marked(MARK, &paths.ubuntu().display().to_string()))
}

/// The PRoot process `pid` with everything that runs in it, or nothing if it is not one of ours.
pub fn running_in(paths: &AppPaths, pid: i32) -> Vec<i32> {
    if tree::marked(MARK, &paths.ubuntu().display().to_string()).contains(&pid) {
        tree::with_traced(&[pid])
    } else {
        vec![]
    }
}

/// Whether programs can be started inside at all. The message is for the user.
pub fn check(paths: &AppPaths) -> Result<()> {
    let spec = command(paths, &["/bin/true"]).timeout(std::time::Duration::from_secs(60));
    droiddesk_process::capture(&spec).map(drop).map_err(|e| {
        Error::other(format!(
            "Linux programs cannot be started on this phone: {e}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_needs_no_privilege_and_hides_the_app() {
        let d = tempfile::tempdir().unwrap();
        let p = AppPaths::new(d.path().join("files"), d.path().join("cache"), "/lib");
        prepare(&p).unwrap();
        let spec = command(&p, &["id", "-u"]);
        assert_eq!(spec.program, Path::new("/lib/libproot.so"));
        assert!(!spec.args.iter().any(|a| a == "su" || a.contains("chroot")));
        assert_eq!(spec.args[spec.args.len() - 2..], ["id", "-u"]);
        let inside = spec.args.iter().position(|a| a == "/usr/bin/env").unwrap();
        // Nothing after this point tells where the app keeps its files.
        let files = d.path().display().to_string();
        assert!(!spec.args[inside..].iter().any(|a| a.contains(&files)));
        assert!(p.x11_socket_dir().is_dir() && p.ubuntu_tmp().join("shm").is_dir());
        // An app's folder on a phone, a user of a second profile, and a long name.
        let phone = AppPaths::new("/data/user/10/com.orailnoor.droiddesk/files", "/c", "/l");
        let socket = phone.ubuntu_tmp().join("runtime-root/pulse/native");
        assert!(socket.as_os_str().len() < 107);
    }

    #[test]
    fn only_what_android_hides_is_replaced() {
        let d = tempfile::tempdir().unwrap();
        let p = AppPaths::new(d.path(), d.path().join("c"), "/lib");
        prepare(&p).unwrap();
        let all = binds(&p);
        // Readable on this computer, so the truth is shown.
        assert!(!all.iter().any(|(_, inside)| inside == "/proc/uptime"));
        assert!(!readable(Path::new("/proc/nothing")) && !readable(&empty(&p)));
    }
}
