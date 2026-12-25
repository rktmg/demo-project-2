// SPDX-License-Identifier: GPL-3.0-only
//! The rooted runtime: a full Ubuntu or Kali root filesystem. Every privileged step is done by
//! the helper executable, started through `su`.
use crate::http::Http;
use crate::platform::Platform;
use crate::signature::{self, PublicKey};
use crate::storage::device_space;
use droiddesk_core::{
    fsutil, AppPaths, DesktopEnv, Distro, Error, IoContext, Progress, Result, SubProgress,
};
use droiddesk_helper::protocol::Parser;
use droiddesk_linux::aside::{self, State};
use droiddesk_linux::{
    chroot::LAUNCH_CLIENT,
    defaults,
    desktop_entry::{self, DesktopEntry},
    launchers, rootfs, snapshot, xfce,
};
use droiddesk_package_manager::{space::SpaceGuard, Apt, Database, Runner};
use droiddesk_process::{self as process, gentle, CancelToken, CommandSpec, Output, Service};
use droiddesk_security as security;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const CORE_PACKAGES: &[&str] = &[
    "locales",
    "ca-certificates",
    "wget",
    "curl",
    "dbus-x11",
    "xclip",
    "x11-utils",
    "x11-xserver-utils",
    "procps",
    "desktop-file-utils",
];
const GRAPHICS_PACKAGES: &[&str] = &[
    "mesa-vulkan-drivers",
    "libgl1-mesa-dri",
    "libglx-mesa0",
    "libgl1",
    "vulkan-tools",
];
const LOOK_PACKAGES: &[&str] = &["papirus-icon-theme", "fonts-noto-core", "fonts-dejavu-core"];
const TOOL_PACKAGES: &[&str] = &[
    "git",
    "nano",
    "htop",
    "wget",
    "curl",
    "python3",
    "python3-pip",
    "openssh-client",
    "sudo",
];
/// Reading the package lists takes long on a slow phone.
const QUERY_LIMIT: Duration = Duration::from_secs(180);
const WALLPAPER: &str = "/usr/share/backgrounds/droiddesk/ubuntu-touch.jpg";

pub struct ChrootRuntime {
    paths: AppPaths,
    platform: Arc<dyn Platform>,
    su: PathBuf,
    session: Mutex<Option<Session>>,
}

enum Session {
    /// Started by this process.
    Own(Service),
    /// Started by an earlier process of the app that Android ended.
    Adopted,
}

/// Numbers operations of the helper, so that a request to stop never meets the next one.
static OPERATION: AtomicU32 = AtomicU32::new(0);

fn operation() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        OPERATION.fetch_add(1, Ordering::Relaxed)
    )
}

struct RootRunner<'a> {
    runtime: &'a ChrootRuntime,
    cancel: &'a CancelToken,
    progress: &'a dyn Progress,
}

impl RootRunner<'_> {
    /// The helper supervises the tool as root. The app has no power over a root process, and the
    /// operation goes on if Android ends the app.
    fn change(
        &self,
        argv: &[&str],
        cancelled: &dyn Fn() -> bool,
        seen: &dyn Fn(&[u8]),
    ) -> Result<Output> {
        self.progress.log(&format!("# {}\n", argv.join(" ")));
        let id = operation();
        let wish = self.runtime.paths.cancel_file(&id);
        let mut args = vec!["package", id.as_str()];
        args.extend(argv);
        let ask = || {
            if let Err(e) = fsutil::write(&wish, "") {
                log::error!("the request to stop was not delivered: {e}");
            }
        };
        let result =
            gentle::run_supervised(&self.runtime.helper(&args), cancelled, &ask, &mut |d| {
                seen(d);
                self.progress.log(&String::from_utf8_lossy(d));
            });
        fsutil::remove_any(&wish)?;
        result
    }
}

impl Runner for RootRunner<'_> {
    fn run(&self, argv: &[&str]) -> Result<Output> {
        self.cancel.check()?;
        let guard = SpaceGuard::new(device_space(&self.runtime.paths.files).ok().map(|s| s.0));
        let output = self.change(
            argv,
            &|| self.cancel.is_cancelled() || guard.is_short(),
            &|d| guard.feed(d),
        )?;
        if guard.is_short() && !output.success() {
            Err(guard.error())
        } else {
            Ok(output)
        }
    }
    fn finish(&self, argv: &[&str]) -> Result<Output> {
        self.change(argv, &|| false, &|_| {})
    }
    fn query(&self, argv: &[&str]) -> Result<Output> {
        let mut args = vec!["exec"];
        args.extend(argv);
        process::run(
            &self.runtime.helper(&args).timeout(QUERY_LIMIT),
            self.cancel,
            &mut |_| {},
        )
    }
    fn relocated(&self) -> bool {
        false
    }
    fn cancel_token(&self) -> &CancelToken {
        self.cancel
    }
    fn database(&self) -> Database {
        self.runtime.database()
    }
}

impl ChrootRuntime {
    pub fn new(platform: Arc<dyn Platform>, su: PathBuf) -> Self {
        Self {
            paths: platform.paths(),
            platform,
            su,
            session: Mutex::new(None),
        }
    }

    /// `su -c '<helper>' 'root' ...`
    fn helper(&self, args: &[&str]) -> CommandSpec {
        // The helper binds the first into the system and looks into the second for the wish to
        // cancel. Until the desktop is shown for the first time, nobody else has made them. They
        // must belong to the app: its X server puts its socket there.
        for dir in [self.paths.x11_socket_dir(), self.paths.tmp()] {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                log::error!("create {}: {e}", dir.display());
            }
        }
        let (files, native) = (
            self.paths.files.display().to_string(),
            self.paths.native_lib.display().to_string(),
        );
        let mut all = vec!["root", &files, &native];
        all.extend(args);
        let mut spec = CommandSpec::new(&self.su)
            .arg("-c")
            .arg(security::su::command_line(&self.paths.helper(), &all));
        for name in ["PATH", "ANDROID_DATA", "ANDROID_ROOT", "BOOTCLASSPATH"] {
            if let Ok(value) = std::env::var(name) {
                spec = spec.env(name, value);
            }
        }
        spec
    }

    /// Runs a helper command, forwarding its progress reports.
    fn run_helper(
        &self,
        args: &[&str],
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<String> {
        let mut parser = Parser::default();
        process::run(&self.helper(args), cancel, &mut |d| {
            parser.push(d, progress)
        })?
        .check(args.first().unwrap_or(&"helper"))
    }

    fn quietly(&self, args: &[&str]) -> Result<String> {
        process::capture(&self.helper(args))
    }

    pub fn is_rootfs_ready(&self) -> bool {
        rootfs::is_ready(&self.paths.rootfs())
    }

    /// What is at the place of the root filesystem. Asks root when the app itself sees something
    /// that it cannot use.
    pub fn state(&self) -> Result<State> {
        if self.is_rootfs_ready() {
            return Ok(State::Ready);
        }
        if matches!(
            aside::state(&self.paths.rootfs(), rootfs::is_ready),
            Ok(State::Absent)
        ) {
            return Ok(State::Absent);
        }
        let answer = self.quietly(&["inspect"])?;
        let state = answer
            .lines()
            .last()
            .and_then(State::from_id)
            .ok_or_else(|| Error::other("the helper gave no answer"))?;
        if state == State::Ready && !self.is_rootfs_ready() {
            return Err(Error::NotReady("The Linux system is there, but Android does not let DroidDesk look into it. Nothing was changed.".into()));
        }
        Ok(state)
    }

    pub fn set_aside(&self) -> Result<()> {
        self.quietly(&["set-aside"]).map(drop)
    }

    pub fn put_back(&self, name: &str) -> Result<()> {
        self.quietly(&["put-back", name]).map(drop)
    }

    pub fn delete_aside(&self, name: &str) -> Result<()> {
        self.quietly(&["delete-aside", name]).map(drop)
    }

    pub fn installed_desktop(&self) -> Option<DesktopEnv> {
        if !self.is_rootfs_ready() {
            return None;
        }
        let marker = std::fs::read_to_string(self.paths.chroot_desktop_marker()).ok();
        marker.as_deref().and_then(DesktopEnv::from_id).or_else(|| {
            self.paths
                .rootfs()
                .join("usr/bin/startxfce4")
                .exists()
                .then_some(DesktopEnv::Xfce4)
        })
    }

    pub fn distro(&self) -> Option<Distro> {
        // The system itself knows best: an earlier one may have been put back.
        let release = std::fs::read_to_string(self.paths.rootfs().join("usr/lib/os-release"))
            .unwrap_or_default();
        let id = release
            .lines()
            .find_map(|l| l.strip_prefix("ID="))
            .map(|v| v.trim_matches('"').to_owned());
        id.or_else(|| std::fs::read_to_string(self.paths.distro_file()).ok())
            .and_then(|t| Distro::from_id(&t))
    }

    pub fn database(&self) -> Database {
        let dir = self.paths.rootfs().join("var/lib/dpkg");
        Database::read(&dir.join("status"), Some(dir.join("info")))
    }

    pub fn with_apt<T>(
        &self,
        cancel: &CancelToken,
        progress: &dyn Progress,
        f: impl FnOnce(&Apt) -> T,
    ) -> T {
        f(&Apt::new(&RootRunner {
            runtime: self,
            cancel,
            progress,
        }))
    }

    /// A line that the user typed into the terminal.
    pub fn shell(&self, line: &str) -> CommandSpec {
        let id = operation();
        self.helper(&["shell", &id, line])
            .cancel_file(self.paths.cancel_file(&id))
    }

    /// A command inside the root filesystem.
    pub fn command(&self, argv: &[&str]) -> CommandSpec {
        let mut args = vec!["exec"];
        args.extend(argv);
        self.helper(&args)
    }

    // ── Installation ──

    pub fn install(
        &self,
        http: &Http,
        distro: Distro,
        desktop: DesktopEnv,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        let state = self.state()?;
        if state == State::Unusable {
            return Err(Error::NotReady(
                "There is a Linux system that cannot be used. Nothing was changed.".into(),
            ));
        }
        if state == State::Absent {
            let archive = self.download(
                http,
                distro,
                cancel,
                &SubProgress {
                    parent: progress,
                    start: 0.0,
                    span: 0.2,
                },
            )?;
            let unpack = SubProgress {
                parent: progress,
                start: 0.2,
                span: 0.15,
            };
            unpack.step(0.0, &format!("Extracting {}...", distro.label()));
            self.run_helper(
                &["extract", &archive.display().to_string()],
                cancel,
                &unpack,
            )?;
            fsutil::write_atomic(&self.paths.distro_file(), distro.id().as_bytes())?;
            fsutil::remove_any(&archive)?;
        } else {
            self.run_helper(&["configure"], cancel, progress)?;
        }
        self.with_apt(cancel, progress, |apt| {
            let part = |start, span| SubProgress {
                parent: progress,
                start,
                span,
            };
            progress.step(0.35, "Repairing interrupted packages...");
            if let Err(e) = apt.repair() {
                log::warn!("{e}");
            }
            cancel.check()?;
            progress.step(0.37, "Updating package index...");
            // The lists of one repository may be missing; the first installation shows whether
            // that matters.
            let refreshed = apt.update();
            self.minimal_installs()?;
            progress.step(0.42, "Installing core tools...");
            apt.install(CORE_PACKAGES, &part(0.42, 0.08))
                .map_err(|e| refreshed.err().filter(|_| !e.is_cancelled()).unwrap_or(e))?;
            progress.step(0.50, "Installing Mesa graphics drivers...");
            optional(apt.install(GRAPHICS_PACKAGES, &part(0.50, 0.08)))?;
            progress.step(0.58, &format!("Installing {}...", desktop.label()));
            apt.install(desktop.debian_packages(), &part(0.58, 0.24))?;
            // The names of these differ between distributions; each one is a bonus.
            progress.step(0.82, "Installing icons and fonts...");
            for package in desktop
                .optional_debian_packages()
                .iter()
                .chain(LOOK_PACKAGES)
            {
                if apt.is_available(package) {
                    optional(apt.install(&[package], &part(0.82, 0.02)))?;
                }
            }
            progress.step(0.90, "Installing Desktop Essentials tools...");
            optional(apt.install(TOOL_PACKAGES, &part(0.90, 0.07)))?;
            if desktop == DesktopEnv::Mate {
                self.put(WALLPAPER, &self.wallpaper()?)?;
                self.put(
                    &format!("usr/{}", defaults::MATE_SCHEMA),
                    defaults::mate_schema(WALLPAPER).as_bytes(),
                )?;
                let compile =
                    self.command(&["glib-compile-schemas", "/usr/share/glib-2.0/schemas"]);
                optional(process::capture(&compile).map(drop))?;
            }
            progress.step(0.97, "Cleaning up...");
            optional(apt.clean())
        })?;
        // Plasma for one is about to give up X11.
        if !self
            .paths
            .rootfs()
            .join("usr/bin")
            .join(desktop.session_program())
            .exists()
        {
            return Err(Error::NotReady(format!(
                "This {} has no {} for X11. Choose another desktop.",
                distro.label(),
                desktop.label()
            )));
        }
        self.quietly(&["marker", desktop.id()])?;
        progress.step(1.0, &format!("{} installed", desktop.label()));
        Ok(())
    }

    /// Desktop setup without recommended packages, which would triple its size.
    fn minimal_installs(&self) -> Result<()> {
        self.put(
            "etc/apt/apt.conf.d/98-droiddesk-minimal",
            b"APT::Install-Recommends \"false\";\n",
        )
    }

    fn download(
        &self,
        http: &Http,
        distro: Distro,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<PathBuf> {
        let target = self.paths.downloads().join(distro.archive_name());
        let key = match distro {
            Distro::Ubuntu => Some(signature::ubuntu_images()?),
            // Kali's image folder is not known to hold a signature; its list comes over HTTPS only.
            Distro::Kali => None,
        };
        let source = ImageSource {
            folder: distro.folder(),
            name: distro.image_name(),
            label: distro.label(),
            key,
        };
        fetch_image(http, &source, &target, cancel, progress)?;
        Ok(target)
    }

    /// Writes a root-owned file through a staged copy.
    fn put(&self, target: &str, data: &[u8]) -> Result<()> {
        let staged = self
            .paths
            .cache
            .join("chroot-staging")
            .join(security::sha256_hex(target.as_bytes()));
        fsutil::write(&staged, data)?;
        fsutil::set_mode(&staged, 0o644)?;
        let result = self.quietly(&["put", &staged.display().to_string(), target]);
        fsutil::remove_any(&staged)?;
        result.map(drop)
    }

    /// Adds a vendor's apt repository with its signing key.
    fn add_repository(&self, http: &Http, id: &str, key_url: &str, source: &str) -> Result<()> {
        let key = http
            .bytes(key_url, 1 << 20)?
            .ok_or_else(|| Error::Network("the repository key was not found".into()))?;
        if !key.starts_with(b"-----BEGIN PGP PUBLIC KEY BLOCK-----") {
            return Err(Error::Network("unexpected repository key format".into()));
        }
        let key_file = format!("etc/apt/keyrings/{id}.asc");
        self.put(&key_file, &key)?;
        self.put(
            &format!("etc/apt/sources.list.d/{id}.list"),
            source.replace("@KEY@", &format!("/{key_file}")).as_bytes(),
        )
    }

    pub fn install_package(
        &self,
        http: &Http,
        name: &str,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        progress.step(0.08, "Repairing interrupted packages...");
        self.with_apt(cancel, progress, |apt| {
            if let Err(e) = apt.repair() {
                log::warn!("{e}");
            }
            cancel.check()?;
            // Ubuntu's own firefox package only installs a snap, which cannot run here.
            let added = match name {
                "firefox" if self.distro() != Some(Distro::Kali) => {
                    self.put("etc/apt/preferences.d/mozilla", b"Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n")?;
                    self.add_repository(http, "packages.mozilla.org", "https://packages.mozilla.org/apt/repo-signing-key.gpg", "deb [signed-by=@KEY@] https://packages.mozilla.org/apt mozilla main\n")?;
                    true
                }
                "code" => {
                    self.add_repository(http, "vscode", "https://packages.microsoft.com/keys/microsoft.asc", "deb [arch=arm64 signed-by=@KEY@] https://packages.microsoft.com/repos/code stable main\n")?;
                    true
                }
                _ => false,
            };
            if added {
                progress.step(0.2, "Updating package index...");
                apt.update()?;
            }
            let rest = SubProgress { parent: progress, start: 0.3, span: 0.65 };
            match name {
                "nodejs" => apt.install(&["nodejs", "npm"], &rest),
                _ => apt.install(&[name], &rest),
            }
        })
    }

    /// The container has only the root user, and some programs refuse to start for it. Replaces
    /// menu entries of Chromium-based programs and removes VLC's check. Safe to repeat; needed
    /// again after updates.
    pub fn allow_root_apps(&self) -> Result<()> {
        const OVERRIDES: &str = "usr/local/share/applications";
        let root = self.paths.rootfs();
        for file in desktop_entry::list(&root.join("usr/share/applications")) {
            let Some(id) = file.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(entry) =
                DesktopEntry::read(&file).and_then(|e| launchers::root_override(id, &e))
            else {
                continue;
            };
            let target = format!("{OVERRIDES}/{id}.desktop");
            let text = entry.render();
            if std::fs::read_to_string(root.join(&target)).ok().as_deref() != Some(text.as_str()) {
                self.put(&target, text.as_bytes())?;
            }
        }
        const CHECK: &[u8] = b"geteuid";
        let vlc = std::fs::read(root.join("usr/bin/vlc")).unwrap_or_default();
        if vlc.windows(CHECK.len()).any(|w| w == CHECK) {
            // The parent's process id is never 0, unlike root's user id.
            self.quietly(&["exec", "sed", "-i", "s/geteuid/getppid/g", "/usr/bin/vlc"])?;
        }
        Ok(())
    }

    // ── Session ──

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Also finds a session that outlived the app. Asks root only if there are signs of one, and
    /// must not run on the thread of the interface then.
    pub fn is_running(&self) -> bool {
        if let Some(Session::Own(service)) = self.lock().as_ref() {
            return service.is_running();
        }
        let found = self.paths.session_pid_file().exists()
            && match self.quietly(&["session-state"]) {
                Ok(answer) => answer.lines().last() == Some("running"),
                Err(e) => {
                    log::warn!("looking for a session: {e}");
                    false
                }
            };
        let mut session = self.lock();
        // A start may have been faster than the answer. Its session must not be dropped, which would
        // end it.
        if let Some(Session::Own(service)) = session.as_ref() {
            return service.is_running();
        }
        *session = found.then_some(Session::Adopted);
        found
    }

    pub fn start(
        &self,
        desktop: DesktopEnv,
        dock: &[String],
        progress: &dyn Progress,
    ) -> Result<()> {
        if self.is_running() {
            return Ok(());
        }
        if !self.is_rootfs_ready() {
            return Err(Error::NotReady("Complete the desktop setup first".into()));
        }
        self.quietly(&["configure"])?;
        if let Err(e) = self.sync_home(desktop, dock) {
            log::warn!("desktop profile: {e}");
        }
        if let Err(e) = self.allow_root_apps() {
            log::warn!("root apps: {e}");
        }
        progress.step(0.6, "Starting desktop services...");
        *self.lock() = Some(Session::Own(Service::start(
            "chroot-desktop",
            &self.helper(&["session", desktop.id()]),
        )?));
        Ok(())
    }

    /// Prepares profile and launchers in app storage, then copies them in as root. Whatever the
    /// user changed on the desktop since the first start is kept.
    pub fn sync_home(&self, desktop: DesktopEnv, dock: &[String]) -> Result<()> {
        let base = self.paths.cache.join("droiddesk-xfce-profile");
        let staging = base.join("root");
        let mut push = ["Downloads", "Documents", "Pictures", ".local"]
            .map(|f| format!("root/{f}"))
            .to_vec();
        if desktop == DesktopEnv::Xfce4 {
            push.extend(self.stage_xfce(&base, &staging)?);
        }
        push.extend(self.stage_defaults(desktop, &base)?);
        let base = base.display().to_string();
        let session = launchers::SessionHome {
            host: &staging,
            inside: "/root",
            launcher: LAUNCH_CLIENT,
            desktop,
        };
        launchers::sync(&session, &self.platform.android_apps(), dock, |p| {
            self.platform.app_icon_png(p)
        })?;
        let mut args = vec!["push", base.as_str()];
        args.extend(push.iter().map(String::as_str));
        self.quietly(&args).map(drop)
    }

    fn wallpaper(&self) -> Result<Vec<u8>> {
        let mut data = vec![];
        std::io::Read::read_to_end(
            &mut self.platform.asset("sunset-wave-wallpaper.jpg")?,
            &mut data,
        )
        .context("read wallpaper")?;
        Ok(data)
    }

    /// Stages the default settings that the user does not have yet and returns their paths.
    fn stage_defaults(&self, desktop: DesktopEnv, base: &Path) -> Result<Vec<String>> {
        let files: Vec<_> = defaults::files(desktop)
            .iter()
            .map(|(path, text)| (format!("root/{path}"), *text))
            .collect();
        if files.is_empty() {
            return Ok(vec![]);
        }
        let base_arg = base.display().to_string();
        let mut args = vec!["pull", base_arg.as_str()];
        args.extend(files.iter().map(|(path, _)| path.as_str()));
        let live = self.quietly(&args)?;
        let mut push = vec![];
        for (path, text) in files
            .into_iter()
            .filter(|(path, _)| !live.lines().any(|l| l == path))
        {
            fsutil::write(&base.join(&path), text)?;
            push.push(path);
        }
        Ok(push)
    }

    /// Brings the staged profile together with what is on the desktop now and returns the files
    /// to copy.
    fn stage_xfce(&self, base: &Path, staging: &Path) -> Result<Vec<String>> {
        if xfce::needs_install(staging) {
            xfce::install(staging, WALLPAPER)?;
        }
        // The app cannot count on being allowed to read /root itself.
        let managed = [xfce::PANEL, xfce::GTK_CSS, xfce::WINDOW_RULE].map(|f| format!("root/{f}"));
        let base = base.display().to_string();
        let mut args = vec!["pull", base.as_str()];
        args.extend(managed.iter().map(String::as_str));
        let live = self.quietly(&args)?;
        let live: Vec<&str> = live.lines().collect();
        // The staging area may also be left over from an installation that was removed.
        let updated = xfce::refresh(staging)?
            .into_iter()
            .map(|f| format!("root/{f}"));
        // The panel exists since the first session, so it tells whose settings these are.
        if live.contains(&managed[0].as_str()) {
            let mut push = vec![managed[0].clone(), "root/.config/xfce4/panel".into()];
            push.extend(updated.filter(|f| live.contains(&f.as_str())));
            return Ok(push);
        }
        self.put(WALLPAPER, &self.wallpaper()?)?;
        Ok(vec!["root/.config".into()])
    }

    pub fn wait_ready(&self, desktop: DesktopEnv, cancel: &CancelToken, limit: Duration) -> bool {
        let secs = limit.as_secs().to_string();
        let spec = self
            .helper(&["wait-ready", desktop.id(), &secs])
            .timeout(limit + Duration::from_secs(5));
        process::run(&spec, cancel, &mut |_| {}).is_ok_and(|o| o.success())
    }

    /// Ends the desktop. Package operations are left to finish; an error tells that one of the
    /// user's own still runs.
    pub fn stop(&self) -> Result<()> {
        self.quietly(&["stop"])?;
        if let Some(Session::Own(session)) = self.lock().take() {
            session.stop();
        }
        Ok(())
    }

    pub fn spawn_in_session(&self, argv: &[&str]) {
        let spec = self.command(argv);
        std::thread::spawn(move || {
            if let Err(e) = process::capture(&spec) {
                log::warn!("{e}");
            }
        });
    }

    pub fn create_snapshot(&self) -> Result<()> {
        let list = self.paths.cache.join("snapshot-packages.txt");
        fsutil::write(&list, self.database().installed_names().join("\n"))?;
        let result = self.quietly(&["snapshot", &list.display().to_string()]);
        fsutil::remove_any(&list)?;
        result.map(drop)
    }

    pub fn restore_snapshot(&self, name: &str) -> Result<Vec<String>> {
        if !snapshot::list(&self.paths.snapshots())
            .iter()
            .any(|s| s.name == name)
        {
            return Err(Error::Invalid(format!("no such snapshot: {name}")));
        }
        let text = self.quietly(&["restore", name])?;
        Ok(text
            .lines()
            .filter(|l| security::is_safe_package_name(l))
            .map(str::to_owned)
            .collect())
    }

    pub fn put_home_back(&self, name: &str) -> Result<()> {
        self.quietly(&["put-home-back", name]).map(drop)
    }

    pub fn delete_kept_home(&self, name: &str) -> Result<()> {
        self.quietly(&["delete-home", name]).map(drop)
    }

    /// The base system was unpacked by DroidDesk 1.3.1, which gave it to the app instead of root.
    pub fn has_wrong_owners(&self) -> bool {
        rootfs::belongs_to(&self.paths.rootfs(), security::own_uid())
    }

    /// Corrects that, with the distribution's image as the model. Returns the number of files.
    pub fn repair_owners(&self, http: &Http, progress: &dyn Progress) -> Result<usize> {
        let distro = self
            .distro()
            .ok_or_else(|| Error::NotReady("the kind of this Linux system is not known".into()))?;
        let image = self.download(http, distro, &CancelToken::new(), progress)?;
        let count = self.quietly(&["repair-owners", &image.to_string_lossy()])?;
        let _ = fsutil::remove_any(&image);
        if self.has_wrong_owners() {
            return Err(Error::other("the owners were not changed"));
        }
        count
            .trim()
            .parse()
            .map_err(|_| Error::other(format!("unexpected answer: {count}")))
    }

    /// Lets root drop our Home role; without it only the user can, in Android's settings.
    pub fn release_home_role(&self) -> Result<()> {
        self.quietly(&[
            "release-home-role",
            &(security::own_uid() / 100_000).to_string(),
        ])
        .map(drop)
    }
}

struct ImageSource<'a> {
    folder: &'a str,
    name: (&'a str, &'a str),
    label: &'a str,
    /// Has to have signed the checksum list.
    key: Option<PublicKey>,
}

/// Downloads the newest image that the folder's checksum list names, continuing an earlier attempt.
fn fetch_image(
    http: &Http,
    source: &ImageSource,
    target: &Path,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<()> {
    let ImageSource {
        folder,
        name,
        label,
        key,
    } = source;
    progress.step(0.0, "Connecting to download server...");
    let list = http.text(&format!("{folder}/SHA256SUMS"), 1 << 20)?;
    if let Some(key) = key {
        key.check(
            list.as_bytes(),
            http.text(&format!("{folder}/SHA256SUMS.gpg"), 1 << 16)?
                .as_bytes(),
        )?;
    }
    let (file, sum) = security::newest_in_checksums(&list, name.0, name.1).ok_or_else(|| {
        Error::Network(format!(
            "no published checksum for {label}; not installing an unverified system"
        ))
    })?;
    for attempt in 0..2 {
        http.download(
            &format!("{folder}/{file}"),
            target,
            None,
            cancel,
            &mut |done, total| {
                let mb = |b: u64| b / (1 << 20);
                match total {
                    Some(total) if total > 0 => {
                        progress.step(
                            done as f32 / total as f32,
                            &format!("Downloading {label}: {} MB / {} MB", mb(done), mb(total)),
                        );
                    }
                    _ => progress.step(0.0, &format!("Downloading {label}: {} MB", mb(done))),
                }
            },
        )?;
        if security::sha256_file(target)? == sum {
            return Ok(());
        }
        // A resumed file may mix two releases of the image; try once from scratch.
        fsutil::remove_any(target)?;
        log::warn!("checksum mismatch on attempt {attempt}");
    }
    Err(Error::Network(
        "the downloaded system image is damaged".into(),
    ))
}

/// Failure of a nice-to-have step is logged; cancellation still stops everything.
fn optional(result: Result<()>) -> Result<()> {
    match result {
        Err(e) if !e.is_cancelled() => {
            log::warn!("optional step failed: {e}");
            Ok(())
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{reply, server};
    use droiddesk_core::NoProgress;

    const NAME: (&str, &str) = ("base-24.04", "-arm64.tar.gz");

    fn fetch(list: String, image: &'static [u8], target: &Path) -> Result<()> {
        fetch_signed(list, None, None, image, target)
    }

    fn fetch_signed(
        list: String,
        signature: Option<&'static [u8]>,
        key: Option<PublicKey>,
        image: &'static [u8],
        target: &Path,
    ) -> Result<()> {
        let url = server(move |path, range| match (path, range) {
            ("/f/SHA256SUMS", _) => reply("200 OK", list.as_bytes()),
            ("/f/SHA256SUMS.gpg", _) if signature.is_some() => reply("200 OK", signature.unwrap()),
            ("/f/base-24.04.5-arm64.tar.gz", None) => reply("200 OK", image),
            ("/f/base-24.04.5-arm64.tar.gz", Some(r)) => {
                let from: usize = r
                    .trim_start_matches("bytes=")
                    .trim_end_matches('-')
                    .parse()
                    .unwrap();
                reply("206 Partial Content", &image[from..])
            }
            _ => reply("404 Not Found", b""),
        });
        let source = ImageSource {
            folder: &format!("{url}/f"),
            name: NAME,
            label: "Test",
            key,
        };
        fetch_image(
            &Http::insecure_for_tests(),
            &source,
            target,
            &CancelToken::new(),
            &NoProgress,
        )
    }

    /// Somebody who controls the server can replace the image and its checksum, but cannot sign.
    #[test]
    fn an_image_needs_the_publishers_signature() {
        use crate::signature::tests::{key, LIST, SIGNED};
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("image");
        let list = String::from_utf8(LIST.into()).unwrap();
        let image = b"a complete image";
        fetch_signed(list.clone(), Some(SIGNED), Some(key()), image, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), image);
        std::fs::remove_file(&target).unwrap();
        let replaced = format!(
            "{} *base-24.04.5-arm64.tar.gz\n",
            security::sha256_hex(b"something bad   ")
        );
        let e = fetch_signed(
            replaced.clone(),
            Some(SIGNED),
            Some(key()),
            b"something bad   ",
            &target,
        )
        .unwrap_err();
        assert!(e.to_string().contains("signature does not match"), "{e}");
        assert!(
            fetch_signed(replaced, None, Some(key()), b"something bad   ", &target).is_err(),
            "left out is refused too"
        );
        assert!(!target.exists());
    }

    #[test]
    fn the_newest_image_is_fetched_and_verified() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("image");
        let image = b"a complete image";
        let list = |sum: &str| {
            format!(
                "{} *base-24.04.4-arm64.tar.gz\n{sum} *base-24.04.5-arm64.tar.gz\n",
                "0".repeat(64)
            )
        };
        let good = list(&security::sha256_hex(image));
        fetch(good.clone(), image, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), image);
        // Continues an interrupted download.
        std::fs::write(&target, &image[..6]).unwrap();
        fetch(good.clone(), image, &target).unwrap();
        // The interrupted download was an older release: starts again.
        std::fs::write(&target, b"older ").unwrap();
        fetch(good, image, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), image);
        // Never keeps something that is not what was published.
        assert!(fetch(list(&"1".repeat(64)), image, &target)
            .unwrap_err()
            .to_string()
            .contains("damaged"));
        assert!(!target.exists());
        assert!(fetch("".into(), image, &target)
            .unwrap_err()
            .to_string()
            .contains("no published checksum"));
    }
}
