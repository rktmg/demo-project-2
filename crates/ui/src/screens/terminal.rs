// SPDX-License-Identifier: GPL-3.0-only
use crate::app::{Actions, App};
use crate::theme::{Palette, ERROR, PRIMARY};
use crate::widgets;
use droiddesk_runtime::Model;
use egui::{Key, RichText, Ui};
use egui_phosphor::regular as icon;

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        widgets::heading(ui, RichText::new("Terminal").size(30.0), 1);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_button(ui, p, icon::TRASH, "Clear output").clicked() {
                actions.push(Box::new(|a| a.engine.terminal_clear()));
            }
            if widgets::icon_button(ui, p, icon::COPY, "Copy output").clicked() {
                let text = m.terminal.log.as_str().to_owned();
                actions.push(Box::new(move |a| {
                    a.copied = Some(text);
                    a.engine.notify(
                        droiddesk_runtime::model::Tone::Info,
                        "Terminal output copied",
                    );
                }));
            }
            if m.terminal.running
                && widgets::pill(ui, "Stop", "Stop command", ERROR, true).clicked()
            {
                actions.push(Box::new(|a| a.engine.terminal_interrupt()));
            }
        });
    });
    let text = m.terminal.log.as_str();
    let text = if text.is_empty() {
        "Type a command below. While a command runs, your input goes to it, for example to answer a [Y/n] question."
    } else {
        text
    };
    widgets::log_view(ui, p, text, (ui.available_height() - 88.0).max(80.0));
    ui.horizontal(|ui| {
        let width = ui.available_width() - 56.0;
        let field = ui.allocate_ui(egui::vec2(width, 48.0), |ui| {
            let hint = if m.terminal.running {
                "Input for the running command"
            } else {
                "Command"
            };
            widgets::text_field(ui, p, &mut app.command, hint, true)
        });
        let field = field.inner;
        if field.has_focus() {
            history_keys(app, ui);
        }
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let send = widgets::icon_button(ui, p, icon::PAPER_PLANE_RIGHT, "Run").clicked();
        if entered || send {
            let line = std::mem::take(&mut app.command);
            if !line.trim().is_empty() && !m.terminal.running && app.history.last() != Some(&line) {
                app.history.push(line.clone());
            }
            app.history_at = app.history.len();
            actions.push(Box::new(move |a| a.engine.terminal_submit(&line)));
            field.request_focus();
        }
    });
    if m.terminal.running {
        ui.horizontal(|ui| {
            widgets::spinner(ui, 16.0, PRIMARY, p.raised);
            ui.label(RichText::new("Running").size(13.0).color(p.muted));
        });
    }
}

fn history_keys(app: &mut App, ui: &Ui) {
    let (up, down) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
    if up && app.history_at > 0 {
        app.history_at -= 1;
    } else if down && app.history_at < app.history.len() {
        app.history_at += 1;
    } else {
        return;
    }
    app.command = app.history.get(app.history_at).cloned().unwrap_or_default();
}
