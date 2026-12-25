// SPDX-License-Identifier: GPL-3.0-only
//! Things that must never harm the user's Linux system. Runs against the system that
//! `chroot_e2e` installed (see `docs/TESTING.md`) and leaves it as it was.
mod common;

use common::{inside, wait};
use droiddesk_core::{DesktopEnv, Distro};
use droiddesk_runtime::model::{SessionState, Tone};
use droiddesk_runtime::{Engine, State};
use std::path::Path;
use std::time::Duration;

/// The app is another user than the owner of the system. Once, "I cannot look inside" was taken
/// for "there is nothing", and the setup replaced the system with all files of the user.
#[test]
#[ignore = "needs root and an installed root filesystem; see docs/TESTING.md"]
fn setup_never_replaces_an_existing_system() {
    let (base, engine, _) = common::start();
    let root = base.join("app/files/rootfs");
    inside(&base, "echo important > /root/thesis; chmod 700 /");
    engine.refresh();
    wait(&engine, "made visible", 20, |m| m.existing == State::Ready);
    assert_eq!(inside(&base, "stat -c %a /"), "755\n");

    // Damaged, and closed to the app at the same time.
    inside(&base, "chmod 700 /; mv /etc /etc.lost");
    for _ in 0..2 {
        engine.start_setup(true, Distro::Ubuntu, DesktopEnv::Xfce4);
        wait(&engine, "asks", 60, |m| {
            m.setup_question.is_some() || m.setup_error.is_some()
        });
        engine.answer_setup(false);
    }
    let files: Vec<_> = std::fs::read_dir(base.join("app/files"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    assert!(
        !files
            .iter()
            .any(|f| f.contains("previous") || f.contains("staging")),
        "{files:?}"
    );
    let helper = format!(
        "{} -c 'mv {r}/etc.lost {r}/etc && chmod 755 {r}'",
        "su",
        r = root.display()
    );
    assert!(std::process::Command::new("sh")
        .arg("-c")
        .arg(helper)
        .status()
        .unwrap()
        .success());
    assert_eq!(
        inside(&base, "cat /root/thesis; rm /root/thesis"),
        "important\n"
    );
}

/// Version 2.1.0 lost a file here and opened `.ssh` to everybody.
#[test]
#[ignore = "needs root and an installed root filesystem; see docs/TESTING.md"]
fn a_snapshot_brings_everything_back() {
    let (base, engine, _) = common::start();
    const DESCRIBE: &str = "cd /root/audit && find . -printf \"%P %y %m %U:%G %n %Ts %l\\n\" | sort && find . -type f -print0 | sort -z | xargs -0 sha256sum";
    inside(
        &base,
        "rm -rf /root/audit; mkdir -p /root/audit/.ssh /root/audit/shared; cd /root/audit; echo k > .ssh/id; chmod 600 .ssh/id; chmod 700 .ssh; \
         printf x > \"$(printf \"bad\\377name\")\"; echo a > a; ln a hard; ln -s a sym; ln -s /etc/hosts abs; echo u > user; chown 1000:1001 user; \
         chmod 444 user; chmod 2775 shared; mkfifo fifo; touch -d 2020-01-02 a shared",
    );
    let before = inside(&base, DESCRIBE);
    assert!(before.lines().count() > 14, "{before}");
    let kept = engine.model().kept_homes.len();
    engine.create_snapshot();
    wait(&engine, "snapshot", 300, |m| m.snapshot_busy.is_none());
    let newest = engine.model().snapshots[0].name.clone();
    inside(&base, "rm -rf /root/audit; echo later > /root/later");
    engine.restore_snapshot(&newest);
    wait(&engine, "restored", 300, |m| m.snapshot_busy.is_none());
    assert_eq!(inside(&base, DESCRIBE), before);
    assert_eq!(inside(&base, "ls /root/later 2>/dev/null"), "");
    // And back.
    let homes = engine.model().kept_homes.clone();
    assert_eq!(homes.len(), kept + 1);
    engine.put_home_back(&homes[0].0);
    wait(&engine, "put back", 60, |m| m.snapshot_busy.is_none());
    assert_eq!(inside(&base, "cat /root/later; rm /root/later"), "later\n");
    let newest_home = engine.model().kept_homes[0].0.clone();
    engine.delete_kept_home(&newest_home);
    wait(&engine, "deleted", 60, |m| m.snapshot_busy.is_none());
    assert_eq!(engine.model().kept_homes.len(), kept);
    engine.delete_snapshot(&newest);
}

/// A package whose installation takes a while, in a repository of its own inside the system.
const REPOSITORY: &str = r#"
set -e; cd /var/tmp; rm -rf dd-repo dd-pkg; mkdir -p dd-repo dd-pkg/DEBIAN dd-pkg/usr/share/dd-slow
printf 'Package: dd-slow\nVersion: %s\nArchitecture: all\nMaintainer: t <t@t>\nDescription: test\n' "$V" > dd-pkg/DEBIAN/control
printf '#!/bin/sh\nset -e\nrm -f /var/tmp/dd-done\nfor i in 1 2 3 4 5 6; do echo working $i; sleep 0.5; done\necho %s > /var/tmp/dd-done\n' "$V" > dd-pkg/DEBIAN/postinst
chmod 755 dd-pkg/DEBIAN/postinst; echo "$V" > dd-pkg/usr/share/dd-slow/version
dpkg-deb -b dd-pkg dd-repo/dd-slow.deb >/dev/null
{ cat dd-pkg/DEBIAN/control; echo "Filename: ./dd-slow.deb"; echo "Size: $(stat -c %s dd-repo/dd-slow.deb)"; echo "SHA256: $(sha256sum dd-repo/dd-slow.deb | cut -d' ' -f1)"; } > dd-repo/Packages
echo 'deb [trusted=yes] file:/var/tmp/dd-repo ./' > /etc/apt/sources.list.d/dd-test.list
apt-get update -o Dir::Etc::sourcelist=/etc/apt/sources.list.d/dd-test.list -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0 >/dev/null
rm -rf dd-pkg
"#;

fn publish(base: &Path, version: &str) {
    inside(base, &format!("V={version}; {REPOSITORY}"));
}

fn withdraw(base: &Path) {
    inside(base, "dpkg --purge --force-remove-reinstreq dd-slow; rm -rf /var/tmp/dd-* /etc/apt/sources.list.d/dd-test.list; apt-get update >/dev/null");
}

fn begin(engine: &Engine, base: &Path) {
    withdraw(base);
    publish(base, "1.0");
    engine.install_package("dd-slow");
    wait(engine, "script runs", 60, |m| {
        m.package_task
            .as_ref()
            .is_some_and(|t| t.task.log.as_str().contains("working 2"))
    });
}

fn state_of(base: &Path) -> String {
    inside(base, "cat /var/tmp/dd-done; dpkg-query -W -f '${db:Status-Abbrev}' dd-slow; dpkg --audit | wc -l")
}

/// "Stop" once killed dpkg together with the desktop.
#[test]
#[ignore = "needs root and an installed root filesystem; see docs/TESTING.md"]
fn stopping_linux_leaves_package_work_alone() {
    let (base, engine, _) = common::start();
    begin(&engine, &base);
    engine.stop_session();
    wait(&engine, "stopped", 60, |m| {
        m.session == SessionState::Stopped
    });
    assert!(
        engine.model().package_task.is_some(),
        "the installation goes on"
    );
    // Nothing may take the system away from under it either.
    let files = base.join("app/files");
    let helper = format!(
        "{h} root {f} {l} set-aside",
        h = base.join("lib/libdroiddesk_helper.so").display(),
        f = files.display(),
        l = base.join("lib").display()
    );
    assert!(!std::process::Command::new("su")
        .args(["-c", &helper])
        .status()
        .unwrap()
        .success());
    wait(&engine, "installed", 60, |m| m.package_task.is_none());
    assert_eq!(
        engine.model().notice.as_ref().map(|n| n.tone),
        Some(Tone::Success)
    );
    assert_eq!(state_of(&base), "1.0\nii 0\n");

    // The same for a package tool that the user started in a terminal.
    publish(&base, "2.0");
    engine.terminal_submit("apt-get install -y dd-slow");
    wait(&engine, "script runs", 60, |m| {
        m.terminal.log.as_str().contains("working 2")
    });
    engine.stop_session();
    wait(&engine, "stopped", 60, |m| {
        m.session == SessionState::Stopped
    });
    assert_eq!(state_of(&base), "2.0\nii 0\n");

    // Ctrl-C in the terminal ends other programs at once, and lets dpkg finish.
    publish(&base, "3.0");
    engine.terminal_submit("apt-get install -y dd-slow");
    wait(&engine, "script runs", 60, |m| {
        m.terminal.log.as_str().contains("3.0")
            && m.terminal.log.as_str().matches("working 2").count() == 2
    });
    engine.terminal_interrupt();
    wait(&engine, "terminal", 60, |m| !m.terminal.running);
    assert_eq!(state_of(&base), "3.0\nii 0\n");
    engine.terminal_submit("sleep 987");
    std::thread::sleep(Duration::from_millis(500));
    engine.terminal_interrupt();
    wait(&engine, "terminal", 5, |m| !m.terminal.running);
    assert_eq!(inside(&base, "pgrep -f 'sleep [9]87' | wc -l"), "0\n");
    withdraw(&base);
}

/// "Cancel" once claimed to have stopped an installation that went on, or cut it off.
#[test]
#[ignore = "needs root and an installed root filesystem; see docs/TESTING.md"]
fn cancelling_tells_what_really_happened() {
    let (base, engine, _) = common::start();
    begin(&engine, &base);
    engine.cancel_package_task();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        engine.model().package_task.is_some(),
        "dpkg finishes what it began"
    );
    wait(&engine, "ended", 60, |m| m.package_task.is_none());
    // Too late to cancel: it is installed, and the message says so.
    assert_eq!(
        engine
            .model()
            .notice
            .as_ref()
            .map(|n| (n.tone, n.text.contains("installed"))),
        Some((Tone::Success, true))
    );
    assert_eq!(state_of(&base), "1.0\nii 0\n");
    withdraw(&base);
}

/// An upgrade that was cut off once stayed broken while the app said "All packages updated".
#[test]
#[ignore = "needs root and an installed root filesystem; see docs/TESTING.md"]
fn an_interrupted_upgrade_is_repaired_or_reported() {
    let (base, engine, _) = common::start();
    begin(&engine, &base);
    wait(&engine, "installed", 60, |m| m.package_task.is_none());
    // What dpkg writes before it replaces the files of a package.
    const CUT_OFF: &str = "sed -i '/^Package: dd-slow$/,/^$/s/^Status: .*/Status: install reinstreq half-installed/' /var/lib/dpkg/status; rm -f /usr/share/dd-slow/version";
    inside(&base, CUT_OFF);
    engine.repair_packages();
    wait(&engine, "repaired", 120, |m| m.package_task.is_none());
    assert_eq!(
        engine.model().notice.as_ref().map(|n| n.tone),
        Some(Tone::Success)
    );
    assert_eq!(
        inside(
            &base,
            "cat /usr/share/dd-slow/version; dpkg --audit | wc -l"
        ),
        "1.0\n0\n"
    );

    // The package cannot be fetched: every message has to be a failure.
    inside(&base, CUT_OFF);
    inside(
        &base,
        "mv /var/tmp/dd-repo/dd-slow.deb /var/tmp/dd-kept.deb; apt-get clean",
    );
    engine.upgrade_all();
    wait(&engine, "ended", 600, |m| m.package_task.is_none());
    let notice = engine
        .model()
        .notice
        .as_ref()
        .map(|n| (n.tone, n.text.clone()))
        .unwrap();
    assert!(
        notice.0 == Tone::Error && notice.1.contains("dd-slow"),
        "{notice:?}"
    );
    wait(&engine, "shown", 20, |m| {
        m.store
            .incomplete
            .as_ref()
            .is_some_and(|i| i == &["dd-slow"])
    });
    inside(
        &base,
        "mv /var/tmp/dd-kept.deb /var/tmp/dd-repo/dd-slow.deb",
    );
    engine.repair_packages();
    wait(&engine, "repaired", 120, |m| {
        m.package_task.is_none() && m.store.incomplete.is_none()
    });
    withdraw(&base);
}

/// Android ends apps at any time. The desktop of root goes on, but once the app did not know it any
/// more: the next start failed and took the session with all open documents along.
#[test]
#[ignore = "needs root, an installed root filesystem and a display; see docs/TESTING.md"]
fn the_desktop_is_found_again_after_the_app_ended() {
    let (base, first, _) = common::start();
    first.start_session();
    // The app looks for sessions whenever it comes to the foreground, also in the middle of a start.
    for _ in 0..60 {
        first.refresh();
        std::thread::sleep(Duration::from_millis(15));
    }
    wait(&first, "desktop running", 60, |m| {
        m.session == SessionState::Running
    });
    let programs = || {
        inside(&base, "ps -C xfce4-session,xfwm4 -o stat=,pid= | grep -v ^Z | awk '{print $2}' | tr '\\n' ' '")
    };
    let before = programs();
    assert_eq!(before.split_whitespace().count(), 2, "{before}");

    // A new process of the app knows nothing of the first one.
    let (_, second, launched) = common::start();
    wait(&second, "found", 30, |m| m.session == SessionState::Running);
    second.start_session();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        (second.model().session, programs()),
        (SessionState::Running, before)
    );
    drop(launched);
    second.stop_session();
    wait(&second, "stopped", 60, |m| {
        m.session == SessionState::Stopped
    });
    assert_eq!(programs(), "");

    // Traces of a session that is gone, for example after a restart of the phone.
    std::fs::write(base.join("app/files/tmp/chroot-session.pid"), "999999").unwrap();
    let (_, third, _) = common::start();
    wait(&third, "looked", 30, |m| m.desktop.is_some());
    assert_eq!(third.model().session, SessionState::Stopped);
    third.start_session();
    wait(&third, "desktop running", 60, |m| {
        m.session == SessionState::Running
    });
    third.stop_session();
    wait(&third, "stopped", 60, |m| {
        m.session == SessionState::Stopped
    });
}
