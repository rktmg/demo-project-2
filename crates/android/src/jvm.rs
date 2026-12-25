// SPDX-License-Identifier: GPL-3.0-only
//! Small, safe-to-use layer over JNI: attaching threads, class lookup, posting to the UI thread.
use droiddesk_core::{Error, Result};
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue, JValueOwned};
use jni::{JNIEnv, JavaVM};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

pub const PACKAGE: &str = "com/orailnoor/droiddesk";
pub use droiddesk_glue::{CMD_ENTRY, LORIE_VIEW};

struct Jvm {
    vm: JavaVM,
    /// Application classes. Native threads cannot look them up later, because `FindClass`
    /// there only sees the framework.
    classes: HashMap<&'static str, GlobalRef>,
}

static JVM: OnceLock<Jvm> = OnceLock::new();
static CONTEXT: OnceLock<GlobalRef> = OnceLock::new();
static HANDLER: OnceLock<GlobalRef> = OnceLock::new();

type Job = Box<dyn FnOnce(&mut JNIEnv) + Send>;
static JOBS: Mutex<(i64, Option<HashMap<i64, Job>>)> = Mutex::new((0, None));

pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn err(e: jni::errors::Error) -> Error {
    Error::other(format!("Android call failed: {e}"))
}

/// Turns a pending Java exception into an error; leaving it pending would crash the next call.
pub fn check<T>(env: &mut JNIEnv, r: jni::errors::Result<T>) -> Result<T> {
    if env.exception_check().unwrap_or(false) {
        let text = env.exception_occurred().ok().and_then(|t| {
            env.exception_clear().ok()?;
            let s = env
                .call_method(&t, "toString", "()Ljava/lang/String;", &[])
                .ok()?
                .l()
                .ok()?;
            string(env, &s)
        });
        let _ = env.exception_clear();
        return Err(Error::other(
            text.unwrap_or_else(|| "Java exception".into()),
        ));
    }
    r.map_err(err)
}

/// Called from `JNI_OnLoad`, where the application's class loader is in effect.
pub fn init(vm: JavaVM) -> Result<()> {
    let classes = {
        let mut env = vm.get_env().map_err(err)?;
        let mut classes = HashMap::new();
        for name in droiddesk_glue::CLASSES.iter().map(|c| c.name) {
            let class = env.find_class(name);
            let class = check(&mut env, class)?;
            classes.insert(name, env.new_global_ref(class).map_err(err)?);
        }
        classes
    };
    let _ = JVM.set(Jvm { vm, classes });
    Ok(())
}

/// Remembers the application context and the main thread's handler. Main thread only.
pub fn set_context(env: &mut JNIEnv, any: &JObject) -> Result<()> {
    if CONTEXT.get().is_some() {
        return Ok(());
    }
    let app = call_obj(
        env,
        any,
        "getApplicationContext",
        "()Landroid/content/Context;",
        &[],
    )?;
    let looper = env.call_static_method(
        "android/os/Looper",
        "getMainLooper",
        "()Landroid/os/Looper;",
        &[],
    );
    let looper = check(env, looper)?.l().map_err(err)?;
    let handler = new(
        env,
        "android/os/Handler",
        "(Landroid/os/Looper;)V",
        &[(&looper).into()],
    )?;
    let _ = HANDLER.set(env.new_global_ref(handler).map_err(err)?);
    let _ = CONTEXT.set(env.new_global_ref(app).map_err(err)?);
    Ok(())
}

pub fn context() -> &'static JObject<'static> {
    CONTEXT
        .get()
        .map(GlobalRef::as_obj)
        .expect("set by the first activity or service")
}

/// Runs `f` with an environment for this thread. Local references are released afterwards.
pub fn with<T>(f: impl FnOnce(&mut JNIEnv) -> Result<T>) -> Result<T> {
    let jvm = JVM
        .get()
        .ok_or_else(|| Error::other("JNI is not initialised"))?;
    // Permanent: worker threads come back often, and threads detach when they exit.
    let mut env = jvm.vm.attach_current_thread_permanently().map_err(err)?;
    let mut out = None;
    let frame = env.with_local_frame(64, |env| {
        out = Some(f(env));
        Ok::<_, jni::errors::Error>(())
    });
    check(&mut env, frame)?;
    out.unwrap_or_else(|| Err(Error::other("JNI frame failed")))
}

pub fn class(name: &str) -> Result<&'static JClass<'static>> {
    let global = JVM
        .get()
        .and_then(|j| j.classes.get(name))
        .ok_or_else(|| Error::other(format!("class {name} is not cached")))?;
    // `JClass` is a transparent wrapper around `JObject`.
    Ok(<&JClass>::from(global.as_obj()))
}

pub fn new<'l>(
    env: &mut JNIEnv<'l>,
    name: &str,
    sig: &str,
    args: &[JValue],
) -> Result<JObject<'l>> {
    let r = match class(name) {
        Ok(c) => env.new_object(c, sig, args),
        Err(_) => env.new_object(name, sig, args),
    };
    check(env, r)
}

pub fn call<'l>(
    env: &mut JNIEnv<'l>,
    obj: &JObject,
    name: &str,
    sig: &str,
    args: &[JValue],
) -> Result<JValueOwned<'l>> {
    let r = env.call_method(obj, name, sig, args);
    check(env, r)
}

pub fn call_obj<'l>(
    env: &mut JNIEnv<'l>,
    obj: &JObject,
    name: &str,
    sig: &str,
    args: &[JValue],
) -> Result<JObject<'l>> {
    call(env, obj, name, sig, args)?.l().map_err(err)
}

pub fn call_int(env: &mut JNIEnv, obj: &JObject, name: &str, args: &[JValue]) -> i32 {
    let sig = format!("({})I", "I".repeat(args.len()));
    call(env, obj, name, &sig, args)
        .and_then(|v| v.i().map_err(err))
        .unwrap_or(0)
}

pub fn call_float(env: &mut JNIEnv, obj: &JObject, name: &str, args: &[JValue]) -> f32 {
    let sig = format!("({})F", "I".repeat(args.len()));
    call(env, obj, name, &sig, args)
        .and_then(|v| v.f().map_err(err))
        .unwrap_or(0.0)
}

pub fn call_bool(
    env: &mut JNIEnv,
    obj: &JObject,
    name: &str,
    sig: &str,
    args: &[JValue],
) -> Result<bool> {
    call(env, obj, name, sig, args)?.z().map_err(err)
}

pub fn static_call<'l>(
    env: &mut JNIEnv<'l>,
    name: &str,
    method: &str,
    sig: &str,
    args: &[JValue],
) -> Result<JValueOwned<'l>> {
    let r = match class(name) {
        Ok(c) => env.call_static_method(c, method, sig, args),
        Err(_) => env.call_static_method(name, method, sig, args),
    };
    check(env, r)
}

pub fn jstr<'l>(env: &mut JNIEnv<'l>, text: &str) -> Result<JObject<'l>> {
    let s = env.new_string(text);
    check(env, s).map(JObject::from)
}

/// Java string to Rust; `None` for null.
pub fn string(env: &mut JNIEnv, obj: &JObject) -> Option<String> {
    if obj.is_null() {
        return None;
    }
    let s: &JString = obj.into();
    let text = env.get_string(s).ok().map(String::from);
    text
}

pub fn sdk() -> i32 {
    static SDK: OnceLock<i32> = OnceLock::new();
    *SDK.get_or_init(|| {
        with(|env| {
            let v = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I");
            check(env, v)?.i().map_err(err)
        })
        .unwrap_or(28)
    })
}

pub fn system_service<'l>(env: &mut JNIEnv<'l>, name: &str) -> Result<JObject<'l>> {
    let name = jstr(env, name)?;
    call_obj(
        env,
        context(),
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &[(&name).into()],
    )
}

/// Logs an error of a call whose failure the user cannot act on.
pub fn logged<T>(what: &str, r: Result<T>) -> Option<T> {
    r.map_err(|e| log::warn!("{what}: {e}")).ok()
}

/// Runs `job` on Android's main thread after `delay_ms`.
pub fn post(delay_ms: u64, job: impl FnOnce(&mut JNIEnv) + Send + 'static) {
    let id = {
        let mut jobs = lock(&JOBS);
        jobs.0 += 1;
        let id = jobs.0;
        jobs.1.get_or_insert_default().insert(id, Box::new(job));
        id
    };
    let posted = with(|env| {
        let task = new(env, droiddesk_glue::TASK, "(J)V", &[JValue::Long(id)])?;
        let handler = HANDLER
            .get()
            .ok_or_else(|| Error::other("no main thread handler"))?;
        call_bool(
            env,
            handler.as_obj(),
            "postDelayed",
            "(Ljava/lang/Runnable;J)Z",
            &[(&task).into(), JValue::Long(delay_ms as i64)],
        )
    });
    if !matches!(posted, Ok(true)) {
        log::error!("could not reach the main thread");
        if let Some(jobs) = &mut lock(&JOBS).1 {
            jobs.remove(&id);
        }
    }
}

/// Body of `DdTask.run`.
pub fn run_job(env: &mut JNIEnv, id: i64) {
    let job = lock(&JOBS).1.as_mut().and_then(|j| j.remove(&id));
    if let Some(job) = job {
        job(env);
        // An exception left behind would surface in Android's looper and end the app.
        let _ = env.exception_clear();
    }
}
