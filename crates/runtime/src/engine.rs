// SPDX-License-Identifier: GPL-3.0-only
//! Coordinates user actions. Methods return at once; the work happens on worker threads that
//! publish their state in the [`Model`].
use crate::bridge::{Bridge, Request};
use crate::chroot::ChrootRuntime;
use crate::http::Http;
use crate::icons::{Icon, IconFinder};
use crate::model::{
    Model, Notice, PackageAction, PackageTask, SessionState, SetupQuestion, Task, Tone,
};
use crate::native::NativeRuntime;
use crate::platform::Platform;
use crate::search::{self, Item, Target};
use crate::{storage, update};
use droiddesk_config::{RootPreference, Settings, SettingsStore, MAX_DOCK_APPS};
use droiddesk_core::{
    fsutil, AppPaths, DesktopEnv, Distro, Error, NoProgress, Progress, Result, RuntimeMode,
};
use droiddesk_linux::aside::{self, State};
use droiddesk_linux::{debian, launchers, snapshot};
use droiddesk_package_manager::{catalog, history, history::Change, Apt, Database};
use droiddesk_process::gentle::PackageLock;
use droiddesk_process::{self as process, CancelToken, StdinHandle};
use droiddesk_security as security;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const READY_LIMIT: Duration = Duration::from_secs(45);
const SU_LIMIT: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panicking worker must not take the whole app down with it.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Inner {
    platform: Arc<dyn Platform>,
    paths: AppPaths,
    settings: SettingsStore,
    http: Http,
    model: Mutex<Model>,
    native: NativeRuntime,
    chroot: OnceLock<ChrootRuntime>,
    /// `su` was asked in this run of the app and did not give root. Held while asking.
    root_refused: Mutex<bool>,
    bridge: Mutex<Option<Bridge>>,
    /// Held by whoever uses apt or dpkg.
    packages: Mutex<()>,
    setup_cancel: Mutex<CancelToken>,
    package_cancel: Mutex<CancelToken>,
    session_cancel: Mutex<CancelToken>,
    update_cancel: Mutex<CancelToken>,
    terminal_cancel: Mutex<CancelToken>,
    terminal_input: StdinHandle,
    icons: Mutex<HashMap<String, Option<Icon>>>,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

/// Progress sink that writes into one [`Task`] of the model.
struct TaskProgress<'a> {
    engine: &'a Engine,
    select: fn(&mut Model) -> Option<&mut Task>,
}

impl Progress for TaskProgress<'_> {
    fn step(&self, fraction: f32, status: &str) {
        self.engine.edit(|m| {
            if let Some(task) = (self.select)(m).filter(|t| !t.cancelling) {
                task.fraction = fraction.clamp(0.0, 1.0);
                task.status = status.to_owned();
            }
        });
    }
    fn log(&self, chunk: &str) {
        self.engine.edit(|m| {
            if let Some(task) = (self.select)(m) {
                task.log.push_str(chunk);
            }
        });
    }
}

impl Engine {
    pub fn new(platform: Arc<dyn Platform>, http: Http) -> Self {
        let paths = platform.paths();
        let settings = SettingsStore::open(paths.settings_file());
        if let Some(prefs) = paths.files.parent().map(|p| p.join("shared_prefs")) {
            if let Err(e) = settings.import_legacy(&prefs) {
                log::error!("importing old settings: {e}");
            }
        }
        let inner = Inner {
            native: NativeRuntime::new(platform.clone()),
            platform,
            paths,
            settings,
            http,
            model: Mutex::new(Model::new()),
            chroot: OnceLock::new(),
            root_refused: Mutex::new(false),
            bridge: Mutex::default(),
            packages: Mutex::default(),
            setup_cancel: Mutex::default(),
            package_cancel: Mutex::default(),
            session_cancel: Mutex::default(),
            update_cancel: Mutex::default(),
            terminal_cancel: Mutex::default(),
            terminal_input: StdinHandle::default(),
            icons: Mutex::default(),
        };
        Self {
            inner: Arc::new(inner),
        }
    }

    pub fn model(&self) -> MutexGuard<'_, Model> {
        lock(&self.inner.model)
    }
    pub fn settings(&self) -> Settings {
        self.inner.settings.get()
    }
    pub fn platform(&self) -> &Arc<dyn Platform> {
        &self.inner.platform
    }
    pub fn update_settings(&self, change: impl FnOnce(&mut Settings)) {
        if let Err(e) = self.inner.settings.update(change) {
            self.notify(Tone::Error, format!("Settings could not be saved: {e}"));
        }
        self.inner.platform.repaint();
    }

    fn edit<T>(&self, f: impl FnOnce(&mut Model) -> T) -> T {
        let out = f(&mut self.model());
        self.inner.platform.repaint();
        out
    }

    pub fn notify(&self, tone: Tone, text: impl Into<String>) {
        let text = text.into();
        if tone == Tone::Error {
            log::error!("{text}");
        }
        self.edit(|m| {
            m.notice = Some(Notice {
                text,
                tone,
                at: Instant::now(),
            })
        });
    }

    fn spawn(&self, name: &str, work: impl FnOnce(&Engine) + Send + 'static) {
        let engine = self.clone();
        let spawned = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || work(&engine));
        if let Err(e) = spawned {
            self.notify(Tone::Error, format!("could not start {name}: {e}"));
        }
    }

    // ── Runtime selection ──

    /// The rooted runtime if the user allows it and `su` grants access. The first call may
    /// show the superuser prompt, so it must not run on the UI thread.
    fn chroot(&self) -> Option<&ChrootRuntime> {
        if self.settings().root == RootPreference::Never {
            return None;
        }
        if let Some(c) = self.inner.chroot.get() {
            return Some(c);
        }
        let mut refused = lock(&self.inner.root_refused);
        if self.inner.chroot.get().is_none() && !*refused {
            match security::su::find_su() {
                Some(su) if security::su::probe(&su, SU_LIMIT) => {
                    let _ = self
                        .inner
                        .chroot
                        .set(ChrootRuntime::new(self.inner.platform.clone(), su));
                }
                su => {
                    *refused = true;
                    self.edit(|m| m.root_refused = su.is_some());
                }
            }
        }
        self.inner.chroot.get()
    }

    fn database(&self) -> Database {
        match self.chroot() {
            Some(c) => c.database(),
            None => self.inner.native.database(),
        }
    }

    /// Runs `f` with the package manager of the active runtime while holding the lock.
    fn with_apt<T>(
        &self,
        cancel: &CancelToken,
        progress: &dyn Progress,
        f: impl FnOnce(&Apt) -> T,
    ) -> T {
        let _guard = lock(&self.inner.packages);
        match self.chroot() {
            Some(c) => c.with_apt(cancel, progress, f),
            None => self.inner.native.with_apt(cancel, progress, f),
        }
    }

    fn dock(&self) -> Vec<String> {
        self.settings().dock_packages.unwrap_or_else(|| {
            // Keep the default dock short; more apps can be pinned in Desktop Tools.
            let chrome = "com.android.chrome";
            self.model()
                .android_apps
                .iter()
                .filter(|a| a.package == chrome)
                .map(|a| a.package.clone())
                .collect()
        })
    }

    // ── Start-up and refresh ──

    /// Called once when the app starts. `open_desktop` is set for Home and notification taps.
    pub fn launch(&self, open_desktop: bool) {
        self.spawn("startup", move |e| {
            let device = e.inner.platform.device();
            let version = e.inner.platform.version();
            e.edit(|m| {
                m.gpu = droiddesk_gpu::vendor_label(&device.gpu);
                m.device = device;
                m.version = version;
            });
            let _ = fsutil::remove_any(&e.inner.paths.files.join("usr-staging"));
            // Wishes of an app process that Android ended; a new one may get its number.
            for old in std::fs::read_dir(e.inner.paths.tmp())
                .into_iter()
                .flatten()
                .flatten()
            {
                if old.file_name().to_string_lossy().starts_with("cancel-") {
                    let _ = fsutil::remove_any(&old.path());
                }
            }
            e.refresh_now();
            let auto = e.settings().auto_start_desktop || open_desktop;
            if auto && e.model().is_set_up() {
                e.open_desktop();
            }
            e.check_for_update(false);
        });
    }

    /// The app came to the foreground; things may have changed outside.
    pub fn refresh(&self) {
        self.spawn("refresh", |e| {
            e.refresh_now();
            e.check_for_update(false);
        });
    }

    fn refresh_now(&self) {
        let apps = self.inner.platform.android_apps();
        self.edit(|m| m.android_apps = apps);
        let chroot = self.chroot();
        let (battery, home) = (
            self.inner.platform.battery_unrestricted(),
            self.inner.platform.is_home_app(),
        );
        let snapshots = snapshot::list(&self.inner.paths.snapshots());
        self.load_installed();
        let before = self.model().session;
        // First: it can make the root filesystem visible to us.
        let existing = self.existing(chroot);
        let asides = aside::list(&self.inner.paths.files);
        let kept_homes = snapshot::kept_homes(&self.linux_home(chroot));
        let (mode, desktop, distro, running) = match chroot {
            Some(c) => (
                RuntimeMode::Chroot,
                c.installed_desktop(),
                c.distro(),
                c.is_running(),
            ),
            None => {
                let n = &self.inner.native;
                (
                    RuntimeMode::Native,
                    n.installed_desktop(),
                    None,
                    n.is_running(),
                )
            }
        };
        if running && before == SessionState::Stopped {
            // It outlived an earlier process of the app. What belongs to a session starts anew.
            log::info!("found the running desktop again");
            self.start_bridge(chroot.is_some());
            self.inner.platform.keep_alive(true);
        }
        // The chroot renders in software; see droiddesk_gpu::chroot_env.
        let renderer = if mode == RuntimeMode::Chroot {
            droiddesk_gpu::Renderer::Llvmpipe
        } else {
            self.inner.native.renderer()
        };
        self.edit(|m| {
            m.root = Some(chroot.is_some());
            (m.mode, m.desktop, m.distro) = (mode, desktop, distro);
            m.renderer = renderer.label();
            m.battery_unrestricted = battery;
            m.is_home = home;
            m.snapshots = snapshots;
            m.asides = asides;
            m.wrong_owners = chroot.is_some_and(ChrootRuntime::has_wrong_owners);
            m.kept_homes = kept_homes;
            m.existing = existing.unwrap_or(State::Unusable);
            // Otherwise somebody started or stopped it while this was looking.
            let settled = !matches!(m.session, SessionState::Starting | SessionState::Stopping);
            if settled && m.session == before {
                m.session = if running {
                    SessionState::Running
                } else {
                    SessionState::Stopped
                };
            }
        });
    }

    fn linux_home(&self, chroot: Option<&ChrootRuntime>) -> PathBuf {
        if chroot.is_some() {
            self.inner.paths.rootfs().join("root")
        } else {
            self.inner.paths.home()
        }
    }

    fn existing(&self, chroot: Option<&ChrootRuntime>) -> Result<State> {
        let state = match chroot {
            Some(c) => c.state(),
            None => self.inner.native.state(),
        };
        state.inspect_err(|e| log::error!("{e}"))
    }

    // ── Setup ──

    /// Looks for root before the setup starts, so the UI can ask how to use it.
    pub fn probe_root(&self) {
        self.spawn("probe-root", |e| {
            let root = e.chroot().is_some();
            e.edit(|m| m.root = Some(root));
        });
    }

    /// Asks for root once more, after the user refused it or missed the question.
    pub fn ask_root_again(&self) {
        self.edit(|m| m.root = None);
        self.spawn("ask-root", |e| {
            e.allow_root_question();
            e.refresh_now();
        });
    }

    fn allow_root_question(&self) {
        self.update_settings(|s| s.root = RootPreference::Auto);
        *lock(&self.inner.root_refused) = false;
        self.edit(|m| m.root_refused = false);
    }

    /// Installs Linux, or continues in the system that is there. If that cannot be used, nothing
    /// is changed and `setup_question` asks the user.
    pub fn start_setup(&self, use_root: bool, distro: Distro, desktop: DesktopEnv) {
        self.run_setup(
            SetupQuestion {
                use_root,
                distro,
                desktop,
            },
            false,
        );
    }

    /// The user's answer to `setup_question`. On yes, the system that is there is kept under
    /// another name and a new one is installed.
    pub fn answer_setup(&self, keep_and_begin_anew: bool) {
        let question = self.edit(|m| m.setup_question.take());
        if let Some(q) = question.filter(|_| keep_and_begin_anew) {
            self.run_setup(q, true);
        }
    }

    fn run_setup(&self, question: SetupQuestion, set_aside: bool) {
        let SetupQuestion {
            use_root,
            distro,
            desktop,
        } = question;
        let cancel = CancelToken::new();
        {
            let mut m = self.model();
            if m.setup.is_some() || m.package_task.is_some() {
                return;
            }
            m.setup = Some(Task::new("Preparing..."));
            m.setup_error = None;
            m.setup_done = false;
            m.setup_question = None;
        }
        *lock(&self.inner.setup_cancel) = cancel.clone();
        self.update_settings(|s| {
            s.root = if use_root {
                RootPreference::Auto
            } else {
                RootPreference::Never
            };
            (s.distro, s.desktop) = (distro, desktop);
        });
        self.inner.platform.keep_alive(true);
        self.spawn("setup", move |e| {
            let progress = TaskProgress { engine: e, select: |m| m.setup.as_mut() };
            let result = {
                let _guard = lock(&e.inner.packages);
                if use_root && e.inner.chroot.get().is_none() {
                    e.allow_root_question();
                }
                let chroot = e.chroot();
                let ready = match e.existing(chroot) {
                    // Never the other system in its place without a word.
                    _ if use_root && chroot.is_none() => Err(Error::NotReady(
                        "Root access was refused, and nothing was installed. Allow DroidDesk in your superuser app and try again.".into(),
                    )),
                    Ok(State::Unusable) if set_aside => match chroot {
                        Some(c) => c.set_aside(),
                        None => aside::set_aside(&e.inner.paths.files, RuntimeMode::Native).map(drop),
                    },
                    Ok(State::Unusable) => {
                        e.edit(|m| {
                            m.setup = None;
                            m.setup_question = Some(question);
                        });
                        e.inner.platform.keep_alive(false);
                        return;
                    }
                    other => other.map(drop),
                };
                ready.and_then(|()| match chroot {
                    Some(c) => c.install(&e.inner.http, distro, desktop, &cancel, &progress),
                    None => e.inner.native.install(desktop, &cancel, &progress),
                })
            };
            e.refresh_now();
            if e.model().session == SessionState::Stopped {
                e.inner.platform.keep_alive(false);
            }
            e.edit(|m| {
                match &result {
                    Ok(()) => {
                        m.setup = None;
                        m.setup_done = true;
                    }
                    // The log stays visible next to the error.
                    Err(error) => m.setup_error = Some(error.to_string()),
                }
            });
        });
    }

    pub fn cancel_setup(&self) {
        lock(&self.inner.setup_cancel).cancel();
        self.edit(|m| {
            if let Some(task) = &mut m.setup {
                task.cancelling = true;
                task.status = "Cancelling...".into();
            }
        });
    }

    /// Leaves the setup screen after a failure or the final message.
    pub fn dismiss_setup(&self) {
        self.edit(|m| {
            if m.setup_error.take().is_some() {
                m.setup = None;
            }
            m.setup_done = false;
        });
    }

    // ── Desktop session ──

    /// Shows the desktop, starting the session if it is not running.
    pub fn open_desktop(&self) {
        if !self.model().is_set_up() {
            return self.notify(
                Tone::Error,
                "Desktop Environment is not installed. Complete setup first.",
            );
        }
        if self.model().session == SessionState::Stopping {
            return self.notify(
                Tone::Info,
                "Linux is still stopping. Try again in a moment.",
            );
        }
        self.inner.platform.keep_alive(true);
        self.inner.platform.show_desktop();
    }

    /// Called by the desktop screen once the X server is connected and knows its size.
    pub fn start_session(&self) {
        {
            let mut m = self.model();
            if m.session != SessionState::Stopped {
                return;
            }
            m.session = SessionState::Starting;
            m.starting_since = Some(Instant::now());
        }
        let cancel = CancelToken::new();
        *lock(&self.inner.session_cancel) = cancel.clone();
        self.spawn("start-session", move |e| {
            let result = e.start_session_now(&cancel);
            // A stop request during start-up owns the state from here on.
            if e.model().session != SessionState::Starting {
                return;
            }
            e.edit(|m| {
                m.starting_since = None;
                m.session = if result.is_ok() {
                    SessionState::Running
                } else {
                    SessionState::Stopped
                };
                m.first_start &= result.is_err();
            });
            match result {
                Ok(true) => {}
                Ok(false) => {
                    log::warn!("showing the desktop although its panels were not seen in time")
                }
                Err(error) => {
                    if let Err(e2) = e.stop_runtimes() {
                        log::error!("after a failed start: {e2}");
                    }
                    e.inner.platform.keep_alive(false);
                    e.inner.platform.close_desktop();
                    e.notify(Tone::Error, format!("The desktop could not start: {error}"));
                }
            }
        });
    }

    fn start_session_now(&self, cancel: &CancelToken) -> Result<bool> {
        struct Log;
        impl Progress for Log {
            fn step(&self, _: f32, status: &str) {
                log::info!("{status}");
            }
        }
        let dock = self.dock();
        let _guard = lock(&self.inner.packages);
        let chroot = self.chroot();
        self.start_bridge(chroot.is_some());
        match chroot {
            Some(c) => {
                let desktop = c.installed_desktop().unwrap_or_default();
                c.start(desktop, &dock, &Log)?;
                let ready = c.wait_ready(desktop, cancel, READY_LIMIT);
                cancel.check()?;
                if c.is_running() {
                    Ok(ready)
                } else {
                    Err(Error::other("the desktop session ended right away"))
                }
            }
            None => {
                self.inner.native.start(&dock, cancel, &Log)?;
                let ready = self.inner.native.wait_ready(cancel, READY_LIMIT);
                cancel.check()?;
                if self.inner.native.is_running() {
                    Ok(ready)
                } else {
                    Err(Error::other("the desktop session ended right away"))
                }
            }
        }
    }

    fn start_bridge(&self, allow_root: bool) {
        let mut bridge = lock(&self.inner.bridge);
        if bridge.is_some() {
            return;
        }
        let platform = self.inner.platform.clone();
        match Bridge::start(allow_root, move |request| match request {
            Request::App(package) => {
                if let Err(e) = platform.launch_app(&package) {
                    log::warn!("launching {package}: {e}");
                }
            }
            Request::Setting(id) => platform.open_setting(&id),
        }) {
            Ok(b) => *bridge = Some(b),
            Err(e) => log::error!("Android launchers will not work: {e}"),
        }
    }

    /// Ends the session. Safe to call from the notification while no UI exists.
    pub fn stop_session(&self) {
        lock(&self.inner.session_cancel).cancel();
        {
            let mut m = self.model();
            if m.session == SessionState::Stopping {
                return;
            }
            m.session = SessionState::Stopping;
        }
        self.inner.platform.close_desktop();
        self.spawn("stop-session", |e| {
            if let Err(error) = e.stop_runtimes() {
                // Nothing was cut off, so the session is still there.
                e.edit(|m| m.session = SessionState::Running);
                return e.notify(Tone::Error, format!("Linux was not stopped: {error}"));
            }
            e.inner.platform.stop_x_server();
            *lock(&e.inner.bridge) = None;
            if e.model().setup.is_none() && e.model().package_task.is_none() {
                e.inner.platform.keep_alive(false);
            }
            e.edit(|m| {
                m.session = SessionState::Stopped;
                m.starting_since = None;
            });
        });
    }

    fn stop_runtimes(&self) -> Result<()> {
        // Not `self.chroot()`: that could show a superuser prompt just to stop nothing.
        if let Some(c) = self.inner.chroot.get() {
            c.stop()?;
        }
        self.inner.native.stop()
    }

    // ── Packages ──

    fn begin_package_task(
        &self,
        action: PackageAction,
        package: &str,
        name: &str,
    ) -> Option<CancelToken> {
        let mut m = self.model();
        if m.package_task.is_some() || m.setup.is_some() || !m.is_set_up() {
            return None;
        }
        let status = match action {
            PackageAction::Install => format!("Preparing {name}..."),
            PackageAction::Remove => "Preparing removal...".into(),
            PackageAction::UpgradeAll => "Checking for updates...".into(),
            PackageAction::GoBack => "Looking for the earlier version...".into(),
            PackageAction::Repair => "Looking for incomplete packages...".into(),
        };
        m.package_task = Some(PackageTask {
            action,
            package: package.into(),
            name: name.into(),
            task: Task::new(status),
        });
        drop(m);
        let cancel = CancelToken::new();
        *lock(&self.inner.package_cancel) = cancel.clone();
        self.inner.platform.keep_alive(true);
        self.inner.platform.repaint();
        Some(cancel)
    }

    fn finish_package_task(&self, result: Result<String>) {
        if let Some(Err(e)) = self.chroot().map(|c| c.allow_root_apps()) {
            log::warn!("root apps: {e}");
        }
        self.edit(|m| m.package_task = None);
        match result {
            Ok(text) => self.notify(Tone::Success, text),
            Err(Error::Cancelled) => self.notify(Tone::Info, "Operation cancelled"),
            Err(e) => self.notify(Tone::Error, e.to_string()),
        }
        if self.model().session == SessionState::Stopped {
            self.inner.platform.keep_alive(false);
        }
        self.load_installed();
    }

    fn package_progress(&self) -> TaskProgress<'_> {
        TaskProgress {
            engine: self,
            select: |m| m.package_task.as_mut().map(|p| &mut p.task),
        }
    }

    pub fn install_package(&self, package: &str) {
        let package = package.to_owned();
        if package != "debian" && !security::is_safe_package_name(&package) {
            return self.notify(Tone::Error, "Invalid package name");
        }
        let name = if package == "debian" {
            "Debian".to_owned()
        } else {
            catalog::display_name(&package)
        };
        let Some(cancel) = self.begin_package_task(PackageAction::Install, &package, &name) else {
            return;
        };
        self.spawn("install-package", move |e| {
            let progress = e.package_progress();
            let result = {
                let _guard = lock(&e.inner.packages);
                match e.chroot() {
                    Some(c) => c.install_package(&e.inner.http, &package, &cancel, &progress),
                    None => e.inner.native.install_package(&package, &cancel, &progress),
                }
            };
            if result.is_ok() {
                e.update_settings(|s| {
                    s.store_packages.insert(package.clone());
                });
                lock(&e.inner.icons).remove(&package);
            }
            e.finish_package_task(result.map(|_| format!("{name} installed")));
        });
    }

    pub fn remove_package(&self, package: &str) {
        let package = package.to_owned();
        let name = catalog::display_name(&package);
        let Some(cancel) = self.begin_package_task(PackageAction::Remove, &package, &name) else {
            return;
        };
        self.spawn("remove-package", move |e| {
            let progress = e.package_progress();
            progress.step(0.15, &format!("Removing {name}..."));
            let result = e.with_apt(&cancel, &progress, |apt| apt.remove(&package));
            if result.is_ok() {
                e.update_settings(|s| {
                    s.store_packages.remove(&package);
                });
            }
            e.finish_package_task(result.map(|_| format!("{name} removed")));
        });
    }

    pub fn upgrade_all(&self) {
        let Some(cancel) = self.begin_package_task(PackageAction::UpgradeAll, "", "packages")
        else {
            return;
        };
        self.spawn("upgrade-packages", move |e| {
            let progress = e.package_progress();
            let result = e.with_apt(&cancel, &progress, |apt| apt.upgrade_all(&progress));
            e.edit(|m| {
                m.store.upgrades_checked = false;
                // The lists were fetched again just now, or not.
                match &result {
                    Ok(_) => m.store.upgrades_error = None,
                    Err(error @ Error::Network(_)) => {
                        m.store.upgrades_error = Some(error.to_string())
                    }
                    Err(_) => {}
                }
            });
            e.finish_package_task(result.and_then(|left| match left {
                0 => Ok("All packages updated".into()),
                n => Err(Error::other(format!("{n} package(s) could not be updated"))),
            }));
            e.check_upgrades(false);
        });
    }

    /// Undoes the update of one package, if a repository still has the version before it.
    pub fn go_back(&self, change: &Change) {
        let (package, version, name) = (
            change.name.clone(),
            change.from.clone(),
            catalog::display_name(&change.name),
        );
        let Some(cancel) = self.begin_package_task(PackageAction::GoBack, &package, &name) else {
            return;
        };
        self.spawn("go-back", move |e| {
            let progress = e.package_progress();
            let result = e.with_apt(&cancel, &progress, |apt| {
                apt.go_back(&package, &version, &progress)
            });
            e.edit(|m| m.store.upgrades_checked = false);
            e.finish_package_task(result.map(|()| format!("{name} is at version {version} again")));
            e.check_upgrades(false);
        });
    }

    /// Completes packages that an interrupted operation left behind.
    pub fn repair_packages(&self) {
        let Some(cancel) = self.begin_package_task(PackageAction::Repair, "", "packages") else {
            return;
        };
        self.spawn("repair-packages", move |e| {
            let progress = e.package_progress();
            progress.step(0.1, "Repairing packages...");
            let result = e.with_apt(&cancel, &progress, |apt| {
                apt.repair().or_else(|error| {
                    log::warn!("{error}");
                    // The lists may still name versions that the server does not have any more.
                    apt.update()?;
                    apt.repair()
                })
            });
            e.finish_package_task(result.map(|()| "All packages are complete".into()));
        });
    }

    pub fn cancel_package_task(&self) {
        lock(&self.inner.package_cancel).cancel();
        self.edit(|m| {
            if let Some(p) = &mut m.package_task {
                p.task.cancelling = true;
                p.task.status = "Stopping at the next safe point...".into();
            }
        });
    }

    pub fn search_packages(&self, query: &str) {
        let query = query.trim().to_owned();
        self.edit(|m| {
            m.store.query = query.clone();
            m.store.searching = true;
        });
        self.spawn("search-packages", move |e| {
            // Read-only, so it does not wait for a running installation.
            let result = match e.chroot() {
                Some(c) => c.with_apt(&CancelToken::new(), &NoProgress, |a| a.search(&query, 60)),
                None if e.inner.native.is_bootstrapped() => {
                    e.inner
                        .native
                        .with_apt(&CancelToken::new(), &NoProgress, |a| a.search(&query, 60))
                }
                None => Ok(vec![]),
            };
            e.edit(|m| {
                // A newer query is on its way.
                if m.store.query != query {
                    return;
                }
                m.store.searching = false;
                match result {
                    Ok(found) => (m.store.results, m.store.error) = (found, None),
                    Err(error) => {
                        (m.store.results, m.store.error) = (vec![], Some(error.to_string()))
                    }
                }
            });
        });
    }

    /// Packages the user chose, not every library on the system.
    pub fn load_installed(&self) {
        self.spawn("installed-packages", |e| {
            let db = e.database();
            let mode = if e.chroot().is_some() {
                RuntimeMode::Chroot
            } else {
                RuntimeMode::Native
            };
            let mut names = e.settings().store_packages;
            names.extend(catalog::FEATURED.iter().map(|f| f.package(mode).to_owned()));
            let mut installed: Vec<_> = names.iter().filter_map(|n| db.get(n)).collect();
            if mode == RuntimeMode::Native && debian::is_installed(&e.inner.paths) {
                installed.push(droiddesk_package_manager::Package {
                    name: "debian".into(),
                    description: "Minimal PRoot container for apt packages".into(),
                    installed: true,
                    ..Default::default()
                });
            }
            // An operation that outlived an earlier process of the app may still be at work.
            let busy = PackageLock::holder(&e.inner.paths.package_lock()).is_some();
            let incomplete = (db.has_unfinished() && !busy).then(|| db.unfinished().to_vec());
            e.edit(|m| {
                m.store.installed = installed;
                m.store.incomplete = incomplete;
            });
        });
    }

    /// Lists outdated packages; `refresh` downloads the package lists first.
    pub fn check_upgrades(&self, refresh: bool) {
        if !self.model().is_set_up()
            || std::mem::replace(&mut self.model().store.checking_upgrades, true)
        {
            return;
        }
        self.inner.platform.repaint();
        self.spawn("check-upgrades", move |e| {
            let root = if e.chroot().is_some() {
                e.inner.paths.rootfs()
            } else {
                e.inner.paths.prefix()
            };
            let mut history = history::updates(&root, &e.database());
            let (refreshed, result) = e.with_apt(&CancelToken::new(), &NoProgress, |apt| {
                let refreshed = if refresh { apt.update() } else { Ok(()) };
                if let Err(error) = apt.mark_available(&mut history) {
                    log::warn!("{error}");
                }
                (refreshed, apt.upgradable())
            });
            e.edit(|m| {
                m.store.checking_upgrades = false;
                m.store.upgrades_checked = true;
                m.store.history = history;
                if refresh {
                    m.store.upgrades_error = refreshed.err().map(|e| e.to_string());
                }
                match result {
                    Ok(list) => m.store.upgrades = list,
                    Err(error) => m.store.upgrades_error = Some(error.to_string()),
                }
            });
        });
    }

    /// Cached icon of a package. The first request starts a lookup and returns `None`.
    pub fn package_icon(&self, package: &str) -> Option<Icon> {
        let mut icons = lock(&self.inner.icons);
        if let Some(known) = icons.get(package) {
            return known.clone();
        }
        // Few lookups at a time: a long list must not open sixty connections.
        if icons.values().filter(|i| i.is_none()).count() > 400 {
            return None;
        }
        icons.insert(package.to_owned(), None);
        drop(icons);
        let package = package.to_owned();
        static SLOTS: Mutex<()> = Mutex::new(());
        self.spawn("package-icon", move |e| {
            let _slot = lock(&SLOTS);
            let usr = if e.chroot().is_some() {
                e.inner.paths.rootfs().join("usr")
            } else {
                e.inner.paths.prefix()
            };
            let finder = IconFinder {
                usr: usr.is_dir().then_some(usr),
                cache: e.inner.paths.icons(),
                http: &e.inner.http,
            };
            let names = catalog::find(&package).map_or(&[][..], |f| f.icons);
            if let Some(icon) = finder.find(&e.database(), &package, names) {
                lock(&e.inner.icons).insert(package, Some(icon));
                e.inner.platform.repaint();
            }
        });
        None
    }

    // ── Terminal ──

    /// Runs a command, or answers the one that is running (for example apt's "[Y/n]").
    pub fn terminal_submit(&self, line: &str) {
        let running = self.edit(|m| {
            let running = m.terminal.running;
            m.terminal.log.push_str(&if running {
                format!("{line}\n")
            } else {
                format!("$ {line}\n")
            });
            running
        });
        if running {
            if !self.inner.terminal_input.send_line(line) {
                self.edit(|m| m.terminal.log.push_str("[input is closed]\n"));
            }
            return;
        }
        if line.trim().is_empty() {
            return;
        }
        self.edit(|m| m.terminal.running = true);
        let cancel = CancelToken::new();
        *lock(&self.inner.terminal_cancel) = cancel.clone();
        let line = line.to_owned();
        self.spawn("terminal", move |e| {
            let spec = match e.chroot() {
                Some(c) if c.is_rootfs_ready() => Some(c.shell(&line)),
                Some(_) => None,
                None => e.inner.native.is_bootstrapped().then(|| {
                    e.inner
                        .native
                        .command(&["bash", "-c", &line])
                        .cwd(e.inner.paths.home())
                }),
            };
            let result = match spec {
                None => Err(Error::NotReady("Linux is not installed yet".into())),
                Some(spec) => {
                    process::run_interactive(&spec, &cancel, &e.inner.terminal_input, &mut |data| {
                        e.edit(|m| m.terminal.log.push_bytes(data));
                    })
                }
            };
            e.edit(|m| {
                m.terminal.running = false;
                if !m.terminal.log.as_str().ends_with('\n') {
                    m.terminal.log.push_str("\n");
                }
                match result {
                    Ok(o) if o.success() => {}
                    Ok(o) => m
                        .terminal
                        .log
                        .push_str(&format!("[{}]\n", process::describe(o.status))),
                    Err(Error::Cancelled) => m.terminal.log.push_str("^C\n"),
                    Err(error) => m.terminal.log.push_str(&format!("{error}\n")),
                }
            });
        });
    }

    pub fn terminal_interrupt(&self) {
        lock(&self.inner.terminal_cancel).cancel();
    }

    pub fn terminal_clear(&self) {
        self.edit(|m| m.terminal.log.clear());
    }

    // ── Search and launch ──

    pub fn search_everything(&self, query: &str) -> Vec<Item> {
        let dirs = self.menu_dirs().0;
        let apps = self.model().android_apps.clone();
        search::search(query, &apps, &dirs, 80)
    }

    /// Folders with menu entries, and the folder with the programs, of the active runtime.
    fn menu_dirs(&self) -> ([PathBuf; 2], PathBuf) {
        let paths = &self.inner.paths;
        let (home, usr) = match self.inner.chroot.get() {
            Some(_) => (paths.rootfs().join("root"), paths.rootfs().join("usr")),
            _ => (paths.home(), paths.prefix()),
        };
        (
            [
                usr.join("share/applications"),
                home.join(".local/share/applications"),
            ],
            usr.join("bin"),
        )
    }

    pub fn launch_item(&self, target: Target) {
        match target {
            Target::Android(package) => {
                if let Err(e) = self.inner.platform.launch_app(&package) {
                    self.notify(Tone::Error, e.to_string());
                }
            }
            Target::Setting(id) => self.inner.platform.open_setting(id),
            Target::Linux(_) | Target::Folder(_) => {
                self.open_desktop();
                self.spawn("launch-item", move |e| {
                    let up = process::wait_until(
                        READY_LIMIT * 2,
                        Duration::from_millis(200),
                        &CancelToken::new(),
                        || e.model().session == SessionState::Running,
                    );
                    if !up {
                        return;
                    }
                    let home = if e.chroot().is_some() {
                        "/root".to_owned()
                    } else {
                        e.inner.paths.home().display().to_string()
                    };
                    let desktop = e.model().desktop.unwrap_or_default();
                    let argv = match target {
                        Target::Folder(name) => {
                            vec![desktop.file_manager().to_owned(), format!("{home}/{name}")]
                        }
                        Target::Linux(id) if e.menu_dirs().1.join("gtk-launch").exists() => {
                            vec!["gtk-launch".into(), id]
                        }
                        Target::Linux(id) => match launchers::entry_command(
                            &e.menu_dirs().0,
                            &id,
                            desktop.terminal(),
                        ) {
                            Some(argv) => argv,
                            None => {
                                return e.notify(Tone::Error, format!("{id} cannot be started"))
                            }
                        },
                        _ => return,
                    };
                    e.spawn_in_session(&argv.iter().map(String::as_str).collect::<Vec<_>>());
                });
            }
        }
    }

    fn spawn_in_session(&self, argv: &[&str]) {
        match self.chroot() {
            Some(c) => c.spawn_in_session(argv),
            None => self.inner.native.spawn_in_session(argv),
        }
    }

    // ── Dock ──

    pub fn dock_packages(&self) -> Vec<String> {
        self.dock()
    }

    pub fn set_dock(&self, packages: Vec<String>) {
        let apps = self.model().android_apps.clone();
        let mut chosen: Vec<String> = vec![];
        for p in packages {
            if chosen.len() < MAX_DOCK_APPS
                && !chosen.contains(&p)
                && apps.iter().any(|a| a.package == p)
            {
                chosen.push(p);
            }
        }
        self.update_settings(|s| s.dock_packages = Some(chosen.clone()));
        if self.model().session != SessionState::Running {
            return;
        }
        self.spawn("update-dock", move |e| {
            let desktop = e.model().desktop.unwrap_or_default();
            let synced = match e.chroot() {
                Some(c) => c.sync_home(desktop, &chosen),
                None => e.inner.native.sync_launchers(desktop, &chosen),
            };
            if let Err(error) = synced {
                return e.notify(Tone::Error, format!("Could not update dock: {error}"));
            }
            if desktop != DesktopEnv::Xfce4 {
                return;
            }
            for argv in launchers::live_dock_commands(&apps, &chosen) {
                let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
                let spec = match e.chroot() {
                    Some(c) => c.command(&argv),
                    None => e.inner.native.command(&argv),
                };
                // Resetting an id that does not exist fails, which is fine.
                let _ = process::run(
                    &spec.timeout(Duration::from_secs(5)),
                    &CancelToken::new(),
                    &mut |_| {},
                );
            }
            e.notify(Tone::Success, "Dock updated");
        });
    }

    // ── Snapshots ──

    /// Ends the session and returns when nothing runs any more.
    fn end_session_and_wait(&self) -> Result<()> {
        self.stop_session();
        // Takes long only while a package tool of the user finishes.
        process::wait_until(
            Duration::from_secs(900),
            Duration::from_millis(100),
            &CancelToken::new(),
            || self.model().session != SessionState::Stopping,
        );
        if self.model().session == SessionState::Stopped {
            Ok(())
        } else {
            Err(Error::NotReady(
                "Linux could not be stopped. Try again in a moment.".into(),
            ))
        }
    }

    /// One job at a time that changes the files of the system. `failed` begins the error message.
    fn background_job(
        &self,
        label: &str,
        failed: &'static str,
        work: impl FnOnce(&Engine) -> Result<String> + Send + 'static,
    ) {
        {
            let mut m = self.model();
            if m.snapshot_busy.is_some() {
                return;
            }
            m.snapshot_busy = Some(label.to_owned());
        }
        self.inner.platform.repaint();
        self.spawn("snapshot", move |e| {
            let result = work(e);
            let list = snapshot::list(&e.inner.paths.snapshots());
            let kept_homes = snapshot::kept_homes(&e.linux_home(e.chroot()));
            e.edit(|m| {
                m.snapshot_busy = None;
                m.snapshots = list;
                m.kept_homes = kept_homes;
            });
            match result {
                Ok(text) => e.notify(Tone::Success, text),
                Err(error) => e.notify(Tone::Error, format!("{failed}: {error}")),
            }
        });
    }

    pub fn create_snapshot(&self) {
        self.background_job("Creating snapshot...", "Snapshot failed", |e| {
            match e.chroot() {
                Some(c) => c.create_snapshot()?,
                None => {
                    let packages = e.inner.native.database().installed_names();
                    snapshot::create(
                        &e.inner.paths.snapshots(),
                        &e.inner.paths.home(),
                        RuntimeMode::Native,
                        &packages,
                    )?;
                }
            }
            Ok("Desktop snapshot created".into())
        });
    }

    /// Stops the session, replaces the home directory and reinstalls missing packages.
    pub fn restore_snapshot(&self, name: &str) {
        let name = name.to_owned();
        self.background_job("Restoring snapshot...", "Snapshot failed", move |e| {
            e.end_session_and_wait()?;
            let packages = match e.chroot() {
                Some(c) => c.restore_snapshot(&name)?,
                None => snapshot::restore(
                    &e.inner.paths.snapshots(),
                    &name,
                    &e.inner.paths.home(),
                    RuntimeMode::Native,
                )?,
            };
            let db = e.database();
            let missing: Vec<&str> = packages
                .iter()
                .map(String::as_str)
                .filter(|p| !db.is_installed(p))
                .collect();
            if missing.is_empty() {
                return Ok("Snapshot restored".into());
            }
            e.edit(|m| {
                m.snapshot_busy = Some(format!("Reinstalling {} packages...", missing.len()))
            });
            match e.with_apt(&CancelToken::new(), &NoProgress, |apt| {
                apt.install(&missing, &NoProgress)
            }) {
                Ok(()) => Ok("Snapshot restored".into()),
                Err(error) => Ok(format!(
                    "Files restored, but some packages are missing: {error}"
                )),
            }
        });
    }

    /// Undoes a restore: the files from before it come back, and the present ones are kept.
    pub fn put_home_back(&self, name: &str) {
        let name = name.to_owned();
        self.background_job(
            "Putting your files back...",
            "Your files were not changed",
            move |e| {
                e.end_session_and_wait()?;
                match e.chroot() {
                    Some(c) => c.put_home_back(&name)?,
                    None => snapshot::put_home_back(&e.inner.paths.home(), &name)?,
                }
                Ok("Your earlier files are back".into())
            },
        );
    }

    pub fn delete_kept_home(&self, name: &str) {
        let name = name.to_owned();
        self.background_job(
            "Deleting the earlier files...",
            "The files were not deleted",
            move |e| {
                match e.chroot() {
                    Some(c) => c.delete_kept_home(&name)?,
                    None => snapshot::delete_kept_home(&e.inner.paths.home(), &name)?,
                }
                Ok("Earlier files deleted".into())
            },
        );
    }

    pub fn delete_snapshot(&self, name: &str) {
        let result = snapshot::delete(&self.inner.paths.snapshots(), name);
        let list = snapshot::list(&self.inner.paths.snapshots());
        self.edit(|m| m.snapshots = list);
        if let Err(e) = result {
            self.notify(Tone::Error, e.to_string());
        }
    }

    // ── Earlier systems ──

    /// Corrects the owners of system files that DroidDesk 1.3.1 unpacked. The interface asks before.
    pub fn repair_owners(&self) {
        self.background_job(
            "Repairing system files...",
            "The system files were not repaired",
            |e| {
                e.end_session_and_wait()?;
                let count = {
                    let _guard = lock(&e.inner.packages);
                    e.chroot()
                        .ok_or_else(|| Error::NotReady("This system needs root access".into()))?
                        .repair_owners(&e.inner.http, &NoProgress)?
                };
                e.refresh_now();
                Ok(format!("{count} system files repaired"))
            },
        );
    }

    /// Exchanges the system in use for one that was set aside.
    pub fn put_system_back(&self, name: &str, mode: RuntimeMode) {
        let name = name.to_owned();
        self.background_job(
            "Putting the system back...",
            "The system was not put back",
            move |e| {
                e.end_session_and_wait()?;
                {
                    let _guard = lock(&e.inner.packages);
                    match mode {
                        RuntimeMode::Chroot => e
                            .chroot()
                            .ok_or_else(|| Error::NotReady("This system needs root access".into()))?
                            .put_back(&name)?,
                        RuntimeMode::Native => aside::put_back(&e.inner.paths.files, &name, mode)?,
                    }
                }
                e.refresh_now();
                Ok("The earlier system is back".into())
            },
        );
    }

    /// Deletes a system that was set aside. The interface asks before.
    pub fn delete_system(&self, name: &str, mode: RuntimeMode) {
        let name = name.to_owned();
        self.background_job(
            "Deleting the earlier system...",
            "The system was not deleted",
            move |e| {
                match mode {
                    RuntimeMode::Chroot => e
                        .chroot()
                        .ok_or_else(|| Error::NotReady("This system needs root access".into()))?
                        .delete_aside(&name)?,
                    RuntimeMode::Native => aside::delete(&e.inner.paths.files, &name, mode)?,
                }
                e.refresh_now();
                Ok("Earlier system deleted".into())
            },
        );
    }

    // ── Storage ──

    pub fn measure_storage(&self) {
        if std::mem::replace(&mut self.model().measuring_storage, true) {
            return;
        }
        self.spawn("measure-storage", |e| {
            let p = &e.inner.paths;
            let count = e.database().installed_count();
            let info = match e.chroot() {
                Some(_) => storage::measure(
                    &p.files,
                    &p.rootfs(),
                    &p.rootfs().join("root"),
                    &p.rootfs().join("var"),
                    count,
                ),
                None => storage::measure(
                    &p.files,
                    &p.prefix(),
                    &p.home(),
                    &p.prefix().join("var"),
                    count,
                ),
            };
            e.edit(|m| {
                m.storage = Some(info);
                m.measuring_storage = false;
            });
        });
    }

    pub fn clean_packages(&self) {
        self.spawn("clean-packages", |e| {
            let before = e.model().storage.map_or(0, |s| s.cache);
            match e.with_apt(&CancelToken::new(), &NoProgress, |apt| apt.clean()) {
                Ok(()) => {
                    e.edit(|m| m.storage = None);
                    e.measure_storage();
                    process::wait_until(
                        Duration::from_secs(60),
                        Duration::from_millis(50),
                        &CancelToken::new(),
                        || e.model().storage.is_some(),
                    );
                    let after = e.model().storage.map_or(0, |s| s.cache);
                    e.notify(
                        Tone::Success,
                        format!(
                            "Freed {}",
                            droiddesk_core::text::format_bytes(before.saturating_sub(after))
                        ),
                    );
                }
                Err(error) => e.notify(
                    Tone::Error,
                    format!("Could not clean the package cache: {error}"),
                ),
            }
        });
    }

    // ── App updates ──

    /// Automatic checks run at most every six hours and stay silent on errors.
    pub fn check_for_update(&self, manual: bool) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let settings = self.settings();
        if !manual && now.saturating_sub(settings.update_last_check) < update::CHECK_INTERVAL_MS {
            return;
        }
        {
            let mut m = self.model();
            if m.update.checking || m.update.downloading.is_some() {
                return;
            }
            m.update.checking = true;
            m.update.error = None;
        }
        self.inner.platform.repaint();
        self.spawn("check-update", move |e| {
            let result = update::check(&e.inner.http, &e.inner.platform.version());
            if result.is_ok() {
                e.update_settings(|s| s.update_last_check = now);
            }
            e.edit(|m| {
                m.update.checking = false;
                match result {
                    Ok(Some(r))
                        if manual || settings.update_skipped_tag.as_deref() != Some(&r.tag) =>
                    {
                        m.update.prompt = true;
                        m.update.available = Some(r);
                    }
                    Ok(_) => {
                        m.update.available = None;
                        if manual {
                            m.notice = Some(Notice {
                                text: "DroidDesk is up to date".into(),
                                tone: Tone::Success,
                                at: Instant::now(),
                            });
                        }
                    }
                    Err(error) if manual => {
                        m.update.error = Some(format!("Could not check for updates: {error}"))
                    }
                    Err(error) => log::info!("update check: {error}"),
                }
            });
        });
    }

    pub fn dismiss_update(&self, skip_version: bool) {
        let tag = self.edit(|m| {
            m.update.prompt = false;
            m.update.error = None;
            m.update.available.as_ref().map(|r| r.tag.clone())
        });
        if skip_version {
            self.update_settings(|s| s.update_skipped_tag = tag);
            self.edit(|m| m.update.available = None);
        }
    }

    pub fn download_update(&self) {
        let Some(release) = self.model().update.available.clone() else {
            return;
        };
        {
            let mut m = self.model();
            if m.update.downloading.is_some() {
                return;
            }
            m.update.downloading = Some((0, release.apk_size));
            m.update.error = None;
        }
        let cancel = CancelToken::new();
        *lock(&self.inner.update_cancel) = cancel.clone();
        self.spawn("download-update", move |e| {
            let dir = e.inner.paths.updates();
            let file = update::apk_path(&dir, &release);
            let result = (|| {
                for old in std::fs::read_dir(&dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|f| f.path() != file)
                {
                    fsutil::remove_any(&old.path())?;
                }
                let size = (release.apk_size > 0).then_some(release.apk_size);
                e.inner.http.download(
                    &release.apk_url,
                    &file,
                    size,
                    &cancel,
                    &mut |done, total| {
                        e.edit(|m| {
                            m.update.downloading = Some((done, total.unwrap_or(release.apk_size)))
                        });
                    },
                )?;
                update::verify_download(&file, &release).inspect_err(|_| {
                    let _ = fsutil::remove_any(&file);
                })?;
                e.inner.platform.verify_update(&file)?;
                e.inner.platform.install_update(&file)
            })();
            e.edit(|m| {
                m.update.downloading = None;
                match result {
                    Ok(()) => m.update.ready = true,
                    Err(Error::Cancelled) => {}
                    Err(error) => m.update.error = Some(error.to_string()),
                }
            });
        });
    }

    pub fn cancel_update(&self) {
        lock(&self.inner.update_cancel).cancel();
    }

    // ── Android integration ──

    pub fn toggle_home_app(&self) {
        if !self.inner.platform.is_home_app() {
            return self.inner.platform.request_home_role();
        }
        self.spawn("leave-home", |e| {
            if let Some(c) = e.chroot() {
                if let Err(error) = c.release_home_role() {
                    log::warn!("{error}");
                }
            }
            e.inner.platform.choose_other_home();
            e.refresh_now();
        });
    }
}
