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
