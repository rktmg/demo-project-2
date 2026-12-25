// SPDX-License-Identifier: GPL-3.0-only
//! What Android draws above the Linux desktop: loading screen, floating controls, extra keys.
use crate::images::Images;
use crate::theme::{self, PRIMARY};
use crate::{widgets, Insets};
use droiddesk_config::InputMode;
use droiddesk_display::keys::{ExtraKey, ExtraKeys, KeyAction, Sticky, EXTRA_KEYS};
use droiddesk_runtime::icons::Icon;
use droiddesk_runtime::model::SessionState;
use droiddesk_runtime::Engine;
use egui::{pos2, vec2, Align2, Color32, Context, FontId, Pos2, Rect, RichText, Sense};
use egui_phosphor::regular as icon;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const LOGO: &[u8] = include_bytes!("../../../assets/logo.png");
const HANDLE: f32 = 52.0;
const MARGIN: f32 = 8.0;
const FADE_AFTER: Duration = Duration::from_secs(3);
const REVEAL: Duration = Duration::from_millis(350);
const KEYS_HEIGHT: f32 = 46.0;

const MESSAGES: [&str; 6] = [
    "Waking up your portable Linux workspace",
    "Connecting Android to your Linux desktop",
    "Starting the desktop engine and services",
    "Loading your apps, icons, and shortcuts",
    "Preparing panels, wallpaper, and workspace",
    "Almost ready",
];

#[derive(Clone, Debug, PartialEq)]
pub enum OverlayAction {
    Keys(Vec<KeyAction>),
    ShowKeyboard,
    NextInputMode,
}

pub struct Overlay {
    images: Images,
    /// Shared with whoever receives text from the on-screen keyboard.
    pub extra: Arc<Mutex<ExtraKeys>>,
    /// Centre of the round handle; `None` until the first layout.
    handle: Option<Pos2>,
    open: bool,
    touched: Instant,
    revealed: Option<Instant>,
    held: Option<ExtraKey>,
    /// Regions that take touches; everything else belongs to the desktop.
    solid: Vec<Rect>,
    themed: bool,
}

impl Overlay {
    pub fn new(ctx: &Context) -> Self {
        crate::fonts::install(ctx);
        Self {
            images: Images::default(),
            extra: Arc::default(),
            handle: None,
            open: false,
            touched: Instant::now(),
            revealed: None,
            held: None,
            solid: vec![],
            themed: false,
        }
    }

    fn keys(&self) -> MutexGuard<'_, ExtraKeys> {
        self.extra.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Regions that take touches, in points.
    pub fn solid(&self) -> &[Rect] {
        &self.solid
    }

    /// Whether a touch at `at` (points) is for the overlay.
    pub fn takes(&self, at: Pos2) -> bool {
        self.solid.iter().any(|r| r.contains(at))
    }

    /// `dock` is the height of the desktop's own dock in points; controls start above it.
    pub fn update(
        &mut self,
        ctx: &Context,
        engine: &Engine,
        insets: Insets,
        dock: f32,
        mode: InputMode,
        system_dark: bool,
    ) -> Vec<OverlayAction> {
        let palette = theme::palette(engine.settings().theme, system_dark);
        if !std::mem::replace(&mut self.themed, true) {
            theme::apply(ctx, &palette);
        }
        self.solid.clear();
        let mut out = vec![];
        let (session, since, first) = {
            let m = engine.model();
            (m.session, m.starting_since, m.first_start)
        };
        if session == SessionState::Running {
            let since = *self.revealed.get_or_insert_with(Instant::now);
            let faded = (since.elapsed().as_secs_f32() / REVEAL.as_secs_f32()).min(1.0);
            if faded < 1.0 {
                self.loading(ctx, &palette, 1.0 - faded, None, first);
                ctx.request_repaint();
            }
            self.controls(ctx, dock, mode, &mut out);
            if insets.keyboard > 0.0 {
                self.extra_keys(ctx, insets.keyboard, &mut out);
            } else {
                self.held = None;
                let released = self.keys().release_all();
                if !released.is_empty() {
                    out.push(OverlayAction::Keys(released));
                }
            }
        } else {
            self.revealed = None;
            self.solid.push(Rect::EVERYTHING);
            self.loading(ctx, &palette, 1.0, since, first);
        }
        out
    }

    fn loading(
        &mut self,
        ctx: &Context,
        p: &theme::Palette,
        alpha: f32,
        since: Option<Instant>,
        first: bool,
    ) {
        let screen = ctx.content_rect();
        let logo = self
            .images
            .get(ctx, "logo", || Some(Icon::Png(LOGO.to_vec())));
        egui::Area::new(egui::Id::unique("loading"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                ui.set_clip_rect(screen);
                ui.painter().rect_filled(screen, 0.0, p.background);
                ui.scope_builder(egui::UiBuilder::new().max_rect(screen), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space((screen.height() * 0.5 - 170.0).max(16.0));
                        if let Some(id) = logo {
                            widgets::picture(ui, id, 104.0);
                        }
                        ui.add_space(12.0);
                        ui.label(RichText::new("DroidDesk").size(28.0));
                        ui.add_space(14.0);
                        if alpha >= 1.0 {
                            widgets::spinner(ui, 40.0, PRIMARY, p.raised);
                        }
                        ui.add_space(12.0);
                        let elapsed = since.map_or(0, |s| s.elapsed().as_secs());
                        let message = MESSAGES[((elapsed / 5) as usize).min(MESSAGES.len() - 1)];
                        widgets::status(ui, RichText::new(message).size(15.0).color(p.text), false);
                        let estimate = if first { 30 } else { 10 };
                        let left = estimate - (elapsed as i64).min(estimate);
                        let text = if left > 0 {
                            format!("About {left} seconds remaining")
                        } else {
                            "Finishing up...".into()
                        };
                        ui.label(RichText::new(text).size(13.0).color(p.muted));
                    });
                });
            });
    }

    fn controls(
        &mut self,
        ctx: &Context,
        dock: f32,
        mode: InputMode,
        out: &mut Vec<OverlayAction>,
    ) {
        let screen = ctx.content_rect();
        let start = pos2(
            screen.right() - MARGIN - HANDLE / 2.0,
            screen.bottom() - dock - MARGIN - HANDLE / 2.0,
        );
        // Rotating the phone must not leave the handle outside.
        let inside = screen.shrink(MARGIN + HANDLE / 2.0);
        let handle = inside.clamp(self.handle.unwrap_or(start));
        self.handle = Some(handle);
        if self.open {
            self.pill(ctx, handle, mode, out);
            return;
        }
        let rect = Rect::from_center_size(handle, vec2(HANDLE, HANDLE));
        self.solid.push(rect.expand(4.0));
        egui::Area::new(egui::Id::unique("handle"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let (_, response) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
                widgets::describe(
                    &response,
                    egui::Role::Button,
                    "Show desktop controls",
                    |_| {},
                );
                if response.is_pointer_button_down_on() || response.dragged() {
                    self.touched = Instant::now();
                }
                if response.dragged() {
                    self.handle = Some(handle + response.drag_delta());
                }
                if response.drag_stopped() {
                    let x = if handle.x < screen.center().x {
                        inside.left()
                    } else {
                        inside.right()
                    };
                    self.handle = Some(pos2(x, handle.y));
                    ctx.request_repaint();
                }
                if response.clicked() {
                    self.open = true;
                    ctx.request_repaint();
                }
                let idle = self.touched.elapsed() >= FADE_AFTER;
                if !idle {
                    ctx.request_repaint_after(
                        FADE_AFTER.saturating_sub(self.touched.elapsed())
                            + Duration::from_millis(20),
                    );
                }
                let alpha =
                    ctx.animate_bool_with_time(egui::Id::unique("handle-alpha"), !idle, 0.4) * 0.6
                        + 0.4;
                let painter = ui.painter();
                painter.rect_filled(rect, 14.0, Color32::from_black_alpha((170.0 * alpha) as u8));
                for (radius, strength) in [(18.0, 45.0), (14.0, 90.0), (10.0, 240.0)] {
                    painter.circle_filled(
                        rect.center(),
                        radius,
                        Color32::from_white_alpha((strength * alpha) as u8),
                    );
                }
            });
    }

    fn pill(&mut self, ctx: &Context, handle: Pos2, mode: InputMode, out: &mut Vec<OverlayAction>) {
        let size = vec2(248.0, 52.0);
        let screen = ctx.content_rect().shrink(MARGIN);
        let min = pos2(
            (handle.x + HANDLE / 2.0 - size.x)
                .clamp(screen.left(), (screen.right() - size.x).max(screen.left())),
            handle.y - size.y / 2.0,
        );
        let rect = Rect::from_min_size(min, size);
        self.solid.push(rect.expand(4.0));
        egui::Area::new(egui::Id::unique("controls"))
            .order(egui::Order::Foreground)
            .fixed_pos(min)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().rect_filled(
                    rect,
                    26.0,
                    Color32::from_rgba_unmultiplied(22, 26, 34, 225),
                );
                widgets::outline(ui, rect, 26.0, Color32::from_white_alpha(40));
                let part = |x0: f32, x1: f32| {
                    Rect::from_min_max(
                        pos2(rect.left() + x0, rect.top()),
                        pos2(rect.left() + x1, rect.bottom()),
                    )
                };
                let tap = |area: Rect, text: String, name: &str| {
                    let r = ui.interact(area, ui.scope_id().with(name), Sense::click());
                    widgets::describe(&r, egui::Role::Button, name, |_| {});
                    if r.is_pointer_button_down_on() {
                        ui.painter().rect_filled(
                            area.shrink(4.0),
                            20.0,
                            Color32::from_white_alpha(40),
                        );
                    }
                    ui.painter().text(
                        area.center(),
                        Align2::CENTER_CENTER,
                        text,
                        FontId::proportional(17.0),
                        Color32::WHITE,
                    );
                    r.clicked()
                };
                if tap(part(0.0, 52.0), icon::KEYBOARD.into(), "Show keyboard") {
                    out.push(OverlayAction::ShowKeyboard);
                }
                let glyph = if mode == InputMode::Trackpad {
                    icon::MOUSE
                } else {
                    icon::HAND_POINTING
                };
                if tap(
                    part(52.0, 196.0),
                    format!("{glyph}  {}", mode.label()),
                    "Change input mode",
                ) {
                    out.push(OverlayAction::NextInputMode);
                }
                if tap(part(196.0, 248.0), icon::X.into(), "Hide desktop controls") {
                    self.open = false;
                    self.touched = Instant::now();
                    ctx.request_repaint();
                }
            });
    }

    fn extra_keys(&mut self, ctx: &Context, keyboard: f32, out: &mut Vec<OverlayAction>) {
        let screen = ctx.content_rect();
        let bar = Rect::from_min_size(
            pos2(screen.left(), screen.bottom() - keyboard - KEYS_HEIGHT),
            vec2(screen.width(), KEYS_HEIGHT),
        );
        self.solid.push(bar);
        egui::Area::new(egui::Id::unique("extra-keys"))
            .order(egui::Order::Foreground)
            .fixed_pos(bar.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(bar);
                ui.painter().rect_filled(
                    bar,
                    0.0,
                    Color32::from_rgba_unmultiplied(20, 26, 36, 245),
                );
                ui.set_width(bar.width());
                egui::ScrollArea::horizontal()
                    .scroll_source(widgets::DRAG)
                    .auto_shrink([false, false])
                    .max_height(KEYS_HEIGHT)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.add_space(4.0);
                            for key in EXTRA_KEYS {
                                self.extra_key(ui, *key, out);
                            }
                        });
                    });
            });
    }

    fn extra_key(&mut self, ui: &mut egui::Ui, key: ExtraKey, out: &mut Vec<OverlayAction>) {
        let width = (key.label().chars().count() as f32 * 9.0 + 20.0).max(46.0);
        let (rect, r) = ui.allocate_exact_size(vec2(width, KEYS_HEIGHT), Sense::click());
        widgets::describe(&r, egui::Role::Button, key.label(), |_| {});
        let state = if let ExtraKey::Modifier(_, m) = key {
            self.keys().sticky(m)
        } else {
            Sticky::Off
        };
        let down = r.is_pointer_button_down_on();
        let fill = match state {
            Sticky::Off if down => Color32::from_rgb(70, 84, 106),
            Sticky::Off => Color32::from_rgb(40, 50, 66),
            Sticky::Once => Color32::from_rgb(38, 110, 200),
            Sticky::Locked => Color32::from_rgb(20, 150, 110),
        };
        ui.painter()
            .rect_filled(rect.shrink2(vec2(0.0, 4.0)), 7.0, fill);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            key.label(),
            FontId::proportional(14.5),
            Color32::WHITE,
        );
        if let ExtraKey::Code(..) = key {
            // Held while touched, so the X server repeats arrows and the like.
            if down && self.held.is_none() {
                self.held = Some(key);
                out.push(OverlayAction::Keys(self.keys().press(key)));
            } else if !down && self.held == Some(key) {
                self.held = None;
                out.push(OverlayAction::Keys(self.keys().release(key)));
            }
        } else if r.clicked() {
            out.push(OverlayAction::Keys(self.keys().press(key)));
        }
    }
}
