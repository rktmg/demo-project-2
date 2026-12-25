// SPDX-License-Identifier: GPL-3.0-only
//! Unpacking Ubuntu's image and preparing it for life in an Android app.
//!
//! Everything belongs to the app's own user. Owners in the image are ignored; PRoot shows root as
//! the owner of all files. Device nodes are left out, because `/dev` is Android's own.
use crate::aside::{self, State};
use droiddesk_core::{fsutil, AppPaths, Error, IoContext, Progress, Result};
use droiddesk_security as security;
use std::fs;
use std::io::{BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

/// Program inside Ubuntu that asks the Android side to open an app.
pub const LAUNCH_CLIENT: &str = "/usr/local/bin/droiddesk-launch";

pub fn is_ready(root: &Path) -> bool {
    // Links such as `bin` may point to an absolute path, which means something else out here.
    root.join("etc/os-release").symlink_metadata().is_ok()
        && root.join("usr/bin/env").exists()
        && root.join("var/lib/dpkg/status").exists()
}

/// Counts consumed bytes, which is the only progress a compressed tar offers.
struct Counting<R> {
    inner: R,
    done: std::rc::Rc<std::cell::Cell<u64>>,
}
impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.done.set(self.done.get() + n as u64);
        Ok(n)
    }
}

/// Opens a `.tar.gz`. The second argument of `work` tells how far it is, 0..=1.
fn read_image(
    archive: &Path,
    work: impl FnOnce(&mut dyn Read, &dyn Fn() -> f32) -> Result<()>,
) -> Result<()> {
    let file = fs::File::open(archive).context(format!("open {}", archive.display()))?;
    let total = file.metadata().context("stat archive")?.len().max(1);
    let done = std::rc::Rc::new(std::cell::Cell::new(0));
    let source = Counting {
        inner: file,
        done: done.clone(),
    };
    let source = BufReader::with_capacity(256 * 1024, source);
    let position = || done.get() as f32 / total as f32;
    work(&mut flate2::bufread::MultiGzDecoder::new(source), &position)
}

/// Unpacks the image into `root`. Refuses if anything is there already: it may be the user's Linux
/// system, however damaged it looks. Until everything is unpacked, `root` does not exist.
pub fn extract(archive: &Path, root: &Path, progress: &dyn Progress) -> Result<()> {
    assert_free(root)?;
    let staging = root.with_file_name("ubuntu-staging");
    fsutil::remove_any(&staging)?;
    fs::create_dir_all(&staging).context("create staging directory")?;
    read_image(archive, |reader, position| {
        let mut shown = 0;
        let mut report = |_: &Path| {
            let percent = (position() * 100.0) as u32;
            if percent != shown {
                shown = percent;
                progress.step(position(), &format!("Unpacking Ubuntu: {percent}%"));
            }
        };
        unpack(reader, &staging, &mut report)
    })?;
    if !is_ready(&staging) {
        return Err(Error::Invalid(
            "the archive does not contain a Linux system".into(),
        ));
    }
    // Once more, the extraction took a while. `rename` itself only replaces an empty folder.
    assert_free(root)?;
    fs::rename(&staging, root).context("activate the Linux system")?;
    root.parent().map_or(Ok(()), fsutil::sync_dir)
}

fn assert_free(root: &Path) -> Result<()> {
    match aside::state(root, is_ready)? {
        State::Absent => Ok(()),
        _ => Err(Error::NotReady(
            "there is a Linux system already; nothing was changed".into(),
        )),
    }
}

fn unpack(reader: impl Read, root: &Path, report: &mut dyn FnMut(&Path)) -> Result<()> {
    let mut archive = tar::Archive::new(reader);
    let mut dir_modes: Vec<(PathBuf, u32)> = vec![];
    for entry in archive.entries().context("read archive")? {
        let mut entry = entry.context("read archive entry")?;
        let name = entry.path().context("entry name")?.into_owned();
        if name.components().all(|c| matches!(c, Component::CurDir)) {
            continue;
        }
        let out = security::safe_join_path(root, &name)?;
        security::ensure_no_symlink_parents(root, &out)?;
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).context(format!("create {}", parent.display()))?;
        }
        report(&name);
        // The app has no power over its own files beyond their mode, so it needs its share.
        let mode = entry.header().mode().unwrap_or(0o644) & 0o777;
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&out).context(format!("create {}", out.display()))?;
            dir_modes.push((out, mode | 0o700));
            continue;
        }
        if kind.is_symlink() || kind.is_hard_link() {
            let link = entry
                .link_name()
                .context("link name")?
                .ok_or_else(|| Error::Invalid("link without target".into()))?;
            fsutil::remove_any(&out)?;
            if kind.is_symlink() {
                std::os::unix::fs::symlink(&link, &out)
                    .context(format!("link {}", out.display()))?;
            } else {
                let target = security::safe_join_path(root, &link)?;
                security::ensure_no_symlink_parents(root, &target)?;
                if !fs::symlink_metadata(&target).is_ok_and(|m| m.is_file()) {
                    return Err(Error::Invalid(format!(
                        "link to nothing: {}",
                        name.display()
                    )));
                }
                // Android forbids second names of a file in the storage of an app.
                fs::copy(&target, &out).context(format!("copy to {}", out.display()))?;
            }
        } else if kind.is_file() || kind.is_contiguous() || kind.is_gnu_sparse() {
            fsutil::remove_any(&out)?;
            let mut file = fs::File::create(&out).context(format!("create {}", out.display()))?;
            std::io::copy(&mut entry, &mut file).context(format!("extract {}", out.display()))?;
            fs::set_permissions(&out, fs::Permissions::from_mode(mode | 0o600))
                .context(format!("chmod {}", out.display()))?;
        }
    }
    for (dir, mode) in dir_modes.into_iter().rev() {
        fs::set_permissions(&dir, fs::Permissions::from_mode(mode))
            .context(format!("chmod {}", dir.display()))?;
    }
    Ok(())
}

/// Writes a file of the system. A link in its place is replaced, not followed.
pub fn put(root: &Path, name: &str, content: impl AsRef<[u8]>, mode: u32) -> Result<()> {
    let path = security::safe_join(root, name.trim_start_matches('/'))?;
    security::ensure_no_symlink_parents(root, &path)?;
    let content = content.as_ref();
    let same = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
        && fs::read(&path).is_ok_and(|old| old == content);
    if !same {
        fsutil::write_atomic(&path, content)?;
    }
    fsutil::set_mode(&path, mode)
}

/// Settings that Ubuntu needs inside an app. Repeated before each start; changes only what differs.
/// `dns` are the name servers of the phone's network.
pub fn configure(paths: &AppPaths, dns: &[String]) -> Result<()> {
    let root = &paths.ubuntu();
    crate::snapshot::recover_home(&paths.home())?;
    for dir in ["dev", "proc", "sys", "run", "tmp", "root", "usr/local/bin"] {
        let dir = root.join(dir);
        if !fsutil::lexists(&dir) {
            fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
        }
    }
    for (name, text, mode) in [
        ("etc/hostname", "droiddesk\n", 0o644),
        (
            "etc/hosts",
            "127.0.0.1   localhost\n127.0.0.1   droiddesk\n::1         localhost ip6-localhost ip6-loopback\n",
            0o644,
        ),
        // There is one user only, so apt cannot change to another one.
        (
            "etc/apt/apt.conf.d/99-droiddesk",
            "APT::Sandbox::User \"root\";\nAcquire::Retries \"3\";\nAcquire::http::Timeout \"30\";\nAcquire::https::Timeout \"30\";\nDPkg::Lock::Timeout \"60\";\n",
            0o644,
        ),
        // Recommended packages would triple the size of a desktop.
        (
            "etc/apt/apt.conf.d/98-droiddesk-minimal",
            "APT::Install-Recommends \"false\";\n",
            0o644,
        ),
        // The desktop starts the sound server. A second one would have no way to the loudspeaker.
        (
            "etc/pulse/client.conf.d/droiddesk.conf",
            "autospawn = no\n",
            0o644,
        ),
        // Nothing here is started like at the start of a computer. 101 means "not allowed".
        (
            "usr/sbin/policy-rc.d",
            "#!/bin/sh\nexit 101\n",
            0o755,
        ),
    ] {
        put(root, name, text, mode)?;
    }
    // Packages like to replace this file. The public servers follow, because the phone may join
    // another network while Ubuntu runs. Programs read three entries at most.
    let public = ["8.8.8.8", "1.1.1.1", "8.8.4.4"].map(String::from);
    let servers: String = dns
        .iter()
        .filter(|s| s.parse::<std::net::IpAddr>().is_ok())
        .take(1)
        .chain(&public)
        .take(3)
        .map(|s| format!("nameserver {s}\n"))
        .collect();
    put(root, "etc/resolv.conf", servers, 0o644)?;
    let mut profile = String::from("# Environment of DroidDesk, for shells inside the desktop\n");
    for (key, value) in crate::env::ubuntu() {
        if !matches!(
            key.as_str(),
            "HOME" | "USER" | "LOGNAME" | "SHELL" | "TERM" | "DEBIAN_FRONTEND" | "PATH"
        ) {
            profile.push_str(&format!("export {key}={value}\n"));
        }
    }
    put(root, "etc/profile.d/droiddesk.sh", profile, 0o644)?;
    let client = fs::read(paths.launch_client())
        .context(format!("read {}", paths.launch_client().display()))?;
    put(root, LAUNCH_CLIENT, client, 0o755)?;
    crate::proot::prepare(paths)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use droiddesk_core::NoProgress;
    use std::io::Write;

    fn header(name: &str, kind: tar::EntryType, size: u64, mode: u32) -> tar::Header {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(kind);
        h.set_size(size);
        h.set_mode(mode);
        // Written raw: `set_path` refuses the hostile names used below.
        h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        h
    }

    enum E<'a> {
        Dir(&'a str),
        File(&'a str, &'a [u8], u32),
        Sym(&'a str, &'a str),
        Hard(&'a str, &'a str),
    }

    fn tarball(entries: &[E]) -> Vec<u8> {
        let mut b = tar::Builder::new(vec![]);
        for e in entries {
            match e {
                E::Dir(n) => {
                    let mut h = header(n, tar::EntryType::Directory, 0, 0o755);
                    h.set_cksum();
                    b.append(&h, &[][..]).unwrap();
                }
                E::File(n, d, m) => {
                    let mut h = header(n, tar::EntryType::Regular, d.len() as u64, *m);
                    h.set_cksum();
                    b.append(&h, *d).unwrap();
                }
                E::Sym(n, t) | E::Hard(n, t) => {
                    let kind = if matches!(e, E::Sym(..)) {
                        tar::EntryType::Symlink
                    } else {
                        tar::EntryType::Link
                    };
                    let mut h = header(n, kind, 0, 0o777);
                    h.set_link_name_literal(t).unwrap();
                    h.set_cksum();
                    b.append(&h, &[][..]).unwrap();
                }
            }
        }
        b.into_inner().unwrap()
    }

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn sample<'a>() -> Vec<E<'a>> {
        vec![
            E::Dir("./"),
            E::Dir("etc/"),
            E::Sym("etc/os-release", "../usr/lib/os-release"),
            E::Dir("usr/"),
            E::Dir("usr/bin/"),
            E::File("usr/bin/env", b"elf", 0o755),
            E::File("usr/bin/su", b"elf", 0o4555),
            E::Hard("usr/bin/su2", "usr/bin/su"),
            E::Sym("bin", "usr/bin"),
            E::File("var/lib/dpkg/status", b"", 0o644),
            E::Sym("etc/resolv.conf", "/etc/passwd-of-the-host"),
        ]
    }

    /// An app whose native library exists.
    pub(crate) fn fake_app(base: &Path) -> AppPaths {
        let p = AppPaths::new(base.join("files"), base.join("cache"), base.join("lib"));
        fsutil::write(&p.launch_client(), "launch").unwrap();
        p
    }

    #[test]
    fn extracts_and_configures() {
        let d = tempfile::tempdir().unwrap();
        let p = fake_app(d.path());
        let archive = d.path().join("a.tar.gz");
        fs::write(&archive, gz(&tarball(&sample()))).unwrap();
        let root = p.ubuntu();
        fs::create_dir_all(&root).unwrap();
        extract(&archive, &root, &NoProgress).unwrap();
        assert!(is_ready(&root));
        let su = fs::metadata(root.join("usr/bin/su")).unwrap();
        // The app can work with it, and nothing pretends to give rights.
        assert_eq!(su.permissions().mode() & 0o7777, 0o755);
        assert_eq!(fs::read(root.join("usr/bin/su2")).unwrap(), b"elf");
        configure(&p, &[]).unwrap();
        let names = [
            "fe80::1%wlan0\nnameserver 6.6.6.6",
            "192.168.1.1",
            "10.0.0.1",
        ];
        configure(&p, &names.map(String::from)).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("etc/resolv.conf")).unwrap(),
            "nameserver 192.168.1.1\nnameserver 8.8.8.8\nnameserver 1.1.1.1\n"
        );
        assert!(!root
            .join("etc/resolv.conf")
            .symlink_metadata()
            .unwrap()
            .is_symlink());
        assert!(fsutil::is_executable(
            &root.join(LAUNCH_CLIENT.trim_start_matches('/'))
        ));
        let policy = std::process::Command::new(root.join("usr/sbin/policy-rc.d")).status();
        assert_eq!(policy.unwrap().code(), Some(101));
        let profile = fs::read_to_string(root.join("etc/profile.d/droiddesk.sh")).unwrap();
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("{profile}\necho $GALLIUM_DRIVER"))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "llvmpipe\n");
    }

    #[test]
    fn an_existing_system_is_never_replaced() {
        let d = tempfile::tempdir().unwrap();
        let archive = d.path().join("a.tar.gz");
        fs::write(&archive, gz(&tarball(&sample()))).unwrap();
        let root = d.path().join("ubuntu");
        // Damaged, and complete.
        for files in [
            &["root/thesis"][..],
            &[
                "root/thesis",
                "etc/os-release",
                "usr/bin/env",
                "var/lib/dpkg/status",
            ],
        ] {
            for f in files {
                fsutil::write(&root.join(f), "important").unwrap();
            }
            let error = extract(&archive, &root, &NoProgress)
                .unwrap_err()
                .to_string();
            assert!(error.contains("nothing was changed"), "{error}");
            assert_eq!(
                fs::read_to_string(root.join("root/thesis")).unwrap(),
                "important"
            );
        }
    }

    #[test]
    fn a_cut_off_archive_leaves_nothing_that_looks_complete() {
        let d = tempfile::tempdir().unwrap();
        let (archive, root) = (d.path().join("a"), d.path().join("ubuntu"));
        let whole = gz(&tarball(&sample()));
        for part in [&whole[..whole.len() / 2], b"<html>not an image</html>", b""] {
            fs::write(&archive, part).unwrap();
            assert!(extract(&archive, &root, &NoProgress).is_err());
            assert!(!root.exists());
        }
        fs::write(&archive, &whole).unwrap();
        extract(&archive, &root, &NoProgress).unwrap();
        assert!(!d.path().join("ubuntu-staging").exists());
    }

    #[test]
    fn hostile_archives_are_refused_and_keep_the_old_root() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("rootfs");
        fsutil::write(&root.join("keep"), "x").unwrap();
        let outside = d.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let link = outside.to_str().unwrap();
        for bad in [
            tarball(&[E::File("../evil", b"x", 0o644)]),
            tarball(&[E::File("/evil", b"x", 0o644)]),
            tarball(&[E::Sym("etc", link), E::File("etc/evil", b"x", 0o644)]),
            tarball(&[E::Hard("etc", "../../secret")]),
            tarball(&[E::Dir("only-junk/")]),
        ] {
            let archive = d.path().join("a.tar.gz");
            fs::write(&archive, gz(&bad)).unwrap();
            assert!(extract(&archive, &root, &NoProgress).is_err());
            assert!(root.join("keep").exists());
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        }
        let archive = d.path().join("plain");
        fs::write(&archive, "not an archive").unwrap();
        assert!(extract(&archive, &root, &NoProgress).is_err());
    }
}
