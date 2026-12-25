// SPDX-License-Identifier: GPL-3.0-only
//! Disk usage of the Linux runtime.
use droiddesk_core::{fsutil::disk_usage, Error, Result};
use std::path::Path;

pub use droiddesk_linux::snapshot::{display_date, display_stamp};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StorageInfo {
    pub device_free: u64,
    pub device_total: u64,
    /// Linux system without the package cache.
    pub system: u64,
    pub home: u64,
    pub cache: u64,
    pub packages: usize,
}

pub fn device_space(path: &Path) -> Result<(u64, u64)> {
    let s = rustix::fs::statvfs(path).map_err(|e| Error::io("statvfs", e.into()))?;
    Ok((s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize))
}

/// `root` is the prefix or root filesystem; `var` its `var` directory.
pub fn measure(files: &Path, root: &Path, home: &Path, var: &Path, packages: usize) -> StorageInfo {
    let (device_free, device_total) = device_space(files).unwrap_or_default();
    // What `apt-get clean` deletes. The package lists are needed for the store.
    let cache = disk_usage(&var.join("cache/apt/archives"));
    let home_size = disk_usage(home);
    let nested = if home.starts_with(root) { home_size } else { 0 };
    StorageInfo {
        device_free,
        device_total,
        system: disk_usage(root).saturating_sub(cache + nested),
        home: home_size,
        cache,
        packages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use droiddesk_core::fsutil::write;

    #[test]
    fn parts_do_not_overlap() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("rootfs");
        for (f, kb) in [
            ("usr/bin/x", 100),
            ("root/doc", 40),
            ("var/cache/apt/archives/a.deb", 200),
        ] {
            write(&root.join(f), vec![7u8; kb * 1024]).unwrap();
        }
        let s = measure(d.path(), &root, &root.join("root"), &root.join("var"), 3);
        assert!(s.cache >= 200 * 1024 && s.home >= 40 * 1024);
        assert!((100 * 1024..140 * 1024).contains(&s.system), "{s:?}");
        assert!(s.device_total > s.device_free && s.packages == 3);
    }
}
