// SPDX-License-Identifier: GPL-3.0-only
use super::scroll;
use crate::app::{Actions, Confirm};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Kind, Lead, Trail};
use droiddesk_core::text::format_bytes;
use droiddesk_runtime::{legacy, Model};
use egui::{RichText, Sense, Ui};
use egui_phosphor::regular as icon;

pub fn show(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    let Some(s) = m.storage else {
        ui.add_space(80.0);
        ui.vertical_centered(|ui| {
            widgets::spinner(ui, 40.0, PRIMARY, p.raised);
            ui.label(RichText::new("Measuring...").color(p.muted));
        });
        return;
    };
    scroll(ui, "storage", |ui| {
        let linux = s.system + s.home + s.cache;
        widgets::card(ui, p, |ui| {
            ui.label(RichText::new("Linux uses").size(14.0).color(p.muted));
            ui.label(RichText::new(format_bytes(linux)).size(36.0));
            let (bar, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 14.0), Sense::hover());
            ui.painter().rect_filled(bar, 7.0, p.raised);
            let mut left = bar.left();
            let total = s.device_total.max(1) as f32;
            let other = s.device_total.saturating_sub(s.device_free + linux);
            for (bytes, color) in [
                (s.system, PRIMARY),
                (s.home, SUCCESS),
                (s.cache, WARNING),
                (other, p.muted),
            ] {
                let width = bar.width() * bytes as f32 / total;
                let part = egui::Rect::from_min_size(
                    egui::pos2(left, bar.top()),
                    egui::vec2(width, bar.height()),
                );
                ui.painter()
                    .with_clip_rect(bar)
                    .rect_filled(part, 0.0, color);
                left += width;
            }
            let summary = format!(
                "{} packages · {} free of {}",
                s.packages,
                format_bytes(s.device_free),
                format_bytes(s.device_total)
            );
            ui.label(RichText::new(summary).size(13.5).color(p.muted));
        });
        ui.add_space(4.0);
        widgets::list(ui, p, |ui| {
            for (color, name, hint, bytes) in [
                (
                    PRIMARY,
                    "Linux system",
                    "Desktop and installed packages",
                    s.system,
                ),
                (SUCCESS, "Your files", "Linux home folder", s.home),
                (WARNING, "Package cache", "Downloaded installers", s.cache),
                (p.muted, "Other apps and Android", "", other_bytes(&s)),
            ] {
                widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::CIRCLE, color),
                    name,
                    hint,
                    Trail::Value(&format_bytes(bytes)),
                );
            }
        });
        ui.add_space(8.0);
        let label = if s.cache > 0 {
            format!("Free {}", format_bytes(s.cache))
        } else {
            "Nothing to clean".into()
        };
        if widgets::button(
            ui,
            p,
            &label,
            Kind::Primary,
            s.cache > 0 && m.package_task.is_none(),
        )
        .clicked()
        {
            actions.push(Box::new(|a| a.engine.clean_packages()));
        }
        widgets::wrapped(
            ui,
            RichText::new(
                "Removes downloaded installers only. Installed apps and your files stay.",
            )
            .size(13.5)
            .color(p.muted),
        );
        earlier_systems(ui, p, m, actions);
        old_systems(ui, p, m, actions);
    });
}

/// Systems that were kept when a new one was installed.
pub fn earlier_systems(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    if m.asides.is_empty() {
        return;
    }
    widgets::section(ui, p, "Earlier Linux systems");
    if let Some(status) = &m.snapshot_busy {
        ui.horizontal(|ui| {
            widgets::spinner(ui, 22.0, PRIMARY, p.raised);
            ui.label(RichText::new(status).color(p.muted));
        });
    }
    for old in &m.asides {
        ui.add_space(2.0);
        widgets::card(ui, p, |ui| {
            let date = droiddesk_runtime::storage::display_stamp(&old.stamp);
            ui.label(RichText::new(format!("Set aside on {date}")).size(16.0));
            let idle = m.snapshot_busy.is_none() && m.setup.is_none() && m.package_task.is_none();
            ui.horizontal(|ui| {
                let name = old.name.clone();
                if widgets::pill(ui, "Put back", &format!("Put back the system of {date}"), PRIMARY, idle).clicked() {
                    actions.push(Box::new(move |a| {
                        a.confirm = Some(Confirm {
                            title: "Use this system again?".into(),
                            body: "The Linux session will stop. The system in use now is kept too, and appears in this list.".into(),
                            action: "Put back".into(),
                            danger: false,
                            run: Box::new(move |e| e.put_system_back(&name)),
                        });
                    }));
                }
                let name = old.name.clone();
                if widgets::pill(ui, "Delete", &format!("Delete the system of {date}"), ERROR, idle).clicked() {
                    actions.push(Box::new(move |a| {
                        a.confirm = Some(Confirm {
                            title: "Delete this system for good?".into(),
                            body: "All files in it are deleted, also those in its home folder. This cannot be undone.".into(),
                            action: "Delete".into(),
                            danger: true,
                            run: Box::new(move |e| e.delete_system(&name)),
                        });
                    }));
                }
            });
        });
    }
}

/// Systems of DroidDesk 1 and 2. They stay as they are until the user decides.
pub fn old_systems(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    if m.old_systems.is_empty() {
        return;
    }
    widgets::section(ui, p, "From an earlier DroidDesk");
    let idle = m.snapshot_busy.is_none() && m.setup.is_none() && m.package_task.is_none();
    if let Some(status) = m.snapshot_busy.as_ref().filter(|_| m.asides.is_empty()) {
        ui.horizontal(|ui| {
            widgets::spinner(ui, 22.0, PRIMARY, p.raised);
            ui.label(RichText::new(status).color(p.muted));
        });
    }
    for old in &m.old_systems {
        ui.add_space(2.0);
        widgets::card(ui, p, |ui| {
            let (title, text) = match (old.kind, old.readable) {
                (legacy::Kind::Termux, _) => ("Linux without Ubuntu", "DroidDesk 2 used it. DroidDesk 3 does not need it, and has not changed it."),
                (legacy::Kind::Rooted, true) => ("Linux with root access", "DroidDesk 3 works without root, so it cannot start this system. It has not changed it. Your files in it can be copied as far as they can be read."),
                (legacy::Kind::Rooted, false) => ("Linux with root access", "DroidDesk 3 works without root, so it can neither open nor delete this system. It has not changed it. Your snapshots can be restored. For other files, copy them with a file manager that has root access."),
            };
            ui.label(RichText::new(title).size(16.0));
            widgets::wrapped(ui, RichText::new(text).size(14.0).color(p.muted));
            if !m.is_set_up() && old.readable {
                widgets::wrapped(
                    ui,
                    RichText::new("Install Ubuntu first, then copy your files here.")
                        .size(14.0)
                        .color(WARNING),
                );
            }
            ui.horizontal(|ui| {
                if old.readable
                    && widgets::pill(ui, "Copy my files", &format!("Copy my files, {title}"), PRIMARY, idle && m.is_set_up()).clicked()
                {
                    let old = old.clone();
                    actions.push(Box::new(move |a| {
                        a.confirm = Some(Confirm {
                            title: "Copy your files into Ubuntu?".into(),
                            body: "The old home folder is copied into a new folder of your home in Ubuntu. Nothing is replaced, and the old files stay.".into(),
                            action: "Copy".into(),
                            danger: false,
                            run: Box::new(move |e| e.bring_over(&old)),
                        });
                    }));
                }
                if old.kind == legacy::Kind::Termux
                    && widgets::pill(ui, "Delete", &format!("Delete, {title}"), ERROR, idle).clicked()
                {
                    actions.push(Box::new(|a| {
                        a.confirm = Some(Confirm {
                            title: "Delete the old system for good?".into(),
                            body: "All its programs and all files in its home folder are deleted. Copy your files first. This cannot be undone.".into(),
                            action: "Delete".into(),
                            danger: true,
                            run: Box::new(|e| e.delete_old_system(legacy::Kind::Termux)),
                        });
                    }));
                }
            });
        });
    }
}

fn other_bytes(s: &droiddesk_runtime::storage::StorageInfo) -> u64 {
    s.device_total
        .saturating_sub(s.device_free + s.system + s.home + s.cache)
}
