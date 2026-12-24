// SPDX-License-Identifier: GPL-3.0-only
//! Building blocks shared by the screens.
use crate::theme::{Palette, PRIMARY};
use egui::{
    vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, WidgetType,
};

pub fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(p.card)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Card whose rows bring their own padding.
pub fn list<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(p.card)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(0, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
}

pub fn section(ui: &mut Ui, p: &Palette, title: &str) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(RichText::new(title).size(14.0).color(p.muted));
    });
}

pub enum Lead<'a> {
    Icon(&'a str, Color32),
    Image(egui::TextureId),
}

pub enum Trail<'a> {
    None,
    Chevron,
    Switch(bool),
    Value(&'a str),
}

/// Settings-style row. The whole row is the touch target.
pub fn row(ui: &mut Ui, p: &Palette, lead: Lead, title: &str, subtitle: &str, trail: Trail) -> Response {
    let width = ui.available_width();
    let height = if subtitle.is_empty() { 54.0 } else { 64.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let kind = if matches!(trail, Trail::Switch(_)) { WidgetType::Checkbox } else { WidgetType::Button };
    response.widget_info(|| match trail {
        Trail::Switch(on) => WidgetInfo::selected(kind, true, on, title),
        _ => WidgetInfo::labeled(kind, true, title),
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, 0.0, p.raised);
    }
    let icon = egui::Rect::from_center_size(egui::pos2(rect.left() + 34.0, rect.center().y), vec2(36.0, 36.0));
    match lead {
        Lead::Icon(glyph, color) => {
            painter.rect_filled(icon, 10.0, color.gamma_multiply(if p.dark { 0.24 } else { 0.16 }));
            painter.text(icon.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(20.0), color);
        }
        Lead::Image(texture) => {
            painter.image(texture, icon, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
    let mut right = rect.right() - 16.0;
    match trail {
        Trail::None => {}
        Trail::Chevron => {
            painter.text(egui::pos2(right, rect.center().y), Align2::RIGHT_CENTER, egui_phosphor::regular::CARET_RIGHT, FontId::proportional(16.0), p.muted);
            right -= 24.0;
        }
        Trail::Value(text) => {
            let r = painter.text(egui::pos2(right, rect.center().y), Align2::RIGHT_CENTER, text, FontId::proportional(14.0), p.muted);
            right = r.left() - 8.0;
        }
        Trail::Switch(on) => {
            let t = ui.ctx().animate_bool(response.id, on);
            let track = egui::Rect::from_min_size(egui::pos2(right - 48.0, rect.center().y - 14.0), vec2(48.0, 28.0));
            painter.rect_filled(track, 14.0, if on { crate::theme::SUCCESS } else { p.border });
            painter.circle_filled(egui::pos2(egui::lerp(track.left() + 14.0..=track.right() - 14.0, t), track.center().y), 12.0, Color32::WHITE);
            right = track.left() - 8.0;
        }
    }
    let left = rect.left() + 64.0;
    let clip = egui::Rect::from_min_max(egui::pos2(left, rect.top()), egui::pos2(right, rect.bottom()));
    let line = |text: &str, size: f32, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(clip.width().max(10.0));
        ui.fonts(|f| f.layout_job(job))
    };
    let title = line(title, 16.0, p.text);
    if subtitle.is_empty() {
        painter.galley(egui::pos2(left, rect.center().y - title.size().y / 2.0), title, p.text);
    } else {
        let subtitle = line(subtitle, 13.0, p.muted);
        let top = rect.center().y - (title.size().y + 3.0 + subtitle.size().y) / 2.0;
        painter.galley(egui::pos2(left, top), title.clone(), p.text);
        painter.galley(egui::pos2(left, top + title.size().y + 3.0), subtitle, p.muted);
    }
    response
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Quiet,
    Danger,
}

/// Full-width action button.
pub fn button(ui: &mut Ui, p: &Palette, label: &str, kind: Kind, enabled: bool) -> Response {
    let (fill, text) = match kind {
        Kind::Primary => (PRIMARY, Color32::WHITE),
        Kind::Quiet => (p.raised, p.text),
        Kind::Danger => (crate::theme::ERROR.gamma_multiply(0.18), crate::theme::ERROR),
    };
    let button = egui::Button::new(RichText::new(label).size(17.0).color(text)).fill(fill).corner_radius(CornerRadius::same(14));
    ui.add_enabled_ui(enabled, |ui| ui.add_sized(vec2(ui.available_width(), 50.0), button)).inner
}

/// Small pill, e.g. "Install" at the end of a list row.
pub fn pill(ui: &mut Ui, label: &str, color: Color32, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(label).size(14.0).color(color)).fill(color.gamma_multiply(0.16)).corner_radius(CornerRadius::same(16));
    ui.add_enabled(enabled, button.min_size(vec2(72.0, 34.0)))
}

pub fn progress(ui: &mut Ui, p: &Palette, fraction: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, p.raised);
    let shown = ui.ctx().animate_value_with_time(ui.id().with("progress"), fraction.clamp(0.0, 1.0), 0.3);
    let mut done = rect;
    done.set_width((rect.width() * shown).max(6.0));
    ui.painter().rect_filled(done, 3.0, PRIMARY);
}

/// Selector with equally wide options.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, p: &Palette, current: T, options: &[(T, &str)]) -> Option<T> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    ui.painter().rect_filled(rect, 12.0, p.raised);
    let width = rect.width() / options.len() as f32;
    let mut chosen = None;
    for (i, (value, label)) in options.iter().enumerate() {
        let part = egui::Rect::from_min_size(rect.min + vec2(width * i as f32, 0.0), vec2(width, rect.height()));
        let response = ui.interact(part, ui.id().with(("segment", *label)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, *value == current, *label));
        let on = *value == current;
        if on {
            ui.painter().rect_filled(part.shrink(3.0), 10.0, if p.dark { p.border } else { p.card });
        }
        ui.painter().text(part.center(), Align2::CENTER_CENTER, label, FontId::proportional(14.5), if on { p.text } else { p.muted });
        if response.clicked() && !on {
            chosen = Some(*value);
        }
    }
    chosen
}

pub fn text_field(ui: &mut Ui, p: &Palette, value: &mut String, hint: &str, monospace: bool) -> Response {
    let font = if monospace { egui::TextStyle::Monospace } else { egui::TextStyle::Body };
    let edit = egui::TextEdit::singleline(value)
        .hint_text(RichText::new(hint).color(p.muted))
        .font(font)
        .margin(Margin::symmetric(14, 12))
        .background_color(p.raised)
        .desired_width(f32::INFINITY);
    ui.add(edit)
}

/// Icon-only button with an accessible name.
pub fn icon_button(ui: &mut Ui, p: &Palette, glyph: &str, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    if response.is_pointer_button_down_on() {
        ui.painter().circle_filled(rect.center(), 21.0, p.raised);
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(22.0), p.text);
    response
}

pub fn wrapped(ui: &mut Ui, text: impl Into<RichText>) {
    ui.add(egui::Label::new(text.into()).wrap());
}

/// Monospaced log that sticks to its end.
pub fn log_view(ui: &mut Ui, p: &Palette, text: &str, height: f32) {
    Frame::new()
        .fill(if p.dark { Color32::from_rgb(0x0E, 0x0E, 0x10) } else { Color32::from_rgb(0xFA, 0xFA, 0xFC) })
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).max_height(height).show(ui, |ui| {
                // Only the visible tail is laid out; long logs would cost every frame.
                let tail = droiddesk_core::text::tail(text, 12_000);
                ui.with_layout(Layout::top_down(Align::Min), |ui| wrapped(ui, RichText::new(tail).monospace().size(12.0).color(p.muted)));
            });
        });
}

/// Rotating arc. Asks for frames only while it is on screen.
pub fn spinner(ui: &mut Ui, size: f32, color: Color32, track: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let radius = size / 2.0 - 2.0;
    ui.painter().circle_stroke(rect.center(), radius, Stroke::new(3.5_f32, track));
    let start = (ui.input(|i| i.time) * 2.6) as f32 % std::f32::consts::TAU;
    let points = (0..=24).map(|i| rect.center() + radius * egui::Vec2::angled(start + i as f32 / 24.0 * 1.6)).collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(3.5_f32, color)));
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

pub fn outline(ui: &Ui, rect: egui::Rect, radius: f32, color: Color32) {
    ui.painter().rect_stroke(rect, radius, Stroke::new(1.0_f32, color), StrokeKind::Inside);
}
