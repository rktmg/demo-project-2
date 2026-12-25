// SPDX-License-Identifier: GPL-3.0-only
//! Android side of DroidDesk. The only crate that knows about JNI.
//!
//! Android can only instantiate activities, services and views that exist as classes. `xtask`
//! therefore writes a small DEX file with those classes; their methods are declared `native`
//! and land here. See the `droiddesk-glue` crate for the declarations and docs/ARCHITECTURE.md
//! for the reasoning. On a PC only the platform-independent parts exist, for their tests.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

#[cfg(target_os = "android")]
mod accessibility;
#[cfg(target_os = "android")]
mod audio;
#[cfg(target_os = "android")]
mod desktop;
#[cfg(target_os = "android")]
mod entry;
mod ime;
#[cfg(target_os = "android")]
mod installer;
#[cfg(target_os = "android")]
mod jvm;
#[cfg(target_os = "android")]
mod logger;
#[cfg(target_os = "android")]
mod platform;
#[cfg(target_os = "android")]
mod service;
#[cfg(target_os = "android")]
mod surface;
mod trust;
