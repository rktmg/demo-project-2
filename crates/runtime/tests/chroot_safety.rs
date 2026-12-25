// SPDX-License-Identifier: GPL-3.0-only
//! Things that must never harm the user's Linux system. Runs against the system that
//! `chroot_e2e` installed (see `docs/TESTING.md`) and leaves it as it was.
mod common;

use common::{inside, wait};
use droiddesk_core::{DesktopEnv, Distro};
use droiddesk_runtime::State;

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
        wait(&engine, "asks", 60, |m| m.setup_question.is_some() || m.setup_error.is_some());
        engine.answer_setup(false);
    }
    let files: Vec<_> = std::fs::read_dir(base.join("app/files")).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
    assert!(!files.iter().any(|f| f.contains("previous") || f.contains("staging")), "{files:?}");
    let helper = format!("{} -c 'mv {r}/etc.lost {r}/etc && chmod 755 {r}'", "su", r = root.display());
    assert!(std::process::Command::new("sh").arg("-c").arg(helper).status().unwrap().success());
    assert_eq!(inside(&base, "cat /root/thesis; rm /root/thesis"), "important\n");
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
