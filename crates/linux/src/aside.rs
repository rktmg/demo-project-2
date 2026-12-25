// SPDX-License-Identifier: GPL-3.0-only
//! Linux systems that are kept although they are not in use.
//!
//! DroidDesk never deletes a Linux system on its own. When one cannot be used any more and the
//! user agrees to begin again, it is renamed beside the new one. The user can put it back, or
//! delete it after a question.
use crate::snapshot::stamp;
use droiddesk_core::{fsutil, Error, IoContext, Result, RuntimeMode};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MIDDLE: &str = "-previous-";

/// What is at the place of a Linux system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing, or an empty folder.
    Absent,
    Ready,
    /// Something, but not a system that can be started. It may still hold the user's files.
    Unusable,
}

impl State {
    pub fn id(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Ready => "ready",
            Self::Unusable => "unusable",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        [Self::Absent, Self::Ready, Self::Unusable]
            .into_iter()
            .find(|s| s.id() == id.trim())
    }
}

/// `ready` decides whether a system that exists can be used. Anything that cannot be looked at
/// is an error: "I cannot see it" must never be taken for "there is nothing".
pub fn state(root: &Path, ready: impl Fn(&Path) -> bool) -> Result<State> {
    let meta = match fs::symlink_metadata(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::Absent),
        other => other.context(format!("look at {}", root.display()))?,
    };
    if ready(root) {
        return Ok(State::Ready);
    }
    if !meta.is_dir() {
        return Ok(State::Unusable);
    }
    let mut entries = fs::read_dir(root).context(format!("look into {}", root.display()))?;
    Ok(if entries.next().is_none() {
        State::Absent
    } else {
        State::Unusable
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aside {
    /// Name of the folder, `rootfs-previous-20261225-093000`.
    pub name: String,
    pub mode: RuntimeMode,
    /// `YYYYMMDD-HHMMSS` in UTC.
    pub stamp: String,
}

fn folder(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::Chroot => "rootfs",
        RuntimeMode::Native => "usr",
    }
}

fn parse(name: &str) -> Option<Aside> {
    [RuntimeMode::Chroot, RuntimeMode::Native]
        .into_iter()
        .find_map(|mode| {
            let stamp = name.strip_prefix(folder(mode))?.strip_prefix(MIDDLE)?;
            droiddesk_security::is_stamp(stamp).then(|| Aside {
                name: name.into(),
                mode,
                stamp: stamp.into(),
            })
        })
}

/// Newest first.
pub fn list(files: &Path) -> Vec<Aside> {
    let names = fs::read_dir(files)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| parse(e.file_name().to_str()?));
    let mut all: Vec<_> = names.collect();
    all.sort_by(|a, b| b.stamp.cmp(&a.stamp).then(a.name.cmp(&b.name)));
    all
}

fn checked(files: &Path, name: &str, mode: RuntimeMode) -> Result<PathBuf> {
    match parse(name) {
        Some(a) if a.mode == mode && fsutil::lexists(&files.join(name)) => Ok(files.join(name)),
        _ => Err(Error::Invalid(format!("no such Linux system: {name}"))),
    }
}

/// Moves the system of `mode` out of the way and returns its new name; `None` if there was none.
pub fn set_aside(files: &Path, mode: RuntimeMode) -> Result<Option<String>> {
    let root = files.join(folder(mode));
    if !fsutil::lexists(&root) {
        return Ok(None);
    }
    crate::chroot::assert_no_mounts_below(&root)?;
    // Removes an empty folder and nothing else.
    if fs::remove_dir(&root).is_ok() {
        return Ok(None);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Two within one second must not meet: `rename` would replace an empty folder.
    let name = (now..)
        .map(|t| format!("{}{MIDDLE}{}", folder(mode), stamp(t)))
        .find(|n| !fsutil::lexists(&files.join(n)));
    let name = name.ok_or_else(|| Error::other("no free name"))?;
    fs::rename(&root, files.join(&name)).context("set the old Linux system aside")?;
    fsutil::sync_dir(files)?;
    Ok(Some(name))
}

/// Exchanges the system in use for an earlier one.
pub fn put_back(files: &Path, name: &str, mode: RuntimeMode) -> Result<()> {
    let old = checked(files, name, mode)?;
    let current = set_aside(files, mode)?;
    let root = files.join(folder(mode));
    if let Err(e) = fs::rename(&old, &root) {
        if let Some(current) = current {
            let _ = fs::rename(files.join(current), &root);
        }
        return Err(Error::io("put the Linux system back", e));
    }
    fsutil::sync_dir(files)
}

/// Deletes a system that was set aside. Only after the user confirmed it.
pub fn delete(files: &Path, name: &str, mode: RuntimeMode) -> Result<()> {
    let old = checked(files, name, mode)?;
    crate::chroot::assert_no_mounts_below(&old)?;
    fsutil::remove_any(&old)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_system_that_cannot_be_seen_is_not_absent() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("rootfs");
        let never = |_: &Path| false;
        assert_eq!(state(&root, never).unwrap(), State::Absent);
        fs::create_dir(&root).unwrap();
        assert_eq!(state(&root, never).unwrap(), State::Absent);
        fs::write(root.join("thesis"), "x").unwrap();
        assert_eq!(state(&root, never).unwrap(), State::Unusable);
        assert_eq!(state(&root, |_| true).unwrap(), State::Ready);
        // A link to a card that is not inserted now.
        let link = d.path().join("link");
        std::os::unix::fs::symlink("/nonexistent/linux", &link).unwrap();
        assert_eq!(state(&link, never).unwrap(), State::Unusable);
        if droiddesk_security::own_uid() != 0 {
            fs::set_permissions(&root, fs::Permissions::from_mode(0o0)).unwrap();
            assert!(state(&root, never).is_err());
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        }
        for s in [State::Absent, State::Ready, State::Unusable] {
            assert_eq!(State::from_id(s.id()), Some(s));
        }
    }

    #[test]
    fn systems_are_exchanged_and_never_lost() {
        let d = tempfile::tempdir().unwrap();
        let files = d.path();
        let note = |root: &str| fs::read_to_string(files.join(root).join("root/note")).unwrap();
        assert_eq!(set_aside(files, RuntimeMode::Chroot).unwrap(), None);
        fsutil::write(&files.join("rootfs/root/note"), "first").unwrap();
        let first = set_aside(files, RuntimeMode::Chroot).unwrap().unwrap();
        fsutil::write(&files.join("rootfs/root/note"), "second").unwrap();
        // Within the same second.
        let second = set_aside(files, RuntimeMode::Chroot).unwrap().unwrap();
        assert_ne!(first, second);
        assert_eq!(
            list(files).into_iter().map(|a| a.name).collect::<Vec<_>>(),
            [second.clone(), first.clone()]
        );
        put_back(files, &first, RuntimeMode::Chroot).unwrap();
        assert_eq!(
            (note("rootfs"), note(&second)),
            ("first".into(), "second".into())
        );
        put_back(files, &second, RuntimeMode::Chroot).unwrap();
        assert_eq!(note("rootfs"), "second");
        let left = list(files);
        assert_eq!((left.len(), note(&left[0].name)), (1, "first".into()));
        // An empty folder is no system.
        fs::remove_dir_all(files.join("rootfs")).unwrap();
        fs::create_dir(files.join("rootfs")).unwrap();
        assert_eq!(set_aside(files, RuntimeMode::Chroot).unwrap(), None);
    }

    #[test]
    fn only_systems_that_were_set_aside_can_be_deleted() {
        let d = tempfile::tempdir().unwrap();
        for f in [
            "rootfs/x",
            "home/x",
            "usr/x",
            "usr-previous-20261225-010203/x",
            "rootfs-previous-now/x",
        ] {
            fsutil::write(&d.path().join(f), "x").unwrap();
        }
        for bad in [
            "rootfs",
            "home",
            "usr",
            "",
            ".",
            "..",
            "rootfs-previous-now",
            "rootfs-previous-20261225-010203/../../home",
        ] {
            for mode in [RuntimeMode::Chroot, RuntimeMode::Native] {
                assert!(delete(d.path(), bad, mode).is_err(), "{bad}");
                assert!(put_back(d.path(), bad, mode).is_err(), "{bad}");
            }
        }
        let old = "usr-previous-20261225-010203";
        assert!(
            delete(d.path(), old, RuntimeMode::Chroot).is_err(),
            "belongs to the other runtime"
        );
        delete(d.path(), old, RuntimeMode::Native).unwrap();
        assert!(
            !d.path().join(old).exists()
                && d.path().join("usr/x").exists()
                && d.path().join("home/x").exists()
        );
    }
}
