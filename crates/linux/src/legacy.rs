// SPDX-License-Identifier: GPL-3.0-only
//! Linux systems of DroidDesk 1.x and 2.x that are still on the phone.
//!
//! They are not used and not changed. The user can have the files of the old home folder copied
//! into Ubuntu, and can delete a system that belongs to the app.
use crate::snapshot::free_name;
use droiddesk_core::{fsutil, Error, IoContext, Progress, Result};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Ubuntu or Kali, installed with root. Its files belong to root, so an ordinary app can
    /// neither open all of them nor delete them.
    Rooted,
    /// Termux programs without root.
    Termux,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldSystem {
    pub kind: Kind,
    pub home: PathBuf,
    /// Whether the app may look into the home folder.
    pub readable: bool,
}

fn has_content(dir: &Path) -> bool {
    match fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_some(),
        // There, but closed to us.
        Err(e) => e.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

pub fn find(files: &Path) -> Vec<OldSystem> {
    let mut found = vec![];
    for (kind, folder, home) in [
        (Kind::Rooted, "rootfs", "rootfs/root"),
        (Kind::Termux, "usr", "home"),
    ] {
        if has_content(&files.join(folder))
            || (kind == Kind::Termux && has_content(&files.join(home)))
        {
            let home = files.join(home);
            found.push(OldSystem {
                kind,
                readable: fs::read_dir(&home).is_ok(),
                home,
            });
        }
    }
    found
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    /// Name of the new folder in the home directory.
    pub folder: String,
    pub files: usize,
    /// What could not be read, relative to the old home folder.
    pub skipped: Vec<String>,
}

/// Copies the old home folder into a new folder of `home`. Changes nothing in the old one.
pub fn bring_over(old: &OldSystem, home: &Path, progress: &dyn Progress) -> Result<Copied> {
    if !old.readable {
        return Err(Error::NotReady(
            "These files belong to root, and an app without root cannot open them. Restore a snapshot instead, if you have one.".into(),
        ));
    }
    let base = match old.kind {
        Kind::Rooted => "DroidDesk-root",
        Kind::Termux => "DroidDesk-2",
    };
    fs::create_dir_all(home).context("create the home directory")?;
    let staging = home.with_file_name(".droiddesk-import");
    fsutil::remove_any(&staging)?;
    let mut done = Copied::default();
    let result = copy(&old.home, &staging, &old.home, &mut done, progress);
    let result = result.and_then(|()| {
        fsutil::sync_dir(&staging)?;
        done.folder = free_name(home, base)?;
        fs::rename(&staging, home.join(&done.folder)).context("put the files in place")
    });
    if let Err(e) = result {
        fsutil::remove_any(&staging)?;
        return Err(e);
    }
    Ok(done)
}

fn copy(
    from: &Path,
    to: &Path,
    top: &Path,
    done: &mut Copied,
    progress: &dyn Progress,
) -> Result<()> {
    let skip = |done: &mut Copied, path: &Path| {
        let name = path.strip_prefix(top).unwrap_or(path);
        done.skipped.push(name.display().to_string());
    };
    let Ok(entries) = fs::read_dir(from) else {
        skip(done, from);
        return Ok(());
    };
    fs::create_dir(to).context(format!("create {}", to.display()))?;
    for entry in entries.flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let Ok(meta) = fs::symlink_metadata(&source) else {
            skip(done, &source);
            continue;
        };
        if meta.is_dir() {
            copy(&source, &target, top, done, progress)?;
        } else if meta.is_symlink() {
            let link = fs::read_link(&source).context(format!("read {}", source.display()))?;
            std::os::unix::fs::symlink(link, &target)
                .context(format!("link {}", target.display()))?;
        } else if meta.is_file() {
            let Ok(mut reader) = fs::File::open(&source) else {
                skip(done, &source);
                continue;
            };
            let mut writer =
                fs::File::create(&target).context(format!("create {}", target.display()))?;
            std::io::copy(&mut reader, &mut writer)
                .context(format!("copy {}", source.display()))?;
            let mode = meta.mode() & 0o777 | 0o600;
            fs::set_permissions(&target, fs::Permissions::from_mode(mode))
                .context(format!("chmod {}", target.display()))?;
            if let Ok(time) = meta.modified() {
                let _ = writer.set_modified(time);
            }
            done.files += 1;
            if done.files.is_multiple_of(100) {
                progress.step(0.5, &format!("Copying your files: {}", done.files));
            }
        }
    }
    if let Ok(meta) = fs::metadata(from) {
        fsutil::set_mode(to, meta.mode() & 0o777 | 0o700)?;
    }
    Ok(())
}

/// Deletes an old system with its home folder. Only after the user confirmed it.
pub fn delete(files: &Path, kind: Kind) -> Result<()> {
    if kind == Kind::Rooted {
        return Err(Error::NotReady(
            "This system belongs to root. An app without root cannot delete it.".into(),
        ));
    }
    for name in ["usr", "home", "dpkgroot", ".bootstrap_extracted"] {
        fsutil::remove_any(&files.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use droiddesk_core::NoProgress;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn old_files_are_copied_and_stay() {
        let d = tempfile::tempdir().unwrap();
        let files = d.path();
        assert!(find(files).is_empty());
        let old = files.join("home");
        fsutil::write(&old.join("work/thesis.txt"), "important").unwrap();
        fsutil::write(&old.join(OsStr::from_bytes(b"caf\xe9")), "latin").unwrap();
        fsutil::write(&old.join(".ssh/id"), "key").unwrap();
        fsutil::set_mode(&old.join(".ssh/id"), 0o600).unwrap();
        fsutil::set_mode(&old.join(".ssh"), 0o700).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", old.join("link")).unwrap();
        fsutil::write(&files.join("usr/bin/bash"), "x").unwrap();
        let system = find(files).pop().unwrap();
        assert!(system.kind == Kind::Termux && system.readable);

        let home = files.join("ubuntu/root");
        let first = bring_over(&system, &home, &NoProgress).unwrap();
        let again = bring_over(&system, &home, &NoProgress).unwrap();
        assert_eq!(
            (first.folder.as_str(), again.folder.as_str()),
            ("DroidDesk-2", "DroidDesk-2-2")
        );
        assert_eq!((first.files, first.skipped.len()), (3, 0));
        let new = home.join("DroidDesk-2");
        assert_eq!(fs::read(new.join("work/thesis.txt")).unwrap(), b"important");
        assert_eq!(
            fs::read(new.join(OsStr::from_bytes(b"caf\xe9"))).unwrap(),
            b"latin"
        );
        assert_eq!(
            fs::read_link(new.join("link")).unwrap(),
            Path::new("/etc/passwd")
        );
        let mode = |p: &str| fs::metadata(new.join(p)).unwrap().mode() & 0o7777;
        assert_eq!((mode(".ssh"), mode(".ssh/id")), (0o700, 0o600));
        assert!(old.join("work/thesis.txt").exists(), "the original stays");

        delete(files, Kind::Termux).unwrap();
        assert!(find(files).is_empty() && new.join(".ssh/id").exists());
    }

    #[test]
    fn a_rooted_system_is_reported_and_never_touched() {
        let d = tempfile::tempdir().unwrap();
        let files = d.path();
        fsutil::write(&files.join("rootfs/root/a"), "x").unwrap();
        let system = find(files).pop().unwrap();
        assert_eq!(system.kind, Kind::Rooted);
        assert!(delete(files, Kind::Rooted).is_err());
        assert!(files.join("rootfs/root/a").exists());
        let closed = OldSystem {
            readable: false,
            ..system
        };
        let error = bring_over(&closed, &files.join("ubuntu/root"), &NoProgress);
        assert!(error.unwrap_err().to_string().contains("snapshot"));
        assert!(!files.join("ubuntu").exists());
    }
}
