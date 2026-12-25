// SPDX-License-Identifier: GPL-3.0-only
//! Alone in its file, because it changes `PATH` for the whole process.
mod common;
use common::HostPlatform;
use droiddesk_core::{DesktopEnv, Distro};
use droiddesk_runtime::{http::Http, Engine};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The user chose the rooted system. If root is refused then, the other system must not take its
/// place without a word, and the question can be asked again.
#[test]
fn a_refusal_is_told_and_can_be_changed() {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().to_owned();
    std::fs::create_dir_all(base.join("app/files")).unwrap();
    std::fs::create_dir_all(base.join("app/cache")).unwrap();
    std::fs::create_dir(base.join("bin")).unwrap();
    let su = base.join("bin/su");
    std::fs::write(
        &su,
        format!(
            "#!/bin/sh\necho asked >> {}/asked\nexit 13\n",
            base.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&su, PermissionsExt::from_mode(0o755)).unwrap();
    std::env::set_var(
        "PATH",
        format!("{}:/usr/bin:/bin", base.join("bin").display()),
    );
    let asked = || {
        std::fs::read_to_string(base.join("asked"))
            .unwrap_or_default()
            .lines()
            .count()
    };

    let engine = Engine::new(
        Arc::new(HostPlatform {
            base: base.clone(),
            launched: Default::default(),
        }),
        Http::new(),
    );
    engine.probe_root();
    until("probed", || engine.model().root.is_some());
    assert!(engine.model().root == Some(false) && engine.model().root_refused);
    assert_eq!(asked(), 1);

    engine.start_setup(true, Distro::Ubuntu, DesktopEnv::Xfce4);
    until("setup ended", || engine.model().setup_error.is_some());
    let error = engine.model().setup_error.clone().unwrap();
    assert!(error.contains("Root access was refused"), "{error}");
    assert_eq!(asked(), 2, "the choice of root asks once more");
    assert!(
        !base.join("app/files/usr").exists() && !base.join("app/files/rootfs").exists(),
        "nothing was installed"
    );
    engine.dismiss_setup();

    engine.ask_root_again();
    until("asked again", || {
        asked() == 3 && engine.model().root.is_some()
    });
    assert!(engine.model().root_refused);
}
