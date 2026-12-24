// SPDX-License-Identifier: GPL-3.0-only
//! apt/dpkg driver shared by both runtimes. apt itself is the upstream program.
#![forbid(unsafe_code)]

pub mod catalog;
pub mod status;

use droiddesk_core::{Error, Progress, Result};
use droiddesk_process::{CancelToken, Output};
use droiddesk_security::{is_safe_package_name, is_safe_search};
pub use status::{Database, Package};
use std::collections::HashSet;
use std::time::Duration;

const CONFIGURE_LIMIT: Duration = Duration::from_secs(90);
const FIX_LIMIT: Duration = Duration::from_secs(120);
const UPDATE_LIMIT: Duration = Duration::from_secs(120);

/// Executes package tools inside one of the userspaces.
pub trait Runner: Sync {
    /// Runs `argv` with output streamed to the log. A non-zero exit is not an `Err`.
    fn run(&self, argv: &[&str], limit: Option<Duration>) -> Result<Output>;
    /// Runs quietly, for queries.
    fn query(&self, argv: &[&str]) -> Result<Output>;
    /// Called whenever packages may have been unpacked.
    fn after_unpack(&self) {}
    /// True for a userspace that DroidDesk moved to another folder, where a new version of the
    /// packages in [`HELD`] can break what was adapted.
    fn relocated(&self) -> bool {
        true
    }
    fn cancel_token(&self) -> &CancelToken;
    fn database(&self) -> Database;
}

/// Never removed, and never upgraded in the relocated runtime.
const HELD: &[&str] = &[
    "apt", "bash", "coreutils", "dpkg", "termux-tools", "termux-am", "glibc-repo", "x11-repo", "tur-repo", "pulseaudio",
    "dbus", "python", "xfce4", "xfce4-session", "xfce4-panel", "xfdesktop", "xfwm4", "xfconf", "thunar", "xorg-xrandr",
];
/// Never removed either. They do get upgrades: Qt and Plasma programs only work with the
/// libraries that they were built with.
const NEEDED: &[&str] = &[
    "lxqt", "lxqt-session", "lxqt-panel", "openbox", "pcmanfm-qt", "mate", "mate-session-manager", "mate-panel", "marco", "caja",
    "plasma-desktop", "plasma-workspace", "kwin-x11",
];

pub fn is_protected(package: &str) -> bool {
    HELD.contains(&package) || NEEDED.contains(&package)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Upgrade {
    pub name: String,
    pub installed: String,
    pub available: String,
}

pub struct Apt<'a> {
    runner: &'a dyn Runner,
}

impl<'a> Apt<'a> {
    pub fn new(runner: &'a dyn Runner) -> Self {
        Self { runner }
    }

    fn cancelled(&self) -> Result<()> {
        self.runner.cancel_token().check()
    }

    fn install_command<'p>(&self, action: &[&'p str], packages: &[&'p str]) -> Vec<&'p str> {
        let mut argv = vec!["apt-get", "-o", "Dpkg::Options::=--force-confdef", "-o", "Dpkg::Options::=--force-confold"];
        argv.extend(action);
        argv.extend(packages);
        argv
    }

    pub fn update(&self) -> Result<()> {
        self.runner.run(&["apt-get", "update"], Some(UPDATE_LIMIT))?.check("apt-get update").map(drop)
    }

    /// Finishes packages that an interrupted run left half-configured.
    pub fn configure_pending(&self) -> Result<()> {
        self.runner.run(&["dpkg", "--configure", "-a"], Some(CONFIGURE_LIMIT))?.check("dpkg --configure").map(drop)
    }

    /// Whether the package lists know this package.
    pub fn is_available(&self, package: &str) -> bool {
        is_safe_package_name(package) && self.runner.query(&["apt-cache", "show", "--no-all-versions", package]).is_ok_and(|o| o.success())
    }

    pub fn is_installed(&self, package: &str) -> bool {
        self.runner.database().is_installed(package)
    }

    /// Installs packages, with the recovery steps a relocated userspace needs: maintainer
    /// scripts are fixed after unpacking, then apt completes missing dependencies and dpkg
    /// finishes the configuration. Success means dpkg lists every package as installed.
    fn install_once(&self, packages: &[&str]) -> Result<()> {
        let first = self.runner.run(&self.install_command(&["install", "-y"], packages), None)?;
        self.cancelled()?;
        self.runner.after_unpack();
        let db = self.runner.database();
        if first.success() && packages.iter().all(|p| db.is_installed(p)) && !db.has_unfinished() {
            return Ok(());
        }
        // The outcome of the repair is judged by the database below, not by its exit code.
        let _ = self.runner.run(&self.install_command(&["--fix-broken", "install", "-y"], &[]), Some(FIX_LIMIT))?;
        self.cancelled()?;
        self.runner.after_unpack();
        let configured = self.runner.run(&["dpkg", "--configure", "-a"], Some(CONFIGURE_LIMIT))?;
        self.cancelled()?;
        let db = self.runner.database();
        let missing: Vec<&str> = packages.iter().copied().filter(|p| !db.is_installed(p)).collect();
        if !missing.is_empty() {
            return Err(Error::Command {
                program: format!("installing {}", missing.join(", ")),
                status: first.status.code(),
                output: first.text,
            });
        }
        configured.check("dpkg --configure").map(drop)
    }

    /// Installs with the existing package lists and refreshes them only if that fails, so one
    /// mirror in the middle of a sync does not block packages from the healthy ones.
    pub fn install(&self, packages: &[&str], progress: &dyn Progress) -> Result<()> {
        if let Some(bad) = packages.iter().find(|p| !is_safe_package_name(p)) {
            return Err(Error::Invalid(format!("Invalid package name: {bad}")));
        }
        let db = self.runner.database();
        let missing: Vec<&str> = packages.iter().copied().filter(|p| !db.is_installed(p)).collect();
        if missing.is_empty() {
            return Ok(());
        }
        progress.step(0.0, &format!("Installing {}...", missing.join(", ")));
        match self.install_once(&missing) {
            Ok(()) => return Ok(()),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => log::warn!("first attempt failed: {e}"),
        }
        progress.step(0.5, "Refreshing package repositories and retrying...");
        if let Err(e) = self.update() {
            // Healthy repositories were still refreshed; the retry decides.
            log::warn!("{e}");
        }
        self.cancelled()?;
        self.install_once(&missing)
    }

    /// Upgrades specific packages even though they are installed already.
    pub fn upgrade(&self, packages: &[&str]) -> Result<()> {
        let output = self.runner.run(&self.install_command(&["install", "--only-upgrade", "-y"], packages), None)?;
        self.cancelled()?;
        self.runner.after_unpack();
        self.configure_pending()?;
        output.check("apt-get").map(drop)
    }

    pub fn remove(&self, package: &str) -> Result<()> {
        if !is_safe_package_name(package) || is_protected(package) {
            return Err(Error::Invalid("This package is required by DroidDesk".into()));
        }
        let plan = self.runner.query(&["apt-get", "--simulate", "remove", package])?.check("apt-get --simulate")?;
        if let Some(needed) = planned_removals(&plan).find(|p| is_protected(p)) {
            return Err(Error::Invalid(format!("Removing {package} would also remove {needed}, which is required by DroidDesk")));
        }
        let output = self.runner.run(&["apt-get", "remove", "-y", package], None)?;
        self.cancelled()?;
        self.runner.after_unpack();
        self.configure_pending()?;
        output.check("apt-get remove")?;
        if self.is_installed(package) { Err(Error::other(format!("{package} is still installed"))) } else { Ok(()) }
    }

    pub fn clean(&self) -> Result<()> {
        self.runner.run(&["apt-get", "clean"], Some(UPDATE_LIMIT))?.check("apt-get clean").map(drop)
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Package>> {
        let query = query.trim();
        if !is_safe_search(query) {
            return Err(Error::Invalid("Search uses letters, digits, spaces and + . _ - only".into()));
        }
        // apt-cache takes regular expressions; escape the characters we allow that are special.
        let pattern = if query.is_empty() { ".".to_owned() } else { query.replace('+', "\\+").replace('.', "\\.") };
        let mut argv = vec!["apt-cache", "search", "--names-only", "--"];
        argv.extend(pattern.split_whitespace());
        let text = self.runner.query(&argv)?.check("apt-cache search")?;
        let mut found = parse_search(&text);
        // Exact and prefix matches first; apt's order is arbitrary.
        found.sort_by_key(|(n, _)| (n != query, !n.starts_with(query), n.len(), n.clone()));
        let db = self.runner.database();
        Ok(found
            .into_iter()
            .take(limit)
            .map(|(name, description)| match db.get(&name) {
                Some(p) => p,
                None => Package {
                    section: status::category(&name, &description).into(),
                    name,
                    description,
                    version: String::new(),
                    installed: false,
                    gui: false,
                },
            })
            .collect())
    }

    pub fn upgradable(&self) -> Result<Vec<Upgrade>> {
        let text = self.runner.query(&["apt", "list", "--upgradable"])?.check("apt list")?;
        Ok(parse_upgradable(&text).into_iter().filter(|u| !self.runner.relocated() || !HELD.contains(&u.name.as_str())).collect())
    }

    /// Upgrades everything except held packages. Returns how many remain outdated.
    pub fn upgrade_all(&self, progress: &dyn Progress) -> Result<usize> {
        progress.step(0.06, "Repairing interrupted package operations...");
        if let Err(e) = self.configure_pending() {
            log::warn!("{e}");
        }
        self.cancelled()?;
        progress.step(0.14, "Checking for updates...");
        if let Err(e) = self.update() {
            log::warn!("{e}");
        }
        self.cancelled()?;
        let pending = self.upgradable()?;
        if pending.is_empty() {
            progress.step(1.0, "Everything is up to date");
            return Ok(0);
        }
        progress.step(0.3, &format!("Updating {} package{}...", pending.len(), if pending.len() == 1 { "" } else { "s" }));
        let names: Vec<&str> = pending.iter().map(|u| u.name.as_str()).collect();
        self.upgrade(&names)?;
        progress.step(0.95, "Finishing up...");
        Ok(self.upgradable()?.len())
    }
}

/// `Remv name [version]` lines of a simulation.
fn planned_removals(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|l| l.strip_prefix("Remv ")?.split([' ', ':']).next())
}

fn parse_search(text: &str) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    text.lines()
        .filter_map(|l| l.split_once(" - "))
        .map(|(n, d)| (n.split(':').next().unwrap_or(n).trim().to_owned(), d.trim().to_owned()))
        .filter(|(n, _)| is_safe_package_name(n) && seen.insert(n.clone()))
        .collect()
}

/// `name/suite 1.2-1 aarch64 [upgradable from: 1.1-1]`
fn parse_upgradable(text: &str) -> Vec<Upgrade> {
    let mut seen = HashSet::new();
    text.lines()
        .filter_map(|line| {
            let (head, rest) = line.split_once("[upgradable from: ")?;
            let (name, rest_of_head) = head.split_once('/')?;
            Some(Upgrade {
                name: name.trim().to_owned(),
                available: rest_of_head.split_whitespace().nth(1)?.to_owned(),
                installed: rest.split(']').next()?.trim().to_owned(),
            })
        })
        .filter(|u| is_safe_package_name(&u.name) && seen.insert(u.name.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use droiddesk_core::NoProgress;
    use std::os::unix::process::ExitStatusExt;
    use std::path::PathBuf;
    use std::process::ExitStatus;
    use std::sync::Mutex;

    /// Scripted apt: each call pops a behaviour that may change the dpkg database.
    struct Fake {
        dir: tempfile::TempDir,
        cancel: CancelToken,
        calls: Mutex<Vec<String>>,
        script: Mutex<Vec<(i32, &'static str)>>,
        unpacks: Mutex<usize>,
    }

    impl Fake {
        fn new(status: &str, script: &[(i32, &'static str)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("status"), status).unwrap();
            let script = script.iter().rev().copied().collect();
            Fake { dir, cancel: CancelToken::new(), calls: Mutex::default(), script: Mutex::new(script), unpacks: Mutex::default() }
        }
        fn step(&self, argv: &[&str]) -> Result<Output> {
            self.cancel.check()?;
            self.calls.lock().unwrap().push(argv.join(" "));
            let (code, effect) = self.script.lock().unwrap().pop().unwrap_or((0, ""));
            if let Some(status) = effect.strip_prefix("db:") {
                std::fs::write(self.status_file(), status).unwrap();
            } else if effect == "cancel" {
                self.cancel.cancel();
            }
            Ok(Output { status: ExitStatus::from_raw(code << 8), text: effect.into() })
        }
        fn status_file(&self) -> PathBuf {
            self.dir.path().join("status")
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }
    impl Runner for Fake {
        fn run(&self, argv: &[&str], _: Option<Duration>) -> Result<Output> {
            self.step(argv)
        }
        fn query(&self, argv: &[&str]) -> Result<Output> {
            self.step(argv)
        }
        fn after_unpack(&self) {
            *self.unpacks.lock().unwrap() += 1;
        }
        fn cancel_token(&self) -> &CancelToken {
            &self.cancel
        }
        fn database(&self) -> Database {
            Database::read(&self.status_file(), None)
        }
    }

    const VLC: &str = "db:Package: vlc\nStatus: install ok installed\nVersion: 3\n";
    const HALF: &str = "db:Package: vlc\nStatus: install ok unpacked\nVersion: 3\n";

    #[test]
    fn clean_install_needs_one_command() {
        let f = Fake::new("", &[(0, VLC)]);
        Apt::new(&f).install(&["vlc"], &NoProgress).unwrap();
        assert_eq!(f.calls().len(), 1);
        assert!(f.calls()[0].ends_with("install -y vlc"));
        assert_eq!(*f.unpacks.lock().unwrap(), 1);
        Apt::new(&f).install(&["vlc"], &NoProgress).unwrap();
        assert_eq!(f.calls().len(), 1, "installed packages are skipped");
    }

    #[test]
    fn half_configured_packages_are_recovered() {
        let f = Fake::new("", &[(100, HALF), (100, ""), (0, VLC)]);
        Apt::new(&f).install(&["vlc"], &NoProgress).unwrap();
        let calls = f.calls();
        assert!(calls[1].contains("--fix-broken") && calls[2] == "dpkg --configure -a");
    }

    #[test]
    fn stale_lists_are_refreshed_then_failure_is_reported() {
        let f = Fake::new("", &[(100, "E: 404"), (0, ""), (0, ""), (0, ""), (100, "E: 404"), (0, ""), (0, "")]);
        let err = Apt::new(&f).install(&["vlc"], &NoProgress).unwrap_err().to_string();
        assert!(err.contains("installing vlc") && err.contains("E: 404"), "{err}");
        assert_eq!(f.calls()[3], "apt-get update");
    }

    #[test]
    fn cancelling_stops_the_sequence() {
        let f = Fake::new("", &[(130, "cancel")]);
        assert!(Apt::new(&f).install(&["vlc"], &NoProgress).unwrap_err().is_cancelled());
        assert_eq!(f.calls().len(), 1);
    }

    #[test]
    fn bad_names_never_reach_apt() {
        let f = Fake::new("", &[]);
        let apt = Apt::new(&f);
        assert!(apt.install(&["--allow-unauthenticated"], &NoProgress).is_err());
        assert!(apt.remove("xfce4").is_err() && apt.remove("a;b").is_err());
        assert!(apt.search("$(id)", 5).is_err());
        assert!(f.calls().is_empty());
    }

    #[test]
    fn search_merges_installed_state() {
        let f = Fake::new(&VLC[3..], &[(0, "libvlc - library\nvlc - media player\nvlc:arm - dup\nBad Name - x\n")]);
        let found = Apt::new(&f).search("vlc", 10).unwrap();
        assert_eq!(found.iter().map(|p| (p.name.as_str(), p.installed)).collect::<Vec<_>>(), [("vlc", true), ("libvlc", false)]);
        assert_eq!(f.calls()[0], "apt-cache search --names-only -- vlc");
    }

    #[test]
    fn upgrades_skip_protected_packages() {
        let listing = "Listing...\nvlc/stable 3.1 aarch64 [upgradable from: 3.0]\nbash/stable 6 aarch64 [upgradable from: 5]\n";
        let f = Fake::new("", &[(0, listing), (0, ""), (0, "")]);
        let up = Apt::new(&f).upgradable().unwrap();
        assert_eq!(up, [Upgrade { name: "vlc".into(), installed: "3.0".into(), available: "3.1".into() }]);
    }

    #[test]
    fn a_real_distribution_gets_every_update() {
        struct Distribution(Fake);
        impl Runner for Distribution {
            fn run(&self, argv: &[&str], limit: Option<Duration>) -> Result<Output> {
                self.0.run(argv, limit)
            }
            fn query(&self, argv: &[&str]) -> Result<Output> {
                self.0.query(argv)
            }
            fn relocated(&self) -> bool {
                false
            }
            fn cancel_token(&self) -> &CancelToken {
                self.0.cancel_token()
            }
            fn database(&self) -> Database {
                self.0.database()
            }
        }
        let listing = "bash/noble-security 6 arm64 [upgradable from: 5]\n";
        let f = Distribution(Fake::new("", &[(0, listing)]));
        assert_eq!(Apt::new(&f).upgradable().unwrap()[0].name, "bash");
    }

    #[test]
    fn removal_never_takes_the_desktop_along() {
        let f = Fake::new("", &[(0, "Reading...\nRemv thunar:arm64 [4]\nRemv gtk3 [3.24]\n")]);
        let e = Apt::new(&f).remove("gtk3").unwrap_err().to_string();
        assert!(e.contains("would also remove thunar"), "{e}");
        assert_eq!(f.calls(), ["apt-get --simulate remove gtk3"]);
    }
}
