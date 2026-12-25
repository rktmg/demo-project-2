// SPDX-License-Identifier: GPL-3.0-only
//! [`Platform`] on a real phone.
use crate::jvm::{
    self, call, call_bool, call_obj, context, err, jstr, logged, new, static_call, string, with,
    PACKAGE,
};
use crate::{audio, desktop, entry, installer};
use droiddesk_core::{AppPaths, Error, IoContext, Result, APP_ID};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_runtime::audio::{Microphone, Speaker};
use droiddesk_runtime::platform::ReadSeek;
use droiddesk_runtime::{DeviceInfo, Platform};
use jni::objects::{JByteArray, JObject, JValue};
use jni::JNIEnv;
use std::io::Read;
use std::path::Path;
use std::process::Command;

const NEW_TASK: i32 = 0x1000_0000;
const HOME_SETTINGS: &str = "android.settings.HOME_SETTINGS";

pub struct AndroidPlatform {
    paths: AppPaths,
    apk: String,
    version: String,
}

fn path_of(env: &mut JNIEnv, file: &JObject) -> Result<String> {
    let s = call_obj(env, file, "getAbsolutePath", "()Ljava/lang/String;", &[])?;
    string(env, &s).ok_or_else(|| Error::other("null path"))
}

fn field(env: &mut JNIEnv, obj: &JObject, name: &str) -> Option<String> {
    let v = env.get_field(obj, name, "Ljava/lang/String;");
    let v = jvm::check(env, v).ok()?.l().ok()?;
    string(env, &v)
}

pub fn package_manager<'l>(env: &mut JNIEnv<'l>) -> Result<JObject<'l>> {
    call_obj(
        env,
        context(),
        "getPackageManager",
        "()Landroid/content/pm/PackageManager;",
        &[],
    )
}

pub fn intent<'l>(env: &mut JNIEnv<'l>, action: &str) -> Result<JObject<'l>> {
    let action = jstr(env, action)?;
    new(
        env,
        "android/content/Intent",
        "(Ljava/lang/String;)V",
        &[(&action).into()],
    )
}

/// Intent for one of our own components.
pub fn own_intent<'l>(env: &mut JNIEnv<'l>, class: &str) -> Result<JObject<'l>> {
    let target = jvm::class(&format!("{PACKAGE}/{class}"))?;
    new(
        env,
        "android/content/Intent",
        "(Landroid/content/Context;Ljava/lang/Class;)V",
        &[context().into(), (&**target).into()],
    )
}

pub fn start(env: &mut JNIEnv, intent: &JObject) -> Result<()> {
    call_obj(
        env,
        intent,
        "addFlags",
        "(I)Landroid/content/Intent;",
        &[JValue::Int(NEW_TASK)],
    )?;
    call(
        env,
        context(),
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[intent.into()],
    )
    .map(drop)
}

fn uri<'l>(env: &mut JNIEnv<'l>, text: &str) -> Result<JObject<'l>> {
    let text = jstr(env, text)?;
    static_call(
        env,
        "android/net/Uri",
        "parse",
        "(Ljava/lang/String;)Landroid/net/Uri;",
        &[(&text).into()],
    )?
    .l()
    .map_err(err)
}

fn open_with_uri(action: &str, data: &str) -> Result<()> {
    with(|env| {
        let i = intent(env, action)?;
        let u = uri(env, data)?;
        call_obj(
            env,
            &i,
            "setData",
            "(Landroid/net/Uri;)Landroid/content/Intent;",
            &[(&u).into()],
        )?;
        start(env, &i)
    })
}

fn open_action(action: &str) -> Result<()> {
    with(|env| {
        let i = intent(env, action)?;
        start(env, &i)
    })
}

fn getprop(name: &str) -> String {
    Command::new("/system/bin/getprop")
        .arg(name)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

impl AndroidPlatform {
    pub fn new(env: &mut JNIEnv) -> Result<Self> {
        let files = call_obj(env, context(), "getFilesDir", "()Ljava/io/File;", &[])?;
        let cache = call_obj(env, context(), "getCacheDir", "()Ljava/io/File;", &[])?;
        let info = call_obj(
            env,
            context(),
            "getApplicationInfo",
            "()Landroid/content/pm/ApplicationInfo;",
            &[],
        )?;
        let native = field(env, &info, "nativeLibraryDir")
            .ok_or_else(|| Error::other("no native library directory"))?;
        let apk = field(env, &info, "sourceDir").ok_or_else(|| Error::other("no APK path"))?;
        let paths = AppPaths::new(path_of(env, &files)?, path_of(env, &cache)?, native);
        let pm = package_manager(env)?;
        let name = jstr(env, APP_ID)?;
        let package = call_obj(
            env,
            &pm,
            "getPackageInfo",
            "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;",
            &[(&name).into(), JValue::Int(0)],
        )?;
        let version = field(env, &package, "versionName").unwrap_or_default();
        Ok(Self {
            paths,
            apk,
            version,
        })
    }

    fn query_apps() -> Result<Vec<AndroidApp>> {
        with(|env| {
            let pm = package_manager(env)?;
            let main = intent(env, "android.intent.action.MAIN")?;
            let category = jstr(env, "android.intent.category.LAUNCHER")?;
            call_obj(
                env,
                &main,
                "addCategory",
                "(Ljava/lang/String;)Landroid/content/Intent;",
                &[(&category).into()],
            )?;
            const MATCH_ALL: i32 = 0x20000;
            let list = call_obj(
                env,
                &pm,
                "queryIntentActivities",
                "(Landroid/content/Intent;I)Ljava/util/List;",
                &[(&main).into(), JValue::Int(MATCH_ALL)],
            )?;
            let count = jvm::call_int(env, &list, "size", &[]);
            let mut apps: Vec<AndroidApp> = vec![];
            for i in 0..count {
                // Hundreds of entries would overflow the local reference table.
                let app = env.with_local_frame(
                    16,
                    |env| -> std::result::Result<Option<AndroidApp>, jni::errors::Error> {
                        let read = |env: &mut JNIEnv| -> Result<Option<AndroidApp>> {
                            let entry = call_obj(
                                env,
                                &list,
                                "get",
                                "(I)Ljava/lang/Object;",
                                &[JValue::Int(i)],
                            )?;
                            let activity = env.get_field(
                                &entry,
                                "activityInfo",
                                "Landroid/content/pm/ActivityInfo;",
                            );
                            let activity = jvm::check(env, activity)?.l().map_err(err)?;
                            let Some(package) = field(env, &activity, "packageName") else {
                                return Ok(None);
                            };
                            let label = call_obj(
                                env,
                                &entry,
                                "loadLabel",
                                "(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;",
                                &[(&pm).into()],
                            )?;
                            let label =
                                call_obj(env, &label, "toString", "()Ljava/lang/String;", &[])?;
                            let label = string(env, &label).unwrap_or_else(|| package.clone());
                            Ok(Some(AndroidApp { package, label }))
                        };
                        Ok(read(env).unwrap_or_default())
                    },
                );
                if let Ok(Some(app)) = app {
                    if app.package != APP_ID && !apps.iter().any(|a| a.package == app.package) {
                        apps.push(app);
                    }
                }
            }
            apps.sort_by_key(|a| a.label.to_lowercase());
            Ok(apps)
        })
    }

    fn render_icon(package: &str) -> Result<Vec<u8>> {
        const SIZE: i32 = 192;
        with(|env| {
            let pm = package_manager(env)?;
            let name = jstr(env, package)?;
            let icon = call_obj(
                env,
                &pm,
                "getApplicationIcon",
                "(Ljava/lang/String;)Landroid/graphics/drawable/Drawable;",
                &[(&name).into()],
            )?;
            let config = env.get_static_field(
                "android/graphics/Bitmap$Config",
                "ARGB_8888",
                "Landroid/graphics/Bitmap$Config;",
            );
            let config = jvm::check(env, config)?.l().map_err(err)?;
            let bitmap = static_call(
                env,
                "android/graphics/Bitmap",
                "createBitmap",
                "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;",
                &[JValue::Int(SIZE), JValue::Int(SIZE), (&config).into()],
            )?
            .l()
            .map_err(err)?;
            let canvas = new(
                env,
                "android/graphics/Canvas",
                "(Landroid/graphics/Bitmap;)V",
                &[(&bitmap).into()],
            )?;
            call(
                env,
                &icon,
                "setBounds",
                "(IIII)V",
                &[
                    JValue::Int(0),
                    JValue::Int(0),
                    JValue::Int(SIZE),
                    JValue::Int(SIZE),
                ],
            )?;
            call(
                env,
                &icon,
                "draw",
                "(Landroid/graphics/Canvas;)V",
                &[(&canvas).into()],
            )?;
            let png = env.get_static_field(
                "android/graphics/Bitmap$CompressFormat",
                "PNG",
                "Landroid/graphics/Bitmap$CompressFormat;",
            );
            let png = jvm::check(env, png)?.l().map_err(err)?;
            let out = new(env, "java/io/ByteArrayOutputStream", "()V", &[])?;
            let ok = call_bool(
                env,
                &bitmap,
                "compress",
                "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z",
                &[(&png).into(), JValue::Int(100), (&out).into()],
            )?;
            call(env, &bitmap, "recycle", "()V", &[])?;
            if !ok {
                return Err(Error::other("icon could not be encoded"));
            }
            let bytes: JByteArray = call_obj(env, &out, "toByteArray", "()[B", &[])?.into();
            env.convert_byte_array(bytes).map_err(err)
        })
    }
}

impl Platform for AndroidPlatform {
    fn paths(&self) -> AppPaths {
        self.paths.clone()
    }

    /// Reads from our own APK. The bootstrap is stored uncompressed there, but it is itself a
    /// zip that needs seeking, so it is copied to a temporary file first.
    fn asset(&self, name: &str) -> Result<Box<dyn ReadSeek>> {
        let zip_err =
            |e: zip::result::ZipError| Error::other(format!("read {name} from the app: {e}"));
        let apk = std::fs::File::open(&self.apk).context("open the app package")?;
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(apk)).map_err(zip_err)?;
        let mut entry = zip.by_name(&format!("assets/{name}")).map_err(zip_err)?;
        if entry.size() < 4 << 20 {
            let mut data = vec![];
            entry.read_to_end(&mut data).context("read asset")?;
            return Ok(Box::new(std::io::Cursor::new(data)));
        }
        let path = self.paths.cache.join(format!("asset-{name}"));
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&path)
            .context("create temporary asset")?;
        // The open descriptor keeps the data; the name is gone even if we crash.
        let _ = std::fs::remove_file(&path);
        std::io::copy(&mut entry, &mut file).context("copy asset")?;
        std::io::Seek::rewind(&mut file).context("rewind asset")?;
        Ok(Box::new(file))
    }

    fn version(&self) -> String {
        self.version.clone()
    }

    fn dns_servers(&self) -> Vec<String> {
        let ask = with(|env| {
            let manager = jvm::system_service(env, "connectivity")?;
            let network = call_obj(
                env,
                &manager,
                "getActiveNetwork",
                "()Landroid/net/Network;",
                &[],
            )?;
            if network.is_null() {
                return Ok(vec![]);
            }
            let properties = call_obj(
                env,
                &manager,
                "getLinkProperties",
                "(Landroid/net/Network;)Landroid/net/LinkProperties;",
                &[(&network).into()],
            )?;
            if properties.is_null() {
                return Ok(vec![]);
            }
            let list = call_obj(env, &properties, "getDnsServers", "()Ljava/util/List;", &[])?;
            let mut servers = vec![];
            for i in 0..jvm::call_int(env, &list, "size", &[]).min(4) {
                let server = call_obj(
                    env,
                    &list,
                    "get",
                    "(I)Ljava/lang/Object;",
                    &[JValue::Int(i)],
                )?;
                let text = call_obj(env, &server, "getHostAddress", "()Ljava/lang/String;", &[])?;
                servers.extend(string(env, &text));
            }
            Ok(servers)
        });
        logged("name servers", ask).unwrap_or_default()
    }

    fn time_zone(&self) -> Option<String> {
        let zone = getprop("persist.sys.timezone");
        // "Asia/Kathmandu", "Etc/GMT+3"
        let good = |c: char| c.is_ascii_alphanumeric() || "/_+-".contains(c);
        (!zone.is_empty() && zone.len() < 64 && zone.chars().all(good)).then_some(zone)
    }

    fn device(&self) -> DeviceInfo {
        let ram_kb = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|t| {
                t.lines().find_map(|l| {
                    l.strip_prefix("MemTotal:")?
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()
                })
            })
            .unwrap_or(0);
        let (brand, model) = (
            getprop("ro.product.manufacturer"),
            getprop("ro.product.model"),
        );
        DeviceInfo {
            model: if model.to_lowercase().starts_with(&brand.to_lowercase()) {
                model
            } else {
                format!("{brand} {model}")
            },
            android: getprop("ro.build.version.release"),
            abi: getprop("ro.product.cpu.abi"),
            gpu: getprop("ro.hardware.egl"),
            ram_mb: ram_kb / 1024,
        }
    }

    fn android_apps(&self) -> Vec<AndroidApp> {
        logged("list apps", Self::query_apps()).unwrap_or_default()
    }

    fn app_icon_png(&self, package: &str) -> Option<Vec<u8>> {
        logged("app icon", Self::render_icon(package))
    }

    fn launch_app(&self, package: &str) -> Result<()> {
        with(|env| {
            let pm = package_manager(env)?;
            let name = jstr(env, package)?;
            let i = call_obj(
                env,
                &pm,
                "getLaunchIntentForPackage",
                "(Ljava/lang/String;)Landroid/content/Intent;",
                &[(&name).into()],
            )?;
            if i.is_null() {
                return Err(Error::other(format!("{package} cannot be opened")));
            }
            start(env, &i)
        })
    }

    fn open_setting(&self, id: &str) {
        let action = match id {
            "wifi" => "android.settings.WIFI_SETTINGS",
            "bluetooth" => "android.settings.BLUETOOTH_SETTINGS",
            "display" => "android.settings.DISPLAY_SETTINGS",
            "sound" => "android.settings.SOUND_SETTINGS",
            "hotspot" => "android.settings.TETHER_SETTINGS",
            "battery" => "android.settings.BATTERY_SAVER_SETTINGS",
            _ => "android.settings.SETTINGS",
        };
        if logged(action, open_action(action)).is_none() {
            logged("settings", open_action("android.settings.SETTINGS"));
        }
    }

    fn open_url(&self, url: &str) {
        logged(
            "open link",
            open_with_uri("android.intent.action.VIEW", url),
        );
    }

    fn keep_alive(&self, on: bool) {
        // Plain startService: it is only called while we are in the foreground, and unlike
        // startForegroundService it does not crash the app if the work ends within milliseconds.
        logged(
            "keep-alive service",
            with(|env| {
                let i = own_intent(env, "DroidDeskService")?;
                if on {
                    call(
                        env,
                        context(),
                        "startService",
                        "(Landroid/content/Intent;)Landroid/content/ComponentName;",
                        &[(&i).into()],
                    )
                    .map(drop)
                } else {
                    call(
                        env,
                        context(),
                        "stopService",
                        "(Landroid/content/Intent;)Z",
                        &[(&i).into()],
                    )
                    .map(drop)
                }
            }),
        );
    }

    fn show_desktop(&self) {
        logged(
            "open desktop",
            with(|env| {
                let i = own_intent(env, "DesktopActivity")?;
                start(env, &i)
            }),
        );
    }

    fn close_desktop(&self) {
        desktop::finish();
    }

    fn stop_x_server(&self) {
        logged(
            "stop X server",
            with(|env| {
                let i = own_intent(env, "X11ServerService")?;
                call(
                    env,
                    context(),
                    "stopService",
                    "(Landroid/content/Intent;)Z",
                    &[(&i).into()],
                )
                .map(drop)
            }),
        );
    }

    fn verify_update(&self, apk: &Path) -> Result<()> {
        installer::verify(apk)
    }

    fn install_update(&self, apk: &Path) -> Result<()> {
        let allowed = with(|env| {
            let pm = package_manager(env)?;
            call_bool(env, &pm, "canRequestPackageInstalls", "()Z", &[])
        })?;
        if !allowed {
            open_with_uri(
                "android.settings.MANAGE_UNKNOWN_APP_SOURCES",
                &format!("package:{APP_ID}"),
            )?;
            return Err(Error::NotReady(
                "Allow DroidDesk to install apps, then come back and try again.".into(),
            ));
        }
        installer::install(apk)
    }

    fn battery_unrestricted(&self) -> bool {
        with(|env| {
            let power = jvm::system_service(env, "power")?;
            let name = jstr(env, APP_ID)?;
            call_bool(
                env,
                &power,
                "isIgnoringBatteryOptimizations",
                "(Ljava/lang/String;)Z",
                &[(&name).into()],
            )
        })
        .unwrap_or(true)
    }

    fn speaker(&self) -> Result<Box<dyn Speaker>> {
        audio::speaker()
    }

    fn microphone(&self) -> Result<Box<dyn Microphone>> {
        audio::microphone()
    }

    fn request_microphone(&self) {
        let ask = with(|env| {
            let name = jstr(env, "android.permission.RECORD_AUDIO")?;
            let list = env.new_object_array(1, "java/lang/String", &name);
            let list = jvm::check(env, list)?;
            entry::with_main_activity(|activity| {
                call(
                    env,
                    activity,
                    "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &[(&list).into(), JValue::Int(2)],
                )
                .map(drop)
            })
        });
        logged("microphone permission", ask);
    }

    fn request_battery_exemption(&self) {
        let (action, data) = if self.battery_unrestricted() {
            (
                "android.settings.APPLICATION_DETAILS_SETTINGS",
                format!("package:{APP_ID}"),
            )
        } else {
            (
                "android.settings.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS",
                format!("package:{APP_ID}"),
            )
        };
        logged("battery settings", open_with_uri(action, &data));
    }

    fn is_home_app(&self) -> bool {
        with(|env| {
            let pm = package_manager(env)?;
            let i = intent(env, "android.intent.action.MAIN")?;
            let category = jstr(env, "android.intent.category.HOME")?;
            call_obj(
                env,
                &i,
                "addCategory",
                "(Ljava/lang/String;)Landroid/content/Intent;",
                &[(&category).into()],
            )?;
            const MATCH_DEFAULT_ONLY: i32 = 0x10000;
            let found = call_obj(
                env,
                &pm,
                "resolveActivity",
                "(Landroid/content/Intent;I)Landroid/content/pm/ResolveInfo;",
                &[(&i).into(), JValue::Int(MATCH_DEFAULT_ONLY)],
            )?;
            if found.is_null() {
                return Ok(false);
            }
            let activity =
                env.get_field(&found, "activityInfo", "Landroid/content/pm/ActivityInfo;");
            let activity = jvm::check(env, activity)?.l().map_err(err)?;
            Ok(field(env, &activity, "packageName").as_deref() == Some(APP_ID))
        })
        .unwrap_or(false)
    }

    fn request_home_role(&self) {
        let asked = jvm::sdk() >= 29
            && logged(
                "home role",
                with(|env| {
                    let roles = jvm::system_service(env, "role")?;
                    let role = jstr(env, "android.app.role.HOME")?;
                    let i = call_obj(
                        env,
                        &roles,
                        "createRequestRoleIntent",
                        "(Ljava/lang/String;)Landroid/content/Intent;",
                        &[(&role).into()],
                    )?;
                    // The system only accepts the request from an activity that waits for a result.
                    entry::with_main_activity(|activity| {
                        call(
                            env,
                            activity,
                            "startActivityForResult",
                            "(Landroid/content/Intent;I)V",
                            &[(&i).into(), JValue::Int(1)],
                        )
                        .map(drop)
                    })
                }),
            )
            .is_some();
        if !asked {
            logged("home settings", open_action(HOME_SETTINGS));
        }
    }

    fn choose_other_home(&self) {
        logged("home settings", open_action(HOME_SETTINGS));
    }

    fn repaint(&self) {
        entry::repaint();
        desktop::repaint();
    }
}
