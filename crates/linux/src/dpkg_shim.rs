// SPDX-License-Identifier: GPL-3.0-only
//! The program installed as `bin/dpkg`.
//!
//! dpkg insists on absolute Termux paths and on an admin directory inside its root. The shim
//! runs the real binary in a miniature root and relocates freshly unpacked scripts afterwards,
//! which also covers packages the user installs from a terminal inside the desktop.
use crate::relocate;
use droiddesk_core::{fsutil, AppPaths, IoContext, Result};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Replaces `program` by a link to `helper`, keeping the packaged binary as `real`. A package
/// upgrade puts a new binary at `program`; it then becomes the new `real`.
pub fn take_over(program: &Path, real: &Path, helper: &Path) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(program) {
        let old_wrapper =
            meta.is_file() && fs::read(program).is_ok_and(|d| d.starts_with(b"#!/system/bin/sh"));
        if meta.is_file() && !old_wrapper {
            fs::rename(program, real).context(format!("keep {}", real.display()))?;
        }
    }
    fsutil::replace_symlink(helper, program)
}

/// Caller arguments without `--root`/`--admindir`, with relative files made absolute.
pub fn rewrite_args(args: &[OsString], cwd: &Path) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if text == "--admindir" || text == "--root" {
            iter.next();
        } else if text.starts_with("--admindir=") || text.starts_with("--root=") {
        } else if !text.starts_with(['/', '-']) && cwd.join(arg).exists() {
            out.push(cwd.join(arg).into_os_string());
        } else {
            out.push(arg.clone());
        }
    }
    out
}

/// Runs the real dpkg and returns its exit code.
pub fn run(paths: &AppPaths, args: &[OsString]) -> Result<i32> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| paths.prefix());
    let root = paths.dpkg_root();
    // One second earlier: inode times are coarser than the clock.
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64 - 1);
    let mut cmd = Command::new(paths.bin().join("dpkg.real"));
    cmd.arg("--force-not-root")
        .arg("--force-script-chrootless")
        .arg(format!("--root={}", root.display()))
        .arg(format!("--admindir={}/var/lib/dpkg", root.display()))
        .args(rewrite_args(args, &cwd))
        .current_dir(paths.prefix());
    prepend(&mut cmd, "PATH", &paths.bin());
    prepend(&mut cmd, "LD_LIBRARY_PATH", &paths.lib());
    let hook = crate::env::hook_path(paths);
    if hook.is_file()
        && !std::env::var_os("LD_PRELOAD")
            .is_some_and(|v| v.to_string_lossy().contains("libdroiddesk_hook"))
    {
        prepend(&mut cmd, "LD_PRELOAD", &hook);
    }
    let status = cmd.status().context("run dpkg")?;
    relocate::relocate_scripts(paths, Some(started));
    Ok(status.code().unwrap_or(128))
}

fn prepend(cmd: &mut Command, name: &str, first: &Path) {
    let mut value = first.as_os_str().to_owned();
    if let Some(old) = std::env::var_os(name).filter(|v| !v.is_empty()) {
        value.push(OsStr::new(":"));
        value.push(old);
    }
    cmd.env(name, value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn caller_supplied_roots_are_dropped() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("my pkg_1.deb"), "").unwrap();
        let got = rewrite_args(
            &os(&[
                "--root=/x",
                "--admindir",
                "/y",
                "--unpack",
                "my pkg_1.deb",
                "/abs.deb",
                "xfce4",
            ]),
            d.path(),
        );
        let abs = d.path().join("my pkg_1.deb");
        assert_eq!(
            got,
            os(&["--unpack", abs.to_str().unwrap(), "/abs.deb", "xfce4"])
        );
    }

    #[test]
    fn runs_real_dpkg_and_relocates_new_scripts() {
        let d = tempfile::tempdir().unwrap();
        let p = AppPaths::new(d.path().join("files"), "/c", "/n");
        let script = p.prefix().join("var/lib/dpkg/info/x.postinst");
        // Stand-in for dpkg: records its arguments and "unpacks" a maintainer script.
        let fake = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\" > {0}/args\nmkdir -p {1}\nprintf '#!/data/data/com.termux/files/usr/bin/sh\\n' > {2}\nchmod 755 {2}\nexit 7\n",
            d.path().display(), script.parent().unwrap().display(), script.display()
        );
        fsutil::write(&p.bin().join("dpkg.real"), fake).unwrap();
        fs::set_permissions(p.bin().join("dpkg.real"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(run(&p, &os(&["--configure", "-a"])).unwrap(), 7);
        let args = fs::read_to_string(d.path().join("args")).unwrap();
        let lines: Vec<_> = args.lines().collect();
        assert_eq!(lines[0], p.prefix().to_str().unwrap());
        assert!(lines.contains(&format!("--root={}", p.dpkg_root().display()).as_str()));
        assert_eq!(&lines[lines.len() - 2..], ["--configure", "-a"]);
        assert_eq!(
            fs::read_to_string(script).unwrap(),
            format!("#!{}/bin/sh\n", p.prefix().display())
        );
    }

    #[test]
    fn take_over_handles_first_install_upgrade_and_old_wrapper() {
        let d = tempfile::tempdir().unwrap();
        let (prog, real, helper) = (
            d.path().join("dpkg"),
            d.path().join("dpkg.real"),
            d.path().join("h"),
        );
        fs::write(&prog, "v1").unwrap();
        take_over(&prog, &real, &helper).unwrap();
        take_over(&prog, &real, &helper).unwrap();
        assert_eq!(fs::read(&real).unwrap(), b"v1");
        // The package manager replaced our link with a newer binary.
        fs::remove_file(&prog).unwrap();
        fs::write(&prog, "v2").unwrap();
        take_over(&prog, &real, &helper).unwrap();
        assert_eq!(fs::read(&real).unwrap(), b"v2");
        // Shell wrapper left by DroidDesk 1.x must not replace the real binary.
        fs::remove_file(&prog).unwrap();
        fs::write(&prog, "#!/system/bin/sh\nexport PATH").unwrap();
        take_over(&prog, &real, &helper).unwrap();
        assert_eq!(fs::read(&real).unwrap(), b"v2");
        assert_eq!(fs::read_link(&prog).unwrap(), helper);
    }
}
