// SPDX-License-Identifier: GPL-3.0-only
//! apt/dpkg driver shared by both runtimes. apt itself is the upstream program.
#![forbid(unsafe_code)]

pub mod catalog;
pub mod history;
pub mod space;
pub mod status;

use droiddesk_core::{Error, Progress, Result};
use droiddesk_process::{CancelToken, Output};
use droiddesk_security::{is_safe_package_name, is_safe_search};
pub use status::{Database, Package};
use std::collections::HashSet;

/// Executes package tools inside one of the userspaces.
pub trait Runner: Sync {
    /// Runs `argv` to its end, with output streamed to the log. A non-zero exit is not an `Err`.
    /// Never cuts dpkg off: cancelling only asks apt to stop at the next safe point. So also after
    /// cancelling, the database tells what was done, not the caller's wish.
    fn run(&self, argv: &[&str]) -> Result<Output>;
    /// The same for steps that bring the system in order. They are not cancelled.
    fn finish(&self, argv: &[&str]) -> Result<Output>;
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
    "apt",
    "bash",
    "coreutils",
    "dpkg",
    "termux-tools",
    "termux-am",
    "glibc-repo",
    "x11-repo",
    "tur-repo",
    "pulseaudio",
    "dbus",
    "python",
    "xfce4",
    "xfce4-session",
    "xfce4-panel",
    "xfdesktop",
    "xfwm4",
    "xfconf",
    "thunar",
    "xorg-xrandr",
];
/// Never removed either. They do get upgrades: Qt and Plasma programs only work with the
/// libraries that they were built with.
const NEEDED: &[&str] = &[
    "lxqt",
    "lxqt-session",
    "lxqt-panel",
    "openbox",
    "pcmanfm-qt",
    "mate",
    "mate-session-manager",
    "mate-panel",
    "marco",
    "caja",
    "plasma-desktop",
    "plasma-workspace",
    "kwin-x11",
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
        let mut argv = vec![
            "apt-get",
            "-o",
            "Dpkg::Options::=--force-confdef",
            "-o",
            "Dpkg::Options::=--force-confold",
        ];
        argv.extend(action);
        argv.extend(packages);
        argv
    }

    /// Runs an installing apt command. It may remove other packages, but none that the desktop
    /// needs. `cancellable` is false for repairs.
    fn change(&self, cancellable: bool, action: &[&str], packages: &[&str]) -> Result<Output> {
        let step = |argv: &[&str]| {
            if cancellable {
                self.runner.run(argv)
            } else {
                self.runner.finish(argv)
            }
        };
        let command = self.install_command(action, packages);
        let mut careful = command.clone();
        careful.splice(1..1, ["-o", "APT::Get::Remove=false"]);
        let output = step(&careful)?;
        if output.success() || !output.text.contains("remove is disabled") {
            return Ok(output);
        }
        let mut simulate = vec!["apt-get", "--simulate"];
        simulate.extend(action);
        simulate.extend(packages);
        let plan = self.runner.query(&simulate)?.check("apt-get --simulate")?;
        if let Some(needed) = planned_removals(&plan).find(|p| is_protected(p)) {
            return Err(Error::Invalid(format!(
                "This would remove {needed}, which is required by DroidDesk. Nothing was changed."
            )));
        }
        step(&command)
    }

    /// Fetches the package lists. Any list that could not be fetched is an error; those that could
    /// are used nevertheless. By default apt calls it a success when it fetched nothing at all.
    pub fn update(&self) -> Result<()> {
        let output =
            self.runner
                .run(&["apt-get", "-o", "APT::Update::Error-Mode=any", "update"])?;
        self.cancelled()?;
        // Older versions of apt do not know the option.
        let failed = output.text.lines().find(|l| {
            (l.starts_with("W: ") || l.starts_with("E: ")) && l.contains("Failed to fetch")
        });
        if space::is_full(&output.text) {
            return Err(storage_full(""));
        }
        if let Some(line) = failed {
            return Err(Error::Network(format!(
                "not all package lists could be fetched ({})",
                line[3..].trim()
            )));
        }
        output.check("apt-get update").map(drop)
    }

    /// Brings the packages in order after an operation that was interrupted. Does nothing if
    /// they are. An error names what is still incomplete.
    pub fn repair(&self) -> Result<()> {
        if self.runner.database().has_unfinished() {
            self.settle()
        } else {
            Ok(())
        }
    }

    fn settle(&self) -> Result<()> {
        let mut last = String::new();
        // The second round is for what the first one made possible: apt refuses to work before
        // dpkg has read its journal, and dpkg cannot configure what lacks a dependency.
        for _ in 0..2 {
            let damaged = self.runner.database().damaged().to_vec();
            if !damaged.is_empty() {
                // `dpkg --configure` ends with success and leaves these as they are.
                let names: Vec<&str> = damaged
                    .iter()
                    .map(String::as_str)
                    .filter(|n| is_safe_package_name(n))
                    .collect();
                last = self
                    .change(false, &["install", "--reinstall", "-y"], &names)?
                    .text;
                self.runner.after_unpack();
            }
            self.change(false, &["--fix-broken", "install", "-y"], &[])?;
            self.runner.after_unpack();
            let configured = self.runner.finish(&["dpkg", "--configure", "-a"])?;
            if !self.runner.database().has_unfinished() {
                return Ok(());
            }
            if !configured.success() {
                last = configured.text;
            }
        }
        let names = self.runner.database().unfinished().join(", ");
        log::error!("incomplete packages: {names}\n{last}");
        if space::is_full(&last) {
            return Err(storage_full(&names));
        }
        Err(Error::Incomplete(if names.is_empty() {
            "the package database".into()
        } else {
            names
        }))
    }

    /// Whether the package lists know this package.
    pub fn is_available(&self, package: &str) -> bool {
        is_safe_package_name(package)
            && self
                .runner
                .query(&["apt-cache", "show", "--no-all-versions", package])
                .is_ok_and(|o| o.success())
    }

    pub fn is_installed(&self, package: &str) -> bool {
        self.runner.database().is_installed(package)
    }

    /// Installs packages, with the recovery steps a relocated userspace needs: maintainer
    /// scripts are fixed after unpacking, then apt completes missing dependencies and dpkg
    /// finishes the configuration. Success means dpkg lists every package as installed.
    fn install_once(&self, packages: &[&str]) -> Result<()> {
        let first = self.change(true, &["install", "-y"], packages)?;
        self.runner.after_unpack();
        let cancelled = self.runner.cancel_token().is_cancelled();
        if self.runner.database().has_unfinished() || !(first.success() || cancelled) {
            if let Err(e) = self.settle() {
                // Another package may be the reason; the requested ones are judged below.
                log::warn!("{e}");
            }
        }
        let db = self.runner.database();
        let missing: Vec<&str> = packages
            .iter()
            .copied()
            .filter(|p| !db.is_installed(p))
            .collect();
        if missing.is_empty() {
            // Also when the wish to cancel came too late: the packages are there.
            return Ok(());
        }
        self.cancelled()?;
        if space::is_full(&first.text) {
            return Err(storage_full(""));
        }
        Err(Error::Command {
            program: format!("installing {}", missing.join(", ")),
            status: first.status.code(),
            output: first.text,
        })
    }

    /// Installs with the existing package lists and refreshes them only if that fails, so one
    /// mirror in the middle of a sync does not block packages from the healthy ones.
    pub fn install(&self, packages: &[&str], progress: &dyn Progress) -> Result<()> {
        if let Some(bad) = packages.iter().find(|p| !is_safe_package_name(p)) {
            return Err(Error::Invalid(format!("Invalid package name: {bad}")));
        }
        let db = self.runner.database();
        let missing: Vec<&str> = packages
            .iter()
            .copied()
            .filter(|p| !db.is_installed(p))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        progress.step(0.0, &format!("Installing {}...", missing.join(", ")));
        match self.install_once(&missing) {
            Ok(()) => return Ok(()),
            // Trying again changes nothing about these.
            Err(e @ (Error::Cancelled | Error::Invalid(_) | Error::StorageFull(_))) => {
                return Err(e)
            }
            Err(e) => log::warn!("first attempt failed: {e}"),
        }
        progress.step(0.5, "Refreshing package repositories and retrying...");
        // One repository that fails does not matter if the others have what is missing. If they
        // do not, the failure to fetch is the reason to tell.
        let refreshed = self.update();
        self.cancelled()?;
        self.install_once(&missing)
            .map_err(|e| match (e, refreshed) {
                (Error::Command { .. }, Err(network)) => network,
                (e, _) => e,
            })
    }

    /// Upgrades specific packages even though they are installed already.
    pub fn upgrade(&self, packages: &[&str]) -> Result<()> {
        let output = self.change(true, &["install", "--only-upgrade", "-y"], packages)?;
        self.runner.after_unpack();
        self.repair()?;
        self.cancelled()?;
        output.check("apt-get").map(drop)
    }

    pub fn remove(&self, package: &str) -> Result<()> {
        if !is_safe_package_name(package) || is_protected(package) {
            return Err(Error::Invalid(
                "This package is required by DroidDesk".into(),
            ));
        }
        let plan = self
            .runner
            .query(&["apt-get", "--simulate", "remove", package])?
            .check("apt-get --simulate")?;
        if let Some(needed) = planned_removals(&plan).find(|p| is_protected(p)) {
            return Err(Error::Invalid(format!(
                "Removing {package} would also remove {needed}, which is required by DroidDesk"
            )));
        }
        let output = self.runner.run(&["apt-get", "remove", "-y", package])?;
        self.runner.after_unpack();
        if let Err(e) = self.repair() {
            log::warn!("{e}");
        }
        if !self.is_installed(package) {
            return Ok(());
        }
        self.cancelled()?;
        output.check("apt-get remove")?;
        Err(Error::other(format!("{package} is still installed")))
    }

    pub fn clean(&self) -> Result<()> {
        self.runner
            .run(&["apt-get", "clean"])?
            .check("apt-get clean")
            .map(drop)
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Package>> {
        let query = query.trim();
        if !is_safe_search(query) {
            return Err(Error::Invalid(
                "Search uses letters, digits, spaces and + . _ - only".into(),
            ));
        }
        // apt-cache takes regular expressions; escape the characters we allow that are special.
        let pattern = if query.is_empty() {
            ".".to_owned()
        } else {
            query.replace('+', "\\+").replace('.', "\\.")
        };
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
                    core: false,
                },
            })
            .collect())
    }

    pub fn upgradable(&self) -> Result<Vec<Upgrade>> {
        let text = self
            .runner
            .query(&["apt", "list", "--upgradable"])?
            .check("apt list")?;
        Ok(parse_upgradable(&text)
            .into_iter()
            .filter(|u| !self.runner.relocated() || !HELD.contains(&u.name.as_str()))
            .collect())
    }

    /// Upgrades everything except held packages. Returns how many remain outdated. Success also
    /// means that every package is complete.
    pub fn upgrade_all(&self, progress: &dyn Progress) -> Result<usize> {
        progress.step(0.06, "Repairing interrupted package operations...");
        if let Err(e) = self.repair() {
            // Fresh lists may offer what is missing; `repair` below decides.
            log::warn!("{e}");
        }
        self.cancelled()?;
        progress.step(0.14, "Checking for updates...");
        // Repositories that could be reached are used; the others are reported at the end.
        let refreshed = self.update();
        self.cancelled()?;
        let pending = self.upgradable()?;
        if pending.is_empty() {
            self.repair()?;
            refreshed?;
            progress.step(1.0, "Everything is up to date");
            return Ok(0);
        }
        progress.step(
            0.3,
            &format!(
                "Updating {} package{}...",
                pending.len(),
                if pending.len() == 1 { "" } else { "s" }
            ),
        );
        let names: Vec<&str> = pending.iter().map(|u| u.name.as_str()).collect();
        self.upgrade(&names)?;
        progress.step(0.95, "Finishing up...");
        refreshed?;
        Ok(self.upgradable()?.len())
    }
}

fn storage_full(incomplete: &str) -> Error {
    let rest = if incomplete.is_empty() {
        String::new()
    } else {
        format!(" Incomplete: {incomplete}.")
    };
    Error::StorageFull(format!("The storage of the phone is full.{rest} Free some space, then repair the packages under Apps, Updates."))
}

/// `Remv name [version]` lines of a simulation.
fn planned_removals(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter_map(|l| l.strip_prefix("Remv ")?.split([' ', ':']).next())
}

fn parse_search(text: &str) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    text.lines()
        .filter_map(|l| l.split_once(" - "))
        .map(|(n, d)| {
            (
                n.split(':').next().unwrap_or(n).trim().to_owned(),
                d.trim().to_owned(),
            )
        })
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
    pub struct Fake {
        dir: tempfile::TempDir,
        cancel: CancelToken,
        calls: Mutex<Vec<String>>,
        script: Mutex<Vec<(i32, &'static str)>>,
        unpacks: Mutex<usize>,
    }

    impl Fake {
        pub fn new(status: &str, script: &[(i32, &'static str)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("status"), status).unwrap();
            let script = script.iter().rev().copied().collect();
            Fake {
                dir,
                cancel: CancelToken::new(),
                calls: Mutex::default(),
                script: Mutex::new(script),
                unpacks: Mutex::default(),
            }
        }
        fn step(&self, argv: &[&str]) -> Result<Output> {
            self.cancel.check()?;
            self.perform(argv)
        }
        fn perform(&self, argv: &[&str]) -> Result<Output> {
            self.calls.lock().unwrap().push(argv.join(" "));
            let (code, effect) = self.script.lock().unwrap().pop().unwrap_or((0, ""));
            if let Some(status) = effect.strip_prefix("db:") {
                std::fs::write(self.status_file(), status).unwrap();
            } else if effect == "cancel" {
                self.cancel.cancel();
            } else if effect == "cancel-half" {
                self.cancel.cancel();
                std::fs::write(self.status_file(), &HALF[3..]).unwrap();
            }
            Ok(Output {
                status: ExitStatus::from_raw(code << 8),
                text: effect.into(),
            })
        }
        fn status_file(&self) -> PathBuf {
            self.dir.path().join("status")
        }
        pub fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }
    impl Runner for Fake {
        fn run(&self, argv: &[&str]) -> Result<Output> {
            self.step(argv)
        }
        fn finish(&self, argv: &[&str]) -> Result<Output> {
            self.perform(argv)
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
        let f = Fake::new(
            "",
            &[
                (100, "E: 404"),
                (0, ""),
                (0, ""),
                (0, ""),
                (100, "E: 404"),
                (0, ""),
                (0, ""),
            ],
        );
        let err = Apt::new(&f)
            .install(&["vlc"], &NoProgress)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("installing vlc") && err.contains("E: 404"),
            "{err}"
        );
        assert!(
            f.calls()[3].starts_with("apt-get ") && f.calls()[3].ends_with(" update"),
            "{:?}",
            f.calls()
        );
    }

    #[test]
    fn cancelling_stops_the_sequence() {
        let f = Fake::new("", &[(130, "cancel")]);
        assert!(Apt::new(&f)
            .install(&["vlc"], &NoProgress)
            .unwrap_err()
            .is_cancelled());
        assert_eq!(f.calls().len(), 1);
    }

    const DAMAGED: &str = "db:Package: vlc\nStatus: install reinstreq half-installed\nVersion: 3\n";

    /// `dpkg --configure -a` ends with success although it leaves such a package as it is, and
    /// version 2.1.0 then reported that everything is up to date.
    #[test]
    fn a_package_that_was_cut_off_is_fetched_again() {
        let f = Fake::new(&DAMAGED[3..], &[(0, VLC)]);
        Apt::new(&f).repair().unwrap();
        assert!(
            f.calls()[0].ends_with("install --reinstall -y vlc"),
            "{:?}",
            f.calls()
        );
        // Without network it stays damaged, and nothing may claim the contrary.
        let f = Fake::new(&DAMAGED[3..], &[]);
        let e = Apt::new(&f).repair().unwrap_err();
        assert!(
            matches!(&e, Error::Incomplete(names) if names == "vlc"),
            "{e}"
        );
        let f = Fake::new(&DAMAGED[3..], &[]);
        assert!(matches!(
            Apt::new(&f).upgrade_all(&NoProgress),
            Err(Error::Incomplete(_))
        ));
        // An operation that has nothing to do leaves everything alone.
        let f = Fake::new(&VLC[3..], &[]);
        Apt::new(&f).repair().unwrap();
        assert!(f.calls().is_empty());
    }

    #[test]
    fn an_interrupted_upgrade_is_not_a_success() {
        let listing = "vlc/stable 3.1 aarch64 [upgradable from: 3.0]\n";
        // update, list, upgrade that is cut off, and repairs that do not help.
        let f = Fake::new(&VLC[3..], &[(0, ""), (0, listing), (0, DAMAGED)]);
        assert!(matches!(
            Apt::new(&f).upgrade_all(&NoProgress),
            Err(Error::Incomplete(_))
        ));
    }

    /// `apt-get update` ends with 0 although it fetched nothing, and the app said "up to date".
    #[test]
    fn an_update_without_network_is_an_error() {
        const OFFLINE: &str = "Reading package lists...\nW: Failed to fetch http://x/InRelease  Temporary failure resolving 'x'\nW: Some index files failed to download. They have been ignored, or old ones used instead.\n";
        for code in [0, 100] {
            let f = Fake::new(&VLC[3..], &[(code, OFFLINE), (0, "")]);
            let e = Apt::new(&f).upgrade_all(&NoProgress).unwrap_err();
            assert!(
                matches!(&e, Error::Network(m) if m.contains("resolving")),
                "{e}"
            );
        }
        assert!(Apt::new(&Fake::new(
            "",
            &[(0, "Hit:1 http://x\nReading package lists...\n")]
        ))
        .update()
        .is_ok());
        // What a reachable repository offers is still installed, and the failure is told after it.
        let listing = "vlc/stable 3.1 aarch64 [upgradable from: 3.0]\n";
        let f = Fake::new(&VLC[3..], &[(0, OFFLINE), (0, listing), (0, "")]);
        assert!(matches!(
            Apt::new(&f).upgrade_all(&NoProgress),
            Err(Error::Network(_))
        ));
        assert!(f.calls()[2].ends_with("install --only-upgrade -y vlc"));
        // An installation that fails for this reason says so.
        let f = Fake::new(
            "",
            &[
                (100, "E: Unable to locate package vlc"),
                (0, ""),
                (0, ""),
                (100, OFFLINE),
            ],
        );
        assert!(matches!(
            Apt::new(&f).install(&["vlc"], &NoProgress),
            Err(Error::Network(_))
        ));
    }

    const REFUSED: &str = "E: Packages need to be removed but remove is disabled.";

    /// Removing `pulseaudio` was refused, but installing a package that conflicts with it was not.
    #[test]
    fn installing_never_takes_the_desktop_along() {
        let f = Fake::new(
            "",
            &[
                (100, REFUSED),
                (0, "Remv pulseaudio [1:16]\nInst pipewire-alsa (1.0)\n"),
            ],
        );
        let e = Apt::new(&f)
            .install(&["pipewire-alsa"], &NoProgress)
            .unwrap_err()
            .to_string();
        assert!(e.contains("would remove pulseaudio"), "{e}");
        assert!(
            f.calls().len() == 2
                && f.calls()[0].contains("APT::Get::Remove=false")
                && f.calls()[1].starts_with("apt-get --simulate")
        );
        // Other packages may go: many updates replace one by another.
        let f = Fake::new(
            "",
            &[
                (100, REFUSED),
                (0, "Remv libold [1]\nInst vlc (3)\n"),
                (0, VLC),
            ],
        );
        Apt::new(&f).install(&["vlc"], &NoProgress).unwrap();
        assert!(!f.calls()[2].contains("Remove=false"));
        // The same for updates and for repairs.
        let listing = "vlc/stable 3.1 aarch64 [upgradable from: 3.0]\n";
        let f = Fake::new(
            &VLC[3..],
            &[
                (0, ""),
                (0, listing),
                (100, REFUSED),
                (0, "Remv xfwm4 [4]\n"),
            ],
        );
        assert!(Apt::new(&f)
            .upgrade_all(&NoProgress)
            .unwrap_err()
            .to_string()
            .contains("would remove xfwm4"));
        let f = Fake::new(&HALF[3..], &[(100, REFUSED), (0, "Remv thunar [4]\n")]);
        assert!(Apt::new(&f)
            .repair()
            .unwrap_err()
            .to_string()
            .contains("would remove thunar"));
    }

    #[test]
    fn a_full_storage_is_named() {
        const FULL: &str = "dpkg: error: failed to write (No space left on device)\nE: Sub-process /usr/bin/dpkg returned an error code (1)";
        let f = Fake::new("", &[(100, FULL)]);
        let e = Apt::new(&f).install(&["vlc"], &NoProgress).unwrap_err();
        assert!(
            matches!(&e, Error::StorageFull(_)) && e.to_string().contains("full"),
            "{e}"
        );
    }

    #[test]
    fn cancelling_leaves_nothing_half_done() {
        // apt stops after unpacking; what is unpacked still has to be configured.
        let f = Fake::new("", &[(0, "")]);
        *f.script.lock().unwrap() = vec![(0, VLC), (0, ""), (0, "cancel-half")];
        let r = Apt::new(&f).install(&["vlc"], &NoProgress);
        assert!(r.is_ok(), "it is installed, whatever was wished: {r:?}");
        assert_eq!(f.calls().last().unwrap(), "dpkg --configure -a");
        // And if it is not installed, the answer is "cancelled".
        let f = Fake::new("", &[(0, "cancel-half"), (0, ""), (0, "db:")]);
        assert!(Apt::new(&f)
            .install(&["vlc"], &NoProgress)
            .unwrap_err()
            .is_cancelled());
        assert_eq!(f.calls().len(), 3);
    }

    #[test]
    fn bad_names_never_reach_apt() {
        let f = Fake::new("", &[]);
        let apt = Apt::new(&f);
        assert!(apt
            .install(&["--allow-unauthenticated"], &NoProgress)
            .is_err());
        assert!(apt.remove("xfce4").is_err() && apt.remove("a;b").is_err());
        assert!(apt.search("$(id)", 5).is_err());
        assert!(f.calls().is_empty());
    }

    #[test]
    fn search_merges_installed_state() {
        let f = Fake::new(
            &VLC[3..],
            &[(
                0,
                "libvlc - library\nvlc - media player\nvlc:arm - dup\nBad Name - x\n",
            )],
        );
        let found = Apt::new(&f).search("vlc", 10).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|p| (p.name.as_str(), p.installed))
                .collect::<Vec<_>>(),
            [("vlc", true), ("libvlc", false)]
        );
        assert_eq!(f.calls()[0], "apt-cache search --names-only -- vlc");
    }

    #[test]
    fn upgrades_skip_protected_packages() {
        let listing = "Listing...\nvlc/stable 3.1 aarch64 [upgradable from: 3.0]\nbash/stable 6 aarch64 [upgradable from: 5]\n";
        let f = Fake::new("", &[(0, listing), (0, ""), (0, "")]);
        let up = Apt::new(&f).upgradable().unwrap();
        assert_eq!(
            up,
            [Upgrade {
                name: "vlc".into(),
                installed: "3.0".into(),
                available: "3.1".into()
            }]
        );
    }

    #[test]
    fn a_real_distribution_gets_every_update() {
        struct Distribution(Fake);
        impl Runner for Distribution {
            fn run(&self, argv: &[&str]) -> Result<Output> {
                self.0.run(argv)
            }
            fn finish(&self, argv: &[&str]) -> Result<Output> {
                self.0.finish(argv)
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
        let f = Fake::new(
            "",
            &[(0, "Reading...\nRemv thunar:arm64 [4]\nRemv gtk3 [3.24]\n")],
        );
        let e = Apt::new(&f).remove("gtk3").unwrap_err().to_string();
        assert!(e.contains("would also remove thunar"), "{e}");
        assert_eq!(f.calls(), ["apt-get --simulate remove gtk3"]);
    }
}
