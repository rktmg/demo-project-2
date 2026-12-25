// SPDX-License-Identifier: GPL-3.0-only
//! Persistent settings, stored as one JSON file, plus a one-time import of the preferences
//! written by the Flutter/Kotlin release.
#![forbid(unsafe_code)]

mod legacy;

use droiddesk_core::{fsutil, DesktopEnv, Distro, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputMode {
    #[default]
    Trackpad,
    /// Taps click where the finger lands.
    Touchscreen,
    /// Fingers are forwarded as XInput touches.
    Direct,
}

impl InputMode {
    pub fn next(self) -> Self {
        match self {
            Self::Trackpad => Self::Touchscreen,
            Self::Touchscreen => Self::Direct,
            Self::Direct => Self::Trackpad,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Trackpad => "Trackpad",
            Self::Touchscreen => "Touchscreen",
            Self::Direct => "Direct touch",
        }
    }
}

/// User's answer to "use root?" during setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RootPreference {
    /// Use the chroot runtime whenever `su` grants access (behaviour of earlier releases).
    #[default]
    Auto,
    /// The user declined root; never call `su`.
    Never,
}

pub const DEFAULT_DISPLAY_SCALE: u32 = 150;
pub const MAX_DOCK_APPS: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeMode,
    pub auto_start_desktop: bool,
    pub root: RootPreference,
    pub desktop: DesktopEnv,
    pub distro: Distro,
    pub input_mode: InputMode,
    /// Desktop pixels are the phone's pixels divided by this percentage.
    pub display_scale: u32,
    /// Packages installed through the app store, listed under "Installed".
    pub store_packages: BTreeSet<String>,
    /// `None` until the user edits the dock; then exactly what they chose, even if empty.
    pub dock_packages: Option<Vec<String>>,
    /// Milliseconds since the Unix epoch.
    pub update_last_check: u64,
    pub update_skipped_tag: Option<String>,
    pub legacy_imported: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::default(),
            auto_start_desktop: false,
            root: RootPreference::default(),
            desktop: DesktopEnv::default(),
            distro: Distro::default(),
            input_mode: InputMode::default(),
            display_scale: DEFAULT_DISPLAY_SCALE,
            store_packages: BTreeSet::new(),
            dock_packages: None,
            update_last_check: 0,
            update_skipped_tag: None,
            legacy_imported: false,
        }
    }
}

impl Settings {
    fn sanitized(mut self) -> Self {
        self.display_scale = self.display_scale.clamp(100, 300);
        if let Some(dock) = &mut self.dock_packages {
            dock.truncate(MAX_DOCK_APPS);
        }
        self
    }
}

/// Thread-safe handle; every change is written to disk before `update` returns.
#[derive(Clone)]
pub struct SettingsStore {
    path: PathBuf,
    current: Arc<Mutex<Settings>>,
}

impl SettingsStore {
    /// Loads settings. A damaged file is kept aside instead of being overwritten.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let settings = match std::fs::read(&path) {
            Ok(data) => serde_json::from_slice::<Settings>(&data).unwrap_or_else(|e| {
                log::error!("settings are unreadable ({e}); starting with defaults");
                let _ = std::fs::rename(&path, path.with_extension("json.damaged"));
                Settings::default()
            }),
            Err(_) => Settings::default(),
        };
        Self {
            path,
            current: Arc::new(Mutex::new(settings.sanitized())),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Settings> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self) -> Settings {
        self.lock().clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings> {
        let mut guard = self.lock();
        let mut next = guard.clone();
        change(&mut next);
        let next = next.sanitized();
        if next != *guard {
            let json = serde_json::to_vec_pretty(&next)
                .map_err(|e| droiddesk_core::Error::other(e.to_string()))?;
            fsutil::write_atomic(&self.path, &json)?;
            *guard = next.clone();
        }
        Ok(next)
    }

    /// Imports `shared_prefs/*.xml` from the previous release exactly once.
    pub fn import_legacy(&self, shared_prefs: &Path) -> Result<Settings> {
        if self.lock().legacy_imported {
            return Ok(self.get());
        }
        let legacy = legacy::read(shared_prefs);
        self.update(|s| {
            legacy.apply(s);
            s.legacy_imported = true;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults_for_missing_fields() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("s.json");
        let store = SettingsStore::open(&file);
        store
            .update(|s| {
                s.theme = ThemeMode::Light;
                s.display_scale = 9999;
            })
            .unwrap();
        let again = SettingsStore::open(&file).get();
        assert_eq!((again.theme, again.display_scale), (ThemeMode::Light, 300));
        std::fs::write(&file, r#"{"theme":"system","unknown":1}"#).unwrap();
        let partial = SettingsStore::open(&file).get();
        assert_eq!(
            (partial.theme, partial.display_scale),
            (ThemeMode::System, DEFAULT_DISPLAY_SCALE)
        );
    }

    #[test]
    fn damaged_file_is_preserved() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("s.json");
        std::fs::write(&file, "{oops").unwrap();
        assert_eq!(SettingsStore::open(&file).get(), Settings::default());
        assert_eq!(
            std::fs::read_to_string(d.path().join("s.json.damaged")).unwrap(),
            "{oops"
        );
    }

    #[test]
    fn failed_write_keeps_the_old_value() {
        let store = SettingsStore::open("/proc/nope/s.json");
        assert!(store.update(|s| s.auto_start_desktop = true).is_err());
        assert!(!store.get().auto_start_desktop);
    }

    #[test]
    fn concurrent_updates_do_not_lose_changes() {
        let d = tempfile::tempdir().unwrap();
        let store = SettingsStore::open(d.path().join("s.json"));
        std::thread::scope(|scope| {
            for i in 0..8 {
                let store = store.clone();
                scope.spawn(move || {
                    store
                        .update(|s| {
                            s.store_packages.insert(format!("p{i}"));
                        })
                        .unwrap()
                });
            }
        });
        assert_eq!(
            SettingsStore::open(d.path().join("s.json"))
                .get()
                .store_packages
                .len(),
            8
        );
    }

    #[test]
    fn legacy_import_runs_once() {
        let d = tempfile::tempdir().unwrap();
        let prefs = d.path().join("shared_prefs");
        std::fs::create_dir(&prefs).unwrap();
        std::fs::write(prefs.join("FlutterSharedPreferences.xml"), r#"<?xml version='1.0' encoding='utf-8' standalone='yes' ?>
<map><string name="flutter.theme_mode">light</string><boolean name="flutter.autoStartDesktop" value="true" />
<long name="flutter.update_last_check" value="1767225600000" /><string name="flutter.update_skipped_tag">v1.3.1</string></map>"#).unwrap();
        std::fs::write(
            prefs.join("package_store.xml"),
            r#"<map><set name="installed"><string>gimp</string><string>vlc</string></set></map>"#,
        )
        .unwrap();
        std::fs::write(
            prefs.join("desktop_integration.xml"),
            r#"<map><string name="dock_packages">com.android.chrome,org.x</string></map>"#,
        )
        .unwrap();
        std::fs::write(
            prefs.join("desktop_input.xml"),
            r#"<map><int name="mode" value="3" /></map>"#,
        )
        .unwrap();
        let store = SettingsStore::open(d.path().join("s.json"));
        let s = store.import_legacy(&prefs).unwrap();
        assert_eq!(
            (s.theme, s.auto_start_desktop, s.input_mode),
            (ThemeMode::Light, true, InputMode::Direct)
        );
        assert_eq!(s.update_last_check, 1767225600000);
        assert_eq!(s.update_skipped_tag.as_deref(), Some("v1.3.1"));
        assert!(s.store_packages.contains("gimp") && s.store_packages.len() == 2);
        assert_eq!(s.dock_packages.unwrap(), ["com.android.chrome", "org.x"]);
        store.update(|s| s.theme = ThemeMode::Dark).unwrap();
        assert_eq!(store.import_legacy(&prefs).unwrap().theme, ThemeMode::Dark);
    }
}
