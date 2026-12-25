// SPDX-License-Identifier: GPL-3.0-only
//! Everything the user interface shows. Written by [`crate::Engine`], read by the UI.
use crate::platform::DeviceInfo;
use crate::storage::StorageInfo;
use crate::update::Release;
use droiddesk_core::{text::LogBuffer, DesktopEnv};
use droiddesk_linux::aside::{Aside, State};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_linux::legacy::OldSystem;
use droiddesk_linux::snapshot::SnapshotInfo;
use droiddesk_package_manager::{history::Change, Package, Upgrade};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionState {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
}

#[derive(Clone, Debug)]
pub struct Task {
    pub fraction: f32,
    pub status: String,
    pub log: LogBuffer,
    pub cancelling: bool,
}

impl Task {
    pub fn new(status: impl Into<String>) -> Self {
        Self {
            fraction: 0.0,
            status: status.into(),
            log: LogBuffer::new(40_000),
            cancelling: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageAction {
    Install,
    Remove,
    UpgradeAll,
    GoBack,
    Repair,
    Accelerate,
}

#[derive(Clone, Debug)]
pub struct PackageTask {
    pub action: PackageAction,
    pub package: String,
    pub name: String,
    pub task: Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug)]
pub struct Notice {
    pub text: String,
    pub tone: Tone,
    pub at: Instant,
}

#[derive(Default)]
pub struct Store {
    /// Query the results belong to.
    pub query: String,
    pub results: Vec<Package>,
    pub searching: bool,
    pub installed: Vec<Package>,
    pub upgrades: Vec<Upgrade>,
    pub checking_upgrades: bool,
    pub upgrades_checked: bool,
    /// Why the last look for updates tells nothing certain.
    pub upgrades_error: Option<String>,
    /// Updates that are in effect, newest first.
    pub history: Vec<Change>,
    pub error: Option<String>,
    /// Packages that an interrupted operation left incomplete. An empty list means that only the
    /// journal of dpkg is left.
    pub incomplete: Option<Vec<String>>,
}

pub struct Terminal {
    pub log: LogBuffer,
    pub running: bool,
}

#[derive(Default)]
pub struct UpdateState {
    pub checking: bool,
    pub available: Option<Release>,
    /// (done, total) while downloading.
    pub downloading: Option<(u64, u64)>,
    pub ready: bool,
    pub error: Option<String>,
    /// The automatic check found something and the user has not reacted yet.
    pub prompt: bool,
}

pub struct Model {
    pub version: String,
    pub device: DeviceInfo,
    pub gpu: &'static str,
    pub renderer: &'static str,
    /// Whether the graphics chip draws, and not the processor.
    pub accelerated: bool,
    /// Whether the app has a driver for this phone's graphics chip.
    pub can_accelerate: bool,
    pub desktop: Option<DesktopEnv>,
    /// "Ubuntu 24.04.4 LTS"
    pub release: Option<String>,
    pub session: SessionState,
    /// Shown on the desktop's loading screen.
    pub starting_since: Option<Instant>,
    pub first_start: bool,
    pub setup: Option<Task>,
    pub setup_error: Option<String>,
    pub setup_done: bool,
    /// Something unusable is in the way of an installation with this desktop.
    pub setup_question: Option<DesktopEnv>,
    /// What is at the place of the Linux system, whether a desktop was finished in it or not.
    pub existing: State,
    /// Earlier systems that were kept.
    pub asides: Vec<Aside>,
    /// Systems of DroidDesk 1 and 2.
    pub old_systems: Vec<OldSystem>,
    pub package_task: Option<PackageTask>,
    pub store: Store,
    pub terminal: Terminal,
    /// Free storage of the phone in bytes, 0 if unknown.
    pub free: u64,
    pub storage: Option<StorageInfo>,
    pub measuring_storage: bool,
    pub snapshots: Vec<SnapshotInfo>,
    /// Files that a restored snapshot replaced: name and time stamp.
    pub kept_homes: Vec<(String, String)>,
    pub snapshot_busy: Option<String>,
    pub android_apps: Vec<AndroidApp>,
    pub update: UpdateState,
    pub battery_unrestricted: bool,
    pub is_home: bool,
    pub notice: Option<Notice>,
}

impl Model {
    pub(crate) fn new() -> Self {
        Self {
            version: String::new(),
            device: DeviceInfo::default(),
            gpu: "Unknown GPU",
            renderer: "",
            accelerated: false,
            can_accelerate: false,
            desktop: None,
            release: None,
            session: SessionState::Stopped,
            starting_since: None,
            first_start: true,
            setup: None,
            setup_error: None,
            setup_done: false,
            setup_question: None,
            existing: State::Absent,
            asides: vec![],
            old_systems: vec![],
            package_task: None,
            store: Store::default(),
            terminal: Terminal {
                log: LogBuffer::new(60_000),
                running: false,
            },
            free: 0,
            storage: None,
            measuring_storage: false,
            snapshots: vec![],
            kept_homes: vec![],
            snapshot_busy: None,
            android_apps: vec![],
            update: UpdateState::default(),
            battery_unrestricted: true,
            is_home: false,
            notice: None,
        }
    }

    pub fn is_set_up(&self) -> bool {
        self.desktop.is_some()
    }

    /// An installation was begun and not finished.
    pub fn is_half_installed(&self) -> bool {
        self.existing == State::Ready && self.desktop.is_none()
    }

    pub fn system_label(&self) -> &str {
        self.release.as_deref().unwrap_or("Ubuntu 24.04 LTS")
    }
}
