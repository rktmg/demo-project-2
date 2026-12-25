// SPDX-License-Identifier: GPL-3.0-only
use crate::app::{sheet, Actions};
use crate::theme::{Palette, ERROR};
use crate::widgets::{self, Kind};
use droiddesk_core::text::format_bytes;
use droiddesk_runtime::Model;
use egui::{Context, RichText};

pub fn show(ctx: &Context, p: &Palette, m: &Model, actions: &mut Actions) {
    let Some(r) = &m.update.available else { return };
    sheet(ctx, "update", |ui| {
        widgets::heading(
            ui,
            RichText::new(format!("DroidDesk {}", r.version)).size(22.0),
            1,
        );
        ui.label(
            RichText::new(format!(
                "You have {}. Download: {}",
                m.version,
                format_bytes(r.apk_size)
            ))
            .size(14.0)
            .color(p.muted),
        );
        if !r.notes.is_empty() {
            egui::ScrollArea::vertical()
                .scroll_source(widgets::DRAG)
                .max_height(220.0)
                .show(ui, |ui| {
                    widgets::wrapped(ui, RichText::new(&r.notes).size(14.5))
                });
        }
        if let Some(e) = &m.update.error {
            widgets::wrapped(ui, RichText::new(e).size(14.5).color(ERROR));
        }
        if let Some((done, total)) = m.update.downloading {
            widgets::progress(ui, p, done as f32 / total.max(1) as f32);
            ui.label(
                RichText::new(format!("{} of {}", format_bytes(done), format_bytes(total)))
                    .size(13.5)
                    .color(p.muted),
            );
            if widgets::button(ui, p, "Cancel", Kind::Quiet, true).clicked() {
                actions.push(Box::new(|a| a.engine.cancel_update()));
            }
            return;
        }
        let label = if m.update.ready {
            "Install"
        } else {
            "Download and install"
        };
        if widgets::button(ui, p, label, Kind::Primary, true).clicked() {
            actions.push(Box::new(|a| a.engine.download_update()));
        }
        if m.update.error.is_some()
            && widgets::button(ui, p, "Open release page", Kind::Quiet, true).clicked()
        {
            let page = r.page.clone();
            actions.push(Box::new(move |a| a.engine.platform().open_url(&page)));
        }
        if widgets::button(ui, p, "Later", Kind::Quiet, true).clicked() {
            actions.push(Box::new(|a| a.engine.dismiss_update(false)));
        }
        if widgets::button(ui, p, "Skip this version", Kind::Quiet, true).clicked() {
            actions.push(Box::new(|a| a.engine.dismiss_update(true)));
        }
    });
}
