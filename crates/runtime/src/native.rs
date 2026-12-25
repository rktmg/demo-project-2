// SPDX-License-Identifier: GPL-3.0-only
//! The rootless runtime: a Termux userspace relocated into the app's private directory.
use crate::platform::Platform;
use crate::storage::device_space;
use droiddesk_core::{
    fsutil, AppPaths, DesktopEnv, Error, IoContext, Progress, Result, SubProgress,
};
use droiddesk_gpu as gpu;
use droiddesk_linux::aside::State;
use droiddesk_linux::{bootstrap, debian, defaults, env, launchers, menu_bridge, relocate, xfce};
use droiddesk_package_manager::{space::SpaceGuard, Apt, Database, Runner};
use droiddesk_process::{
    self as process, gentle, tree, CancelToken, CommandSpec, Env, Output, Service, PACKAGES_LIMIT,
};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const REPOSITORIES: [&str; 2] = ["x11-repo", "tur-repo"];
const DISPLAY_PACKAGES: &[&str] = &["xorg-xrandr", "pulseaudio", "xclip"];
/// Read by Qt and by MATE; Xfce has its own setting.
const XRESOURCES: &str = "Xft.dpi: 140\nXcursor.size: 32\n";
const TOOL_PACKAGES: &[&str] = &["git", "wget", "curl", "openssh", "htop", "python", "clang"];
const FREEDRENO: &str = "mesa-vulkan-icd-freedreno";
/// Reading the package lists takes long on a slow phone.
const QUERY_LIMIT: Duration = Duration::from_secs(180);
const WALLPAPER: &str = ".local/share/backgrounds/droiddesk-ubuntu-touch.jpg";

pub struct NativeRuntime {
    paths: AppPaths,
    platform: Arc<dyn Platform>,
    session: Mutex<Option<Session>>,
}

struct Session {
    environment: DesktopEnv,
    desktop: Service,
    bus: Service,
}

/// Package tools of the prefix, bound to one cancellable operation.
struct PrefixRunner<'a> {
    runtime: &'a NativeRuntime,
    cancel: &'a CancelToken,
    progress: &'a dyn Progress,
}

impl PrefixRunner<'_> {
    fn change(
        &self,
        argv: &[&str],
        cancelled: &dyn Fn() -> bool,
        seen: &dyn Fn(&[u8]),
    ) -> Result<Output> {
        self.progress.log(&format!("$ {}\n", argv.join(" ")));
        gentle::run_package_tool(&self.runtime.command(argv), cancelled, &mut |d| {
            seen(d);
            self.progress.log(&String::from_utf8_lossy(d));
        })
    }
}

impl Runner for PrefixRunner<'_> {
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
        process::run(
            &self.runtime.command(argv).timeout(QUERY_LIMIT),
            self.cancel,
            &mut |_| {},
        )
    }
    fn after_unpack(&self) {
        relocate::relocate_prefix(&self.runtime.paths);
    }
    fn cancel_token(&self) -> &CancelToken {
        self.cancel
    }
    fn database(&self) -> Database {
        self.runtime.database()
    }
}

impl NativeRuntime {
    pub fn new(platform: Arc<dyn Platform>) -> Self {
        Self {
            paths: platform.paths(),
            platform,
            session: Mutex::new(None),
        }
    }

    pub fn is_bootstrapped(&self) -> bool {
        bootstrap::is_installed(&self.paths)
    }

    /// Only the marker written at the very end of the setup counts; single binaries may exist
    /// after an interrupted installation. Every release has written the desktop's name into it.
    pub fn installed_desktop(&self) -> Option<DesktopEnv> {
        if !self.is_bootstrapped() {
            return None;
        }
        let marker = std::fs::read_to_string(self.paths.native_desktop_marker()).ok()?;
        Some(DesktopEnv::from_id(&marker).unwrap_or_default())
    }

    pub fn renderer(&self) -> gpu::Renderer {
        gpu::renderer(&self.platform.dev(), &self.paths.prefix())
    }

    pub fn env(&self) -> Env {
        env::native(&self.paths, self.renderer())
    }

    pub fn database(&self) -> Database {
        let dir = self.paths.prefix().join("var/lib/dpkg");
        Database::read(&dir.join("status"), Some(dir.join("info")))
    }

    /// A program of the prefix with its environment.
    pub fn command(&self, argv: &[&str]) -> CommandSpec {
        let (program, args) = argv
            .split_first()
            .map_or(("true", &[][..]), |(p, a)| (*p, a));
        CommandSpec::new(self.paths.bin().join(program))
            .args(args.iter().copied())
            .envs(&self.env())
            .env("DEBIAN_FRONTEND", "noninteractive")
            .cwd(self.paths.prefix())
    }

    /// Runs `f` with a package manager bound to this operation.
    pub fn with_apt<T>(
        &self,
        cancel: &CancelToken,
        progress: &dyn Progress,
        f: impl FnOnce(&Apt) -> T,
    ) -> T {
        f(&Apt::new(&PrefixRunner {
            runtime: self,
            cancel,
            progress,
        }))
    }

    pub fn state(&self) -> Result<State> {
        bootstrap::state(&self.paths)
    }

    pub fn ensure_bootstrap(&self, progress: &dyn Progress) -> Result<()> {
        bootstrap::ensure(
            &self.paths,
            || self.platform.asset("bootstrap-aarch64.zip"),
            progress,
        )
    }

    // ── Installation ──

    /// Installs the system with `desktop`, or adds `desktop` to it and makes it the one that starts.
    pub fn install(
        &self,
        desktop: DesktopEnv,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        self.ensure_bootstrap(&SubProgress {
            parent: progress,
            start: 0.0,
            span: 0.08,
        })?;
        if self.installed_desktop() == Some(desktop) {
            progress.step(1.0, "Desktop is already installed");
            return Ok(());
        }
        cancel.check()?;
        progress.step(0.1, "Relocating the Linux userspace...");
        bootstrap::relocate_all(&self.paths)?;
        self.with_apt(cancel, progress, |apt| {
            progress.step(0.12, "Configuring X11 and TUR repositories...");
            self.install_repositories(apt, cancel, progress)?;
            progress.step(0.30, "Installing X11 and audio packages...");
            apt.install(
                DISPLAY_PACKAGES,
                &SubProgress {
                    parent: progress,
                    start: 0.30,
                    span: 0.10,
                },
            )?;
            progress.step(0.40, &format!("Installing {}...", desktop.label()));
            apt.install(
                desktop.termux_packages(),
                &SubProgress {
                    parent: progress,
                    start: 0.40,
                    span: 0.30,
                },
            )?;
            progress.step(0.70, "Configuring graphics for this device...");
            self.ensure_graphics(apt, progress)?;
            progress.step(0.84, "Installing Desktop Essentials tools...");
            apt.install(
                TOOL_PACKAGES,
                &SubProgress {
                    parent: progress,
                    start: 0.84,
                    span: 0.12,
                },
            )
        })?;
        progress.step(0.96, "Finalizing native Linux environment...");
        relocate::patch_xfce(&self.paths)?;
        if desktop == DesktopEnv::Mate {
            let (schema, wallpaper) = (
                self.paths.prefix().join(defaults::MATE_SCHEMA),
                self.write_wallpaper()?,
            );
            fsutil::write(&schema, defaults::mate_schema(&wallpaper))?;
            let compile = self.command(&[
                "glib-compile-schemas",
                &schema.with_file_name("").display().to_string(),
            ]);
            if let Err(e) = process::capture(&compile.timeout(QUERY_LIMIT)) {
                log::warn!("MATE defaults: {e}");
            }
        }
        fsutil::write_atomic(&self.paths.native_desktop_marker(), desktop.id().as_bytes())?;
        progress.step(1.0, "Native Linux setup complete");
        Ok(())
    }

    /// The repository packages run `apt update` when configured, which Android's seccomp
    /// filter kills. They are unpacked, their script is neutralised, then configured.
    fn install_repositories(
        &self,
        apt: &Apt,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        let runner = PrefixRunner {
            runtime: self,
            cancel,
            progress,
        };
        if let Err(e) = apt.repair() {
            log::warn!("{e}");
        }
        let missing: Vec<&str> = REPOSITORIES
            .into_iter()
            .filter(|p| !apt.is_installed(p))
            .collect();
        if !missing.is_empty() {
            apt.update()?;
            let dir = self.paths.tmp().join("repositories");
            fsutil::remove_any(&dir)?;
            std::fs::create_dir_all(&dir).context("create download directory")?;
            let download = self
                .command(&["apt-get", "download"])
                .args(missing.iter().copied())
                .cwd(&dir);
            process::run(&download, cancel, &mut |d| {
                progress.log(&String::from_utf8_lossy(d))
            })?
            .check("apt-get download")?;
            let debs = files_with_extension(&dir, "deb");
            let mut unpack = vec!["dpkg", "--unpack"];
            unpack.extend(debs.iter().map(String::as_str));
            runner.run(&unpack)?.check("dpkg --unpack")?;
            for package in &missing {
                let script = self
                    .paths
                    .prefix()
                    .join(format!("var/lib/dpkg/info/{package}.postinst"));
                fsutil::write(&script, "#!/system/bin/sh\nexit 0\n")?;
                fsutil::set_mode(&script, 0o755)?;
            }
            let mut configure = vec!["dpkg", "--configure"];
            configure.extend(&missing);
            runner.run(&configure)?.check("dpkg --configure")?;
            fsutil::remove_any(&dir)?;
        }
        progress.step(0.24, "Updating native package database...");
        // `pkg` additionally picks a reachable mirror.
        runner
            .run(&["pkg", "update", "-y"])?
            .check("pkg update")
            .map(drop)
    }

    /// Mesa everywhere, plus Turnip on Adreno. Also repairs installations in which a newer
    /// Mesa was paired with an older C++ runtime.
    fn ensure_graphics(&self, apt: &Apt, progress: &dyn Progress) -> Result<()> {
        apt.install(
            &["mesa"],
            &SubProgress {
                parent: progress,
                start: 0.70,
                span: 0.04,
            },
        )?;
        if gpu::needs_newer_libcxx(&self.paths.prefix()) {
            progress.step(0.74, "Updating the C++ runtime for graphics...");
            if let Err(e) = apt.upgrade(&["libc++"]) {
                log::error!("libc++ is too old for Mesa and could not be updated: {e}");
            }
        }
        if gpu::has_adreno(&self.platform.dev()) {
            progress.step(0.78, "Installing Adreno Turnip acceleration...");
            apt.install(
                &[FREEDRENO],
                &SubProgress {
                    parent: progress,
                    start: 0.78,
                    span: 0.06,
                },
            )?;
        }
        log::info!("graphics: {}", self.renderer().label());
        Ok(())
    }

    /// Installs one app-store package, including the ones that need special steps.
    pub fn install_package(
        &self,
        name: &str,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        self.with_apt(cancel, progress, |apt| {
            progress.step(0.08, "Repairing interrupted package operations...");
            if let Err(e) = apt.repair() {
                log::warn!("{e}");
            }
            cancel.check()?;
            let rest = SubProgress {
                parent: progress,
                start: 0.2,
                span: 0.7,
            };
            match name {
                "nodejs" | "npm" | "code-oss" => {
                    rest.step(0.0, "Preparing relocated Node.js dependency...");
                    self.install_nodejs(apt, cancel, progress)?;
                    apt.install(&["npm"], &rest)?;
                    if name == "code-oss" {
                        apt.install(&["code-oss"], &rest)
                    } else {
                        Ok(())
                    }
                }
                "debian" => self.install_debian(apt, cancel, &rest),
                _ => apt.install(&[name], &rest),
            }
        })?;
        self.refresh_menus();
        Ok(())
    }

    /// Node's preinst runs before dpkg exposes the script, so the shebang is fixed inside the
    /// package before it is installed.
    fn install_nodejs(
        &self,
        apt: &Apt,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        if apt.is_installed("nodejs") {
            return Ok(());
        }
        apt.install(&["c-ares"], progress)?;
        let runner = PrefixRunner {
            runtime: self,
            cancel,
            progress,
        };
        let dir = self.paths.tmp().join("nodejs-relocated-deb");
        fsutil::remove_any(&dir)?;
        std::fs::create_dir_all(&dir).context("create work directory")?;
        process::run(
            &self.command(&["apt-get", "download", "nodejs"]).cwd(&dir),
            cancel,
            &mut |d| {
                progress.log(&String::from_utf8_lossy(d));
            },
        )?
        .check("apt-get download")?;
        let deb = files_with_extension(&dir, "deb")
            .pop()
            .ok_or_else(|| Error::other("the Node.js package was not downloaded"))?;
        let unpacked = dir.join("unpacked");
        let unpacked_arg = unpacked.display().to_string();
        runner
            .run(&["dpkg-deb", "-R", &deb, &unpacked_arg])?
            .check("dpkg-deb")?;
        for script in std::fs::read_dir(unpacked.join("DEBIAN"))
            .context("list control files")?
            .flatten()
        {
            let data = std::fs::read(script.path()).context("read control file")?;
            if let Some(next) = relocate::relocate_text(&data, &self.paths) {
                fsutil::replace_contents(&script.path(), &next)?;
            }
        }
        let rebuilt = dir.join("nodejs-relocated.deb").display().to_string();
        runner
            .run(&["dpkg-deb", "-b", &unpacked_arg, &rebuilt])?
            .check("dpkg-deb")?;
        runner
            .run(&["dpkg", "--unpack", &rebuilt])?
            .check("dpkg --unpack")?;
        runner.after_unpack();
        runner
            .run(&["dpkg", "--configure", "nodejs"])?
            .check("dpkg --configure")?;
        fsutil::remove_any(&dir)
    }

    fn install_debian(
        &self,
        apt: &Apt,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        progress.step(0.1, "Installing lightweight PRoot runtime...");
        apt.install(&["proot", "proot-distro"], progress)?;
        debian::relocate_proot(&self.paths)?;
        let runner = PrefixRunner {
            runtime: self,
            cancel,
            progress,
        };
        runner.query(&["proot", "--version"])?.check("proot")?;
        if debian::rootfs(&self.paths).is_none() {
            progress.step(0.35, "Downloading minimal Debian base system...");
            debian::unpack(&self.paths, || {
                runner
                    .run(&["proot-distro", "install", "debian"])?
                    .check("proot-distro")
                    .map(drop)
            })?;
        }
        debian::clear_download_cache(&self.paths)?;
        progress.step(1.0, "Minimal Debian compatibility is ready");
        Ok(())
    }

    pub fn refresh_menus(&self) {
        let dir = self
            .paths
            .prefix()
            .join("share/applications")
            .display()
            .to_string();
        let _ = process::capture(
            &self
                .command(&["update-desktop-database", &dir])
                .timeout(Duration::from_secs(20)),
        );
        self.sync_debian_menu();
    }

    fn sync_debian_menu(&self) {
        let Some(root) = debian::rootfs(&self.paths) else {
            return;
        };
        let runner = self.paths.bin().join("debian-apps").display().to_string();
        match menu_bridge::sync(&root, &self.paths.home(), |id| {
            format!("{runner} --run {id}")
        }) {
            Ok(r) => log::info!("Debian menu: {} synced, {} removed", r.synced, r.removed),
            Err(e) => log::warn!("Debian menu: {e}"),
        }
    }

    // ── Session ──

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_running(&self) -> bool {
        self.lock().as_ref().is_some_and(|s| s.desktop.is_running())
    }

    /// Brings an installation written by an older release up to date. Needs the network only
    /// when something is actually missing; optional helpers never block the start.
    fn repair(
        &self,
        desktop: DesktopEnv,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        self.ensure_bootstrap(&droiddesk_core::NoProgress)?;
        bootstrap::relocate_all(&self.paths)?;
        relocate::patch_xfce(&self.paths)?;
        self.with_apt(cancel, progress, |apt| {
            if self.database().has_unfinished() {
                progress.step(0.2, "Finishing an interrupted package installation...");
                relocate::relocate_scripts(&self.paths, None);
                if let Err(e) = apt.repair() {
                    // The desktop may work nevertheless, and the store offers the repair.
                    log::warn!("{e}");
                }
            }
            self.ensure_graphics(apt, progress)?;
            for optional in ["xclip", "devilspie2"] {
                if desktop == DesktopEnv::Xfce4 && xfce::needs_install(&self.paths.home()) {
                    if let Err(e) = apt.install(&[optional], progress) {
                        log::warn!("optional helper {optional}: {e}");
                    }
                }
            }
            cancel.check()
        })
    }

    pub fn start(
        &self,
        dock: &[String],
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<()> {
        if self.is_running() {
            return Ok(());
        }
        let Some(desktop) = self.installed_desktop() else {
            return Err(Error::NotReady("Complete the desktop setup first".into()));
        };
        self.kill_leftovers()?;
        self.repair(desktop, cancel, progress)?;
        let (home, tmp) = (self.paths.home(), self.paths.tmp());
        if desktop == DesktopEnv::Xfce4 && xfce::needs_install(&home) {
            xfce::install(&home, &self.write_wallpaper()?)?;
        }
        xfce::refresh(&home)?;
        for (path, text) in defaults::files(desktop) {
            if !home.join(path).exists() {
                fsutil::write(&home.join(path), text)?;
            }
        }
        self.sync_launchers(desktop, dock)?;
        self.sync_debian_menu();
        for entry in std::fs::read_dir(&tmp).into_iter().flatten().flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(".xfsm-ICE-")
            {
                let _ = fsutil::remove_any(&entry.path());
            }
        }
        cancel.check()?;
        progress.step(0.6, "Starting desktop services...");
        let bus = self.start_bus()?;
        self.start_audio();
        if desktop != DesktopEnv::Xfce4 {
            let resources = tmp.join("droiddesk.Xresources");
            fsutil::write(&resources, XRESOURCES)?;
            let merge = self
                .command(&["xrdb", "-merge", &resources.display().to_string()])
                .timeout(Duration::from_secs(5));
            if let Err(e) = process::capture(&merge) {
                log::warn!("text size: {e}");
            }
        }
        let mut session = self
            .command(&[desktop.native_session_program()])
            .env("NO_AT_BRIDGE", "1")
            .env("GTK_A11Y", "none")
            .env("XDG_CURRENT_DESKTOP", desktop.xdg_name())
            .env("XDG_SESSION_TYPE", "x11")
            .cwd(&home);
        if desktop == DesktopEnv::Xfce4 {
            session = session.env("XDG_MENU_PREFIX", "xfce-");
        }
        *self.lock() = Some(Session {
            environment: desktop,
            desktop: Service::start("desktop", &session)?,
            bus,
        });
        Ok(())
    }

    fn write_wallpaper(&self) -> Result<String> {
        let file = self.paths.home().join(WALLPAPER);
        let mut data = vec![];
        std::io::Read::read_to_end(
            &mut self.platform.asset("sunset-wave-wallpaper.jpg")?,
            &mut data,
        )
        .context("read wallpaper")?;
        fsutil::write(&file, data)?;
        Ok(file.display().to_string())
    }

    pub fn sync_launchers(&self, desktop: DesktopEnv, dock: &[String]) -> Result<()> {
        let home = self.paths.home();
        let launcher = self
            .paths
            .prefix()
            .join("libexec/droiddesk/launch")
            .display()
            .to_string();
        let session = launchers::SessionHome {
            host: &home,
            inside: &home.display().to_string(),
            launcher: &launcher,
            desktop,
        };
        launchers::sync(&session, &self.platform.android_apps(), dock, |p| {
            self.platform.app_icon_png(p)
        })
    }

    fn start_bus(&self) -> Result<Service> {
        let socket = self.paths.tmp().join("dbus-session");
        let config = self.paths.tmp().join("dbus-session.conf");
        let services = self.paths.prefix().join("share/dbus-1/services");
        fsutil::remove_any(&socket)?;
        fsutil::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <keep_umask/>
  <listen>unix:path={}</listen>
  <auth>EXTERNAL</auth>
  <servicedir>{}</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
                socket.display(),
                services.display()
            ),
        )?;
        let spec = self
            .command(&["dbus-daemon", "--nofork", "--nopidfile"])
            .arg(format!("--config-file={}", config.display()))
            .cwd(self.paths.home());
        let bus = Service::start("dbus", &spec)?;
        let ready = process::wait_until(
            Duration::from_secs(3),
            Duration::from_millis(20),
            &CancelToken::new(),
            || socket.exists() || !bus.is_running(),
        );
        if ready && socket.exists() && bus.is_running() {
            Ok(bus)
        } else {
            Err(Error::other(
                "dbus-daemon did not create its session socket",
            ))
        }
    }

    /// PulseAudio daemonizes and outlives sessions; a wedged one blocks every client. Always
    /// start fresh and never wait without a limit.
    fn start_audio(&self) {
        let quick = |argv: &[&str], secs| {
            process::capture(
                &self
                    .command(argv)
                    .cwd(self.paths.home())
                    .timeout(Duration::from_secs(secs)),
            )
        };
        tree::kill_named_from(&self.paths.prefix(), &["pulseaudio"]);
        let start = ["pulseaudio", "--start", "--exit-idle-time=-1"];
        let mut with_sink = start.to_vec();
        with_sink.push("--load=module-aaudio-sink");
        let _ = quick(&with_sink, 10);
        let ready = process::wait_until(
            Duration::from_secs(3),
            Duration::from_millis(100),
            &CancelToken::new(),
            || {
                quick(&["pactl", "list", "short", "sinks"], 2)
                    .is_ok_and(|s| s.contains("AAudio_sink"))
            },
        );
        if !ready {
            tree::kill_named_from(&self.paths.prefix(), &["pulseaudio"]);
            if let Err(e) = quick(&start, 10) {
                log::warn!("no audio: {e}");
            }
        }
    }

    pub fn wait_ready(&self, cancel: &CancelToken, limit: Duration) -> bool {
        let names = self
            .lock()
            .as_ref()
            .map_or_else(DesktopEnv::default, |s| s.environment)
            .ready_processes();
        process::wait_until(limit, Duration::from_millis(150), cancel, || {
            tree::all_running(names) || !self.is_running()
        }) && self.is_running()
    }

    /// Ends the desktop. An `apt` that the user started in one of its windows finishes first.
    pub fn stop(&self) -> Result<()> {
        let session = self.lock().take();
        if let Some(session) = session {
            let pid = session.desktop.pid();
            if let Err(e) =
                gentle::finish_package_work(&|| tree::with_descendants(pid), PACKAGES_LIMIT)
            {
                // Never by force: a package tool that is cut off damages packages.
                *self.lock() = Some(session);
                return Err(e);
            }
            session.desktop.stop();
            session.bus.stop();
        }
        self.kill_leftovers()
    }

    /// Daemons such as xfconfd, gvfsd and PulseAudio detach from the session. Our own children
    /// (a running installation, the terminal) are not leftovers.
    fn kill_leftovers(&self) -> Result<()> {
        let find = || {
            let ours: HashSet<i32> = tree::descendants(std::process::id() as i32)
                .into_iter()
                .collect();
            tree::running_from(&self.paths.prefix(), &ours)
        };
        gentle::finish_package_work(&find, PACKAGES_LIMIT)?;
        let pids = find();
        if !pids.is_empty() {
            tree::terminate(&pids, Duration::from_secs(1));
        }
        Ok(())
    }

    /// Runs a command inside the live session without waiting for it.
    pub fn spawn_in_session(&self, argv: &[&str]) {
        let spec = self.command(argv).cwd(self.paths.home());
        std::thread::spawn(move || {
            if let Err(e) = process::capture(&spec) {
                log::warn!("{e}");
            }
        });
    }
}

fn files_with_extension(dir: &std::path::Path, ext: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .map(|p| p.display().to_string())
        .collect();
    out.sort();
    out
}
