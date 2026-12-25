// SPDX-License-Identifier: GPL-3.0-only
//! The optional PRoot Debian container of the native runtime.
use crate::aside::{self, State};
use crate::{desktop_entry::DesktopEntry, elf};
use droiddesk_core::{fsutil, AppPaths, IoContext, Result};
use droiddesk_process::CommandSpec;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Commands offered in the user's terminal; each is a link to the helper.
pub const COMMANDS: &[&str] = &["start-debian", "debian-apps"];

const BASE: &str = "var/lib/proot-distro";

/// Root filesystem locations of current and legacy proot-distro releases.
fn rootfs_candidates(paths: &AppPaths) -> [PathBuf; 2] {
    let base = paths.prefix().join(BASE);
    [
        base.join("containers/debian/rootfs"),
        base.join("installed-rootfs/debian"),
    ]
}

pub fn rootfs(paths: &AppPaths) -> Option<PathBuf> {
    rootfs_candidates(paths).into_iter().find(|r| {
        // `etc/os-release` is a link into usr/lib and may dangle from the outside.
        r.join("usr/lib/os-release").exists() || fsutil::lexists(&r.join("etc/os-release"))
    })
}

pub fn is_installed(paths: &AppPaths) -> bool {
    rootfs(paths).is_some() && paths.bin().join("proot-distro").exists()
}

/// Exists while proot-distro unpacks. Only what lies there under this mark is ours to remove.
fn unpacking(paths: &AppPaths) -> PathBuf {
    paths.prefix().join(BASE).join(".droiddesk-unpacking")
}

/// Runs `install` with a free place to unpack to, and clears up after it if it fails. A
/// container that is there but looks damaged is moved aside, because it may hold files.
pub fn unpack(paths: &AppPaths, install: impl FnOnce() -> Result<()>) -> Result<()> {
    let base = paths.prefix().join(BASE);
    let places = ["containers/debian", "installed-rootfs/debian"].map(|p| base.join(p));
    let clear = || places.iter().try_for_each(|p| fsutil::remove_any(p));
    if unpacking(paths).exists() {
        clear()?;
    }
    for place in &places {
        if aside::state(place, |_| false)? == State::Unusable {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let kept =
                place.with_file_name(format!("debian-previous-{}", crate::snapshot::stamp(now)));
            std::fs::rename(place, &kept).context("set the old Debian aside")?;
            log::warn!("kept a damaged Debian as {}", kept.display());
        }
    }
    fsutil::write_atomic(&unpacking(paths), b"")?;
    let result = install();
    if result.is_err() {
        clear()?;
    }
    fsutil::remove_any(&unpacking(paths))?;
    result
}

pub fn clear_download_cache(paths: &AppPaths) -> Result<()> {
    let base = paths.prefix().join(BASE);
    fsutil::remove_any(&base.join("dlcache"))?;
    fsutil::remove_any(&base.join("cache"))
}

/// The proot package ships with Termux's library path compiled in.
pub fn relocate_proot(paths: &AppPaths) -> Result<bool> {
    let proot = paths.bin().join("proot");
    if proot.is_file() {
        elf::patch_file(&proot, &paths.lib())
    } else {
        Ok(false)
    }
}

/// `proot-distro login debian` with our X socket and loader, followed by `command`.
pub fn login(paths: &AppPaths, base_env: &droiddesk_process::Env, command: &[&str]) -> CommandSpec {
    let tmp = paths.tmp().display().to_string();
    let loader = paths.prefix().join("libexec/proot");
    CommandSpec::new(paths.bin().join("proot-distro"))
        .args(["login", "debian", "--bind"])
        .arg(format!("{tmp}:/tmp"))
        .arg("--env")
        .arg(format!("PROOT_TMP_DIR={tmp}/proot"))
        .arg("--env")
        .arg(format!("PROOT_LOADER={}", loader.join("loader").display()))
        .arg("--env")
        .arg(format!(
            "PROOT_LOADER_32={}",
            loader.join("loader32").display()
        ))
        .args(["--", "env", "DISPLAY=:0", "TERM=xterm-256color"])
        .args(command.iter().copied())
        .envs(base_env)
        .cwd(paths.home())
}

/// Visible GUI applications inside the container, as (name, command).
pub fn gui_apps(paths: &AppPaths) -> Vec<(String, String)> {
    let Some(root) = rootfs(paths) else {
        return vec![];
    };
    let mut apps: Vec<(String, String)> =
        ["usr/share/applications", "usr/local/share/applications"]
            .iter()
            .flat_map(|d| crate::desktop_entry::list(&root.join(d)))
            .filter_map(|f| DesktopEntry::read(&f))
            .filter(|e| !e.is_hidden())
            .filter_map(|e| Some((e.get("Name")?.to_owned(), e.get("Exec")?.to_owned())))
            .collect();
    apps.sort_by_key(|(name, _)| name.to_lowercase());
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_both_layouts_and_lists_apps() {
        for layout in ["containers/debian/rootfs", "installed-rootfs/debian"] {
            let d = tempfile::tempdir().unwrap();
            let p = AppPaths::new(d.path(), "/c", "/n");
            assert!(!is_installed(&p));
            let root = p.prefix().join(BASE).join(layout);
            fsutil::write(&root.join("etc/os-release"), "ID=debian").unwrap();
            fsutil::write(&p.bin().join("proot-distro"), "").unwrap();
            assert!(is_installed(&p));
            let apps = root.join("usr/share/applications");
            fsutil::write(
                &apps.join("b.desktop"),
                "[Desktop Entry]\nName=zeta\nExec=z\n",
            )
            .unwrap();
            fsutil::write(
                &apps.join("a.desktop"),
                "[Desktop Entry]\nName=Alpha\nExec=a\n",
            )
            .unwrap();
            fsutil::write(
                &apps.join("h.desktop"),
                "[Desktop Entry]\nName=Hidden\nExec=h\nNoDisplay=true\n",
            )
            .unwrap();
            let names: Vec<_> = gui_apps(&p).into_iter().map(|a| a.0).collect();
            assert_eq!(names, ["Alpha", "zeta"]);
        }
    }

    #[test]
    fn only_its_own_leftovers_are_removed() {
        let d = tempfile::tempdir().unwrap();
        let p = AppPaths::new(d.path(), "/c", "/n");
        let root = p.prefix().join(BASE).join("installed-rootfs/debian");
        let fail = |file: &str| {
            fsutil::write(&root.join(file), "x").unwrap();
            Err(droiddesk_core::Error::other("no network"))
        };
        assert!(unpack(&p, || fail("half")).is_err());
        assert!(!root.exists() && !unpacking(&p).exists());
        // Ended by Android in the middle: the mark tells that it was never finished.
        fsutil::write(&root.join("half"), "x").unwrap();
        fsutil::write(&unpacking(&p), "").unwrap();
        unpack(&p, || {
            assert!(!root.exists());
            fsutil::write(&root.join("etc/os-release"), "ID=debian")
        })
        .unwrap();
        assert!(rootfs(&p).is_some() && !unpacking(&p).exists());
        // A finished container that was damaged later.
        std::fs::remove_file(root.join("etc/os-release")).unwrap();
        fsutil::write(&root.join("root/thesis"), "mine").unwrap();
        assert!(unpack(&p, || fail("half")).is_err());
        let kept = std::fs::read_dir(root.parent().unwrap())
            .unwrap()
            .flatten()
            .next()
            .unwrap()
            .path();
        assert_eq!(std::fs::read(kept.join("root/thesis")).unwrap(), b"mine");
    }
}
