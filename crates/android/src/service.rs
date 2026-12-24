// SPDX-License-Identifier: GPL-3.0-only
//! The keep-alive foreground service, and the separate process that hosts the X server.
use crate::jvm::{self, call, call_obj, check, class, context, err, jstr, lock, logged, new, static_call, string, with, CMD_ENTRY};
use crate::platform::own_intent;
use droiddesk_core::{AppPaths, Error, Result};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::Mutex;

pub const STOP_ACTION: &str = "com.orailnoor.droiddesk.action.STOP_DESKTOP";
pub const OPEN_ACTION: &str = "com.orailnoor.droiddesk.action.OPEN_DESKTOP";
const CHANNEL: &str = "droiddesk_service";
const NOTIFICATION: i32 = 1001;

static WAKE_LOCK: Mutex<Option<GlobalRef>> = Mutex::new(None);

// ── Foreground service ──

pub fn keep_alive_create(env: &mut JNIEnv) -> Result<()> {
    let (id, name) = (jstr(env, CHANNEL)?, jstr(env, "Linux desktop")?);
    const IMPORTANCE_LOW: i32 = 2;
    let channel = new(env, "android/app/NotificationChannel", "(Ljava/lang/String;Ljava/lang/CharSequence;I)V", &[(&id).into(), (&name).into(), JValue::Int(IMPORTANCE_LOW)])?;
    call(env, &channel, "setShowBadge", "(Z)V", &[JValue::Bool(0)])?;
    let manager = jvm::system_service(env, "notification")?;
    call(env, &manager, "createNotificationChannel", "(Landroid/app/NotificationChannel;)V", &[(&channel).into()])?;
    // Linux programs keep working with the screen off. Held only while this service runs.
    let power = jvm::system_service(env, "power")?;
    let tag = jstr(env, "DroidDesk::LinuxRuntime")?;
    let wake = call_obj(env, &power, "newWakeLock", "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;", &[JValue::Int(1), (&tag).into()])?;
    call(env, &wake, "acquire", "()V", &[])?;
    *lock(&WAKE_LOCK) = Some(env.new_global_ref(wake).map_err(err)?);
    Ok(())
}

pub fn keep_alive_destroy(env: &mut JNIEnv) {
    if let Some(wake) = lock(&WAKE_LOCK).take() {
        logged("release wake lock", call(env, wake.as_obj(), "release", "()V", &[]));
    }
}

/// Shows the notification, or handles its Stop button.
pub fn keep_alive_command(env: &mut JNIEnv, service: &JObject, intent: &JObject) -> Result<()> {
    if !intent.is_null() {
        let action = call_obj(env, intent, "getAction", "()Ljava/lang/String;", &[])?;
        if string(env, &action).as_deref() == Some(STOP_ACTION) {
            match crate::entry::engine() {
                Some(engine) => engine.stop_session(),
                None => {
                    call(env, service, "stopSelf", "()V", &[])?;
                }
            }
            return Ok(());
        }
    }
    let notification = notification(env)?;
    call(env, service, "startForeground", "(ILandroid/app/Notification;)V", &[JValue::Int(NOTIFICATION), (&notification).into()]).map(drop)
}

fn notification<'l>(env: &mut JNIEnv<'l>) -> Result<JObject<'l>> {
    // FLAG_UPDATE_CURRENT | FLAG_IMMUTABLE
    let flags = JValue::Int(0x0800_0000 | 0x0400_0000);
    let open = own_intent(env, "MainActivity")?;
    let action = jstr(env, OPEN_ACTION)?;
    call_obj(env, &open, "setAction", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&action).into()])?;
    call_obj(env, &open, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000 | 0x2000_0000)])?;
    const PENDING: &str = "android/app/PendingIntent";
    let sig = "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;";
    let open = static_call(env, PENDING, "getActivity", sig, &[context().into(), JValue::Int(0), (&open).into(), flags])?.l().map_err(err)?;
    let stop = own_intent(env, "DroidDeskService")?;
    let action = jstr(env, STOP_ACTION)?;
    call_obj(env, &stop, "setAction", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&action).into()])?;
    let stop = static_call(env, PENDING, "getService", sig, &[context().into(), JValue::Int(1), (&stop).into(), flags])?.l().map_err(err)?;

    let id = jstr(env, CHANNEL)?;
    let builder = new(env, "android/app/Notification$Builder", "(Landroid/content/Context;Ljava/lang/String;)V", &[context().into(), (&id).into()])?;
    let b = |env: &mut JNIEnv, name: &str, arg: &str, value: JValue| {
        call(env, &builder, name, &format!("({arg})Landroid/app/Notification$Builder;"), &[value]).map(drop)
    };
    const TEXT: &str = "Ljava/lang/CharSequence;";
    let title = jstr(env, "DroidDesk")?;
    b(env, "setContentTitle", TEXT, (&title).into())?;
    let text = jstr(env, "Linux is running")?;
    b(env, "setContentText", TEXT, (&text).into())?;
    // android.R.drawable.ic_menu_compass
    b(env, "setSmallIcon", "I", JValue::Int(0x0108_0038))?;
    b(env, "setContentIntent", "Landroid/app/PendingIntent;", (&open).into())?;
    b(env, "setOngoing", "Z", JValue::Bool(1))?;
    for (label, target) in [("Open", &open), ("Stop", &stop)] {
        let label = jstr(env, label)?;
        let action = new(
            env, "android/app/Notification$Action$Builder", "(ILjava/lang/CharSequence;Landroid/app/PendingIntent;)V",
            &[JValue::Int(0), (&label).into(), target.into()],
        )?;
        let action = call_obj(env, &action, "build", "()Landroid/app/Notification$Action;", &[])?;
        b(env, "addAction", "Landroid/app/Notification$Action;", (&action).into())?;
    }
    call_obj(env, &builder, "build", "()Landroid/app/Notification;", &[])
}

// ── X server process ──

fn app_paths(env: &mut JNIEnv) -> Result<AppPaths> {
    use droiddesk_runtime::Platform;
    Ok(crate::platform::AndroidPlatform::new(env)?.paths())
}

/// Starts the server and the socket that hands out connections to it. Main thread of the
/// `:x11` process: the server's frame callback needs a thread with a looper.
pub fn x11_create(env: &mut JNIEnv) -> Result<()> {
    let paths = app_paths(env)?;
    droiddesk_x11::prepare_socket(&paths)?;
    for (key, value) in droiddesk_x11::server_env(&paths)? {
        // This process has no other native threads of ours yet, and the server reads its
        // environment once, during the call below.
        std::env::set_var(key, value);
    }
    let string_class = env.find_class("java/lang/String");
    let string_class = check(env, string_class)?;
    let args = env.new_object_array(droiddesk_x11::SERVER_ARGS.len() as i32, string_class, JObject::null()).map_err(err)?;
    for (i, arg) in droiddesk_x11::SERVER_ARGS.iter().enumerate() {
        let arg = jstr(env, arg)?;
        env.set_object_array_element(&args, i as i32, arg).map_err(err)?;
    }
    // Initialising the class loads libXlorie.so.
    if !static_call(env, CMD_ENTRY, "start", "([Ljava/lang/String;)Z", &[(&*args).into()])?.z().map_err(err)? {
        return Err(Error::other("the native X server refused to start"));
    }
    let listener = droiddesk_x11::control::listen(&paths)?;
    std::thread::spawn(move || {
        droiddesk_x11::control::serve(&listener, || Some(connection().map(|fd| vec![fd])));
    });
    log::info!("X server started in process {}", std::process::id());
    Ok(())
}

/// A fresh client connection to the server in this process.
fn connection() -> Result<OwnedFd> {
    with(|env| {
        let entry = env.new_object(class(CMD_ENTRY)?, "()V", &[]);
        let entry = check(env, entry)?;
        let pfd = call_obj(env, &entry, "getXConnection", "()Landroid/os/ParcelFileDescriptor;", &[])?;
        if pfd.is_null() {
            return Err(Error::other("the X server gave no connection"));
        }
        let fd = call(env, &pfd, "detachFd", "()I", &[])?.i().map_err(err)?;
        // SAFETY: detachFd transfers ownership of the descriptor to us.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    })
}

/// The server's threads cannot be stopped one by one; the process exists only for it.
pub fn x11_destroy() -> ! {
    log::info!("X server process ends");
    std::process::exit(0)
}
