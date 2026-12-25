// SPDX-License-Identifier: GPL-3.0-only
//! TalkBack and other accessibility services.
//!
//! egui describes each frame as an AccessKit tree; `accesskit_android` turns it into Android's
//! node objects and events. Our views only pass the system's questions on. Descriptions are
//! made from the first question on, so nobody pays for them who does not use such a service.
//!
//! The adapter uses a newer `jni` crate than the rest. Only raw references cross between them.
use crate::jvm::{self, err, lock, new, post};
use crate::surface::Surface;
use accesskit_android::{Adapter, PlatformAction, QueuedEvents};
use droiddesk_core::{Error, Result};
use droiddesk_glue::{KIND_APP, KIND_OVERLAY, NODES};
use droiddesk_ui::access::Snapshot;
use egui::accesskit::{ActionHandler, ActionRequest, ActivationHandler, NodeId, TreeUpdate};
use jni::objects::{JObject, JValue};
use jni::sys::jobject;
use jni::JNIEnv;
use std::sync::{Arc, Mutex};

const ACTION_FOCUS: i32 = 0x1;
const ACTION_ACCESSIBILITY_FOCUS: i32 = 0x40;

#[derive(Default)]
struct Access {
    adapter: Adapter,
    snapshot: Snapshot,
}

static APP: Mutex<Option<Access>> = Mutex::new(None);
static OVERLAY: Mutex<Option<Access>> = Mutex::new(None);

fn slot(kind: i32) -> Option<&'static Mutex<Option<Access>>> {
    match kind {
        KIND_APP => Some(&APP),
        KIND_OVERLAY => Some(&OVERLAY),
        _ => None,
    }
}

/// The first tree arrives with the next frame.
struct Later;
impl ActivationHandler for Later {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        None
    }
}

/// Collects what the user asked for.
#[derive(Default)]
struct Requests(Vec<ActionRequest>);
impl ActionHandler for Requests {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.push(request);
    }
}

/// Runs `f` with the adapter's kind of environment.
fn bridge<T>(
    env: &mut JNIEnv,
    f: impl FnOnce(&mut jni22::Env) -> jni22::errors::Result<T>,
) -> Result<T> {
    // SAFETY: the pointer is this thread's environment, valid for the whole call. Both crates
    // describe the same C structure.
    let mut other = unsafe { jni22::EnvUnowned::from_raw(env.get_raw().cast()) };
    let out = match other.with_env(f).into_outcome() {
        jni22::Outcome::Ok(v) => Ok(v),
        jni22::Outcome::Err(e) => Err(Error::other(format!("accessibility: {e}"))),
        jni22::Outcome::Panic(_) => Err(Error::other("accessibility: panic")),
    };
    // Whatever Java objected to must not surface in our caller.
    jvm::check(env, Ok(()))?;
    out
}

/// Borrows one of our references for the other crate.
///
/// # Safety
/// `raw` must be a valid reference for as long as the result is used. The result must not
/// be deleted; it is wrapped so that dropping it does nothing.
unsafe fn borrow<'l>(
    env: &jni22::Env<'l>,
    raw: jobject,
) -> std::mem::ManuallyDrop<jni22::objects::JObject<'l>> {
    // SAFETY: passed on to the caller.
    std::mem::ManuallyDrop::new(unsafe { jni22::objects::JObject::from_raw(env, raw.cast()) })
}

/// Android asks who describes the contents of a view.
pub fn provider<'l>(
    env: &mut JNIEnv<'l>,
    kind: i32,
    surface: Option<Arc<Surface>>,
) -> Result<JObject<'l>> {
    let (Some(slot), Some(surface)) = (slot(kind), surface) else {
        return Ok(JObject::null());
    };
    lock(slot).get_or_insert_default();
    surface.describe(kind);
    new(env, NODES, "(I)V", &[JValue::Int(kind)])
}

/// The activity is gone; the next one starts with a new tree.
pub fn forget(kind: i32) {
    if let Some(s) = slot(kind) {
        *lock(s) = None;
    }
}

/// A frame was drawn. Any thread.
pub fn update(kind: i32, tree: TreeUpdate) {
    post(0, move |env| {
        let events = {
            let Some(slot) = slot(kind) else { return };
            let mut slot = lock(slot);
            let Some(a) = &mut *slot else { return };
            a.snapshot = Snapshot::new(&tree);
            a.adapter.update_if_active(|| tree)
        };
        raise(env, kind, events);
    });
}

/// Must run without locks: Android may ask back at once.
fn raise(env: &mut JNIEnv, kind: i32, events: Option<QueuedEvents>) {
    let (Some(events), Some(host)) = (events, crate::entry::view_of(kind)) else {
        return;
    };
    let r = bridge(env, |env| {
        // SAFETY: `host` is a global reference that outlives this closure.
        let host = unsafe { borrow(env, host.as_obj().as_raw()) };
        events.raise(env, &host)
    });
    jvm::logged("accessibility event", r);
}

pub fn node_info(env: &mut JNIEnv, kind: i32, id: i32, focus: bool) -> Result<jobject> {
    let (Some(slot), Some(host)) = (slot(kind), crate::entry::view_of(kind)) else {
        return Ok(std::ptr::null_mut());
    };
    let mut slot = lock(slot);
    let Some(a) = &mut *slot else {
        return Ok(std::ptr::null_mut());
    };
    bridge(env, |env| {
        // SAFETY: as in `raise`.
        let host = unsafe { borrow(env, host.as_obj().as_raw()) };
        let info = if focus {
            a.adapter.find_focus(&mut Later, env, &host, id)?
        } else {
            a.adapter
                .create_accessibility_node_info(&mut Later, env, &host, id)?
        };
        Ok(info.into_raw().cast())
    })
}

pub fn perform(
    env: &mut JNIEnv,
    kind: i32,
    id: i32,
    action: i32,
    arguments: &JObject,
    surface: Option<Arc<Surface>>,
) -> Result<bool> {
    let (Some(slot), Some(surface)) = (slot(kind), surface) else {
        return Ok(false);
    };
    let raw = arguments.as_raw();
    let action_of = |env: &mut JNIEnv, action: i32| {
        bridge(env, |env| {
            // SAFETY: the argument of the native method we are in.
            let arguments = unsafe { borrow(env, raw) };
            PlatformAction::from_java(env, action, &arguments)
        })
    };
    let Some(platform) = action_of(env, action)? else {
        return Ok(false);
    };
    let focus = if action == ACTION_ACCESSIBILITY_FOCUS {
        action_of(env, ACTION_FOCUS)?
    } else {
        None
    };
    let (events, requests) = {
        let mut slot = lock(slot);
        let Some(a) = &mut *slot else {
            return Ok(false);
        };
        let mut requests = Requests::default();
        let events = a.adapter.perform_action(&mut requests, id, &platform);
        // The adapter keeps its numbers to itself. An input-focus request that is never sent
        // tells which node has this one.
        if let Some(f) = focus {
            let mut probe = Requests::default();
            let _ = a.adapter.perform_action(&mut probe, id, &f);
            let node: Option<NodeId> = probe.0.first().map(|r| r.target_node);
            requests.0.extend(node.and_then(|n| a.snapshot.reveal(n)));
        }
        (events, requests)
    };
    let done = events.is_some() || !requests.0.is_empty();
    surface.events(
        requests
            .0
            .into_iter()
            .map(egui::Event::AccessKitActionRequest)
            .collect(),
    );
    raise(env, kind, events);
    Ok(done)
}

/// A finger explores the screen.
pub fn hover(env: &mut JNIEnv, kind: i32, action: i32, x: f32, y: f32) -> bool {
    let Some(slot) = slot(kind) else { return false };
    let events = match &mut *lock(slot) {
        Some(a) => a.adapter.on_hover_event(&mut Later, action, x, y),
        None => return false,
    };
    let known = events.is_some();
    raise(env, kind, events);
    known
}

/// Names a view that has no virtual contents.
pub fn describe_view(env: &mut JNIEnv, view: &JObject, text: &str) -> Result<()> {
    let text = jvm::jstr(env, text)?;
    let r = env.call_method(
        view,
        "setContentDescription",
        "(Ljava/lang/CharSequence;)V",
        &[(&text).into()],
    );
    jvm::check(env, r)?.v().map_err(err)
}
