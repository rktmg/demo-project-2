// SPDX-License-Identifier: GPL-3.0-only
//! Drives the engine through a complete non-root life cycle with the real Termux bootstrap:
//! its bash, apt and dpkg do the work. Runs as an ARM64 Android program, on a phone or in a
//! folder with Android's C library and QEMU (see `docs/TESTING.md`), and is skipped otherwise.
//!
//! The packages come from a small repository that this program builds and serves itself. They
//! are laid out like Termux's, but their programs are links to this program, which then acts as
//! a stand-in. What a real Xfce does on a phone is not shown by this test.
use droiddesk_core::{
    fsutil, AppPaths, DesktopEnv, Distro, Error, IoContext, Result, TERMUX_PREFIX,
};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_runtime::model::SessionState;
use droiddesk_runtime::platform::ReadSeek;
use droiddesk_runtime::{http::Http, DeviceInfo, Engine, Model, Platform};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let name = Path::new(&args[0])
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if !name.starts_with("native_e2e") {
        return stub::run(&name, &args[1..]);
    }
    let Some(base) = std::env::var_os("DROIDDESK_NATIVE_E2E") else {
        println!("skipped: needs an ARM64 Android environment, see docs/TESTING.md");
        return;
    };
    assert_ne!(
        droiddesk_security::own_uid(),
        0,
        "the app never runs as root; neither should this test"
    );
    life_cycle(Path::new(&base));
    println!("ok");
}

// ── The phone ──

struct Phone {
    base: PathBuf,
    port: u16,
}

impl Platform for Phone {
    fn paths(&self) -> AppPaths {
        AppPaths::new(
            self.base.join("files"),
            self.base.join("cache"),
            self.base.join("lib"),
        )
    }
    fn dev(&self) -> PathBuf {
        "/nonexistent".into()
    }
    /// The bootstrap as shipped, except for the address it downloads from.
    fn asset(&self, name: &str) -> Result<Box<dyn ReadSeek>> {
        let file = self.base.join("assets").join(name);
        let data = std::fs::File::open(&file).context(format!("open {}", file.display()))?;
        if name != "bootstrap-aarch64.zip" {
            return Ok(Box::new(data));
        }
        let bad = |e: zip::result::ZipError| Error::other(e.to_string());
        let mut old = zip::ZipArchive::new(data).map_err(bad)?;
        let mut new = zip::ZipWriter::new(Cursor::new(vec![]));
        for i in 0..old.len() {
            let entry = old.by_index_raw(i).map_err(bad)?;
            if entry.name().map_err(bad)? == "etc/apt/sources.list" {
                new.start_file(
                    "etc/apt/sources.list",
                    zip::write::SimpleFileOptions::default(),
                )
                .map_err(bad)?;
                new.write_all(repo::source(self.port).as_bytes())
                    .context("write sources.list")?;
            } else {
                new.raw_copy_file(entry).map_err(bad)?;
            }
        }
        Ok(Box::new(new.finish().map_err(bad)?))
    }
    fn version(&self) -> String {
        "99.0.0".into()
    }
    fn device(&self) -> DeviceInfo {
        DeviceInfo::default()
    }
    fn android_apps(&self) -> Vec<AndroidApp> {
        vec![AndroidApp {
            package: "com.android.chrome".into(),
            label: "Chrome".into(),
        }]
    }
    fn app_icon_png(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn launch_app(&self, _: &str) -> Result<()> {
        Ok(())
    }
    fn open_setting(&self, _: &str) {}
    fn open_url(&self, _: &str) {}
    fn keep_alive(&self, _: bool) {}
    fn show_desktop(&self) {}
    fn close_desktop(&self) {}
    fn stop_x_server(&self) {}
    fn verify_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("test"))
    }
    fn install_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("test"))
    }
    fn battery_unrestricted(&self) -> bool {
        true
    }
    fn request_battery_exemption(&self) {}
    fn is_home_app(&self) -> bool {
        false
    }
    fn request_home_role(&self) {}
    fn choose_other_home(&self) {}
    fn repaint(&self) {}
}

fn wait(engine: &Engine, what: &str, secs: u64, mut done: impl FnMut(&Model) -> bool) {
    let start = Instant::now();
    let mut shown = String::new();
    loop {
        {
            let m = engine.model();
            if done(&m) {
                println!("[{:>5.1}s] {what}", start.elapsed().as_secs_f32());
                return;
            }
            let status = m
                .setup
                .as_ref()
                .map(|t| t.status.clone())
                .or(m.package_task.as_ref().map(|p| p.task.status.clone()));
            if let Some(s) = status.filter(|s| *s != shown) {
                println!("[{:>5.1}s]   {s}", start.elapsed().as_secs_f32());
                shown = s;
            }
            if let Some(e) = &m.setup_error {
                panic!(
                    "{e}\n{}",
                    m.setup
                        .as_ref()
                        .map(|t| t.log.as_str().to_owned())
                        .unwrap_or_default()
                );
            }
            assert!(
                start.elapsed().as_secs() < secs,
                "timed out: {what}; notice {:?}",
                m.notice
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Installs `desktop`, which must not touch what is there already, and starts it.
fn session(engine: &Engine, paths: &AppPaths, desktop: DesktopEnv) {
    println!("== {desktop:?}");
    engine.start_setup(false, Distro::Ubuntu, desktop);
    wait(engine, "setup finished", 1800, |m| m.setup_done);
    engine.dismiss_setup();
    assert_eq!(engine.model().desktop, Some(desktop));
    fsutil::remove_any(&paths.tmp().join("stub-session")).unwrap();
    engine.start_session();
    wait(engine, "desktop running", 90, |m| {
        m.session != SessionState::Starting
    });
    let (session, notice) = {
        let m = engine.model();
        (m.session, m.notice.clone())
    };
    assert_eq!(session, SessionState::Running, "{notice:?}");
    let report = std::fs::read_to_string(paths.tmp().join("stub-session")).unwrap();
    assert_eq!(
        report,
        format!("bus=ok\ndisplay=ok\ndesktop={}\n", desktop.xdg_name())
    );
    let folder = std::fs::read_to_string(
        paths
            .home()
            .join(".local/share/applications/droiddesk-tools/droiddesk-folder-home.desktop"),
    )
    .unwrap();
    assert!(
        folder.contains(&format!("Exec={} ", desktop.file_manager())),
        "{folder}"
    );
}

fn life_cycle(base: &Path) {
    for d in ["files", "cache"] {
        fsutil::remove_any(&base.join(d)).unwrap();
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    let port = repo::serve();
    let phone = Arc::new(Phone {
        base: base.into(),
        port,
    });
    let paths = phone.paths();
    let engine = Engine::new(phone, Http::new());
    engine.update_settings(|s| s.root = droiddesk_config::RootPreference::Never);

    // In place of libXlorie, which needs a screen.
    std::fs::create_dir_all(paths.x11_socket_dir()).unwrap();
    let _display =
        std::os::unix::net::UnixListener::bind(paths.x11_socket_dir().join("X0")).unwrap();
    session(&engine, &paths, DesktopEnv::Xfce4);

    // Installation scripts ran with the relocated shell and wrote below our prefix.
    let prefix = paths.prefix();
    assert_eq!(
        std::fs::read_to_string(prefix.join("var/stub-postinst")).unwrap(),
        format!("{}\n", prefix.display())
    );
    // Configuration that names Termux's folder was rewritten.
    assert_eq!(
        std::fs::read_to_string(prefix.join("etc/stub.conf")).unwrap(),
        format!("dir={}/share\n", prefix.display())
    );

    engine.install_package("stub-extra");
    wait(&engine, "package installed", 300, |m| {
        m.package_task.is_none()
    });
    assert!(
        prefix.join("bin/stub-extra").exists(),
        "{:?}",
        engine.model().notice
    );
    engine.search_packages("stub");
    wait(&engine, "search", 120, |m| !m.store.searching);
    assert!(engine
        .model()
        .store
        .results
        .iter()
        .any(|p| p.name == "stub-extra" && p.installed));

    // What the desktop needs stays; everything else can be updated and removed.
    engine.remove_package("libstub");
    wait(&engine, "removal refused", 60, |m| m.package_task.is_none());
    let notice = engine
        .model()
        .notice
        .as_ref()
        .map(|n| n.text.clone())
        .unwrap_or_default();
    assert!(
        notice.contains("required by DroidDesk") && prefix.join("libexec/stub").exists(),
        "{notice}"
    );
    repo::publish_update();
    engine.check_upgrades(true);
    wait(&engine, "updates found", 60, |m| m.store.upgrades_checked);
    let pending: Vec<_> = engine
        .model()
        .store
        .upgrades
        .iter()
        .map(|u| format!("{} {}", u.name, u.available))
        .collect();
    assert_eq!(pending, ["stub-extra 10000"], "thunar is held");
    engine.upgrade_all();
    wait(&engine, "updated", 120, |m| {
        m.package_task.is_none() && m.store.upgrades_checked
    });
    assert_eq!(
        std::fs::read_to_string(prefix.join("share/doc/stub-extra/version")).unwrap(),
        "10000\n"
    );

    // Its installation script runs before dpkg shows it to anyone.
    engine.install_package("nodejs");
    wait(&engine, "Node.js installed", 120, |m| {
        m.package_task.is_none()
    });
    let script = std::fs::read_to_string(prefix.join("var/stub-preinst")).unwrap_or_default();
    assert_eq!(script, "ok\n", "{:?}", engine.model().notice);
    assert!(prefix.join("bin/node").exists() && !prefix.join("DEBIAN").exists());

    engine.remove_package("stub-extra");
    wait(&engine, "package removed", 300, |m| {
        m.package_task.is_none()
    });
    assert!(!prefix.join("bin/stub-extra").exists());

    engine.terminal_submit("echo $PREFIX; type -P apt; uname -m");
    wait(&engine, "terminal", 60, |m| !m.terminal.running);
    let text = engine.model().terminal.log.as_str().to_owned();
    assert!(
        text.contains(&format!("{}/bin/apt", prefix.display())),
        "{text}"
    );

    engine.stop_session();
    wait(&engine, "stopped", 60, |m| {
        m.session == SessionState::Stopped
    });

    std::fs::write(paths.home().join("notes"), "mine").unwrap();
    for desktop in [
        DesktopEnv::Lxqt,
        DesktopEnv::Mate,
        DesktopEnv::Kde,
        DesktopEnv::Xfce4,
    ] {
        session(&engine, &paths, desktop);
        engine.stop_session();
        wait(&engine, "stopped", 60, |m| {
            m.session == SessionState::Stopped
        });
    }
    assert_eq!(
        std::fs::read_to_string(paths.home().join("notes")).unwrap(),
        "mine"
    );
    backup(&engine, &paths);
    damaged_system(&engine, &paths);
}

/// With the C library and the rules of Android: names of any bytes, private folders, links.
fn backup(engine: &Engine, paths: &AppPaths) {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
    let home = paths.home();
    let raw = home.join(std::ffi::OsStr::from_bytes(b"r\xe9sum\xe9"));
    std::fs::write(&raw, "raw").unwrap();
    fsutil::write(&home.join(".ssh/id"), "key").unwrap();
    fsutil::set_mode(&home.join(".ssh"), 0o700).unwrap();
    let _ = std::fs::hard_link(home.join("notes"), home.join("second"));
    engine.create_snapshot();
    wait(engine, "snapshot", 300, |m| m.snapshot_busy.is_none());
    let name = engine.model().snapshots.first().map(|s| s.name.clone());
    let name = name.unwrap_or_else(|| panic!("no snapshot"));
    std::fs::remove_file(&raw).unwrap();
    std::fs::write(home.join("notes"), "later").unwrap();
    engine.restore_snapshot(&name);
    wait(engine, "restored", 300, |m| m.snapshot_busy.is_none());
    assert_eq!(
        (
            std::fs::read(&raw).unwrap(),
            std::fs::read(home.join("notes")).unwrap()
        ),
        (b"raw".to_vec(), b"mine".to_vec())
    );
    assert_eq!(
        std::fs::metadata(home.join(".ssh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let kept = engine.model().kept_homes[0].0.clone();
    engine.put_home_back(&kept);
    wait(engine, "restore undone", 60, |m| m.snapshot_busy.is_none());
    assert_eq!(std::fs::read(home.join("notes")).unwrap(), b"later");
}

/// The setup must ask, and must keep what is there.
fn damaged_system(engine: &Engine, paths: &AppPaths) {
    let (bash, away) = (paths.bin().join("bash"), paths.bin().join("bash.lost"));
    std::fs::rename(&bash, &away).unwrap();
    engine.start_setup(false, Distro::Ubuntu, DesktopEnv::Xfce4);
    wait(engine, "asks about the old system", 60, |m| {
        m.setup_question.is_some()
    });
    assert!(away.exists() && !paths.files.join("usr-staging").exists());
    engine.answer_setup(false);
    std::fs::rename(&away, &bash).unwrap();
    engine.refresh();
    wait(engine, "system is back", 60, |m| {
        m.desktop == Some(DesktopEnv::Xfce4)
    });
}

// ── The package repository ──

mod repo {
    use super::*;

    pub fn source(port: u16) -> String {
        format!("deb [trusted=yes] http://127.0.0.1:{port}/ stable main\n")
    }

    struct Package {
        name: &'static str,
        depends: &'static str,
        /// Links to the stand-in.
        bin: &'static [&'static str],
        files: Vec<(&'static str, String)>,
        preinst: Option<String>,
        postinst: Option<String>,
        version: u32,
    }

    static UPDATED: AtomicBool = AtomicBool::new(false);

    /// From now on there are newer versions of two packages.
    pub fn publish_update() {
        UPDATED.store(true, Ordering::Relaxed);
    }

    fn packages(port: u16) -> Vec<Package> {
        let sh = format!("#!{TERMUX_PREFIX}/bin/sh");
        let simple = |name, depends, bin| Package {
            name,
            depends,
            bin,
            files: vec![],
            preinst: None,
            postinst: None,
            version: 9999,
        };
        let repository = |name: &'static str, file: &'static str| Package {
            files: vec![(file, source(port))],
            // The real packages do this too. Android ends the process that tries.
            postinst: Some(format!("{sh}\necho updating from a script; exit 1\n")),
            ..simple(name, "", &[])
        };
        let mut all = vec![
            repository("x11-repo", "etc/apt/sources.list.d/x11.list"),
            repository("tur-repo", "etc/apt/sources.list.d/tur.list"),
            Package {
                files: vec![("etc/stub.conf", format!("dir={TERMUX_PREFIX}/share\n"))],
                postinst: Some(format!(
                    "{sh}\necho \"{TERMUX_PREFIX}\" > {TERMUX_PREFIX}/var/stub-postinst\n"
                )),
                ..simple("libstub", "", &[])
            },
            simple("dbus", "libstub", &["dbus-daemon"]),
            simple("pulseaudio", "dbus", &["pulseaudio", "pactl"]),
            simple(
                "xfce4",
                "dbus, thunar",
                &["xfce4-session", "xfwm4", "xfce4-panel", "xfdesktop"],
            ),
            simple(
                "lxqt",
                "dbus, pcmanfm-qt",
                &["startlxqt", "lxqt-session", "openbox", "lxqt-panel"],
            ),
            simple("mate", "dbus", &["mate-session", "marco", "mate-panel"]),
            simple(
                "plasma-desktop",
                "dbus, kwin-x11",
                &["startplasma-x11", "plasmashell"],
            ),
            simple("xorg-xrdb", "libstub", &["xrdb"]),
            simple("stub-extra", "libstub", &["stub-extra"]),
            Package {
                version: 10000,
                ..simple("stub-extra", "libstub", &["stub-extra"])
            },
            Package {
                version: 10000,
                ..simple("thunar", "libstub", &[])
            },
            simple("c-ares", "libstub", &[]),
            simple("npm", "nodejs", &[]),
            Package {
                preinst: Some(format!(
                    "{sh}\necho ok > {TERMUX_PREFIX}/var/stub-preinst\n"
                )),
                ..simple("nodejs", "c-ares", &["node"])
            },
            simple(
                "desktop-file-utils",
                "libstub",
                &["update-desktop-database"],
            ),
        ];
        for name in [
            "xorg-xrandr",
            "xclip",
            "xfce4-terminal",
            "xfce4-whiskermenu-plugin",
            "xfce4-notifyd",
            "thunar",
            "mousepad",
            "devilspie2",
            "qterminal",
            "pcmanfm-qt",
            "featherpad",
            "papirus-icon-theme",
            "mate-terminal",
            "mate-tweak",
            "pluma",
            "kwin-x11",
            "systemsettings",
            "konsole",
            "dolphin",
            "kate",
            "mesa",
            "git",
            "wget",
            "openssh",
            "htop",
            "python",
            "clang",
        ] {
            all.push(simple(name, "libstub", &[]));
        }
        all
    }

    /// Path, contents, mode, target if it is a link.
    type Entry = (String, Vec<u8>, u32, Option<String>);

    fn tar_gz(entries: &[Entry]) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            vec![],
            flate2::Compression::fast(),
        ));
        for (path, data, mode, link) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_mode(*mode);
            h.set_mtime(1_700_000_000);
            if let Some(target) = link {
                h.set_entry_type(tar::EntryType::Symlink);
                h.set_size(0);
                tar.append_link(&mut h, path, target).unwrap();
            } else if path.ends_with('/') {
                h.set_entry_type(tar::EntryType::Directory);
                h.set_size(0);
                tar.append_data(&mut h, path, &b""[..]).unwrap();
            } else {
                h.set_size(data.len() as u64);
                tar.append_data(&mut h, path, &data[..]).unwrap();
            }
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn deb(p: &Package, stub: &[u8]) -> Vec<u8> {
        let prefix = TERMUX_PREFIX.trim_start_matches('/');
        let mut files: Vec<Entry> = vec![];
        let mut add = |path: String, data: Vec<u8>, mode: u32, link: Option<String>| {
            let full = format!("./{prefix}/{path}");
            for (i, _) in full.match_indices('/').skip(1) {
                let dir = full[..=i].to_owned();
                if !files.iter().any(|(p, ..)| *p == dir) {
                    files.push((dir, vec![], 0o755, None));
                }
            }
            files.push((full, data, mode, link));
        };
        if p.name == "libstub" {
            add("libexec/stub".into(), stub.to_vec(), 0o755, None);
        }
        for b in p.bin {
            add(
                format!("bin/{b}"),
                vec![],
                0o777,
                Some(format!("{TERMUX_PREFIX}/libexec/stub")),
            );
        }
        add(
            format!("share/doc/{}/version", p.name),
            format!("{}\n", p.version).into_bytes(),
            0o644,
            None,
        );
        for (path, text) in &p.files {
            add((*path).into(), text.clone().into_bytes(), 0o644, None);
        }
        let mut control = vec![("./control".to_owned(), fields(p).into_bytes(), 0o644, None)];
        for (name, script) in [("preinst", &p.preinst), ("postinst", &p.postinst)] {
            control.extend(
                script
                    .as_ref()
                    .map(|s| (format!("./{name}"), s.clone().into_bytes(), 0o755, None)),
            );
        }
        let mut out = b"!<arch>\n".to_vec();
        for (name, data) in [
            ("debian-binary", b"2.0\n".to_vec()),
            ("control.tar.gz", tar_gz(&control)),
            ("data.tar.gz", tar_gz(&files)),
        ] {
            out.extend(
                format!(
                    "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    0,
                    0,
                    0,
                    100_644,
                    data.len()
                )
                .bytes(),
            );
            out.extend(&data);
            if data.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    fn fields(p: &Package) -> String {
        let depends = if p.depends.is_empty() {
            String::new()
        } else {
            format!("Depends: {}\n", p.depends)
        };
        format!("Package: {}\nVersion: {}\nArchitecture: aarch64\nMaintainer: test\n{depends}Description: stand-in\n", p.name, p.version)
    }

    /// Serves the repository for the rest of the program's life.
    pub fn serve() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stub = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let mut files: Vec<(String, Vec<u8>)> = vec![];
        let mut index = [String::new(), String::new()];
        for p in packages(port) {
            let data = deb(&p, &stub);
            let file = format!("pool/{}_{}_aarch64.deb", p.name, p.version);
            let entry = format!(
                "{}Filename: {file}\nSize: {}\nSHA256: {}\n\n",
                fields(&p),
                data.len(),
                droiddesk_security::sha256_hex(&data)
            );
            if p.version == 9999 {
                index[0] += &entry;
            }
            index[1] += &entry;
            files.push((file, data));
        }
        for (folder, index) in ["old", "new"].into_iter().zip(index) {
            let release = format!(
                "Suite: stable\nCodename: stable\nArchitectures: aarch64 all\nComponents: main\nDate: Thu, 25 Dec 2025 00:00:0{} UTC\nSHA256:\n {} {} main/binary-aarch64/Packages\n",
                u8::from(folder == "new"),
                droiddesk_security::sha256_hex(index.as_bytes()),
                index.len()
            );
            files.push((
                format!("{folder}/stable/main/binary-aarch64/Packages"),
                index.into_bytes(),
            ));
            files.push((format!("{folder}/stable/Release"), release.into_bytes()));
        }
        let files = Arc::new(files);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let files = files.clone();
                std::thread::spawn(move || answer(stream, &files));
            }
        });
        port
    }

    fn answer(mut stream: std::net::TcpStream, files: &[(String, Vec<u8>)]) {
        let mut pending = vec![];
        let mut buffer = [0; 4096];
        loop {
            while let Some(end) = pending.windows(4).position(|w| w == b"\r\n\r\n") {
                let request = String::from_utf8_lossy(&pending[..end]).into_owned();
                pending.drain(..end + 4);
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .trim_start_matches('/')
                    .to_owned();
                let folder = if UPDATED.load(Ordering::Relaxed) {
                    "new"
                } else {
                    "old"
                };
                let path = path
                    .strip_prefix("dists")
                    .map_or(path.clone(), |rest| format!("{folder}{rest}"));
                let found = files.iter().find(|(p, _)| *p == path);
                if std::env::var_os("DROIDDESK_LOG").is_some() {
                    println!("  http {path} {}", found.is_some());
                }
                let (status, body) =
                    found.map_or(("404 Not Found", &[][..]), |(_, d)| ("200 OK", &d[..]));
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                );
                if stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(body))
                    .is_err()
                {
                    return;
                }
            }
            match stream.read(&mut buffer) {
                Ok(n) if n > 0 => pending.extend(&buffer[..n]),
                _ => return,
            }
        }
    }
}

// ── Stand-ins for programs ──

mod stub {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub fn run(name: &str, args: &[String]) {
        match name {
            "dbus-daemon" => {
                let config = args
                    .iter()
                    .find_map(|a| a.strip_prefix("--config-file="))
                    .expect("configuration");
                let text = std::fs::read_to_string(config).unwrap();
                let path = text
                    .split("unix:path=")
                    .nth(1)
                    .unwrap()
                    .split('<')
                    .next()
                    .unwrap();
                let _socket = UnixListener::bind(path).unwrap();
                sleep();
            }
            "pactl" => println!("0\tAAudio_sink\tmodule-aaudio-sink.c"),
            "xfce4-session" => session(&["xfwm4", "xfce4-panel", "xfdesktop"]),
            "startlxqt" => session(&["lxqt-session", "openbox", "lxqt-panel"]),
            "mate-session" => session(&["marco", "mate-panel"]),
            "startplasma-x11" => session(&["plasmashell"]),
            "xfwm4" | "xfce4-panel" | "xfdesktop" | "openbox" | "lxqt-session" | "lxqt-panel"
            | "marco" | "mate-panel" | "plasmashell" => sleep(),
            _ => {}
        }
    }

    /// Reports what a real session would depend on, then starts its parts.
    fn session(parts: &[&str]) {
        let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
        let bus = UnixStream::connect(bus.trim_start_matches("unix:path="));
        // libxcb of Termux looks in this fixed place.
        let display = UnixStream::connect(format!("{TERMUX_PREFIX}/tmp/.X11-unix/X0"));
        let shown =
            |r: std::io::Result<UnixStream>| r.map_or_else(|e| e.to_string(), |_| "ok".into());
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap();
        let report = format!(
            "bus={}\ndisplay={}\ndesktop={desktop}\n",
            shown(bus),
            shown(display)
        );
        std::fs::write(
            Path::new(&std::env::var("TMPDIR").unwrap()).join("stub-session"),
            report,
        )
        .unwrap();
        let _children: Vec<_> = parts
            .iter()
            .map(|p| std::process::Command::new(p).spawn().unwrap())
            .collect();
        sleep();
    }

    fn sleep() -> ! {
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}
