// SPDX-License-Identifier: GPL-3.0-only
//! Shows applications installed inside a PRoot container in the desktop's own menu.
use crate::desktop_entry::{self, exec_args, DesktopEntry};
use droiddesk_core::{fsutil, Error, IoContext, Result};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

pub const BRIDGE_DIR: &str = ".local/share/applications/proot-bridge";
const PREFIX: &str = "proot-";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub synced: usize,
    pub removed: usize,
}

/// Mirrors every visible entry of `rootfs` into `home`. `exec` builds the command that starts
/// an application by its desktop-file id.
pub fn sync(rootfs: &Path, home: &Path, exec: impl Fn(&str) -> String) -> Result<SyncReport> {
    let target = home.join(BRIDGE_DIR);
    fs::create_dir_all(&target).context(format!("create {}", target.display()))?;
    let mut wanted = BTreeSet::new();
    let mut report = SyncReport::default();
    for file in desktop_entry::list(&rootfs.join("usr/share/applications")) {
        let Some(id) = file
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| droiddesk_security::is_safe_icon_name(s))
        else {
            continue;
        };
        let Some(mut entry) = DesktopEntry::read(&file) else {
            continue;
        };
        if entry.is_hidden() || entry.get("Exec").is_none_or(str::is_empty) {
            continue;
        }
        let name = entry.get("Name").unwrap_or(id).to_owned();
        if !name.starts_with("[P]") {
            entry.set("Name", &format!("[P] {name}"));
        }
        entry.set("Exec", &exec(id));
        // TryExec names a program that only exists inside the container.
        for key in ["TryExec", "NoDisplay", "Hidden", "DBusActivatable"] {
            entry.remove(key);
        }
        let out = format!("{PREFIX}{id}.desktop");
        entry.write(&target.join(&out))?;
        wanted.insert(out);
        report.synced += 1;
    }
    for old in fs::read_dir(&target)
        .context("list menu entries")?
        .flatten()
    {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.starts_with(PREFIX) && !wanted.contains(&name) {
            fsutil::remove_any(&old.path())?;
            report.removed += 1;
        }
    }
    Ok(report)
}

/// Program, arguments and extra environment for one container application.
#[derive(Debug, PartialEq)]
pub struct AppCommand {
    pub args: Vec<String>,
    pub env: Vec<(&'static str, &'static str)>,
}

pub fn app_command(rootfs: &Path, id: &str) -> Result<AppCommand> {
    if !droiddesk_security::is_safe_icon_name(id) {
        return Err(Error::Invalid(format!("invalid application id: {id}")));
    }
    let file = rootfs
        .join("usr/share/applications")
        .join(format!("{id}.desktop"));
    let entry = DesktopEntry::read(&file)
        .ok_or_else(|| Error::NotReady(format!("{id} is not installed in the container")))?;
    let mut args = exec_args(entry.get("Exec").unwrap_or_default());
    if args.is_empty() {
        return Err(Error::Invalid(format!("{id} has no command")));
    }
    let lower = id.to_lowercase();
    let mut env = vec![
        ("DISPLAY", ":0"),
        ("XDG_RUNTIME_DIR", "/tmp"),
        ("MESA_NO_ERROR", "1"),
    ];
    if lower.contains("libreoffice") || lower.contains("soffice") {
        args.extend(["--norestore".into(), "--nofirststartwizard".into()]);
    }
    if lower.contains("blender") {
        let vulkan = rootfs.join("usr/lib/aarch64-linux-gnu/libvulkan.so.1");
        if fsutil::lexists(&vulkan) {
            env.extend([
                ("GALLIUM_DRIVER", "zink"),
                ("MESA_GL_VERSION_OVERRIDE", "4.6"),
            ]);
        } else {
            env.extend([
                ("LIBGL_ALWAYS_SOFTWARE", "1"),
                ("GALLIUM_DRIVER", "llvmpipe"),
                ("MESA_GL_VERSION_OVERRIDE", "4.5"),
            ]);
        }
    }
    Ok(AppCommand { args, env })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(root: &Path, id: &str, body: &str) {
        fsutil::write(
            &root.join(format!("usr/share/applications/{id}.desktop")),
            format!("[Desktop Entry]\n{body}\n"),
        )
        .unwrap();
    }

    #[test]
    fn menu_follows_the_container() {
        let d = tempfile::tempdir().unwrap();
        let (root, home) = (d.path().join("root"), d.path().join("home"));
        app(
            &root,
            "wireshark",
            "Name=Wireshark\nExec=wireshark %f\nTryExec=wireshark",
        );
        app(&root, "hidden", "Name=H\nExec=h\nNoDisplay=true");
        app(&root, "gone", "Name=G\nExec=g");
        let exec = |id: &str| format!("droiddesk run-app ubuntu {id}");
        assert_eq!(
            sync(&root, &home, exec).unwrap(),
            SyncReport {
                synced: 2,
                removed: 0
            }
        );
        fs::remove_file(root.join("usr/share/applications/gone.desktop")).unwrap();
        fsutil::write(&home.join(BRIDGE_DIR).join("mine.desktop"), "keep").unwrap();
        assert_eq!(
            sync(&root, &home, exec).unwrap(),
            SyncReport {
                synced: 1,
                removed: 1
            }
        );
        let e = DesktopEntry::read(&home.join(BRIDGE_DIR).join("proot-wireshark.desktop")).unwrap();
        assert_eq!(
            (e.get("Name"), e.get("Exec"), e.get("TryExec")),
            (
                Some("[P] Wireshark"),
                Some("droiddesk run-app ubuntu wireshark"),
                None
            )
        );
        assert!(home.join(BRIDGE_DIR).join("mine.desktop").exists());
    }

    #[test]
    fn application_specific_flags() {
        let d = tempfile::tempdir().unwrap();
        app(
            d.path(),
            "libreoffice-writer",
            "Exec=libreoffice --writer %U",
        );
        app(d.path(), "blender", "Exec=blender %f");
        assert_eq!(
            app_command(d.path(), "libreoffice-writer").unwrap().args,
            [
                "libreoffice",
                "--writer",
                "--norestore",
                "--nofirststartwizard"
            ]
        );
        assert!(app_command(d.path(), "blender")
            .unwrap()
            .env
            .contains(&("GALLIUM_DRIVER", "llvmpipe")));
        fsutil::write(
            &d.path().join("usr/lib/aarch64-linux-gnu/libvulkan.so.1"),
            "",
        )
        .unwrap();
        assert!(app_command(d.path(), "blender")
            .unwrap()
            .env
            .contains(&("GALLIUM_DRIVER", "zink")));
        assert!(app_command(d.path(), "../../etc/passwd").is_err());
        assert!(app_command(d.path(), "nope").is_err());
    }
}
