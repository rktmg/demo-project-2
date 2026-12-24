// SPDX-License-Identifier: GPL-3.0-only
use super::scroll;
use crate::app::Actions;
use crate::theme::{Palette, PRIMARY};
use crate::widgets::{self, Lead, Trail};
use droiddesk_runtime::Model;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

const NOTICES: &str = include_str!("../../../../THIRD_PARTY_NOTICES.md");
const CRATES: &str = include_str!("../../../../LICENSES/RUST-CRATES.txt");
const LICENSE: &str = include_str!("../../../../LICENSE");

pub fn show(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    scroll(ui, "about", |ui| {
        widgets::card(ui, p, |ui| {
            widgets::heading(ui, RichText::new(format!("DroidDesk {}", m.version)).size(20.0), 1);
            widgets::wrapped(ui, RichText::new("Free software under the GNU General Public License, version 3 only. It comes without any warranty.").size(14.5).color(p.muted));
            widgets::wrapped(
                ui,
                RichText::new("Independent project. Not affiliated with or endorsed by Termux, Termux:X11, TUR, Canonical, Ubuntu, Debian or Kali.")
                    .size(14.5)
                    .color(p.muted),
            );
        });
        ui.add_space(4.0);
        widgets::list(ui, p, |ui| {
            for (title, subtitle, url) in [
                ("Source code", "github.com/orailnoor/DroidDesk", "https://github.com/orailnoor/DroidDesk"),
                ("Termux:X11", "The embedded X server", "https://github.com/termux/termux-x11"),
                ("Created by orailnoor", "youtube.com/@orailnoor", "https://www.youtube.com/@orailnoor"),
            ] {
                if widgets::row(ui, p, Lead::Icon(icon::ARROW_SQUARE_OUT, PRIMARY), title, subtitle, Trail::Chevron).clicked() {
                    actions.push(Box::new(move |a| a.engine.platform().open_url(url)));
                }
            }
        });
        ui.add_space(4.0);
        for (title, text) in [("Third-party notices", NOTICES), ("GNU GPL version 3", LICENSE)] {
            egui::CollapsingHeader::new(RichText::new(title).size(16.0)).show(ui, |ui| {
                widgets::wrapped(ui, RichText::new(text).size(12.0).color(p.muted));
            });
        }
        // Thousands of lines: only the visible ones are laid out.
        egui::CollapsingHeader::new(RichText::new("Rust libraries").size(16.0)).show(ui, |ui| {
            let lines: Vec<&str> = CRATES.lines().collect();
            let font = egui::FontId::monospace(10.0);
            let height = ui.fonts_mut(|f| f.row_height(&font));
            egui::ScrollArea::both().scroll_source(widgets::DRAG).id_salt("crates").max_height(420.0).show_rows(ui, height, lines.len(), |ui, rows| {
                for l in &lines[rows] {
                    ui.add(egui::Label::new(RichText::new(*l).font(font.clone()).color(p.muted)).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        });
    });
}
