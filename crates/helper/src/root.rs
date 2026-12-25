// SPDX-License-Identifier: GPL-3.0-only
//! `droiddesk-helper root <files> <native-lib> <command> [args]`, started through `su`.
use crate::protocol::StdoutProgress;
use droiddesk_core::{fsutil, AppPaths, DesktopEnv, Error, IoContext, Result, RuntimeMode};
use droiddesk_linux::aside::{self, State};
use droiddesk_linux::{chroot, env, rootfs, snapshot};
use droiddesk_process::gentle::{self, PackageLock};
use droiddesk_process::{
    capture, tree, wait_until, CancelToken, CommandSpec, Service, PACKAGES_LIMIT,
};
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

const XRESOURCES: &str =
    "Xft.dpi: 140\nXft.antialias: 1\nXft.hinting: 1\nXft.hintstyle: hintslight\nXft.rgba: rgb\nXcursor.size: 32\n";
/// Size of a server that has not heard from the phone's display yet.
const FALLBACK_SCREEN: (u16, u16) = (1280, 1024);

pub fn run(args: &[String]) -> Result<i32> {
    let [files, native_lib, command, rest @ ..] = args else {
        return Err(Error::Invalid(
            "usage: root <files> <native-lib> <command> [args]".into(),
        ));
    };
    if droiddesk_security::own_uid() != 0 {
        return Err(Error::NotReady("root access was not granted".into()));
    }
    let paths = AppPaths::new(files, Path::new(files).join("../cache"), native_lib);
    let root = paths.rootfs();
    match (command.as_str(), rest) {
        ("extract", [archive]) => {
            refuse_while_packages_change(&paths)?;
            chroot::detach_leftovers(&root);
            rootfs::extract(Path::new(archive), &root, &StdoutProgress)?;
            rootfs::configure(&root, &paths)?;
            Ok(0)
        }
        ("repair-owners", [archive]) => {
            refuse_while_packages_change(&paths)?;
            stop(&paths)?;
            let app = fs::metadata(&paths.files).context("stat app files")?.uid();
            println!(
                "{}",
                rootfs::repair_owners(Path::new(archive), &root, app, &droiddesk_core::NoProgress)?
            );
            Ok(0)
        }
        ("configure", []) => rootfs::configure(&root, &paths).map(|_| 0),
        // The app may not be allowed to look inside, and must not take that for "nothing there".
        ("inspect", []) => {
            let state = aside::state(&root, rootfs::is_ready)?;
            if state == State::Ready {
                rootfs::open_to_app(&root)?;
            }
            println!("{}", state.id());
            Ok(0)
        }
        ("set-aside", []) => {
            refuse_while_packages_change(&paths)?;
            stop(&paths)?;
            if let Some(name) = aside::set_aside(&paths.files, RuntimeMode::Chroot)? {
                println!("{name}");
            }
            Ok(0)
        }
        ("put-back", [name]) => {
            refuse_while_packages_change(&paths)?;
            stop(&paths)?;
            aside::put_back(&paths.files, name, RuntimeMode::Chroot).map(|_| 0)
        }
        ("delete-aside", [name]) => {
            aside::delete(&paths.files, name, RuntimeMode::Chroot).map(|_| 0)
        }
        ("exec", [program, args @ ..]) => {
            snapshot::recover_home(&root.join("root"))?;
            rootfs::refresh_dns(&root)?;
            chroot::enter(&root, &paths.x11_socket_dir(), live_session(&paths))?;
            let env = env::chroot(Path::new(chroot::CLOSE_RANGE_SHIM).exists());
            Err(replace(
                CommandSpec::new(program)
                    .args(args.iter().cloned())
                    .envs(&env),
            ))
        }
        ("shell", [id, line]) => shell(&paths, id, line),
        ("session-state", []) => {
            println!(
                "{}",
                if session_state(&paths)? {
                    "running"
                } else {
                    "none"
                }
            );
            Ok(0)
        }
        ("package", [id, program, args @ ..]) => package(&paths, id, program, args),
        ("session", [desktop]) => session(&paths, DesktopEnv::from_id(desktop).unwrap_or_default()),
        ("wait-ready", [desktop, seconds]) => {
            let names = DesktopEnv::from_id(desktop)
                .unwrap_or_default()
                .ready_processes();
            let limit = Duration::from_secs(seconds.parse().unwrap_or(45));
            // Only programs of this system: another app may run a desktop as well.
            let ready = || tree::all_among(&tree::running_in_root(&root), names);
            // An ended session counts as decided, so the caller does not sit out the limit.
            let mut seen = false;
            wait_until(
                limit,
                Duration::from_millis(150),
                &CancelToken::new(),
                || {
                    let live = live_session(&paths).is_some();
                    seen |= live;
                    ready() || (seen && !live)
                },
            );
            Ok(i32::from(!(ready() && live_session(&paths).is_some())))
        }
        ("stop", []) => stop(&paths).map(|_| 0),
        ("marker", [desktop]) => {
            fsutil::write(&paths.chroot_desktop_marker(), format!("{desktop}\n")).map(|_| 0)
        }
        ("put", [source, target]) => put(&root, Path::new(source), target).map(|_| 0),
        ("pull", [staging, files @ ..]) => {
            for file in files {
                if pull(&root, file, &Path::new(staging).join(file))? {
                    give_to_app(&paths, &Path::new(staging).join(file))?;
                    println!("{file}");
                }
            }
            Ok(0)
        }
        ("push", [staging, files @ ..]) => files
            .iter()
            .try_for_each(|file| put(&root, &Path::new(staging).join(file), file))
            .map(|_| 0),
        ("snapshot", [packages]) => {
            let list = fs::read_to_string(packages).context("read package list")?;
            let list: Vec<String> = list.lines().map(str::to_owned).collect();
            let info = snapshot::create(
                &paths.snapshots(),
                &root.join("root"),
                RuntimeMode::Chroot,
                &list,
            )?;
            give_to_app(&paths, &paths.snapshots())?;
            give_to_app(&paths, &paths.snapshots().join(&info.name))?;
            Ok(0)
        }
        ("restore", [name]) => {
            refuse_while_packages_change(&paths)?;
            stop(&paths)?;
            for package in snapshot::restore(
                &paths.snapshots(),
                name,
                &root.join("root"),
                RuntimeMode::Chroot,
            )? {
                println!("{package}");
            }
            Ok(0)
        }
        ("put-home-back", [name]) => {
            refuse_while_packages_change(&paths)?;
            stop(&paths)?;
            snapshot::put_home_back(&root.join("root"), name).map(|_| 0)
        }
        ("delete-home", [name]) => snapshot::delete_kept_home(&root.join("root"), name).map(|_| 0),
        ("release-home-role", [user]) if user.bytes().all(|c| c.is_ascii_digit()) => Err(replace(
            CommandSpec::new("/system/bin/cmd")
                .args([
                    "role",
                    "remove-role-holder",
                    "--user",
                    user.as_str(),
                    "android.app.role.HOME",
                    droiddesk_core::APP_ID,
                ])
                .env("PATH", "/system/bin"),
        )),
        _ => Err(Error::Invalid(format!("unknown command: {command}"))),
    }
}

fn replace(spec: CommandSpec) -> Error {
    use std::os::unix::process::CommandExt;
    let e = std::process::Command::new(&spec.program)
        .args(&spec.args)
        .env_clear()
        .envs(&spec.env)
        .exec();
    Error::io(format!("start {}", spec.program.display()), e)
}

fn give_to_app(paths: &AppPaths, path: &Path) -> Result<()> {
    let owner = fs::metadata(&paths.files).context("stat app files")?;
    std::os::unix::fs::lchown(path, Some(owner.uid()), Some(owner.gid()))
        .context("change snapshot owner")
}

/// Copies a file or directory staged by the app into the root filesystem, owned by root.
fn put(root: &Path, source: &Path, target: &str) -> Result<()> {
    let target = droiddesk_security::safe_join(root, target.trim_start_matches('/'))?;
    let mut stack = vec![(source.to_path_buf(), target)];
    while let Some((from, to)) = stack.pop() {
        droiddesk_security::ensure_no_symlink_parents(root, &to)?;
        let meta = fs::symlink_metadata(&from).context(format!("stat {}", from.display()))?;
        if meta.is_dir() {
            fs::create_dir_all(&to).context(format!("create {}", to.display()))?;
            for entry in fs::read_dir(&from).context("list")?.flatten() {
                stack.push((entry.path(), to.join(entry.file_name())));
            }
        } else if meta.is_file() {
            let data = fs::read(&from).context(format!("read {}", from.display()))?;
            fsutil::write_atomic(&to, &data)?;
            fsutil::set_mode(&to, meta.mode() & 0o755)?;
        }
    }
    Ok(())
}

/// Copies a file of the root filesystem to where the app can read it. False if it is missing.
fn pull(root: &Path, relative: &str, target: &Path) -> Result<bool> {
    let source = droiddesk_security::safe_join(root, relative)?;
    droiddesk_security::ensure_no_symlink_parents(root, &source)?;
    if !fs::symlink_metadata(&source).is_ok_and(|m| m.is_file()) {
        return Ok(false);
    }
    let data = fs::read(&source).context(format!("read {}", source.display()))?;
    // The app creates the folders, so they stay its own.
    fsutil::write_atomic(target, &data)?;
    fsutil::set_mode(target, 0o600)?;
    Ok(true)
}

/// Pid of the running session, verified to really live in our root filesystem.
fn live_session(paths: &AppPaths) -> Option<i32> {
    let pid = fs::read_to_string(paths.session_pid_file())
        .ok()?
        .trim()
        .parse()
        .ok()?;
    tree::running_in_root(&paths.rootfs())
        .contains(&pid)
        .then_some(pid)
}

/// Whether a session runs that can be shown. Android may have ended the app since it was started.
fn session_state(paths: &AppPaths) -> Result<bool> {
    if live_session(paths).is_none() {
        // Empty while a session is still being started.
        if fs::metadata(paths.session_pid_file()).is_ok_and(|m| m.len() > 0) {
            stop(paths)?;
        }
        return Ok(false);
    }
    if droiddesk_x11::screen_size(
        &droiddesk_x11::display_socket(paths),
        Duration::from_secs(5),
    )
    .is_ok()
    {
        return Ok(true);
    }
    // Every window is gone with the display. What is left of the session is of no use.
    stop(paths)?;
    Ok(false)
}

/// Tells whether the user cancelled the operation `id`. Works also after the change of root,
/// where the folder has no name any more.
fn wish_to_cancel(paths: &AppPaths, id: &str) -> Result<impl Fn() -> bool> {
    if !id.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
        return Err(Error::Invalid(format!("bad operation: {id}")));
    }
    let tmp = fs::File::open(paths.tmp()).context("open temporary folder")?;
    let file = paths
        .cancel_file(id)
        .file_name()
        .unwrap_or_default()
        .to_owned();
    Ok(move || rustix::fs::statat(&tmp, &file, rustix::fs::AtFlags::SYMLINK_NOFOLLOW).is_ok())
}

/// A line of the terminal. The app cannot stop a root process, so this waits for its wish.
fn shell(paths: &AppPaths, id: &str, line: &str) -> Result<i32> {
    let cancelled = wish_to_cancel(paths, id)?;
    let root = paths.rootfs();
    snapshot::recover_home(&root.join("root"))?;
    rootfs::refresh_dns(&root)?;
    chroot::enter(&root, &paths.x11_socket_dir(), live_session(paths))?;
    let env = env::chroot(Path::new(chroot::CLOSE_RANGE_SHIM).exists());
    let mut child = std::process::Command::new("bash")
        .args(["-c", line])
        .env_clear()
        .envs(&env)
        .spawn()
        .context("start the shell")?;
    let pid = child.id() as i32;
    loop {
        if let Some(status) = child.try_wait().context("wait for the shell")? {
            return Ok(status.code().unwrap_or(128));
        }
        if cancelled() {
            gentle::finish_package_work(&|| tree::with_descendants(pid), PACKAGES_LIMIT)?;
            tree::kill_tree(pid, Duration::from_millis(500));
            child.wait().context("wait for the shell")?;
            return Ok(130);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Runs a package tool to its end, also when the app, `su` or the desktop are gone by then.
fn package(paths: &AppPaths, id: &str, program: &str, args: &[String]) -> Result<i32> {
    if !["apt-get", "dpkg"].contains(&program) {
        return Err(Error::Invalid(format!("not a package tool: {program}")));
    }
    let root = paths.rootfs();
    // Signals for the terminal or the group of `su` do not reach us any more.
    let _ = rustix::process::setsid();
    let cancelled = wish_to_cancel(paths, id)?;
    // If the app is gone, nobody reads this. The work goes on.
    let say = |data: &[u8]| {
        drop(
            std::io::stdout()
                .write_all(data)
                .and_then(|_| std::io::stdout().flush()),
        )
    };
    let lock = PackageLock::wait(&paths.package_lock(), &cancelled, &mut || {
        say(b"Waiting for the previous package operation...\n")
    })?;
    let Some(_lock) = lock else { return Ok(130) };
    snapshot::recover_home(&root.join("root"))?;
    rootfs::refresh_dns(&root)?;
    chroot::enter(&root, &paths.x11_socket_dir(), live_session(paths))?;
    let mut env = env::chroot(Path::new(chroot::CLOSE_RANGE_SHIM).exists());
    // apt's helpers must not talk to the session's display or bus while installing.
    env.remove("DISPLAY");
    env.remove("DBUS_SESSION_BUS_ADDRESS");
    let output = gentle::run_package_tool(
        &CommandSpec::new(program)
            .args(args.iter().cloned())
            .envs(&env),
        &cancelled,
        &mut |d| say(d),
    )?;
    Ok(output.status.code().unwrap_or(128))
}

/// The package operation that the helper supervises now, with everything that it started.
fn supervised(paths: &AppPaths) -> Vec<i32> {
    PackageLock::holder(&paths.package_lock())
        .map(tree::with_descendants)
        .unwrap_or_default()
}

fn refuse_while_packages_change(paths: &AppPaths) -> Result<()> {
    if PackageLock::holder(&paths.package_lock()).is_none() {
        Ok(())
    } else {
        Err(Error::NotReady(
            "Packages are being changed right now. Try again when that is done.".into(),
        ))
    }
}

/// Ends everything that runs inside the root filesystem; its mounts go away with it. Package
/// operations are not touched: ours goes on, and one that the user started finishes first.
fn stop(paths: &AppPaths) -> Result<()> {
    let root = paths.rootfs();
    let running = || {
        let ours = supervised(paths);
        tree::running_in_root(&root)
            .into_iter()
            .filter(|p| !ours.contains(p))
            .collect::<Vec<_>>()
    };
    gentle::finish_package_work(&running, PACKAGES_LIMIT)?;
    tree::terminate(&running(), Duration::from_secs(2));
    // A session that is still starting has children while it dies. On a slow or busy phone one
    // more round is not enough.
    for _ in 0..50 {
        let pids = running();
        if pids.is_empty() {
            break;
        }
        tree::terminate(&pids, Duration::ZERO);
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = fs::remove_file(paths.session_pid_file());
    chroot::detach_leftovers(&paths.rootfs());
    Ok(())
}

fn session(paths: &AppPaths, desktop: DesktopEnv) -> Result<i32> {
    if live_session(paths).is_some() {
        return Err(Error::NotReady("the desktop is already running".into()));
    }
    // Daemons of a session that ended by logging out may still be around.
    stop(paths)?;
    let root = paths.rootfs();
    rootfs::configure(&root, paths)?;
    // Opened now, written once the namespace is complete: joining a half-built one is useless.
    let mut pid = fs::File::create(paths.session_pid_file()).context("create pid file")?;
    chroot::enter(&root, &paths.x11_socket_dir(), None)?;
    writeln!(pid, "{}", std::process::id()).context("write pid file")?;
    drop(pid);

    let env = env::chroot(true);
    let tool = |name: &str| {
        CommandSpec::new(name)
            .envs(&env)
            .timeout(Duration::from_secs(5))
    };
    let size = std::cell::Cell::new(None);
    let ready = wait_until(
        Duration::from_secs(5),
        Duration::from_millis(100),
        &CancelToken::new(),
        || {
            size.set(
                droiddesk_x11::screen_size(Path::new("/tmp/.X11-unix/X0"), Duration::from_secs(1))
                    .ok(),
            );
            size.get().is_some_and(|s| s != FALLBACK_SCREEN)
        },
    );
    println!("X server ready: {ready}, screen {:?}", size.get());

    fsutil::write(Path::new("/root/.Xresources"), XRESOURCES)?;
    // Cosmetic; a minimal installation may lack these programs.
    for spec in [
        tool("xrdb").args(["-merge", "/root/.Xresources"]),
        tool("xsetroot").args(["-cursor_name", "left_ptr"]),
        // Makes the window manager see the final geometry.
        tool("xrandr").arg("--auto"),
    ] {
        if let Err(e) = capture(&spec) {
            println!("{e}");
        }
    }

    let _ = fs::remove_file("/tmp/dbus-session");
    let bus = Service::start(
        "dbus",
        &CommandSpec::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile"])
            .arg(format!("--address={}", env["DBUS_SESSION_BUS_ADDRESS"]))
            .envs(&env),
    )?;
    if !wait_until(
        Duration::from_secs(3),
        Duration::from_millis(20),
        &CancelToken::new(),
        || Path::new("/tmp/dbus-session").exists(),
    ) {
        return Err(Error::other("dbus-daemon did not create its socket"));
    }
    println!("Starting {} on DISPLAY=:0", desktop.label());
    let mut child = std::process::Command::new(desktop.session_program())
        .env_clear()
        .envs(&env)
        .env("XDG_CURRENT_DESKTOP", desktop.xdg_name())
        .spawn()
        .context(format!("start {}", desktop.session_program()))?;
    // Panels read the geometry when they start; refresh it once they are up.
    let refresh = tool("xrandr").arg("--auto");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        let _ = capture(&refresh);
    });
    let status = child.wait().context("wait for the desktop")?;
    println!(
        "{} ended: {}",
        desktop.label(),
        droiddesk_process::describe(status)
    );
    bus.stop();
    Ok(status.code().unwrap_or(1))
}
