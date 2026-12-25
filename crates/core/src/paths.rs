// SPDX-License-Identifier: GPL-3.0-only
//! Every on-device location in one place. Names match the Flutter release, so existing
//! installations keep working after the upgrade.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    /// `Context.getFilesDir()`
    pub files: PathBuf,
    /// `Context.getCacheDir()`
    pub cache: PathBuf,
    /// `ApplicationInfo.nativeLibraryDir`, the only place executables ship in.
    pub native_lib: PathBuf,
}

impl AppPaths {
    pub fn new(
        files: impl Into<PathBuf>,
        cache: impl Into<PathBuf>,
        native_lib: impl Into<PathBuf>,
    ) -> Self {
        Self {
            files: files.into(),
            cache: cache.into(),
            native_lib: native_lib.into(),
        }
    }

    pub fn prefix(&self) -> PathBuf {
        self.files.join("usr")
    }
    pub fn bin(&self) -> PathBuf {
        self.files.join("usr/bin")
    }
    pub fn lib(&self) -> PathBuf {
        self.files.join("usr/lib")
    }
    pub fn home(&self) -> PathBuf {
        self.files.join("home")
    }
    /// Shared with the X server process: clients resolve `/tmp/.X11-unix/X0` here.
    pub fn tmp(&self) -> PathBuf {
        self.files.join("tmp")
    }
    pub fn x11_socket_dir(&self) -> PathBuf {
        self.files.join("tmp/.X11-unix")
    }
    /// Exists while a session of the root filesystem runs, and after one that was cut off.
    pub fn session_pid_file(&self) -> PathBuf {
        self.files.join("tmp/chroot-session.pid")
    }
    /// Held by the helper while it changes packages of the root filesystem.
    pub fn package_lock(&self) -> PathBuf {
        self.files.join("tmp/packages.lock")
    }
    /// Appears when the user cancels the operation `id` of the root helper.
    pub fn cancel_file(&self, id: &str) -> PathBuf {
        self.files.join("tmp").join(format!("cancel-{id}"))
    }
    pub fn dpkg_root(&self) -> PathBuf {
        self.files.join("dpkgroot")
    }
    pub fn rootfs(&self) -> PathBuf {
        self.files.join("rootfs")
    }
    pub fn downloads(&self) -> PathBuf {
        self.files.join("downloads")
    }
    pub fn snapshots(&self) -> PathBuf {
        self.files.join("snapshots")
    }
    pub fn updates(&self) -> PathBuf {
        self.cache.join("updates")
    }
    pub fn icons(&self) -> PathBuf {
        self.cache.join("linux-icons")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.files.join("droiddesk.json")
    }
    /// Multi-call helper executable, packaged as a native library so Android installs it.
    pub fn helper(&self) -> PathBuf {
        self.native_lib.join("libdroiddesk_helper.so")
    }
    pub fn hook(&self) -> PathBuf {
        self.native_lib.join("libdroiddesk_hook.so")
    }
    pub fn close_range_shim(&self) -> PathBuf {
        self.native_lib.join("libdroiddesk_close_range.so")
    }
    pub fn launch_shim(&self) -> PathBuf {
        self.native_lib.join("libdroiddesk_launch.so")
    }

    pub fn bootstrap_marker(&self) -> PathBuf {
        self.files.join(".bootstrap_extracted")
    }
    pub fn native_desktop_marker(&self) -> PathBuf {
        self.files.join("usr/.de_installed")
    }
    pub fn chroot_desktop_marker(&self) -> PathBuf {
        self.files.join("rootfs/.chroot_de_installed")
    }
    pub fn distro_file(&self) -> PathBuf {
        self.files.join("distro.conf")
    }

    /// Maps an absolute path inside the Termux build prefix (as printed by dpkg) onto ours.
    pub fn relocate(&self, termux_path: &str) -> Option<PathBuf> {
        if let Some(rest) = termux_path.strip_prefix(crate::TERMUX_PREFIX) {
            return Some(join_rest(&self.prefix(), rest));
        }
        termux_path
            .strip_prefix(crate::TERMUX_HOME)
            .map(|rest| join_rest(&self.home(), rest))
    }
}

fn join_rest(base: &Path, rest: &str) -> PathBuf {
    let rest = rest.trim_start_matches('/');
    if rest.is_empty() {
        base.to_path_buf()
    } else {
        base.join(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relocates_termux_paths() {
        let p = AppPaths::new("/f", "/c", "/n");
        assert_eq!(
            p.relocate("/data/data/com.termux/files/usr/share/x.desktop"),
            Some("/f/usr/share/x.desktop".into())
        );
        assert_eq!(
            p.relocate("/data/data/com.termux/files/usr"),
            Some("/f/usr".into())
        );
        assert_eq!(
            p.relocate("/data/data/com.termux/files/home/a"),
            Some("/f/home/a".into())
        );
        assert_eq!(p.relocate("/usr/share/x"), None);
    }
}
