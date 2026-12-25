// SPDX-License-Identifier: GPL-3.0-only
//! Runs an egui screen on an Android `Surface`. Each surface has one render thread that sleeps
//! until something happens; nothing is drawn while the screen is idle or hidden.
use droiddesk_core::{Error, Result};
use droiddesk_ui::{render::Renderer, Insets};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use jni::objects::JObject;
use jni::JNIEnv;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[link(name = "android")]
extern "C" {
    fn ANativeWindow_fromSurface(env: *mut c_void, surface: *mut c_void) -> *mut c_void;
    fn ANativeWindow_release(window: *mut c_void);
}

/// Owned reference to an `ANativeWindow`.
pub struct Window(*mut c_void);

// SAFETY: ANativeWindow is reference-counted with atomics and documented as usable from any
// thread; we hold exactly one reference and release it once.
unsafe impl Send for Window {}

impl Window {
    pub fn from_surface(env: &JNIEnv, surface: &JObject) -> Result<Self> {
        // SAFETY: both pointers come from the live JNI call we are in.
        let window =
            unsafe { ANativeWindow_fromSurface(env.get_raw().cast(), surface.as_raw().cast()) };
        if window.is_null() {
            Err(Error::other("the surface is gone"))
        } else {
            Ok(Self(window))
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: releases the reference taken in `from_surface`.
        unsafe { ANativeWindow_release(self.0) };
    }
}

/// What a surface shows. Called on the render thread only.
pub trait Screen: 'static {
    /// Colour behind everything; transparent for overlays.
    fn background(&self) -> egui::Color32;
    fn update(&mut self, ui: &mut egui::Ui, insets: Insets, dark: bool);
    /// After each frame; `keyboard` tells whether a text field has focus.
    fn after(&mut self, ctx: &egui::Context, keyboard: bool);
    /// Android's back gesture; false when there is nothing left to close.
    fn back(&mut self) -> bool {
        false
    }
}

enum Msg {
    /// New or removed window. The sender waits, because Android destroys the surface as soon
    /// as the callback returns.
    Window(Option<(Window, (u32, u32))>, SyncSender<()>),
    Events(Vec<Event>),
    Insets(Insets),
    Look {
        density: f32,
        dark: bool,
    },
    Back(Box<dyn FnOnce() + Send>),
    /// Describe every frame for the view of this kind from now on.
    Describe(i32),
    Repaint,
}

pub struct Surface {
    tx: Mutex<Sender<Msg>>,
    described: AtomicBool,
}

impl Surface {
    pub fn start<S: Screen>(
        name: &str,
        density: f32,
        dark: bool,
        make: impl Fn(&egui::Context) -> S + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new()
            .name(name.into())
            .stack_size(4 << 20)
            .spawn(move || {
                let ctx = egui::Context::default();
                let screen = make(&ctx);
                let make = Box::new(make);
                Loop {
                    ctx,
                    screen,
                    make,
                    renderer: None,
                    window: None,
                    density,
                    dark,
                    insets: Insets::default(),
                    start: Instant::now(),
                    events: vec![],
                    describe: None,
                }
                .run(&rx);
            });
        if let Err(e) = spawned {
            log::error!("render thread: {e}");
        }
        Self {
            tx: Mutex::new(tx),
            described: AtomicBool::new(false),
        }
    }

    fn send(&self, msg: Msg) {
        let _ = crate::jvm::lock(&self.tx).send(msg);
    }

    /// Returns once the render thread uses the window, or has let go of the old one.
    pub fn set_window(&self, window: Option<(Window, (u32, u32))>) {
        let (ack, done) = sync_channel(1);
        self.send(Msg::Window(window, ack));
        if done.recv_timeout(Duration::from_secs(3)).is_err() {
            log::error!("the render thread did not answer");
        }
    }
    pub fn events(&self, events: Vec<Event>) {
        if !events.is_empty() {
            self.send(Msg::Events(events));
        }
    }
    pub fn insets(&self, insets: Insets) {
        self.send(Msg::Insets(insets));
    }
    pub fn look(&self, density: f32, dark: bool) {
        self.send(Msg::Look { density, dark });
    }
    /// `otherwise` runs when the screen had nothing to close.
    pub fn back(&self, otherwise: impl FnOnce() + Send + 'static) {
        self.send(Msg::Back(Box::new(otherwise)));
    }
    /// Starts descriptions for accessibility services. Cheap to repeat.
    pub fn describe(&self, kind: i32) {
        if !self.described.swap(true, Ordering::Relaxed) {
            self.send(Msg::Describe(kind));
        }
    }
    pub fn repaint(&self) {
        self.send(Msg::Repaint);
    }
}

struct Loop<S> {
    ctx: egui::Context,
    screen: S,
    /// Makes the screen anew after the GPU driver dropped everything.
    make: Box<dyn Fn(&egui::Context) -> S>,
    /// Drops before the window it draws to.
    renderer: Option<Renderer>,
    window: Option<Window>,
    density: f32,
    dark: bool,
    insets: Insets,
    start: Instant,
    events: Vec<Event>,
    describe: Option<i32>,
}

impl<S: Screen> Loop<S> {
    fn run(mut self, rx: &Receiver<Msg>) {
        // When the next frame is due; `None` means only after a message.
        let mut due: Option<Instant> = None;
        loop {
            let first = match (due, &self.window) {
                (Some(at), Some(_)) => {
                    match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                        Ok(m) => Some(m),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                _ => match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                },
            };
            let mut dirty = first.is_none();
            // Everything that is waiting goes into one frame.
            for msg in first.into_iter().chain(rx.try_iter()) {
                self.handle(msg);
                dirty = true;
            }
            if dirty && self.window.is_some() {
                let delay = self.frame();
                due = (delay < Duration::from_secs(3600)).then(|| Instant::now() + delay);
            }
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Window(window, ack) => {
                if let Err(e) = self.set_window(window) {
                    log::error!("OpenGL ES: {e}");
                    self.forget_renderer();
                }
                let _ = ack.send(());
            }
            Msg::Events(events) => self.events.extend(events),
            Msg::Insets(insets) => {
                let closed = self.insets.keyboard > 0.0 && insets.keyboard == 0.0;
                self.insets = insets;
                if closed {
                    // Otherwise tapping the same field again would not bring the keyboard back.
                    self.ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id)
                        }
                    });
                }
            }
            Msg::Look { density, dark } => (self.density, self.dark) = (density, dark),
            Msg::Back(otherwise) => {
                if !self.screen.back() {
                    otherwise();
                }
            }
            Msg::Describe(kind) => {
                self.describe = Some(kind);
                self.ctx.enable_accesskit();
            }
            Msg::Repaint => {}
        }
    }

    fn set_window(&mut self, window: Option<(Window, (u32, u32))>) -> Result<()> {
        let Some((window, size)) = window else {
            if let Some(r) = &mut self.renderer {
                r.detach()?;
            }
            self.window = None;
            return Ok(());
        };
        if self.renderer.is_none() {
            self.renderer = Some(Renderer::windowless()?);
        }
        let Some(r) = &mut self.renderer else {
            return Ok(());
        };
        if self.window.as_ref().is_some_and(|w| w.0 == window.0) {
            r.set_size(size);
        } else {
            // SAFETY: the reference is kept in `self.window` until after the next `attach`,
            // `detach` or drop of the renderer.
            unsafe { r.attach(window.0, size) }?;
        }
        self.window = Some(window);
        Ok(())
    }

    /// Starts over with a new context. egui's textures lived in the old one.
    fn forget_renderer(&mut self) {
        self.renderer = None;
        self.window = None;
        self.ctx = egui::Context::default();
        if self.describe.is_some() {
            self.ctx.enable_accesskit();
        }
        self.screen = (self.make)(&self.ctx);
    }

    /// Draws once and returns when the next frame is wanted.
    fn frame(&mut self) -> Duration {
        let Some(renderer) = &mut self.renderer else {
            return Duration::MAX;
        };
        let (w, h) = renderer.size();
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(w as f32, h as f32) / self.density,
            )),
            time: Some(self.start.elapsed().as_secs_f64()),
            events: std::mem::take(&mut self.events),
            max_texture_side: Some(renderer.max_texture_side()),
            focused: true,
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(self.density);
        let (screen, insets, dark) = (&mut self.screen, self.insets, self.dark);
        let mut output = self.ctx.run_ui(input, |ui| screen.update(ui, insets, dark));
        let tree = output.platform_output.accesskit_update.take();
        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |v| v.repaint_delay);
        let background = self.screen.background();
        if let Err(e) = renderer.paint(&self.ctx, output, background) {
            // Typically EGL_CONTEXT_LOST after a driver reset.
            log::error!("{e}");
            let again = self.window.take().map(|w| (w, renderer.size()));
            self.forget_renderer();
            if let Err(e) = self.set_window(again) {
                log::error!("OpenGL ES: {e}");
                self.forget_renderer();
            }
            return Duration::from_millis(200);
        }
        if let (Some(kind), Some(tree)) = (self.describe, tree) {
            crate::accessibility::update(kind, tree);
        }
        self.screen
            .after(&self.ctx, self.ctx.egui_wants_keyboard_input());
        delay
    }
}

/// egui events for one finger or mouse action, in points.
pub fn pointer_events(action: i32, at: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    match action {
        0 => vec![Event::PointerMoved(at), button(true)],
        1 => vec![Event::PointerMoved(at), button(false), Event::PointerGone],
        2 => vec![Event::PointerMoved(at)],
        3 => vec![Event::PointerGone],
        _ => vec![],
    }
}

/// egui events for an Android key. Characters arrive as text.
pub fn key_events(code: i32, unicode: u32, down: bool) -> Vec<Event> {
    use droiddesk_display::keys::code as k;
    let key = match code {
        k::DEL => Some(Key::Backspace),
        k::FORWARD_DEL => Some(Key::Delete),
        k::ENTER | 160 => Some(Key::Enter),
        k::TAB => Some(Key::Tab),
        k::ESCAPE => Some(Key::Escape),
        k::DPAD_UP => Some(Key::ArrowUp),
        k::DPAD_DOWN => Some(Key::ArrowDown),
        k::DPAD_LEFT => Some(Key::ArrowLeft),
        k::DPAD_RIGHT => Some(Key::ArrowRight),
        k::MOVE_HOME => Some(Key::Home),
        k::MOVE_END => Some(Key::End),
        _ => None,
    };
    if let Some(key) = key {
        return vec![Event::Key {
            key,
            physical_key: None,
            pressed: down,
            repeat: false,
            modifiers: Modifiers::NONE,
        }];
    }
    match char::from_u32(unicode).filter(|c| down && !c.is_control()) {
        Some(c) => vec![Event::Text(c.to_string())],
        None => vec![],
    }
}

/// Text from the on-screen keyboard: `back` characters replaced by `text`.
pub fn typed_events(back: usize, text: &str) -> Vec<Event> {
    let tap = |code| {
        key_events(code, 0, true)
            .into_iter()
            .chain(key_events(code, 0, false))
    };
    let mut out: Vec<Event> = (0..back)
        .flat_map(|_| tap(droiddesk_display::keys::code::DEL))
        .collect();
    for (i, part) in text.split('\n').enumerate() {
        if i > 0 {
            out.extend(tap(droiddesk_display::keys::code::ENTER));
        }
        if !part.is_empty() {
            out.push(Event::Text(part.to_owned()));
        }
    }
    out
}
