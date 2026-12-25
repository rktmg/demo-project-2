// SPDX-License-Identifier: GPL-3.0-only
//! The complete life of an installation, with a real Ubuntu in a real PRoot. Nothing is imitated but
//! the phone around it. It downloads several hundred megabytes, so it runs only on request; see
//! "With a real Ubuntu" in docs/TESTING.md.
use std::path::PathBuf;
use std::process::Command;

/// Folder with `lib` and `assets`, and an X server's socket in `app/files/tmp/.X11-unix/X0`.
fn base() -> PathBuf {
    std::env::var_os("DROIDDESK_LIVE")
        .expect("set DROIDDESK_LIVE to a prepared folder")
        .into()
}

fn console(commands: &[&str]) -> String {
    // Beside the folder of this test.
    let me = std::env::current_exe().unwrap();
    let program = me.ancestors().nth(2).unwrap().join("examples/console");
    let out = Command::new(program)
        .arg(base())
        .args(commands)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    print!("{text}{}", String::from_utf8_lossy(&out.stderr));
    text
}

fn programs_left() -> usize {
    let mark = format!(
        "DROIDDESK_UBUNTU={}",
        base().join("app/files/ubuntu").display()
    );
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter(|e| {
            std::fs::read(e.path().join("environ"))
                .is_ok_and(|env| env.split(|b| *b == 0).any(|v| v == mark.as_bytes()))
        })
        .count()
}

#[test]
#[ignore = "needs a prepared folder, network and time"]
fn from_nothing_to_a_desktop_and_back() {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let field = |name: &str| {
        let line = status.lines().find_map(|l| l.strip_prefix(name)).unwrap();
        line.split_whitespace().next().unwrap().to_owned()
    };
    assert_ne!(field("Uid:"), "0", "run it as an ordinary user");
    assert_eq!(field("CapEff:"), "0000000000000000", "without privileges");
    let desktop = std::env::var("DROIDDESK_DESKTOP").unwrap_or("xfce4".into());

    // Cancelled, killed, and continued.
    let t = console(&["setup-for", &desktop, "3000", "cancel-setup", "state"]);
    assert!(t.contains("Installation cancelled"));
    console(&["setup-for", &desktop, "15000", "die"]);
    let t = console(&["setup", &desktop, "state"]);
    assert!(t.contains("setup: done true, error None"));
    assert!(t.contains("half installed false"));

    let t = console(&[
        "start",
        "sleep",
        "3000",
        "term",
        "/usr/local/bin/droiddesk-launch com.android.chrome; id -u; dpkg --audit | wc -l",
        "die",
    ]);
    assert!(t.contains("start: Running"));
    assert!(t.contains("ANDROID: open app com.android.chrome"));
    assert!(t.contains("\n0\n0\n"), "root inside, and no broken package");
    // The desktop outlived the app, is found again and ends completely.
    let t = console(&["state", "restart", "sleep", "2000", "stop"]);
    assert!(t.contains("session Running") && t.contains("stop: Stopped"));
    assert_eq!(programs_left(), 0);

    let t = console(&[
        "install",
        "htop",
        "term",
        "htop --version",
        "remove",
        "htop",
    ]);
    assert!(t.contains("Htop installed") && t.contains("Htop removed"));

    // Names, permissions and imitated hard links come back.
    let make = "cd; mkdir -m 700 -p .k; echo k > .k/id; ln .k/id .k/two; printf x > $'caf\\xe9'";
    let look = "cd; stat -c '%a %h %F' .k .k/id; ls | grep -c caf";
    let t = console(&[
        "term",
        make,
        "snapshot",
        "term",
        "rm -rf /root/.k /root/caf*",
        "restore",
        "term",
        look,
    ]);
    assert!(t.contains("Snapshot restored"));
    assert!(t.contains("700 2 directory\n644 2 regular file\n1\n"));
    assert_eq!(programs_left(), 0);
}
