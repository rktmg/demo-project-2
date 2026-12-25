// SPDX-License-Identifier: GPL-3.0-only
//! The Linux runtime: Ubuntu in the app's own folder, run by PRoot. The app is an ordinary app of
//! the phone; every file and every process here belongs to its user.
use crate::audio::{self, Audio};
use crate::http::Http;
use crate::image;
use crate::platform::Platform;
use crate::storage::device_space;
use droiddesk_core::text::format_bytes;
use droiddesk_core::{
    fsutil, AppPaths, DesktopEnv, Error, IoContext, Progress, Result, SubProgress,
};
use droiddesk_gpu::{self as gpu, Renderer};
use droiddesk_linux::aside::{self, State};
use droiddesk_linux::{
    defaults,
    desktop_entry::{self, DesktopEntry},
    env::Env,
    launchers, proot, rootfs, snapshot, xfce,
};
use droiddesk_package_manager::{percent, space::SpaceGuard, Apt, Database, Runner};
use droiddesk_process::{
    self as process, gentle, tree, CancelToken, CommandSpec, Output, Service, PACKAGES_LIMIT,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Needed by every desktop. Everything else that is only nice to have waits in the app store.
const CORE_PACKAGES: &[&str] = &[
    "ca-certificates",
    "curl",
    "dbus-x11",
    "xclip",
    "x11-utils",
    "x11-xserver-utils",
    "procps",
    "sudo",
    "nano",
    "desktop-file-utils",
    "pulseaudio",
    "libasound2-plugins",
];
/// The names of these may change between releases; each one is a bonus.
const LOOK_PACKAGES: &[&str] = &["elementary-xfce-icon-theme", "fonts-dejavu-core"];
/// A session rests if it needs next to no processor time for this long. Some never do, hence the
/// limit.
const SETTLE_STEP: Duration = Duration::from_secs(1);
const REST_TICKS: u64 = 2;
const SETTLE_LIMIT: Duration = Duration::from_secs(15);
/// Reading the package lists takes long on a slow phone.
const QUERY_LIMIT: Duration = Duration::from_secs(180);
const WALLPAPER: &str = "/usr/share/backgrounds/droiddesk/ubuntu-touch.jpg";
const XRESOURCES: &str =
    "Xft.dpi: 140\nXft.antialias: 1\nXft.hinting: 1\nXft.hintstyle: hintslight\nXft.rgba: rgb\nXcursor.size: 32\n";
/// Size of an X server that has not heard from the phone's display yet.
const FALLBACK_SCREEN: (u16, u16) = (1280, 1024);
/// Marks PRoot processes that change packages. Stopping the desktop leaves them alone.
const PACKAGES_MARK: &str = "DROIDDESK_PACKAGES";

/// Everything of a session runs below this one program, and ends with it. `$0` is the desktop.
const SESSION: &str = r#"mkdir -p "$XDG_RUNTIME_DIR" /tmp/.ICE-unix && chmod 700 "$XDG_RUNTIME_DIR"
rm -f /tmp/dbus-session
dbus-daemon --session --nofork --nopidfile --address="$DBUS_SESSION_BUS_ADDRESS" &
n=0; while [ ! -S /tmp/dbus-session ] && [ $n -lt 200 ]; do sleep 0.05; n=$((n+1)); done
if [ -x /usr/bin/pulseaudio ]; then
  pulseaudio -n -F /etc/droiddesk/pulse.pa --daemonize=no --exit-idle-time=-1 --use-pid-file=no --disable-shm=yes --realtime=no --high-priority=no --log-level=error &
fi
xrdb -merge /root/.Xresources
xsetroot -cursor_name left_ptr
xrandr --auto
(sleep 5; xrandr --auto) &
"$0"
# PRoot ends everything that is left together with this script. Programs may still be saving.
sleep 2
"#;

pub struct UbuntuRuntime {
    paths: AppPaths,
    platform: Arc<dyn Platform>,
    session: Mutex<Option<Session>>,
    audio: Mutex<Option<Audio>>,
}

enum Session {
    /// Started by this process.
    Own(Service),
    /// Process id of a session that an earlier process of the app started. Android may end the app
    /// and leave its programs running.
    Adopted(i32),
}

/// Package tools of Ubuntu, bound to one cancellable operation.
struct UbuntuRunner<'a> {
    runtime: &'a UbuntuRuntime,
    cancel: &'a CancelToken,
    progress: &'a dyn Progress,
}

impl UbuntuRunner<'_> {
    fn change(
        &self,
        argv: &[&str],
        steps: &dyn Progress,
        cancelled: &dyn Fn() -> bool,
        seen: &dyn Fn(&[u8]),
    ) -> Result<Output> {
        self.runtime.wait_for_packages(self.cancel, self.progress)?;
        self.progress.log(&format!("# {}\n", argv.join(" ")));
        let spec = self.runtime.package_command(argv).env(PACKAGES_MARK, "1");
        let reader = percent::Reader::new(steps);
        let mut output = gentle::run_package_tool(&spec, cancelled, &mut |d| {
            seen(d);
            self.progress.log(&reader.feed(d));
        })?;
        output.text = percent::strip(&output.text);
        Ok(output)
    }
}

impl Runner for UbuntuRunner<'_> {
    fn run(&self, argv: &[&str], steps: &dyn Progress) -> Result<Output> {
        self.cancel.check()?;
        let guard = SpaceGuard::new(device_space(&self.runtime.paths.files).ok().map(|s| s.0));
        let output = self.change(
            argv,
            steps,
            &|| self.cancel.is_cancelled() || guard.is_short(),
            &|d| guard.feed(d),
        )?;
        if guard.is_short() && !output.success() {
            Err(guard.error())
        } else {
            Ok(output)
        }
    }
    fn finish(&self, argv: &[&str], steps: &dyn Progress) -> Result<Output> {
        self.change(argv, steps, &|| false, &|_| {})
    }
    fn query(&self, argv: &[&str]) -> Result<Output> {
        let spec = self.runtime.package_command(argv).timeout(QUERY_LIMIT);
        process::run(&spec, self.cancel, &mut |_| {})
    }
    fn cancel_token(&self) -> &CancelToken {
        self.cancel
    }
    fn database(&self) -> Database {
        self.runtime.database()
    }
}

/// The steps of an installation, and where in it each one begins.
pub const STEPS: [(f32, &str); 7] = [
    (0.0, "Check the storage"),
    (0.01, "Download Ubuntu"),
    (0.15, "Unpack Ubuntu"),
    (0.23, "Prepare Ubuntu"),
    (0.45, "Install the desktop"),
    (0.86, "Icons and fonts"),
    (0.96, "Check the installation"),
];

/// Free storage that a desktop needs from nothing, with room for the download and for work.
pub fn storage_needed(desktop: DesktopEnv) -> u64 {
    match desktop {
        DesktopEnv::Xfce4 => 2 << 30,
        DesktopEnv::Lxqt => 2 << 30,
        DesktopEnv::Mate => 5 << 29,
        DesktopEnv::Kde => 7 << 29,
    }
}

impl UbuntuRuntime {
    pub fn new(platform: Arc<dyn Platform>) -> Self {
        Self {
            paths: platform.paths(),
            platform,
            session: Mutex::new(None),
            audio: Mutex::new(None),
        }
    }

    pub fn state(&self) -> Result<State> {
        aside::state(&self.paths.ubuntu(), rootfs::is_ready)
    }

    pub fn is_installed(&self) -> bool {
        rootfs::is_ready(&self.paths.ubuntu())
    }

    /// The desktop that starts. Only the marker written at the very end of the setup counts.
    pub fn installed_desktop(&self) -> Option<DesktopEnv> {
        if !self.is_installed() {
            return None;
        }
        let marker = std::fs::read_to_string(self.paths.desktop_marker()).ok()?;
        DesktopEnv::from_id(&marker)
    }

    /// "Ubuntu 24.04.4 LTS"
    pub fn release(&self) -> Option<String> {
        let file = self.paths.ubuntu().join("usr/lib/os-release");
        let text = std::fs::read_to_string(file).ok()?;
        text.lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME="))
            .map(|v| v.trim_matches('"').to_owned())
    }

    pub fn renderer(&self) -> Renderer {
        gpu::renderer(&self.platform.dev(), &self.paths.ubuntu())
    }

    pub fn database(&self) -> Database {
        let dir = self.paths.ubuntu().join("var/lib/dpkg");
        Database::read(&dir.join("status"), Some(dir.join("info")))
    }

    /// Whether the app brings a driver for the graphics chip of this phone.
    pub fn can_accelerate(&self) -> bool {
        gpu::has_adreno(&self.platform.dev()) && self.paths.turnip().is_file()
    }

    /// Puts Mesa's driver for Adreno into Ubuntu, or takes it away. It is tried at once, and kept
    /// only if it finds the chip.
    pub fn accelerate(
        &self,
        on: bool,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        let root = self.paths.ubuntu();
        let files = [gpu::DRIVER, gpu::LIBRARY].map(|f| root.join(f.trim_start_matches('/')));
        let remove = || files.iter().try_for_each(|f| fsutil::remove_any(f));
        if !on {
            return remove();
        }
        if !self.can_accelerate() {
            return Err(Error::NotReady(
                "There is no driver for the graphics chip of this phone".into(),
            ));
        }
        progress.step(0.1, "Installing graphics libraries...");
        self.with_apt(cancel, progress, |apt| apt.install(gpu::PACKAGES, progress))?;
        progress.step(0.9, "Trying the graphics driver...");
        let driver = std::fs::read(self.paths.turnip()).context("read the graphics driver")?;
        rootfs::put(&root, gpu::LIBRARY, driver, 0o644)?;
        rootfs::put(&root, gpu::DRIVER, gpu::description(), 0o644)?;
        let spec = self
            .command(&["vulkaninfo", "--summary"])
            .timeout(QUERY_LIMIT);
        let answer = process::capture(&spec);
        match answer {
            Ok(text) if gpu::finds_adreno(&text) => Ok(()),
            other => {
                remove()?;
                log::warn!("graphics driver: {other:?}");
                Err(Error::NotReady(
                    "The graphics driver does not work on this phone. Programs are drawn by the processor, as before.".into(),
                ))
            }
        }
    }

    fn environment(&self) -> Env {
        let mut env = match self.renderer() {
            Renderer::Llvmpipe => Env::new(),
            hardware => {
                let mut env = gpu::env(hardware);
                env.insert("LIBGL_ALWAYS_SOFTWARE".into(), "false".into());
                env
            }
        };
        if let Some(zone) = self.platform.time_zone() {
            env.insert("TZ".into(), zone);
        }
        env
    }

    /// A program inside Ubuntu, with the desktop's display and bus.
    pub fn command(&self, argv: &[&str]) -> CommandSpec {
        proot::command_in(&self.paths, "/root", &self.environment(), argv)
    }

    /// apt's helpers must not talk to the display or the bus while installing.
    fn package_command(&self, argv: &[&str]) -> CommandSpec {
        let mut all = vec![
            "/usr/bin/env",
            "-u",
            "DISPLAY",
            "-u",
            "DBUS_SESSION_BUS_ADDRESS",
        ];
        all.extend(argv);
        self.command(&all)
    }

    /// A line that the user typed into the terminal of the app.
    pub fn shell(&self, line: &str) -> CommandSpec {
        self.command(&["bash", "-c", line])
    }

    pub fn with_apt<T>(
        &self,
        cancel: &CancelToken,
        progress: &dyn Progress,
        f: impl FnOnce(&Apt) -> T,
    ) -> T {
        f(&Apt::new(&UbuntuRunner {
            runtime: self,
            cancel,
            progress,
        }))
    }

    // ── Packages of an earlier process of the app ──

    /// Package operations that go on although the app was ended. Those of this process are held
    /// apart by the lock of the engine.
    fn foreign_package_work(&self) -> Vec<i32> {
        let ours = tree::descendants(std::process::id() as i32);
        let marked = tree::marked(PACKAGES_MARK, "1");
        let all = proot::running(&self.paths);
        marked
            .into_iter()
            .filter(|p| all.contains(p) && !ours.contains(p))
            .collect()
    }

    pub fn packages_are_busy(&self) -> bool {
        !self.foreign_package_work().is_empty()
    }

    fn wait_for_packages(&self, cancel: &CancelToken, progress: &dyn Progress) -> Result<()> {
        let mut told = false;
        while self.packages_are_busy() {
            cancel.check()?;
            if !std::mem::replace(&mut told, true) {
                progress.log("Waiting for the previous package operation...\n");
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(())
    }

    // ── Installation ──

    /// Installs Ubuntu with `desktop`, or adds `desktop` to it and makes it the one that starts.
    /// Steps that are done already are skipped, so it can be repeated after any interruption.
    pub fn install(
        &self,
        http: &Http,
        desktop: DesktopEnv,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        let part = |start, span| SubProgress {
            parent: progress,
            start,
            span,
        };
        progress.step(0.0, "Checking storage...");
        let state = self.state()?;
        if state == State::Unusable {
            return Err(Error::NotReady(
                "There is a Linux system that cannot be used. Nothing was changed.".into(),
            ));
        }
        proot::prepare(&self.paths)?;
        if state == State::Absent {
            let free = device_space(&self.paths.files)?.0;
            let needed = storage_needed(desktop);
            if free < needed {
                return Err(Error::StorageFull(format!(
                    "{} with Ubuntu needs about {} of free storage, and {} are free. Free some space and try again.",
                    desktop.label(),
                    format_bytes(needed),
                    format_bytes(free)
                )));
            }
            let archive = self.paths.downloads().join("ubuntu-base.tar.gz");
            image::download(http, &archive, cancel, &part(0.01, 0.14))?;
            cancel.check()?;
            rootfs::extract(&archive, &self.paths.ubuntu(), &part(0.15, 0.08))?;
            fsutil::remove_any(&archive)?;
        }
        progress.step(0.23, "Configuring Ubuntu...");
        rootfs::configure(&self.paths, &self.platform.dns_servers())?;
        proot::check(&self.paths)?;
        cancel.check()?;
        self.with_apt(cancel, progress, |apt| {
            if self.database().has_unfinished() {
                progress.step(0.24, "Completing interrupted packages...");
                if let Err(e) = apt.repair() {
                    log::warn!("{e}");
                }
                cancel.check()?;
            }
            progress.step(0.25, "Reading the package lists...");
            // The lists of one repository may be missing; the first installation shows whether
            // that matters.
            let refreshed = apt.update();
            progress.step(0.30, "Installing basic programs...");
            apt.install(CORE_PACKAGES, &part(0.30, 0.15))
                .map_err(|e| refreshed.err().filter(|_| !e.is_cancelled()).unwrap_or(e))?;
            progress.step(0.45, &format!("Installing {}...", desktop.label()));
            apt.install(desktop.packages(), &part(0.45, 0.41))?;
            progress.step(0.86, "Installing icons and fonts...");
            for package in desktop.optional_packages().iter().chain(LOOK_PACKAGES) {
                if apt.is_available(package) {
                    optional(apt.install(&[package], &part(0.86, 0.02)))?;
                }
            }
            if desktop == DesktopEnv::Mate {
                self.put_wallpaper()?;
                rootfs::put(
                    &self.paths.ubuntu(),
                    &format!("usr/{}", defaults::MATE_SCHEMA),
                    defaults::mate_schema(WALLPAPER),
                    0o644,
                )?;
                let compile =
                    self.command(&["glib-compile-schemas", "/usr/share/glib-2.0/schemas"]);
                optional(process::capture(&compile.timeout(QUERY_LIMIT)).map(drop))?;
            }
            progress.step(0.94, "Cleaning up...");
            optional(apt.clean())
        })?;
        progress.step(0.96, "Checking the installation...");
        self.verify(desktop)?;
        rootfs::put(
            &self.paths.ubuntu(),
            "etc/droiddesk-desktop",
            desktop.id(),
            0o644,
        )?;
        progress.step(1.0, "Installation complete");
        Ok(())
    }

    /// The installation counts only if the desktop's program is there and answers, and every
    /// package is complete.
    fn verify(&self, desktop: DesktopEnv) -> Result<()> {
        let program = desktop.session_program();
        let root = self.paths.ubuntu();
        if !root.join("usr/bin").join(program).exists() {
            return Err(Error::NotReady(format!(
                "Ubuntu has no {} for this display. Choose another desktop.",
                desktop.label()
            )));
        }
        let db = self.database();
        if db.has_unfinished() {
            return Err(Error::Incomplete(db.unfinished().join(", ")));
        }
        let spec = self.command(&["sh", "-c", "command -v \"$0\" dbus-daemon xrandr", program]);
        process::capture(&spec.timeout(QUERY_LIMIT)).map(drop)
    }

    fn put_wallpaper(&self) -> Result<()> {
        let mut data = vec![];
        std::io::Read::read_to_end(
            &mut self.platform.asset("sunset-wave-wallpaper.jpg")?,
            &mut data,
        )
        .context("read wallpaper")?;
        rootfs::put(&self.paths.ubuntu(), WALLPAPER, data, 0o644)
    }

    /// Adds a vendor's apt repository with its signing key.
    fn add_repository(&self, http: &Http, id: &str, key_url: &str, source: &str) -> Result<()> {
        let key = http
            .bytes(key_url, 1 << 20)?
            .ok_or_else(|| Error::Network("the repository key was not found".into()))?;
        if !key.starts_with(b"-----BEGIN PGP PUBLIC KEY BLOCK-----") {
            return Err(Error::Network("unexpected repository key format".into()));
        }
        let root = self.paths.ubuntu();
        let key_file = format!("etc/apt/keyrings/{id}.asc");
        rootfs::put(&root, &key_file, key, 0o644)?;
        let line = source
            .replace("@KEY@", &format!("/{key_file}"))
            .replace("@ARCH@", image::ARCH);
        rootfs::put(
            &root,
            &format!("etc/apt/sources.list.d/{id}.list"),
            line,
            0o644,
        )
    }

    pub fn install_package(
        &self,
        http: &Http,
        name: &str,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        progress.step(0.08, "Preparing...");
        self.with_apt(cancel, progress, |apt| {
            if self.database().has_unfinished() {
                progress.step(0.08, "Completing interrupted packages...");
                if let Err(e) = apt.repair() {
                    log::warn!("{e}");
                }
            }
            cancel.check()?;
            // Ubuntu's own firefox package only installs a snap, which cannot run here.
            let added = match name {
                "firefox" => {
                    let pin = "Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n";
                    rootfs::put(&self.paths.ubuntu(), "etc/apt/preferences.d/mozilla", pin, 0o644)?;
                    self.add_repository(http, "packages.mozilla.org", "https://packages.mozilla.org/apt/repo-signing-key.gpg", "deb [signed-by=@KEY@] https://packages.mozilla.org/apt mozilla main\n")?;
                    true
                }
                "code" => {
                    self.add_repository(http, "vscode", "https://packages.microsoft.com/keys/microsoft.asc", "deb [arch=@ARCH@ signed-by=@KEY@] https://packages.microsoft.com/repos/code stable main\n")?;
                    true
                }
                _ => false,
            };
            if added {
                progress.step(0.2, "Reading the package lists...");
                apt.update()?;
            }
            let rest = SubProgress { parent: progress, start: 0.3, span: 0.65 };
            match name {
                "nodejs" => apt.install(&["nodejs", "npm"], &rest),
                "python3" => apt.install(&["python3", "python3-pip", "python3-venv"], &rest),
                "cargo" => apt.install(&["cargo", "rustc"], &rest),
                _ => apt.install(&[name], &rest),
            }
        })
    }

    /// Ubuntu has only the user root here, and some programs refuse to start for it. Replaces menu
    /// entries of Chromium-based programs and removes VLC's check. Safe to repeat; needed again
    /// after updates.
    pub fn allow_root_apps(&self) -> Result<()> {
        const OVERRIDES: &str = "usr/local/share/applications";
        let root = self.paths.ubuntu();
        for file in desktop_entry::list(&root.join("usr/share/applications")) {
            let Some(id) = file.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let entry = DesktopEntry::read(&file).and_then(|e| launchers::root_override(id, &e));
            if let Some(entry) = entry {
                rootfs::put(
                    &root,
                    &format!("{OVERRIDES}/{id}.desktop"),
                    entry.render(),
                    0o644,
                )?;
            }
        }
        const CHECK: &[u8] = b"geteuid";
        let mut vlc = std::fs::read(root.join("usr/bin/vlc")).unwrap_or_default();
        let places: Vec<usize> = vlc
            .windows(CHECK.len())
            .enumerate()
            .filter(|(_, w)| *w == CHECK)
            .map(|(i, _)| i)
            .collect();
        if !places.is_empty() {
            // The parent's process id is never 0, unlike root's user id.
            for i in places {
                vlc[i..i + CHECK.len()].copy_from_slice(b"getppid");
            }
            rootfs::put(&root, "usr/bin/vlc", vlc, 0o755)?;
        }
        Ok(())
    }

    // ── Session ──

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Also finds a session that outlived the app.
    pub fn is_running(&self) -> bool {
        let mut session = self.lock();
        match session.as_ref() {
            Some(Session::Own(service)) => return service.is_running(),
            Some(Session::Adopted(pid)) => {
                return !proot::running_in(&self.paths, *pid).is_empty();
            }
            None => {}
        }
        let file = self.paths.session_pid_file();
        let pid = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| t.trim().parse().ok());
        let Some(pid) = pid.filter(|p| !proot::running_in(&self.paths, *p).is_empty()) else {
            return false;
        };
        // Every window is gone if the display is, and what is left is of no use.
        let display = droiddesk_x11::display_socket(&self.paths);
        if droiddesk_x11::screen_size(&display, Duration::from_secs(5)).is_err() {
            return false;
        }
        *session = Some(Session::Adopted(pid));
        true
    }

    fn session_programs(&self) -> Vec<i32> {
        let pid = match self.lock().as_ref() {
            Some(Session::Own(service)) => service.pid(),
            Some(Session::Adopted(pid)) => *pid,
            None => return vec![],
        };
        proot::running_in(&self.paths, pid)
    }

    pub fn start(&self, dock: &[String], microphone: bool, progress: &dyn Progress) -> Result<()> {
        if self.is_running() {
            return Ok(());
        }
        let Some(desktop) = self.installed_desktop() else {
            return Err(Error::NotReady("Install Ubuntu first".into()));
        };
        // What a session left behind that Android cut off, or that lost its display.
        self.stop()?;
        rootfs::configure(&self.paths, &self.platform.dns_servers())?;
        if proot::running(&self.paths).is_empty() {
            self.clear_temporary_files();
        }
        if let Err(e) = self.sync_home(desktop, dock) {
            log::warn!("desktop profile: {e}");
        }
        if let Err(e) = self.allow_root_apps() {
            log::warn!("root apps: {e}");
        }
        fsutil::write(&self.paths.home().join(".Xresources"), XRESOURCES)?;
        // Panels read the size of the display when they start.
        let display = droiddesk_x11::display_socket(&self.paths);
        process::wait_until(
            Duration::from_secs(5),
            Duration::from_millis(100),
            &CancelToken::new(),
            || {
                droiddesk_x11::screen_size(&display, Duration::from_secs(1))
                    .is_ok_and(|s| s != FALLBACK_SCREEN)
            },
        );
        progress.step(0.6, "Starting desktop services...");
        rootfs::put(
            &self.paths.ubuntu(),
            "etc/droiddesk/pulse.pa",
            audio::configuration(microphone),
            0o644,
        )?;
        self.attach_audio(microphone);
        let mut env = self.environment();
        env.insert("XDG_CURRENT_DESKTOP".into(), desktop.xdg_name().into());
        let argv = ["sh", "-c", SESSION, desktop.session_program()];
        let service = Service::start(
            "desktop",
            &proot::command_in(&self.paths, "/root", &env, &argv),
        )?;
        fsutil::write(&self.paths.session_pid_file(), service.pid().to_string())?;
        *self.lock() = Some(Session::Own(service));
        Ok(())
    }

    /// Sound is nice to have: without it the desktop starts nevertheless.
    pub fn attach_audio(&self, microphone: bool) {
        let started = Audio::start(self.platform.clone(), microphone)
            .inspect_err(|e| log::warn!("sound: {e}"));
        *self.audio.lock().unwrap_or_else(PoisonError::into_inner) = started.ok();
    }

    /// Like a restart of a computer: sockets and locks of the last session would confuse the next.
    fn clear_temporary_files(&self) {
        for dir in [self.paths.ubuntu_tmp(), self.paths.ubuntu().join("run")] {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if entry.file_name() != "shm" {
                    if let Err(e) = fsutil::remove_any(&entry.path()) {
                        log::warn!("{e}");
                    }
                }
            }
        }
    }

    /// Brings DroidDesk's profile and launchers into the home folder. Whatever the user changed on
    /// the desktop since the first start is kept.
    pub fn sync_home(&self, desktop: DesktopEnv, dock: &[String]) -> Result<()> {
        let home = self.paths.home();
        for dir in ["Downloads", "Documents", "Pictures"] {
            let dir = home.join(dir);
            if !fsutil::lexists(&dir) {
                std::fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
            }
        }
        if desktop == DesktopEnv::Xfce4 {
            if xfce::needs_install(&home) {
                self.put_wallpaper()?;
                xfce::install(&home, WALLPAPER)?;
            }
            xfce::refresh(&home)?;
        }
        for (path, text) in defaults::files(desktop) {
            if !home.join(path).exists() {
                fsutil::write(&home.join(path), text)?;
            }
        }
        let session = launchers::SessionHome {
            host: &home,
            inside: "/root",
            launcher: rootfs::LAUNCH_CLIENT,
            desktop,
        };
        launchers::sync(&session, &self.platform.android_apps(), dock, |p| {
            self.platform.app_icon_png(p)
        })
    }

    /// Waits until the parts of the desktop that people touch first have started and the session has
    /// come to rest. A panel that still builds itself loses what is tapped.
    pub fn wait_ready(&self, cancel: &CancelToken, limit: Duration) -> bool {
        let names = self
            .installed_desktop()
            .unwrap_or_default()
            .ready_processes();
        let started = process::wait_until(limit, Duration::from_millis(150), cancel, || {
            tree::all_among(&self.session_programs(), names) || !self.is_running()
        });
        let mut before = None;
        process::wait_until(SETTLE_LIMIT, SETTLE_STEP, cancel, || {
            let now = tree::cpu_ticks(&self.session_programs());
            let last = before.replace(now);
            last.is_some_and(|l| now.saturating_sub(l) <= REST_TICKS) || !self.is_running()
        });
        started && self.is_running()
    }

    /// Ends the desktop and every program that was started for it. Package operations of the app
    /// go on, and one that the user started in a window finishes first; if it does not, that is an
    /// error and nothing was ended by force.
    pub fn stop(&self) -> Result<()> {
        let running = || {
            let packages = tree::with_traced(&tree::marked(PACKAGES_MARK, "1"));
            let mut all = proot::running(&self.paths);
            all.retain(|p| !packages.contains(p));
            all
        };
        gentle::finish_package_work(&running, PACKAGES_LIMIT)?;
        // The programs first, so that they can save. Not the script, with which PRoot ends.
        let own = tree::marked(proot::MARK, &self.paths.ubuntu().display().to_string());
        let programs: Vec<i32> = running()
            .into_iter()
            .filter(|p| !own.contains(p) && !tree::parent(*p).is_some_and(|q| own.contains(&q)))
            .collect();
        tree::terminate(&programs, Duration::from_secs(2));
        // A session that is still starting has new children while it dies.
        for _ in 0..50 {
            let left = running();
            if left.is_empty() {
                break;
            }
            tree::terminate(&left, Duration::from_millis(200));
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Some(Session::Own(service)) = self.lock().take() {
            service.stop();
        }
        *self.audio.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let _ = std::fs::remove_file(self.paths.session_pid_file());
        Ok(())
    }

    /// Runs a command for the live session without waiting for it.
    pub fn spawn_in_session(&self, argv: &[&str]) {
        let spec = self.command(argv);
        std::thread::spawn(move || {
            if let Err(e) = process::capture(&spec) {
                log::warn!("{e}");
            }
        });
    }

    pub fn create_snapshot(&self) -> Result<()> {
        let packages = self.database().installed_names();
        snapshot::create(&self.paths.snapshots(), &self.paths.home(), &packages).map(drop)
    }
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
