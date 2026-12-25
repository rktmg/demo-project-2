// SPDX-License-Identifier: GPL-3.0-only
//! Library entry point, the native methods of every class, and the main activity.
use crate::ime::{Edit, Ime};
use crate::jvm::{
    self, call, call_bool, call_int, call_obj, class, context, err, jstr, lock, logged, new, post,
    static_call, string,
};
use crate::platform::{own_intent, start, AndroidPlatform};
use crate::surface::{self, Screen, Surface, Window};
use crate::{accessibility, desktop, logger, service, trust};
use droiddesk_core::{Error, Result};
use droiddesk_display::keys::{code, KeyInput};
use droiddesk_glue::{self as glue, Body, KIND_APP, KIND_OVERLAY, KIND_X11};
use droiddesk_runtime::{http::Http, Engine, Platform};
use droiddesk_ui::{App, Insets};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::sys::{jboolean, jint, jobject, JNI_VERSION_1_6};
use jni::{JNIEnv, JavaVM, NativeMethod};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, OnceLock};

static ENGINE: OnceLock<Engine> = OnceLock::new();
static MAIN: Mutex<Option<MainUi>> = Mutex::new(None);
/// One per kind of view that can take text.
static IME: Mutex<[Option<Ime>; 2]> = Mutex::new([None, None]);

struct MainUi {
    activity: GlobalRef,
    view: GlobalRef,
    surface: Arc<Surface>,
}

pub fn engine() -> Option<Engine> {
    ENGINE.get().cloned()
}

pub fn repaint() {
    let surface = main_surface();
    if let Some(s) = surface {
        s.repaint();
    }
}

fn main_surface() -> Option<Arc<Surface>> {
    lock(&MAIN).as_ref().map(|m| m.surface.clone())
}

pub fn with_main_activity<T>(f: impl FnOnce(&JObject) -> Result<T>) -> Result<T> {
    let activity = lock(&MAIN)
        .as_ref()
        .map(|m| m.activity.clone())
        .ok_or_else(|| Error::other("the app window is closed"))?;
    f(activity.as_obj())
}

/// The engine lives as long as the process; activities come and go.
pub fn start_engine(env: &mut JNIEnv) -> Result<Engine> {
    if let Some(e) = ENGINE.get() {
        return Ok(e.clone());
    }
    let platform = Arc::new(AndroidPlatform::new(env)?);
    let locale = language(env).unwrap_or_default();
    log::info!("language {locale:?}");
    droiddesk_ui::fonts::set_locale(&locale);
    let _ = std::fs::create_dir_all(platform.paths().tmp());
    let engine = Engine::new(platform, Http::new());
    Ok(ENGINE.get_or_init(|| engine).clone())
}

/// Tag of the phone's language, such as `ne-NP`.
fn language(env: &mut JNIEnv) -> Result<String> {
    let locale = static_call(
        env,
        "java/util/Locale",
        "getDefault",
        "()Ljava/util/Locale;",
        &[],
    )?
    .l()
    .map_err(err)?;
    let tag = call_obj(env, &locale, "toLanguageTag", "()Ljava/lang/String;", &[])?;
    Ok(string(env, &tag).unwrap_or_default())
}

pub fn density(env: &mut JNIEnv, context: &JObject) -> Result<f32> {
    let resources = call_obj(
        env,
        context,
        "getResources",
        "()Landroid/content/res/Resources;",
        &[],
    )?;
    let metrics = call_obj(
        env,
        &resources,
        "getDisplayMetrics",
        "()Landroid/util/DisplayMetrics;",
        &[],
    )?;
    env.get_field(&metrics, "density", "F")
        .and_then(|v| v.f())
        .map_err(err)
}

/// Pixel density and whether the system uses dark mode.
pub fn look(env: &mut JNIEnv, context: &JObject) -> (f32, bool) {
    let dark = |env: &mut JNIEnv| -> Result<bool> {
        let resources = call_obj(
            env,
            context,
            "getResources",
            "()Landroid/content/res/Resources;",
            &[],
        )?;
        let config = call_obj(
            env,
            &resources,
            "getConfiguration",
            "()Landroid/content/res/Configuration;",
            &[],
        )?;
        let mode = env
            .get_field(&config, "uiMode", "I")
            .and_then(|v| v.i())
            .map_err(err)?;
        Ok(mode & 0x30 == 0x20)
    };
    (
        density(env, context).unwrap_or(2.0).max(0.5),
        dark(env).unwrap_or(true),
    )
}

/// Draw behind status bar, navigation bar and camera notch.
pub fn transparent_bars(env: &mut JNIEnv, window: &JObject) -> Result<()> {
    // FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS
    call(
        env,
        window,
        "addFlags",
        "(I)V",
        &[JValue::Int(0x8000_0000u32 as i32)],
    )?;
    call(env, window, "setStatusBarColor", "(I)V", &[JValue::Int(0)])?;
    call(
        env,
        window,
        "setNavigationBarColor",
        "(I)V",
        &[JValue::Int(0)],
    )?;
    let attributes = call_obj(
        env,
        window,
        "getAttributes",
        "()Landroid/view/WindowManager$LayoutParams;",
        &[],
    )?;
    // LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
    env.set_field(
        &attributes,
        "layoutInDisplayCutoutMode",
        "I",
        JValue::Int(1),
    )
    .map_err(err)?;
    call(
        env,
        window,
        "setAttributes",
        "(Landroid/view/WindowManager$LayoutParams;)V",
        &[(&attributes).into()],
    )
    .map(drop)
}

// ── Clipboard and keyboard helpers ──

pub fn set_clipboard(env: &mut JNIEnv, text: &JObject) -> Result<()> {
    let label = jstr(env, "DroidDesk")?;
    let clip = static_call(
        env,
        "android/content/ClipData",
        "newPlainText",
        "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
        &[(&label).into(), text.into()],
    )?
    .l()
    .map_err(err)?;
    let clipboard = jvm::system_service(env, "clipboard")?;
    call(
        env,
        &clipboard,
        "setPrimaryClip",
        "(Landroid/content/ClipData;)V",
        &[(&clip).into()],
    )
    .map(drop)
}

pub fn clipboard_text(env: &mut JNIEnv) -> Result<Option<String>> {
    let clipboard = jvm::system_service(env, "clipboard")?;
    let clip = call_obj(
        env,
        &clipboard,
        "getPrimaryClip",
        "()Landroid/content/ClipData;",
        &[],
    )?;
    if clip.is_null() || call_int(env, &clip, "getItemCount", &[]) == 0 {
        return Ok(None);
    }
    let item = call_obj(
        env,
        &clip,
        "getItemAt",
        "(I)Landroid/content/ClipData$Item;",
        &[JValue::Int(0)],
    )?;
    let text = call_obj(
        env,
        &item,
        "coerceToText",
        "(Landroid/content/Context;)Ljava/lang/CharSequence;",
        &[context().into()],
    )?;
    Ok(Some(desktop::chars(env, &text)))
}

pub fn restart_input(env: &mut JNIEnv, view: &JObject) -> Result<()> {
    let ime = jvm::system_service(env, "input_method")?;
    let method = if jvm::sdk() >= 33 {
        "invalidateInput"
    } else {
        "restartInput"
    };
    call(env, &ime, method, "(Landroid/view/View;)V", &[view.into()]).map(drop)
}

pub fn show_keyboard(env: &mut JNIEnv, view: &JObject, show: bool) {
    let result = (|| {
        let ime = jvm::system_service(env, "input_method")?;
        if show {
            call_bool(env, view, "requestFocus", "()Z", &[])?;
            call(
                env,
                &ime,
                "restartInput",
                "(Landroid/view/View;)V",
                &[view.into()],
            )?;
            let view = env.new_global_ref(view).map_err(err)?;
            // The new connection has to be in place first.
            post(50, move |env| {
                let shown = jvm::system_service(env, "input_method").and_then(|ime| {
                    call_bool(
                        env,
                        &ime,
                        "showSoftInput",
                        "(Landroid/view/View;I)Z",
                        &[view.as_obj().into(), JValue::Int(0)],
                    )
                });
                logged("show keyboard", shown);
            });
        } else {
            let token = call_obj(env, view, "getWindowToken", "()Landroid/os/IBinder;", &[])?;
            call_bool(
                env,
                &ime,
                "hideSoftInputFromWindow",
                "(Landroid/os/IBinder;I)Z",
                &[(&token).into(), JValue::Int(0)],
            )?;
        }
        Ok(())
    })();
    logged("keyboard", result);
}

// ── Main activity ──

struct AppScreen {
    app: App,
    keyboard: bool,
    dark: Option<bool>,
}

impl Screen for AppScreen {
    fn background(&self) -> egui::Color32 {
        if self.app.is_dark() {
            egui::Color32::BLACK
        } else {
            egui::Color32::WHITE
        }
    }
    fn update(&mut self, ui: &mut egui::Ui, insets: Insets, dark: bool) {
        self.app.system_dark = dark;
        self.app.update(ui, insets);
    }
    fn after(&mut self, _: &egui::Context, keyboard: bool) {
        if std::mem::replace(&mut self.keyboard, keyboard) != keyboard {
            post(0, move |env| {
                let view = lock(&MAIN).as_ref().map(|m| m.view.clone());
                if let Some(v) = view {
                    show_keyboard(env, v.as_obj(), keyboard);
                }
            });
        }
        if let Some(text) = self.app.copied.take() {
            post(0, move |env| {
                let r = jstr(env, &text).and_then(|t| set_clipboard(env, &t));
                logged("copy", r);
            });
        }
        let dark = self.app.is_dark();
        if self.dark.replace(dark) != Some(dark) {
            post(0, move |env| {
                logged("status bar", with_main_activity(|a| app_bars(env, a, dark)));
            });
        }
    }
    fn back(&mut self) -> bool {
        self.app.back()
    }
}

/// Edge to edge, with status-bar icons that contrast with the theme.
fn app_bars(env: &mut JNIEnv, activity: &JObject, dark: bool) -> Result<()> {
    let window = call_obj(env, activity, "getWindow", "()Landroid/view/Window;", &[])?;
    transparent_bars(env, &window)?;
    let decor = call_obj(env, &window, "getDecorView", "()Landroid/view/View;", &[])?;
    // LAYOUT_STABLE | LAYOUT_HIDE_NAVIGATION | LAYOUT_FULLSCREEN, plus LIGHT_STATUS_BAR | LIGHT_NAVIGATION_BAR
    let flags = 0x100 | 0x200 | 0x400 | if dark { 0 } else { 0x2000 | 0x10 };
    call(
        env,
        &decor,
        "setSystemUiVisibility",
        "(I)V",
        &[JValue::Int(flags)],
    )
    .map(drop)
}

fn main_create(env: &mut JNIEnv, activity: &JObject) -> Result<()> {
    let first = ENGINE.get().is_none();
    let engine = start_engine(env)?;
    let view = new(
        env,
        glue::VIEW,
        "(Landroid/content/Context;I)V",
        &[activity.into(), JValue::Int(KIND_APP)],
    )?;
    for name in ["setFocusable", "setFocusableInTouchMode"] {
        call(env, &view, name, "(Z)V", &[JValue::Bool(1)])?;
    }
    call(
        env,
        &view,
        "setDefaultFocusHighlightEnabled",
        "(Z)V",
        &[JValue::Bool(0)],
    )?;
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
    let (density, dark) = look(env, activity);
    let screen_engine = engine.clone();
    let surface = Arc::new(Surface::start("app", density, dark, move |ctx| AppScreen {
        app: App::new(screen_engine.clone(), ctx),
        keyboard: false,
        dark: None,
    }));
    let ui = MainUi {
        activity: env.new_global_ref(activity).map_err(err)?,
        view: env.new_global_ref(&view).map_err(err)?,
        surface,
    };
    let old = lock(&MAIN).replace(ui);
    drop(old);
    call(
        env,
        activity,
        "setContentView",
        "(Landroid/view/View;)V",
        &[(&view).into()],
    )?;
    app_bars(env, activity, dark)?;
    let intent = call_obj(
        env,
        activity,
        "getIntent",
        "()Landroid/content/Intent;",
        &[],
    )?;
    let open = wants_desktop(env, &intent);
    if first {
        engine.launch(open);
    } else {
        engine.refresh();
        if open {
            open_if_ready(&engine);
        }
    }
    Ok(())
}

/// Launched as the home app, or from the notification.
fn wants_desktop(env: &mut JNIEnv, intent: &JObject) -> bool {
    if intent.is_null() {
        return false;
    }
    let action = call_obj(env, intent, "getAction", "()Ljava/lang/String;", &[])
        .ok()
        .and_then(|a| string(env, &a));
    let home = jstr(env, "android.intent.category.HOME")
        .and_then(|c| {
            call_bool(
                env,
                intent,
                "hasCategory",
                "(Ljava/lang/String;)Z",
                &[(&c).into()],
            )
        })
        .unwrap_or(false);
    let pass = jstr(env, trust::PASS_KEY)
        .and_then(|k| {
            call_obj(
                env,
                intent,
                "getStringExtra",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[(&k).into()],
            )
        })
        .ok()
        .and_then(|p| string(env, &p));
    // Asked only when it matters: it is a call to the system.
    let is_home = home && engine().is_some_and(|e| e.platform().is_home_app());
    trust::wish(action.as_deref(), home, is_home, pass.as_deref()) == trust::Wish::OpenDesktop
}

/// Without a message when Linux is not installed yet: then the app itself is what to show.
fn open_if_ready(engine: &Engine) {
    if engine.model().is_set_up() {
        engine.open_desktop();
    }
}

fn main_new_intent(env: &mut JNIEnv, activity: &JObject, intent: &JObject) -> Result<()> {
    call(
        env,
        activity,
        "setIntent",
        "(Landroid/content/Intent;)V",
        &[intent.into()],
    )?;
    if wants_desktop(env, intent) {
        if let Some(e) = engine() {
            open_if_ready(&e);
        }
    }
    Ok(())
}

// ── Views ──

fn kind(env: &mut JNIEnv, obj: &JObject) -> i32 {
    env.get_field(obj, "kind", "I")
        .and_then(|v| v.i())
        .unwrap_or(-1)
}

/// The surface that draws a view of this kind.
fn surface_of(kind: i32) -> Option<Arc<Surface>> {
    match kind {
        KIND_APP => main_surface(),
        KIND_OVERLAY => desktop::overlay(),
        _ => None,
    }
}

/// The view itself.
pub fn view_of(kind: i32) -> Option<GlobalRef> {
    match kind {
        KIND_APP => lock(&MAIN).as_ref().map(|m| m.view.clone()),
        KIND_X11 => desktop::view(),
        KIND_OVERLAY => desktop::overlay_view(),
        _ => None,
    }
}

fn hover(env: &mut JNIEnv, view: &JObject, event: &JObject) -> Result<bool> {
    let kind = kind(env, view);
    if kind == KIND_X11 {
        return super_call(
            env,
            view,
            glue::SURFACE_VIEW,
            "onHoverEvent",
            "(Landroid/view/MotionEvent;)Z",
            &[event.into()],
        );
    }
    let action = call_int(env, event, "getAction", &[]);
    let (x, y) = (
        jvm::call_float(env, event, "getX", &[]),
        jvm::call_float(env, event, "getY", &[]),
    );
    let known = accessibility::hover(env, kind, action, x, y);
    // Where the overlay is empty, the desktop below is explored.
    let density = density(env, context()).unwrap_or(2.0);
    Ok(known && (kind != KIND_OVERLAY || desktop::overlay_takes(x, y, density)))
}

fn surface_changed(
    env: &mut JNIEnv,
    view: &JObject,
    holder: &JObject,
    size: (u32, u32),
) -> Result<()> {
    let kind = kind(env, view);
    if kind == KIND_X11 {
        return desktop::x11_surface_changed(env, view, holder, size);
    }
    let surface = call_obj(env, holder, "getSurface", "()Landroid/view/Surface;", &[])?;
    let window = Window::from_surface(env, &surface)?;
    if let Some(s) = surface_of(kind) {
        s.set_window(Some((window, size)));
    }
    Ok(())
}

fn touch(env: &mut JNIEnv, view: &JObject, event: &JObject) -> bool {
    let kind = kind(env, view);
    if kind == KIND_X11 {
        return desktop::motion(env, event);
    }
    let action = call_int(env, event, "getActionMasked", &[]);
    let (x, y) = (
        jvm::call_float(env, event, "getX", &[]),
        jvm::call_float(env, event, "getY", &[]),
    );
    let density = density(env, context()).unwrap_or(2.0);
    // Returning false for the first finger passes the whole gesture to the view below.
    if kind == KIND_OVERLAY && action == 0 && !desktop::overlay_takes(x, y, density) {
        return false;
    }
    if let Some(s) = surface_of(kind) {
        s.events(surface::pointer_events(
            action,
            egui::pos2(x / density, y / density),
        ));
    }
    true
}

fn generic_motion(env: &mut JNIEnv, view: &JObject, event: &JObject) -> bool {
    match kind(env, view) {
        KIND_X11 => desktop::motion(env, event),
        // ACTION_SCROLL: a mouse wheel scrolls the app's lists.
        KIND_APP if call_int(env, event, "getActionMasked", &[]) == 8 => {
            let axis = |env: &mut JNIEnv, a: i32| {
                jvm::call_float(env, event, "getAxisValue", &[JValue::Int(a)])
            };
            let delta = egui::vec2(axis(env, 10), axis(env, 9));
            if let Some(s) = main_surface() {
                s.events(vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta,
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                }]);
            }
            true
        }
        _ => false,
    }
}

/// Null when the event is something other than a press or release.
fn key_input(env: &mut JNIEnv, event: &JObject) -> Option<KeyInput> {
    let action = call_int(env, event, "getAction", &[]);
    if action > 1 {
        return None;
    }
    let device = call_int(env, event, "getDeviceId", &[]);
    Some(KeyInput {
        code: call_int(env, event, "getKeyCode", &[]),
        scan: call_int(env, event, "getScanCode", &[]),
        down: action == 0,
        meta: call_int(env, event, "getMetaState", &[]),
        repeat: call_int(env, event, "getRepeatCount", &[]),
        unicode: call_int(env, event, "getUnicodeChar", &[]) as u32,
        // The on-screen keyboard uses the virtual device, -1.
        hardware: device >= 0,
    })
}

fn insets_changed(env: &mut JNIEnv, view: &JObject, insets: &JObject) {
    let kind = kind(env, view);
    let get = |env: &mut JNIEnv, name: &str| call_int(env, insets, name, &[]);
    let (top, bottom) = (
        get(env, "getStableInsetTop"),
        get(env, "getStableInsetBottom"),
    );
    let keyboard = if jvm::sdk() >= 30 {
        let ime = |env: &mut JNIEnv| -> Result<i32> {
            let mask = static_call(env, "android/view/WindowInsets$Type", "ime", "()I", &[])?
                .i()
                .map_err(err)?;
            let ime = call_obj(
                env,
                insets,
                "getInsets",
                "(I)Landroid/graphics/Insets;",
                &[JValue::Int(mask)],
            )?;
            env.get_field(&ime, "bottom", "I")
                .and_then(|v| v.i())
                .map_err(err)
        };
        logged("keyboard insets", ime(env)).unwrap_or(0)
    } else {
        let all = get(env, "getSystemWindowInsetBottom");
        // The navigation bar alone is not a keyboard.
        if all > bottom {
            all
        } else {
            0
        }
    };
    let density = density(env, context()).unwrap_or(2.0);
    let px = |v: i32| v as f32 / density;
    if kind == KIND_OVERLAY {
        desktop::set_keyboard_open(keyboard > 0);
    }
    if let Some(s) = surface_of(kind) {
        s.insets(Insets {
            top: px(top),
            bottom: px(bottom),
            keyboard: px(keyboard),
        });
    }
}

fn input_connection<'l>(
    env: &mut JNIEnv<'l>,
    view: &JObject,
    info: &JObject,
) -> Result<JObject<'l>> {
    let kind = kind(env, view);
    if kind == KIND_OVERLAY {
        return Ok(JObject::null());
    }
    // TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_NO_SUGGESTIONS
    env.set_field(info, "inputType", "I", JValue::Int(0x1 | 0x8_0000))
        .map_err(err)?;
    // IME_FLAG_NO_FULLSCREEN | IME_FLAG_NO_EXTRACT_UI
    env.set_field(
        info,
        "imeOptions",
        "I",
        JValue::Int(0x0200_0000 | 0x1000_0000),
    )
    .map_err(err)?;
    lock(&IME)[kind as usize] = Some(Ime::default());
    let connection = new(
        env,
        glue::INPUT,
        "(Landroid/view/View;Z)V",
        &[view.into(), JValue::Bool(0)],
    )?;
    env.set_field(&connection, "kind", "I", JValue::Int(kind))
        .map_err(err)?;
    Ok(connection)
}

// ── Input connection ──

/// Runs `f` on the text state of a connection, then applies its edits and cursor reports.
fn edit<T>(
    env: &mut JNIEnv,
    connection: &JObject,
    f: impl FnOnce(&mut Ime) -> (T, Vec<Edit>, Vec<i32>),
) -> T {
    let kind = kind(env, connection);
    let (out, edits, reports) = {
        let mut all = lock(&IME);
        let slot = &mut all[usize::from(kind == KIND_X11)];
        f(slot.get_or_insert_default())
    };
    for e in &edits {
        apply(kind, e);
    }
    if !reports.is_empty() {
        logged("cursor", report(env, kind, &reports));
    }
    out
}

fn apply(kind: i32, e: &Edit) {
    let key = match e {
        Edit::Type { back, text } => {
            if kind == KIND_X11 {
                desktop::typed(*back, text);
            } else if let Some(s) = surface_of(kind) {
                s.events(surface::typed_events(*back, text));
            }
            return;
        }
        Edit::Enter => code::ENTER,
        Edit::DeleteForward => code::FORWARD_DEL,
        Edit::Left => code::DPAD_LEFT,
        Edit::Right => code::DPAD_RIGHT,
    };
    if kind == KIND_X11 {
        desktop::tap_key(key);
    } else if let Some(s) = surface_of(kind) {
        let mut events = surface::key_events(key, 0, true);
        events.extend(surface::key_events(key, 0, false));
        s.events(events);
    }
}

fn report(env: &mut JNIEnv, kind: i32, positions: &[i32]) -> Result<()> {
    let view = if kind == KIND_X11 {
        desktop::view()
    } else {
        lock(&MAIN).as_ref().map(|m| m.view.clone())
    };
    let Some(view) = view else { return Ok(()) };
    let ime = jvm::system_service(env, "input_method")?;
    for p in positions {
        let p = JValue::Int(*p);
        call(
            env,
            &ime,
            "updateSelection",
            "(Landroid/view/View;IIII)V",
            &[view.as_obj().into(), p, p, JValue::Int(-1), JValue::Int(-1)],
        )?;
    }
    Ok(())
}

// ── Native methods ──
//
// Each function matches the Java signature next to its name in `NATIVES`. Every one runs its
// body in `guard`, because a panic must not cross into Java.

/// Runs `f`; errors are logged, panics too, and `fallback` is returned instead.
fn guard<'l, T>(
    mut env: JNIEnv<'l>,
    what: &str,
    fallback: T,
    f: impl FnOnce(&mut JNIEnv<'l>) -> Result<T>,
) -> T {
    let result = catch_unwind(AssertUnwindSafe(|| f(&mut env)));
    match result {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            log::error!("{what}: {e}");
            fallback
        }
        // The panic hook has logged it.
        Err(_) => fallback,
    }
}

/// Calls the implementation Android's class has for an overridden method. Returns its result
/// when that is a boolean.
fn super_call(
    env: &mut JNIEnv,
    obj: &JObject,
    parent: &str,
    name: &str,
    sig: &str,
    args: &[JValue],
) -> Result<bool> {
    let class = env.find_class(parent);
    let class = jvm::check(env, class)?;
    let id = env.get_method_id(&class, name, sig);
    let id = jvm::check(env, id)?;
    let args: Vec<jni::sys::jvalue> = args.iter().map(JValue::as_jni).collect();
    let raw = env.get_raw();
    // The `jni` crate has no non-virtual calls.
    // SAFETY: `raw` is this thread's environment. `obj` is an instance of a subclass of
    // `class`, `id` belongs to `class`, and `args` match the signature that found `id`. The
    // return type is taken from the same signature.
    let result = unsafe {
        let table = **raw;
        if sig.ends_with(")Z") {
            table.CallNonvirtualBooleanMethodA.map(|f| {
                f(
                    raw,
                    obj.as_raw(),
                    class.as_raw(),
                    id.into_raw(),
                    args.as_ptr(),
                ) != 0
            })
        } else {
            table.CallNonvirtualVoidMethodA.map(|f| {
                f(
                    raw,
                    obj.as_raw(),
                    class.as_raw(),
                    id.into_raw(),
                    args.as_ptr(),
                );
                false
            })
        }
    };
    jvm::check(env, Ok(()))?;
    result.ok_or_else(|| Error::other("JNI table is incomplete"))
}

type Env<'l> = JNIEnv<'l>;
type Obj<'l> = JObject<'l>;

extern "system" fn task_run(env: Env, this: Obj) {
    guard(env, "task", (), |env| {
        let id = env
            .get_field(&this, "id", "J")
            .and_then(|v| v.j())
            .map_err(err)?;
        jvm::run_job(env, id);
        Ok(())
    });
}

extern "system" fn view_surface_created(env: Env, this: Obj, holder: Obj) {
    guard(env, "surfaceCreated", (), |env| {
        if kind(env, &this) == KIND_X11 {
            desktop::x11_surface_created(env, &holder)
        } else {
            Ok(())
        }
    });
}
extern "system" fn view_surface_changed(
    env: Env,
    this: Obj,
    holder: Obj,
    _format: jint,
    w: jint,
    h: jint,
) {
    guard(env, "surfaceChanged", (), |env| {
        surface_changed(env, &this, &holder, (w.max(1) as u32, h.max(1) as u32))
    });
}
extern "system" fn view_surface_destroyed(env: Env, this: Obj, _holder: Obj) {
    guard(env, "surfaceDestroyed", (), |env| {
        let kind = kind(env, &this);
        if kind == KIND_X11 {
            return desktop::x11_surface_destroyed(env, &this);
        }
        if let Some(s) = surface_of(kind) {
            s.set_window(None);
        }
        Ok(())
    });
}
extern "system" fn view_touch(env: Env, this: Obj, event: Obj) -> jboolean {
    guard(env, "touch", 0, |env| Ok(touch(env, &this, &event).into()))
}
extern "system" fn view_generic_motion(env: Env, this: Obj, event: Obj) -> jboolean {
    guard(env, "motion", 0, |env| {
        Ok(generic_motion(env, &this, &event).into())
    })
}
extern "system" fn view_key_pre_ime(env: Env, this: Obj, event: Obj) -> jboolean {
    guard(env, "key", 0, |env| {
        if kind(env, &this) == KIND_X11 {
            if let Some(k) = key_input(env, &event) {
                if desktop::key(k) {
                    return Ok(1);
                }
            }
        }
        super_call(
            env,
            &this,
            glue::SURFACE_VIEW,
            "dispatchKeyEventPreIme",
            "(Landroid/view/KeyEvent;)Z",
            &[(&event).into()],
        )
        .map(Into::into)
    })
}
fn view_key(env: Env, this: &Obj, code: jint, event: &Obj, name: &str) -> jboolean {
    guard(env, name, 0, |env| {
        if kind(env, this) == KIND_APP && code != droiddesk_display::keys::code::BACK {
            if let Some(k) = key_input(env, event) {
                let events = surface::key_events(k.code, k.unicode, k.down);
                if !events.is_empty() {
                    if let Some(s) = main_surface() {
                        s.events(events);
                    }
                    return Ok(1);
                }
            }
        }
        super_call(
            env,
            this,
            glue::SURFACE_VIEW,
            name,
            "(ILandroid/view/KeyEvent;)Z",
            &[JValue::Int(code), event.into()],
        )
        .map(Into::into)
    })
}
extern "system" fn view_key_down(env: Env, this: Obj, code: jint, event: Obj) -> jboolean {
    view_key(env, &this, code, &event, "onKeyDown")
}
extern "system" fn view_key_up(env: Env, this: Obj, code: jint, event: Obj) -> jboolean {
    view_key(env, &this, code, &event, "onKeyUp")
}
extern "system" fn view_is_text_editor(env: Env, this: Obj) -> jboolean {
    guard(env, "onCheckIsTextEditor", 0, |env| {
        Ok((kind(env, &this) != KIND_OVERLAY).into())
    })
}
extern "system" fn view_input_connection(env: Env, this: Obj, info: Obj) -> jobject {
    guard(env, "input connection", std::ptr::null_mut(), |env| {
        Ok(input_connection(env, &this, &info)?.into_raw())
    })
}
extern "system" fn view_insets(env: Env, this: Obj, insets: Obj) -> jobject {
    let same = insets.as_raw();
    guard(env, "insets", (), |env| {
        insets_changed(env, &this, &insets);
        Ok(())
    });
    same
}
extern "system" fn view_clip_changed(env: Env, _this: Obj) {
    guard(env, "clipboard", (), desktop::clipboard_changed);
}
extern "system" fn view_hover(env: Env, this: Obj, event: Obj) -> jboolean {
    guard(env, "hover", 0, |env| {
        hover(env, &this, &event).map(Into::into)
    })
}
extern "system" fn view_nodes(env: Env, this: Obj) -> jobject {
    guard(env, "accessibility", std::ptr::null_mut(), |env| {
        let kind = kind(env, &this);
        Ok(accessibility::provider(env, kind, surface_of(kind))?.into_raw())
    })
}
extern "system" fn nodes_info(env: Env, this: Obj, id: jint) -> jobject {
    guard(env, "accessibility node", std::ptr::null_mut(), |env| {
        let kind = kind(env, &this);
        accessibility::node_info(env, kind, id, false)
    })
}
extern "system" fn nodes_focus(env: Env, this: Obj, which: jint) -> jobject {
    guard(env, "accessibility focus", std::ptr::null_mut(), |env| {
        let kind = kind(env, &this);
        accessibility::node_info(env, kind, which, true)
    })
}
extern "system" fn nodes_action(
    env: Env,
    this: Obj,
    id: jint,
    action: jint,
    arguments: Obj,
) -> jboolean {
    guard(env, "accessibility action", 0, |env| {
        let kind = kind(env, &this);
        accessibility::perform(env, kind, id, action, &arguments, surface_of(kind)).map(Into::into)
    })
}
extern "system" fn view_reset_ime(_env: Env, _this: Obj) {
    desktop::reset_ime();
}
extern "system" fn view_set_clipboard(env: Env, _this: Obj, text: Obj) {
    guard(env, "clipboard from Linux", (), |env| {
        desktop::clipboard_from_linux(env, &text)
    });
}
extern "system" fn view_request_clipboard(env: Env, this: Obj) {
    guard(env, "clipboard to Linux", (), |env| {
        desktop::clipboard_to_linux(env, &this)
    });
}

extern "system" fn ime_begin(env: Env, this: Obj) -> jboolean {
    guard(env, "ime", 0, |env| {
        edit(env, &this, |i| (i.begin_batch(), vec![], vec![]));
        Ok(1)
    })
}
extern "system" fn ime_end(env: Env, this: Obj) -> jboolean {
    guard(env, "ime", 0, |env| {
        let open = edit(env, &this, |i| {
            let (open, report) = i.end_batch();
            (open, vec![], report)
        });
        Ok(open.into())
    })
}
extern "system" fn ime_text_around(env: Env, _this: Obj, _length: jint, _flags: jint) -> jobject {
    guard(env, "ime", std::ptr::null_mut(), |env| {
        Ok(jstr(env, " ")?.into_raw())
    })
}
extern "system" fn ime_composing_region(
    _env: Env,
    _this: Obj,
    _start: jint,
    _end: jint,
) -> jboolean {
    1
}
extern "system" fn ime_compose(env: Env, this: Obj, text: Obj, _cursor: jint) -> jboolean {
    guard(env, "ime", 0, |env| {
        let text = desktop::chars(env, &text);
        edit(env, &this, |i| ((), vec![i.compose(&text)], vec![]));
        Ok(1)
    })
}
extern "system" fn ime_commit(env: Env, this: Obj, text: Obj, cursor: jint) -> jboolean {
    guard(env, "ime", 0, |env| {
        let text = desktop::chars(env, &text);
        edit(env, &this, |i| {
            let (e, report) = i.commit(&text, cursor);
            ((), vec![e], report)
        });
        Ok(1)
    })
}
extern "system" fn ime_finish(env: Env, this: Obj) -> jboolean {
    guard(env, "ime", 0, |env| {
        edit(env, &this, |i| (i.finish_composing(), vec![], vec![]));
        Ok(1)
    })
}
extern "system" fn ime_delete(env: Env, this: Obj, before: jint, after: jint) -> jboolean {
    guard(env, "ime", 0, |env| {
        edit(env, &this, |i| ((), i.delete(before, after), vec![]));
        Ok(1)
    })
}
extern "system" fn ime_select(env: Env, this: Obj, start: jint, end: jint) -> jboolean {
    guard(env, "ime", 0, |env| {
        edit(env, &this, |i| {
            let (e, report) = i.select(start, end);
            ((), e.into_iter().collect(), report)
        });
        Ok(1)
    })
}
extern "system" fn ime_action(env: Env, this: Obj, _action: jint) -> jboolean {
    guard(env, "ime", 0, |env| {
        edit(env, &this, |i| {
            (i.finish_composing(), vec![Edit::Enter], vec![])
        });
        Ok(1)
    })
}
extern "system" fn ime_key(env: Env, this: Obj, event: Obj) -> jboolean {
    guard(env, "ime", 0, |env| {
        let Some(k) = key_input(env, &event) else {
            return Ok(0);
        };
        let taken = if kind(env, &this) == KIND_X11 {
            desktop::key(k)
        } else {
            let events = surface::key_events(k.code, k.unicode, k.down);
            let any = !events.is_empty();
            if let Some(s) = main_surface() {
                s.events(events);
            }
            any
        };
        if taken {
            return Ok(1);
        }
        super_call(
            env,
            &this,
            glue::INPUT_CONNECTION,
            "sendKeyEvent",
            "(Landroid/view/KeyEvent;)Z",
            &[(&event).into()],
        )
        .map(Into::into)
    })
}

extern "system" fn main_on_create(env: Env, this: Obj, state: Obj) {
    guard(env, "main activity", (), |env| {
        jvm::set_context(env, &this)?;
        super_call(
            env,
            &this,
            glue::ACTIVITY,
            "onCreate",
            "(Landroid/os/Bundle;)V",
            &[(&state).into()],
        )?;
        desktop::preload()?;
        main_create(env, &this)
    });
}
extern "system" fn main_on_new_intent(env: Env, this: Obj, intent: Obj) {
    guard(env, "new intent", (), |env| {
        super_call(
            env,
            &this,
            glue::ACTIVITY,
            "onNewIntent",
            "(Landroid/content/Intent;)V",
            &[(&intent).into()],
        )?;
        main_new_intent(env, &this, &intent)
    });
}
extern "system" fn main_on_resume(env: Env, this: Obj) {
    guard(env, "resume", (), |env| {
        super_call(env, &this, glue::ACTIVITY, "onResume", "()V", &[])?;
        // Permissions, the home app or battery settings may have changed elsewhere.
        if let Some(e) = engine() {
            e.refresh();
        }
        Ok(())
    });
}
extern "system" fn main_on_destroy(env: Env, this: Obj) {
    guard(env, "destroy", (), |env| {
        super_call(env, &this, glue::ACTIVITY, "onDestroy", "()V", &[])?;
        let mut main = lock(&MAIN);
        if main.as_ref().is_some_and(|m| {
            env.is_same_object(m.activity.as_obj(), &this)
                .unwrap_or(false)
        }) {
            *main = None;
            accessibility::forget(KIND_APP);
        }
        Ok(())
    });
}
extern "system" fn main_on_configuration(env: Env, this: Obj, config: Obj) {
    guard(env, "configuration", (), |env| {
        super_call(
            env,
            &this,
            glue::ACTIVITY,
            "onConfigurationChanged",
            "(Landroid/content/res/Configuration;)V",
            &[(&config).into()],
        )?;
        let (density, dark) = look(env, &this);
        if let Some(s) = main_surface() {
            s.look(density, dark);
        }
        Ok(())
    });
}
extern "system" fn main_on_back(env: Env, this: Obj) {
    guard(env, "back", (), |env| {
        let activity = env.new_global_ref(&this).map_err(err)?;
        if let Some(s) = main_surface() {
            // Leaves the app running in the background, like the Home button.
            s.back(move || {
                post(0, move |env| {
                    logged(
                        "leave",
                        call_bool(
                            env,
                            activity.as_obj(),
                            "moveTaskToBack",
                            "(Z)Z",
                            &[JValue::Bool(1)],
                        ),
                    );
                });
            });
        }
        Ok(())
    });
}

extern "system" fn desk_on_create(env: Env, this: Obj, state: Obj) {
    guard(env, "desktop activity", (), |env| {
        jvm::set_context(env, &this)?;
        super_call(
            env,
            &this,
            glue::ACTIVITY,
            "onCreate",
            "(Landroid/os/Bundle;)V",
            &[(&state).into()],
        )?;
        let created = desktop::create(env, &this);
        if created.is_err() {
            call(env, &this, "finish", "()V", &[])?;
            // Android recreated this screen after the process died; begin with the app.
            let main = own_intent(env, "MainActivity")?;
            start(env, &main)?;
        }
        created
    });
}
extern "system" fn desk_on_resume(env: Env, this: Obj) {
    guard(env, "desktop resume", (), |env| {
        super_call(env, &this, glue::ACTIVITY, "onResume", "()V", &[])?;
        desktop::resume(env, &this)
    });
}
extern "system" fn desk_on_pause(env: Env, this: Obj) {
    guard(env, "desktop pause", (), |env| {
        desktop::pause(env);
        super_call(env, &this, glue::ACTIVITY, "onPause", "()V", &[]).map(drop)
    });
}
extern "system" fn desk_on_destroy(env: Env, this: Obj) {
    guard(env, "desktop destroy", (), |env| {
        super_call(env, &this, glue::ACTIVITY, "onDestroy", "()V", &[])?;
        desktop::destroy(env, &this);
        Ok(())
    });
}
extern "system" fn desk_on_configuration(env: Env, this: Obj, config: Obj) {
    guard(env, "configuration", (), |env| {
        super_call(
            env,
            &this,
            glue::ACTIVITY,
            "onConfigurationChanged",
            "(Landroid/content/res/Configuration;)V",
            &[(&config).into()],
        )?;
        desktop::look_changed(env, &this);
        Ok(())
    });
}
extern "system" fn desk_on_focus(env: Env, this: Obj, focused: jboolean) {
    guard(env, "focus", (), |env| {
        super_call(
            env,
            &this,
            glue::ACTIVITY,
            "onWindowFocusChanged",
            "(Z)V",
            &[JValue::Bool(focused)],
        )?;
        desktop::focus_changed(env, &this, focused != 0)
    });
}

const START_NOT_STICKY: jint = 2;

extern "system" fn keep_on_create(env: Env, this: Obj) {
    guard(env, "service", (), |env| {
        jvm::set_context(env, &this)?;
        super_call(env, &this, glue::SERVICE, "onCreate", "()V", &[])?;
        service::keep_alive_create(env)
    });
}
extern "system" fn keep_on_start(
    env: Env,
    this: Obj,
    intent: Obj,
    _flags: jint,
    _id: jint,
) -> jint {
    guard(env, "service command", (), |env| {
        service::keep_alive_command(env, &this, &intent)
    });
    START_NOT_STICKY
}
extern "system" fn keep_on_destroy(env: Env, this: Obj) {
    guard(env, "service end", (), |env| {
        service::keep_alive_destroy(env);
        super_call(env, &this, glue::SERVICE, "onDestroy", "()V", &[]).map(drop)
    });
}
extern "system" fn x11_on_create(env: Env, this: Obj) {
    guard(env, "X server", (), |env| {
        jvm::set_context(env, &this)?;
        super_call(env, &this, glue::SERVICE, "onCreate", "()V", &[])?;
        let started = service::x11_create(env);
        if let Err(e) = &started {
            log::error!("X server: {e}");
            // The app notices that nobody listens. A half-started server is of no use.
            service::x11_destroy();
        }
        started
    });
}
extern "system" fn x11_on_start(
    _env: Env,
    _this: Obj,
    _intent: Obj,
    _flags: jint,
    _id: jint,
) -> jint {
    START_NOT_STICKY
}
extern "system" fn x11_on_destroy(_env: Env, _this: Obj) {
    service::x11_destroy();
}
extern "system" fn lorie_disconnected(_env: Env, _this: Obj) {
    desktop::disconnected();
}

/// Class, method, signature, function.
type Entry = (&'static str, &'static str, &'static str, *mut c_void);

fn natives() -> Vec<Entry> {
    macro_rules! list {
        ($($class:expr => { $($name:literal $sig:literal $f:ident,)* })*) => {
            vec![$($(($class, $name, $sig, $f as *mut c_void),)*)*]
        };
    }
    list! {
        glue::TASK => { "run" "()V" task_run, }
        glue::VIEW => {
            "surfaceCreated" "(Landroid/view/SurfaceHolder;)V" view_surface_created,
            "surfaceChanged" "(Landroid/view/SurfaceHolder;III)V" view_surface_changed,
            "surfaceDestroyed" "(Landroid/view/SurfaceHolder;)V" view_surface_destroyed,
            "onTouchEvent" "(Landroid/view/MotionEvent;)Z" view_touch,
            "onGenericMotionEvent" "(Landroid/view/MotionEvent;)Z" view_generic_motion,
            "dispatchKeyEventPreIme" "(Landroid/view/KeyEvent;)Z" view_key_pre_ime,
            "onKeyDown" "(ILandroid/view/KeyEvent;)Z" view_key_down,
            "onKeyUp" "(ILandroid/view/KeyEvent;)Z" view_key_up,
            "onCheckIsTextEditor" "()Z" view_is_text_editor,
            "onCreateInputConnection" "(Landroid/view/inputmethod/EditorInfo;)Landroid/view/inputmethod/InputConnection;" view_input_connection,
            "onApplyWindowInsets" "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;" view_insets,
            "onPrimaryClipChanged" "()V" view_clip_changed,
            "onHoverEvent" "(Landroid/view/MotionEvent;)Z" view_hover,
            "getAccessibilityNodeProvider" "()Landroid/view/accessibility/AccessibilityNodeProvider;" view_nodes,
            "resetIme" "()V" view_reset_ime,
            "setClipboardText" "(Ljava/lang/String;)V" view_set_clipboard,
            "requestClipboard" "()V" view_request_clipboard,
        }
        glue::INPUT => {
            "beginBatchEdit" "()Z" ime_begin,
            "endBatchEdit" "()Z" ime_end,
            "getTextBeforeCursor" "(II)Ljava/lang/CharSequence;" ime_text_around,
            "getTextAfterCursor" "(II)Ljava/lang/CharSequence;" ime_text_around,
            "setComposingRegion" "(II)Z" ime_composing_region,
            "setComposingText" "(Ljava/lang/CharSequence;I)Z" ime_compose,
            "commitText" "(Ljava/lang/CharSequence;I)Z" ime_commit,
            "finishComposingText" "()Z" ime_finish,
            "deleteSurroundingText" "(II)Z" ime_delete,
            "deleteSurroundingTextInCodePoints" "(II)Z" ime_delete,
            "setSelection" "(II)Z" ime_select,
            "performEditorAction" "(I)Z" ime_action,
            "sendKeyEvent" "(Landroid/view/KeyEvent;)Z" ime_key,
        }
        glue::NODES => {
            "createAccessibilityNodeInfo" "(I)Landroid/view/accessibility/AccessibilityNodeInfo;" nodes_info,
            "findFocus" "(I)Landroid/view/accessibility/AccessibilityNodeInfo;" nodes_focus,
            "performAction" "(IILandroid/os/Bundle;)Z" nodes_action,
        }
        glue::MAIN => {
            "onCreate" "(Landroid/os/Bundle;)V" main_on_create,
            "onNewIntent" "(Landroid/content/Intent;)V" main_on_new_intent,
            "onResume" "()V" main_on_resume,
            "onDestroy" "()V" main_on_destroy,
            "onConfigurationChanged" "(Landroid/content/res/Configuration;)V" main_on_configuration,
            "onBackPressed" "()V" main_on_back,
        }
        glue::DESKTOP => {
            "onCreate" "(Landroid/os/Bundle;)V" desk_on_create,
            "onResume" "()V" desk_on_resume,
            "onPause" "()V" desk_on_pause,
            "onDestroy" "()V" desk_on_destroy,
            "onConfigurationChanged" "(Landroid/content/res/Configuration;)V" desk_on_configuration,
            "onWindowFocusChanged" "(Z)V" desk_on_focus,
        }
        glue::KEEP_ALIVE => {
            "onCreate" "()V" keep_on_create,
            "onStartCommand" "(Landroid/content/Intent;II)I" keep_on_start,
            "onDestroy" "()V" keep_on_destroy,
        }
        glue::X11_SERVICE => {
            "onCreate" "()V" x11_on_create,
            "onStartCommand" "(Landroid/content/Intent;II)I" x11_on_start,
            "onDestroy" "()V" x11_on_destroy,
        }
        glue::LORIE_MAIN => { "clientConnectedStateChanged" "()V" lorie_disconnected, }
    }
}

fn register(env: &mut JNIEnv) -> Result<()> {
    let ours = natives();
    for c in glue::CLASSES {
        let mut methods = vec![];
        for m in c.methods.iter().filter(|m| m.body == Body::Native) {
            let found = ours
                .iter()
                .find(|(class, name, sig, _)| *class == c.name && *name == m.name && *sig == m.sig);
            let (_, _, _, fn_ptr) = found.ok_or_else(|| {
                Error::other(format!("{}.{}{} is not implemented", c.name, m.name, m.sig))
            })?;
            methods.push(NativeMethod {
                name: m.name.into(),
                sig: m.sig.into(),
                fn_ptr: *fn_ptr,
            });
        }
        if !methods.is_empty() {
            let r = env.register_native_methods(class(c.name)?, &methods);
            jvm::check(env, r)?;
        }
    }
    Ok(())
}

/// Called by Android when a class loads this library.
#[no_mangle]
pub extern "system" fn JNI_OnLoad(vm: JavaVM, _reserved: *mut c_void) -> jint {
    logger::install();
    let ready = jvm::init(vm).and_then(|()| jvm::with(register));
    match ready {
        Ok(()) => JNI_VERSION_1_6,
        Err(e) => {
            log::error!("start-up: {e}");
            jni::sys::JNI_ERR
        }
    }
}
