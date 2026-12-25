// SPDX-License-Identifier: GPL-3.0-only
//! Application logic: installing, starting and stopping desktops, packages, backups, updates.
//! Knows nothing about widgets or JNI; Android services are reached through [`Platform`].
#![forbid(unsafe_code)]

pub mod audio;
pub mod bridge;
pub mod engine;
pub mod http;
pub mod icons;
mod image;
pub mod model;
pub mod platform;
pub mod search;
mod signature;
pub mod storage;
pub mod ubuntu;
pub mod update;

pub use droiddesk_linux::aside::{Aside, State};
pub use droiddesk_linux::legacy;
pub use engine::Engine;
pub use model::Model;
pub use platform::{DeviceInfo, Platform};
