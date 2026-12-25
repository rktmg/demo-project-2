// SPDX-License-Identifier: GPL-3.0-only
//! Android apps and settings as entries of the Linux menu and dock.
use crate::desktop_entry::{exec_args, exec_quote, DesktopEntry};
use droiddesk_core::{fsutil, DesktopEnv, IoContext, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub const APPS_DIR: &str = ".local/share/applications/droiddesk-android";
pub const TOOLS_DIR: &str = ".local/share/applications/droiddesk-tools";
const ICONS_DIR: &str = ".local/share/icons/droiddesk-android";
const PANEL_XML: &str = ".config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml";
/// Panel plugin ids reserved for Android dock launchers.
const DOCK_IDS: std::ops::RangeInclusive<usize> = 30..=37;

const SETTINGS: &[(&str, &str, &str)] = &[
    ("wifi", "Wi-Fi settings", "network-wireless"),
    ("bluetooth", "Bluetooth settings", "bluetooth"),
    ("display", "Display and brightness", "video-display"),
    ("sound", "Sound and volume", "audio-volume-high"),
    ("hotspot", "Mobile hotspot", "network-transmit-receive"),
    ("battery", "Battery saver", "battery"),
];
const FOLDERS: &[(&str, &str, &str)] = &[
    ("home", "Home folder", ""),
    ("downloads", "Downloads", "Downloads"),
    ("documents", "Documents", "Documents"),
    ("pictures", "Pictures", "Pictures"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct AndroidApp {
    pub package: String,
    pub label: String,
}

/// Where the desktop's files are, seen from outside and from inside the session.
pub struct SessionHome<'a> {
    pub host: &'a Path,
    pub inside: &'a str,
    /// Launch client as the session sees it.
    pub launcher: &'a str,
    pub desktop: DesktopEnv,
}

fn safe_name(package: &str) -> String {
    package
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_.-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn dock_file(package: &str) -> String {
    format!("droiddesk-android-{}.desktop", safe_name(package))
}

fn fresh_dir(dir: PathBuf) -> Result<PathBuf> {
    fsutil::remove_any(&dir)?;
    fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
    Ok(dir)
}

/// Rewrites every launcher. `icon` returns PNG data for a package.
pub fn sync(
    home: &SessionHome,
    apps: &[AndroidApp],
    dock: &[String],
    mut icon: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<()> {
    let apps_dir = fresh_dir(home.host.join(APPS_DIR))?;
    let icons_dir = fresh_dir(home.host.join(ICONS_DIR))?;
    for app in apps
        .iter()
        .filter(|a| droiddesk_security::is_safe_android_package(&a.package))
    {
        let name = safe_name(&app.package);
        let icon = match icon(&app.package) {
            Some(png) => {
                fsutil::write(&icons_dir.join(format!("{name}.png")), png)?;
                format!("{}/{ICONS_DIR}/{name}.png", home.inside)
            }
            None => "applications-other".into(),
        };
        DesktopEntry::application(
            &app.label,
            &format!("{} {}", exec_quote(home.launcher), app.package),
        )
        .with("Version", "1.0")
        .with("Comment", &format!("Open Android app: {}", app.package))
        .with("Icon", &icon)
        .with("Terminal", "false")
        .with("Categories", "Utility;")
        .with("StartupNotify", "false")
        .write(&apps_dir.join(format!("{name}.desktop")))?;
    }
    sync_tools(home)?;
    // The other desktops keep their own panel; the apps are in their menus.
    if home.desktop == DesktopEnv::Xfce4 {
        sync_dock(home.host, apps, dock)
    } else {
        Ok(())
    }
}

fn sync_tools(home: &SessionHome) -> Result<()> {
    let dir = fresh_dir(home.host.join(TOOLS_DIR))?;
    for (id, label, folder) in FOLDERS {
        let path = if folder.is_empty() {
            home.inside.to_owned()
        } else {
            format!("{}/{folder}", home.inside)
        };
        let host = home.host.join(folder);
        fs::create_dir_all(&host).context(format!("create {}", host.display()))?;
        DesktopEntry::application(
            label,
            &format!("{} {}", home.desktop.file_manager(), exec_quote(&path)),
        )
        .with("Comment", &format!("Open {label} in Linux Files"))
        .with("Icon", "folder")
        .with("Terminal", "false")
        .with("Categories", "Utility;FileManager;")
        .with("Keywords", &format!("files;folder;search;{id};"))
        .write(&dir.join(format!("droiddesk-folder-{id}.desktop")))?;
    }
    for (id, label, icon) in SETTINGS {
        DesktopEntry::application(label, &format!("{} action:{id}", exec_quote(home.launcher)))
            .with("Comment", &format!("Open Android {label}"))
            .with("Icon", icon)
            .with("Terminal", "false")
            .with("Categories", "Settings;System;")
            .with("Keywords", &format!("phone;android;control center;{id};"))
            .write(&dir.join(format!("droiddesk-setting-{id}.desktop")))?;
    }
    Ok(())
}

/// (plugin id, launcher file) for pinned apps that are still installed.
fn dock_entries(apps: &[AndroidApp], dock: &[String]) -> Vec<(usize, String, String)> {
    DOCK_IDS
        .zip(
            dock.iter()
                .filter(|p| apps.iter().any(|a| a.package == **p)),
        )
        .map(|(id, package)| (id, safe_name(package), dock_file(package)))
        .collect()
}

fn sync_dock(home: &Path, apps: &[AndroidApp], dock: &[String]) -> Result<()> {
    let entries = dock_entries(apps, dock);
    for id in DOCK_IDS {
        fsutil::remove_any(&home.join(format!(".config/xfce4/panel/launcher-{id}")))?;
    }
    for (id, name, file) in &entries {
        let source = home.join(APPS_DIR).join(format!("{name}.desktop"));
        let data = fs::read(&source).context(format!("read {}", source.display()))?;
        fsutil::write(
            &home.join(format!(".config/xfce4/panel/launcher-{id}/{file}")),
            data,
        )?;
    }
    let panel = home.join(PANEL_XML);
    if let Ok(xml) = fs::read_to_string(&panel) {
        fsutil::write_atomic(&panel, dock_xml(&xml, &entries).as_bytes())?;
    }
    Ok(())
}

/// Replaces all dock launchers in the panel configuration.
///
/// xfconfd rewrites this file and drops comments, so stale launchers are recognised by id. The
/// new ones go before plugin 24, the expanding separator at the end of the dock.
fn dock_xml(xml: &str, entries: &[(usize, String, String)]) -> String {
    let mut out = String::with_capacity(xml.len() + 1024);
    let mut skip_depth = 0usize;
    for line in xml.lines() {
        let t = line.trim();
        if skip_depth > 0 {
            if t.starts_with("<property") && !t.ends_with("/>") {
                skip_depth += 1;
            } else if t.starts_with("</property") {
                skip_depth -= 1;
            }
            continue;
        }
        if t.starts_with("<!-- DroidDesk Android dock") {
            continue;
        }
        if DOCK_IDS
            .into_iter()
            .any(|id| t == format!(r#"<value type="int" value="{id}"/>"#))
        {
            continue;
        }
        if DOCK_IDS
            .into_iter()
            .any(|id| t.starts_with(&format!(r#"<property name="plugin-{id}""#)))
        {
            skip_depth = usize::from(!t.ends_with("/>"));
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        if t == r#"<value type="int" value="24"/>"# {
            for (id, _, _) in entries {
                out.push_str(&format!("{indent}<value type=\"int\" value=\"{id}\"/>\n"));
            }
        }
        if t.starts_with(r#"<property name="plugin-24""#) {
            for (id, _, file) in entries {
                out.push_str(&format!(
                    "{indent}<property name=\"plugin-{id}\" type=\"string\" value=\"launcher\">\n{indent}  <property name=\"items\" type=\"array\">\n{indent}    <value type=\"string\" value=\"{file}\"/>\n{indent}  </property>\n{indent}</property>\n"
                ));
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Command of the menu entry `id`, looked up in `dirs`, for sessions without `gtk-launch`.
pub fn entry_command(dirs: &[PathBuf], id: &str, terminal: &str) -> Option<Vec<String>> {
    let file = format!("{id}.desktop");
    let path = dirs
        .iter()
        .flat_map(|d| crate::desktop_entry::list(d))
        .find(|p| p.file_name().is_some_and(|n| n == file.as_str()))?;
    let entry = DesktopEntry::read(&path)?;
    let mut args = exec_args(entry.get("Exec")?);
    if entry.get("Terminal") == Some("true") {
        args.splice(0..0, [terminal.to_owned(), "-e".into()]);
    }
    (!args.is_empty()).then_some(args)
}

/// `xfconf-query` calls that update a running panel; editing the file alone is not enough.
pub fn live_dock_commands(apps: &[AndroidApp], dock: &[String]) -> Vec<Vec<String>> {
    let entries = dock_entries(apps, dock);
    let query = |args: &[&str]| -> Vec<String> {
        ["xfconf-query", "-c", "xfce4-panel"]
            .iter()
            .chain(args)
            .map(|s| s.to_string())
            .collect()
    };
    let mut out: Vec<_> = DOCK_IDS
        .map(|id| query(&["-p", &format!("/plugins/plugin-{id}"), "-R", "-r"]))
        .collect();
    for (id, _, file) in &entries {
        out.push(query(&[
            "-p",
            &format!("/plugins/plugin-{id}"),
            "-n",
            "-t",
            "string",
            "-s",
            "launcher",
        ]));
        out.push(query(&[
            "-p",
            &format!("/plugins/plugin-{id}/items"),
            "-n",
            "-a",
            "-t",
            "string",
            "-s",
            file,
        ]));
    }
    // Last, so the panel only sees ids whose configuration already exists.
    let mut ids = query(&["-p", "/panels/panel-2/plugin-ids", "-a"]);
    for id in (20..=23).chain(entries.iter().map(|e| e.0)).chain([24]) {
        ids.extend(["-t".into(), "int".into(), "-s".into(), id.to_string()]);
    }
    out.push(ids);
    out
}

/// Puts XFCE's panels where they belong after the screen turned.
///
/// XFCE 4.18 hides a panel below a maximized window by moving it off the screen, and does not move it
/// again when the screen turns: the hidden dock then stands in the middle of the upright screen.
/// Setting the same way of hiding again makes the panel work out its place anew. A panel whose
/// owner turned hiding off is left alone.
pub const PLACE_PANELS: &str = "xfconf-query -c xfce4-panel -l | grep '/autohide-behavior$' | \
    while read -r p; do v=$(xfconf-query -c xfce4-panel -p \"$p\") && [ \"$v\" != 0 ] && \
    xfconf-query -c xfce4-panel -p \"$p\" -s 0 && xfconf-query -c xfce4-panel -p \"$p\" -s \"$v\"; done; true";

/// Programs built on Chromium refuse to run as root, which is the only user in the rooted
/// container, unless their sandbox is off.
const CHROMIUM_BASED: &[&str] = &[
    "code",
    "code-insiders",
    "codium",
    "cursor",
    "chromium",
    "chromium-browser",
    "google-chrome",
    "brave-browser",
    "microsoft-edge",
    "discord",
    "obsidian",
    "slack",
    "signal-desktop",
];

/// Menu entry for the root user that replaces the packaged one, if `id` needs that.
pub fn root_override(id: &str, packaged: &DesktopEntry) -> Option<DesktopEntry> {
    if !CHROMIUM_BASED.contains(&id) || packaged.get("Exec")?.contains("--no-sandbox") {
        return None;
    }
    let mut args = exec_args(packaged.get("Exec")?).into_iter();
    let mut exec = vec![exec_quote(&args.next()?), "--no-sandbox".into()];
    if id.starts_with("code") {
        // VS Code asks for this explicitly when run as root.
        exec.push("--user-data-dir=/root/.config/Code".into());
    }
    exec.extend(args.map(|a| exec_quote(&a)));
    exec.push("%U".into());
    let mut entry = packaged.clone();
    entry.set("Exec", &exec.join(" "));
    entry.remove("TryExec");
    entry.remove("DBusActivatable");
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(package: &str, label: &str) -> AndroidApp {
        AndroidApp {
            package: package.into(),
            label: label.into(),
        }
    }

    #[test]
    fn launchers_and_dock_are_written_and_stay_stable() {
        let d = tempfile::tempdir().unwrap();
        let home = SessionHome {
            host: d.path(),
            inside: "/root",
            launcher: "/usr/local/bin/droiddesk-launch",
            desktop: DesktopEnv::Xfce4,
        };
        crate::xfce::install(d.path(), "/w.jpg").unwrap();
        let apps = [
            app("com.android.chrome", "Chrome"),
            app("org.x", "X\nExec=evil"),
            app("bad;name", "Bad"),
        ];
        let dock = vec![
            "com.android.chrome".to_owned(),
            "gone.app".into(),
            "org.x".into(),
        ];
        let icon = |p: &str| (p == "org.x").then(|| b"PNG".to_vec());
        sync(&home, &apps, &dock, icon).unwrap();
        let panel = d.path().join(PANEL_XML);
        let first = fs::read_to_string(&panel).unwrap();
        sync(&home, &apps, &dock, icon).unwrap();
        assert_eq!(
            fs::read_to_string(&panel).unwrap(),
            first,
            "restarting must not duplicate dock icons"
        );
        let doc = roxmltree::Document::parse(&first).unwrap();
        let ids = |v: &str| {
            doc.descendants()
                .filter(|n| n.attribute("value") == Some(v) && n.has_tag_name("value"))
                .count()
        };
        assert_eq!((ids("30"), ids("31"), ids("32")), (1, 1, 0));
        let entry = DesktopEntry::read(&d.path().join(APPS_DIR).join("org.x.desktop")).unwrap();
        assert_eq!(
            entry.get("Exec"),
            Some("/usr/local/bin/droiddesk-launch org.x")
        );
        assert_eq!(
            entry.get("Icon"),
            Some("/root/.local/share/icons/droiddesk-android/org.x.png")
        );
        assert!(!d.path().join(APPS_DIR).join("bad_name.desktop").exists());
        assert!(d
            .path()
            .join(".config/xfce4/panel/launcher-31/droiddesk-android-org.x.desktop")
            .exists());
        // Unpinning removes the leftovers.
        sync(&home, &apps, &[], icon).unwrap();
        assert!(!fs::read_to_string(&panel).unwrap().contains("plugin-30"));
        assert!(!d.path().join(".config/xfce4/panel/launcher-30").exists());
        let tool = DesktopEntry::read(
            &d.path()
                .join(TOOLS_DIR)
                .join("droiddesk-setting-wifi.desktop"),
        )
        .unwrap();
        assert_eq!(
            tool.get("Exec"),
            Some("/usr/local/bin/droiddesk-launch action:wifi")
        );
    }

    #[test]
    fn cleans_up_a_panel_file_rewritten_by_xfconfd() {
        let xml = "<a>\n<value type=\"int\" value=\"30\"/>\n<value type=\"int\" value=\"24\"/>\n<property name=\"plugin-30\" type=\"string\" value=\"launcher\">\n  <property name=\"items\" type=\"array\">\n    <value type=\"string\" value=\"old\"/>\n  </property>\n</property>\n<property name=\"plugin-24\" type=\"string\" value=\"separator\"/>\n</a>\n";
        let out = dock_xml(xml, &[(30, "n".into(), "new.desktop".into())]);
        assert!(
            !out.contains("old")
                && out.matches("plugin-30").count() == 1
                && out.contains("new.desktop")
        );
        roxmltree::Document::parse(&out).unwrap();
        assert_eq!(dock_xml(&out, &[]), "<a>\n<value type=\"int\" value=\"24\"/>\n<property name=\"plugin-24\" type=\"string\" value=\"separator\"/>\n</a>\n");
    }

    #[test]
    fn live_update_sets_ids_last() {
        let apps = [app("a.b", "A")];
        let cmds = live_dock_commands(&apps, &["a.b".into()]);
        let last = cmds.last().unwrap().join(" ");
        assert!(last.ends_with("-s 23 -t int -s 30 -t int -s 24"), "{last}");
        assert!(cmds.iter().all(|c| c[0] == "xfconf-query"));
    }

    #[test]
    fn chromium_apps_start_as_root() {
        let code = DesktopEntry::application(
            "Visual Studio Code",
            "/usr/share/code/code --unity-launch %F",
        )
        .with("TryExec", "x");
        let e = root_override("code", &code).unwrap();
        assert_eq!(e.get("Exec"), Some("/usr/share/code/code --no-sandbox --user-data-dir=/root/.config/Code --unity-launch %U"));
        assert_eq!(e.get("TryExec"), None);
        assert!(root_override("code", &e).is_none(), "applied once");
        assert!(root_override("gimp", &code).is_none());
    }
}
