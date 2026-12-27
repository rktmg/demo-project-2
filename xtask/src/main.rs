// SPDX-License-Identifier: GPL-3.0-only
//! `cargo xtask <command>`. Replaces Gradle, aapt, d8, zipalign and apksigner for this project.
mod api;
mod apk;
mod dex;
mod licenses;
mod proot;
mod res;
mod sources;

use apk::{Entry, Signer};
use res::{el, text, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const PACKAGE: &str = "com.orailnoor.droiddesk";
const MIN_SDK: u32 = 28;
/// Later targets may not run programs from the app's data directory (W^X), which is where
/// Linux lives. The previous release used 28 for the same reason, as does Termux.
const TARGET_SDK: u32 = 28;
const ANDROID: &str = "aarch64-linux-android";
const GLIBC: &str = "aarch64-unknown-linux-gnu";

const HELP: &str = "\
cargo xtask apk [--out FILE] [--key KEY.pem --cert CERT.pem]
    Builds everything and writes a signed APK (default: target/droiddesk.apk).
    Without a key, a development key is created in target/dev-key.
cargo xtask shims      Builds only the program that runs inside Ubuntu.
cargo xtask host-tools Builds PRoot and the program inside Ubuntu for this computer
    (target/host-tools), which the tests with a real Ubuntu use.
cargo xtask licenses   Updates LICENSES/RUST-CRATES.txt after a change of dependencies.
cargo xtask sources OUT.tar.xz [FOLDER]   Collects the source of everything in the APK that is not
    in this repository, for publishing beside a release. Takes files from FOLDER if they are there.
cargo xtask api android.jar   Checks every Android name we use against a version of Android
    (platforms/android-28/android.jar from the Android SDK).
cargo xtask dex FILE   Writes only the glue classes, for inspection.
cargo xtask manifest FILE   Writes only the binary manifest.

Environment:
    ANDROID_NDK_HOME     NDK r27 or later (compiler and linker for Android).
    DROIDDESK_BUILD_STD  Set to 1 to compile Rust's standard library from source instead of
                         using `rustup target add aarch64-linux-android`.
See docs/BUILDING.md.";

type Res<T> = Result<T, String>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .to_owned()
}

fn read(path: &Path) -> Res<Vec<u8>> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, data: &[u8]) -> Res<()> {
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(path, data).map_err(|e| format!("{}: {e}", path.display()))
}

fn run(c: &mut Command) -> Res<()> {
    eprintln!("$ {c:?}");
    match c.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{:?} failed: {s}", c.get_program())),
        Err(e) => Err(format!("{:?}: {e}", c.get_program())),
    }
}

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// The folder that holds the Rust libraries: cargo's own, or the one of the source archive.
fn crates_folder() -> Res<PathBuf> {
    let out = cargo()
        .current_dir(root())
        .args(["metadata", "--format-version", "1", "--locked"])
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let all: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("{e}\n{}", String::from_utf8_lossy(&out.stderr)))?;
    let library = all["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| !p["source"].is_null())
        .and_then(|p| p["manifest_path"].as_str());
    library
        .and_then(|manifest| Path::new(manifest).ancestors().nth(2))
        .map(Path::to_path_buf)
        .ok_or_else(|| "cargo metadata names no library".into())
}

/// Shared by all release builds: no build paths in the output, so that two machines agree.
fn remap() -> Res<Vec<String>> {
    let home = std::env::var("CARGO_HOME")
        .unwrap_or_else(|_| format!("{}/.cargo", std::env::var("HOME").unwrap_or_default()));
    let mut out = vec![
        format!("--remap-path-prefix={}=/src", root().display()),
        format!("--remap-path-prefix={home}=/cargo"),
        // The last one that fits counts.
        format!("--remap-path-prefix={}=/crates", crates_folder()?.display()),
    ];
    let sysroot = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--print", "sysroot"])
        .output();
    if let Ok(o) = sysroot {
        out.push(format!(
            "--remap-path-prefix={}=/rust",
            String::from_utf8_lossy(&o.stdout).trim()
        ));
    }
    Ok(out)
}

/// Points cargo and the `cc` crate at the NDK unless the caller configured them already.
fn android_tools(c: &mut Command) -> Res<()> {
    const LINKER: &str = "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER";
    if std::env::var_os(LINKER).is_some() {
        return Ok(());
    }
    let ndk = std::env::var("ANDROID_NDK_HOME")
        .map_err(|_| "set ANDROID_NDK_HOME to an NDK r27 or later")?;
    let host = match std::env::consts::OS {
        "macos" => "darwin-x86_64",
        "windows" => "windows-x86_64",
        _ => "linux-x86_64",
    };
    let bin = Path::new(&ndk)
        .join("toolchains/llvm/prebuilt")
        .join(host)
        .join("bin");
    let clang = bin.join(format!("aarch64-linux-android{MIN_SDK}-clang"));
    if !clang.exists() {
        return Err(format!("{} does not exist", clang.display()));
    }
    c.env(LINKER, &clang)
        .env("CC_aarch64_linux_android", &clang)
        .env("AR_aarch64_linux_android", bin.join("llvm-ar"));
    c.env("ANDROID_NDK", &ndk);
    Ok(())
}

/// The C compiler for Android, as set up by [`android_tools`] or the caller.
fn android_cc() -> Res<PathBuf> {
    let name = "CC_aarch64_linux_android";
    let mut c = Command::new("unused");
    android_tools(&mut c)?;
    let own = c.get_envs().find(|(k, _)| *k == name).and_then(|(_, v)| v);
    own.map(PathBuf::from)
        .or_else(|| std::env::var_os(name).map(PathBuf::from))
        .ok_or(format!("set {name} to the C compiler for Android"))
}

fn build_proot(target: &Path) -> Res<proot::Built> {
    let compiler = proot::Compiler {
        command: android_cc()?,
        link: [
            "-Wl,-z,max-page-size=16384",
            "-nodefaultlibs",
            "-lc",
            "-ldl",
        ]
        .map(String::from)
        .to_vec(),
    };
    proot::build(&compiler, &root(), &target.join("proot"))
}

/// The files that the app has in its `nativeLibraryDir`, for tests on a computer.
fn build_host_tools(target: &Path) -> Res<()> {
    let compiler = proot::Compiler {
        command: std::env::var_os("CC").map_or("cc".into(), PathBuf::from),
        link: vec![],
    };
    let built = proot::build(&compiler, &root(), &target.join("proot-host"))?;
    let triple = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    build_shims(target, &triple)?;
    let client = target
        .join("shims")
        .join(triple)
        .join("release/droiddesk-launch");
    for (name, from) in [
        ("libproot.so", built.proot),
        ("libproot-loader.so", built.loader),
        ("libdroiddesk_launch.so", client),
    ] {
        let to = target.join("host-tools").join(name);
        write(&to, &read(&from)?)?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn build_android(target: &Path, packages: &[&str]) -> Res<()> {
    let mut c = cargo();
    c.current_dir(root())
        .args(["build", "--release", "--locked", "--target", ANDROID]);
    for p in packages {
        c.args(["-p", p]);
    }
    if std::env::var("DROIDDESK_BUILD_STD").is_ok_and(|v| v == "1") {
        c.arg("-Zbuild-std=std,panic_unwind")
            .env("RUSTC_BOOTSTRAP", "1");
    }
    let mut flags = remap()?;
    // Devices with 16 KB memory pages, Android 15 and later.
    flags.push("-Clink-arg=-Wl,-z,max-page-size=16384".into());
    c.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .env("CARGO_TARGET_DIR", target);
    android_tools(&mut c)?;
    run(&mut c)
}

/// The program inside Ubuntu. It brings its own memory functions, so `core` is compiled along;
/// that needs the `rust-src` component and, on stable Rust, `RUSTC_BOOTSTRAP`.
fn build_shims(target: &Path, triple: &str) -> Res<()> {
    let mut c = cargo();
    c.current_dir(root().join("crates/shim-launch"))
        .args(["build", "--release", "--target", triple])
        .args([
            "-Zbuild-std=core,compiler_builtins",
            "-Zbuild-std-features=compiler-builtins-mem",
        ])
        .env("RUSTC_BOOTSTRAP", "1");
    let mut flags = remap()?;
    // LLD from the Rust toolchain: no cross-compiler needed.
    flags.extend(
        [
            "-Clinker=rust-lld",
            "-Clinker-flavor=gnu-lld",
            "-Zunstable-options",
            "-Cpanic=abort",
            "-Crelocation-model=static",
            "-Clink-arg=-static",
        ]
        .map(String::from),
    );
    c.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .env("CARGO_TARGET_DIR", target.join("shims"));
    run(&mut c)
}

fn component(
    kind: &'static str,
    class: &str,
    mut attributes: Vec<(&'static str, Value)>,
    filters: Vec<res::Element>,
) -> res::Element {
    attributes.push(("name", text(&format!("{PACKAGE}.{class}"))));
    el(kind, attributes, filters)
}

fn version() -> (u32, &'static str) {
    let name = env!("CARGO_PKG_VERSION");
    let n: Vec<u32> = name
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    // 2.1.3 becomes 20103. The last Flutter release had code 6.
    (n[0] * 10_000 + n[1] * 100 + n[2], name)
}

fn manifest() -> Vec<u8> {
    res::manifest(&manifest_tree())
}

fn manifest_tree() -> res::Element {
    let (code, name) = version();
    let permission = |p: &str| {
        el(
            "uses-permission",
            vec![("name", text(&format!("android.permission.{p}")))],
            vec![],
        )
    };
    // Handled by the activities themselves: rotation, resizing, keyboards, dark mode, density.
    let config = 0x0004
        | 0x0010
        | 0x0020
        | 0x0080
        | 0x0100
        | 0x0200
        | 0x0400
        | 0x0800
        | 0x1000
        | 0x2000
        | 0x4000_0000;
    const MATERIAL_NO_ACTION_BAR: u32 = 0x0103_022e;
    const SINGLE_TOP: u32 = 1;
    const SINGLE_TASK: u32 = 2;
    const ADJUST_RESIZE: u32 = 0x10;
    let action = |a: &str| el("action", vec![("name", text(a))], vec![]);
    let category = |c: &str| {
        el(
            "category",
            vec![("name", text(&format!("android.intent.category.{c}")))],
            vec![],
        )
    };
    let main = || action("android.intent.action.MAIN");

    let activities = vec![
        component(
            "activity",
            "MainActivity",
            vec![
                ("exported", Value::Bool(true)),
                ("launchMode", Value::Int(SINGLE_TOP)),
                ("theme", Value::Reference(MATERIAL_NO_ACTION_BAR)),
                ("configChanges", Value::Flags(config)),
                ("windowSoftInputMode", Value::Flags(ADJUST_RESIZE)),
            ],
            vec![
                el(
                    "intent-filter",
                    vec![],
                    vec![main(), category("LAUNCHER"), category("DEFAULT")],
                ),
                el(
                    "intent-filter",
                    vec![],
                    vec![main(), category("HOME"), category("DEFAULT")],
                ),
            ],
        ),
        component(
            "activity",
            "DesktopActivity",
            vec![
                ("exported", Value::Bool(false)),
                ("launchMode", Value::Int(SINGLE_TASK)),
                // A task of its own, so that opening the app does not close the desktop.
                ("taskAffinity", text(&format!("{PACKAGE}.desktop"))),
                ("theme", Value::Reference(MATERIAL_NO_ACTION_BAR)),
                ("configChanges", Value::Flags(config)),
                ("windowSoftInputMode", Value::Flags(ADJUST_RESIZE)),
            ],
            vec![],
        ),
        // The X server is never stopped cleanly by its own code; ending its process is.
        component(
            "service",
            "X11ServerService",
            vec![("exported", Value::Bool(false)), ("process", text(":x11"))],
            vec![],
        ),
        component(
            "service",
            "DroidDeskService",
            vec![("exported", Value::Bool(false))],
            vec![],
        ),
    ];
    let mut children = vec![el(
        "uses-sdk",
        vec![
            ("minSdkVersion", Value::Int(MIN_SDK)),
            ("targetSdkVersion", Value::Int(TARGET_SDK)),
        ],
        vec![],
    )];
    children.extend(
        [
            "INTERNET",
            "ACCESS_NETWORK_STATE",
            "FOREGROUND_SERVICE",
            "WAKE_LOCK",
            "POST_NOTIFICATIONS",
            "REQUEST_IGNORE_BATTERY_OPTIMIZATIONS",
            "REQUEST_INSTALL_PACKAGES",
            // Asked for only when the user turns the microphone on.
            "RECORD_AUDIO",
        ]
        .map(permission),
    );
    children.push(el(
        "uses-feature",
        vec![
            ("glEsVersion", Value::Flags(0x0002_0000)),
            ("required", Value::Bool(true)),
        ],
        vec![],
    ));
    children.push(el(
        "application",
        vec![
            ("label", text("DroidDesk")),
            ("icon", Value::Reference(res::ICON)),
            // The Linux home folder can hold keys and passwords, and is far too large.
            ("allowBackup", Value::Bool(false)),
            ("hardwareAccelerated", Value::Bool(true)),
            ("largeHeap", Value::Bool(true)),
            // PRoot must exist as a file to be started.
            ("extractNativeLibs", Value::Bool(true)),
        ],
        activities,
    ));
    let root = vec![
        ("package", text(PACKAGE)),
        ("versionCode", Value::Int(code)),
        ("versionName", text(name)),
    ];
    el("manifest", root, children)
}

fn signer(key: Option<PathBuf>, cert: Option<PathBuf>, target: &Path) -> Res<Signer> {
    let pem = |p: &Path| {
        read(p)
            .and_then(|b| String::from_utf8(b).map_err(|_| format!("{} is not text", p.display())))
    };
    let (key, cert) = match (key, cert) {
        (Some(k), Some(c)) => (k, c),
        (None, None) => {
            let (k, c) = (
                target.join("dev-key/key.pem"),
                target.join("dev-key/cert.pem"),
            );
            if !k.exists() {
                let (key, cert) = Signer::generate()?;
                write(&k, key.as_bytes())?;
                write(&c, cert.as_bytes())?;
            }
            eprintln!("signing with the development key {}", k.display());
            (k, c)
        }
        _ => return Err("--key and --cert belong together".into()),
    };
    Signer::from_pem(&pem(&key)?, &pem(&cert)?)
}

fn build_apk(out: &Path, signer: &Signer, target: &Path) -> Res<()> {
    build_shims(target, GLIBC)?;
    build_android(target, &["droiddesk-android"])?;
    let proot = build_proot(target)?;
    let root = root();
    let bin = target.join(ANDROID).join("release");
    let shims = target.join("shims").join(GLIBC).join("release");
    let mut files = vec![];
    let mut add = |name: &str, data: Vec<u8>, store: bool| {
        files.push(Entry {
            name: name.into(),
            data,
            store,
        })
    };
    add("AndroidManifest.xml", manifest(), false);
    add("classes.dex", dex::build(droiddesk_glue::CLASSES), false);
    // Android unpacks only lib*.so files, whatever they are.
    for (name, path) in [
        ("libdroiddesk.so", bin.join("libdroiddesk.so")),
        ("libdroiddesk_launch.so", shims.join("droiddesk-launch")),
        ("libproot.so", proot.proot),
        ("libproot-loader.so", proot.loader),
        ("libXlorie.so", root.join("vendor/arm64-v8a/libXlorie.so")),
        (
            "libdroiddesk_turnip.so",
            root.join("vendor/turnip/libvulkan_freedreno.so"),
        ),
    ] {
        add(&format!("lib/arm64-v8a/{name}"), read(&path)?, false);
    }
    let wallpaper = "sunset-wave-wallpaper.jpg";
    add(
        &format!("assets/{wallpaper}"),
        read(&root.join("assets").join(wallpaper))?,
        true,
    );
    add(
        res::ICON_PATH,
        read(&root.join("assets/launcher_icon.png"))?,
        true,
    );
    add("resources.arsc", res::table(PACKAGE), true);
    let data = apk::build(&files, signer);
    write(out, &data)?;
    eprintln!("{} ({:.1} MB)", out.display(), data.len() as f64 / 1e6);
    Ok(())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let target = root().join("target");
    let result = match command.as_str() {
        "apk" => (|| {
            let (mut out, mut key, mut cert) = (target.join("droiddesk.apk"), None, None);
            while let Some(flag) = args.next() {
                let value = PathBuf::from(args.next().ok_or(format!("{flag} needs a value"))?);
                match flag.as_str() {
                    "--out" => out = value,
                    "--key" => key = Some(value),
                    "--cert" => cert = Some(value),
                    _ => return Err(format!("unknown option {flag}")),
                }
            }
            build_apk(&out, &signer(key, cert, &target)?, &target)
        })(),
        "shims" => build_shims(&target, GLIBC),
        "host-tools" => build_host_tools(&target),
        "api" => match args.next() {
            Some(jar) => api::check(Path::new(&jar)),
            None => Err("api needs the path of an android.jar".into()),
        },
        "sources" => match args.next() {
            Some(out) => {
                sources::collect(&root().join(out), args.next().map(PathBuf::from).as_deref())
            }
            None => Err("sources needs the name of the archive to write".into()),
        },
        "licenses" => sources::rust_library()
            .and_then(|library| licenses::collect(&root(), &library, ANDROID))
            .and_then(|t| write(&root().join("LICENSES/RUST-CRATES.txt"), t.as_bytes())),
        "dex" | "manifest" => match args.next() {
            Some(file) => write(
                Path::new(&file),
                &if command == "dex" {
                    dex::build(droiddesk_glue::CLASSES)
                } else {
                    manifest()
                },
            ),
            None => Err("which file?".into()),
        },
        _ => {
            println!("{HELP}");
            return;
        }
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all<'a>(e: &'a res::Element, out: &mut Vec<&'a res::Element>) {
        out.push(e);
        e.children.iter().for_each(|c| all(c, out));
    }

    /// Installer answers and the Stop button go to components that no other app can reach.
    #[test]
    fn only_the_main_activity_is_open_to_other_apps() {
        let tree = manifest_tree();
        let mut elements = vec![];
        all(&tree, &mut elements);
        let attribute = |e: &res::Element, name: &str| {
            e.attributes
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| format!("{v:?}"))
        };
        let components: Vec<_> = elements
            .iter()
            .filter(|e| ["activity", "service", "receiver", "provider"].contains(&e.name))
            .collect();
        assert_eq!(components.len(), 4);
        for c in components {
            let main = attribute(c, "name").unwrap().contains("MainActivity");
            // Always written out: the default depends on the filters.
            assert_eq!(
                attribute(c, "exported"),
                Some(format!("{:?}", Value::Bool(main))),
                "{:?}",
                attribute(c, "name")
            );
            assert!(main || c.children.is_empty(), "a filter invites other apps");
        }
        let actions: Vec<_> = elements
            .iter()
            .filter(|e| e.name == "action")
            .map(|e| attribute(e, "name").unwrap())
            .collect();
        assert!(
            actions
                .iter()
                .all(|a| a.contains("android.intent.action.MAIN")),
            "{actions:?}"
        );
    }

    /// Every permission has a feature that uses it. The user's files on the phone are not among them.
    #[test]
    fn only_needed_permissions_are_declared() {
        let tree = manifest_tree();
        let mut elements = vec![];
        all(&tree, &mut elements);
        let permissions: Vec<_> = elements
            .iter()
            .filter(|e| e.name == "uses-permission")
            .map(|e| format!("{:?}", e.attributes))
            .collect();
        assert_eq!(permissions.len(), 8);
        assert!(
            !permissions.iter().any(|p| p.contains("STORAGE")),
            "{permissions:?}"
        );
    }
}
