// SPDX-License-Identifier: GPL-3.0-only
//! The user interface, drawn with egui. [`App`] is the app itself, [`Overlay`] the controls and
//! loading screen above the Linux desktop. [`render`] puts either on an EGL surface.
#![deny(unsafe_code)]

pub mod access;
mod app;
pub mod fonts;
mod images;
mod overlay;
pub mod render;
mod screens;
pub mod theme;
mod widgets;

pub use app::App;
pub use overlay::{Overlay, OverlayAction};

/// Space covered by system bars or the camera notch, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub bottom: f32,
    /// Height of the on-screen keyboard, 0 when hidden.
    pub keyboard: f32,
}
