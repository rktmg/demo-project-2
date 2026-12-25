// SPDX-License-Identifier: GPL-3.0-only
//! The Linux userspaces DroidDesk runs: a relocated Termux prefix and a chroot root filesystem.
#![forbid(unsafe_code)]

pub mod aside;
pub mod bootstrap;
pub mod chroot;
pub mod debian;
pub mod defaults;
pub mod desktop_entry;
pub mod dpkg_shim;
pub mod elf;
pub mod env;
pub mod launchers;
pub mod menu_bridge;
pub mod relocate;
pub mod rootfs;
pub mod snapshot;
pub mod xfce;

/// Abstract socket on which the Android side accepts launch requests from Linux.
pub const LAUNCHER_SOCKET: &str = "droiddesk.android-app-launcher";
