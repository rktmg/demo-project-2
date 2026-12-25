// SPDX-License-Identifier: GPL-3.0-only
//! One executable, several names. The name it was started under selects the command:
//! `dpkg`, `update-alternatives`, `start-debian`, `debian-apps`. `droiddesk-helper root ...`
//! is what the app runs through `su`.
#![forbid(unsafe_code)]

pub mod protocol;
mod root;

use droiddesk_core::{AppPaths, Error, IoContext, Result};
use droiddesk_linux::{debian, dpkg_shim, menu_bridge};
use droiddesk_process::{CommandSpec, Env};
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode};

pub fn main(args: Vec<OsString>) -> ExitCode {
    let name = args
        .first()
        .map(|a| {
            Path::new(a)
                .file_name()
                .unwrap_or(a)
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_default();
    let rest = args.get(1..).unwrap_or_default();
    let result = match name.as_str() {
        "dpkg" => installed_paths().and_then(|p| dpkg_shim::run(&p, rest)),
        // Not needed in a single-prefix environment, and it fails under a relocated root.
        "update-alternatives" => Ok(0),
        "start-debian" => installed_paths().and_then(|p| exec_debian(&p, &["bash", "-l"])),
        "debian-apps" => installed_paths().and_then(|p| debian_apps(&p, &text(rest))),
        _ => match text(rest).split_first() {
            Some((cmd, args)) if cmd == "root" => root::run(args),
            _ => Err(Error::Invalid(
                "droiddesk-helper is started by DroidDesk; see docs/ARCHITECTURE.md".into(),
            )),
        },
    };
    match result {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn text(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// `<files>/usr/libexec/droiddesk/helper` tells where the app's files are.
fn installed_paths() -> Result<AppPaths> {
    // The kernel resolves the links in `bin` already; some emulators do not.
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("locate helper")?;
    paths_of(&exe).ok_or_else(|| Error::NotReady("the helper is not installed in a prefix".into()))
}

fn paths_of(exe: &Path) -> Option<AppPaths> {
    let files = exe.ancestors().nth(4)?;
    let paths = AppPaths::new(files, files.join("../cache"), files);
    (droiddesk_linux::bootstrap::installed_helper(&paths) == exe).then_some(paths)
}

/// Replaces this process; only returns on failure.
fn exec(spec: &CommandSpec) -> Error {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).envs(&spec.env);
    if let Some(dir) = &spec.cwd {
        cmd.current_dir(dir);
    }
    Error::io(format!("start {}", spec.program.display()), cmd.exec())
}

fn exec_debian(paths: &AppPaths, command: &[&str]) -> Result<i32> {
    if !debian::is_installed(paths) {
        return Err(Error::NotReady(
            "Debian is not installed. Add it from DroidDesk's app store.".into(),
        ));
    }
    std::fs::create_dir_all(paths.tmp().join("proot")).context("create proot directory")?;
    Err(exec(&debian::login(paths, &Env::new(), command)))
}

fn debian_apps(paths: &AppPaths, args: &[String]) -> Result<i32> {
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] | ["gui"] => {
            for (name, command) in debian::gui_apps(paths) {
                println!("{name:<32} {command}");
            }
            Ok(0)
        }
        ["--all"] => exec_debian(paths, &["dpkg-query", "-W"]),
        ["--manual"] => exec_debian(paths, &["apt-mark", "showmanual"]),
        // Used by the menu entries that DroidDesk creates.
        ["--run", id] => {
            let root = debian::rootfs(paths)
                .ok_or_else(|| Error::NotReady("Debian is not installed".into()))?;
            let app = menu_bridge::app_command(&root, id)?;
            let env: Vec<String> = app.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
            let mut command = vec!["env"];
            command.extend(env.iter().map(String::as_str));
            command.extend(["dbus-run-session", "--"]);
            command.extend(app.args.iter().map(String::as_str));
            exec_debian(paths, &command)
        }
        _ => {
            eprintln!("Usage: debian-apps [--manual|--all]");
            Ok(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_prefix_it_is_installed_in() {
        let paths = AppPaths::new("/data/data/x/files", "/data/data/x/cache", "/lib");
        let found = paths_of(&droiddesk_linux::bootstrap::installed_helper(&paths)).unwrap();
        assert_eq!(found.prefix(), paths.prefix());
        assert!(paths_of(Path::new("/data/app/x/lib/arm64/libdroiddesk_helper.so")).is_none());
    }
}
