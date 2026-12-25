// SPDX-License-Identifier: GPL-3.0-only
//! Runs the real program in a make-believe Termux whose tools write down how they were called.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Fake {
    _dir: tempfile::TempDir,
    prefix: PathBuf,
    home: PathBuf,
}

fn tool(prefix: &Path, name: &str, body: &str) {
    let file = prefix.join("bin").join(name);
    let log = prefix.join("calls.log");
    fs::write(
        &file,
        format!(
            "#!/bin/sh\necho \"{name} $*\" >> '{}'\n{body}\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
}

impl Fake {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (prefix, home) = (dir.path().join("usr"), dir.path().join("home"));
        for d in [prefix.join("bin"), prefix.join("tmp"), home.clone()] {
            fs::create_dir_all(d).unwrap();
        }
        for name in ["apt-get", "pulseaudio", "pactl", "vncserver", "xfdesktop"] {
            tool(&prefix, name, "");
        }
        tool(&prefix, "vncpasswd", "read p; printf 'hash-of-%s' \"$p\"");
        let root = prefix.join("var/lib/proot-distro/installed-rootfs/ubuntu");
        let apps = root.join("usr/share/applications");
        tool(&prefix, "proot-distro", &format!("[ \"$1\" = install ] && mkdir -p '{0}' '{1}/etc' && echo 'root:x:0:0::/root:/bin/sh' > '{1}/etc/passwd' && printf '[Desktop Entry]\\nName=GIMP\\nExec=gimp %%U\\n' > '{0}/gimp.desktop'\ncase \"$*\" in *broken*) echo boom; exit 3;; esac\nexit 0", apps.display(), root.display()));
        Self {
            _dir: dir,
            prefix,
            home,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_droiddesk"))
            .args(args)
            .env("PREFIX", &self.prefix)
            .env("HOME", &self.home)
            .env("TMPDIR", self.prefix.join("tmp"))
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(
            o.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn calls(&self) -> String {
        let log = self.prefix.join("calls.log");
        let text = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(log);
        text
    }
}

#[test]
fn setup_container_menu_and_vnc() {
    let f = Fake::new();
    let out = f.ok(&["setup", "--yes", "--user", "maya", "--vnc"]);
    let calls = f.calls();
    let install = |p: &str| format!("Dpkg::Options::=--force-confold install -y {p}\n");
    for p in [
        "x11-repo",
        "termux-x11-nightly",
        "xfce4",
        "firefox",
        "tigervnc",
    ] {
        assert!(calls.contains(&install(p)), "{p}\n{calls}");
    }
    assert!(calls.contains("proot-distro install ubuntu\n"));
    assert!(calls.contains("useradd -m -s /bin/bash -G sudo maya\n"));
    let root = f
        .prefix
        .join("var/lib/proot-distro/installed-rootfs/ubuntu");
    assert_eq!(
        fs::read_to_string(root.join("etc/sudoers.d/proot-compat")).unwrap(),
        "Defaults !requiretty\nmaya ALL=(ALL) NOPASSWD: ALL\n"
    );

    // Container apps appear in the menu and lead back to this program.
    let own = f.prefix.join("bin/droiddesk");
    assert!(own.is_file());
    let entry = fs::read_to_string(
        f.home
            .join(".local/share/applications/proot-bridge/proot-gimp.desktop"),
    )
    .unwrap();
    assert!(
        entry.contains(&format!("Exec={} run gimp\n", own.display()))
            && entry.contains("Name=[P] GIMP"),
        "{entry}"
    );
    assert!(f
        .home
        .join(".config/autostart/xfce-first-run.desktop")
        .is_file());
    assert!(f.home.join("Desktop/Linux-Container.desktop").is_file());

    // A generated password is shown once, stored hashed and private, and only local clients may connect.
    let password = out
        .lines()
        .find_map(|l| l.trim().strip_prefix("VNC password: "))
        .unwrap()
        .to_owned();
    let file = f.home.join(".vnc/passwd");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("hash-of-{password}")
    );
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read_link(f.home.join(".vnc/xstartup")).unwrap(), own);
    f.ok(&["vnc"]);
    let calls = f.calls();
    assert!(
        calls.contains("vncserver -localhost yes -geometry 1280x720 -depth 24 :1\n"),
        "{calls}"
    );

    f.ok(&["run", "gimp"]);
    let calls = f.calls();
    assert!(
        calls.contains("login ubuntu --user root")
            && calls.trim_end().ends_with("dbus-run-session -- gimp"),
        "{calls}"
    );
    assert!(!f.run(&["run", "../../etc/passwd"]).status.success());

    // Repeating setup keeps the choices and does not download the container again.
    f.ok(&["setup", "--yes", "--no-vnc"]);
    let calls = f.calls();
    assert!(
        !calls.contains("proot-distro install") && calls.contains("login ubuntu"),
        "{calls}"
    );
    assert!(f.run(&["vnc"]).status.success(), "VNC stays set up");
}

#[test]
fn failing_container_app_reports_its_output() {
    let f = Fake::new();
    f.ok(&["setup", "--yes"]);
    let apps = f
        .prefix
        .join("var/lib/proot-distro/installed-rootfs/ubuntu/usr/share/applications");
    fs::write(
        apps.join("broken.desktop"),
        "[Desktop Entry]\nName=B\nExec=broken\n",
    )
    .unwrap();
    let o = f.run(&["run", "broken"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("boom"));
    assert_eq!(
        fs::read_to_string(f.prefix.join("tmp/proot-broken.log")).unwrap(),
        "boom\n"
    );
}

#[test]
fn stops_when_the_desktop_cannot_be_installed() {
    let f = Fake::new();
    tool(
        &f.prefix,
        "apt-get",
        "case \"$*\" in *'-y mate') echo 'no such package'; exit 100;; esac",
    );
    let o = f.run(&["setup", "--yes", "--desktop", "mate", "--container", "none"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("no such package"));
    // An optional package only gets mentioned.
    tool(
        &f.prefix,
        "apt-get",
        "case \"$*\" in *code-oss) exit 100;; esac",
    );
    let out = f.ok(&["setup", "--yes", "--desktop", "mate", "--container", "none"]);
    assert!(out.contains("Not installed: code-oss"), "{out}");
    let o = f.run(&["shell"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("no container"));
}

#[test]
fn outside_termux() {
    let o = Command::new(env!("CARGO_BIN_EXE_droiddesk"))
        .arg("start")
        .env("PREFIX", "/nonexistent")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&o.stderr).contains("inside the Termux app"));
    let o = Command::new(env!("CARGO_BIN_EXE_droiddesk"))
        .output()
        .unwrap();
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains("droiddesk pi"));
}
