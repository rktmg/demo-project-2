// SPDX-License-Identifier: GPL-3.0-only
//! Unpacking and configuring a distribution's root filesystem. Runs as root in the helper, so
//! ownership and set-uid bits survive.
use crate::aside::{self, State};
use crate::chroot::{CLOSE_RANGE_SHIM, LAUNCH_CLIENT};
use droiddesk_core::{fsutil, AppPaths, Error, IoContext, Progress, Result};
use droiddesk_security as security;
use std::fs;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

pub fn is_ready(root: &Path) -> bool {
    ["etc", "usr", "bin"].iter().all(|d| root.join(d).exists())
}

/// Lets the app, which is another user, look into the root folder itself. Everything below keeps
/// its permissions.
pub fn open_to_app(root: &Path) -> Result<()> {
    let mode = fs::metadata(root).context("stat root filesystem")?.permissions().mode() & 0o7777;
    if mode & 0o055 == 0o055 { Ok(()) } else { fsutil::set_mode(root, mode | 0o055) }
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

/// Extracts a `.tar.gz` or `.tar.xz` into `root`. Refuses if anything is there already: it may
/// be the user's Linux system, however damaged it looks.
pub fn extract(archive: &Path, root: &Path, progress: &dyn Progress) -> Result<()> {
    crate::chroot::assert_no_mounts_below(root)?;
    assert_free(root)?;
    let staging = root.with_file_name("rootfs-staging");
    crate::chroot::assert_no_mounts_below(&staging)?;
    fsutil::remove_any(&staging)?;
    fs::create_dir_all(&staging).context("create staging directory")?;
    let mut file = fs::File::open(archive).context(format!("open {}", archive.display()))?;
    let total = file.metadata().context("stat archive")?.len().max(1);
    let mut magic = [0u8; 6];
    file.read_exact(&mut magic).context("read archive header")?;
    file.seek(SeekFrom::Start(0)).context("rewind archive")?;
    let done = std::rc::Rc::new(std::cell::Cell::new(0));
    let source = BufReader::with_capacity(256 * 1024, Counting { inner: file, done: done.clone() });
    let report = |name: &Path| progress.step(done.get() as f32 / total as f32, &format!("Extracting: {}", name.display()));
    if magic.starts_with(&[0x1f, 0x8b]) {
        unpack(flate2::bufread::MultiGzDecoder::new(source), &staging, &report)?;
    } else if magic == [0xfd, b'7', b'z', b'X', b'Z', 0] {
        unpack(lzma_rust2::XzReader::new(source, true), &staging, &report)?;
    } else {
        return Err(Error::Invalid("the root filesystem is neither gzip nor xz compressed".into()));
    }
    // NetHunter images wrap everything in one directory such as `kali-arm64`.
    let content = if is_ready(&staging) {
        staging.clone()
    } else {
        let dirs: Vec<PathBuf> = fs::read_dir(&staging).context("list")?.flatten().map(|e| e.path()).collect();
        match dirs.as_slice() {
            [only] if is_ready(only) => only.clone(),
            _ => return Err(Error::Invalid("the archive does not contain a Linux root filesystem".into())),
        }
    };
    // The app itself, running as another user, must be able to look inside.
    fsutil::set_mode(&content, 0o755)?;
    // Once more, the extraction took a while. `rename` itself only replaces an empty folder.
    assert_free(root)?;
    fs::rename(&content, root).context("activate root filesystem")?;
    fsutil::remove_any(&staging)
}

fn assert_free(root: &Path) -> Result<()> {
    match aside::state(root, is_ready)? {
        State::Absent => Ok(()),
        _ => Err(Error::NotReady("there is a Linux system already; nothing was changed".into())),
    }
}

fn unpack(reader: impl Read, root: &Path, report: &dyn Fn(&Path)) -> Result<()> {
    let privileged = security::own_uid() == 0;
    let mut archive = tar::Archive::new(reader);
    let mut dir_modes: Vec<(PathBuf, u32)> = vec![];
    for (i, entry) in archive.entries().context("read archive")?.enumerate() {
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
        if i % 250 == 0 {
            report(&name);
        }
        let header = entry.header();
        let mode = header.mode().unwrap_or(0o644) & 0o7777;
        let owner = (header.uid().unwrap_or(0) as u32, header.gid().unwrap_or(0) as u32);
        let kind = header.entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&out).context(format!("create {}", out.display()))?;
        } else if kind.is_symlink() || kind.is_hard_link() {
            let link = entry.link_name().context("link name")?.ok_or_else(|| Error::Invalid("link without target".into()))?;
            fsutil::remove_any(&out)?;
            if kind.is_symlink() {
                std::os::unix::fs::symlink(&link, &out).context(format!("link {}", out.display()))?;
            } else {
                let target = security::safe_join_path(root, &link)?;
                security::ensure_no_symlink_parents(root, &target)?;
                fs::hard_link(&target, &out).context(format!("hard link {}", out.display()))?;
                continue;
            }
        } else if kind.is_file() || kind.is_contiguous() || kind.is_gnu_sparse() {
            fsutil::remove_any(&out)?;
            let mut file = fs::File::create(&out).context(format!("create {}", out.display()))?;
            std::io::copy(&mut entry, &mut file).context(format!("extract {}", out.display()))?;
        } else {
            // Device nodes come from the bind-mounted /dev.
            continue;
        }
        if privileged {
            std::os::unix::fs::lchown(&out, Some(owner.0), Some(owner.1)).context(format!("chown {}", out.display()))?;
        }
        // After chown, which clears set-uid bits. Directories wait until they are filled.
        if kind.is_dir() {
            dir_modes.push((out, mode));
        } else if !kind.is_symlink() {
            fs::set_permissions(&out, fs::Permissions::from_mode(mode)).context(format!("chmod {}", out.display()))?;
        }
    }
    for (dir, mode) in dir_modes.into_iter().rev() {
        fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).context(format!("chmod {}", dir.display()))?;
    }
    Ok(())
}

/// Writes a file, replacing a symlink instead of following it out of the root filesystem.
fn put(root: &Path, name: &str, content: &str, mode: u32) -> Result<()> {
    let path = root.join(name);
    security::ensure_no_symlink_parents(root, &path)?;
    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
        fsutil::remove_any(&path)?;
    }
    fsutil::write(&path, content)?;
    fsutil::set_mode(&path, mode)
}

/// The phone's network may have changed, and packages like to replace this file.
pub fn refresh_dns(root: &Path) -> Result<()> {
    put(root, "etc/resolv.conf", "nameserver 8.8.8.8\nnameserver 8.8.4.4\nnameserver 1.1.1.1\n", 0o644)
}

/// Android-specific configuration. Idempotent; runs after extraction and before each session.
pub fn configure(root: &Path, paths: &AppPaths) -> Result<()> {
    // Before `root` is created below.
    crate::snapshot::recover_home(&root.join("root"))?;
    open_to_app(root)?;
    for dir in ["dev", "proc", "sys", "run", "tmp", "root", "etc/apt/apt.conf.d", "etc/profile.d", "usr/local/lib", "usr/local/bin"] {
        let dir = root.join(dir);
        fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
    }
    refresh_dns(root)?;
    put(root, "etc/hostname", "droiddesk\n", 0o644)?;
    put(root, "etc/hosts", "127.0.0.1   localhost\n127.0.0.1   droiddesk\n::1         localhost ip6-localhost ip6-loopback\n", 0o644)?;
    // Dropping to the _apt user would lose Android's `inet` group and with it the network.
    put(root, "etc/apt/apt.conf.d/99-disable-sandbox", "APT::Sandbox::User \"root\";\n", 0o644)?;
    put(
        root,
        "etc/apt/apt.conf.d/99-droiddesk-reliability",
        "Acquire::Retries \"3\";\nAcquire::http::Timeout \"30\";\nAcquire::https::Timeout \"30\";\nDPkg::Lock::Timeout \"60\";\n",
        0o644,
    )?;
    let mut profile = String::from("# DroidDesk session environment, for shells opened inside the desktop\n");
    for (key, value) in crate::env::chroot(false) {
        if !matches!(key.as_str(), "HOME" | "USER" | "LOGNAME" | "SHELL" | "TERM" | "DEBIAN_FRONTEND" | "PATH") {
            profile.push_str(&format!("export {key}={value}\n"));
        }
    }
    profile.push_str("export PS1='\\[\\033[01;32m\\]droiddesk\\[\\033[00m\\]:\\[\\033[01;34m\\]\\w\\[\\033[00m\\]\\$ '\n");
    put(root, "etc/profile.d/droiddesk-ha.sh", &profile, 0o644)?;
    // DroidDesk 1.x forced Zink here, which cannot work without a vendor Vulkan driver.
    fsutil::remove_any(&root.join("etc/profile.d/droiddesk.sh"))?;
    add_inet_group(root)?;
    install_shim(root, &paths.close_range_shim(), CLOSE_RANGE_SHIM, 0o644)?;
    install_shim(root, &paths.launch_shim(), LAUNCH_CLIENT, 0o755)
}

fn install_shim(root: &Path, source: &Path, target: &str, mode: u32) -> Result<()> {
    let data = fs::read(source).context(format!("read {}", source.display()))?;
    let target = root.join(target.trim_start_matches('/'));
    security::ensure_no_symlink_parents(root, &target)?;
    if !fs::read(&target).is_ok_and(|old| old == data) {
        fsutil::write_atomic(&target, &data)?;
    }
    fsutil::set_mode(&target, mode)
}

/// Android kernels only let members of gid 3003 open sockets.
fn add_inet_group(root: &Path) -> Result<()> {
    let file = root.join("etc/group");
    let Ok(groups) = fs::read_to_string(&file) else { return Ok(()) };
    if groups.lines().any(|l| l.split(':').nth(2) == Some("3003")) {
        return Ok(());
    }
    let newline = if groups.is_empty() || groups.ends_with('\n') { "" } else { "\n" };
    fsutil::write(&file, format!("{groups}{newline}inet:x:3003:root,_apt\n"))
}

#[cfg(test)]
mod tests {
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
                    let kind = if matches!(e, E::Sym(..)) { tar::EntryType::Symlink } else { tar::EntryType::Link };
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
            E::Dir("./"), E::Dir("etc/"), E::File("etc/group", b"root:x:0:", 0o644), E::Dir("usr/"), E::Dir("usr/bin/"),
            E::File("usr/bin/su", b"elf", 0o4755), E::Hard("usr/bin/su2", "usr/bin/su"), E::Sym("bin", "usr/bin"),
            E::Sym("etc/resolv.conf", "/etc/passwd-of-the-host"),
        ]
    }

    #[test]
    fn extracts_and_configures() {
        let d = tempfile::tempdir().unwrap();
        let p = crate::bootstrap::tests::fake_app(d.path());
        let archive = d.path().join("a.tar.gz");
        fs::write(&archive, gz(&tarball(&sample()))).unwrap();
        let root = p.rootfs();
        fs::create_dir_all(&root).unwrap();
        extract(&archive, &root, &NoProgress).unwrap();
        assert!(is_ready(&root));
        assert_eq!(fs::metadata(root.join("usr/bin/su")).unwrap().permissions().mode() & 0o7777, 0o4755);
        assert_eq!(fs::read(root.join("usr/bin/su2")).unwrap(), b"elf");
        configure(&root, &p).unwrap();
        configure(&root, &p).unwrap();
        assert!(!fs::symlink_metadata(root.join("etc/resolv.conf")).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(root.join("etc/group")).unwrap(), "root:x:0:\ninet:x:3003:root,_apt\n");
        assert!(root.join(CLOSE_RANGE_SHIM.trim_start_matches('/')).exists());
        assert!(fsutil::is_executable(&root.join(LAUNCH_CLIENT.trim_start_matches('/'))));
        let profile = fs::read_to_string(root.join("etc/profile.d/droiddesk-ha.sh")).unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(format!("{profile}\necho $GALLIUM_DRIVER")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "llvmpipe\n");
    }

    /// Setup once replaced a system that the app could not look into, with all files in it.
    #[test]
    fn an_existing_system_is_never_replaced() {
        let d = tempfile::tempdir().unwrap();
        let archive = d.path().join("a.tar.gz");
        fs::write(&archive, gz(&tarball(&sample()))).unwrap();
        let root = d.path().join("rootfs");
        // Damaged, complete, and complete but closed to others.
        for (files, mode) in [(&["root/thesis"][..], 0o755), (&["root/thesis", "etc/a", "usr/a", "bin/a"], 0o755), (&["root/thesis", "etc/a", "usr/a", "bin/a"], 0o700)] {
            for f in files {
                fsutil::write(&root.join(f), "important").unwrap();
            }
            fsutil::set_mode(&root, mode).unwrap();
            let error = extract(&archive, &root, &NoProgress).unwrap_err().to_string();
            assert!(error.contains("nothing was changed"), "{error}");
            assert_eq!(fs::read_to_string(root.join("root/thesis")).unwrap(), "important");
        }
    }

    #[test]
    fn nested_xz_archives() {
        let d = tempfile::tempdir().unwrap();
        let tar = tarball(&[E::Dir("kali-arm64/"), E::Dir("kali-arm64/etc/"), E::Dir("kali-arm64/usr/"), E::Dir("kali-arm64/bin/")]);
        let mut w = lzma_rust2::XzWriter::new(vec![], lzma_rust2::XzOptions::with_preset(1)).unwrap();
        w.write_all(&tar).unwrap();
        let archive = d.path().join("a.tar.xz");
        fs::write(&archive, w.finish().unwrap()).unwrap();
        extract(&archive, &d.path().join("rootfs"), &NoProgress).unwrap();
        assert!(is_ready(&d.path().join("rootfs")));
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
