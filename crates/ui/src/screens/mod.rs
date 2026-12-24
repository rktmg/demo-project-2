// SPDX-License-Identifier: GPL-3.0-only
pub mod about;
pub mod home;
pub mod settings;
pub mod setup;
pub mod storage;
pub mod store;
pub mod terminal;
pub mod tools;
pub mod update;

use egui::Ui;

/// Vertical scroll area that fills the rest of the screen.
fn scroll(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    crate::widgets::scroll(ui, id, None, false, |ui| {
        add(ui);
        ui.add_space(24.0);
    });
}
