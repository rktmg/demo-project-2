// SPDX-License-Identifier: GPL-3.0-only
//! `droiddesk`: the desktop inside the Termux app, without the DroidDesk Android app, and the
//! client side of using the phone as a monitor (`droiddesk pi`).
#![forbid(unsafe_code)]

mod container;
mod context;
mod pi;
mod session;
mod setup;

use context::Termux;
use droiddesk_core::{Error, Result};

const HELP: &str = "\
DroidDesk for Termux

  droiddesk setup          Install a Linux desktop; asks what you want
      --desktop NAME       xfce4 (default), lxqt, mate or kde
      --container NAME     ubuntu (default), debian, kali or none
      --user NAME          user inside the container (default root)
      --vnc | --no-vnc     install the VNC server or not
      --yes                take the defaults instead of asking
  droiddesk start          Start the desktop in the Termux:X11 app
  droiddesk vnc            Start the desktop for a VNC viewer
  droiddesk stop           Stop everything
  droiddesk shell          Open a shell in the container, with GPU access
  droiddesk sync           Show the container's apps in the desktop menu
  droiddesk run APP        Start one of those apps

On a Raspberry Pi or another Linux computer connected to the phone by USB:
  droiddesk pi             Show the phone's VNC desktop in full screen";

fn run(args: &[String]) -> Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    let no_more = |n: usize| {
        if rest.len() > n {
            Err(Error::Invalid(format!("unexpected argument: {}", rest[n])))
        } else {
            Ok(())
        }
    };
    let command = args.first().map_or("help", String::as_str);
    if command == "pi" {
        no_more(0)?;
        return pi::run();
    }
    if matches!(command, "help" | "--help" | "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if matches!(command, "version" | "--version" | "-V") {
        println!("droiddesk {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let t = Termux::detect()?;
    match command {
        "setup" => return setup::run(&t, setup::Options::parse(rest)?),
        "run" => {
            no_more(1)?;
            let id = rest.first().ok_or_else(|| {
                Error::Invalid("which app? For example: droiddesk run gimp".into())
            })?;
            return container::run_app(&t, id);
        }
        // Started by the desktop itself.
        "show-log" => return container::show_log(rest.first().map(String::as_str)),
        _ => no_more(0)?,
    }
    match command {
        "start" => session::start_x11(&t),
        "vnc" => session::start_vnc(&t),
        "stop" => {
            session::stop_all(&t);
            println!("Stopped.");
            Ok(())
        }
        "shell" => container::shell(&t),
        "sync" => {
            let r = container::sync(&t)?;
            println!("{} apps in the menu, {} removed.", r.synced, r.removed);
            Ok(())
        }
        "first-run" => session::first_run(&t),
        other => Err(Error::Invalid(format!(
            "unknown command: {other}. Try: droiddesk help"
        ))),
    }
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    // TigerVNC runs ~/.vnc/xstartup, a link to this program.
    let as_xstartup = args.first().is_some_and(|a| a.ends_with("xstartup"));
    let result = if as_xstartup {
        Termux::detect().and_then(|t| session::vnc_startup(&t))
    } else {
        run(&args[1..])
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("droiddesk: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
