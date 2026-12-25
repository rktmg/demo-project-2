// SPDX-License-Identifier: GPL-3.0-only
//! Trust decisions: input validation, archive path checks, peer credentials, hashes and `su`.
#![forbid(unsafe_code)]

pub mod su;

use droiddesk_core::{Error, IoContext, Result};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::fd::AsFd;
use std::path::{Component, Path, PathBuf};

/// Debian package name as accepted by the package store.
pub fn is_safe_package_name(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=128).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'+' | b'.' | b'-')
        })
}

/// Android application id, as sent over the launcher socket.
pub fn is_safe_android_package(name: &str) -> bool {
    (1..=255).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))
}

/// Icon or desktop-file id used to build file names and URLs.
pub fn is_safe_icon_name(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'+' | b'-'))
}

/// `apt-cache search` pattern typed by the user.
pub fn is_safe_search(query: &str) -> bool {
    query.len() <= 60
        && query
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'_' | b' ' | b'-'))
}

/// `DroidDesk-YYYYMMDD-HHMMSS.tar.gz`, or `.zip` from earlier versions
pub fn is_snapshot_name(name: &str) -> bool {
    let rest = name.strip_prefix("DroidDesk-").unwrap_or_default();
    rest.strip_suffix(".tar.gz")
        .or_else(|| rest.strip_suffix(".zip"))
        .is_some_and(is_stamp)
}

/// `YYYYMMDD-HHMMSS`
pub fn is_stamp(stamp: &str) -> bool {
    stamp.len() == 15
        && stamp.bytes().enumerate().all(|(i, c)| {
            if i == 8 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// Joins an archive entry onto `root`, refusing absolute paths and `..`.
pub fn safe_join(root: &Path, entry: &str) -> Result<PathBuf> {
    safe_join_path(root, Path::new(entry))
}

/// The same for names that need not be text.
pub fn safe_join_path(root: &Path, entry: &Path) -> Result<PathBuf> {
    let mut out = root.to_path_buf();
    let mut pushed = false;
    for part in entry.components() {
        match part {
            Component::Normal(p) => {
                out.push(p);
                pushed = true;
            }
            Component::CurDir => {}
            _ => {
                return Err(Error::Invalid(format!(
                    "archive entry escapes the target directory: {}",
                    entry.display()
                )))
            }
        }
    }
    if entry.as_os_str().as_encoded_bytes().contains(&0) || !pushed {
        return Err(Error::Invalid(format!("invalid archive entry: {entry:?}")));
    }
    Ok(out)
}

/// Refuses to write below `root` through a symlink that an archive created earlier.
pub fn ensure_no_symlink_parents(root: &Path, target: &Path) -> Result<()> {
    let relative = target
        .strip_prefix(root)
        .map_err(|_| Error::Invalid("target outside of root".into()))?;
    let mut current = root.to_path_buf();
    let Some(parent) = relative.parent() else {
        return Ok(());
    };
    for part in parent.components() {
        current.push(part);
        if std::fs::symlink_metadata(&current).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(Error::Invalid(format!(
                "archive writes through a symlink: {}",
                current.display()
            )));
        }
    }
    Ok(())
}

/// SHA-256 of data that arrives in pieces.
#[derive(Clone, Default)]
pub struct Hasher(Sha256);

impl Hasher {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }
    pub fn finish(self) -> String {
        hex(&self.0.finalize())
    }
}

impl std::io::Write for Hasher {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.update(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path).context(format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf).context("read")?;
        if n == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buf[..n]);
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// Finds the newest file in `sha256sum` output whose name is `start`, an optional point release
/// such as `.5`, and `end`. Returns its name and digest.
pub fn newest_in_checksums(list: &str, start: &str, end: &str) -> Option<(String, String)> {
    list.lines()
        .filter_map(|line| {
            let (sum, name) = line.split_once(char::is_whitespace)?;
            let name = name.trim_start_matches([' ', '*']).trim_end();
            let name = name.rsplit('/').next()?;
            let point = name.strip_prefix(start)?.strip_suffix(end)?;
            let point = if point.is_empty() {
                0
            } else {
                point.strip_prefix('.')?.parse::<u32>().ok()?
            };
            (sum.len() == 64 && sum.bytes().all(|c| c.is_ascii_hexdigit()))
                .then(|| (point, name.to_owned(), sum.to_ascii_lowercase()))
        })
        .max_by_key(|(point, ..)| *point)
        .map(|(_, name, sum)| (name, sum))
}

/// Who is on the other end of a Unix socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    pub uid: u32,
    pub pid: i32,
}

pub fn peer(socket: impl AsFd) -> Result<Peer> {
    let cred = rustix::net::sockopt::socket_peercred(socket)
        .map_err(|e| Error::io("SO_PEERCRED", e.into()))?;
    Ok(Peer {
        uid: cred.uid.as_raw(),
        pid: cred.pid.as_raw_nonzero().get(),
    })
}

/// The app's own processes always; root only when the chroot runtime is in use.
///
/// The Flutter release accepted launch requests from every app on the device, because an
/// abstract socket has no file permissions. The kernel-provided uid closes that hole.
pub fn is_trusted_peer(peer: Peer, own_uid: u32, allow_root: bool) -> bool {
    peer.uid == own_uid || (allow_root && peer.uid == 0)
}

pub fn own_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        for ok in ["xfce4", "libc++", "g++-14", "a", "0ad"] {
            assert!(is_safe_package_name(ok), "{ok}");
        }
        for bad in [
            "",
            "-y",
            "Firefox",
            "a b",
            "a;id",
            "--root=/",
            "a/b",
            &"a".repeat(129),
        ] {
            assert!(!is_safe_package_name(bad), "{bad}");
        }
    }

    #[test]
    fn other_names() {
        assert!(is_safe_android_package("com.android.chrome"));
        assert!(!is_safe_android_package("com.x/;reboot"));
        assert!(
            is_safe_icon_name("org.xfce.terminal")
                && !is_safe_icon_name("../x")
                && !is_safe_icon_name("..")
        );
        assert!(is_safe_search("libre office") && !is_safe_search("x'; id"));
        assert!(
            is_snapshot_name("DroidDesk-20260801-101112.zip")
                && is_snapshot_name("DroidDesk-20260801-101112.tar.gz")
        );
        assert!(
            !is_snapshot_name("DroidDesk-20260801-101112.tar")
                && !is_snapshot_name("20260801-101112.zip")
        );
        assert!(
            !is_snapshot_name("DroidDesk-20260801-101112.zip/../x")
                && !is_snapshot_name("DroidDesk-2026080-1101112.zip")
        );
    }

    #[test]
    fn archive_entries_stay_inside() {
        let root = Path::new("/r");
        assert_eq!(
            safe_join(root, "./usr/bin/x").unwrap(),
            Path::new("/r/usr/bin/x")
        );
        for bad in ["../x", "/etc/passwd", "a/../../b", "", "."] {
            assert!(safe_join(root, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn symlinked_parents_are_refused() {
        let d = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/tmp", d.path().join("evil")).unwrap();
        assert!(ensure_no_symlink_parents(d.path(), &d.path().join("evil/x")).is_err());
        assert!(ensure_no_symlink_parents(d.path(), &d.path().join("good/x")).is_ok());
    }

    #[test]
    fn checksums() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let line = |c: &str, name: &str| format!("{} *{name}\n", c.repeat(64));
        let list = [
            line("b", "base-24.04.10-arm64.tar.gz"),
            line("A", "base-24.04.9-arm64.tar.gz"),
            line("c", "base-24.04.11-armhf.tar.gz"),
            line("d", "base-24.04.x-arm64.tar.gz"),
            format!("{} *base-24.04.12-arm64.tar.gz\n", "short"),
        ]
        .concat();
        let newest = newest_in_checksums(&list, "base-24.04", "-arm64.tar.gz");
        assert_eq!(
            newest,
            Some(("base-24.04.10-arm64.tar.gz".into(), "b".repeat(64)))
        );
        assert_eq!(
            newest_in_checksums(
                &line("e", "kali-minimal-arm64.tar.xz"),
                "kali-minimal",
                "-arm64.tar.xz"
            )
            .unwrap()
            .0,
            "kali-minimal-arm64.tar.xz"
        );
        assert_eq!(newest_in_checksums(&list, "missing", "-arm64.tar.gz"), None);
    }

    #[test]
    fn peer_credentials_identify_ourselves() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        let p = peer(&a).unwrap();
        assert_eq!(p.uid, own_uid());
        assert!(is_trusted_peer(p, own_uid(), false));
        let stranger = Peer {
            uid: 10_999,
            pid: 1,
        };
        assert!(!is_trusted_peer(stranger, 10_123, true));
        assert!(!is_trusted_peer(Peer { uid: 0, pid: 1 }, 10_123, false));
        assert!(is_trusted_peer(Peer { uid: 0, pid: 1 }, 10_123, true));
    }
}
