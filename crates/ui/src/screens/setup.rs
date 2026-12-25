// SPDX-License-Identifier: GPL-3.0-only
//! Welcome, choices, installation progress and its outcome.
use super::scroll;
use crate::app::{Actions, App};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Kind, Lead, Trail};
use droiddesk_core::{text::format_bytes, DesktopEnv, Distro};
use droiddesk_runtime::{icons::Icon, storage, Model, State};
use egui::{Align, Layout, RichText, Ui};
use egui_phosphor::regular as icon;

const LOGO: &[u8] = include_bytes!("../../../../assets/logo.png");
/// Free space below which a setup is likely to fail.
const WANTED: u64 = 6 << 30;

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    if m.setup_done {
        done(ui, p, actions);
    } else if let Some(task) = &m.setup {
        match &m.setup_error {
            Some(error) => failed(ui, p, error, task.log.as_str(), actions),
            None => running(ui, p, m, actions),
        }
    } else if app.setup_options {
        options(app, ui, p, m, actions);
    } else {
        welcome(app, ui, p, m, actions);
    }
}

fn logo(app: &mut App, ui: &mut Ui, size: f32) {
    if let Some(id) = app
        .images
        .get(ui.ctx(), "logo", || Some(Icon::Png(LOGO.to_vec())))
    {
        widgets::picture(ui, id, size);
    }
}

fn welcome(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    scroll(ui, "welcome", |ui| {
        ui.add_space(36.0);
        logo(app, ui, 88.0);
        ui.add_space(12.0);
        widgets::heading(
            ui,
            RichText::new("Your desktop.\nNow on Android.").size(34.0),
            1,
        );
        widgets::wrapped(
            ui,
            RichText::new("A complete Linux desktop that runs locally on your phone.")
                .size(16.0)
                .color(p.muted),
        );
        ui.add_space(16.0);
        widgets::list(ui, p, |ui| {
            widgets::row(
                ui,
                p,
                Lead::Icon(icon::DESKTOP, PRIMARY),
                "A real desktop",
                "Windows, files, terminal, browser",
                Trail::None,
            );
            widgets::row(
                ui,
                p,
                Lead::Icon(icon::GRAPHICS_CARD, WARNING),
                "Fits your GPU",
                m.gpu,
                Trail::None,
            );
            widgets::row(
                ui,
                p,
                Lead::Icon(icon::SHIELD_CHECK, SUCCESS),
                "Private and local",
                "Everything stays on this phone",
                Trail::None,
            );
        });
        ui.add_space(20.0);
        if widgets::button(ui, p, "Set up desktop", Kind::Primary, true).clicked() {
            actions.push(Box::new(|a| {
                a.setup_options = true;
                a.engine.probe_root();
            }));
        }
        super::storage::earlier_systems(ui, p, m, actions);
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

fn options(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    ui.horizontal(|ui| {
        if widgets::icon_button(ui, p, icon::CARET_LEFT, "Back").clicked() {
            actions.push(Box::new(|a| a.setup_options = false));
        }
        widgets::heading(ui, RichText::new("Set up").size(22.0), 1);
    });
    let Some(root) = m.root else {
        ui.add_space(80.0);
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            widgets::spinner(ui, 40.0, PRIMARY, p.raised);
            ui.label(RichText::new("Checking the device...").color(p.muted));
        });
        return;
    };
    scroll(ui, "setup-options", |ui| {
        let rooted = root && app.use_root;
        if root {
            widgets::section(ui, p, "Your phone is rooted");
            widgets::list(ui, p, |ui| {
                let hint = "Full Ubuntu or Kali system instead of the app-private one";
                if widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::HASH, WARNING),
                    "Use root",
                    hint,
                    Trail::Switch(app.use_root),
                )
                .clicked()
                {
                    app.use_root = !app.use_root;
                }
            });
        }
        if m.root_refused {
            note(ui, WARNING, icon::WARNING, "This phone is rooted, but DroidDesk was not given root access. Without it, a Linux system that was installed with root cannot be seen here.");
            if widgets::button(ui, p, "Ask for root again", Kind::Quiet, true).clicked() {
                actions.push(Box::new(|a| a.engine.ask_root_again()));
            }
        }
        if rooted {
            widgets::section(ui, p, "System");
            if let Some(d) = widgets::segmented(
                ui,
                p,
                app.distro,
                &[
                    (Distro::Ubuntu, "Ubuntu 24.04"),
                    (Distro::Kali, "Kali Linux"),
                ],
            ) {
                app.distro = d;
            }
        }
        widgets::section(ui, p, "Desktop");
        choose_desktop(app, ui, p);
        if !rooted {
            widgets::section(ui, p, "You will get");
            widgets::list(ui, p, |ui| {
                widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::DESKTOP, PRIMARY),
                    &format!("{} desktop", app.desktop.label()),
                    "Terminal, files, text editor",
                    Trail::None,
                );
                widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::WRENCH, SUCCESS),
                    "Essential tools",
                    "Git, Python, Clang, SSH, curl, htop",
                    Trail::None,
                );
                widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::GRAPHICS_CARD, WARNING),
                    "Graphics",
                    m.gpu,
                    Trail::None,
                );
            });
        }
        ui.add_space(8.0);
        let free = storage::device_space(&app.engine.platform().paths().files)
            .map(|s| s.0)
            .unwrap_or(0);
        if free > 0 && free < WANTED {
            note(
                ui,
                WARNING,
                icon::WARNING,
                &format!(
                    "Only {} free. The setup may need up to {}.",
                    format_bytes(free),
                    format_bytes(WANTED)
                ),
            );
        }
        if m.existing == State::Ready {
            note(ui, SUCCESS, icon::INFO, "There is a Linux system on this phone already. The setup continues in it and keeps your files.");
        }
        note(ui, p.muted, icon::WIFI_HIGH, "Downloads several hundred megabytes. Wi-Fi is recommended. Keep the app open or in the background; a notification shows that it is working.");
        ui.add_space(12.0);
        if widgets::button(ui, p, "Install", Kind::Primary, true).clicked() {
            let (use_root, distro, desktop) = (rooted, app.distro, app.desktop);
            actions.push(Box::new(move |a| {
                a.engine.start_setup(use_root, distro, desktop)
            }));
        }
    });
}

/// The four desktops, with what to know about the chosen one.
pub fn choose_desktop(app: &mut App, ui: &mut Ui, p: &Palette) {
    let choices = DesktopEnv::ALL.map(|d| {
        (
            d,
            if d == DesktopEnv::Kde {
                "KDE"
            } else {
                d.label()
            },
        )
    });
    if let Some(d) = widgets::segmented(ui, p, app.desktop, &choices) {
        app.desktop = d;
    }
    let text = match app.desktop {
        DesktopEnv::Xfce4 => return,
        DesktopEnv::Kde => "KDE needs a fast phone and much more space. DroidDesk's touch-friendly layout and dock come with XFCE only.",
        _ => "DroidDesk's touch-friendly layout and dock come with XFCE only.",
    };
    note(ui, WARNING, icon::INFO, text);
}

fn note(ui: &mut Ui, color: egui::Color32, glyph: &str, text: &str) {
    ui.horizontal_top(|ui| {
        ui.add_space(4.0);
        widgets::glyph(ui, glyph, 18.0, color);
        widgets::wrapped(ui, RichText::new(text).size(14.0).color(color));
    });
}

fn running(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    let Some(task) = &m.setup else { return };
    ui.add_space(24.0);
    widgets::heading(ui, RichText::new("Setting up").size(28.0), 1);
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{:.0}%", task.fraction * 100.0)).size(44.0));
    });
    widgets::progress(ui, p, task.fraction);
    ui.add_space(4.0);
    widgets::status(ui, RichText::new(&task.status).color(p.muted), true);
    ui.add_space(8.0);
    let height = (ui.available_height() - 90.0).max(120.0);
    widgets::log_view(ui, p, task.log.as_str(), height);
    ui.add_space(8.0);
    if widgets::button(ui, p, "Cancel", Kind::Quiet, !task.cancelling).clicked() {
        actions.push(Box::new(|a| a.engine.cancel_setup()));
    }
}

fn failed(ui: &mut Ui, p: &Palette, error: &str, log: &str, actions: &mut Actions) {
    ui.add_space(24.0);
    ui.horizontal(|ui| {
        widgets::glyph(ui, icon::WARNING_CIRCLE, 26.0, ERROR);
        widgets::heading(ui, RichText::new("Setup failed").size(26.0).color(ERROR), 1);
    });
    widgets::wrapped(
        ui,
        RichText::new(droiddesk_core::text::tail(error, 500)).size(15.0),
    );
    widgets::wrapped(
        ui,
        RichText::new("Finished steps are kept. Trying again continues where it stopped.")
            .size(14.0)
            .color(p.muted),
    );
    ui.add_space(8.0);
    let height = (ui.available_height() - 210.0).max(100.0);
    widgets::log_view(ui, p, log, height);
    ui.add_space(8.0);
    if widgets::button(ui, p, "Try again", Kind::Primary, true).clicked() {
        actions.push(Box::new(|a| {
            a.engine.dismiss_setup();
            let s = a.engine.settings();
            let root = s.root != droiddesk_config::RootPreference::Never;
            a.engine.start_setup(root, s.distro, s.desktop);
        }));
    }
    if widgets::button(ui, p, "Copy log", Kind::Quiet, true).clicked() {
        let text = format!("{error}\n\n{log}");
        actions.push(Box::new(move |a| a.copied = Some(text)));
    }
    if widgets::button(ui, p, "Back", Kind::Quiet, true).clicked() {
        actions.push(Box::new(|a| a.engine.dismiss_setup()));
    }
}

fn done(ui: &mut Ui, p: &Palette, actions: &mut Actions) {
    ui.add_space(ui.available_height() * 0.22);
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        widgets::glyph(ui, icon::CHECK_CIRCLE, 84.0, SUCCESS);
        widgets::heading(ui, RichText::new("Ready").size(30.0), 1);
        ui.label(RichText::new("Your Linux desktop is installed.").color(p.muted));
        ui.add_space(24.0);
        if widgets::button(ui, p, "Open desktop", Kind::Primary, true).clicked() {
            actions.push(Box::new(|a| {
                a.setup_options = false;
                a.engine.dismiss_setup();
                a.engine.open_desktop();
            }));
        }
        if widgets::button(ui, p, "Later", Kind::Quiet, true).clicked() {
            actions.push(Box::new(|a| {
                a.setup_options = false;
                a.engine.dismiss_setup();
            }));
        }
    });
}
