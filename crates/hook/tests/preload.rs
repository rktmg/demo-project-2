// SPDX-License-Identifier: GPL-3.0-only
//! Loads the real library into real programs.
use std::path::{Path, PathBuf};
use std::process::Command;

fn library() -> PathBuf {
    // target/<profile>/deps/preload-xxxx -> target/<profile>/libdroiddesk_hook.so
    let exe = std::env::current_exe().unwrap();
    let deps = exe.parent().unwrap();
    [
        deps.join("libdroiddesk_hook.so"),
        deps.parent().unwrap().join("libdroiddesk_hook.so"),
    ]
    .into_iter()
    .find(|p| p.exists())
    .expect("cdylib is built together with the tests")
}

struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for d in [
            "files/usr/etc",
            "files/usr/bin",
            "files/tmp/.X11-unix",
            "files/home",
        ] {
            std::fs::create_dir_all(dir.path().join(d)).unwrap();
        }
        Self { dir }
    }
    fn files(&self) -> PathBuf {
        self.dir.path().join("files")
    }
    fn run(&self, program: &str, args: &[&str]) -> String {
        let out = Command::new(program)
            .args(args)
            .env("LD_PRELOAD", library())
            .env("DROIDDESK_PREFIX", self.files().join("usr"))
            .env("TMPDIR", self.files().join("tmp"))
            .current_dir(self.files())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{program} {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

const TERMUX: &str = "/data/data/com.termux/files/usr";

fn read(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn file_operations_are_redirected() {
    let w = World::new();
    std::fs::write(w.files().join("usr/etc/motd"), "hello\n").unwrap();
    assert_eq!(w.run("cat", &[&format!("{TERMUX}/etc/motd")]), "hello\n");
    w.run("cp", &["usr/etc/motd", &format!("{TERMUX}/etc/copy")]);
    assert_eq!(read(w.files().join("usr/etc/copy")), "hello\n");
    w.run("mkdir", &[&format!("{TERMUX}/share")]);
    assert!(w.files().join("usr/share").is_dir());
    w.run(
        "ln",
        &[
            "-s",
            &format!("{TERMUX}/etc/motd"),
            &format!("{TERMUX}/etc/link"),
        ],
    );
    assert_eq!(
        std::fs::read_link(w.files().join("usr/etc/link")).unwrap(),
        w.files().join("usr/etc/motd")
    );
    w.run(
        "mv",
        &[
            &format!("{TERMUX}/etc/copy"),
            &format!("{TERMUX}/etc/moved"),
        ],
    );
    w.run("unlink", &[&format!("{TERMUX}/etc/moved")]);
    assert!(!w.files().join("usr/etc/moved").exists());
    w.run("touch", &["/data/data/com.termux/files/home/f"]);
    assert!(w.files().join("home/f").exists());
}

#[test]
fn created_files_get_the_requested_mode() {
    // Exercises the variadic third argument of open(2).
    let w = World::new();
    w.run("sh", &["-c", &format!("umask 027; : > {TERMUX}/etc/new")]);
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(w.files().join("usr/etc/new"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o640);
}

const CLIENT: &str = "DROIDDESK_TEST_X11_CLIENT";

#[test]
fn x11_clients_reach_the_embedded_socket() {
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    if std::env::var_os(CLIENT).is_some() {
        // Second instance of this test program, running with the hook preloaded.
        let mut reply = String::new();
        UnixStream::connect("/tmp/.X11-unix/X0")
            .unwrap()
            .read_to_string(&mut reply)
            .unwrap();
        assert_eq!(reply, "xserver");
        // Unrelated sockets keep their address.
        assert!(UnixStream::connect("/run/droiddesk-no-such-socket").is_err());
        return;
    }
    let w = World::new();
    let listener = UnixListener::bind(w.files().join("tmp/.X11-unix/X0")).unwrap();
    let server =
        std::thread::spawn(move || listener.accept().unwrap().0.write_all(b"xserver").unwrap());
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "x11_clients_reach_the_embedded_socket"])
        .env(CLIENT, "1")
        .env("LD_PRELOAD", library())
        .env("DROIDDESK_PREFIX", w.files().join("usr"))
        .env("TMPDIR", w.files().join("tmp"))
        .status()
        .unwrap();
    assert!(status.success());
    server.join().unwrap();
}
