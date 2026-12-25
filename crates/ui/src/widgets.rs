// SPDX-License-Identifier: GPL-3.0-only
//! Building blocks shared by the screens.
use crate::theme::{Palette, PRIMARY};
use egui::{
    vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Response, RichText,
    Role, Sense, Stroke, StrokeKind, Ui,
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
        heading(ui, RichText::new(title).size(14.0).color(p.muted), 2);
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
    /// One of several; whether it is the chosen one is seen on the icon.
    Choice(bool),
}

/// Tells screen readers what a painted widget is. egui only knows its place and size.
pub fn describe(
    r: &Response,
    role: Role,
    label: &str,
    more: impl FnOnce(&mut egui::accesskit::Node),
) {
    let label = label.to_owned();
    r.ctx.accesskit_node_builder(r.id, |node| {
        node.set_role(role);
        // AccessKit reads the words of plain text from its value.
        if role == Role::Label {
            node.set_value(label);
        } else {
            node.set_label(label);
        }
        node.set_bounds(egui::accesskit::Rect {
            x0: r.rect.min.x.into(),
            y0: r.rect.min.y.into(),
            x1: r.rect.max.x.into(),
            y1: r.rect.max.y.into(),
        });
        if r.sense.senses_click() && r.enabled() {
            node.add_action(egui::accesskit::Action::Click);
            node.add_action(egui::accesskit::Action::Focus);
        }
        if !r.enabled() {
            node.set_disabled();
        }
        more(node);
    });
}

/// Title of a screen (level 1) or a part of it (level 2). Screen readers can jump between them.
pub fn heading(ui: &mut Ui, text: RichText, level: usize) {
    let label = text.text().to_owned();
    let r = ui.label(text);
    describe(&r, Role::Heading, &label, |n| n.set_level(level));
}

/// A symbol that only decorates the text next to it.
pub fn glyph(ui: &mut Ui, glyph: &str, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size + 2.0), Sense::hover());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(size),
        color,
    );
}

/// A picture that only decorates.
pub fn picture(ui: &mut Ui, texture: egui::TextureId, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), Sense::hover());
    let all = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(texture, rect, all, Color32::WHITE);
}

/// Text that is read out when it changes, such as the state of a running task.
pub fn status(ui: &mut Ui, text: RichText, truncate: bool) {
    let label = text.text().to_owned();
    let widget = egui::Label::new(text);
    let r = ui.add(if truncate {
        widget.truncate()
    } else {
        widget.wrap()
    });
    describe(&r, Role::Status, &label, |n| {
        n.set_live(egui::accesskit::Live::Polite)
    });
}

/// Settings-style row. The whole row is the touch target. With [`Trail::None`] it only informs.
pub fn row(
    ui: &mut Ui,
    p: &Palette,
    lead: Lead,
    title: &str,
    subtitle: &str,
    trail: Trail,
) -> Response {
    let width = ui.available_width();
    let height = if subtitle.is_empty() { 54.0 } else { 64.0 };
    let sense = if matches!(trail, Trail::None) {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let mut spoken = title.to_owned();
    // Icons are letters of a private alphabet; read aloud they are noise.
    let words = |t: &str| {
        t.chars()
            .any(|c| c.is_alphanumeric() && !('\u{e000}'..='\u{f8ff}').contains(&c))
    };
    for part in [subtitle, if let Trail::Value(v) = trail { v } else { "" }] {
        if words(part) {
            spoken = format!("{spoken}, {part}");
        }
    }
    match trail {
        Trail::None => describe(&response, Role::Label, &spoken, |_| {}),
        Trail::Switch(on) => describe(&response, Role::Switch, &spoken, |n| {
            n.set_toggled(on.into())
        }),
        Trail::Choice(chosen) => describe(&response, Role::RadioButton, &spoken, |n| {
            n.set_toggled(chosen.into())
        }),
        Trail::Chevron | Trail::Value(_) => describe(&response, Role::Button, &spoken, |_| {}),
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, 0.0, p.raised);
    }
    let icon = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        vec2(36.0, 36.0),
    );
    match lead {
        Lead::Icon(glyph, color) => {
            painter.rect_filled(
                icon,
                10.0,
                color.gamma_multiply(if p.dark { 0.24 } else { 0.16 }),
            );
            painter.text(
                icon.center(),
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(20.0),
                color,
            );
        }
        Lead::Image(texture) => {
            painter.image(
                texture,
                icon,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }
    let mut right = rect.right() - 16.0;
    match trail {
        Trail::None | Trail::Choice(_) => {}
        Trail::Chevron => {
            painter.text(
                egui::pos2(right, rect.center().y),
                Align2::RIGHT_CENTER,
                egui_phosphor::regular::CARET_RIGHT,
                FontId::proportional(16.0),
                p.muted,
            );
            right -= 24.0;
        }
        Trail::Value(text) => {
            let r = painter.text(
                egui::pos2(right, rect.center().y),
                Align2::RIGHT_CENTER,
                text,
                FontId::proportional(14.0),
                p.muted,
            );
            right = r.left() - 8.0;
        }
        Trail::Switch(on) => {
            let t = ui.ctx().animate_bool(response.id, on);
            let track = egui::Rect::from_min_size(
                egui::pos2(right - 48.0, rect.center().y - 14.0),
                vec2(48.0, 28.0),
            );
            painter.rect_filled(
                track,
                14.0,
                if on { crate::theme::SUCCESS } else { p.border },
            );
            painter.circle_filled(
                egui::pos2(
                    egui::lerp(track.left() + 14.0..=track.right() - 14.0, t),
                    track.center().y,
                ),
                12.0,
                Color32::WHITE,
            );
            right = track.left() - 8.0;
        }
    }
    let left = rect.left() + 64.0;
    let clip = egui::Rect::from_min_max(
        egui::pos2(left, rect.top()),
        egui::pos2(right, rect.bottom()),
    );
    let line = |text: &str, size: f32, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(size),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(clip.width().max(10.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let title = line(title, 16.0, p.text);
    if subtitle.is_empty() {
        painter.galley(
            egui::pos2(left, rect.center().y - title.size().y / 2.0),
            title,
            p.text,
        );
    } else {
        let subtitle = line(subtitle, 13.0, p.muted);
        let top = rect.center().y - (title.size().y + 3.0 + subtitle.size().y) / 2.0;
        painter.galley(egui::pos2(left, top), title.clone(), p.text);
        painter.galley(
            egui::pos2(left, top + title.size().y + 3.0),
            subtitle,
            p.muted,
        );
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
        Kind::Danger => (
            crate::theme::ERROR.gamma_multiply(0.18),
            crate::theme::ERROR,
        ),
    };
    let button = egui::Button::new(RichText::new(label).size(17.0).color(text))
        .fill(fill)
        .corner_radius(CornerRadius::same(14));
    ui.add_enabled_ui(enabled, |ui| {
        ui.add_sized(vec2(ui.available_width(), 50.0), button)
    })
    .inner
}

/// Small pill, e.g. "Install" at the end of a list row. `name` says what it acts on.
pub fn pill(ui: &mut Ui, label: &str, name: &str, color: Color32, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(label).size(14.0).color(color))
        .fill(color.gamma_multiply(0.16))
        .corner_radius(CornerRadius::same(16));
    let r = ui.add_enabled(enabled, button.min_size(vec2(72.0, 34.0)));
    describe(&r, Role::Button, name, |_| {});
    r
}

pub fn progress(ui: &mut Ui, p: &Palette, fraction: f32) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    describe(&r, Role::ProgressIndicator, "Progress", |n| {
        n.set_numeric_value((f64::from(fraction.clamp(0.0, 1.0)) * 100.0).round());
        n.set_min_numeric_value(0.0);
        n.set_max_numeric_value(100.0);
    });
    ui.painter().rect_filled(rect, 3.0, p.raised);
    let shown = ui.ctx().animate_value_with_time(
        ui.scope_id().with("progress"),
        fraction.clamp(0.0, 1.0),
        0.3,
    );
    let mut done = rect;
    done.set_width((rect.width() * shown).max(6.0));
    ui.painter().rect_filled(done, 3.0, PRIMARY);
}

/// Selector with equally wide options.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: &Palette,
    current: T,
    options: &[(T, &str)],
) -> Option<T> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    ui.painter().rect_filled(rect, 12.0, p.raised);
    let width = rect.width() / options.len() as f32;
    let mut chosen = None;
    for (i, (value, label)) in options.iter().enumerate() {
        let part = egui::Rect::from_min_size(
            rect.min + vec2(width * i as f32, 0.0),
            vec2(width, rect.height()),
        );
        let response = ui.interact(
            part,
            ui.scope_id().with(("segment", *label)),
            Sense::click(),
        );
        describe(&response, Role::RadioButton, label, |n| {
            n.set_toggled((*value == current).into())
        });
        let on = *value == current;
        if on {
            ui.painter().rect_filled(
                part.shrink(3.0),
                10.0,
                if p.dark { p.border } else { p.card },
            );
        }
        ui.painter().text(
            part.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(14.5),
            if on { p.text } else { p.muted },
        );
        if response.clicked() && !on {
            chosen = Some(*value);
        }
    }
    chosen
}

pub fn text_field(
    ui: &mut Ui,
    p: &Palette,
    value: &mut String,
    hint: &str,
    monospace: bool,
) -> Response {
    let font = if monospace {
        egui::TextStyle::Monospace
    } else {
        egui::TextStyle::Body
    };
    let edit = egui::TextEdit::singleline(value)
        .hint_text(RichText::new(hint).color(p.muted))
        .font(font)
        .margin(Margin::symmetric(14, 12))
        .background_color(p.raised)
        .desired_width(f32::INFINITY);
    let r = ui.add(edit);
    // egui moves the focus only for a finger. A screen reader sends a click without a position.
    if ui.input(|i| i.has_accesskit_action_request(r.id, egui::accesskit::Action::Click)) {
        r.request_focus();
    }
    // The hint disappears with the first letter; its meaning must not.
    r.ctx
        .accesskit_node_builder(r.id, |n| n.set_label(hint.to_owned()));
    r
}

/// Icon-only button with an accessible name.
pub fn icon_button(ui: &mut Ui, p: &Palette, glyph: &str, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::click());
    describe(&response, Role::Button, name, |_| {});
    if response.is_pointer_button_down_on() {
        ui.painter().circle_filled(rect.center(), 21.0, p.raised);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(22.0),
        p.text,
    );
    response
}

pub fn wrapped(ui: &mut Ui, text: impl Into<RichText>) {
    ui.add(egui::Label::new(text.into()).wrap());
}

/// Monospaced log that sticks to its end.
pub fn log_view(ui: &mut Ui, p: &Palette, text: &str, height: f32) {
    Frame::new()
        .fill(if p.dark {
            Color32::from_rgb(0x0E, 0x0E, 0x10)
        } else {
            Color32::from_rgb(0xFA, 0xFA, 0xFC)
        })
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            scroll(ui, "log", Some(height), true, |ui| {
                // Only the visible tail is laid out; long logs would cost every frame.
                let tail = droiddesk_core::text::tail(text, 12_000);
                if tail.trim().is_empty() {
                    return;
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    wrapped(
                        ui,
                        RichText::new(tail).monospace().size(12.0).color(p.muted),
                    )
                });
            });
        });
}

/// Rotating arc. Asks for frames only while it is on screen.
pub fn spinner(ui: &mut Ui, size: f32, color: Color32, track: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    spinner_at(ui, rect.center(), size, color, track);
}

pub fn spinner_at(ui: &Ui, center: egui::Pos2, size: f32, color: Color32, track: Color32) {
    let (radius, width) = (size / 2.0 - 2.0, (size / 9.0).clamp(2.0, 3.5));
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(width, track));
    let start = (ui.input(|i| i.time) * 2.6) as f32 % std::f32::consts::TAU;
    let points = (0..=24)
        .map(|i| center + radius * egui::Vec2::angled(start + i as f32 / 24.0 * 1.6))
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(width, color)));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}

pub fn outline(ui: &Ui, rect: egui::Rect, radius: f32, color: Color32) {
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, color),
        StrokeKind::Inside,
    );
}

/// Scrolls by dragging anywhere. Unlike egui's default this does not wait for proof of a touch
/// screen, which our input events do not carry. The bar only shows the position: it is too thin
/// for a finger, and a screen reader would stop at it.
pub const DRAG: egui::containers::scroll_area::ScrollSource =
    egui::containers::scroll_area::ScrollSource {
        drag: egui::containers::scroll_area::DragScroll::Always,
        scroll_bar: false,
        mouse_wheel: true,
    };

/// Vertical list that fills the space or `height`. Screen readers can turn its pages.
pub fn scroll<R>(
    ui: &mut Ui,
    id: &str,
    height: Option<f32>,
    stick_to_bottom: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    use egui::accesskit::Action;
    let view = ui.make_persistent_id((id, "view"));
    let mut rect = ui.available_rect_before_wrap();
    if let Some(h) = height {
        rect.set_height(h.min(rect.height()));
    }
    // egui answers these requests with a fixed small step; add the rest of a page.
    // `interact` takes them out of the queue, so look first.
    let asked = |a| ui.input(|i| i.num_accesskit_action_requests(view, a)) as f32;
    let pages = asked(Action::ScrollUp) - asked(Action::ScrollDown);
    let r = ui.interact(rect, view, Sense::hover());
    describe(&r, Role::ScrollView, "", |n| {
        n.clear_label();
        n.set_clips_children();
    });
    let mut area = egui::ScrollArea::vertical()
        .scroll_source(DRAG)
        .id_salt(id)
        .auto_shrink([false, false])
        .stick_to_bottom(stick_to_bottom);
    if let Some(h) = height {
        area = area.max_height(h);
    }
    let out = area.show(ui, |ui| {
        if pages != 0.0 {
            ui.scroll_with_delta_animation(
                vec2(0.0, pages * (rect.height() * 0.8 - 100.0).max(0.0)),
                egui::style::ScrollAnimation::none(),
            );
        }
        ui.scope_builder(egui::UiBuilder::new().accessibility_parent(view), add)
            .inner
    });
    let hidden = (out.content_size.y - out.inner_rect.height()).max(0.0);
    let offset = out.state.clamped_offset().y.clamp(0.0, hidden);
    r.ctx.accesskit_node_builder(view, |n| {
        n.set_scroll_y(offset.into());
        n.set_scroll_y_min(0.0);
        n.set_scroll_y_max(hidden.into());
        if offset > 0.5 {
            n.add_action(Action::ScrollUp);
        }
        if offset < hidden - 0.5 {
            n.add_action(Action::ScrollDown);
        }
    });
    out.inner
}
