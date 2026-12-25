// SPDX-License-Identifier: GPL-3.0-only
//! Small filesystem helpers used by several crates.
use crate::{IoContext, Result};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Writes through a temporary sibling and renames, so readers never see half a file.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).context(format!("create {}", parent.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.context(format!("write {}", path.display()))
}

/// Creates parents and writes a file.
pub fn write(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context(format!("create {}", parent.display()))?;
    }
    fs::write(path, data).context(format!("write {}", path.display()))
}

/// Swaps in new contents while keeping the permission bits. Uses a rename, so a program that
/// is currently running from `path` keeps its old inode instead of failing with ETXTBSY.
pub fn replace_contents(path: &Path, data: &[u8]) -> Result<()> {
    let mode = fs::metadata(path)
        .context(format!("stat {}", path.display()))?
        .permissions();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.dd-new"));
    let result = fs::write(&tmp, data)
        .and_then(|_| fs::set_permissions(&tmp, mode))
        .and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.context(format!("replace {}", path.display()))
}

/// Makes a rename or a new name in `dir` survive a sudden loss of power.
pub fn sync_dir(dir: &Path) -> Result<()> {
    fs::File::open(dir)
        .and_then(|d| d.sync_all())
        .context(format!("sync {}", dir.display()))
}

pub fn set_mode(path: &Path, mode: u32) -> Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .context(format!("chmod {}", path.display()))
}

pub fn is_executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
}

/// True for anything at `path`, including dangling symlinks.
pub fn lexists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Removes a file, symlink or directory tree. Missing paths are fine. Never follows symlinks.
pub fn remove_any(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(crate::Error::io(format!("stat {}", path.display()), e)),
        Ok(m) if m.is_dir() => fs::remove_dir_all(path)
            .or_else(|_| {
                // Folders of the user that may not be written to, such as Go's module cache.
                make_writable(path);
                fs::remove_dir_all(path)
            })
            .context(format!("remove {}", path.display())),
        Ok(_) => fs::remove_file(path).context(format!("remove {}", path.display())),
    }
}

fn make_writable(dir: &Path) {
    let _ = set_mode(dir, 0o700);
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            make_writable(&entry.path());
        }
    }
}

/// Points `link` at `target`, replacing whatever was there.
pub fn replace_symlink(target: &Path, link: &Path) -> Result<()> {
    if fs::read_link(link).is_ok_and(|t| t == target) {
        return Ok(());
    }
    remove_any(link)?;
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).context(format!("create {}", parent.display()))?;
    }
    symlink(target, link).context(format!("symlink {}", link.display()))
}

/// Depth-first walk over regular files. Symlinks are reported to nobody and never followed.
pub fn walk_files(root: &Path, visit: &mut dyn FnMut(&Path, &fs::Metadata)) {
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if let Ok(entries) = fs::read_dir(&path) {
                stack.extend(entries.flatten().map(|e| e.path()));
            }
        } else if meta.is_file() {
            visit(&path, &meta);
        }
    }
}

/// Allocated bytes below `root`, counting hard-linked files once (like `du`).
pub fn disk_usage(root: &Path) -> u64 {
    let mut seen = std::collections::HashSet::new();
    let mut total = 0;
    walk_files(root, &mut |_, meta| {
        if meta.nlink() == 1 || seen.insert((meta.dev(), meta.ino())) {
            total += meta.blocks() * 512;
        }
    });
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a/b.json");
        write_atomic(&f, b"1").unwrap();
        write_atomic(&f, b"22").unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"22");
        assert_eq!(fs::read_dir(f.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn remove_any_does_not_follow_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("precious");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("x"), "x").unwrap();
        let link = d.path().join("link");
        symlink(&target, &link).unwrap();
        remove_any(&link).unwrap();
        assert!(target.join("x").exists() && !lexists(&link));
        remove_any(&d.path().join("missing")).unwrap();
    }

    #[test]
    fn replace_symlink_replaces_directories() {
        let d = tempfile::tempdir().unwrap();
        let link = d.path().join("l");
        fs::create_dir(&link).unwrap();
        replace_symlink(Path::new("/a"), &link).unwrap();
        replace_symlink(Path::new("/b"), &link).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("/b"));
    }

    #[test]
    fn disk_usage_counts_hard_links_once() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a"), vec![1u8; 64 * 1024]).unwrap();
        let one = disk_usage(d.path());
        fs::hard_link(d.path().join("a"), d.path().join("b")).unwrap();
        assert_eq!(disk_usage(d.path()), one);
        assert!(one >= 64 * 1024);
    }
}
