// SPDX-License-Identifier: GPL-3.0-only
//! Drives the engine through a complete rooted life cycle on a Linux machine: setup, session,
//! package installation, snapshot, stop. Needs a prepared directory (see
//! `docs/TESTING.md`) and is therefore ignored by default.
mod common;

use common::{emulated, inside, slow, wait};
use droiddesk_core::{DesktopEnv, Distro};
use droiddesk_runtime::model::SessionState;
use std::time::Duration;

#[test]
#[ignore = "needs root, a root filesystem and network; see docs/TESTING.md"]
fn rooted_life_cycle() {
    let (base, engine, launched) = common::start();
    let mounts = std::fs::read_to_string("/proc/mounts")
        .unwrap()
        .lines()
        .count();

    // `DROIDDESK_DESKTOP` chooses another desktop; its own tools are then not looked at.
    let desktop = std::env::var("DROIDDESK_DESKTOP")
        .map_or(DesktopEnv::Xfce4, |d| DesktopEnv::from_id(&d).unwrap());
    let xfce = desktop == DesktopEnv::Xfce4;
    engine.start_setup(true, Distro::Ubuntu, desktop);
    wait(&engine, "setup finished", 1500, |m| m.setup_done);
    assert_eq!(engine.model().desktop, Some(desktop));
    engine.dismiss_setup();

    engine.start_session();
    wait(&engine, "desktop running", 60, |m| {
        m.session != SessionState::Starting
    });
    let (session, notice) = {
        let m = engine.model();
        (m.session, m.notice.clone())
    };
    assert_eq!(session, SessionState::Running, "{notice:?}");
    std::thread::sleep(Duration::from_secs(8 * slow()));
    // QEMU's own threads keep an emulated program from joining the session's mount namespace.
    // What happens inside a running session can then not be looked at.
    let xfce = xfce && !emulated();
    if emulated() {
        engine.stop_session();
        wait(&engine, "stopped", 60, |m| {
            m.session == SessionState::Stopped
        });
    }
    println!(
        "processes: {}",
        inside(&base, "ps -eo comm= | sort -u | tr \"\\n\" \" \"")
    );

    // A dock launcher inside the session reaches the Android side.
    inside(
        &base,
        "droiddesk-launch com.android.chrome; droiddesk-launch action:wifi",
    );
    std::thread::sleep(Duration::from_millis(300));
    if !emulated() {
        assert_eq!(
            *launched.lock().unwrap(),
            ["com.android.chrome", "setting:wifi"]
        );
    }
    if xfce {
        let dock = inside(
            &base,
            "xfconf-query -c xfce4-panel -p /plugins/plugin-30/items",
        );
        assert!(
            dock.contains("droiddesk-android-com.android.chrome.desktop"),
            "{dock}"
        );
        engine.set_dock(vec![]);
        wait(&engine, "dock updated", 30, |m| {
            m.notice.as_ref().is_some_and(|n| n.text == "Dock updated")
        });
        assert!(!inside(
            &base,
            "xfconf-query -c xfce4-panel -p /panels/panel-2/plugin-ids"
        )
        .contains("30"));
    }
    if let Ok(shot) = std::env::var("DROIDDESK_SCREENSHOT") {
        engine.launch_item(droiddesk_runtime::search::Target::Folder("Documents"));
        std::thread::sleep(Duration::from_secs(8 * slow()));
        let _ = std::process::Command::new("sh")
            .arg("-c")
            .arg(shot)
            .status();
    }

    if xfce {
        // Every window has to fit a phone's screen. The file manager is the widest one, because it
        // warns the root user in one long line.
        engine.launch_item(droiddesk_runtime::search::Target::Folder("Documents"));
        std::thread::sleep(Duration::from_secs(5 * slow()));
        inside(&base, "thunar -q; sleep 1");
        assert_eq!(
            inside(&base, "xfconf-query -c thunar -p /last-window-maximized").trim(),
            "true"
        );
    }

    // Updates of the distribution itself, including programs that the other runtime holds back.
    engine.check_upgrades(true);
    wait(&engine, "updates listed", 300, |m| m.store.upgrades_checked);
    let pending = engine.model().store.upgrades.len();
    println!("{pending} updates");
    if pending > 0 {
        engine.upgrade_all();
        wait(&engine, "updated", 3600, |m| {
            m.package_task.is_none() && m.store.upgrades_checked
        });
        // Read first: a failing comparison would wait for the model's lock while holding it.
        let (left, notice) = {
            let m = engine.model();
            (m.store.upgrades.clone(), m.notice.clone())
        };
        assert_eq!(left, [], "{notice:?}");
        assert_eq!(engine.model().session == SessionState::Running, !emulated());
    }

    engine.search_packages("mousepad");
    wait(&engine, "search", 60, |m| !m.store.searching);
    assert!(engine
        .model()
        .store
        .results
        .iter()
        .any(|p| p.name == "mousepad" && p.installed == (desktop == DesktopEnv::Xfce4)));
    engine.install_package("sl");
    wait(&engine, "package installed", 300, |m| {
        m.package_task.is_none()
    });
    assert!(
        inside(&base, "ls /usr/games/sl").contains("sl"),
        "{:?}",
        engine.model().notice
    );
    engine.remove_package("sl");
    wait(&engine, "package removed", 300, |m| {
        m.package_task.is_none()
    });
    assert!(inside(&base, "ls /usr/games/sl").is_empty());

    // Refuses to run as root unless its check is removed.
    engine.install_package("vlc-bin");
    wait(&engine, "VLC installed", 600, |m| m.package_task.is_none());
    let vlc = inside(&base, "vlc --version 2>&1 | head -3");
    assert!(vlc.contains("VLC version"), "{vlc}");
    // A Chromium-based program gets a menu entry that works for root.
    inside(
        &base,
        r#"printf "[Desktop Entry]\nName=C\nExec=/opt/c %%U\n" > /usr/share/applications/chromium.desktop"#,
    );
    engine.remove_package("vlc-bin");
    wait(&engine, "VLC removed", 300, |m| m.package_task.is_none());
    let entry = inside(&base, "cat /usr/local/share/applications/chromium.desktop; rm /usr/share/applications/chromium.desktop");
    assert!(entry.contains("Exec=/opt/c --no-sandbox %U"), "{entry}");

    engine.terminal_submit("read -p 'name? ' n; echo hello $n");
    std::thread::sleep(Duration::from_secs(1));
    engine.terminal_submit("droid");
    wait(&engine, "terminal", 20, |m| !m.terminal.running);
    assert!(
        engine.model().terminal.log.as_str().contains("hello droid"),
        "{}",
        engine.model().terminal.log.as_str()
    );

    inside(&base, "echo original > /root/Documents/note");
    engine.create_snapshot();
    wait(&engine, "snapshot created", 120, |m| {
        m.snapshot_busy.is_none() && !m.snapshots.is_empty()
    });
    let snapshot = engine.model().snapshots[0].name.clone();
    inside(&base, "echo changed > /root/Documents/note");
    engine.restore_snapshot(&snapshot);
    wait(&engine, "snapshot restored", 300, |m| {
        m.snapshot_busy.is_none()
    });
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
    wait(&engine, "second start", 60, |m| {
        m.session == SessionState::Running
    });
    if xfce {
        assert!(inside(&base, &format!("cat {SETTINGS}")).contains("\"120\""));
        assert_eq!(
            inside(&base, "cat /root/.config/gtk-3.0/settings.ini"),
            "mine\n"
        );
    }
    engine.stop_session();
    wait(&engine, "stopped", 30, |m| {
        m.session == SessionState::Stopped
    });
    let left =
        droiddesk_process::tree::running_from(&base.join("app/files/rootfs"), &Default::default());
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        std::fs::read_to_string("/proc/mounts")
            .unwrap()
            .lines()
            .count(),
        mounts
    );
    assert!(!droiddesk_process::tree::all_running(
        desktop.ready_processes()
    ));
}
