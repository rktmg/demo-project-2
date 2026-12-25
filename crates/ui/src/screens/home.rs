// SPDX-License-Identifier: GPL-3.0-only
use super::scroll;
use crate::app::{Actions, App, Page, StoreTab, Tab};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Kind, Lead, Trail};
use droiddesk_core::text::format_bytes;
use droiddesk_runtime::model::SessionState;
use droiddesk_runtime::Model;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    scroll(ui, "home", |ui| {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            super::setup::logo(app, ui, 34.0);
            widgets::heading(ui, RichText::new("DroidDesk").size(26.0), 1);
        });
        ui.add_space(4.0);
        session(ui, p, m, actions);
        if m.package_task.is_some() {
            ui.add_space(4.0);
            package_task(ui, p, m, actions);
        }
        if let Some(r) = &m.update.available {
            ui.add_space(4.0);
            widgets::list(ui, p, |ui| {
                let title = format!("DroidDesk {} is available", r.version);
                if widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::DOWNLOAD_SIMPLE, SUCCESS),
                    &title,
                    "See what is new",
                    Trail::Chevron,
                )
                .clicked()
                {
                    actions.push(Box::new(|a| a.engine.model().update.prompt = true));
                }
            });
        }
        widgets::section(ui, p, "Ubuntu");
        widgets::list(ui, p, |ui| {
            let updates = match m.store.upgrades.len() {
                0 => "Browser, office, graphics, development".to_owned(),
                1 => "1 update is available".into(),
                n => format!("{n} updates are available"),
            };
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::STOREFRONT, PRIMARY),
                "Apps",
                &updates,
                Trail::Chevron,
            )
            .clicked()
            {
                app.store_tab = StoreTab::Discover;
                actions.push(Box::new(|a| a.open(Tab::Apps)));
            }
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::TOOLBOX, WARNING),
                "Search, dock and backups",
                "Find programs and files, save your work",
                Trail::Chevron,
            )
            .clicked()
            {
                actions.push(Box::new(|a| a.open_page(Page::Tools)));
            }
            let free = match m.free {
                0 => "Space used by Ubuntu and clean-up".to_owned(),
                free => format!("{} free on this phone", format_bytes(free)),
            };
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::HARD_DRIVES, SUCCESS),
                "Storage",
                &free,
                Trail::Chevron,
            )
            .clicked()
            {
                actions.push(Box::new(|a| a.open_page(Page::Storage)));
            }
        });
        if !m.battery_unrestricted {
            widgets::section(ui, p, "Recommended");
            widgets::list(ui, p, |ui| {
                let row = widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::BATTERY_WARNING, WARNING),
                    "Allow background use",
                    "Android may stop the desktop when you switch apps",
                    Trail::Chevron,
                );
                if row.clicked() {
                    actions.push(Box::new(|a| {
                        a.engine.platform().request_battery_exemption()
                    }));
                }
            });
        }
    });
}

fn session(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    let (dot, state) = match m.session {
        SessionState::Stopped => (p.muted, "Desktop is off"),
        SessionState::Starting => (WARNING, "Starting..."),
        SessionState::Running => (SUCCESS, "Desktop is running"),
        SessionState::Stopping => (WARNING, "Stopping..."),
    };
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 26.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 5.5, dot);
            widgets::heading(ui, RichText::new(state).size(22.0), 1);
        });
        let desktop = m.desktop.map_or("", |d| d.label());
        ui.label(
            RichText::new(format!("{} · {desktop}", m.system_label()))
                .size(15.0)
                .color(p.muted),
        );
        let graphics = if m.accelerated {
            "Graphics: accelerated by the phone's chip"
        } else {
            "Graphics: drawn by the processor"
        };
        ui.label(RichText::new(graphics).size(13.5).color(p.muted));
        ui.add_space(10.0);
        let busy = m.session == SessionState::Stopping || m.snapshot_busy.is_some();
        let on = matches!(m.session, SessionState::Running | SessionState::Starting);
        let label = if on { "Open desktop" } else { "Start desktop" };
        if widgets::button(ui, p, label, Kind::Primary, !busy).clicked() {
            actions.push(Box::new(|a| a.engine.open_desktop()));
        }
        if on {
            ui.columns(2, |half| {
                let running = m.session == SessionState::Running && !busy;
                if widgets::button(&mut half[0], p, "Restart", Kind::Quiet, running).clicked() {
                    actions.push(Box::new(|a| a.engine.restart_session()));
                }
                if widgets::button(&mut half[1], p, "Stop", Kind::Danger, true).clicked() {
                    actions.push(Box::new(|a| a.engine.stop_session()));
                }
            });
        }
    });
}

/// Progress of the running installation, shared with the app store.
pub fn package_task(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    use droiddesk_runtime::model::PackageAction;
    let Some(t) = &m.package_task else { return };
    widgets::card(ui, p, |ui| {
        let title = match t.action {
            PackageAction::Install => format!("Installing {}", t.name),
            PackageAction::Remove => format!("Removing {}", t.name),
            PackageAction::UpgradeAll => "Updating packages".into(),
            PackageAction::GoBack => format!("Going back with {}", t.name),
            PackageAction::Repair => "Repairing packages".into(),
            PackageAction::Accelerate => "Graphics acceleration".into(),
        };
        ui.label(RichText::new(title).size(17.0));
        widgets::progress(ui, p, t.task.fraction);
        widgets::status(
            ui,
            RichText::new(&t.task.status).size(13.5).color(p.muted),
            true,
        );
        egui::CollapsingHeader::new(RichText::new("Details").size(14.0)).show(ui, |ui| {
            widgets::log_view(ui, p, t.task.log.as_str(), 160.0)
        });
        if t.action != PackageAction::Remove
            && widgets::pill(
                ui,
                "Cancel",
                &format!("Cancel, {}", t.name),
                ERROR,
                !t.task.cancelling,
            )
            .clicked()
        {
            actions.push(Box::new(|a| a.engine.cancel_package_task()));
        }
    });
}
