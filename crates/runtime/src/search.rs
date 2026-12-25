// SPDX-License-Identifier: GPL-3.0-only
//! Search over Android apps, Linux apps, folders and settings.
use droiddesk_linux::desktop_entry::{self, DesktopEntry};
use droiddesk_linux::launchers::AndroidApp;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Android(String),
    /// Desktop-file id.
    Linux(String),
    /// Folder below the Linux home; empty for the home itself.
    Folder(&'static str),
    Setting(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub subtitle: String,
    pub target: Target,
}

const SHORTCUTS: &[(&str, &str, Target)] = &[
    ("Home folder", "Your Linux files", Target::Folder("")),
    ("Downloads", "Downloaded files", Target::Folder("Downloads")),
    ("Documents", "Documents folder", Target::Folder("Documents")),
    ("Pictures", "Pictures folder", Target::Folder("Pictures")),
    (
        "Wi-Fi settings",
        "Manage Android networks",
        Target::Setting("wifi"),
    ),
    (
        "Bluetooth settings",
        "Manage Android devices",
        Target::Setting("bluetooth"),
    ),
    (
        "Display settings",
        "Brightness and screen",
        Target::Setting("display"),
    ),
    (
        "Sound settings",
        "Volume and audio",
        Target::Setting("sound"),
    ),
    (
        "Hotspot settings",
        "Share mobile internet",
        Target::Setting("hotspot"),
    ),
    (
        "Battery saver",
        "Android power settings",
        Target::Setting("battery"),
    ),
];

/// `linux_dirs` are the `applications` directories of the active userspace.
pub fn search(query: &str, apps: &[AndroidApp], linux_dirs: &[PathBuf], limit: usize) -> Vec<Item> {
    let needle = query.trim().to_lowercase();
    let hit = |parts: &[&str]| {
        needle.is_empty() || parts.iter().any(|p| p.to_lowercase().contains(&needle))
    };
    let mut out: Vec<Item> = apps
        .iter()
        .filter(|a| hit(&[&a.label, &a.package]))
        .map(|a| Item {
            label: a.label.clone(),
            subtitle: "Android app".into(),
            target: Target::Android(a.package.clone()),
        })
        .collect();
    let mut seen = HashSet::new();
    for file in linux_dirs.iter().flat_map(|d| desktop_entry::list(d)) {
        let ours = file
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == "droiddesk-android" || n == "droiddesk-tools");
        let Some(id) = file.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        if ours || !droiddesk_security::is_safe_icon_name(&id) || !seen.insert(id.clone()) {
            continue;
        }
        let Some(entry) = DesktopEntry::read(&file).filter(|e| !e.is_hidden()) else {
            continue;
        };
        let Some(name) = entry.get("Name") else {
            continue;
        };
        let comment = entry.get("Comment").unwrap_or_default();
        if hit(&[name, comment, entry.get("Keywords").unwrap_or_default()]) {
            let subtitle = if comment.is_empty() {
                "Linux app"
            } else {
                comment
            };
            out.push(Item {
                label: name.into(),
                subtitle: subtitle.into(),
                target: Target::Linux(id),
            });
        }
    }
    out.extend(
        SHORTCUTS
            .iter()
            .filter(|(l, s, _)| hit(&[l, s]))
            .map(|(l, s, t)| Item {
                label: (*l).into(),
                subtitle: (*s).into(),
                target: t.clone(),
            }),
    );
    out.sort_by_key(|i| (i.label.to_lowercase(), i.subtitle.clone()));
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use droiddesk_core::fsutil::write;

    #[test]
    fn finds_all_kinds_once() {
        let d = tempfile::tempdir().unwrap();
        let (sys, home) = (d.path().join("sys"), d.path().join("home"));
        write(
            &sys.join("gimp.desktop"),
            "[Desktop Entry]\nName=GIMP\nComment=Image editor\n",
        )
        .unwrap();
        write(
            &home.join("gimp.desktop"),
            "[Desktop Entry]\nName=GIMP copy\n",
        )
        .unwrap();
        write(
            &home.join("droiddesk-android/com.x.desktop"),
            "[Desktop Entry]\nName=Dup\n",
        )
        .unwrap();
        write(
            &sys.join("hid.desktop"),
            "[Desktop Entry]\nName=Image hidden\nNoDisplay=true\n",
        )
        .unwrap();
        let apps = [AndroidApp {
            package: "com.photos".into(),
            label: "Image gallery".into(),
        }];
        let dirs = [sys, home];
        let labels = |q| {
            search(q, &apps, &dirs, 80)
                .into_iter()
                .map(|i| i.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels("image"), ["GIMP", "Image gallery"]);
        assert_eq!(labels("wi-fi"), ["Wi-Fi settings"]);
        assert_eq!(labels("").len(), 2 + SHORTCUTS.len());
        assert_eq!(search("", &apps, &dirs, 3).len(), 3);
    }
}
