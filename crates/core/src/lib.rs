// SPDX-License-Identifier: GPL-3.0-only
//! Shared vocabulary of DroidDesk: errors, paths, modes and progress reporting.
#![forbid(unsafe_code)]

pub mod fsutil;
pub mod paths;
pub mod text;

use serde::{Deserialize, Serialize};
use std::fmt;

pub use paths::AppPaths;

/// Application id. Kept identical to the Flutter release so an upgrade keeps user data.
pub const APP_ID: &str = "com.orailnoor.droiddesk";
/// Compile-time prefix baked into every Termux package.
pub const TERMUX_PREFIX: &str = "/data/data/com.termux/files/usr";
pub const TERMUX_HOME: &str = "/data/data/com.termux/files/home";
pub const TERMUX_FILES: &str = "/data/data/com.termux/files";

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    Io {
        context: String,
        source: std::io::Error,
    },
    /// A child process ran but reported failure.
    Command {
        program: String,
        status: Option<i32>,
        output: String,
    },
    Network(String),
    /// The user cancelled the operation; not a failure worth retrying.
    Cancelled,
    /// The storage of the phone is full, or would be.
    StorageFull(String),
    /// Packages that an operation left neither installed nor removed.
    Incomplete(String),
    /// Rejected input (package name, archive entry, snapshot name...).
    Invalid(String),
    /// The runtime is not in a state where the request makes sense.
    NotReady(String),
    Other(String),
}

impl Error {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Error::Io {
            context: context.into(),
            source,
        }
    }
    pub fn other(message: impl Into<String>) -> Self {
        Error::Other(message.into())
    }
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Error::Cancelled)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { context, source } if source.kind() == std::io::ErrorKind::StorageFull => {
                write!(
                    f,
                    "The storage of the phone is full. Free some space and try again ({context})"
                )
            }
            Error::Io { context, source } => write!(f, "{context}: {source}"),
            Error::Command {
                program,
                status,
                output,
            } => {
                match status {
                    Some(code) => write!(f, "{program} failed with exit code {code}")?,
                    None => write!(f, "{program} was terminated by a signal")?,
                }
                let tail = text::tail(output.trim(), 400);
                if tail.is_empty() {
                    Ok(())
                } else {
                    write!(f, ": {tail}")
                }
            }
            Error::Network(m) => write!(f, "network error: {m}"),
            Error::Cancelled => f.write_str("operation cancelled"),
            Error::Incomplete(names) => {
                write!(f, "Not complete yet: {names}. Connect to the network and repair the packages under Apps, Updates.")
            }
            Error::StorageFull(m) | Error::Invalid(m) | Error::NotReady(m) | Error::Other(m) => {
                f.write_str(m)
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Adds the failing operation to an [`std::io::Error`].
pub trait IoContext<T> {
    fn context(self, what: impl Into<String>) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn context(self, what: impl Into<String>) -> Result<T> {
        self.map_err(|e| Error::io(what, e))
    }
}

/// How the Linux userspace is executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeMode {
    /// Relocated Termux userspace, no root needed.
    Native,
    /// Ubuntu/Kali root filesystem entered with chroot(2) through `su`.
    Chroot,
}

impl RuntimeMode {
    /// Name stored in snapshots; matches the Flutter release's archives.
    pub fn snapshot_name(self) -> &'static str {
        match self {
            RuntimeMode::Native => "native",
            RuntimeMode::Chroot => "chroot",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DesktopEnv {
    #[default]
    Xfce4,
    Lxqt,
    Mate,
    Kde,
}

impl DesktopEnv {
    pub const ALL: [DesktopEnv; 4] = [Self::Xfce4, Self::Lxqt, Self::Mate, Self::Kde];

    pub fn id(self) -> &'static str {
        match self {
            Self::Xfce4 => "xfce4",
            Self::Lxqt => "lxqt",
            Self::Mate => "mate",
            Self::Kde => "kde",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Xfce4 => "XFCE",
            Self::Lxqt => "LXQt",
            Self::Mate => "MATE",
            Self::Kde => "KDE Plasma",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.id() == id.trim())
    }
    /// Session program inside a standard (chroot) distribution.
    pub fn session_program(self) -> &'static str {
        match self {
            Self::Xfce4 => "startxfce4",
            // Sets the variables by which LXQt finds its own configuration.
            Self::Lxqt => "startlxqt",
            Self::Mate => "mate-session",
            Self::Kde => "startplasma-x11",
        }
    }
    /// Session program of the non-root runtime. Xfce's start script would look for an X server
    /// to start.
    pub fn native_session_program(self) -> &'static str {
        if self == Self::Xfce4 {
            "xfce4-session"
        } else {
            self.session_program()
        }
    }
    /// What the session is called in `OnlyShowIn` and `NotShowIn` of menu entries.
    pub fn xdg_name(self) -> &'static str {
        match self {
            Self::Xfce4 => "XFCE",
            Self::Lxqt => "LXQt",
            Self::Mate => "MATE",
            Self::Kde => "KDE",
        }
    }
    pub fn file_manager(self) -> &'static str {
        match self {
            Self::Xfce4 => "thunar",
            Self::Lxqt => "pcmanfm-qt",
            Self::Mate => "caja",
            Self::Kde => "dolphin",
        }
    }
    pub fn terminal(self) -> &'static str {
        match self {
            Self::Xfce4 => "xfce4-terminal",
            Self::Lxqt => "qterminal",
            Self::Mate => "mate-terminal",
            Self::Kde => "konsole",
        }
    }
    /// Processes that must exist before the first useful frame is on screen.
    pub fn ready_processes(self) -> &'static [&'static str] {
        match self {
            Self::Xfce4 => &["xfdesktop", "xfce4-panel"],
            Self::Lxqt => &["lxqt-session", "lxqt-panel"],
            Self::Mate => &["mate-session", "mate-panel"],
            Self::Kde => &["plasmashell"],
        }
    }
    /// Packages of the Termux repositories (main and x11) for the non-root runtime.
    pub fn termux_packages(self) -> &'static [&'static str] {
        match self {
            Self::Xfce4 => &[
                "xfce4",
                "xfce4-terminal",
                "xfce4-whiskermenu-plugin",
                "xfce4-notifyd",
                "thunar",
                "mousepad",
                "devilspie2",
            ],
            Self::Lxqt => &[
                "lxqt",
                "qterminal",
                "pcmanfm-qt",
                "featherpad",
                "papirus-icon-theme",
                "xorg-xrdb",
            ],
            Self::Mate => &["mate", "mate-terminal", "mate-tweak", "pluma", "xorg-xrdb"],
            Self::Kde => &[
                "plasma-desktop",
                "kwin-x11",
                "systemsettings",
                "konsole",
                "dolphin",
                "kate",
                "xorg-xrdb",
            ],
        }
    }
    pub fn debian_packages(self) -> &'static [&'static str] {
        match self {
            Self::Xfce4 => &[
                "xfce4",
                "xfce4-terminal",
                "xfce4-whiskermenu-plugin",
                "thunar",
                "mousepad",
                "devilspie2",
            ],
            // `lxqt` itself would bring a login manager and hundreds of packages more. Recommended
            // packages are not installed, so a window manager must be named.
            Self::Lxqt => &[
                "lxqt-core",
                "openbox",
                "qterminal",
                "pcmanfm-qt",
                "featherpad",
            ],
            Self::Mate => &["mate-desktop-environment", "mate-terminal"],
            Self::Kde => &[
                "plasma-desktop",
                "kwin-x11",
                "systemsettings",
                "konsole",
                "dolphin",
            ],
        }
    }
    /// Wanted where the distribution has them.
    pub fn optional_debian_packages(self) -> &'static [&'static str] {
        match self {
            Self::Xfce4 => &[],
            Self::Lxqt => &[
                "lximage-qt",
                "lxqt-archiver",
                "pavucontrol-qt",
                "breeze-icon-theme",
            ],
            Self::Mate => &["pluma"],
            // Newer releases of Plasma have the X11 session in a package of its own.
            Self::Kde => &["plasma-session-x11", "kate"],
        }
    }
}

/// Root filesystems offered for the rooted runtime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Distro {
    #[default]
    Ubuntu,
    Kali,
}

impl Distro {
    pub const ALL: [Distro; 2] = [Self::Ubuntu, Self::Kali];

    pub fn id(self) -> &'static str {
        match self {
            Self::Ubuntu => "ubuntu",
            Self::Kali => "kali",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.id() == id.trim())
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Ubuntu => "Ubuntu 24.04 Base",
            Self::Kali => "Kali Linux (NetHunter Minimal)",
        }
    }
    /// Folder with the published images and their checksum list `SHA256SUMS`.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Ubuntu => "https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release",
            Self::Kali => "https://kali.download/nethunter-images/current/rootfs",
        }
    }
    /// Start and end of the image's name. Ubuntu puts the point release in between.
    pub fn image_name(self) -> (&'static str, &'static str) {
        match self {
            Self::Ubuntu => ("ubuntu-base-24.04", "-base-arm64.tar.gz"),
            Self::Kali => ("kali-nethunter-rootfs-minimal", "-arm64.tar.xz"),
        }
    }
    pub fn archive_name(self) -> &'static str {
        match self {
            Self::Ubuntu => "ubuntu-rootfs.tar.gz",
            Self::Kali => "kali-rootfs.tar.xz",
        }
    }
}

/// Receiver for progress of long operations. `fraction` is 0..=1.
pub trait Progress: Send + Sync {
    fn step(&self, fraction: f32, status: &str);
    /// Raw child-process output, for the log view.
    fn log(&self, _chunk: &str) {}
}

/// Discards everything; for callers that do not show progress.
pub struct NoProgress;
impl Progress for NoProgress {
    fn step(&self, _: f32, _: &str) {}
}

/// Maps a sub-operation's 0..=1 onto a slice of the parent's range.
pub struct SubProgress<'a> {
    pub parent: &'a dyn Progress,
    pub start: f32,
    pub span: f32,
}
impl Progress for SubProgress<'_> {
    fn step(&self, fraction: f32, status: &str) {
        self.parent
            .step(self.start + fraction.clamp(0.0, 1.0) * self.span, status);
    }
    fn log(&self, chunk: &str) {
        self.parent.log(chunk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn desktop_ids_round_trip() {
        for de in DesktopEnv::ALL {
            assert_eq!(DesktopEnv::from_id(de.id()), Some(de));
        }
        assert_eq!(DesktopEnv::from_id("xfce4\n"), Some(DesktopEnv::Xfce4));
        assert_eq!(DesktopEnv::from_id("gnome"), None);
    }

    #[test]
    fn sub_progress_maps_into_parent_range() {
        struct Rec(Mutex<Vec<f32>>);
        impl Progress for Rec {
            fn step(&self, f: f32, _: &str) {
                self.0.lock().unwrap().push(f);
            }
        }
        let rec = Rec(Mutex::new(vec![]));
        let sub = SubProgress {
            parent: &rec,
            start: 0.2,
            span: 0.5,
        };
        sub.step(0.0, "");
        sub.step(1.0, "");
        sub.step(7.0, "");
        let seen = rec.0.into_inner().unwrap();
        assert!(
            (seen[0] - 0.2).abs() < 1e-6
                && (seen[1] - 0.7).abs() < 1e-6
                && (seen[2] - 0.7).abs() < 1e-6
        );
    }

    #[test]
    fn command_error_mentions_code_and_output_tail() {
        let e = Error::Command {
            program: "apt-get".into(),
            status: Some(100),
            output: "E: broken\n".into(),
        };
        assert_eq!(
            e.to_string(),
            "apt-get failed with exit code 100: E: broken"
        );
    }
}
