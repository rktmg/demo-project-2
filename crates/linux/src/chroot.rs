// SPDX-License-Identifier: GPL-3.0-only
//! Entering the root filesystem. Runs as root inside the helper process.
//!
//! Every entry gets its own mount namespace. The mounts vanish with the last process in it, so
//! nothing is left behind in Android's namespace after a crash, and deleting the root
//! filesystem can never reach the device's real `/dev`. Later commands join the namespace of
//! the running session to share its `/tmp` and D-Bus socket.
use droiddesk_core::{Error, IoContext, Result};
use rustix::mount::{
    mount, mount_bind, mount_change, unmount, MountFlags, MountPropagationFlags, UnmountFlags,
};
use rustix::thread::{move_into_link_name_space, LinkNameSpaceType, UnshareFlags};
use std::ffi::CStr;
use std::fs;
use std::os::fd::AsFd;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

/// Shim that answers ENOSYS for close_range(2) on kernels that mishandle it.
pub const CLOSE_RANGE_SHIM: &str = "/usr/local/lib/libdroiddesk-close-range.so";
/// Client that asks the Android side to open an app.
pub const LAUNCH_CLIENT: &str = "/usr/local/bin/droiddesk-launch";

fn sys<T>(what: String, r: rustix::io::Result<T>) -> Result<T> {
    r.map_err(|e| Error::io(what, e.into()))
}

/// Mount points of this process strictly below `root`, deepest first.
pub fn mounts_below(root: &Path) -> Vec<PathBuf> {
    parse_mounts(
        &fs::read_to_string("/proc/self/mountinfo").unwrap_or_default(),
        root,
    )
}

fn parse_mounts(mountinfo: &str, root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = mountinfo
        .lines()
        .filter_map(|l| l.split(' ').nth(4))
        .map(|p| {
            PathBuf::from(
                p.replace("\\040", " ")
                    .replace("\\011", "\t")
                    .replace("\\134", "\\"),
            )
        })
        .filter(|p| p.starts_with(root) && p != root)
        .collect();
    found.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    found
}

fn resolved(root: &Path) -> PathBuf {
    fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

/// Detaches mounts that DroidDesk 1.x left in the shared namespace.
pub fn detach_leftovers(root: &Path) -> usize {
    let mounts = mounts_below(&resolved(root));
    mounts
        .iter()
        .filter(|m| unmount(m.as_path(), UnmountFlags::DETACH).is_ok())
        .count()
}

/// Guard before recursive deletion: with /dev bound inside, `remove_dir_all` would eat it.
pub fn assert_no_mounts_below(root: &Path) -> Result<()> {
    match mounts_below(&resolved(root)).first() {
        None => Ok(()),
        Some(m) => Err(Error::NotReady(format!(
            "{} is still mounted; stop the desktop first",
            m.display()
        ))),
    }
}

fn mount_point(root: &Path, name: &str) -> Result<PathBuf> {
    let path = root.join(name);
    droiddesk_security::ensure_no_symlink_parents(root, &path)?;
    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
        droiddesk_core::fsutil::remove_any(&path)?;
    }
    fs::create_dir_all(&path).context(format!("create {}", path.display()))?;
    Ok(path)
}

/// Creates a private mount namespace and mounts everything a desktop needs below `root`.
fn build_namespace(root: &Path, x11_dir: &Path) -> Result<()> {
    // SAFETY-relevant note: only the mount namespace is unshared, never the file table, which is
    // what the deprecation of the safe wrapper is about.
    #[allow(deprecated)]
    sys(
        "unshare mounts".into(),
        rustix::thread::unshare(UnshareFlags::NEWNS),
    )?;
    sys(
        "make mounts private".into(),
        mount_change(
            "/",
            MountPropagationFlags::PRIVATE | MountPropagationFlags::REC,
        ),
    )?;
    for mounted in mounts_below(root) {
        // Inherited 1.x leftovers would hide the fresh mounts.
        let _ = unmount(mounted.as_path(), UnmountFlags::DETACH);
    }
    for name in ["dev", "proc", "sys"] {
        let target = mount_point(root, name)?;
        sys(
            format!("bind /{name}"),
            mount_bind(format!("/{name}"), &target),
        )?;
    }
    let none: Option<&CStr> = None;
    let safe = MountFlags::NOSUID | MountFlags::NODEV;
    for (name, mode) in [("run", 0o755), ("tmp", 0o1777)] {
        let target = mount_point(root, name)?;
        sys(
            format!("mount /{name}"),
            mount("tmpfs", &target, "tmpfs", safe, none),
        )?;
        fs::set_permissions(&target, fs::Permissions::from_mode(mode))
            .context(format!("chmod /{name}"))?;
    }
    // The bound /dev is the device's own, so only add what is missing there.
    let dev = root.join("dev");
    for (name, fs_type) in [("pts", "devpts"), ("shm", "tmpfs")] {
        let target = dev.join(name);
        if fs::create_dir_all(&target).is_ok() {
            if let Err(e) = mount(fs_type, &target, fs_type, MountFlags::NOSUID, none) {
                log::warn!("mount /dev/{name}: {e}");
            }
        }
    }
    for (name, target) in [
        ("fd", "/proc/self/fd"),
        ("stdin", "/proc/self/fd/0"),
        ("stdout", "/proc/self/fd/1"),
        ("stderr", "/proc/self/fd/2"),
    ] {
        let link = dev.join(name);
        if fs::symlink_metadata(&link).is_err() {
            let _ = symlink(target, &link);
        }
    }
    let runtime = root.join("tmp/runtime-root");
    fs::create_dir_all(&runtime).context("create runtime directory")?;
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700))
        .context("chmod runtime directory")?;
    let sockets = root.join("tmp/.X11-unix");
    fs::create_dir_all(&sockets).context("create X11 directory")?;
    sys("bind X11 sockets".into(), mount_bind(x11_dir, &sockets))
}

fn join_namespace(pid: i32) -> Result<()> {
    let file = fs::File::open(format!("/proc/{pid}/ns/mnt")).context("open session namespace")?;
    sys(
        "join session namespace".into(),
        move_into_link_name_space(file.as_fd(), Some(LinkNameSpaceType::Mount)),
    )
}

/// Moves the calling process into the root filesystem for good. The caller must still be
/// single-threaded; the kernel refuses to change the mount namespace otherwise.
pub fn enter(root: &Path, x11_dir: &Path, session: Option<i32>) -> Result<()> {
    if !crate::rootfs::is_ready(root) {
        return Err(Error::NotReady(
            "the Linux root filesystem is not installed".into(),
        ));
    }
    let root = resolved(root);
    match session {
        Some(pid) => join_namespace(pid)?,
        None => build_namespace(&root, &resolved(x11_dir))?,
    }
    sys("chroot".into(), rustix::process::chroot(&root))?;
    std::env::set_current_dir("/root")
        .or_else(|_| std::env::set_current_dir("/"))
        .context("enter /root")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mountinfo_parsing() {
        let info = "22 1 8:1 / / rw - ext4 /dev/x rw\n30 22 0:5 / /d/rootfs/dev rw - devtmpfs x rw\n31 30 0:6 / /d/rootfs/dev/pts rw - devpts x rw\n32 22 0:7 / /d/rootfs-other rw - tmpfs x rw\n33 22 0:8 / /d/rootfs/a\\040b rw - tmpfs x rw\n";
        assert_eq!(
            parse_mounts(info, Path::new("/d/rootfs")),
            [
                Path::new("/d/rootfs/dev/pts"),
                Path::new("/d/rootfs/dev"),
                Path::new("/d/rootfs/a b")
            ]
        );
        assert!(assert_no_mounts_below(Path::new("/nonexistent")).is_ok());
        assert!(assert_no_mounts_below(Path::new("/")).is_err());
    }
}
