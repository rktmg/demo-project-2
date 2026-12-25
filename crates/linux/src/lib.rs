// SPDX-License-Identifier: GPL-3.0-only
//! The Ubuntu system inside the app's folder, and how programs run in it without root.
#![forbid(unsafe_code)]

pub mod aside;
pub mod defaults;
pub mod desktop_entry;
pub mod env;
pub mod launchers;
pub mod legacy;
pub mod proot;
pub mod rootfs;
pub mod snapshot;
pub mod xfce;

/// Abstract socket on which the Android side accepts launch requests from Linux.
pub const LAUNCHER_SOCKET: &str = "droiddesk.android-app-launcher";
