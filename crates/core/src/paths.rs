// SPDX-License-Identifier: GPL-3.0-only
//! Every on-device location in one place.
use std::path::PathBuf;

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

    /// The Ubuntu system. Folders of 1.x and 2.x have other names and are never written to.
    pub fn ubuntu(&self) -> PathBuf {
        self.files.join("ubuntu")
    }
    /// Home folder of the Linux user, `/root` inside Ubuntu.
    pub fn home(&self) -> PathBuf {
        self.files.join("ubuntu/root")
    }
    /// Shared with the X server process, which puts its socket below it.
    pub fn tmp(&self) -> PathBuf {
        self.files.join("tmp")
    }
    pub fn x11_socket_dir(&self) -> PathBuf {
        self.files.join("tmp/.X11-unix")
    }
    /// `/tmp` inside Ubuntu. Short, because socket names below it may have 107 characters.
    pub fn ubuntu_tmp(&self) -> PathBuf {
        self.files.join("tmp/u")
    }
    /// Files that stand in for those of `/proc` which Android hides from apps.
    pub fn stand_ins(&self) -> PathBuf {
        self.files.join("proc")
    }
    /// Names the PRoot process of the session. Left behind by one that was cut off.
    pub fn session_pid_file(&self) -> PathBuf {
        self.files.join("tmp/session.pid")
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
    pub fn proot(&self) -> PathBuf {
        self.native_lib.join("libproot.so")
    }
    pub fn proot_loader(&self) -> PathBuf {
        self.native_lib.join("libproot-loader.so")
    }
    pub fn launch_client(&self) -> PathBuf {
        self.native_lib.join("libdroiddesk_launch.so")
    }
    /// Mesa's Vulkan driver for Adreno, a library for Ubuntu.
    pub fn turnip(&self) -> PathBuf {
        self.native_lib.join("libdroiddesk_turnip.so")
    }
    /// Written when a desktop is installed completely. Holds its name.
    pub fn desktop_marker(&self) -> PathBuf {
        self.files.join("ubuntu/etc/droiddesk-desktop")
    }
}
