// SPDX-License-Identifier: GPL-3.0-only
use super::scroll;
use crate::app::{Actions, App, Page, StoreTab, Tab};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Kind, Lead, Trail};
use droiddesk_runtime::model::SessionState;
use droiddesk_runtime::Model;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    scroll(ui, "home", |ui| {
        ui.add_space(8.0);
        widgets::heading(ui, RichText::new("DroidDesk").size(30.0), 1);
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
        widgets::section(ui, p, "Workspace");
        widgets::list(ui, p, |ui| {
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::STOREFRONT, PRIMARY),
                "Add applications",
                "Browser, office, graphics, development",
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
                "Desktop Tools",
                "Search, dock apps and backups",
                Trail::Chevron,
            )
            .clicked()
            {
                actions.push(Box::new(|a| a.open_page(Page::Tools)));
            }
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::TERMINAL_WINDOW, SUCCESS),
                "Terminal",
                "Open the Linux command line",
                Trail::Chevron,
            )
            .clicked()
            {
                actions.push(Box::new(|a| a.open(Tab::Terminal)));
            }
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::HARD_DRIVES, p.muted),
                "Storage",
                "Space used by Linux and clean-up",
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
    let (dot, state, hint) = match m.session {
        SessionState::Stopped => (p.muted, "Ready when you are", "Open the desktop to begin"),
        SessionState::Starting => (WARNING, "Starting", "The desktop is starting"),
        SessionState::Running => (
            SUCCESS,
            "Desktop active",
            "Your session is waiting in the background",
        ),
        SessionState::Stopping => (WARNING, "Stopping", "Closing Linux programs"),
    };
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 24.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 5.0, dot);
            widgets::heading(ui, RichText::new(state).size(20.0), 1);
        });
        ui.label(RichText::new(hint).size(14.5).color(p.muted));
        ui.add_space(2.0);
        let desktop = m.desktop.map_or("", |d| d.label());
        ui.label(
            RichText::new(format!("{desktop} · {} · {}", m.system_label(), m.renderer))
                .size(13.0)
                .color(p.muted),
        );
        ui.add_space(8.0);
        let label = if m.session == SessionState::Running {
            "Return to desktop"
        } else {
            "Open desktop"
        };
        let busy = m.session == SessionState::Stopping;
        if widgets::button(ui, p, label, Kind::Primary, !busy).clicked() {
            actions.push(Box::new(|a| a.engine.open_desktop()));
        }
        if matches!(m.session, SessionState::Running | SessionState::Starting)
            && widgets::button(ui, p, "Stop Linux", Kind::Danger, true).clicked()
        {
            actions.push(Box::new(|a| a.engine.stop_session()));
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
