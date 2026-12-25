// SPDX-License-Identifier: GPL-3.0-only
//! The PRoot container next to the Termux desktop.
use crate::context::{Choices, Termux};
use droiddesk_core::{fsutil, Error, IoContext, Result};
use droiddesk_linux::menu_bridge::{self, SyncReport};
use droiddesk_process::{self as process, CancelToken, CommandSpec};
use std::path::{Path, PathBuf};
use std::process::Command;

const SUDOERS: &str = "etc/sudoers.d/proot-compat";

fn name(t: &Termux) -> Result<&'static str> {
    t.choices()
        .container
        .alias()
        .ok_or_else(|| Error::NotReady("no container was set up. Run: droiddesk setup".into()))
}

fn rootfs(t: &Termux, name: &str) -> PathBuf {
    t.prefix
        .join("var/lib/proot-distro/installed-rootfs")
        .join(name)
}

/// Files from outside that programs inside need: the X socket and the GPU.
fn binds(t: &Termux) -> Vec<String> {
    let mut out = vec![];
    let mut bind = |from: &Path, to: &str| {
        if from.exists() {
            out.extend(["--bind".to_owned(), format!("{}:{to}", from.display())]);
        }
    };
    bind(&t.x11_dir(), "/tmp/.X11-unix");
    bind(Path::new("/dev/dri"), "/dev/dri");
    bind(Path::new("/dev/kgsl-3d0"), "/dev/kgsl-3d0");
    bind(
        &t.prefix.join("share/vulkan/icd.d"),
        "/usr/share/vulkan/icd.d.termux",
    );
    bind(
        &t.prefix.join("lib/libvulkan.so"),
        "/usr/lib/aarch64-linux-gnu/libvulkan_termux.so",
    );
    out
}

/// `proot-distro login` arguments up to the command.
fn login(t: &Termux, name: &str, user: &str) -> Vec<String> {
    let mut a = vec![
        "login".to_owned(),
        name.to_owned(),
        "--user".into(),
        user.to_owned(),
    ];
    a.extend(binds(t));
    a.push("--".into());
    a
}

fn inside(t: &Termux, name: &str, command: &[&str]) -> CommandSpec {
    t.command("proot-distro")
        .args(login(t, name, "root"))
        .args(["/usr/bin/env", "DEBIAN_FRONTEND=noninteractive"])
        .args(command.iter().copied())
}

pub fn install(t: &Termux, c: &Choices) -> Result<()> {
    let Some(name) = c.container.alias() else {
        return Ok(());
    };
    for p in ["proot", "proot-distro"] {
        t.step(p, &t.command("apt-get").args(["install", "-y", p]))?;
    }
    let root = rootfs(t, name);
    if root.join("etc").is_dir() {
        println!("  [+] {name} is already there");
    } else {
        t.step(
            &format!("Downloading {name}"),
            &t.command("proot-distro").args(["install", name]),
        )?;
    }
    t.step(
        "Package lists",
        &inside(t, name, &["apt-get", "update", "-q"]),
    )?;
    let packages = [
        "mesa-utils",
        "vulkan-tools",
        "libgl1",
        "libvulkan1",
        "libgles2",
        "xfce4",
        "xfce4-terminal",
        "dbus-x11",
        "sudo",
        "curl",
        "wget",
        "git",
        "htop",
        "nano",
    ];
    let mut args = vec!["apt-get", "install", "-y", "-q", "--no-install-recommends"];
    args.extend(packages);
    t.step("Desktop libraries", &inside(t, name, &args))?;
    add_user(t, name, &c.user)?;
    let r = sync(t)?;
    println!("  [+] {} container apps in the menu", r.synced);
    Ok(())
}

fn add_user(t: &Termux, name: &str, user: &str) -> Result<()> {
    let root = rootfs(t, name);
    // PRoot has no real terminal ownership, which sudo checks by default.
    let mut sudoers = "Defaults !requiretty\n".to_owned();
    if user != "root" {
        let passwd = std::fs::read_to_string(root.join("etc/passwd")).unwrap_or_default();
        if !passwd.lines().any(|l| l.split(':').next() == Some(user)) {
            t.step(
                &format!("User {user}"),
                &inside(
                    t,
                    name,
                    &["useradd", "-m", "-s", "/bin/bash", "-G", "sudo", user],
                ),
            )?;
        }
        sudoers.push_str(&format!("{user} ALL=(ALL) NOPASSWD: ALL\n"));
    }
    let file = root.join(SUDOERS);
    fsutil::remove_any(&file)?;
    fsutil::write(&file, sudoers)?;
    fsutil::set_mode(&file, 0o440)
}

/// Container apps as entries of the desktop menu.
pub fn sync(t: &Termux) -> Result<SyncReport> {
    let name = name(t)?;
    let root = rootfs(t, name);
    if !root.is_dir() {
        return Err(Error::NotReady(format!(
            "{name} is not installed. Run: droiddesk setup"
        )));
    }
    let own = t.own_binary();
    let report = menu_bridge::sync(&root, &t.home, |id| format!("{} run {id}", own.display()))?;
    if process::tree::all_running(&["xfdesktop"]) {
        // The menu notices new files by itself; the desktop's icons do not.
        let _ = t.quiet("xfdesktop", ["--reload"]);
    }
    Ok(report)
}

/// Variables for interactive use, which goes through Zink like the desktop.
fn shell_env() -> Vec<String> {
    let mut env: Vec<String> = droiddesk_gpu::termux_env()
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    env.extend([
        "DISPLAY=:0".into(),
        "XDG_DATA_DIRS=/usr/share:/usr/local/share".into(),
    ]);
    env
}

pub fn shell(t: &Termux) -> Result<()> {
    let name = name(t)?;
    let user = t.choices().user;
    let mut env = shell_env();
    let icd = t
        .prefix
        .join("share/vulkan/icd.d/freedreno_icd.aarch64.json");
    if icd.exists() {
        env.push(
            "VK_ICD_FILENAMES=/usr/share/vulkan/icd.d.termux/freedreno_icd.aarch64.json".into(),
        );
    }
    println!("{name}. Type exit to leave.");
    let status = Command::new(t.prefix.join("bin/proot-distro"))
        .args(login(t, name, if user.is_empty() { "root" } else { &user }))
        .arg("/usr/bin/env")
        .args(env)
        .args(["bash", "-l"])
        .status()
        .context("start proot-distro")?;
    // The exit code of the last command in a shell is not our failure.
    log_status(status);
    Ok(())
}

fn log_status(status: std::process::ExitStatus) {
    if !status.success() {
        eprintln!("(shell ended with {})", process::describe(status));
    }
}

/// Starts one container app; on failure its output is shown in a terminal window.
pub fn run_app(t: &Termux, id: &str) -> Result<()> {
    let name = name(t)?;
    let app = menu_bridge::app_command(&rootfs(t, name), id)?;
    let mut spec = t
        .command("proot-distro")
        .args(login(t, name, "root"))
        .arg("/usr/bin/env");
    spec = spec.args(app.env.iter().map(|(k, v)| format!("{k}={v}")));
    spec = spec.arg("dbus-run-session").arg("--").args(app.args);
    let log = t.tmp().join(format!("proot-{id}.log"));
    let output = process::run(&spec, &CancelToken::new(), &mut |_| {})?;
    fsutil::write(&log, &output.text)?;
    if output.success() {
        return Ok(());
    }
    let term = t.choices().desktop.terminal();
    if t.has(term) && std::env::var_os("DISPLAY").is_some() {
        let show = format!("{} show-log {}", t.own_binary().display(), log.display());
        let _ = process::run(
            &t.command(term).args(["-e", &show]),
            &CancelToken::new(),
            &mut |_| {},
        );
    }
    output.check(id).map(drop)
}

pub fn show_log(file: Option<&str>) -> Result<()> {
    let file = file.ok_or_else(|| Error::Invalid("which file?".into()))?;
    println!(
        "{}\n",
        std::fs::read_to_string(file).context(format!("read {file}"))?
    );
    crate::context::ask("Press Enter to close", "").map(drop)
}
