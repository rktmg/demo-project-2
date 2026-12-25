// SPDX-License-Identifier: GPL-3.0-only
use super::scroll;
use crate::app::{Actions, App, Page};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Lead, Trail};
use droiddesk_config::ThemeMode;
use droiddesk_runtime::model::SessionState;
use droiddesk_runtime::Model;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

const SCALES: [(u32, &str); 4] = [(100, "100%"), (125, "125%"), (150, "150%"), (200, "200%")];

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    let s = app.engine.settings();
    scroll(ui, "settings", |ui| {
        ui.add_space(8.0);
        widgets::heading(ui, RichText::new("Settings").size(30.0), 1);

        widgets::section(ui, p, "Appearance");
        let modes = [
            (ThemeMode::System, "Automatic"),
            (ThemeMode::Light, "Light"),
            (ThemeMode::Dark, "Dark"),
        ];
        if let Some(mode) = widgets::segmented(ui, p, s.theme, &modes) {
            actions.push(Box::new(move |a| {
                a.engine.update_settings(|s| s.theme = mode)
            }));
        }

        widgets::section(ui, p, "Desktop size");
        if let Some(scale) = ui
            .push_id("scale", |ui| {
                widgets::segmented(ui, p, s.display_scale, &SCALES)
            })
            .inner
        {
            actions.push(Box::new(move |a| {
                a.engine.update_settings(|s| s.display_scale = scale)
            }));
        }
        ui.label(
            RichText::new("  Larger values make everything on the desktop bigger.")
                .size(13.0)
                .color(p.muted),
        );

        widgets::section(ui, p, "Desktop");
        widgets::list(ui, p, |ui| {
            if let Some(current) = m.desktop {
                let hint = "Install another one; your files stay";
                if widgets::row(
                    ui,
                    p,
                    Lead::Icon(icon::DESKTOP, PRIMARY),
                    "Desktop environment",
                    hint,
                    Trail::Value(current.label()),
                )
                .clicked()
                {
                    app.desktop = current;
                    app.changing_desktop = !app.changing_desktop;
                }
                if app.changing_desktop {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(12, 0))
                        .show(ui, |ui| change_desktop(app, ui, p, m, actions));
                }
            }
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::PLAY, SUCCESS),
                "Open automatically",
                "Start the desktop when DroidDesk opens",
                Trail::Switch(s.auto_start_desktop),
            )
            .clicked()
            {
                actions.push(Box::new(|a| {
                    a.engine
                        .update_settings(|s| s.auto_start_desktop = !s.auto_start_desktop)
                }));
            }
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::HARD_DRIVES, p.muted),
                "Storage",
                "Space used by Ubuntu and clean-up",
                Trail::Chevron,
            )
            .clicked()
            {
                actions.push(Box::new(|a| a.open_page(Page::Storage)));
            }
            let battery = if m.battery_unrestricted {
                "Allowed"
            } else {
                "Restricted"
            };
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::BATTERY_CHARGING, WARNING),
                "Background use",
                "Keeps the session alive in other apps",
                Trail::Value(battery),
            )
            .clicked()
            {
                actions.push(Box::new(|a| {
                    a.engine.platform().request_battery_exemption()
                }));
            }
        });

        widgets::section(ui, p, "DroidDesk");
        widgets::list(ui, p, |ui| {
            let (text, color) = if m.update.checking {
                ("Checking for updates...".to_owned(), p.muted)
            } else if let Some(e) = &m.update.error {
                (e.clone(), ERROR)
            } else if let Some(r) = &m.update.available {
                (format!("Version {} is available", r.version), SUCCESS)
            } else {
                (
                    format!("Version {}. Tap to check for updates", m.version),
                    PRIMARY,
                )
            };
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::DOWNLOAD_SIMPLE, color),
                "App update",
                &text,
                Trail::Chevron,
            )
            .clicked()
            {
                actions.push(Box::new(|a| a.engine.check_for_update(true)));
            }
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::SCROLL, p.muted),
                "About and licenses",
                "GPL-3.0, credits, notices",
                Trail::Chevron,
            )
            .clicked()
            {
                actions.push(Box::new(|a| a.open_page(Page::About)));
            }
        });
        ui.add_space(12.0);
        let title = RichText::new("Advanced").size(16.0);
        egui::CollapsingHeader::new(title).show(ui, |ui| {
            advanced(app, ui, p, m, actions);
        });
    });
}

fn change_desktop(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    ui.add_space(4.0);
    super::setup::choose_desktop(app, ui, p);
    ui.add_space(4.0);
    let (desktop, stopped) = (app.desktop, m.session == SessionState::Stopped);
    let text = if !stopped {
        "Stop the desktop first".to_owned()
    } else if Some(desktop) == m.desktop {
        format!("{} is in use", desktop.label())
    } else {
        format!("Install and use {}", desktop.label())
    };
    if widgets::button(
        ui,
        p,
        &text,
        widgets::Kind::Primary,
        stopped && Some(desktop) != m.desktop,
    )
    .clicked()
    {
        app.changing_desktop = false;
        actions.push(Box::new(move |a| a.engine.start_setup(desktop)));
    }
    ui.add_space(8.0);
}

fn advanced(app: &App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    widgets::list(ui, p, |ui| {
        if widgets::row(
            ui,
            p,
            Lead::Icon(icon::HOUSE_LINE, PRIMARY),
            "Home app",
            "Open Linux with the Home button",
            Trail::Switch(m.is_home),
        )
        .clicked()
        {
            actions.push(Box::new(|a| a.engine.toggle_home_app()));
        }
        if m.can_accelerate
            && widgets::row(
                ui,
                p,
                Lead::Icon(icon::LIGHTNING, WARNING),
                "Graphics acceleration",
                "Experimental. Turn it off if programs fail",
                Trail::Switch(m.accelerated),
            )
            .clicked()
        {
            actions.push(Box::new(|a| a.engine.toggle_acceleration()));
        }
        let microphone = app.engine.settings().microphone;
        if widgets::row(
            ui,
            p,
            Lead::Icon(icon::MICROPHONE, ERROR),
            "Microphone",
            "Programs in Ubuntu may listen",
            Trail::Switch(microphone),
        )
        .clicked()
        {
            actions.push(Box::new(|a| a.engine.toggle_microphone()));
        }
        widgets::row(
            ui,
            p,
            Lead::Icon(icon::DEVICE_MOBILE, p.muted),
            "Device",
            &m.device.model,
            Trail::None,
        );
        let ram = format!(
            "Android {} · {} MB memory",
            m.device.android, m.device.ram_mb
        );
        widgets::row(
            ui,
            p,
            Lead::Icon(icon::CPU, p.muted),
            "System",
            &ram,
            Trail::None,
        );
        widgets::row(
            ui,
            p,
            Lead::Icon(icon::GRAPHICS_CARD, p.muted),
            m.gpu,
            m.renderer,
            Trail::None,
        );
        widgets::row(
            ui,
            p,
            Lead::Icon(icon::LINUX_LOGO, p.muted),
            "Ubuntu",
            m.system_label(),
            Trail::None,
        );
    });
}
