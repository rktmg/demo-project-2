// SPDX-License-Identifier: GPL-3.0-only
//! Installs the desktop in Termux. Every step can be repeated safely.
use crate::container;
use crate::context::{ask, ask_yes, choose, Choices, Container, Termux, Vnc};
use droiddesk_core::{fsutil, DesktopEnv, Error, IoContext, Result};
use droiddesk_linux::{desktop_entry::DesktopEntry, xfce};
use droiddesk_process::{self as process, CommandSpec};
use std::path::PathBuf;

const WALLPAPER: &[u8] = include_bytes!("../../../assets/sunset-wave-wallpaper.jpg");

#[derive(Debug, Default, PartialEq)]
pub struct Options {
    desktop: Option<DesktopEnv>,
    container: Option<Container>,
    user: Option<String>,
    vnc: Option<bool>,
    yes: bool,
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Self> {
        let mut o = Self::default();
        let mut args = args.iter();
        while let Some(a) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| Error::Invalid(format!("{a} needs a value")))
            };
            match a.as_str() {
                "--desktop" => {
                    let v = value()?;
                    let id = if v == "xfce" { "xfce4" } else { v };
                    o.desktop = Some(
                        DesktopEnv::from_id(id)
                            .ok_or_else(|| Error::Invalid(format!("unknown desktop: {v}")))?,
                    );
                }
                "--container" => {
                    let v = value()?;
                    o.container = Some(
                        Container::from_id(v)
                            .ok_or_else(|| Error::Invalid(format!("unknown container: {v}")))?,
                    );
                }
                "--user" => o.user = Some(valid_user(value()?)?),
                "--vnc" => o.vnc = Some(true),
                "--no-vnc" => o.vnc = Some(false),
                "--yes" | "-y" => o.yes = true,
                _ => return Err(Error::Invalid(format!("unknown option: {a}"))),
            }
        }
        Ok(o)
    }
}

/// Same rule as Debian's `useradd`.
fn valid_user(name: &str) -> Result<String> {
    let ok = name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'));
    if ok {
        Ok(name.to_owned())
    } else {
        Err(Error::Invalid(format!("not a valid user name: {name}")))
    }
}

pub fn run(t: &Termux, o: Options) -> Result<()> {
    let choices = questions(t, &o)?;
    let want_vnc = o.vnc;
    let mut failed = vec![];

    println!("\nUpdating packages");
    t.step("Package lists", &apt(t, &["update"]))?;
    t.step("Installed packages", &apt(t, &["upgrade", "-y"]))?;

    println!("\nDesktop");
    // Without the repositories and the desktop itself nothing else makes sense.
    for p in ["x11-repo", "tur-repo"] {
        install(t, p)?;
    }
    // The package lists of the two repositories just added.
    t.step("Package lists", &apt(t, &["update"]))?;
    install(t, "termux-x11-nightly")?;
    let (main, extra) = desktop_packages(choices.desktop);
    install(t, main)?;
    let gpu = gpu_packages(&gpu_vendor());
    let apps = [
        "xorg-xrandr",
        "pulseaudio",
        "firefox",
        "git",
        "wget",
        "curl",
        "imagemagick",
        "nodejs",
        "openssh",
        "neofetch",
        "htop",
        "code-oss",
        "python",
        "python-pip",
    ];
    for p in extra.iter().chain(&gpu).chain(&apps) {
        if install(t, p).is_err() {
            failed.push(*p);
        }
    }
    install_self(t)?;
    t.save(&choices)?;

    if let Some(name) = choices.container.alias() {
        println!("\nContainer ({name})");
        if let Err(e) = container::install(t, &choices) {
            println!("  [!] {e}");
            failed.push("container");
        }
    }

    println!("\nSettings");
    if choices.desktop == DesktopEnv::Xfce4 {
        xfce::install_termux_theme(&t.home)?;
        fsutil::write(&wallpaper(t), WALLPAPER)?;
        // Panels exist only once XFCE runs, so this part waits for the first start.
        DesktopEntry::application(
            "DroidDesk first start",
            &format!("{} first-run", t.own_binary().display()),
        )
        .with("NoDisplay", "true")
        .write(&first_run_entry(t))?;
    }
    shortcuts(t, &choices)?;
    println!("  [+] Theme and shortcuts");

    let mut choices = choices;
    let vnc = match want_vnc {
        Some(v) => v,
        None if o.yes => false,
        None => ask_yes("\nAdd VNC, to see the desktop on another device?", false)?,
    };
    if vnc {
        choices.vnc = Some(setup_vnc(t, o.yes)?);
        t.save(&choices)?;
    }
    finish(&choices, &failed);
    Ok(())
}

fn questions(t: &Termux, o: &Options) -> Result<Choices> {
    let prop = |name: &str| {
        process::capture(&CommandSpec::new("/system/bin/getprop").arg(name))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    println!(
        "Phone:    {} {}",
        prop("ro.product.brand"),
        prop("ro.product.model")
    );
    println!("Android:  {}", prop("ro.build.version.release"));
    println!("Graphics: {}", droiddesk_gpu::vendor_label(&gpu_vendor()));
    let old = t.choices();
    let desktop = match o.desktop {
        Some(d) => d,
        None if o.yes => old.desktop,
        None => choose(
            "Which desktop?",
            &[
                (DesktopEnv::Xfce4, "XFCE (recommended)"),
                (DesktopEnv::Lxqt, "LXQt, very light"),
                (DesktopEnv::Mate, "MATE, classic"),
                (DesktopEnv::Kde, "KDE Plasma, needs a fast phone"),
            ],
        )?,
    };
    let container = match o.container {
        Some(c) => c,
        None if o.yes => old.container,
        None => choose(
            "A second Linux inside, for programs Termux does not have?",
            &[
                (Container::Ubuntu, "Ubuntu (recommended)"),
                (Container::Debian, "Debian"),
                (Container::Kali, "Kali"),
                (Container::None, "None"),
            ],
        )?,
    };
    let user = o
        .user
        .clone()
        .or(Some(old.user).filter(|u| !u.is_empty()))
        .unwrap_or_else(|| "root".into());
    Ok(Choices {
        desktop,
        container,
        user,
        vnc: old.vnc,
    })
}

fn gpu_vendor() -> String {
    process::capture(&CommandSpec::new("/system/bin/getprop").arg("ro.hardware.egl"))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn apt(t: &Termux, args: &[&str]) -> CommandSpec {
    t.command("apt-get")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .args(["-q", "-o", "Dpkg::Options::=--force-confold"])
        .args(args.iter().copied())
}

fn install(t: &Termux, package: &str) -> Result<()> {
    t.step(package, &apt(t, &["install", "-y", package]))
}

/// The package that brings the desktop, and useful companions.
fn desktop_packages(d: DesktopEnv) -> (&'static str, &'static [&'static str]) {
    match d {
        DesktopEnv::Xfce4 => (
            "xfce4",
            &[
                "xfce4-terminal",
                "xfce4-whiskermenu-plugin",
                "xfce4-notifyd",
                "thunar",
                "mousepad",
            ],
        ),
        DesktopEnv::Lxqt => ("lxqt", &["qterminal", "pcmanfm-qt", "featherpad"]),
        DesktopEnv::Mate => ("mate", &["mate-tweak", "mate-terminal"]),
        DesktopEnv::Kde => ("plasma-desktop", &["konsole", "dolphin"]),
    }
}

fn gpu_packages(vendor: &str) -> Vec<&'static str> {
    // Contains Zink. TUR's old `mesa-zink` would replace it, and take away what needs a newer
    // one, such as KWin.
    let mut out = vec!["mesa"];
    if vendor.contains("adreno") {
        out.push("mesa-vulkan-icd-freedreno");
    }
    out.push("vulkan-loader-android");
    out
}

pub fn wallpaper(t: &Termux) -> PathBuf {
    t.home.join(".config/linux-wallpaper.jpg")
}

pub fn first_run_entry(t: &Termux) -> PathBuf {
    t.home.join(".config/autostart/xfce-first-run.desktop")
}

/// Copies this program to where the desktop's menu entries expect it.
fn install_self(t: &Termux) -> Result<()> {
    let own = std::env::current_exe().context("find own program")?;
    let target = t.own_binary();
    if own == target {
        return Ok(());
    }
    let new = target.with_extension("new");
    std::fs::copy(&own, &new).context(format!("copy to {}", new.display()))?;
    fsutil::set_mode(&new, 0o700)?;
    std::fs::rename(&new, &target).context("install droiddesk")
}

fn shortcuts(t: &Termux, c: &Choices) -> Result<()> {
    let own = t.own_binary();
    let files = match c.desktop {
        DesktopEnv::Xfce4 => "thunar",
        DesktopEnv::Lxqt => "pcmanfm-qt",
        DesktopEnv::Mate => "caja",
        DesktopEnv::Kde => "dolphin",
    };
    let term = c.desktop.terminal();
    let mut list = vec![
        ("Firefox", "firefox".to_owned(), "firefox"),
        ("Files", files.to_owned(), "folder"),
        ("Terminal", term.to_owned(), "utilities-terminal"),
    ];
    if c.container != Container::None {
        list.push((
            "Linux Container",
            format!("{term} -e \"{} shell\"", own.display()),
            "system-run",
        ));
    }
    for (name, exec, icon) in list {
        let file = t
            .home
            .join("Desktop")
            .join(format!("{}.desktop", name.replace(' ', "-")));
        DesktopEntry::application(name, &exec)
            .with("Icon", icon)
            .write(&file)?;
        // Desktops only start files that are marked as programs.
        fsutil::set_mode(&file, 0o755)?;
    }
    Ok(())
}

fn random_password() -> Result<String> {
    use std::io::Read;
    // No look-alikes: this gets typed on another device. VNC uses the first 8 characters.
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 8];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .context("random numbers")?;
    Ok(bytes
        .iter()
        .map(|b| LETTERS[usize::from(b % 32)] as char)
        .collect())
}

fn valid_geometry(text: &str) -> bool {
    text.split_once('x').is_some_and(|(w, h)| {
        [w, h]
            .iter()
            .all(|v| v.parse::<u32>().is_ok_and(|v| (200..=8192).contains(&v)))
    })
}

fn setup_vnc(t: &Termux, defaults: bool) -> Result<Vnc> {
    install(t, "tigervnc")?;
    let generated = random_password()?;
    let (password, geometry, network) = if defaults {
        (generated.clone(), "1280x720".to_owned(), false)
    } else {
        let password = ask("VNC password, 6 to 8 characters", &generated)?;
        let geometry = ask("Resolution", "1280x720")?;
        println!("A Raspberry Pi or computer on the USB cable counts as another device.");
        (
            password,
            geometry,
            ask_yes("May other devices connect?", true)?,
        )
    };
    if !(6..=8).contains(&password.len()) {
        return Err(Error::Invalid(
            "the VNC password must have 6 to 8 characters".into(),
        ));
    }
    if !valid_geometry(&geometry) {
        return Err(Error::Invalid(format!("not a resolution: {geometry}")));
    }
    let hashed = {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new(t.prefix.join("bin/vncpasswd"))
            .arg("-f")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("start vncpasswd")?;
        if let Some(mut stdin) = child.stdin.take() {
            writeln!(stdin, "{password}").context("vncpasswd")?;
        }
        let out = child.wait_with_output().context("vncpasswd")?;
        if !out.status.success() || out.stdout.len() < 8 {
            return Err(Error::other("vncpasswd did not accept the password"));
        }
        out.stdout
    };
    let dir = t.home.join(".vnc");
    std::fs::create_dir_all(&dir).context("create ~/.vnc")?;
    fsutil::set_mode(&dir, 0o700)?;
    let file = dir.join("passwd");
    fsutil::write(&file, hashed)?;
    fsutil::set_mode(&file, 0o600)?;
    let startup = dir.join("xstartup");
    fsutil::remove_any(&startup)?;
    std::os::unix::fs::symlink(t.own_binary(), &startup).context("link xstartup")?;
    if password == generated {
        println!("  VNC password: {password}");
    }
    Ok(Vnc { geometry, network })
}

fn finish(c: &Choices, failed: &[&str]) {
    println!("\n{} is ready.\n", c.desktop.label());
    println!("  droiddesk start   then open the Termux:X11 app");
    if c.vnc.is_some() {
        println!("  droiddesk vnc     for a VNC viewer");
    }
    if c.container != Container::None {
        println!("  droiddesk shell   the container");
        println!("  droiddesk sync    after installing apps in the container");
    }
    println!("  droiddesk stop");
    if !failed.is_empty() {
        println!(
            "\nNot installed: {}. Run setup again to retry.",
            failed.join(", ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Options> {
        Options::parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn options() {
        let o = parse("--desktop xfce --container kali --user me --vnc -y").unwrap();
        assert_eq!(
            o,
            Options {
                desktop: Some(DesktopEnv::Xfce4),
                container: Some(Container::Kali),
                user: Some("me".into()),
                vnc: Some(true),
                yes: true
            }
        );
        for bad in [
            "--desktop gnome",
            "--desktop",
            "--user Root!",
            "--user -x",
            "extra",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn passwords_and_sizes() {
        let (a, b) = (random_password().unwrap(), random_password().unwrap());
        assert_eq!(a.len(), 8);
        assert_ne!(a, b);
        assert!(valid_geometry("1280x720"));
        for bad in ["1280", "x", "1280x", "99999x1", "1280x720 -x"] {
            assert!(!valid_geometry(bad), "{bad}");
        }
    }

    #[test]
    fn turnip_only_for_adreno() {
        assert!(gpu_packages("adreno").contains(&"mesa-vulkan-icd-freedreno"));
        assert!(!gpu_packages("mali").contains(&"mesa-vulkan-icd-freedreno"));
    }
}
