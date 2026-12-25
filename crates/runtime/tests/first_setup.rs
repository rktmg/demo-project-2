// SPDX-License-Identifier: GPL-3.0-only
//! Alone in its file, because it changes `PATH` for the whole process.
mod common;
use common::HostPlatform;
use droiddesk_runtime::{http::Http, Engine};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The root helper binds the folder of the display into the system before the first package command.
/// Version 2.1.0 had only the X server create it, which starts after the setup. So on a phone that
/// never had DroidDesk, the setup with root always failed.
#[test]
fn the_helper_finds_its_folders_before_the_first_desktop() {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().to_owned();
    // Something at the place of the system, so that the app asks root about it.
    for dir in ["app/files/rootfs/etc", "app/cache", "bin"] {
        std::fs::create_dir_all(base.join(dir)).unwrap();
    }
    let (su, seen) = (base.join("bin/su"), base.join("seen"));
    // Grants root, and for the helper only notes what is there when it is called.
    let script = format!(
        "#!/bin/sh\ncase \"$2\" in 'id -u') echo 0;; *) ls -d {0}/app/files/tmp/.X11-unix >> {1} 2>&1; echo absent;; esac\n",
        base.display(),
        seen.display()
    );
    std::fs::write(&su, script).unwrap();
    std::fs::set_permissions(&su, PermissionsExt::from_mode(0o755)).unwrap();
    std::env::set_var(
        "PATH",
        format!("{}:/usr/bin:/bin", base.join("bin").display()),
    );

    let platform = HostPlatform {
        base: base.clone(),
        launched: Default::default(),
    };
    let engine = Engine::new(Arc::new(platform), Http::new());
    engine.launch(false);
    common::wait(&engine, "looked", 20, |m| m.root == Some(true));
    let start = Instant::now();
    while !seen.exists() && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(200));
    let dir = base.join("app/files/tmp/.X11-unix");
    let text = std::fs::read_to_string(&seen).expect("the helper was called");
    assert!(
        text.lines().all(|l| l == dir.display().to_string()),
        "{text}"
    );
    assert_eq!(
        std::fs::metadata(&dir).unwrap().uid(),
        droiddesk_security::own_uid(),
        "the X server of the app has to write there"
    );
}
