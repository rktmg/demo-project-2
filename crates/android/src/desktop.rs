// SPDX-License-Identifier: GPL-3.0-only
//! The full-screen Linux desktop: libXlorie's view, our overlay above it, and input.
//!
//! Everything here runs on Android's main thread unless noted. Calls into libXlorie can call
//! back into `resetIme` at once, so no lock is ever held across them.
use crate::entry;
use crate::jvm::{
    self, call, call_bool, call_float, call_int, call_obj, class, context, err, jstr, lock, logged,
    new, post, static_call, string, with, LORIE_VIEW,
};
use crate::platform::own_intent;
use crate::surface::{Screen, Surface};
use droiddesk_config::InputMode;
use droiddesk_core::{Error, Result};
use droiddesk_display::gesture::{
    self, Action, Finger, Gestures, Phase, TouchEvent, TouchPhase, Tuning,
};
use droiddesk_display::keys::{ExtraKeys, KeyAction, KeyInput, KeyResult, Keyboard};
use droiddesk_display::{desktop_size, pt, Viewport};
use droiddesk_glue::{KIND_OVERLAY, VIEW};
use droiddesk_runtime::model::{SessionState, Tone};
use droiddesk_runtime::Engine;
use droiddesk_ui::{Insets, Overlay, OverlayAction};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;
use std::os::fd::{AsRawFd, IntoRawFd};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Duration;

const MATCH_PARENT: i32 = -1;
const X_SERVER_LIMIT: Duration = Duration::from_secs(15);

struct Desk {
    activity: GlobalRef,
    view: GlobalRef,
    overlay: Arc<Surface>,
}

/// The visible desktop activity, if any.
static DESK: Mutex<Option<Desk>> = Mutex::new(None);
/// libXlorie keeps a reference to its view forever, so there is one for the whole process.
static LORIE: Mutex<Option<GlobalRef>> = Mutex::new(None);
/// Process id of the X server we are connected to, 0 for none.
static SERVER: AtomicI32 = AtomicI32::new(0);
static CONNECTING: AtomicBool = AtomicBool::new(false);
static INPUT: Mutex<Option<Input>> = Mutex::new(None);
/// Sticky modifiers of the extra-keys bar.
static EXTRA: RwLock<Option<Arc<Mutex<ExtraKeys>>>> = RwLock::new(None);
/// Parts of the overlay that take touches, in points.
static SOLID: Mutex<Vec<egui::Rect>> = Mutex::new(Vec::new());
/// Text went out since the keyboard was last reset.
static TYPED: AtomicBool = AtomicBool::new(false);
static CLIP_SEEN: Mutex<i64> = Mutex::new(0);
/// We are changing Android's clipboard ourselves.
static CLIP_OURS: AtomicBool = AtomicBool::new(false);
static KEYBOARD_OPEN: AtomicBool = AtomicBool::new(false);

struct Input {
    gestures: Gestures,
    keyboard: Keyboard,
    buttons: i32,
    viewport: Viewport,
    surface: (u32, u32),
    desktop: (u32, u32),
    stylus: bool,
    tick_at: Option<u64>,
}

fn with_input<T>(f: impl FnOnce(&mut Input) -> T) -> T {
    let mut guard = lock(&INPUT);
    let input = guard.get_or_insert_with(|| {
        let mode = entry::engine().map_or(InputMode::Trackpad, |e| e.settings().input_mode);
        let density = with(|env| entry::density(env, context())).unwrap_or(2.0);
        Input {
            gestures: Gestures::new(mode, Tuning::for_density(density)),
            keyboard: Keyboard::default(),
            buttons: 0,
            viewport: Viewport::default(),
            surface: (0, 0),
            desktop: (0, 0),
            stylus: false,
            tick_at: None,
        }
    });
    f(input)
}

fn lorie() -> Option<GlobalRef> {
    lock(&LORIE).clone()
}

pub fn view() -> Option<GlobalRef> {
    lorie()
}

pub fn repaint() {
    let overlay = lock(&DESK).as_ref().map(|d| d.overlay.clone());
    if let Some(o) = overlay {
        o.repaint();
    }
}

/// Closes the activity. Any thread.
pub fn finish() {
    let Some(activity) = lock(&DESK).as_ref().map(|d| d.activity.clone()) else {
        return;
    };
    post(0, move |env| {
        logged(
            "close desktop",
            call(env, activity.as_obj(), "finishAndRemoveTask", "()V", &[]),
        );
    });
}

// ── Overlay ──

struct OverlayScreen {
    overlay: Overlay,
    engine: Engine,
    actions: Vec<OverlayAction>,
}

impl Screen for OverlayScreen {
    fn background(&self) -> egui::Color32 {
        egui::Color32::TRANSPARENT
    }
    fn update(&mut self, ui: &mut egui::Ui, insets: Insets, dark: bool) {
        let ctx = &ui.ctx().clone();
        let s = self.engine.settings();
        // The dock grows with the desktop scale; it is given in X11 pixels.
        let dock = (droiddesk_linux::xfce::DOCK_SIZE_PX * s.display_scale / 100) as f32
            / ctx.pixels_per_point();
        self.actions = self
            .overlay
            .update(ctx, &self.engine, insets, dock, s.input_mode, dark);
        *lock(&SOLID) = self.overlay.solid().to_vec();
    }
    fn after(&mut self, _: &egui::Context, _: bool) {
        for action in self.actions.drain(..) {
            match action {
                OverlayAction::Keys(keys) => send_keys(&keys),
                OverlayAction::ShowKeyboard => post(0, |env| show_keyboard(env, true)),
                OverlayAction::NextInputMode => {
                    let next = self.engine.settings().input_mode.next();
                    self.engine.update_settings(|s| s.input_mode = next);
                    post(0, move |env| {
                        let release = with_input(|i| i.gestures.set_mode(next));
                        send(env, &release);
                    });
                }
            }
        }
    }
}

/// Whether a touch at these pixels belongs to the overlay.
pub fn overlay_takes(x: f32, y: f32, density: f32) -> bool {
    let at = egui::pos2(x / density, y / density);
    lock(&SOLID).iter().any(|r| r.contains(at))
}

pub fn overlay() -> Option<Arc<Surface>> {
    lock(&DESK).as_ref().map(|d| d.overlay.clone())
}

pub fn overlay_view() -> Option<GlobalRef> {
    lock(&DESK).as_ref().map(|d| d.view.clone())
}

pub fn set_keyboard_open(open: bool) {
    KEYBOARD_OPEN.store(open, Ordering::Relaxed);
}

// ── Activity ──

pub fn create(env: &mut JNIEnv, activity: &JObject) -> Result<()> {
    let engine = entry::start_engine(env)?;
    // FEATURE_NO_TITLE
    call_bool(
        env,
        activity,
        "requestWindowFeature",
        "(I)Z",
        &[JValue::Int(1)],
    )?;
    let window = call_obj(env, activity, "getWindow", "()Landroid/view/Window;", &[])?;
    // FLAG_KEEP_SCREEN_ON
    call(env, &window, "addFlags", "(I)V", &[JValue::Int(0x80)])?;

    let frame = new(
        env,
        "android/widget/FrameLayout",
        "(Landroid/content/Context;)V",
        &[activity.into()],
    )?;
    call(
        env,
        &frame,
        "setBackgroundColor",
        "(I)V",
        &[JValue::Int(0xFF00_0000u32 as i32)],
    )?;

    let x11 = x11_view(env)?;
    let parent = call_obj(
        env,
        x11.as_obj(),
        "getParent",
        "()Landroid/view/ViewParent;",
        &[],
    )?;
    if !parent.is_null() {
        call(
            env,
            &parent,
            "removeView",
            "(Landroid/view/View;)V",
            &[x11.as_obj().into()],
        )?;
    }
    add_view(env, &frame, x11.as_obj())?;

    let view = new(
        env,
        VIEW,
        "(Landroid/content/Context;I)V",
        &[activity.into(), JValue::Int(KIND_OVERLAY)],
    )?;
    call(
        env,
        &view,
        "setZOrderMediaOverlay",
        "(Z)V",
        &[JValue::Bool(1)],
    )?;
    let holder = call_obj(
        env,
        &view,
        "getHolder",
        "()Landroid/view/SurfaceHolder;",
        &[],
    )?;
    // PixelFormat.TRANSLUCENT
    call(env, &holder, "setFormat", "(I)V", &[JValue::Int(-3)])?;
    call(
        env,
        &holder,
        "addCallback",
        "(Landroid/view/SurfaceHolder$Callback;)V",
        &[(&view).into()],
    )?;
    add_view(env, &frame, &view)?;

    let (density, dark) = entry::look(env, activity);
    let screen_engine = engine.clone();
    let overlay = Arc::new(Surface::start("overlay", density, dark, move |ctx| {
        let overlay = Overlay::new(ctx);
        *EXTRA.write().unwrap_or_else(PoisonError::into_inner) = Some(overlay.extra.clone());
        OverlayScreen {
            overlay,
            engine: screen_engine.clone(),
            actions: vec![],
        }
    }));
    let old = lock(&DESK).replace(Desk {
        activity: env.new_global_ref(activity).map_err(err)?,
        view: env.new_global_ref(&view).map_err(err)?,
        overlay,
    });
    drop(old);
    call(
        env,
        activity,
        "setContentView",
        "(Landroid/view/View;)V",
        &[(&frame).into()],
    )?;
    immersive(env, activity)
}

fn add_view(env: &mut JNIEnv, frame: &JObject, view: &JObject) -> Result<()> {
    call(
        env,
        frame,
        "addView",
        "(Landroid/view/View;II)V",
        &[
            view.into(),
            JValue::Int(MATCH_PARENT),
            JValue::Int(MATCH_PARENT),
        ],
    )
    .map(drop)
}

/// libXlorie's view, made on first use.
fn x11_view(env: &mut JNIEnv) -> Result<GlobalRef> {
    if let Some(v) = lorie() {
        return Ok(v);
    }
    // The application context: the view outlives every activity.
    let view = new(
        env,
        LORIE_VIEW,
        "(Landroid/content/Context;)V",
        &[context().into()],
    )?;
    call(env, &view, "nativeInit", "()V", &[])?;
    // GL_LINEAR
    call(env, &view, "setFiltering", "(I)V", &[JValue::Int(0x2601)])?;
    for name in ["setFocusable", "setFocusableInTouchMode"] {
        call(env, &view, name, "(Z)V", &[JValue::Bool(1)])?;
    }
    if jvm::sdk() >= 26 {
        // No blue focus frame around the desktop.
        call(
            env,
            &view,
            "setDefaultFocusHighlightEnabled",
            "(Z)V",
            &[JValue::Bool(0)],
        )?;
    }
    // What Linux programs show cannot be described; at least say what this is.
    crate::accessibility::describe_view(env, &view, "Linux desktop")?;
    let holder = call_obj(
        env,
        &view,
        "getHolder",
        "()Landroid/view/SurfaceHolder;",
        &[],
    )?;
    call(
        env,
        &holder,
        "addCallback",
        "(Landroid/view/SurfaceHolder$Callback;)V",
        &[(&view).into()],
    )?;
    let view = env.new_global_ref(view).map_err(err)?;
    *lock(&LORIE) = Some(view.clone());
    Ok(view)
}

fn immersive(env: &mut JNIEnv, activity: &JObject) -> Result<()> {
    let window = call_obj(env, activity, "getWindow", "()Landroid/view/Window;", &[])?;
    entry::transparent_bars(env, &window)?;
    let decor = call_obj(env, &window, "getDecorView", "()Landroid/view/View;", &[])?;
    // IMMERSIVE_STICKY | FULLSCREEN | HIDE_NAVIGATION | LAYOUT_FULLSCREEN | LAYOUT_HIDE_NAVIGATION | LAYOUT_STABLE
    call(
        env,
        &decor,
        "setSystemUiVisibility",
        "(I)V",
        &[JValue::Int(0x1000 | 0x4 | 0x2 | 0x400 | 0x200 | 0x100)],
    )
    .map(drop)
}

pub fn resume(env: &mut JNIEnv, activity: &JObject) -> Result<()> {
    immersive(env, activity)?;
    // The session may have been stopped from the notification while this screen was hidden.
    if SERVER.load(Ordering::Relaxed) != 0
        && entry::engine().is_some_and(|e| e.model().session == SessionState::Stopped)
    {
        connect();
    }
    repaint();
    Ok(())
}

pub fn pause(env: &mut JNIEnv) {
    // Keys whose release goes to another window would repeat for ever.
    let (keys, buttons) = with_input(|i| {
        let mode = i.gestures.mode();
        (i.keyboard.release_all(), i.gestures.set_mode(mode))
    });
    send_keys(&keys);
    send(env, &buttons);
}

pub fn focus_changed(env: &mut JNIEnv, activity: &JObject, focused: bool) -> Result<()> {
    let Some(view) = lorie() else { return Ok(()) };
    let clipboard = jvm::system_service(env, "clipboard")?;
    let listener = "(Landroid/content/ClipboardManager$OnPrimaryClipChangedListener;)V";
    // Never registered twice: removing an unknown listener does nothing.
    call(
        env,
        &clipboard,
        "removePrimaryClipChangedListener",
        listener,
        &[view.as_obj().into()],
    )?;
    if focused {
        immersive(env, activity)?;
        call_bool(env, view.as_obj(), "requestFocus", "()Z", &[])?;
        call(
            env,
            &clipboard,
            "addPrimaryClipChangedListener",
            listener,
            &[view.as_obj().into()],
        )?;
        clipboard_changed(env)?;
    }
    Ok(())
}

pub fn destroy(env: &mut JNIEnv, activity: &JObject) {
    let mut desk = lock(&DESK);
    let ours = desk.as_ref().is_some_and(|d| {
        env.is_same_object(d.activity.as_obj(), activity)
            .unwrap_or(false)
    });
    if ours {
        *desk = None;
        lock(&SOLID).clear();
        crate::accessibility::forget(KIND_OVERLAY);
    }
}

pub fn look_changed(env: &mut JNIEnv, activity: &JObject) {
    let (density, dark) = entry::look(env, activity);
    if let Some(o) = overlay() {
        o.look(density, dark);
    }
}

// ── X server connection ──

pub fn x11_surface_created(env: &mut JNIEnv, holder: &JObject) -> Result<()> {
    // HAL_PIXEL_FORMAT_BGRA_8888, what the X server renders.
    call(env, holder, "setFormat", "(I)V", &[JValue::Int(5)]).map(drop)
}

pub fn x11_surface_changed(
    env: &mut JNIEnv,
    view: &JObject,
    holder: &JObject,
    size: (u32, u32),
) -> Result<()> {
    let surface = call_obj(env, holder, "getSurface", "()Landroid/view/Surface;", &[])?;
    call(
        env,
        view,
        "surfaceChanged",
        "(Landroid/view/Surface;)V",
        &[(&surface).into()],
    )?;
    with_input(|i| i.surface = size);
    send_geometry(env, view)?;
    if SERVER.load(Ordering::Relaxed) == 0 || !x11_connected(env) {
        connect();
    } else if let Some(e) = entry::engine() {
        e.start_session();
    }
    Ok(())
}

pub fn x11_surface_destroyed(env: &mut JNIEnv, view: &JObject) -> Result<()> {
    call(
        env,
        view,
        "surfaceChanged",
        "(Landroid/view/Surface;)V",
        &[(&JObject::null()).into()],
    )
    .map(drop)
}

fn x11_connected(env: &mut JNIEnv) -> bool {
    static_call(env, LORIE_VIEW, "connected", "()Z", &[])
        .and_then(|v| v.z().map_err(err))
        .unwrap_or(false)
}

/// Tells renderer and server how large the desktop is and where it is drawn.
fn send_geometry(env: &mut JNIEnv, view: &JObject) -> Result<()> {
    let scale = entry::engine().map_or(100, |e| e.settings().display_scale);
    let Some((surface, desktop, turned)) = with_input(|i| {
        let (w, h) = i.surface;
        if w == 0 || h == 0 {
            return None;
        }
        let before = std::mem::replace(&mut i.desktop, desktop_size(w, h, scale));
        i.viewport = Viewport::full(i.surface, i.desktop);
        i.gestures.set_viewport(i.viewport, i.desktop);
        Some((
            i.surface,
            i.desktop,
            before != (0, 0) && before != i.desktop,
        ))
    }) else {
        return Ok(());
    };
    let int = |v: u32| JValue::Int(v as i32);
    static_call(
        env,
        LORIE_VIEW,
        "setViewport",
        "(IIIIII)V",
        &[
            int(0),
            int(0),
            int(surface.0),
            int(surface.1),
            int(desktop.0),
            int(desktop.1),
        ],
    )?;
    let display = call_obj(env, view, "getDisplay", "()Landroid/view/Display;", &[])?;
    let (rate, name) = if display.is_null() {
        (30.0, "builtin")
    } else {
        let id = call_int(env, &display, "getDisplayId", &[]);
        (
            call_float(env, &display, "getRefreshRate", &[]),
            if id == 0 { "builtin" } else { "external" },
        )
    };
    let name = jstr(env, name)?;
    static_call(
        env,
        LORIE_VIEW,
        "sendWindowChange",
        "(IIILjava/lang/String;)V",
        &[
            int(desktop.0),
            int(desktop.1),
            JValue::Int(rate as i32),
            (&name).into(),
        ],
    )?;
    log::info!("surface {surface:?}, desktop {desktop:?}");
    if turned {
        if let Some(e) = entry::engine() {
            e.desktop_turned();
        }
    }
    Ok(())
}

/// Starts the server process if needed, connects libXlorie to it and starts Linux.
fn connect() {
    if CONNECTING.swap(true, Ordering::SeqCst) {
        return;
    }
    let service = with(|env| {
        let i = own_intent(env, "X11ServerService")?;
        call(
            env,
            context(),
            "startService",
            "(Landroid/content/Intent;)Landroid/content/ComponentName;",
            &[(&i).into()],
        )
        .map(drop)
    });
    if let Err(e) = service {
        CONNECTING.store(false, Ordering::SeqCst);
        return failed(&e);
    }
    std::thread::spawn(|| {
        let connection = entry::engine()
            .ok_or_else(|| Error::other("the app is not running"))
            .and_then(|e| droiddesk_x11::control::request(&e.platform().paths(), X_SERVER_LIMIT));
        post(0, move |env| {
            CONNECTING.store(false, Ordering::SeqCst);
            if let Err(e) = connection.and_then(|c| attach(env, c)) {
                failed(&e);
            }
        });
    });
}

fn attach(env: &mut JNIEnv, connection: droiddesk_x11::control::Connection) -> Result<()> {
    let view = lorie().ok_or_else(|| Error::other("the desktop was closed"))?;
    if !x11_connected(env) || SERVER.load(Ordering::Relaxed) != connection.server_pid {
        let fd = connection
            .fds
            .into_iter()
            .next()
            .ok_or_else(|| Error::other("no X11 connection"))?;
        log::info!(
            "connected to X server {} through descriptor {}",
            connection.server_pid,
            fd.as_raw_fd()
        );
        // libXlorie owns and closes the descriptor from here on.
        static_call(
            env,
            LORIE_VIEW,
            "connect",
            "(I)V",
            &[JValue::Int(fd.into_raw_fd())],
        )?;
        SERVER.store(connection.server_pid, Ordering::Relaxed);
        with_input(|i| i.stylus = false);
        static_call(
            env,
            LORIE_VIEW,
            "setClipboardSyncEnabled",
            "(ZZ)V",
            &[JValue::Bool(1), JValue::Bool(1)],
        )?;
    }
    send_geometry(env, view.as_obj())?;
    logged("clipboard", clipboard_changed(env));
    if let Some(e) = entry::engine() {
        e.start_session();
    }
    Ok(())
}

fn failed(e: &Error) {
    log::error!("X11: {e}");
    finish();
    if let Some(engine) = entry::engine() {
        engine.notify(Tone::Error, format!("The display could not start: {e}"));
        engine.stop_session();
    }
}

/// libXlorie calls this when its connection breaks.
pub fn disconnected() {
    log::warn!("the X server went away");
    SERVER.store(0, Ordering::Relaxed);
    if let Some(engine) = entry::engine() {
        // After "Stop" this is expected. Otherwise every Linux window is gone with it.
        let expected = matches!(
            engine.model().session,
            SessionState::Stopping | SessionState::Stopped
        );
        if !expected {
            engine.notify(
                Tone::Error,
                "The display server stopped. Open the desktop to start again.",
            );
            engine.stop_session();
        }
    }
}

// ── Sending input ──

fn send(env: &mut JNIEnv, actions: &[Action]) {
    let Some(view) = lorie() else { return };
    let view = view.as_obj();
    let mouse = |env: &mut JNIEnv, x: f32, y: f32, button: i32, down: bool, relative: bool| {
        call(
            env,
            view,
            "sendMouseEvent",
            "(FFIZZ)V",
            &[
                JValue::Float(x),
                JValue::Float(y),
                JValue::Int(button),
                JValue::Bool(down.into()),
                JValue::Bool(relative.into()),
            ],
        )
        .map(drop)
    };
    for a in actions {
        let result = match *a {
            Action::Move { x, y, relative } => mouse(env, x, y, 0, false, relative),
            Action::Button {
                button,
                down,
                relative,
            } => mouse(env, 0.0, 0.0, button as i32, down, relative),
            Action::Wheel { dx, dy } => mouse(env, dx, dy, 4, false, true),
            Action::Touch { phase, id, x, y } => {
                let phase = match phase {
                    TouchPhase::Begin => 18,
                    TouchPhase::Update => 19,
                    TouchPhase::End => 20,
                };
                call(
                    env,
                    view,
                    "sendTouchEvent",
                    "(IIII)V",
                    &[
                        JValue::Int(phase),
                        JValue::Int(id),
                        JValue::Int(x),
                        JValue::Int(y),
                    ],
                )
                .map(drop)
            }
            Action::ToggleKeyboard => {
                show_keyboard(env, !KEYBOARD_OPEN.load(Ordering::Relaxed));
                Ok(())
            }
        };
        logged("input", result);
    }
}

/// Hands keys and text to the X server, in order and without waiting: the library sleeps 2.5 ms
/// after every character, and a long text pasted by the keyboard would freeze the screen.
pub fn send_keys(keys: &[KeyAction]) {
    static QUEUE: OnceLock<Option<Mutex<Sender<Vec<KeyAction>>>>> = OnceLock::new();
    if keys.is_empty() || lorie().is_none() {
        return;
    }
    if keys.iter().any(|k| matches!(k, KeyAction::Text(_))) {
        TYPED.store(true, Ordering::Relaxed);
    }
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<Vec<KeyAction>>();
        let thread = std::thread::Builder::new()
            .name("keys".into())
            .spawn(move || {
                for keys in rx {
                    logged("key", jvm::with(|env| type_keys(env, &keys)));
                }
            });
        logged(
            "key thread",
            thread.map_err(|e| Error::other(e.to_string())),
        )
        .map(|_| Mutex::new(tx))
    });
    if let Some(q) = queue {
        let _ = lock(q).send(keys.to_vec());
    }
}

fn type_keys(env: &mut JNIEnv, keys: &[KeyAction]) -> Result<()> {
    for k in keys {
        // The desktop may have closed in the meantime.
        let Some(view) = lorie() else { return Ok(()) };
        match k {
            // libXlorie indexes a table of 304 entries with the key code, unchecked.
            KeyAction::Key { code, .. } if !(0..304).contains(code) => {}
            KeyAction::Key { scan, code, down } => {
                call(
                    env,
                    view.as_obj(),
                    "sendKeyEvent",
                    "(IIZI)Z",
                    &[
                        JValue::Int(*scan),
                        JValue::Int(*code),
                        JValue::Bool((*down).into()),
                        JValue::Int(0),
                    ],
                )?;
            }
            KeyAction::Text(text) => {
                let bytes = env.byte_array_from_slice(text.as_bytes()).map_err(err)?;
                call(
                    env,
                    view.as_obj(),
                    "sendTextEvent",
                    "([B)V",
                    &[(&*bytes).into()],
                )?;
                env.delete_local_ref(bytes).map_err(err)?;
            }
        }
    }
    Ok(())
}

/// Text from the on-screen keyboard: remove `back` characters, then type.
pub fn typed(back: usize, text: &str) {
    use droiddesk_display::keys::code::DEL;
    let mut keys = vec![];
    for _ in 0..back {
        keys.extend([true, false].map(|down| KeyAction::Key {
            scan: 0,
            code: DEL,
            down,
        }));
    }
    let extra = EXTRA.read().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(extra) = extra {
        keys.extend(lock(&extra).commit(text));
        // The bar shows which modifiers are still held.
        repaint();
    }
    TYPED.store(true, Ordering::Relaxed);
    send_keys(&keys);
}

/// One press and release, then one-shot modifiers let go.
pub fn tap_key(code: i32) {
    let mut keys: Vec<_> = [true, false]
        .map(|down| KeyAction::Key {
            scan: 0,
            code,
            down,
        })
        .into();
    let extra = EXTRA.read().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(extra) = extra {
        keys.extend(lock(&extra).typed());
        repaint();
    }
    send_keys(&keys);
}

/// True when the key went to Linux.
pub fn key(event: KeyInput) -> bool {
    match with_input(|i| i.keyboard.handle(event)) {
        KeyResult::System => false,
        KeyResult::Send(keys) => {
            send_keys(&keys);
            true
        }
    }
}

const TOOL_STYLUS: i32 = 2;
const TOOL_MOUSE: i32 = 3;
const TOOL_ERASER: i32 = 4;
const SOURCE_MOUSE: i32 = 0x2002;
const SOURCE_TOUCHPAD: i32 = 0x10_0008;

/// Touch, mouse and pen events of the X11 view.
pub fn motion(env: &mut JNIEnv, event: &JObject) -> bool {
    let action = call_int(env, event, "getActionMasked", &[]);
    let index = call_int(env, event, "getActionIndex", &[]);
    let tool = call_int(env, event, "getToolType", &[JValue::Int(index)]);
    let source = call_int(env, event, "getSource", &[]);
    if tool == TOOL_STYLUS || tool == TOOL_ERASER {
        stylus(env, event, index, tool);
        return true;
    }
    // Samsung DeX reports touchpad fingers as a mouse source; those are gestures.
    let fingers_on_dex = tool == 1
        && source & SOURCE_MOUSE == SOURCE_MOUSE
        && source & SOURCE_TOUCHPAD != SOURCE_TOUCHPAD
        && action < 7;
    if tool == TOOL_MOUSE || (source & SOURCE_MOUSE == SOURCE_MOUSE && !fingers_on_dex) {
        mouse(env, event, action);
        return true;
    }
    let phase = match action {
        0 => Phase::Down,
        1 => Phase::Up,
        2 => Phase::Move,
        3 => Phase::Cancel,
        5 => Phase::PointerDown,
        6 => Phase::PointerUp,
        _ => return false,
    };
    let count = call_int(env, event, "getPointerCount", &[]);
    let fingers: Vec<Finger> = (0..count)
        .map(|i| Finger {
            id: call_int(env, event, "getPointerId", &[JValue::Int(i)]),
            at: pt(
                call_float(env, event, "getX", &[JValue::Int(i)]),
                call_float(env, event, "getY", &[JValue::Int(i)]),
            ),
        })
        .collect();
    let time_ms = call(env, event, "getEventTime", "()J", &[])
        .and_then(|v| v.j().map_err(err))
        .unwrap_or(0) as u64;
    let actions = with_input(|i| {
        i.gestures.touch(&TouchEvent {
            phase,
            index: index as usize,
            fingers: &fingers,
            time_ms,
        })
    });
    send(env, &actions);
    schedule_tick(time_ms);
    true
}

/// Long presses happen without another touch event.
fn schedule_tick(now: u64) {
    let at = with_input(|i| {
        let at = i.gestures.deadline();
        if at == i.tick_at {
            return None;
        }
        i.tick_at = at;
        at
    });
    let Some(at) = at else { return };
    post(at.saturating_sub(now), move |env| {
        let actions = with_input(|i| {
            // Superseded by a newer deadline, or no longer pressed.
            if i.tick_at != Some(at) {
                return vec![];
            }
            i.tick_at = None;
            i.gestures.tick(at)
        });
        send(env, &actions);
    });
}

fn mouse(env: &mut JNIEnv, event: &JObject, action: i32) {
    let axis =
        |env: &mut JNIEnv, axis: i32| call_float(env, event, "getAxisValue", &[JValue::Int(axis)]);
    // ACTION_SCROLL
    if action == 8 {
        let (v, h) = (axis(env, 9), axis(env, 10));
        return send(env, &[gesture::mouse_wheel(h, v)]);
    }
    let at = pt(
        call_float(env, event, "getX", &[]),
        call_float(env, event, "getY", &[]),
    );
    let now = call_int(env, event, "getButtonState", &[]);
    let actions = with_input(|i| {
        let mut out = i.gestures.mouse_move(at);
        out.extend(gesture::mouse_buttons(
            std::mem::replace(&mut i.buttons, now),
            now,
        ));
        out
    });
    send(env, &actions);
}

fn stylus(env: &mut JNIEnv, event: &JObject, index: i32, tool: i32) {
    let Some(view) = lorie() else { return };
    if !with_input(|i| std::mem::replace(&mut i.stylus, true)) {
        // The server creates its pen device on demand.
        logged(
            "stylus",
            static_call(
                env,
                LORIE_VIEW,
                "requestStylusEnabled",
                "(Z)V",
                &[JValue::Bool(1)],
            ),
        );
    }
    let i = [JValue::Int(index)];
    let at = pt(
        call_float(env, event, "getX", &i),
        call_float(env, event, "getY", &i),
    );
    let pressure = call_float(env, event, "getPressure", &[]).clamp(0.0, 1.0);
    let axis =
        |env: &mut JNIEnv, axis: i32| call_float(env, event, "getAxisValue", &[JValue::Int(axis)]);
    let (orientation, tilt) = (axis(env, 8), axis(env, 25));
    let (tilt_x, tilt_y) = gesture::stylus_tilt(orientation, tilt);
    let buttons = gesture::stylus_buttons(pressure, call_int(env, event, "getButtonState", &[]));
    let p = with_input(|i| i.viewport.to_desktop(at));
    logged(
        "stylus",
        call(
            env,
            view.as_obj(),
            "sendStylusEvent",
            "(FFIIIIIZZ)V",
            &[
                JValue::Float(p.x),
                JValue::Float(p.y),
                JValue::Int((pressure * 65535.0) as i32),
                JValue::Int(tilt_x),
                JValue::Int(tilt_y),
                JValue::Int(orientation.to_degrees() as i32),
                JValue::Int(buttons),
                JValue::Bool((tool == TOOL_ERASER).into()),
                JValue::Bool(0),
            ],
        ),
    );
}

// ── Keyboard and clipboard ──

pub fn show_keyboard(env: &mut JNIEnv, show: bool) {
    let Some(view) = lorie() else { return };
    entry::show_keyboard(env, view.as_obj(), show);
}

/// The focused X11 window changed: forget words the keyboard is still composing.
pub fn reset_ime() {
    if !TYPED.swap(false, Ordering::Relaxed) {
        return;
    }
    post(10, |env| {
        let Some(view) = lorie() else { return };
        logged("reset keyboard", entry::restart_input(env, view.as_obj()));
    });
}

/// Android's clipboard changed; the server asks for the text when a program pastes.
pub fn clipboard_changed(env: &mut JNIEnv) -> Result<()> {
    let Some(view) = lorie() else { return Ok(()) };
    let clipboard = jvm::system_service(env, "clipboard")?;
    let description = call_obj(
        env,
        &clipboard,
        "getPrimaryClipDescription",
        "()Landroid/content/ClipDescription;",
        &[],
    )?;
    if description.is_null() {
        return Ok(());
    }
    let text = ["text/plain", "text/html"].into_iter().any(|mime| {
        jstr(env, mime)
            .and_then(|m| {
                call_bool(
                    env,
                    &description,
                    "hasMimeType",
                    "(Ljava/lang/String;)Z",
                    &[(&m).into()],
                )
            })
            .unwrap_or(false)
    });
    let time = call(env, &description, "getTimestamp", "()J", &[])?
        .j()
        .map_err(err)?;
    if CLIP_OURS.load(Ordering::Relaxed) {
        return Ok(());
    }
    if !text || std::mem::replace(&mut *lock(&CLIP_SEEN), time) == time {
        return Ok(());
    }
    call(env, view.as_obj(), "sendClipboardAnnounce", "()V", &[]).map(drop)
}

/// A Linux program copied something.
pub fn clipboard_from_linux(env: &mut JNIEnv, text: &JObject) -> Result<()> {
    // Our own change must not travel back: neither while it happens nor when Android reports it.
    CLIP_OURS.store(true, Ordering::Relaxed);
    let set = entry::set_clipboard(env, text);
    CLIP_OURS.store(false, Ordering::Relaxed);
    set?;
    let clipboard = jvm::system_service(env, "clipboard")?;
    let description = call_obj(
        env,
        &clipboard,
        "getPrimaryClipDescription",
        "()Landroid/content/ClipDescription;",
        &[],
    )?;
    if !description.is_null() {
        *lock(&CLIP_SEEN) = call(env, &description, "getTimestamp", "()J", &[])?
            .j()
            .map_err(err)?;
    }
    Ok(())
}

/// A Linux program pastes. The server waits for an answer, so there always is one.
pub fn clipboard_to_linux(env: &mut JNIEnv, view: &JObject) -> Result<()> {
    let text = entry::clipboard_text(env)
        .unwrap_or_default()
        .unwrap_or_default();
    let bytes = env.byte_array_from_slice(text.as_bytes()).map_err(err)?;
    call(
        env,
        view,
        "sendClipboardEvent",
        "([B)V",
        &[(&*bytes).into()],
    )
    .map(drop)
}

/// Reads a `CharSequence`.
pub fn chars(env: &mut JNIEnv, text: &JObject) -> String {
    if text.is_null() {
        return String::new();
    }
    let s = call_obj(env, text, "toString", "()Ljava/lang/String;", &[]);
    s.ok().and_then(|s| string(env, &s)).unwrap_or_default()
}

/// Checked once at start-up so that a broken package fails with a clear message.
pub fn preload() -> Result<()> {
    class(LORIE_VIEW).map(drop)
}
