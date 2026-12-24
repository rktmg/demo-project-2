// SPDX-License-Identifier: GPL-3.0-only
//! Drives the engine through a complete rooted life cycle on a Linux machine: setup, session,
//! package installation, snapshot, stop. Needs a prepared directory (see
//! `docs/TESTING.md`) and is therefore ignored by default.
use droiddesk_core::{AppPaths, DesktopEnv, Distro, Error, IoContext, Result};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_runtime::model::SessionState;
use droiddesk_runtime::platform::ReadSeek;
use droiddesk_runtime::{http::Http, DeviceInfo, Engine, Model, Platform};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct HostPlatform {
    base: PathBuf,
    launched: Arc<Mutex<Vec<String>>>,
}

impl Platform for HostPlatform {
    fn paths(&self) -> AppPaths {
        AppPaths::new(self.base.join("app/files"), self.base.join("app/cache"), self.base.join("lib"))
    }
    fn dev(&self) -> PathBuf {
        "/nonexistent".into()
    }
    fn asset(&self, name: &str) -> Result<Box<dyn ReadSeek>> {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets").join(name);
        Ok(Box::new(std::fs::File::open(&file).context(format!("open {}", file.display()))?))
    }
    fn version(&self) -> String {
        "99.0.0".into()
    }
    fn device(&self) -> DeviceInfo {
        DeviceInfo::default()
    }
    fn android_apps(&self) -> Vec<AndroidApp> {
        vec![AndroidApp { package: "com.android.chrome".into(), label: "Chrome".into() }]
    }
    fn app_icon_png(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn launch_app(&self, package: &str) -> Result<()> {
        self.launched.lock().unwrap().push(package.into());
        Ok(())
    }
    fn open_setting(&self, id: &str) {
        self.launched.lock().unwrap().push(format!("setting:{id}"));
    }
    fn open_url(&self, _: &str) {}
    fn keep_alive(&self, _: bool) {}
    fn show_desktop(&self) {}
    fn close_desktop(&self) {}
    fn stop_x_server(&self) {}
    fn verify_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("not on Android"))
    }
    fn install_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("not on Android"))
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

/// `DROIDDESK_SLOW` multiplies every time limit, for emulated processors.
fn slow() -> u64 {
    std::env::var("DROIDDESK_SLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(1)
}

fn emulated() -> bool {
    slow() > 1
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
            let status = m.setup.as_ref().map(|t| t.status.clone()).or(m.package_task.as_ref().map(|p| p.task.status.clone()));
            if let Some(s) = status.filter(|s| *s != shown) {
                println!("[{:>5.1}s]   {s}", start.elapsed().as_secs_f32());
                shown = s;
            }
            if let Some(e) = &m.setup_error {
                panic!("{e}\n{}", m.setup.as_ref().map(|t| t.log.as_str().to_owned()).unwrap_or_default());
            }
            assert!(start.elapsed().as_secs() < secs * slow(), "timed out: {what}; notice {:?}", m.notice);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn inside(base: &Path, script: &str) -> String {
    let files = base.join("app/files");
    let helper = base.join("lib/libdroiddesk_helper.so");
    assert!(!script.contains('\''), "the script is quoted with these");
    let line = format!("{} root {} {} exec bash -c '{script}'", helper.display(), files.display(), base.join("lib").display());
    let out = std::process::Command::new("su").args(["-c", &line]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
#[ignore = "needs root, a root filesystem and network; see docs/TESTING.md"]
fn rooted_life_cycle() {
    let base = PathBuf::from(std::env::var("DROIDDESK_E2E").expect("DROIDDESK_E2E"));
    assert_ne!(droiddesk_security::own_uid(), 0, "the app never runs as root; neither should this test");
    let launched = Arc::new(Mutex::new(vec![]));
    let engine = Engine::new(Arc::new(HostPlatform { base: base.clone(), launched: launched.clone() }), Http::new());
    engine.launch(false);
    wait(&engine, "root probed", 20, |m| m.root == Some(true));
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap().lines().count();

    // `DROIDDESK_DESKTOP` chooses another desktop; its own tools are then not looked at.
    let desktop = std::env::var("DROIDDESK_DESKTOP").map_or(DesktopEnv::Xfce4, |d| DesktopEnv::from_id(&d).unwrap());
    let xfce = desktop == DesktopEnv::Xfce4;
    engine.start_setup(true, Distro::Ubuntu, desktop);
    wait(&engine, "setup finished", 1500, |m| m.setup_done);
    assert_eq!(engine.model().desktop, Some(desktop));
    engine.dismiss_setup();

    engine.start_session();
    wait(&engine, "desktop running", 60, |m| m.session != SessionState::Starting);
    assert_eq!(engine.model().session, SessionState::Running, "{:?}", engine.model().notice);
    std::thread::sleep(Duration::from_secs(8 * slow()));
    // QEMU's own threads keep an emulated program from joining the session's mount namespace.
    // What happens inside a running session can then not be looked at.
    let xfce = xfce && !emulated();
    if emulated() {
        engine.stop_session();
        wait(&engine, "stopped", 60, |m| m.session == SessionState::Stopped);
    }
    println!("processes: {}", inside(&base, "ps -eo comm= | sort -u | tr \"\\n\" \" \""));

    // A dock launcher inside the session reaches the Android side.
    inside(&base, "droiddesk-launch com.android.chrome; droiddesk-launch action:wifi");
    std::thread::sleep(Duration::from_millis(300));
    if !emulated() {
        assert_eq!(*launched.lock().unwrap(), ["com.android.chrome", "setting:wifi"]);
    }
    if xfce {
        let dock = inside(&base, "xfconf-query -c xfce4-panel -p /plugins/plugin-30/items");
        assert!(dock.contains("droiddesk-android-com.android.chrome.desktop"), "{dock}");
        engine.set_dock(vec![]);
        wait(&engine, "dock updated", 30, |m| m.notice.as_ref().is_some_and(|n| n.text == "Dock updated"));
        assert!(!inside(&base, "xfconf-query -c xfce4-panel -p /panels/panel-2/plugin-ids").contains("30"));
    }
    if let Ok(shot) = std::env::var("DROIDDESK_SCREENSHOT") {
        engine.launch_item(droiddesk_runtime::search::Target::Folder("Documents"));
        std::thread::sleep(Duration::from_secs(8 * slow()));
        let _ = std::process::Command::new("sh").arg("-c").arg(shot).status();
    }

    if xfce {
        // Every window has to fit a phone's screen. The file manager is the widest one, because it
        // warns the root user in one long line.
        engine.launch_item(droiddesk_runtime::search::Target::Folder("Documents"));
        std::thread::sleep(Duration::from_secs(5 * slow()));
        inside(&base, "thunar -q; sleep 1");
        assert_eq!(inside(&base, "xfconf-query -c thunar -p /last-window-maximized").trim(), "true");
    }

    // Updates of the distribution itself, including programs that the other runtime holds back.
    engine.check_upgrades(true);
    wait(&engine, "updates listed", 300, |m| m.store.upgrades_checked);
    let pending = engine.model().store.upgrades.len();
    println!("{pending} updates");
    if pending > 0 {
        engine.upgrade_all();
        wait(&engine, "updated", 3600, |m| m.package_task.is_none() && m.store.upgrades_checked);
        assert_eq!(engine.model().store.upgrades, [], "{:?}", engine.model().notice);
        assert_eq!(engine.model().session == SessionState::Running, !emulated());
    }

    engine.search_packages("mousepad");
    wait(&engine, "search", 60, |m| !m.store.searching);
    assert!(engine.model().store.results.iter().any(|p| p.name == "mousepad" && p.installed == (desktop == DesktopEnv::Xfce4)));
    engine.install_package("sl");
    wait(&engine, "package installed", 300, |m| m.package_task.is_none());
    assert!(inside(&base, "ls /usr/games/sl").contains("sl"), "{:?}", engine.model().notice);
    engine.remove_package("sl");
    wait(&engine, "package removed", 300, |m| m.package_task.is_none());
    assert!(inside(&base, "ls /usr/games/sl").is_empty());

    // Refuses to run as root unless its check is removed.
    engine.install_package("vlc-bin");
    wait(&engine, "VLC installed", 600, |m| m.package_task.is_none());
    let vlc = inside(&base, "vlc --version 2>&1 | head -3");
    assert!(vlc.contains("VLC version"), "{vlc}");
    // A Chromium-based program gets a menu entry that works for root.
    inside(&base, r#"printf "[Desktop Entry]\nName=C\nExec=/opt/c %%U\n" > /usr/share/applications/chromium.desktop"#);
    engine.remove_package("vlc-bin");
    wait(&engine, "VLC removed", 300, |m| m.package_task.is_none());
    let entry = inside(&base, "cat /usr/local/share/applications/chromium.desktop; rm /usr/share/applications/chromium.desktop");
    assert!(entry.contains("Exec=/opt/c --no-sandbox %U"), "{entry}");

    engine.terminal_submit("read -p 'name? ' n; echo hello $n");
    std::thread::sleep(Duration::from_secs(1));
    engine.terminal_submit("droid");
    wait(&engine, "terminal", 20, |m| !m.terminal.running);
    assert!(engine.model().terminal.log.as_str().contains("hello droid"), "{}", engine.model().terminal.log.as_str());

    inside(&base, "echo original > /root/Documents/note");
    engine.create_snapshot();
    wait(&engine, "snapshot created", 120, |m| m.snapshot_busy.is_none() && !m.snapshots.is_empty());
    let snapshot = engine.model().snapshots[0].name.clone();
    inside(&base, "echo changed > /root/Documents/note");
    engine.restore_snapshot(&snapshot);
    wait(&engine, "snapshot restored", 300, |m| m.snapshot_busy.is_none());
    assert_eq!(inside(&base, "cat /root/Documents/note"), "original\n");
    assert_eq!(engine.model().session, SessionState::Stopped);

    // What the user sets on the desktop outlives a restart, even when Android clears the cache.
    const SETTINGS: &str = "/root/.config/xfce4/xfconf/xfce-perchannel-xml/xsettings.xml";
    if xfce {
        inside(&base, &format!("sed -i s/value=.140./value=\\\"120\\\"/ {SETTINGS}; echo mine > /root/.config/gtk-3.0/settings.ini"));
        std::fs::remove_dir_all(base.join("app/cache/droiddesk-xfce-profile")).unwrap();
    }

    // Starting again must work, and stopping must leave nothing behind.
    engine.start_session();
    wait(&engine, "second start", 60, |m| m.session == SessionState::Running);
    if xfce {
        assert!(inside(&base, &format!("cat {SETTINGS}")).contains("\"120\""));
        assert_eq!(inside(&base, "cat /root/.config/gtk-3.0/settings.ini"), "mine\n");
    }
    engine.stop_session();
    wait(&engine, "stopped", 30, |m| m.session == SessionState::Stopped);
    let left = droiddesk_process::tree::running_from(&base.join("app/files/rootfs"), &Default::default());
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(std::fs::read_to_string("/proc/mounts").unwrap().lines().count(), mounts);
    assert!(!droiddesk_process::tree::all_running(desktop.ready_processes()));
}
