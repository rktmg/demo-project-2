// SPDX-License-Identifier: GPL-3.0-only
//! What updates replaced, and the way back.
//!
//! apt keeps a log of all versions. That is the whole history: no copies of packages are kept. A
//! way back is offered only while a repository still has the earlier version, and nothing is
//! changed before that package was downloaded and matched the repository's signed checksum.
use crate::{is_protected, Apt, Database};
use droiddesk_core::{Error, NoProgress, Progress, Result};
use droiddesk_security::is_safe_package_name;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// An update that is still in effect.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub name: String,
    pub from: String,
    pub to: String,
    /// As apt wrote it, "2026-12-25".
    pub date: String,
    /// The repositories offer `from`.
    pub available: bool,
}

/// How much of the log is read, and how many updates are listed.
const LOG_LIMIT: u64 = 2 << 20;
const LISTED: usize = 60;

/// The latest update of each package that the user or the setup chose, newest first. `root` is the
/// folder that holds `var`. Libraries and the base system are left out: others are built on them.
pub fn updates(root: &Path, db: &Database) -> Vec<Change> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(root.join("var/log/apt/history.log"))?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(LOG_LIMIT)))?;
        let mut data = vec![];
        file.take(LOG_LIMIT).read_to_end(&mut data)?;
        Ok(data)
    };
    let text = read().unwrap_or_default();
    let mut changes = parse(&String::from_utf8_lossy(&text));
    let states =
        std::fs::read_to_string(root.join("var/lib/apt/extended_states")).unwrap_or_default();
    let automatic: HashSet<&str> = states
        .split("\n\n")
        .filter(|s| s.contains("Auto-Installed: 1"))
        .filter_map(|s| s.lines().find_map(|l| l.strip_prefix("Package: ")))
        .collect();
    // Later changes, removals and failures show in the version that is there now.
    changes.retain(|c| {
        !automatic.contains(c.name.as_str())
            && db
                .get(&c.name)
                .is_some_and(|p| p.version == c.to && !p.core && !p.section.ends_with("libs"))
    });
    changes.truncate(LISTED);
    changes
}

fn parse(log: &str) -> Vec<Change> {
    let mut found: Vec<Change> = vec![];
    let mut date = "";
    for line in log.lines() {
        if let Some(d) = line.strip_prefix("Start-Date: ") {
            date = d.split_whitespace().next().unwrap_or("");
        } else if let Some(list) = line.strip_prefix("Upgrade: ") {
            // "vlc:arm64 (3.0-1, 3.1-1), htop:arm64 (3.3, 3.4)"
            for item in list.split("), ") {
                let Some((name, versions)) = item.trim_end_matches(')').split_once(" (") else {
                    continue;
                };
                let name = name.split(':').next().unwrap_or(name);
                let mut versions = versions.split(", ");
                let (Some(from), Some(to)) = (versions.next(), versions.next()) else {
                    continue;
                };
                if !is_safe_package_name(name)
                    || is_protected(name)
                    || !is_version(from)
                    || !is_version(to)
                {
                    continue;
                }
                found.retain(|c| c.name != name);
                found.push(Change {
                    name: name.into(),
                    from: from.into(),
                    to: to.into(),
                    date: date.into(),
                    available: false,
                });
            }
        }
    }
    found.reverse();
    found
}

/// Starts with a digit, so it can never be read as an option.
fn is_version(text: &str) -> bool {
    text.len() < 200
        && text.starts_with(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+~:-".contains(c))
}

impl Apt<'_> {
    /// Finds out for which of them the earlier version can still be had.
    pub fn mark_available(&self, changes: &mut [Change]) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let mut argv = vec!["apt-cache", "madison"];
        argv.extend(changes.iter().map(|c| c.name.as_str()));
        // It fails if one of the names is unknown, and lists the others all the same.
        let text = self.runner.query(&argv)?.text;
        let offers: Vec<(&str, &str)> = text
            .lines()
            .filter_map(|l| {
                let mut fields = l.split('|').map(str::trim);
                let (name, version, source) = (fields.next()?, fields.next()?, fields.next()?);
                source.ends_with("Packages").then_some((name, version))
            })
            .collect();
        for c in changes {
            c.available = offers.contains(&(c.name.as_str(), c.from.as_str()));
        }
        Ok(())
    }

    /// Puts an earlier version of a package in place.
    pub fn go_back(&self, name: &str, version: &str, progress: &dyn Progress) -> Result<()> {
        if !is_safe_package_name(name) || !is_version(version) {
            return Err(Error::Invalid(format!(
                "Invalid package version: {name} {version}"
            )));
        }
        if is_protected(name) {
            return Err(Error::Invalid(format!(
                "The desktop needs {name}, so it stays at its present version."
            )));
        }
        let wanted = format!("{name}={version}");
        progress.step(0.1, "Downloading the earlier version...");
        // apt compares each file with the checksum in the signed lists. Nothing is changed yet.
        let fetched = self.change(
            true,
            &["install", "--download-only", "--allow-downgrades", "-y"],
            &[&wanted],
            &NoProgress,
        )?;
        self.cancelled()?;
        if !fetched.success() {
            log::warn!("{}", fetched.text);
            if fetched.text.contains("unmet dependencies") {
                return Err(Error::NotReady(format!("{name} {version} does not fit the other packages that are installed now. Nothing was changed.")));
            }
            return Err(Error::NotReady(format!("Version {version} of {name} cannot be had any more, or not right now. Nothing was changed.")));
        }
        progress.step(0.5, "Putting the earlier version in place...");
        let output = self.change(
            true,
            &["install", "--allow-downgrades", "-y"],
            &[&wanted],
            &NoProgress,
        )?;
        self.settle()?;
        if self
            .runner
            .database()
            .get(name)
            .is_some_and(|p| p.version == version)
        {
            return Ok(());
        }
        self.cancelled()?;
        Err(Error::Command {
            program: format!("installing {wanted}"),
            status: output.status.code(),
            output: output.text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Fake;

    const LOG: &str = "\nStart-Date: 2026-12-01  10:00:00\nCommandline: apt-get install -y vlc\nInstall: vlc:arm64 (3.0-1)\nEnd-Date: 2026-12-01  10:01:00\n\n\
        Start-Date: 2026-12-10  10:00:00\nUpgrade: vlc:arm64 (3.0-1, 3.1-1), htop:arm64 (1:3.3~rc1+b2, 1:3.4), pulseaudio:arm64 (1, 2)\nEnd-Date: x\n\n\
        Start-Date: 2026-12-20  10:00:00\nUpgrade: vlc:arm64 (3.1-1, 3.2-1), evil:arm64 (--allow, 2), gone:arm64 (1, 2)\nEnd-Date: x\n";

    fn change(name: &str, from: &str, to: &str, date: &str) -> Change {
        Change {
            name: name.into(),
            from: from.into(),
            to: to.into(),
            date: date.into(),
            available: false,
        }
    }

    fn status(packages: &[(&str, &str)]) -> String {
        packages
            .iter()
            .map(|(n, v)| format!("Package: {n}\nStatus: install ok installed\nVersion: {v}\n\n"))
            .collect()
    }

    #[test]
    fn only_updates_in_effect_are_listed() {
        let d = tempfile::tempdir().unwrap();
        let (log, db) = (
            d.path().join("var/log/apt/history.log"),
            d.path().join("status"),
        );
        let states = d.path().join("var/lib/apt/extended_states");
        for f in [&log, &states] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        }
        assert!(
            updates(d.path(), &Database::read(&db, None)).is_empty(),
            "no log is no history"
        );
        std::fs::write(&log, LOG).unwrap();
        std::fs::write(
            &db,
            status(&[
                ("vlc", "3.2-1"),
                ("htop", "1:3.4"),
                ("pulseaudio", "2"),
                ("evil", "2"),
            ]),
        )
        .unwrap();
        let expected = [
            change("vlc", "3.1-1", "3.2-1", "2026-12-20"),
            change("htop", "1:3.3~rc1+b2", "1:3.4", "2026-12-10"),
        ];
        assert_eq!(updates(d.path(), &Database::read(&db, None)), expected);
        // Not the parts that others are built on.
        std::fs::write(&states, "Package: vlc\nArchitecture: arm64\nAuto-Installed: 1\n\nPackage: htop\nAuto-Installed: 0\n").unwrap();
        assert_eq!(updates(d.path(), &Database::read(&db, None)), expected[1..]);
        for mark in [
            "Essential: yes",
            "Priority: required",
            "Section: universe/libs",
        ] {
            std::fs::write(
                &db,
                status(&[("htop", "1:3.4")]).replace("Version", &format!("{mark}\nVersion")),
            )
            .unwrap();
            assert!(
                updates(d.path(), &Database::read(&db, None)).is_empty(),
                "{mark}"
            );
        }
        std::fs::remove_file(&states).unwrap();
        // Went back already.
        std::fs::write(&db, status(&[("vlc", "3.1-1")])).unwrap();
        assert!(updates(d.path(), &Database::read(&db, None)).is_empty());
    }

    #[test]
    fn the_way_back_needs_the_real_package() {
        let madison = "       vlc |      3.2-1 | http://x noble-updates/universe arm64 Packages\n       vlc |      3.1-1 | http://x noble/universe arm64 Packages\n      htop |  1:3.4 | http://x noble/main arm64 Packages\n      htop | 1:3.3 | http://x noble/main Sources\n";
        let f = Fake::new("", &[(0, madison)]);
        let mut list = [
            change("vlc", "3.1-1", "3.2-1", ""),
            change("htop", "1:3.3", "1:3.4", ""),
        ];
        Apt::new(&f).mark_available(&mut list).unwrap();
        assert_eq!(
            list.map(|c| c.available),
            [true, false],
            "sources are not a package"
        );
        assert_eq!(f.calls(), ["apt-cache madison vlc htop"]);

        // The download fails: nothing else is run.
        let f = Fake::new(
            &status(&[("vlc", "3.2-1")]),
            &[(100, "E: Version '3.1-1' for 'vlc' was not found")],
        );
        let e = Apt::new(&f)
            .go_back("vlc", "3.1-1", &NoProgress)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("Nothing was changed") && f.calls().len() == 1,
            "{e} {:?}",
            f.calls()
        );
        assert!(f.calls()[0].ends_with("install --download-only --allow-downgrades -y vlc=3.1-1"));

        let f = Fake::new(
            &status(&[("vlc", "3.2-1")]),
            &[(100, "The following packages have unmet dependencies:")],
        );
        assert!(Apt::new(&f)
            .go_back("vlc", "3.1-1", &NoProgress)
            .unwrap_err()
            .to_string()
            .contains("does not fit"));

        let f = Fake::new(
            &status(&[("vlc", "3.2-1")]),
            &[
                (0, ""),
                (
                    0,
                    "db:Package: vlc\nStatus: install ok installed\nVersion: 3.1-1\n",
                ),
            ],
        );
        Apt::new(&f).go_back("vlc", "3.1-1", &NoProgress).unwrap();
        // apt says yes, but the version is still the other one.
        let f = Fake::new(&status(&[("vlc", "3.2-1")]), &[(0, ""), (0, "")]);
        assert!(Apt::new(&f).go_back("vlc", "3.1-1", &NoProgress).is_err());
        for (name, version) in [
            ("vlc", "--force"),
            ("vlc", "1 2"),
            ("-x", "1"),
            ("pulseaudio", "1"),
        ] {
            let f = Fake::new("", &[]);
            assert!(
                Apt::new(&f).go_back(name, version, &NoProgress).is_err() && f.calls().is_empty(),
                "{name} {version}"
            );
        }
    }
}
