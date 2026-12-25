// SPDX-License-Identifier: GPL-3.0-only
//! Uses the app the way a person does: by tapping what is on the screen.
//! With `DROIDDESK_SHOTS=<dir>` every screen is also rendered with OpenGL ES and saved.
mod common;

use common::{Rig, INSETS, SCALE, SIZE};
use droiddesk_core::DesktopEnv;
use droiddesk_linux::snapshot::SnapshotInfo;
use droiddesk_package_manager::history::Change;
use droiddesk_package_manager::{Package, Upgrade};
use droiddesk_runtime::model::{PackageAction, PackageTask, SessionState, Task};
use droiddesk_runtime::storage::StorageInfo;
use droiddesk_runtime::update::Release;
use droiddesk_ui::{render::Renderer, Insets, Overlay, OverlayAction};

fn shoot(rig: &mut Rig, name: &str) {
    let Ok(dir) = std::env::var("DROIDDESK_SHOTS") else {
        return;
    };
    let out = rig.picture();
    save(
        &rig.ctx.clone(),
        out,
        egui::Color32::BLACK,
        &format!("{dir}/{name}.png"),
    );
}

fn save(ctx: &egui::Context, out: egui::FullOutput, background: egui::Color32, file: &str) {
    let mut r = Renderer::offscreen(SIZE).expect("software OpenGL ES");
    r.paint(ctx, out, background).unwrap();
    image::save_buffer(file, &r.pixels(), SIZE.0, SIZE.1, image::ColorType::Rgba8).unwrap();
}

fn installed(rig: &Rig) {
    let mut m = rig.engine.model();
    m.desktop = Some(DesktopEnv::Xfce4);
    m.gpu = "Adreno (Snapdragon)";
    m.renderer = "Hardware (Turnip and Zink)";
    m.accelerated = true;
    m.free = 21 << 30;
    m.release = Some("Ubuntu 24.04.4 LTS".into());
    m.version = "3.0.0".into();
    m.battery_unrestricted = false;
    m.android_apps = droiddesk_runtime::Platform::android_apps(&*rig.phone);
}

#[test]
fn first_run_to_failed_setup_and_back() {
    let mut rig = Rig::new();
    rig.break_setup();
    rig.engine.model().free = 40 << 30;
    rig.settle();
    assert!(rig.sees("Ubuntu on your phone"), "{}", rig.all_text());
    shoot(&mut rig, "01-welcome");
    rig.engine.model().free = 1 << 30;
    rig.settle();
    assert!(
        rig.sees("1.0 GB are free. XFCE needs about"),
        "{}",
        rig.all_text()
    );
    // One tap, without any other question.
    rig.tap("Install Ubuntu");
    rig.wait("failure", |r| {
        r.settle();
        r.sees("The installation stopped")
    });
    assert!(rig.sees("Not a directory"), "{}", rig.all_text());
    shoot(&mut rig, "02-failed");
    assert_eq!(rig.calls(), ["keep_alive true", "keep_alive false"]);
    assert!(rig.engine.model().setup_error.is_some());
    assert!(rig.app.back());
    rig.settle();
    assert!(rig.sees("Install Ubuntu"));
    assert!(!rig.app.back(), "nothing left to close");
}

/// Android may end the app at any time. The next start says so and continues.
#[test]
fn an_interrupted_installation_can_be_continued() {
    let mut rig = Rig::new();
    let root = rig.engine.platform().paths().ubuntu();
    for f in ["etc/os-release", "usr/bin/env", "var/lib/dpkg/status"] {
        droiddesk_core::fsutil::write(&root.join(f), "x").unwrap();
    }
    rig.engine.refresh();
    rig.wait("the state", |r| {
        r.settle();
        r.sees("The installation is not finished")
    });
    shoot(&mut rig, "02c-interrupted");
    assert!(rig.sees("Continue installation") && !rig.sees("Install Ubuntu"));
}

/// Setup must never replace a system that it cannot use, and never decide this by itself.
#[test]
fn setup_asks_before_it_begins_beside_an_old_system() {
    let mut rig = Rig::new();
    let files = rig.engine.platform().paths().files;
    let mine = files.join("ubuntu/var/lib/thesis");
    droiddesk_core::fsutil::write(&mine, "important").unwrap();
    rig.break_setup();
    rig.settle();
    let ask = |rig: &mut Rig| {
        rig.tap("Install Ubuntu");
        rig.wait("question", |r| {
            r.settle();
            r.sees("Keep the old Linux system?")
        });
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "important");
    };
    ask(&mut rig);
    shoot(&mut rig, "02b-old-system");
    rig.tap("Cancel");
    assert!(!rig.sees("Keep the old Linux system?") && mine.exists());
    // The back gesture is no permission either.
    ask(&mut rig);
    assert!(rig.app.back());
    rig.settle();
    assert!(
        !rig.sees("Keep the old Linux system?")
            && mine.exists()
            && rig.engine.model().setup.is_none()
    );

    ask(&mut rig);
    rig.tap("Keep it and install a new one");
    // The installation fails. The old system is safe nevertheless.
    rig.wait("failure", |r| {
        r.settle();
        r.sees("The installation stopped")
    });
    rig.tap("Back");
    rig.wait("list", |r| {
        r.settle();
        r.sees("Earlier Linux systems")
    });
    let kept = files
        .join(&rig.engine.model().asides[0].name)
        .join("var/lib/thesis");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "important");
    rig.tap("Put back");
    rig.tap("Put back");
    rig.wait("put back", |r| {
        r.settle();
        r.engine.model().asides.is_empty()
    });
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "important");

    // Deleting takes a question of its own.
    droiddesk_linux::aside::set_aside(&files).unwrap();
    rig.engine.refresh();
    rig.wait("list", |r| {
        r.settle();
        r.sees("Earlier Linux systems")
    });
    rig.tap("Delete");
    assert!(rig.sees("Delete this system for good?"));
    rig.tap("Cancel");
    assert_eq!(droiddesk_linux::aside::list(&files).len(), 1);
}

#[test]
fn setup_progress_and_success() {
    let mut rig = Rig::new();
    {
        let mut m = rig.engine.model();
        let mut t = Task::new("Installing libxfce4ui-2-0...");
        t.fraction = 0.46;
        t.log.push_str("# apt-get install -y xfce4 xfce4-terminal\nReading package lists...\nBuilding dependency tree...\nGet:1 http://ports.ubuntu.com/ubuntu-ports noble/universe arm64 xfce4 all 4.18 [2344 B]\nUnpacking xfwm4 (4.18.0) ...\n");
        m.setup = Some(t);
    }
    rig.settle();
    assert!(rig.sees("46%"));
    assert!(rig.sees("Install the desktop") && !rig.sees("apt-get"));
    shoot(&mut rig, "03-installing");
    rig.tap("Show details");
    rig.settle();
    assert!(rig.sees("apt-get"), "{}", rig.all_text());
    rig.tap("Hide details");
    rig.settle();
    rig.tap("Cancel");
    assert!(rig.engine.model().setup.as_ref().unwrap().cancelling);
    installed(&rig);
    rig.engine.model().setup = None;
    rig.engine.model().setup_done = true;
    rig.settle();
    assert!(rig.sees("Installation complete") && rig.sees("Ubuntu 24.04"));
    shoot(&mut rig, "03b-complete");
    rig.tap("Start desktop");
    assert_eq!(rig.calls(), ["keep_alive true", "show_desktop"]);
    assert!(rig.sees("Desktop is off"));
}

#[test]
fn home_store_and_removal() {
    let mut rig = Rig::new();
    installed(&rig);
    rig.settle();
    shoot(&mut rig, "04-home");
    rig.tap("Start desktop");
    assert!(rig.calls().contains(&"show_desktop".to_owned()));
    assert!(!rig.sees("Restart"), "nothing to restart yet");
    rig.engine.model().session = SessionState::Running;
    rig.settle();
    assert!(rig.sees("Open desktop") && rig.sees("Restart") && rig.sees("Stop"));
    shoot(&mut rig, "04b-home-running");
    rig.tap("Allow background use");
    assert!(rig.calls().contains(&"battery".to_owned()));

    rig.tap("Apps");
    assert!(rig.sees("Firefox") && rig.sees("Blender"));
    rig.engine.model().store.upgrades = vec![Upgrade {
        name: "htop".into(),
        installed: "3.3".into(),
        available: "3.4".into(),
    }];
    rig.engine.model().store.upgrades_checked = true;
    shoot(&mut rig, "05-store");
    rig.tap("Updates (1)");
    assert!(rig.sees("3.3 to 3.4") && rig.sees("Update all"));
    // Without a network nothing is known, so nothing is called up to date.
    rig.engine.model().store.upgrades.clear();
    rig.engine.model().store.upgrades_error =
        Some("network error: not all package lists could be fetched".into());
    rig.settle();
    assert!(
        rig.sees("could be fetched") && !rig.sees("Everything is up to date"),
        "{}",
        rig.all_text()
    );
    rig.engine.model().store.upgrades_error = None;
    rig.settle();
    assert!(rig.sees("Everything is up to date"));
    // The way back is offered only where the earlier package can really be had.
    let update = |name: &str, available| Change {
        name: name.into(),
        from: "3.3".into(),
        to: "3.4".into(),
        date: "2026-12-25".into(),
        available,
    };
    rig.engine.model().store.history = vec![update("nano", false)];
    rig.settle();
    assert!(rig.sees("not offered any more") && !rig.sees("Go back"));
    rig.engine.model().store.history = vec![update("htop", true)];
    rig.tap("Go back");
    assert!(
        rig.sees("Version 3.3 is downloaded again"),
        "{}",
        rig.all_text()
    );
    shoot(&mut rig, "05b-go-back");
    rig.tap("Cancel");
    assert!(rig.engine.model().package_task.is_none());
    rig.tap("Installed");
    // The tab reloads the list in the background; let that finish first.
    std::thread::sleep(std::time::Duration::from_millis(300));
    rig.engine.model().store.installed = vec![Package {
        name: "gimp".into(),
        version: "3.0".into(),
        section: "graphics".into(),
        installed: true,
        gui: true,
        ..Default::default()
    }];
    rig.tap("Remove");
    assert!(rig.sees("Remove GIMP?"));
    rig.tap("Cancel");
    assert!(!rig.sees("Remove GIMP?") && rig.engine.model().package_task.is_none());

    let mut task = Task::new("Installing gimp...");
    task.fraction = 0.6;
    rig.engine.model().package_task = Some(PackageTask {
        action: PackageAction::Install,
        package: "gimp".into(),
        name: "GIMP".into(),
        task,
    });
    rig.tap("Home");
    assert!(rig.sees("Installing GIMP"));
    shoot(&mut rig, "06-home-busy");
}

#[test]
fn tools_dock_and_snapshots() {
    let mut rig = Rig::new();
    installed(&rig);
    rig.engine.model().snapshots = vec![SnapshotInfo {
        name: "DroidDesk-20261224-101500.zip".into(),
        size: 48 << 20,
        created: 1_798_107_300,
    }];
    rig.tap("Search, dock and backups");
    assert!(rig.sees("Dock · 1 of 8 Android apps"), "{}", rig.all_text());
    rig.tap("Add an Android app");
    rig.tap("Maps");
    assert_eq!(
        rig.engine.settings().dock_packages.unwrap(),
        ["com.android.chrome", "com.maps"]
    );
    assert!(rig.sees("Dock · 2 of 8 Android apps"));
    rig.tap("Close");
    shoot(&mut rig, "07-tools");
    rig.tap("Delete");
    assert!(rig.sees("Delete snapshot?"));
    assert!(rig.app.back(), "back closes the question first");
    rig.settle();
    assert!(rig.sees("Desktop snapshot") && !rig.sees("Delete snapshot?"));
    assert!(rig.app.back());
    rig.settle();
    assert!(rig.sees("Search, dock and backups"));
}

/// A half updated system once looked like a good one.
#[test]
fn an_interrupted_update_is_shown_until_it_is_repaired() {
    let mut rig = Rig::new();
    let status = rig
        .engine
        .platform()
        .paths()
        .ubuntu()
        .join("var/lib/dpkg/status");
    droiddesk_core::fsutil::write(
        &status,
        "Package: fonts\nStatus: install reinstreq half-installed\n",
    )
    .unwrap();
    installed(&rig);
    rig.tap("Apps");
    rig.wait("warning", |r| {
        r.settle();
        r.sees("An installation was interrupted") && r.sees("Incomplete: fonts.")
    });
    shoot(&mut rig, "05b-incomplete");
    rig.tap("Updates");
    assert!(!rig.sees("Everything is up to date"));
    // There is no apt on this pretend phone, so the repair fails and must say so.
    rig.tap("Repair");
    rig.wait("failure", |r| {
        r.settle();
        r.engine.model().package_task.is_none()
    });
    rig.wait("still there", |r| {
        r.settle();
        r.sees("An installation was interrupted")
    });
    let tone = rig.engine.model().notice.as_ref().map(|n| n.tone);
    assert_eq!(tone, Some(droiddesk_runtime::model::Tone::Error));
    droiddesk_core::fsutil::write(&status, "Package: fonts\nStatus: install ok installed\n")
        .unwrap();
    rig.engine.load_installed();
    rig.wait("gone", |r| {
        r.settle();
        !r.sees("An installation was interrupted")
    });
}

/// From the first tap to the last, with real files.
#[test]
fn a_restore_can_be_undone() {
    use std::os::unix::ffi::OsStrExt;
    let mut rig = Rig::new();
    let paths = rig.engine.platform().paths();
    let home = paths.home();
    let write = |f: &str, text: &str| droiddesk_core::fsutil::write(&home.join(f), text).unwrap();
    write("note", "first");
    let latin1 = home.join(std::ffi::OsStr::from_bytes(b"r\xe9sum\xe9"));
    std::fs::write(&latin1, "mine").unwrap();
    installed(&rig);
    rig.tap("Search, dock and backups");
    rig.tap("Create snapshot");
    let idle = |r: &mut Rig| {
        r.settle();
        r.engine.model().snapshot_busy.is_none()
    };
    rig.wait("snapshot", |r| idle(r) && r.sees("Restore"));
    write("note", "second");
    rig.tap("Restore");
    assert!(
        rig.sees("Restore this snapshot?")
            && std::fs::read(home.join("note")).unwrap() == b"second"
    );
    rig.tap("Restore");
    rig.wait("restored", |r| {
        idle(r) && r.sees("Files from before a restore")
    });
    shoot(&mut rig, "09b-kept-files");
    assert_eq!(
        (
            std::fs::read(home.join("note")).unwrap(),
            std::fs::read(&latin1).unwrap()
        ),
        (b"first".to_vec(), b"mine".to_vec())
    );
    rig.tap("Put back");
    rig.tap("Put back");
    rig.wait("undone", |r| {
        idle(r) && std::fs::read(home.join("note")).is_ok_and(|t| t == b"second")
    });
}

#[test]
fn storage_settings_and_themes() {
    let mut rig = Rig::new();
    installed(&rig);
    rig.app.open_page_storage_for_tests();
    rig.wait("measured", |r| !r.engine.model().measuring_storage);
    rig.engine.model().storage = Some(StorageInfo {
        device_free: 61 << 30,
        device_total: 128 << 30,
        system: 7 << 30,
        home: 2 << 30,
        cache: 900 << 20,
        packages: 1204,
    });
    rig.settle();
    assert!(
        rig.sees("1204 packages") && rig.sees("Free 900 MB"),
        "{}",
        rig.all_text()
    );
    shoot(&mut rig, "08-storage");
    assert!(rig.app.back());
    rig.settle();
    rig.tap("Settings");
    rig.tap("Light");
    assert_eq!(
        rig.engine.settings().theme,
        droiddesk_config::ThemeMode::Light
    );
    assert!(!rig.app.is_dark());
    shoot(&mut rig, "09-settings-light");
    rig.tap("200%");
    assert_eq!(rig.engine.settings().display_scale, 200);
    rig.tap("Open automatically");
    assert!(rig.engine.settings().auto_start_desktop);
    rig.swipe_up(700.0);
    rig.tap("Advanced");
    rig.swipe_up(900.0);
    shoot(&mut rig, "09c-advanced");
    rig.tap("Home app");
    assert!(rig.calls().contains(&"home".to_owned()));
    rig.tap("About and licenses");
    assert!(rig.sees("GNU General Public License"));
}

#[test]
fn terminal_runs_and_recalls() {
    let mut rig = Rig::new();
    installed(&rig);
    rig.engine.model().terminal.log.push_str("$ uname -a\nLinux localhost 6.1.99-android14 aarch64 Android\n$ git --version\ngit version 2.51.0\n");
    rig.tap("Terminal");
    shoot(&mut rig, "10-terminal");
    rig.tap("Command");
    rig.frame(vec![egui::Event::Text("echo hi".into())]);
    let key = |key, pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    rig.frame(vec![
        key(egui::Key::Enter, true),
        key(egui::Key::Enter, false),
    ]);
    rig.wait("result", |r| {
        r.engine
            .model()
            .terminal
            .log
            .as_str()
            .contains("Ubuntu is not installed yet")
    });
    rig.settle();
    rig.frame(vec![key(egui::Key::ArrowUp, true)]);
    rig.settle();
    assert!(rig.sees("echo hi"));
}

#[test]
fn update_dialog() {
    let mut rig = Rig::new();
    installed(&rig);
    {
        let mut m = rig.engine.model();
        m.update.available = Some(Release {
            tag: "v2.1.0".into(),
            version: "2.1.0".into(),
            notes: "- Faster start\n- Fixes for Android 16".into(),
            page: "https://github.com/x".into(),
            apk_url: "https://github.com/x.apk".into(),
            apk_size: 41 << 20,
            digest: None,
        });
        m.update.prompt = true;
    }
    rig.settle();
    assert!(rig.sees("Faster start"));
    shoot(&mut rig, "11-update");
    rig.tap("Skip this version");
    assert_eq!(
        rig.engine.settings().update_skipped_tag.as_deref(),
        Some("v2.1.0")
    );
    assert!(!rig.sees("Faster start"));
}

struct OverlayRig {
    rig: Rig,
    overlay: Overlay,
    ctx: egui::Context,
    insets: Insets,
    time: f64,
    textures: egui::TexturesDelta,
}

impl Drop for OverlayRig {
    fn drop(&mut self) {
        self.textures.clear();
    }
}

impl OverlayRig {
    fn frame(&mut self, events: Vec<egui::Event>) -> (Vec<OverlayAction>, egui::FullOutput) {
        self.time += 0.1;
        let mut input = egui::RawInput {
            screen_rect: Some(Rig::screen()),
            time: Some(self.time),
            events,
            max_texture_side: Some(8192),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(SCALE);
        let mut actions = vec![];
        let (overlay, engine, insets) = (&mut self.overlay, &self.rig.engine, self.insets);
        let mut out = self.ctx.run_ui(input, |ui| {
            actions = overlay.update(
                ui.ctx(),
                engine,
                insets,
                50.0,
                droiddesk_config::InputMode::Trackpad,
                true,
            );
        });
        self.textures
            .append(std::mem::take(&mut out.textures_delta));
        (actions, out)
    }
    fn touch(&mut self, at: egui::Pos2) -> Vec<OverlayAction> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut out = self
            .frame(vec![egui::Event::PointerMoved(at), button(true)])
            .0;
        out.extend(self.frame(vec![button(false)]).0);
        out.extend(self.frame(vec![egui::Event::PointerGone]).0);
        out
    }
}

#[test]
fn desktop_overlay() {
    let rig = Rig::new();
    let ctx = egui::Context::default();
    let mut o = OverlayRig {
        overlay: Overlay::new(&ctx),
        rig,
        ctx,
        insets: INSETS,
        time: 0.0,
        textures: Default::default(),
    };
    let screen = Rig::screen();
    {
        let mut m = o.rig.engine.model();
        m.session = SessionState::Starting;
        m.starting_since = Some(std::time::Instant::now());
    }
    o.frame(vec![]);
    assert!(
        o.overlay.takes(screen.center()),
        "the loading screen blocks the desktop"
    );
    let mut out = o.frame(vec![]).1;
    if let Ok(dir) = std::env::var("DROIDDESK_SHOTS") {
        out.textures_delta = std::mem::take(&mut o.textures);
        save(
            &o.ctx,
            out,
            egui::Color32::TRANSPARENT,
            &format!("{dir}/12-loading.png"),
        );
    }
    o.rig.engine.model().session = SessionState::Running;
    o.frame(vec![]);
    std::thread::sleep(std::time::Duration::from_millis(400));
    for _ in 0..5 {
        o.frame(vec![]);
    }
    assert!(
        !o.overlay.takes(screen.center()),
        "touches reach the desktop"
    );
    let handle = egui::pos2(screen.right() - 34.0, screen.bottom() - 50.0 - 34.0);
    assert!(o.overlay.takes(handle));
    assert!(o.touch(handle).is_empty());
    o.frame(vec![]);
    // The open pill: keyboard on the left, input mode in the middle, close on the right.
    let y = handle.y;
    let left = screen.right() - 8.0 - 248.0;
    assert_eq!(
        o.touch(egui::pos2(left + 26.0, y)),
        [OverlayAction::ShowKeyboard]
    );
    assert_eq!(
        o.touch(egui::pos2(left + 120.0, y)),
        [OverlayAction::NextInputMode]
    );
    o.touch(egui::pos2(left + 222.0, y));
    o.frame(vec![]);
    assert!(!o.overlay.takes(egui::pos2(left + 26.0, y)), "closed again");

    // Extra keys appear with the keyboard and let go when it closes.
    o.insets.keyboard = 300.0;
    o.frame(vec![]);
    o.frame(vec![]);
    let bar = screen.bottom() - 300.0 - 23.0;
    let press = o.touch(egui::pos2(30.0, bar));
    assert_eq!(press.len(), 2, "Esc goes down and up: {press:?}");
    let ctrl = o.touch(egui::pos2(150.0, bar));
    assert_eq!(ctrl.len(), 1, "{ctrl:?}");
    o.insets.keyboard = 0.0;
    let (released, _) = o.frame(vec![]);
    assert!(
        matches!(&released[..], [OverlayAction::Keys(k)] if k.len() == 1),
        "{released:?}"
    );
}

/// Android removes the window whenever the app is hidden; icons and text must survive.
#[test]
fn textures_survive_losing_the_window() {
    let Ok(mut r) = Renderer::windowless() else {
        eprintln!("skipped: no OpenGL ES here");
        return;
    };
    let mut rig = Rig::new();
    let out = rig.picture();
    let ctx = rig.ctx.clone();
    r.paint(&ctx, out, egui::Color32::BLACK).unwrap();
    r.detach().unwrap();
    r.resize_for_tests(SIZE).unwrap();
    let mut out = rig.picture();
    // egui does not send its textures twice.
    out.textures_delta.clear();
    r.paint(&ctx, out, egui::Color32::BLACK).unwrap();
    let bright = r
        .pixels()
        .chunks(4)
        .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
        .count();
    assert!(
        bright > 5000,
        "white text is drawn, got {bright} bright pixels"
    );
}

/// Nothing of DroidDesk 2 is used or deleted without the user.
#[test]
fn files_of_an_old_system_can_be_brought_over() {
    let mut rig = Rig::new();
    let paths = rig.engine.platform().paths();
    let write = |f: &str| droiddesk_core::fsutil::write(&paths.files.join(f), "mine").unwrap();
    write("home/thesis");
    write("usr/bin/bash");
    rig.engine.refresh();
    let see = |rig: &mut Rig| {
        rig.wait("the old system", |r| {
            r.settle();
            r.sees("From an earlier DroidDesk")
        });
    };
    see(&mut rig);
    rig.swipe_up(600.0);
    assert!(rig.sees("Install Ubuntu first"), "{}", rig.all_text());
    shoot(&mut rig, "13-old-system");
    rig.tap("Delete");
    assert!(rig.sees("Delete the old system for good?"));
    rig.tap("Cancel");
    for f in ["etc/os-release", "usr/bin/env", "var/lib/dpkg/status"] {
        write(&format!("ubuntu/{f}"));
    }
    std::fs::write(paths.desktop_marker(), "xfce4").unwrap();
    rig.engine.refresh();
    rig.wait("the desktop", |r| {
        r.settle();
        r.engine.model().is_set_up()
    });
    rig.engine.model().storage = Some(StorageInfo::default());
    rig.app.open_page_storage_for_tests();
    see(&mut rig);
    rig.swipe_up(600.0);
    rig.tap("Copy my files");
    rig.tap("Copy");
    let copied = paths.home().join("DroidDesk-2/thesis");
    rig.wait("the copy", |r| {
        r.settle();
        copied.exists() && r.engine.model().snapshot_busy.is_none()
    });
    assert!(paths.files.join("home/thesis").exists());
}

#[test]
fn every_desktop_can_be_chosen_and_changed_later() {
    let mut rig = Rig::new();
    rig.break_setup();
    rig.settle();
    for name in ["LXQt", "MATE", "KDE Plasma"] {
        rig.tap(name);
    }
    shoot(&mut rig, "15-choose-desktop");
    rig.tap("Install Ubuntu");
    rig.wait("failure", |r| {
        r.settle();
        r.sees("The installation stopped")
    });
    assert_eq!(rig.engine.settings().desktop, DesktopEnv::Kde);

    let mut rig = Rig::new();
    rig.break_setup();
    installed(&rig);
    rig.settle();
    rig.tap("Settings");
    rig.tap("Desktop environment");
    assert!(rig.sees("XFCE is in use"), "{}", rig.all_text());
    rig.tap("MATE");
    shoot(&mut rig, "16-change-desktop");
    rig.engine.model().session = SessionState::Running;
    rig.settle();
    assert!(rig.sees("Stop the desktop first"));
    rig.engine.model().session = SessionState::Stopped;
    rig.settle();
    rig.tap("Install and use MATE");
    assert_eq!(rig.engine.settings().desktop, DesktopEnv::Mate);
}
