// SPDX-License-Identifier: GPL-3.0-only
use super::scroll;
use crate::app::Actions;
use crate::theme::{Palette, PRIMARY};
use crate::widgets::{self, Lead, Trail};
use droiddesk_runtime::Model;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

const NOTICES: &str = include_str!("../../../../THIRD_PARTY_NOTICES.md");
const XLORIE: &str = include_str!("../../../../LICENSES/XLORIE.txt");
const XLORIE_SOURCE: &str = include_str!("../../../../vendor/libXlorie/README.md");
const PROOT: &str = include_str!("../../../../vendor/proot/README.md");
const MESA: &str = include_str!("../../../../LICENSES/MESA.txt");
const TURNIP: &str = include_str!("../../../../vendor/turnip/README.md");
const GPL2: &str = include_str!("../../../../LICENSES/GPL-2.0.txt");
const LGPL3: &str = include_str!("../../../../LICENSES/LGPL-3.0.txt");
const CRATES: &str = include_str!("../../../../LICENSES/RUST-CRATES.txt");
const LICENSE: &str = include_str!("../../../../LICENSE");

pub fn show(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    scroll(ui, "about", |ui| {
        widgets::card(ui, p, |ui| {
            widgets::heading(
                ui,
                RichText::new(format!("DroidDesk {}", m.version)).size(20.0),
                1,
            );
            widgets::wrapped(ui, RichText::new("Free software under the GNU General Public License, version 3 only. It comes without any warranty.").size(14.5).color(p.muted));
            widgets::wrapped(
                ui,
                RichText::new("Independent project. Not affiliated with or endorsed by Canonical, Ubuntu, Termux, Termux:X11 or the PRoot developers.")
                    .size(14.5)
                    .color(p.muted),
            );
        });
        ui.add_space(4.0);
        widgets::list(ui, p, |ui| {
            for (title, subtitle, url) in [
                ("Source code", "github.com/orailnoor/DroidDesk", "https://github.com/orailnoor/DroidDesk"),
                ("Termux:X11", "Source of the embedded X server", "https://github.com/termux/termux-x11/tree/455aeee72caa1f81aef74dffe158b0b68179ae6e"),
                ("PRoot", "Runs Ubuntu without root", "https://github.com/termux/proot"),
                ("Created by orailnoor", "youtube.com/@orailnoor", "https://www.youtube.com/@orailnoor"),
            ] {
                if widgets::row(ui, p, Lead::Icon(icon::ARROW_SQUARE_OUT, PRIMARY), title, subtitle, Trail::Chevron).clicked() {
                    actions.push(Box::new(move |a| a.engine.platform().open_url(url)));
                }
            }
        });
        ui.add_space(4.0);
        for (title, text) in [
            ("Third-party notices", NOTICES),
            ("GNU GPL version 3", LICENSE),
        ] {
            egui::CollapsingHeader::new(RichText::new(title).size(16.0)).show(ui, |ui| {
                widgets::wrapped(ui, RichText::new(text).size(12.0).color(p.muted));
            });
        }
        for (title, text) in [
            ("X server: licenses of its parts", XLORIE),
            ("X server: source", XLORIE_SOURCE),
            ("PRoot and talloc: source", PROOT),
            ("GNU GPL version 2 (PRoot)", GPL2),
            ("GNU LGPL version 3 (talloc)", LGPL3),
            ("Graphics driver: source", TURNIP),
            ("Graphics driver: licenses", MESA),
            ("Rust libraries", CRATES),
        ] {
            egui::CollapsingHeader::new(RichText::new(title).size(16.0))
                .show(ui, |ui| long_text(ui, p, title, text));
        }
    });
}

/// Thousands of lines: only the visible ones are laid out.
fn long_text(ui: &mut Ui, p: &Palette, id: &str, text: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let font = egui::FontId::monospace(10.0);
    let height = ui.fonts_mut(|f| f.row_height(&font));
    egui::ScrollArea::both()
        .scroll_source(widgets::DRAG)
        .id_salt(id)
        .max_height(420.0)
        .show_rows(ui, height, lines.len(), |ui, rows| {
            for l in &lines[rows] {
                if l.trim().is_empty() {
                    // An empty label would be something silent for screen readers.
                    ui.allocate_exact_size(egui::vec2(1.0, height), egui::Sense::hover());
                    continue;
                }
                ui.add(
                    egui::Label::new(RichText::new(*l).font(font.clone()).color(p.muted))
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
            }
        });
}
