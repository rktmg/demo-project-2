// SPDX-License-Identifier: GPL-3.0-only
//! Backups of the Linux home directory plus the list of installed packages.
//!
//! A snapshot is a `.tar.gz` with a line of text behind it that holds the number of entries and
//! the SHA-256 of everything before. It keeps names as they are (any bytes), modes, owners,
//! times, symbolic and hard links and empty folders. Extended attributes are not kept.
//!
//! Creating fails if a file cannot be saved; a backup with holes is worse than none. Restoring
//! checks the whole archive first and unpacks beside the home directory. The files that were in
//! use are kept (see [`kept_homes`]) until the user deletes them.
//!
//! Snapshots of all earlier versions can be restored, also the `.zip` files of 1.x and 2.0 to 2.1.0.
//! Those of a rooted system were made in Ubuntu and take the place of the home directory. Those of
//! the Termux system of 2.x belong to other programs, so they are put into a folder of their own.
use droiddesk_core::{fsutil, Error, IoContext, Result};
use droiddesk_security as security;
use rustix::fs::{utimensat, AtFlags, FileType, Mode, Timespec, Timestamps, CWD};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const HOME: &str = "home";
/// Files up to this size are read before their size is written down, so a program that shortens
/// one at the same time does no harm.
const BUFFERED: u64 = 16 << 20;
/// Older format: names are text and nothing was checked.
const OLD: &str = ".zip";

/// The kind of system that a snapshot was made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Ubuntu,
    Termux,
}

/// What a restore did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored {
    /// Packages that were installed when the snapshot was made.
    pub packages: Vec<String>,
    /// Name of the folder in the home directory, if the files did not replace it.
    pub folder: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotInfo {
    pub name: String,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub created: u64,
}

fn zip_err(e: zip::result::ZipError) -> Error {
    damaged(&e.to_string())
}

fn info(path: &Path) -> Option<SnapshotInfo> {
    let meta = fs::metadata(path).ok()?;
    Some(SnapshotInfo {
        name: path.file_name()?.to_str()?.to_owned(),
        size: meta.len(),
        created: meta
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs(),
    })
}

/// Newest first.
pub fn list(dir: &Path) -> Vec<SnapshotInfo> {
    let mut all: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(security::is_snapshot_name)
        })
        .filter_map(|e| info(&e.path()))
        .collect();
    all.sort_by(|a, b| b.name.cmp(&a.name));
    all
}

fn checked(dir: &Path, name: &str) -> Result<PathBuf> {
    let path = dir.join(name);
    if security::is_snapshot_name(name) && path.is_file() {
        Ok(path)
    } else {
        Err(Error::Invalid(format!("no such snapshot: {name}")))
    }
}

pub fn delete(dir: &Path, name: &str) -> Result<()> {
    fsutil::remove_any(&checked(dir, name)?)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Civil date from days since 1970 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// `YYYYMMDD-HHMMSS` in UTC.
pub fn stamp(secs: u64) -> String {
    let (y, m, d) = civil((secs / 86_400) as i64);
    let t = secs % 86_400;
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
}

/// "24 Dec 2026, 13:56 UTC"
pub fn display_date(secs: u64) -> String {
    let (y, m, d) = civil((secs / 86_400) as i64);
    let month = MONTHS[m as usize - 1];
    format!(
        "{d} {month} {y}, {:02}:{:02} UTC",
        secs % 86_400 / 3600,
        secs / 60 % 60
    )
}

/// "24 Dec 2026, 13:56 UTC" from `20261224-135600`.
pub fn display_stamp(stamp: &str) -> String {
    let n = |at: std::ops::Range<usize>| {
        stamp
            .get(at)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
    };
    format!(
        "{} {} {}, {:02}:{:02} UTC",
        n(6..8),
        MONTHS[n(4..6).clamp(1, 12) - 1],
        n(0..4),
        n(9..11),
        n(11..13)
    )
}

// ── Writing ──

/// Counts and hashes what passes through on its way to the disk.
struct Hashing<W> {
    inner: W,
    hash: security::Hasher,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

pub fn create(dir: &Path, home: &Path, packages: &[String]) -> Result<SnapshotInfo> {
    fs::create_dir_all(dir).context("create snapshot directory")?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let path = (now.as_secs()..)
        .map(|t| dir.join(format!("DroidDesk-{}.tar.gz", stamp(t))))
        .find(|p| !fsutil::lexists(p));
    let path = path.ok_or_else(|| Error::other("no free name"))?;
    let partial = dir.join("snapshot.part");
    let result = write_archive(&partial, home, packages, now.as_millis())
        // Read it once more from the disk: this is the last moment at which a bad copy is harmless.
        .and_then(|_| verify(&partial))
        .and_then(|_| fs::rename(&partial, &path).context("finish snapshot"))
        .and_then(|_| fsutil::sync_dir(dir));
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result?;
    info(&path).ok_or_else(|| Error::other("snapshot disappeared"))
}

struct Writer<W: Write> {
    tar: tar::Builder<W>,
    entries: u64,
    /// First name of every file that has more than one.
    links: HashMap<(u64, u64), OsString>,
}

impl<W: Write> Writer<W> {
    fn text(&mut self, name: &str, content: &str) -> Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_size(content.len() as u64);
        h.set_mode(0o644);
        self.tar
            .append_data(&mut h, name, content.as_bytes())
            .context("write snapshot")?;
        self.entries += 1;
        Ok(())
    }

    /// A link target may have any length and must not be tidied up.
    fn link(&mut self, h: &mut tar::Header, name: &OsStr, target: &OsStr) -> Result<()> {
        if target.len() > 100 {
            let mut long = tar::Header::new_gnu();
            long.set_entry_type(tar::EntryType::GNULongLink);
            long.set_size(target.len() as u64 + 1);
            long.set_mode(0o644);
            long.as_gnu_mut()
                .ok_or_else(|| Error::other("header"))?
                .name[..13]
                .copy_from_slice(b"././@LongLink");
            long.set_cksum();
            let data = target.as_bytes().chain(&[0u8][..]);
            self.tar.append(&long, data).context("write snapshot")?;
        }
        h.set_link_name_literal(&target.as_bytes()[..target.len().min(100)])
            .context("write snapshot")?;
        self.tar
            .append_data(h, Path::new(name), std::io::empty())
            .context("write snapshot")
    }

    fn add(&mut self, path: &Path, name: &OsStr) -> Result<()> {
        // What disappears while we work was deleted by its owner.
        let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        let what = || format!("save {}", path.display());
        let meta = match fs::symlink_metadata(path) {
            Err(e) if gone(&e) && self.entries > 2 => return Ok(()),
            other => other.context(what())?,
        };
        let mut h = tar::Header::new_gnu();
        h.set_mode(meta.mode() & 0o7777);
        h.set_uid(meta.uid().into());
        h.set_gid(meta.gid().into());
        h.set_mtime(meta.mtime().max(0) as u64);
        h.set_size(0);
        let kind = meta.file_type();
        if kind.is_file() && meta.nlink() > 1 {
            if let Some(first) = self.links.get(&(meta.dev(), meta.ino())).cloned() {
                h.set_entry_type(tar::EntryType::Link);
                self.link(&mut h, name, &first)?;
                self.entries += 1;
                return Ok(());
            }
        }
        if kind.is_symlink() {
            h.set_entry_type(tar::EntryType::Symlink);
            let target = fs::read_link(path).context(what())?;
            self.link(&mut h, name, target.as_os_str())?;
        } else if kind.is_dir() {
            h.set_entry_type(tar::EntryType::Directory);
            self.tar
                .append_data(&mut h, Path::new(name), std::io::empty())
                .context(what())?;
        } else if kind.is_fifo() {
            h.set_entry_type(tar::EntryType::Fifo);
            self.tar
                .append_data(&mut h, Path::new(name), std::io::empty())
                .context(what())?;
        } else if kind.is_file() {
            let mut file = match fs::File::open(path) {
                Err(e) if gone(&e) => return Ok(()),
                other => other.context(what())?,
            };
            let size = file.metadata().context(what())?.len();
            h.set_entry_type(tar::EntryType::Regular);
            if size <= BUFFERED {
                let mut data = Vec::with_capacity(size as usize);
                file.read_to_end(&mut data).context(what())?;
                h.set_size(data.len() as u64);
                self.tar
                    .append_data(&mut h, Path::new(name), &data[..])
                    .context(what())?;
            } else {
                h.set_size(size);
                let mut left = (&mut file).take(size);
                self.tar
                    .append_data(&mut h, Path::new(name), &mut left)
                    .context(what())?;
                if left.limit() > 0 {
                    return Err(Error::other(format!(
                        "{} changed while it was saved. Stop the desktop and try again",
                        path.display()
                    )));
                }
            }
            if meta.nlink() > 1 {
                self.links.insert((meta.dev(), meta.ino()), name.to_owned());
            }
        } else {
            // Sockets end with their program, devices do not belong to a home directory.
            log::info!("snapshot leaves out {}", path.display());
            return Ok(());
        }
        self.entries += 1;
        Ok(())
    }
}

fn write_archive(path: &Path, home: &Path, packages: &[String], millis: u128) -> Result<()> {
    let _ = fs::remove_file(path);
    let file = fs::File::create(path).context(format!("create {}", path.display()))?;
    let out = Hashing {
        inner: std::io::BufWriter::with_capacity(256 * 1024, file),
        hash: security::Hasher::new(),
    };
    let gz = flate2::write::GzEncoder::new(out, flate2::Compression::fast());
    let mut w = Writer {
        tar: tar::Builder::new(gz),
        entries: 0,
        links: HashMap::new(),
    };
    w.text(
        "snapshot.properties",
        &format!("version=2\nmode=ubuntu\ncreated={millis}\n"),
    )?;
    w.text(
        "packages.txt",
        &packages
            .iter()
            .map(|p| format!("{p}\n"))
            .collect::<String>(),
    )?;
    w.add(home, OsStr::new(HOME))?;
    let mut stack = vec![(home.to_path_buf(), OsString::from(HOME))];
    while let Some((dir, prefix)) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && dir != home => continue,
            other => other.context(format!("list {}", dir.display()))?,
        };
        for entry in entries {
            let entry = entry.context(format!("list {}", dir.display()))?;
            let mut name = prefix.clone();
            name.push("/");
            name.push(entry.file_name());
            w.add(&entry.path(), &name)?;
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push((entry.path(), name));
            }
        }
    }
    let entries = w.entries;
    let gz = w.tar.into_inner().context("finish snapshot")?;
    let mut out = gz.finish().context("finish snapshot")?;
    let footer = Footer {
        entries,
        sum: out.hash.clone().finish(),
    }
    .line();
    out.write_all(footer.as_bytes())
        .context("finish snapshot")?;
    let file = out
        .inner
        .into_inner()
        .map_err(|e| Error::io("finish snapshot", e.into_error()))?;
    file.sync_all().context("finish snapshot")
}

// ── Checking ──

/// Last line of the file.
struct Footer {
    entries: u64,
    sum: String,
}

impl Footer {
    const START: &'static str = "\nDROIDDESK-SNAPSHOT entries=";
    const LEN: usize = Self::START.len() + 12 + 8 + 64 + 1;

    fn line(&self) -> String {
        format!("{}{:012} sha256={}\n", Self::START, self.entries, self.sum)
    }
    fn parse(line: &str) -> Option<Self> {
        let (entries, sum) = line
            .strip_prefix(Self::START)?
            .strip_suffix('\n')?
            .split_once(" sha256=")?;
        Some(Self {
            entries: entries.parse().ok()?,
            sum: sum.to_owned(),
        })
    }
}

fn damaged(why: &str) -> Error {
    Error::Invalid(format!(
        "this snapshot is damaged ({why}); nothing was changed"
    ))
}

/// Compares the file with its checksum. Returns the number of entries that belong in it.
fn checksum(path: &Path) -> Result<u64> {
    let mut file = fs::File::open(path).context(format!("open {}", path.display()))?;
    let size = file.metadata().context("stat snapshot")?.len();
    let end = size
        .checked_sub(Footer::LEN as u64)
        .ok_or_else(|| damaged("too short"))?;
    file.seek(SeekFrom::Start(end)).context("read snapshot")?;
    let mut last = String::new();
    (&mut file)
        .take(Footer::LEN as u64)
        .read_to_string(&mut last)
        .map_err(|_| damaged("no checksum"))?;
    let footer = Footer::parse(&last).ok_or_else(|| damaged("no checksum"))?;
    file.seek(SeekFrom::Start(0)).context("read snapshot")?;
    let mut hash = security::Hasher::new();
    std::io::copy(&mut file.take(end), &mut hash).context("read snapshot")?;
    if hash.finish() != footer.sum {
        Err(damaged("wrong checksum"))
    } else {
        Ok(footer.entries)
    }
}

/// Reads the complete snapshot and changes nothing.
fn verify(path: &Path) -> Result<()> {
    let expected = checksum(path)?;
    let mut archive = open_tar(path)?;
    let mut seen = 0;
    for entry in archive.entries().map_err(|_| damaged("unreadable"))? {
        let mut entry = entry.map_err(|_| damaged("unreadable"))?;
        std::io::copy(&mut entry, &mut std::io::sink()).map_err(|_| damaged("unreadable"))?;
        seen += 1;
    }
    if seen == expected {
        Ok(())
    } else {
        Err(damaged("incomplete"))
    }
}

fn open_tar(path: &Path) -> Result<tar::Archive<impl Read>> {
    let file = fs::File::open(path).context(format!("open {}", path.display()))?;
    Ok(tar::Archive::new(flate2::bufread::GzDecoder::new(
        BufReader::with_capacity(256 * 1024, file),
    )))
}

// ── Restoring ──

/// A home directory that a restore replaced.
const KEPT: &str = ".droiddesk-home-";

/// Files that were in use before a snapshot was restored, newest first: name and time stamp.
pub fn kept_homes(home: &Path) -> Vec<(String, String)> {
    let names = home
        .parent()
        .and_then(|p| fs::read_dir(p).ok())
        .into_iter()
        .flatten()
        .flatten();
    let mut all: Vec<_> = names
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| {
            n.strip_prefix(KEPT)
                .filter(|s| security::is_stamp(s))
                .map(str::to_owned)
                .map(|s| (n, s))
        })
        .collect();
    all.sort_by(|a, b| b.1.cmp(&a.1));
    all
}

fn kept_path(home: &Path, name: &str) -> Result<PathBuf> {
    match kept_homes(home).into_iter().find(|(n, _)| n == name) {
        Some(_) => Ok(home.with_file_name(name)),
        None => Err(Error::Invalid(format!("no such files: {name}"))),
    }
}

/// Puts `new` in the place of `home` and keeps what was there.
fn exchange(home: &Path, new: &Path) -> Result<()> {
    let parent = home
        .parent()
        .ok_or_else(|| Error::other("home has no parent"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let kept = (now..)
        .map(|t| home.with_file_name(format!("{KEPT}{}", stamp(t))))
        .find(|p| !fsutil::lexists(p));
    let kept = kept.ok_or_else(|| Error::other("no free name"))?;
    let had = fsutil::lexists(home);
    if had {
        fs::rename(home, &kept).context("set the current home aside")?;
    }
    if let Err(e) = fs::rename(new, home) {
        if had {
            let _ = fs::rename(&kept, home);
        }
        return Err(Error::io("activate restored home", e));
    }
    fsutil::sync_dir(parent)
}

/// Repairs a restore that was cut off between its two renames, when there is no home at all.
pub fn recover_home(home: &Path) -> Result<()> {
    if fsutil::lexists(home) {
        return Ok(());
    }
    // The second name is the one that versions up to 2.1.0 used.
    let old =
        Some(".droiddesk-before-restore".to_owned()).filter(|n| home.with_file_name(n).is_dir());
    let Some(name) = kept_homes(home).into_iter().next().map(|(n, _)| n).or(old) else {
        return Ok(());
    };
    log::warn!("putting {name} back after an interrupted restore");
    fs::rename(home.with_file_name(name), home).context("put the home directory back")
}

/// Exchanges the files in use for those from before a restore.
pub fn put_home_back(home: &Path, name: &str) -> Result<()> {
    exchange(home, &kept_path(home, name)?)
}

pub fn delete_kept_home(home: &Path, name: &str) -> Result<()> {
    fsutil::remove_any(&kept_path(home, name)?)
}

/// Replaces `home` and returns the packages recorded in the snapshot. Until everything is
/// checked and unpacked, nothing is changed; afterwards the previous files are still there.
pub fn restore(dir: &Path, name: &str, home: &Path) -> Result<Restored> {
    let archive = checked(dir, name)?;
    let staging = home.with_file_name(".droiddesk-restore");
    // Left over from a restore that was cut off before it changed anything.
    fsutil::remove_any(&staging)?;
    let unpacked = (|| {
        if name.ends_with(OLD) {
            fs::create_dir(&staging).context("create staging directory")?;
            let found = unpack_old(&archive, &staging)?;
            // These do not know the mode and owner of the home directory itself.
            if let Ok(meta) = fs::metadata(home) {
                let _ = std::os::unix::fs::chown(&staging, Some(meta.uid()), Some(meta.gid()));
                fsutil::set_mode(&staging, meta.mode() & 0o7777)?;
            }
            Ok(found)
        } else {
            verify(&archive)?;
            unpack(&archive, &staging)
        }
    })();
    let done = unpacked.and_then(|(origin, mut packages)| {
        // On the disk before the old files leave their place.
        fsutil::sync_dir(&staging)?;
        if origin == Origin::Termux {
            let folder = free_name(home, "DroidDesk-2")?;
            fs::create_dir_all(home).context("create the home directory")?;
            fs::rename(&staging, home.join(&folder)).context("put the files in place")?;
            return Ok(Restored {
                packages: vec![],
                folder: Some(folder),
            });
        }
        exchange(home, &staging)?;
        packages.retain(|p| security::is_safe_package_name(p));
        packages.sort();
        packages.dedup();
        Ok(Restored {
            packages,
            folder: None,
        })
    });
    if done.is_err() {
        fsutil::remove_any(&staging)?;
    }
    done
}

/// `base`, `base-2`, ... : the first that nothing in `dir` has yet.
pub(crate) fn free_name(dir: &Path, base: &str) -> Result<String> {
    (1..10_000)
        .map(|n| {
            if n == 1 {
                base.to_owned()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|n| !fsutil::lexists(&dir.join(n)))
        .ok_or_else(|| Error::other("no free name"))
}

fn origin(properties: &str) -> Result<Origin> {
    match properties.lines().find_map(|l| l.strip_prefix("mode=")) {
        // "chroot" is what versions with root wrote.
        Some("ubuntu" | "chroot") => Ok(Origin::Ubuntu),
        Some("native") => Ok(Origin::Termux),
        _ => Err(damaged("it does not say where it comes from")),
    }
}

struct Attributes {
    path: PathBuf,
    mode: u32,
    mtime: i64,
}

impl Attributes {
    fn apply(&self) -> Result<()> {
        fsutil::set_mode(&self.path, self.mode)?;
        set_mtime(&self.path, self.mtime)
    }
}

fn set_mtime(path: &Path, seconds: i64) -> Result<()> {
    let time = Timespec {
        tv_sec: seconds,
        tv_nsec: 0,
    };
    let times = Timestamps {
        last_access: time,
        last_modification: time,
    };
    utimensat(CWD, path, &times, AtFlags::SYMLINK_NOFOLLOW)
        .map_err(|e| Error::io(format!("set time of {}", path.display()), e.into()))
}

fn unpack(archive: &Path, staging: &Path) -> Result<(Origin, Vec<String>)> {
    let mut tar = open_tar(archive)?;
    let mut properties = None;
    let mut packages = String::new();
    // Folders get their final mode last, or a read-only one could not be filled.
    let mut folders: Vec<Attributes> = vec![];
    for entry in tar.entries().context("read snapshot")? {
        let mut entry = entry.context("read snapshot")?;
        let name = entry.path().context("entry name")?.into_owned();
        let mut text = |limit| -> Result<String> {
            let mut s = String::new();
            (&mut entry)
                .take(limit)
                .read_to_string(&mut s)
                .context("read snapshot")?;
            Ok(s)
        };
        if name == Path::new("snapshot.properties") {
            let p = text(4096)?;
            properties = Some(origin(&p)?);
            continue;
        }
        if name == Path::new("packages.txt") {
            packages = text(8 << 20)?;
            continue;
        }
        if properties.is_none() {
            return Err(damaged("no description"));
        }
        let out = place(staging, &name)?;
        let what = || format!("restore {}", out.display());
        let (perm, mtime, kind) = {
            let h = entry.header();
            (
                h.mode().context(what())? & 0o7777,
                h.mtime().context(what())? as i64,
                h.entry_type(),
            )
        };
        let target = entry.link_name().context(what())?.map(|t| t.into_owned());
        let target = || target.clone().ok_or_else(|| damaged("link without target"));
        match kind {
            tar::EntryType::Directory => {
                fs::create_dir(&out).context(what())?;
                folders.push(Attributes {
                    path: out.clone(),
                    mode: perm,
                    mtime,
                });
            }
            tar::EntryType::Symlink => {
                std::os::unix::fs::symlink(target()?, &out).context(what())?
            }
            tar::EntryType::Link => {
                let first = place(staging, &target()?)?;
                // Android forbids second names in the storage of an app.
                if fs::hard_link(&first, &out).is_err() {
                    fs::copy(&first, &out).context(what())?;
                    set_mtime(&out, mtime)?;
                }
                continue;
            }
            tar::EntryType::Fifo => {
                rustix::fs::mknodat(CWD, &out, FileType::Fifo, Mode::from_raw_mode(perm), 0)
                    .map_err(|e| Error::io(what(), e.into()))?;
            }
            tar::EntryType::Regular => {
                let mut file = fs::File::create_new(&out).context(what())?;
                std::io::copy(&mut entry, &mut file).context(what())?;
                file.sync_data().context(what())?;
            }
            _ => return Err(damaged("unexpected entry")),
        }
        match kind {
            tar::EntryType::Directory => {}
            tar::EntryType::Symlink => set_mtime(&out, mtime)?,
            _ => Attributes {
                path: out.clone(),
                mode: perm,
                mtime,
            }
            .apply()?,
        }
    }
    if !staging.is_dir() {
        return Err(damaged("no files"));
    }
    folders.iter().rev().try_for_each(Attributes::apply)?;
    let origin = properties.ok_or_else(|| damaged("it does not say where it comes from"))?;
    Ok((origin, packages.lines().map(str::to_owned).collect()))
}

/// Where an entry `home/...` goes. Never outside of `staging`, and never through a link.
fn place(staging: &Path, name: &Path) -> Result<PathBuf> {
    let mut parts = name.components();
    if parts.next() != Some(Component::Normal(OsStr::new(HOME))) {
        return Err(damaged("unexpected entry"));
    }
    let rest = parts.as_path();
    if rest.as_os_str().is_empty() {
        return Ok(staging.to_path_buf());
    }
    let out = security::safe_join_path(staging, rest)?;
    security::ensure_no_symlink_parents(staging, &out)?;
    Ok(out)
}

/// Reads a `.zip` of an earlier version. Every file is checked against its CRC while unpacking.
fn unpack_old(archive: &Path, target: &Path) -> Result<(Origin, Vec<String>)> {
    let file = fs::File::open(archive).context(format!("open {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(zip_err)?;
    let mut read_text = |name: &str| -> Result<String> {
        let mut text = String::new();
        zip.by_name(name)
            .map_err(zip_err)?
            .take(8 << 20)
            .read_to_string(&mut text)
            .context("read snapshot")?;
        Ok(text)
    };
    let origin = origin(&read_text("snapshot.properties")?)?;
    let packages = read_text("packages.txt")?;
    let mut links = vec![];
    let mut folders = vec![];
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(zip_err)?;
        let Some(relative) = entry
            .name()
            .map_err(zip_err)?
            .strip_prefix("home/")
            .filter(|r| !r.is_empty())
            .map(str::to_owned)
        else {
            continue;
        };
        let out = security::safe_join(target, &relative)?;
        if entry.is_symlink() {
            let mut link = String::new();
            entry.read_to_string(&mut link).context("read link")?;
            links.push((out, link));
            continue;
        }
        if entry.is_dir() {
            fs::create_dir_all(&out).context(format!("create {}", out.display()))?;
            if let Some(bits) = entry.unix_mode() {
                folders.push((out, bits & 0o7777 | 0o700));
            }
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).context(format!("create {}", parent.display()))?;
        }
        let mut file = fs::File::create(&out).context(format!("create {}", out.display()))?;
        std::io::copy(&mut entry, &mut file).context(format!("restore {}", out.display()))?;
        if let Some(bits) = entry.unix_mode() {
            let _ = fs::set_permissions(&out, fs::Permissions::from_mode((bits & 0o777) | 0o600));
        }
    }
    // Links come last, so no file is ever written through one of them.
    for (path, link) in links {
        fsutil::replace_symlink(Path::new(&link), &path)?;
    }
    folders
        .iter()
        .rev()
        .try_for_each(|(dir, bits)| fsutil::set_mode(dir, *bits))?;
    Ok((origin, packages.lines().map(str::to_owned).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let (snaps, home) = (d.path().join("snapshots"), d.path().join("home"));
        fsutil::write(&home.join("docs/a.txt"), "one").unwrap();
        fsutil::write(&home.join("run.sh"), "#!/bin/sh").unwrap();
        fsutil::set_mode(&home.join("run.sh"), 0o755).unwrap();
        std::os::unix::fs::symlink("docs/a.txt", home.join("link")).unwrap();
        fs::create_dir(home.join("empty")).unwrap();
        (d, snaps, home)
    }

    /// Everything that can be told about a tree, by name.
    fn describe(home: &Path) -> std::collections::BTreeMap<OsString, String> {
        let mut out = std::collections::BTreeMap::new();
        let mut stack = vec![home.to_path_buf()];
        while let Some(path) = stack.pop() {
            let m = fs::symlink_metadata(&path).unwrap();
            let content = if m.is_symlink() {
                format!("{:?}", fs::read_link(&path).unwrap())
            } else if m.is_file() {
                security::sha256_file(&path).unwrap()
            } else {
                String::new()
            };
            let mode = if m.is_symlink() { 0 } else { m.mode() };
            let links = if m.is_dir() { 0 } else { m.nlink() };
            out.insert(
                path.strip_prefix(home).unwrap().into(),
                format!(
                    "{mode:o} {}:{} {} links {links} {content}",
                    m.uid(),
                    m.gid(),
                    m.mtime()
                ),
            );
            if m.is_dir() {
                stack.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            }
        }
        out
    }

    #[test]
    fn round_trip() {
        let (_d, snaps, home) = setup();
        let snap = create(&snaps, &home, &["vlc".into(), "gimp".into()]).unwrap();
        assert_eq!(list(&snaps), std::slice::from_ref(&snap));
        fs::write(home.join("docs/a.txt"), "changed").unwrap();
        fs::write(home.join("later"), "x").unwrap();
        assert_eq!(
            restore(&snaps, &snap.name, &home).unwrap(),
            Restored {
                packages: vec!["gimp".into(), "vlc".into()],
                folder: None
            }
        );
        assert_eq!(fs::read_to_string(home.join("link")).unwrap(), "one");
        assert!(!home.join("later").exists() && home.join("empty").is_dir());
        assert!(fsutil::is_executable(&home.join("run.sh")));
        delete(&snaps, &snap.name).unwrap();
        assert!(list(&snaps).is_empty());
    }

    /// Version 2.1.0 left out names that are not UTF-8, and restoring then deleted the originals.
    /// It also opened `.ssh` to everybody.
    #[test]
    fn everything_comes_back_as_it_was() {
        let (_d, snaps, home) = setup();
        let latin1 = home.join(OsStr::from_bytes(b"docs/r\xe9sum\xe9.txt"));
        fs::write(&latin1, "mine").unwrap();
        fs::create_dir(home.join(OsStr::from_bytes(b"\xff\xfe"))).unwrap();
        fs::write(home.join("line\nbreak and  spaces "), "").unwrap();
        let long = home.join("d".repeat(120)).join("e".repeat(200));
        fsutil::write(&long, "deep").unwrap();
        fs::hard_link(&long, home.join("second-name")).unwrap();
        for (link, target) in [
            ("abs", "/etc//hosts/"),
            ("dangling", "../../x/./y"),
            ("self", "self"),
            ("long", &"t/".repeat(150)),
        ] {
            std::os::unix::fs::symlink(target, home.join(link)).unwrap();
        }
        std::os::unix::fs::symlink(OsStr::from_bytes(b"caf\xe9"), home.join("raw")).unwrap();
        fsutil::write(&home.join(".ssh/id"), "secret").unwrap();
        fsutil::write(&home.join("read-only/file"), "x").unwrap();
        rustix::fs::mknodat(
            CWD,
            home.join("pipe"),
            FileType::Fifo,
            Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(home.join("socket")).unwrap();
        for (path, mode) in [
            (".ssh/id", 0o600),
            (".ssh", 0o700),
            ("docs", 0o2775),
            ("run.sh", 0o4751),
            ("read-only/file", 0o400),
            ("read-only", 0o500),
            ("", 0o710),
        ] {
            fsutil::set_mode(&home.join(path), mode).unwrap();
        }
        for (path, t) in [
            (".ssh/id", 1_000_000_000),
            ("run.sh", 0),
            ("empty", 1_234_567_890),
            ("link", 1_111_111_111),
            ("read-only", 1_222_222_222),
        ] {
            set_mtime(&home.join(path), t).unwrap();
        }
        let mut before = describe(&home);
        assert!(before.remove(OsStr::new("socket")).is_some());
        let snap = create(&snaps, &home, &[]).unwrap();
        for f in ["docs", ".ssh"] {
            fs::remove_dir_all(home.join(f)).unwrap();
        }
        restore(&snaps, &snap.name, &home).unwrap();
        let after = describe(&home);
        for (name, was) in &before {
            // The time of the home folder itself changed with the socket.
            assert!(
                name.is_empty() || after.get(name) == Some(was),
                "{name:?}: {was} became {:?}",
                after.get(name)
            );
        }
        assert_eq!(after.len(), before.len());
        assert_eq!(fs::metadata(&home).unwrap().mode() & 0o7777, 0o710);
        fsutil::set_mode(&home.join("read-only"), 0o700).unwrap();
    }

    #[test]
    fn the_replaced_files_are_kept_until_they_are_deleted() {
        let (d, snaps, home) = setup();
        let snap = create(&snaps, &home, &[]).unwrap();
        fs::write(home.join("later"), "written after the snapshot").unwrap();
        restore(&snaps, &snap.name, &home).unwrap();
        let kept = kept_homes(&home);
        assert_eq!(kept.len(), 1);
        assert!(!home.join("later").exists());
        put_home_back(&home, &kept[0].0).unwrap();
        assert!(home.join("later").exists());
        // What was exchanged is kept in turn.
        let kept = kept_homes(&home);
        assert_eq!(kept.len(), 1);
        for bad in ["home", "snapshots", "", "../home", ".droiddesk-home-x"] {
            assert!(
                delete_kept_home(&home, bad).is_err() && put_home_back(&home, bad).is_err(),
                "{bad}"
            );
        }
        delete_kept_home(&home, &kept[0].0).unwrap();
        assert!(kept_homes(&home).is_empty() && home.join("later").exists());
        assert_eq!(
            fs::read_dir(d.path()).unwrap().count(),
            2,
            "only home and snapshots are left"
        );
    }

    #[test]
    fn a_restore_that_was_cut_off_is_repaired() {
        let (_d, snaps, home) = setup();
        let snap = create(&snaps, &home, &[]).unwrap();
        // While unpacking: the files in use were not touched yet.
        fsutil::write(&home.with_file_name(".droiddesk-restore").join("half"), "x").unwrap();
        recover_home(&home).unwrap();
        assert!(home.join("run.sh").exists());
        // Between the two renames.
        fs::rename(
            &home,
            home.with_file_name(".droiddesk-home-20261225-010203"),
        )
        .unwrap();
        recover_home(&home).unwrap();
        assert!(home.join("run.sh").exists() && kept_homes(&home).is_empty());
        fs::rename(&home, home.with_file_name(".droiddesk-before-restore")).unwrap();
        recover_home(&home).unwrap();
        assert!(home.join("run.sh").exists());
        restore(&snaps, &snap.name, &home).unwrap();
        assert!(!home.join("half").exists() && !home.with_file_name(".droiddesk-restore").exists());
    }

    #[test]
    fn any_damage_is_noticed_before_anything_changes() {
        let (d, snaps, home) = setup();
        let snap = create(&snaps, &home, &[]).unwrap();
        fs::write(home.join("later"), "x").unwrap();
        let before = describe(&home);
        let file = snaps.join(&snap.name);
        let good = fs::read(&file).unwrap();
        // Every single byte, and every length.
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x20;
            fs::write(&file, &bad).unwrap();
            assert!(restore(&snaps, &snap.name, &home).is_err(), "byte {at}");
            fs::write(&file, &good[..at]).unwrap();
            assert!(restore(&snaps, &snap.name, &home).is_err(), "length {at}");
        }
        assert_eq!(describe(&home), before);
        assert_eq!(
            fs::read_dir(d.path()).unwrap().count(),
            2,
            "nothing is left behind"
        );
        assert!(restore(&snaps, "../../etc", &home).is_err());
        fs::write(&file, &good).unwrap();
        restore(&snaps, &snap.name, &home).unwrap();
    }

    /// The checksum proves that a file is complete, not who made it.
    #[test]
    fn hostile_snapshots_stay_inside() {
        let (d, snaps, home) = setup();
        let outside = d.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::create_dir(&snaps).unwrap();
        let before = describe(&home);
        let entry = |kind, name: &[u8], link: &str, data: &[u8]| {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(kind);
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_mtime(0);
            h.set_uid(0);
            h.set_gid(0);
            h.as_old_mut().name[..name.len()].copy_from_slice(name);
            h.set_link_name_literal(link).unwrap();
            h.set_cksum();
            (h, data.to_vec())
        };
        use tar::EntryType as T;
        let first = || {
            vec![
                entry(
                    T::Regular,
                    b"snapshot.properties",
                    "",
                    b"version=2\nmode=ubuntu\n",
                ),
                entry(T::Directory, b"home/", "", b""),
            ]
        };
        let link = outside.to_str().unwrap();
        for bad in [
            vec![entry(T::Regular, b"home/../../evil", "", b"x")],
            vec![entry(T::Regular, b"/evil", "", b"x")],
            vec![entry(T::Regular, b"other", "", b"x")],
            vec![
                entry(T::Symlink, b"home/a", link, b""),
                entry(T::Regular, b"home/a/evil", "", b"x"),
            ],
            vec![entry(T::Link, b"home/a", "home/../../outside", b"")],
            vec![entry(T::Block, b"home/a", "", b"")],
        ] {
            let mut tar = tar::Builder::new(vec![]);
            let mut entries = 0;
            for (h, data) in first().iter().chain(&bad) {
                tar.append(h, &data[..]).unwrap();
                entries += 1;
            }
            let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
            gz.write_all(&tar.into_inner().unwrap()).unwrap();
            let mut data = gz.finish().unwrap();
            let footer = Footer {
                entries,
                sum: security::sha256_hex(&data),
            }
            .line();
            data.extend(footer.as_bytes());
            fs::write(snaps.join("DroidDesk-20261225-010203.tar.gz"), data).unwrap();
            assert!(restore(&snaps, "DroidDesk-20261225-010203.tar.gz", &home,).is_err());
        }
        assert_eq!(describe(&home), before);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn a_file_that_cannot_be_saved_is_an_error() {
        if security::own_uid() == 0 {
            // Root may read everything; a home that is missing is the case left to test.
            let d = tempfile::tempdir().unwrap();
            assert!(create(&d.path().join("s"), &d.path().join("none"), &[]).is_err());
            assert_eq!(fs::read_dir(d.path().join("s")).unwrap().count(), 0);
            return;
        }
        let (_d, snaps, home) = setup();
        fsutil::set_mode(&home.join("run.sh"), 0).unwrap();
        let error = create(&snaps, &home, &[]).unwrap_err().to_string();
        assert!(error.contains("run.sh"), "{error}");
        assert_eq!(fs::read_dir(&snaps).unwrap().count(), 0);
    }

    /// Snapshots of 1.3.1, 2.0.0 and 2.1.0.
    #[test]
    fn earlier_snapshots_are_restored() {
        let (_d, snaps, home) = setup();
        fs::create_dir(&snaps).unwrap();
        let name = "DroidDesk-20260801-101112.zip";
        let write = |crc: bool, mode: &str| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
            let plain = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (n, text) in [
                (
                    "snapshot.properties",
                    format!("version=1\nmode={mode}\ncreated=1\n").as_str(),
                ),
                ("packages.txt", "vlc\nbad;name\n"),
                ("home/old/a.txt", "from 1.3.1"),
            ] {
                zip.start_file(n, plain).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.add_directory("home/.ssh/", plain.unix_permissions(0o700))
                .unwrap();
            zip.start_file("home/.ssh/id", plain.unix_permissions(0o600))
                .unwrap();
            zip.write_all(b"secret").unwrap();
            zip.add_symlink("home/link", "old/a.txt", plain).unwrap();
            let mut data = zip.finish().unwrap().into_inner();
            if !crc {
                let at = data.windows(6).position(|w| w == b"secret").unwrap();
                data[at] = b'S';
            }
            fs::write(snaps.join(name), data).unwrap();
        };
        write(false, "chroot");
        let before = describe(&home);
        assert!(restore(&snaps, name, &home)
            .unwrap_err()
            .to_string()
            .contains("restore"));
        assert_eq!(describe(&home), before);
        write(true, "chroot");
        assert_eq!(list(&snaps)[0].name, name);
        fsutil::set_mode(&home, 0o711).unwrap();
        assert_eq!(restore(&snaps, name, &home).unwrap().packages, ["vlc"]);
        assert_eq!(fs::read_to_string(home.join("link")).unwrap(), "from 1.3.1");
        let mode = |p: &str| fs::metadata(home.join(p)).unwrap().mode() & 0o7777;
        assert_eq!(
            (mode(".ssh"), mode(".ssh/id"), mode("")),
            (0o700, 0o600, 0o711)
        );
        assert!(home
            .with_file_name(&kept_homes(&home)[0].0)
            .join("run.sh")
            .exists());
        // Files of the Termux system come beside the others, whose settings they must not replace.
        let before = describe(&home);
        write(true, "native");
        for expected in ["DroidDesk-2", "DroidDesk-2-2"] {
            let done = restore(&snaps, name, &home).unwrap();
            assert_eq!(done.folder.as_deref(), Some(expected));
            assert!(done.packages.is_empty());
            let text = fs::read_to_string(home.join(expected).join("link")).unwrap();
            assert_eq!(text, "from 1.3.1");
        }
        fsutil::remove_any(&home.join("DroidDesk-2")).unwrap();
        fsutil::remove_any(&home.join("DroidDesk-2-2")).unwrap();
        assert_eq!(describe(&home).len(), before.len());
        write(true, "other");
        assert!(restore(&snaps, name, &home).is_err());
    }

    #[test]
    fn dates() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_709_210_096), "20240229-123456");
        assert_eq!(display_date(1_709_210_096), "29 Feb 2024, 12:34 UTC");
        assert_eq!(
            display_stamp(&stamp(1_709_210_096)),
            display_date(1_709_210_096)
        );
        assert!(security::is_snapshot_name(&format!(
            "DroidDesk-{}.tar.gz",
            stamp(1_800_000_000)
        )));
    }
}
