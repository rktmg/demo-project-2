// SPDX-License-Identifier: GPL-3.0-only
//! Backups of the Linux home directory plus the list of installed packages.
//! The archive format is the one written by DroidDesk 1.x; symlinks are additionally kept.
use droiddesk_core::{fsutil, Error, IoContext, Result, RuntimeMode};
use droiddesk_security as security;
use std::fs;
use std::io::{BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotInfo {
    pub name: String,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub created: u64,
}

fn zip_err(e: zip::result::ZipError) -> Error {
    Error::other(format!("snapshot archive: {e}"))
}

fn info(path: &Path) -> Option<SnapshotInfo> {
    let meta = fs::metadata(path).ok()?;
    Some(SnapshotInfo {
        name: path.file_name()?.to_str()?.to_owned(),
        size: meta.len(),
        created: meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs(),
    })
}

/// Newest first.
pub fn list(dir: &Path) -> Vec<SnapshotInfo> {
    let mut all: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(security::is_snapshot_name))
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

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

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
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", t / 3600, t / 60 % 60, t % 60)
}

/// "24 Dec 2026, 13:56 UTC"
pub fn display_date(secs: u64) -> String {
    let (y, m, d) = civil((secs / 86_400) as i64);
    let month = MONTHS[m as usize - 1];
    format!("{d} {month} {y}, {:02}:{:02} UTC", secs % 86_400 / 3600, secs / 60 % 60)
}

/// "24 Dec 2026, 13:56 UTC" from `20261224-135600`.
pub fn display_stamp(stamp: &str) -> String {
    let n = |at: std::ops::Range<usize>| stamp.get(at).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
    format!("{} {} {}, {:02}:{:02} UTC", n(6..8), MONTHS[n(4..6).clamp(1, 12) - 1], n(0..4), n(9..11), n(11..13))
}

pub fn create(dir: &Path, home: &Path, mode: RuntimeMode, packages: &[String]) -> Result<SnapshotInfo> {
    fs::create_dir_all(dir).context("create snapshot directory")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let path = dir.join(format!("DroidDesk-{}.zip", stamp(now.as_secs())));
    let partial = path.with_extension("part");
    let result = write_archive(&partial, home, mode, packages, now.as_millis())
        .and_then(|_| fs::rename(&partial, &path).context("finish snapshot"));
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result?;
    info(&path).ok_or_else(|| Error::other("snapshot disappeared"))
}

fn write_archive(path: &Path, home: &Path, mode: RuntimeMode, packages: &[String], millis: u128) -> Result<()> {
    let file = fs::File::create(path).context(format!("create {}", path.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let plain = SimpleFileOptions::default().large_file(true);
    let text = |zip: &mut zip::ZipWriter<_>, name: &str, content: String| -> Result<()> {
        zip.start_file(name, plain).map_err(zip_err)?;
        zip.write_all(content.as_bytes()).context("write snapshot")
    };
    text(&mut zip, "snapshot.properties", format!("version=1\nmode={}\ncreated={millis}\n", mode.snapshot_name()))?;
    text(&mut zip, "packages.txt", packages.iter().map(|p| format!("{p}\n")).collect())?;
    let mut stack = vec![(home.to_path_buf(), "home".to_owned())];
    while let Some((dir, prefix)) = stack.pop() {
        for entry in fs::read_dir(&dir).context(format!("list {}", dir.display()))?.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                log::warn!("snapshot skips a file with a non-UTF-8 name in {}", dir.display());
                continue;
            };
            let (path, name) = (entry.path(), format!("{prefix}/{name}"));
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            let options = plain.unix_permissions(meta.mode() & 0o7777);
            if meta.is_symlink() {
                if let Some(target) = fs::read_link(&path).ok().and_then(|t| t.to_str().map(str::to_owned)) {
                    zip.add_symlink(name, target, options).map_err(zip_err)?;
                }
            } else if meta.is_dir() {
                zip.add_directory(format!("{name}/"), options).map_err(zip_err)?;
                stack.push((path, name));
            } else if meta.is_file() {
                match fs::File::open(&path) {
                    Ok(mut source) => {
                        zip.start_file(name, options).map_err(zip_err)?;
                        std::io::copy(&mut source, &mut zip).context(format!("back up {}", path.display()))?;
                    }
                    Err(e) => log::warn!("snapshot skips {}: {e}", path.display()),
                }
            }
        }
    }
    zip.finish().map_err(zip_err)?.flush().context("finish snapshot")
}

/// Replaces `home` and returns the packages recorded in the snapshot. On any error the previous
/// home directory is put back.
pub fn restore(dir: &Path, name: &str, home: &Path, mode: RuntimeMode) -> Result<Vec<String>> {
    let archive = checked(dir, name)?;
    let parent = home.parent().ok_or_else(|| Error::other("home has no parent"))?;
    let staging = parent.join(".droiddesk-restore");
    fsutil::remove_any(&staging)?;
    fs::create_dir_all(&staging).context("create staging directory")?;
    let packages = match unpack(&archive, &staging, mode) {
        Ok(packages) => packages,
        Err(e) => {
            fsutil::remove_any(&staging)?;
            return Err(e);
        }
    };
    let rollback = parent.join(".droiddesk-before-restore");
    fsutil::remove_any(&rollback)?;
    if home.exists() {
        fs::rename(home, &rollback).context("set the current home aside")?;
    }
    if let Err(e) = fs::rename(&staging, home) {
        let _ = fs::rename(&rollback, home);
        return Err(Error::io("activate restored home", e));
    }
    fsutil::remove_any(&rollback)?;
    Ok(packages)
}

fn unpack(archive: &Path, target: &Path, mode: RuntimeMode) -> Result<Vec<String>> {
    let file = fs::File::open(archive).context(format!("open {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(zip_err)?;
    let mut read_text = |name: &str| -> Result<String> {
        let mut text = String::new();
        zip.by_name(name).map_err(zip_err)?.take(8 << 20).read_to_string(&mut text).context("read snapshot")?;
        Ok(text)
    };
    let properties = read_text("snapshot.properties")?;
    let recorded = properties.lines().find_map(|l| l.strip_prefix("mode="));
    if recorded != Some(mode.snapshot_name()) {
        return Err(Error::Invalid("This snapshot belongs to a different Linux runtime mode".into()));
    }
    let packages = read_text("packages.txt")?;
    let mut links = vec![];
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(zip_err)?;
        let Some(relative) = entry.name().strip_prefix("home/").filter(|r| !r.is_empty()).map(str::to_owned) else { continue };
        let out = security::safe_join(target, &relative)?;
        if entry.is_symlink() {
            let mut link = String::new();
            entry.read_to_string(&mut link).context("read link")?;
            links.push((out, link));
            continue;
        }
        if entry.is_dir() {
            fs::create_dir_all(&out).context(format!("create {}", out.display()))?;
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
    let mut packages: Vec<_> = packages.lines().filter(|p| security::is_safe_package_name(p)).map(str::to_owned).collect();
    packages.sort();
    packages.dedup();
    Ok(packages)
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

    #[test]
    fn round_trip() {
        let (_d, snaps, home) = setup();
        let snap = create(&snaps, &home, RuntimeMode::Native, &["vlc".into(), "gimp".into()]).unwrap();
        assert_eq!(list(&snaps), std::slice::from_ref(&snap));
        fs::write(home.join("docs/a.txt"), "changed").unwrap();
        fs::write(home.join("later"), "x").unwrap();
        assert_eq!(restore(&snaps, &snap.name, &home, RuntimeMode::Native).unwrap(), ["gimp", "vlc"]);
        assert_eq!(fs::read_to_string(home.join("link")).unwrap(), "one");
        assert!(!home.join("later").exists() && home.join("empty").is_dir());
        assert!(fsutil::is_executable(&home.join("run.sh")));
        delete(&snaps, &snap.name).unwrap();
        assert!(list(&snaps).is_empty());
    }

    #[test]
    fn wrong_mode_or_damage_leaves_home_untouched() {
        let (_d, snaps, home) = setup();
        let snap = create(&snaps, &home, RuntimeMode::Native, &[]).unwrap();
        assert!(restore(&snaps, &snap.name, &home, RuntimeMode::Chroot).is_err());
        let file = snaps.join(&snap.name);
        let mut data = fs::read(&file).unwrap();
        let middle = data.len() / 3;
        data[middle..middle + 40].fill(0xaa);
        fs::write(&file, data).unwrap();
        let _ = restore(&snaps, &snap.name, &home, RuntimeMode::Native);
        assert!(home.join("run.sh").exists());
        assert!(restore(&snaps, "../../etc", &home, RuntimeMode::Native).is_err());
    }

    #[test]
    fn dates() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_709_210_096), "20240229-123456");
        assert_eq!(display_date(1_709_210_096), "29 Feb 2024, 12:34 UTC");
        assert!(security::is_snapshot_name(&format!("DroidDesk-{}.zip", stamp(1_800_000_000))));
    }
}
