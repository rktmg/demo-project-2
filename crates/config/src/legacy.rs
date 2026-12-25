// SPDX-License-Identifier: GPL-3.0-only
//! Reader for Android `SharedPreferences` XML of DroidDesk 1.x.
use crate::{InputMode, Settings, ThemeMode};
use std::path::Path;

#[derive(Default)]
pub(crate) struct Legacy {
    theme: Option<ThemeMode>,
    auto_start: Option<bool>,
    last_check: Option<u64>,
    skipped_tag: Option<String>,
    packages: Vec<String>,
    dock: Option<Vec<String>>,
    input_mode: Option<InputMode>,
}

/// Calls `f` with (name, text-or-value attribute, child strings) of every preference.
fn each(dir: &Path, file: &str, mut f: impl FnMut(&str, &str, Vec<String>)) {
    let Ok(xml) = std::fs::read_to_string(dir.join(file)) else {
        return;
    };
    let doc = match roxmltree::Document::parse(&xml) {
        Ok(doc) => doc,
        Err(e) => return log::warn!("ignoring damaged {file}: {e}"),
    };
    for node in doc.root_element().children().filter(|n| n.is_element()) {
        let Some(name) = node.attribute("name") else {
            continue;
        };
        let value = node.attribute("value").or(node.text()).unwrap_or_default();
        let items = node
            .children()
            .filter(|n| n.has_tag_name("string"))
            .filter_map(|n| n.text())
            .map(str::to_owned)
            .collect();
        f(name, value, items);
    }
}

pub(crate) fn read(dir: &Path) -> Legacy {
    let mut out = Legacy::default();
    each(
        dir,
        "FlutterSharedPreferences.xml",
        |name, value, _| match name {
            "flutter.theme_mode" => {
                out.theme = match value {
                    "light" => Some(ThemeMode::Light),
                    "system" => Some(ThemeMode::System),
                    "dark" => Some(ThemeMode::Dark),
                    _ => None,
                }
            }
            "flutter.autoStartDesktop" => out.auto_start = value.parse().ok(),
            "flutter.update_last_check" => out.last_check = value.parse().ok(),
            "flutter.update_skipped_tag" => out.skipped_tag = Some(value.to_owned()),
            _ => {}
        },
    );
    each(dir, "package_store.xml", |name, _, items| {
        if name == "installed" {
            out.packages = items;
        }
    });
    each(dir, "desktop_integration.xml", |name, value, _| {
        if name == "dock_packages" {
            out.dock = Some(
                value
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
            );
        }
    });
    each(dir, "desktop_input.xml", |name, value, _| {
        if name == "mode" {
            out.input_mode = match value {
                "1" => Some(InputMode::Trackpad),
                "2" => Some(InputMode::Touchscreen),
                "3" => Some(InputMode::Direct),
                _ => None,
            }
        }
    });
    out
}

impl Legacy {
    pub(crate) fn apply(self, s: &mut Settings) {
        s.theme = self.theme.unwrap_or(s.theme);
        s.auto_start_desktop = self.auto_start.unwrap_or(s.auto_start_desktop);
        s.update_last_check = self.last_check.unwrap_or(s.update_last_check);
        s.input_mode = self.input_mode.unwrap_or(s.input_mode);
        if self.skipped_tag.is_some() {
            s.update_skipped_tag = self.skipped_tag;
        }
        s.store_packages.extend(self.packages);
        if self.dock.is_some() {
            s.dock_packages = self.dock;
        }
    }
}
