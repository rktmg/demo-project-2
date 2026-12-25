// SPDX-License-Identifier: GPL-3.0-only
//! First screen, installation progress and its outcome.
use super::scroll;
use crate::app::{Actions, App};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Kind, Lead, Trail};
use droiddesk_core::{text::format_bytes, DesktopEnv};
use droiddesk_runtime::{icons::Icon, ubuntu, Model, State};
use egui::{Align, Layout, RichText, Sense, Ui};
use egui_phosphor::regular as icon;

const LOGO: &[u8] = include_bytes!("../../../../assets/logo.png");

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    if m.setup_done {
        done(app, ui, p, m, actions);
    } else if let Some(task) = &m.setup {
        match &m.setup_error {
            Some(error) => failed(app, ui, p, error, task.log.as_str(), actions),
            None => running(app, ui, p, m, actions),
        }
    } else {
        welcome(app, ui, p, m, actions);
    }
}

pub fn logo(app: &mut App, ui: &mut Ui, size: f32) {
    if let Some(id) = app
        .images
        .get(ui.ctx(), "logo", || Some(Icon::Png(LOGO.to_vec())))
    {
        widgets::picture(ui, id, size);
    }
}

fn welcome(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    scroll(ui, "welcome", |ui| {
        ui.add_space(20.0);
        logo(app, ui, 72.0);
        ui.add_space(8.0);
        widgets::heading(ui, RichText::new("Ubuntu on your phone").size(30.0), 1);
        let text = "A complete Linux desktop with windows, files, a terminal and thousands of apps. It runs on this phone and stays on it.";
        widgets::wrapped(ui, RichText::new(text).size(16.0).color(p.muted));
        ui.add_space(6.0);
        if m.is_half_installed() {
            note(ui, WARNING, icon::INFO, "The installation is not finished. It continues where it stopped, and your files stay.");
        }
        widgets::section(ui, p, "Choose a desktop");
        choose_desktop(app, ui, p);
        ui.add_space(10.0);
        let label = if m.is_half_installed() {
            "Continue installation"
        } else {
            "Install Ubuntu"
        };
        let desktop = app.desktop;
        if widgets::button(ui, p, label, Kind::Primary, true).clicked() {
            actions.push(Box::new(move |a| a.engine.start_setup(desktop)));
        }
        let needed = ubuntu::storage_needed(desktop);
        if m.existing == State::Absent && m.free > 0 && m.free < needed {
            let text = format!(
                "{} are free. {} needs about {}.",
                format_bytes(m.free),
                desktop.label(),
                format_bytes(needed)
            );
            note(ui, WARNING, icon::WARNING, &text);
        } else {
            let text = format!(
                "Needs about {} of storage and an internet connection. Wi-Fi is recommended. You can use other apps meanwhile.",
                format_bytes(needed)
            );
            note(ui, p.muted, icon::WIFI_HIGH, &text);
        }
        super::storage::earlier_systems(ui, p, m, actions);
        super::storage::old_systems(ui, p, m, actions);
    });
}

/// Never answered by itself: a Linux system with the user's files is at stake.
pub fn question(ctx: &egui::Context, p: &Palette, actions: &mut Actions) {
    crate::app::sheet(ctx, "setup-question", |ui| {
        widgets::heading(
            ui,
            RichText::new("Keep the old Linux system?").size(20.0),
            1,
        );
        let text = "There is a Linux system on this phone that cannot be started. It may contain your files, so nothing was changed. \
                    DroidDesk can keep it under another name and install a new one. You can put it back or delete it later under Settings, Storage.";
        widgets::wrapped(ui, RichText::new(text).size(15.0).color(p.muted));
        ui.add_space(6.0);
        if widgets::button(ui, p, "Keep it and install a new one", Kind::Primary, true).clicked() {
            actions.push(Box::new(|a| a.engine.answer_setup(true)));
        }
        if widgets::button(ui, p, "Cancel", Kind::Quiet, true).clicked() {
            actions.push(Box::new(|a| a.engine.answer_setup(false)));
        }
    });
}

fn about(desktop: DesktopEnv) -> &'static str {
    match desktop {
        DesktopEnv::Xfce4 => "Light and fast, made for touch. Recommended",
        DesktopEnv::Lxqt => "The smallest, for older phones",
        DesktopEnv::Mate => "Classic, with a menu and two panels",
        DesktopEnv::Kde => "Rich in features, for fast phones",
    }
}

/// The four desktops, one below the other.
pub fn choose_desktop(app: &mut App, ui: &mut Ui, p: &Palette) {
    widgets::list(ui, p, |ui| {
        for d in DesktopEnv::ALL {
            let chosen = app.desktop == d;
            let (glyph, color) = if chosen {
                (icon::CHECK_CIRCLE, PRIMARY)
            } else {
                (icon::CIRCLE, p.muted)
            };
            let row = widgets::row(
                ui,
                p,
                Lead::Icon(glyph, color),
                d.label(),
                about(d),
                Trail::Choice(chosen),
            );
            if row.clicked() {
                app.desktop = d;
            }
        }
    });
}

fn note(ui: &mut Ui, color: egui::Color32, glyph: &str, text: &str) {
    ui.horizontal_top(|ui| {
        ui.add_space(4.0);
        widgets::glyph(ui, glyph, 18.0, color);
        widgets::wrapped(ui, RichText::new(text).size(14.0).color(color));
    });
}

/// The steps, with a mark at those that are done.
fn steps(ui: &mut Ui, p: &Palette, fraction: f32) {
    let current = ubuntu::STEPS.iter().rposition(|(at, _)| fraction >= *at);
    widgets::card(ui, p, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (i, (_, name)) in ubuntu::STEPS.iter().enumerate() {
            let now = Some(i) == current;
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 26.0), Sense::hover());
                if now {
                    widgets::spinner_at(ui, rect.center(), 18.0, PRIMARY, p.raised);
                } else {
                    let (glyph, color) = if Some(i) < current {
                        (icon::CHECK_CIRCLE, SUCCESS)
                    } else {
                        (icon::CIRCLE, p.border)
                    };
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        glyph,
                        egui::FontId::proportional(20.0),
                        color,
                    );
                }
                let color = if now { p.text } else { p.muted };
                ui.label(RichText::new(*name).size(15.5).color(color));
            });
        }
    });
}

fn running(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    let Some(task) = &m.setup else { return };
    scroll(ui, "setup-running", |ui| {
        ui.add_space(20.0);
        widgets::heading(ui, RichText::new("Installing Ubuntu").size(28.0), 1);
        ui.add_space(4.0);
        ui.label(RichText::new(format!("{:.0}%", task.fraction * 100.0)).size(48.0));
        widgets::progress(ui, p, task.fraction);
        ui.add_space(2.0);
        widgets::status(ui, RichText::new(&task.status).color(p.muted), true);
        ui.add_space(8.0);
        steps(ui, p, task.fraction);
        ui.add_space(4.0);
        note(
            ui,
            p.muted,
            icon::INFO,
            "You can leave the app. A notification shows that the installation goes on.",
        );
        let label = if app.show_setup_log {
            "Hide details"
        } else {
            "Show details"
        };
        if widgets::button(ui, p, label, Kind::Quiet, true).clicked() {
            app.show_setup_log = !app.show_setup_log;
        }
        if app.show_setup_log {
            widgets::log_view(ui, p, task.log.as_str(), 220.0);
        }
        if widgets::button(ui, p, "Cancel", Kind::Quiet, !task.cancelling).clicked() {
            actions.push(Box::new(|a| a.engine.cancel_setup()));
        }
    });
}

fn failed(app: &mut App, ui: &mut Ui, p: &Palette, error: &str, log: &str, actions: &mut Actions) {
    scroll(ui, "setup-failed", |ui| {
        ui.add_space(28.0);
        widgets::glyph(ui, icon::WARNING_CIRCLE, 44.0, WARNING);
        widgets::heading(ui, RichText::new("The installation stopped").size(26.0), 1);
        widgets::wrapped(
            ui,
            RichText::new(droiddesk_core::text::tail(error, 500))
                .size(16.0)
                .color(ERROR),
        );
        widgets::wrapped(
            ui,
            RichText::new("Nothing is lost. Trying again continues where it stopped.")
                .size(15.0)
                .color(p.muted),
        );
        ui.add_space(10.0);
        if widgets::button(ui, p, "Try again", Kind::Primary, true).clicked() {
            let desktop = app.desktop;
            actions.push(Box::new(move |a| {
                a.engine.dismiss_setup();
                a.engine.start_setup(desktop);
            }));
        }
        if widgets::button(ui, p, "Back", Kind::Quiet, true).clicked() {
            actions.push(Box::new(|a| a.engine.dismiss_setup()));
        }
        widgets::section(ui, p, "Details for a report");
        widgets::log_view(ui, p, log, 240.0);
        if widgets::button(ui, p, "Copy log", Kind::Quiet, true).clicked() {
            let text = format!("{error}\n\n{log}");
            actions.push(Box::new(move |a| a.copied = Some(text)));
        }
    });
}

fn done(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    ui.add_space(ui.available_height() * 0.2);
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        logo(app, ui, 84.0);
        ui.add_space(8.0);
        widgets::heading(ui, RichText::new("Installation complete").size(28.0), 1);
        let desktop = m.desktop.map_or("", DesktopEnv::label);
        ui.label(
            RichText::new(format!("{} with {desktop}", m.system_label()))
                .size(16.0)
                .color(p.muted),
        );
        ui.add_space(24.0);
        if widgets::button(ui, p, "Start desktop", Kind::Primary, true).clicked() {
            actions.push(Box::new(|a| {
                a.engine.dismiss_setup();
                a.engine.open_desktop();
            }));
        }
        if widgets::button(ui, p, "Later", Kind::Quiet, true).clicked() {
            actions.push(Box::new(|a| a.engine.dismiss_setup()));
        }
    });
}
