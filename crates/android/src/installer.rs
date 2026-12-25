// SPDX-License-Identifier: GPL-3.0-only
//! Installing a downloaded release through Android's `PackageInstaller`.
use crate::jvm::{self, call, call_obj, context, err, jstr, lock, new, static_call, string, with};
use crate::platform::{own_intent, package_manager, start};
use crate::trust;
use droiddesk_core::{Error, IoContext, Result, APP_ID};
use droiddesk_runtime::model::Tone;
use jni::objects::{JByteArray, JObject, JObjectArray, JValue};
use jni::JNIEnv;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

pub const STATUS_ACTION: &str = "com.orailnoor.droiddesk.action.INSTALL_STATUS";
const GET_SIGNING_CERTIFICATES: i32 = 0x0800_0000;
const GET_SIGNATURES: i32 = 0x40;
/// Number of the installation that waits for Android's answer.
static RUNNING: Mutex<Option<i32>> = Mutex::new(None);
const SESSION: &str = "android/content/pm/PackageInstaller$Session";

/// Signing certificates of a `PackageInfo`.
fn signers(env: &mut JNIEnv, info: &JObject) -> Result<Vec<Vec<u8>>> {
    let signing = env.get_field(info, "signingInfo", "Landroid/content/pm/SigningInfo;");
    let signing = jvm::check(env, signing)?.l().map_err(err)?;
    if signing.is_null() {
        return Ok(vec![]);
    }
    let list: JObjectArray = call_obj(
        env,
        &signing,
        "getApkContentsSigners",
        "()[Landroid/content/pm/Signature;",
        &[],
    )?
    .into();
    let mut out = vec![];
    for i in 0..env.get_array_length(&list).map_err(err)? {
        let signature = env.get_object_array_element(&list, i).map_err(err)?;
        let bytes: JByteArray = call_obj(env, &signature, "toByteArray", "()[B", &[])?.into();
        out.push(env.convert_byte_array(bytes).map_err(err)?);
    }
    Ok(out)
}

/// Android would refuse a foreign key too, but only with a generic message.
pub fn verify(apk: &Path) -> Result<()> {
    with(|env| {
        let pm = package_manager(env)?;
        let path = jstr(env, &apk.to_string_lossy())?;
        let archive = call_obj(
            env,
            &pm,
            "getPackageArchiveInfo",
            "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;",
            // Android 9 only reads the certificates of a file when the old flag is set as well.
            &[
                (&path).into(),
                JValue::Int(GET_SIGNING_CERTIFICATES | GET_SIGNATURES),
            ],
        )?;
        if archive.is_null() {
            return Err(Error::Invalid(
                "The downloaded file is not a valid app".into(),
            ));
        }
        let name = env.get_field(&archive, "packageName", "Ljava/lang/String;");
        let name = jvm::check(env, name)?.l().map_err(err)?;
        if string(env, &name).as_deref() != Some(APP_ID) {
            return Err(Error::Invalid("The downloaded app is not DroidDesk".into()));
        }
        let own_name = jstr(env, APP_ID)?;
        let installed = call_obj(
            env,
            &pm,
            "getPackageInfo",
            "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;",
            &[(&own_name).into(), JValue::Int(GET_SIGNING_CERTIFICATES)],
        )?;
        let (new, own) = (signers(env, &archive)?, signers(env, &installed)?);
        if new.iter().any(|c| own.contains(c)) {
            Ok(())
        } else {
            Err(Error::Invalid("This release is signed with a different key. Install it once from the release page.".into()))
        }
    })
}

pub fn install(apk: &Path) -> Result<()> {
    let mut file = std::fs::File::open(apk).context("open update")?;
    let size = file.metadata().context("stat update")?.len();
    with(|env| {
        let pm = package_manager(env)?;
        let installer = call_obj(
            env,
            &pm,
            "getPackageInstaller",
            "()Landroid/content/pm/PackageInstaller;",
            &[],
        )?;
        const FULL_INSTALL: i32 = 1;
        let params = new(
            env,
            "android/content/pm/PackageInstaller$SessionParams",
            "(I)V",
            &[JValue::Int(FULL_INSTALL)],
        )?;
        let id = call(
            env,
            &installer,
            "createSession",
            "(Landroid/content/pm/PackageInstaller$SessionParams;)I",
            &[(&params).into()],
        )?
        .i()
        .map_err(err)?;
        let session = call_obj(
            env,
            &installer,
            "openSession",
            &format!("(I)L{SESSION};"),
            &[JValue::Int(id)],
        )?;
        *lock(&RUNNING) = Some(id);
        let result = send(env, &session, &mut file, size, id);
        if result.is_err() {
            *lock(&RUNNING) = None;
            let _ = call(env, &session, "abandon", "()V", &[]);
        }
        let _ = call(env, &session, "close", "()V", &[]);
        result
    })
}

fn send(
    env: &mut JNIEnv,
    session: &JObject,
    file: &mut std::fs::File,
    size: u64,
    id: i32,
) -> Result<()> {
    let name = jstr(env, "droiddesk.apk")?;
    let out = call_obj(
        env,
        session,
        "openWrite",
        "(Ljava/lang/String;JJ)Ljava/io/OutputStream;",
        &[(&name).into(), JValue::Long(0), JValue::Long(size as i64)],
    )?;
    const CHUNK: usize = 256 * 1024;
    let array = env.new_byte_array(CHUNK as i32).map_err(err)?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file.read(&mut buf).context("read update")?;
        if n == 0 {
            break;
        }
        let signed: Vec<i8> = buf[..n].iter().map(|b| *b as i8).collect();
        env.set_byte_array_region(&array, 0, &signed).map_err(err)?;
        call(
            env,
            &out,
            "write",
            "([BII)V",
            &[(&*array).into(), JValue::Int(0), JValue::Int(n as i32)],
        )?;
    }
    call(
        env,
        session,
        "fsync",
        "(Ljava/io/OutputStream;)V",
        &[(&out).into()],
    )?;
    call(env, &out, "close", "()V", &[])?;
    // Android fills in the result, so the intent has to be mutable from version 12 on. It names
    // our service explicitly, and other apps cannot reach that.
    let status = own_intent(env, "DroidDeskService")?;
    let action = jstr(env, STATUS_ACTION)?;
    call_obj(
        env,
        &status,
        "setAction",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &[(&action).into()],
    )?;
    let flags = 0x0800_0000 | if jvm::sdk() >= 31 { 0x0200_0000 } else { 0 };
    let pending = static_call(
        env,
        "android/app/PendingIntent",
        "getService",
        "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
        &[
            context().into(),
            JValue::Int(id),
            (&status).into(),
            JValue::Int(flags),
        ],
    )?
    .l()
    .map_err(err)?;
    let sender = call_obj(
        env,
        &pending,
        "getIntentSender",
        "()Landroid/content/IntentSender;",
        &[],
    )?;
    call(
        env,
        session,
        "commit",
        "(Landroid/content/IntentSender;)V",
        &[(&sender).into()],
    )
    .map(drop)
}

/// Android's answer: usually a request to show the confirmation dialog.
pub fn on_status(env: &mut JNIEnv, intent: &JObject) -> Result<()> {
    let key = jstr(env, "android.content.pm.extra.SESSION_ID")?;
    let session = call(
        env,
        intent,
        "getIntExtra",
        "(Ljava/lang/String;I)I",
        &[(&key).into(), JValue::Int(-1)],
    )?
    .i()
    .map_err(err)?;
    if !trust::expected_answer(*lock(&RUNNING), session) {
        return Err(Error::Invalid(format!(
            "unexpected answer of the installer for session {session}"
        )));
    }
    let key = jstr(env, "android.content.pm.extra.STATUS")?;
    let status = call(
        env,
        intent,
        "getIntExtra",
        "(Ljava/lang/String;I)I",
        &[(&key).into(), JValue::Int(1)],
    )?
    .i()
    .map_err(err)?;
    match status {
        // STATUS_PENDING_USER_ACTION
        -1 => {
            let key = jstr(env, "android.intent.extra.INTENT")?;
            let confirm = call_obj(
                env,
                intent,
                "getParcelableExtra",
                "(Ljava/lang/String;)Landroid/os/Parcelable;",
                &[(&key).into()],
            )?;
            if confirm.is_null() {
                Err(Error::other("Android sent no confirmation screen"))
            } else {
                start(env, &confirm)
            }
        }
        // STATUS_SUCCESS: we are about to be replaced. STATUS_FAILURE_ABORTED: the user said no.
        0 | 3 => Ok(()),
        _ => {
            let key = jstr(env, "android.content.pm.extra.STATUS_MESSAGE")?;
            let text = call_obj(
                env,
                intent,
                "getStringExtra",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[(&key).into()],
            )?;
            let text = string(env, &text).unwrap_or_else(|| format!("status {status}"));
            if let Some(engine) = crate::entry::engine() {
                engine.notify(Tone::Error, format!("The update was not installed: {text}"));
            }
            Ok(())
        }
    }
}
