// SPDX-License-Identifier: GPL-3.0-only
//! Starting and stopping the desktop in Termux.
use crate::context::{Container, Termux};
use crate::{container, setup};
use droiddesk_core::{fsutil, DesktopEnv, Error, IoContext, Result};
use droiddesk_process::{self as process, tree, CancelToken, CommandSpec, Service};
use std::time::Duration;

const VNC_DISPLAY: &str = ":1";

fn session_program(d: DesktopEnv) -> &'static str {
    match d {
        // Termux packages the wrapper, which also starts D-Bus.
        DesktopEnv::Lxqt => "startlxqt",
        other => other.session_program(),
    }
}

/// Environment of everything on the desktop.
fn desktop_command(t: &Termux, display: &str) -> CommandSpec {
    let c = t.choices();
    let user = if c.user.is_empty() { "root" } else { &c.user };
    let paths = |var: &str, own: std::path::PathBuf| {
        let old = std::env::var(var).unwrap_or_default();
        if old.is_empty() {
            own.display().to_string()
        } else {
            format!("{}:{old}", own.display())
        }
    };
    let mut spec = t
        .command(session_program(c.desktop))
        .envs(&droiddesk_gpu::termux_env())
        .env("DISPLAY", display)
        .env("PULSE_SERVER", "127.0.0.1")
        // Shown by the panel; Android's own name would be something like u0_a281.
        .env("USER", user)
        .env("LOGNAME", user)
        .env("HOSTNAME", "android-linux")
        .env(
            "XDG_DATA_DIRS",
            paths("XDG_DATA_DIRS", t.prefix.join("share")),
        )
        .env(
            "XDG_CONFIG_DIRS",
            paths("XDG_CONFIG_DIRS", t.prefix.join("etc/xdg")),
        );
    if c.desktop == DesktopEnv::Kde {
        spec = spec.env("KWIN_COMPOSE", "O2ES");
    }
    spec
}

/// Ends every program a desktop session may have left. Only our own processes can be affected:
/// Android gives each app its own user.
pub fn stop_all(t: &Termux) {
    if t.has("vncserver") {
        let _ = t.quiet("vncserver", ["-kill", VNC_DISPLAY]);
    }
    // Runs as `app_process`, so its name does not identify it.
    tree::kill_with_argument("com.termux.x11");
    tree::kill_named_from(
        &t.prefix,
        &[
            "termux-x11",
            "Xvnc",
            "Xtigervnc",
            "xfce4-session",
            "lxqt-session",
            "mate-session",
            "startplasma-x11",
            "plasmashell",
            "kwin_x11",
            "pulseaudio",
            "dbus-daemon",
            "dbus-launch",
        ],
    );
    for f in [".X1-lock", ".X11-unix/X1"] {
        let _ = fsutil::remove_any(&t.tmp().join(f));
    }
}

fn start_audio(t: &Termux) {
    let result = t
        .quiet("pulseaudio", ["--start", "--exit-idle-time=-1"])
        .and_then(|_| {
            t.quiet(
                "pactl",
                [
                    "load-module",
                    "module-native-protocol-tcp",
                    "auth-ip-acl=127.0.0.1",
                    "auth-anonymous=1",
                ],
            )
        });
    if let Err(e) = result {
        println!("No sound: {e}");
    }
}

pub fn start_x11(t: &Termux) -> Result<()> {
    let c = t.choices();
    if !t.has(session_program(c.desktop)) {
        return Err(Error::NotReady(format!(
            "{} is not installed. Run: droiddesk setup",
            c.desktop.label()
        )));
    }
    stop_all(t);
    start_audio(t);
    let socket = t.x11_dir().join("X0");
    let _ = fsutil::remove_any(&socket);
    let server = Service::start("termux-x11", &t.command("termux-x11").arg(":0"))?;
    if !process::wait_until(
        Duration::from_secs(20),
        Duration::from_millis(100),
        &CancelToken::new(),
        || fsutil::lexists(&socket) || !server.is_running(),
    ) || !server.is_running()
    {
        return Err(Error::other(
            "the X server did not start. Is the Termux:X11 app installed?",
        ));
    }
    if c.container != Container::None {
        if let Err(e) = container::sync(t) {
            println!("Container apps are not in the menu: {e}");
        }
    }
    // Brings the display to the front; opening the app by hand works as well.
    let _ = process::capture(
        &CommandSpec::new("/system/bin/am")
            .args(["start", "--user", "0", "-n", "com.termux.x11/.MainActivity"])
            .timeout(Duration::from_secs(5)),
    );
    println!(
        "{} is starting. Open the Termux:X11 app to see it.",
        c.desktop.label()
    );
    let desktop = desktop_command(t, ":0");
    if c.desktop == DesktopEnv::Kde {
        restart_plasma_shell(desktop.clone(), t);
    }
    let result = process::run(&desktop, &CancelToken::new(), &mut |_| {})
        .and_then(|o| o.check(&desktop.name()));
    drop(server);
    stop_all(t);
    result.map(drop)
}

/// Plasma's shell comes up without its panel on the first try in Termux.
fn restart_plasma_shell(desktop: CommandSpec, t: &Termux) {
    let prefix = t.prefix.clone();
    let shell = CommandSpec {
        program: t.prefix.join("bin/plasmashell"),
        ..desktop
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        tree::kill_named_from(&prefix, &["plasmashell"]);
        let _ = process::run(&shell, &CancelToken::new(), &mut |_| {});
    });
}

pub fn start_vnc(t: &Termux) -> Result<()> {
    let c = t.choices();
    let vnc = c
        .vnc
        .ok_or_else(|| Error::NotReady("VNC is not set up. Run: droiddesk setup --vnc".into()))?;
    stop_all(t);
    start_audio(t);
    let local = if vnc.network { "no" } else { "yes" };
    t.quiet(
        "vncserver",
        [
            "-localhost",
            local,
            "-geometry",
            &vnc.geometry,
            "-depth",
            "24",
            VNC_DISPLAY,
        ],
    )?;
    println!("{} is ready for a VNC viewer:", c.desktop.label());
    println!("  on this phone:      127.0.0.1:5901");
    if vnc.network {
        match own_address() {
            Some(ip) => println!("  from other devices: {ip}:5901"),
            None => println!("  from other devices: the phone's address, port 5901"),
        }
        println!("VNC is not encrypted. Use it on a network you trust, or over USB.");
    }
    Ok(())
}

/// Address of the interface that leads to the network. Nothing is sent.
fn own_address() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr()
        .ok()
        .map(|a| a.ip())
        .filter(|a| !a.is_loopback() && !a.is_unspecified())
}

/// Runs as `~/.vnc/xstartup` with `DISPLAY` set by the server.
pub fn vnc_startup(t: &Termux) -> Result<()> {
    let display = std::env::var("DISPLAY").unwrap_or_else(|_| VNC_DISPLAY.into());
    let spec = desktop_command(t, &display);
    process::run(&spec, &CancelToken::new(), &mut |_| {})?
        .check(&spec.name())
        .map(drop)
}

/// Settings that XFCE only accepts while it runs. Started once by its autostart.
pub fn first_run(t: &Termux) -> Result<()> {
    let set = |channel: &str, property: &str, values: &[&str]| {
        let args = ["-c", channel, "-p", property]
            .into_iter()
            .chain(values.iter().copied());
        t.quiet_all("xfconf-query", args).is_ok()
    };
    let ready = process::wait_until(
        Duration::from_secs(20),
        Duration::from_millis(500),
        &CancelToken::new(),
        || {
            t.quiet("xfconf-query", ["-c", "xfce4-panel", "-l"])
                .is_ok_and(|l| l.contains("/panels"))
        },
    );
    if !ready {
        // Tries again at the next start.
        return Err(Error::NotReady("XFCE's settings are not available".into()));
    }
    set("xsettings", "/Net/ThemeName", &["-s", "Adwaita-dark"]);
    set("xfwm4", "/general/theme", &["-s", "Default-xhdpi"]);
    for (property, values) in [
        // p=8: bottom centre
        ("/panels/panel-1/position", &["-s", "p=8;x=0;y=0"][..]),
        ("/panels/panel-1/size", &["-t", "int", "-s", "44"]),
        ("/panels/panel-1/position-locked", &["-s", "true"]),
        (
            "/panels/panel-1/background-style",
            &["-n", "-t", "int", "-s", "1"],
        ),
        (
            "/panels/panel-1/background-rgba",
            &[
                "-n", "-t", "double", "-s", "0.12", "-t", "double", "-s", "0.12", "-t", "double",
                "-s", "0.18", "-t", "double", "-s", "0.90",
            ],
        ),
        ("/panels/panel-2/size", &["-t", "int", "-s", "28"]),
        (
            "/panels/panel-2/background-style",
            &["-n", "-t", "int", "-s", "1"],
        ),
        (
            "/panels/panel-2/background-rgba",
            &[
                "-n", "-t", "double", "-s", "0.10", "-t", "double", "-s", "0.10", "-t", "double",
                "-s", "0.14", "-t", "double", "-s", "0.95",
            ],
        ),
    ] {
        set("xfce4-panel", property, values);
    }
    let picture = setup::wallpaper(t);
    if picture.is_file() {
        let list = t
            .quiet("xfconf-query", ["-c", "xfce4-desktop", "-l"])
            .unwrap_or_default();
        for p in list.lines().map(str::trim) {
            if p.ends_with("last-image") {
                set("xfce4-desktop", p, &["-s", &picture.to_string_lossy()]);
            } else if p.ends_with("image-style") {
                // 5: zoomed
                set("xfce4-desktop", p, &["-t", "int", "-s", "5"]);
            }
        }
        let _ = t.quiet("xfdesktop", ["--reload"]);
    }
    std::fs::remove_file(setup::first_run_entry(t)).context("finish first start")
}
