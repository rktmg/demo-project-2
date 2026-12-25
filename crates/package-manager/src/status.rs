// SPDX-License-Identifier: GPL-3.0-only
//! Reader for dpkg's status database.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub description: String,
    pub section: String,
    pub installed: bool,
    /// Ships at least one menu entry.
    pub gui: bool,
    /// Part of the base system, by the distribution's own mark.
    pub core: bool,
}

impl Package {
    pub fn removable(&self) -> bool {
        !crate::is_protected(&self.name)
    }
}

/// Snapshot of the database at the time of [`Database::read`].
#[derive(Default)]
pub struct Database {
    packages: BTreeMap<String, (Package, bool)>,
    info_dir: Option<PathBuf>,
    /// Neither installed nor removed: unpacked, half installed or not configured.
    unfinished: Vec<String>,
    /// Cut off while their files were replaced. Only a new copy of the package helps.
    damaged: Vec<String>,
    /// dpkg was ended before it could write down what it did.
    journal: bool,
}

impl Database {
    /// `info_dir` enables [`Package::gui`], which needs the per-package file lists.
    pub fn read(status: &Path, info_dir: Option<PathBuf>) -> Self {
        let text = std::fs::read(status)
            .map(|d| String::from_utf8_lossy(&d).into_owned())
            .unwrap_or_default();
        let mut db = Self {
            info_dir,
            ..Self::default()
        };
        // dpkg empties this folder at the end of every run.
        db.journal = std::fs::read_dir(status.with_file_name("updates"))
            .is_ok_and(|mut d| d.next().is_some());
        for paragraph in text.split("\n\n") {
            let field = |name: &str| {
                paragraph
                    .lines()
                    .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
                    .map(str::trim)
                    .unwrap_or_default()
            };
            let (name, state) = (field("Package"), field("Status"));
            if name.is_empty() {
                continue;
            }
            // "install reinstreq half-installed": what is wanted, a flag, what is.
            let damaged = state.split(' ').nth(1) == Some("reinstreq");
            let state = state.rsplit(' ').next().unwrap_or_default();
            if damaged {
                db.damaged.push(name.to_owned());
            }
            if damaged || !matches!(state, "installed" | "not-installed" | "config-files") {
                db.unfinished.push(name.to_owned());
            }
            let installed = state == "installed" && !damaged;
            let description = field("Description").to_owned();
            let section = match field("Section") {
                "" => category(name, &description).to_owned(),
                s => s.to_owned(),
            };
            let package = Package {
                name: name.to_owned(),
                version: field("Version").to_owned(),
                description,
                section,
                installed,
                gui: false,
                core: field("Essential") == "yes"
                    || matches!(field("Priority"), "required" | "important"),
            };
            // Multi-arch duplicates: an installed one wins.
            match db.packages.get(name) {
                Some((_, true)) if !installed => {}
                _ => drop(db.packages.insert(name.to_owned(), (package, installed))),
            }
        }
        db
    }

    pub fn is_installed(&self, name: &str) -> bool {
        self.packages.get(name).is_some_and(|p| p.1)
    }

    /// A package operation was cut off, or a package could not be configured.
    pub fn has_unfinished(&self) -> bool {
        self.journal || !self.unfinished.is_empty()
    }

    pub fn unfinished(&self) -> &[String] {
        &self.unfinished
    }

    pub fn damaged(&self) -> &[String] {
        &self.damaged
    }

    pub fn get(&self, name: &str) -> Option<Package> {
        let (package, installed) = self.packages.get(name)?;
        installed.then(|| Package {
            gui: self.provides_menu_entry(name),
            ..package.clone()
        })
    }

    pub fn installed_names(&self) -> Vec<String> {
        self.packages
            .iter()
            .filter(|(_, p)| p.1)
            .map(|(n, _)| n.clone())
            .collect()
    }

    pub fn installed_count(&self) -> usize {
        self.packages.values().filter(|p| p.1).count()
    }

    /// Files of a package as recorded by dpkg.
    pub fn files(&self, name: &str) -> Vec<String> {
        let Some(dir) = &self.info_dir else {
            return vec![];
        };
        ["", ":arm64", ":aarch64"]
            .iter()
            .find_map(|arch| std::fs::read_to_string(dir.join(format!("{name}{arch}.list"))).ok())
            .map(|t| t.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    pub fn menu_entries(&self, name: &str) -> Vec<String> {
        self.files(name)
            .into_iter()
            .filter(|f| f.contains("/share/applications/") && f.ends_with(".desktop"))
            .collect()
    }

    fn provides_menu_entry(&self, name: &str) -> bool {
        !self.menu_entries(name).is_empty()
    }
}

/// Rough category for repositories that do not publish a useful `Section`.
pub fn category(name: &str, description: &str) -> &'static str {
    let text = format!("{name} {description}").to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if any(&["browser", "firefox", "chromium"]) {
        "Internet"
    } else if any(&["editor", "compiler", "git", "python", "nodejs", " ide"]) {
        "Development"
    } else if any(&["image", "photo", "graphics", "gimp", "blender"]) {
        "Graphics"
    } else if any(&["audio", "video", "media", "music", "vlc"]) {
        "Multimedia"
    } else if any(&["office", "document", "spreadsheet", "pdf"]) {
        "Office"
    } else {
        "System"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_states_and_continuation_lines() {
        let d = tempfile::tempdir().unwrap();
        let info = d.path().join("info");
        std::fs::create_dir(&info).unwrap();
        std::fs::write(
            info.join("gimp.list"),
            "/.\n/data/data/com.termux/files/usr/share/applications/gimp.desktop\n",
        )
        .unwrap();
        let status = d.path().join("status");
        std::fs::write(
            &status,
            "Package: gimp\nStatus: install ok installed\nVersion: 3.0\nDescription: Image editor\n Status: a trap in the long text\n\nPackage: old\nStatus: deinstall ok config-files\n\nPackage: half\nStatus: install ok half-configured\n",
        )
        .unwrap();
        let db = Database::read(&status, Some(info));
        assert_eq!(db.installed_names(), ["gimp"]);
        assert!(db.has_unfinished() && !db.is_installed("half") && !db.is_installed("old"));
        let gimp = db.get("gimp").unwrap();
        assert_eq!(
            (gimp.version.as_str(), gimp.gui, gimp.section.as_str()),
            ("3.0", true, "Development")
        );
        assert!(db.get("old").is_none());
    }

    #[test]
    fn traces_of_an_interruption_are_seen() {
        let d = tempfile::tempdir().unwrap();
        let status = d.path().join("status");
        std::fs::write(
            &status,
            "Package: font\nStatus: install reinstreq half-installed\n\nPackage: lib\nStatus: install reinstreq installed\n\nPackage: a\nStatus: install ok triggers-pending\n\nPackage: b\nStatus: hold ok installed\n",
        )
        .unwrap();
        let db = Database::read(&status, None);
        assert_eq!(
            (db.damaged(), db.unfinished()),
            (
                &["font", "lib"].map(String::from)[..],
                &["font", "lib", "a"].map(String::from)[..]
            )
        );
        assert!(db.has_unfinished() && !db.is_installed("lib") && db.is_installed("b"));
        // The database looks complete, but the last steps are only in the journal.
        std::fs::write(&status, "Package: a\nStatus: install ok installed\n").unwrap();
        std::fs::create_dir(d.path().join("updates")).unwrap();
        assert!(!Database::read(&status, None).has_unfinished());
        std::fs::write(d.path().join("updates/0001"), "").unwrap();
        assert!(Database::read(&status, None).has_unfinished());
    }

    #[test]
    fn missing_database_is_empty() {
        let db = Database::read(Path::new("/nonexistent"), None);
        assert!(db.installed_names().is_empty() && !db.has_unfinished());
    }

    #[test]
    fn reads_the_shipped_bootstrap_database() {
        // The bootstrap's own status file, extracted by the linux crate's tests, has this shape.
        let d = tempfile::tempdir().unwrap();
        let status = d.path().join("status");
        std::fs::write(&status, "Package: apt\nStatus: install ok installed\nArchitecture: aarch64\nVersion: 2.8.1\nMaintainer: x\n\n").unwrap();
        assert!(Database::read(&status, None).is_installed("apt"));
    }
}
