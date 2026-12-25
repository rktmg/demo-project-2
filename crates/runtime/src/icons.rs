// SPDX-License-Identifier: GPL-3.0-only
//! Icons for Linux packages: from the installed package, else from the Papirus theme.
use crate::http::Http;
use droiddesk_linux::desktop_entry::DesktopEntry;
use droiddesk_package_manager::Database;
use droiddesk_security::is_safe_icon_name;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const PAPIRUS: &str = "https://cdn.jsdelivr.net/gh/PapirusDevelopmentTeam/papirus-icon-theme@20260801/Papirus/64x64/apps/";
const MISS_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    Png(Vec<u8>),
    Svg(Vec<u8>),
}

pub struct IconFinder<'a> {
    /// `usr` directory of the active userspace, if one is installed.
    pub usr: Option<PathBuf>,
    pub cache: PathBuf,
    pub http: &'a Http,
}

impl IconFinder<'_> {
    pub fn find(&self, db: &Database, package: &str, names: &[&str]) -> Option<Icon> {
        let own: Vec<String> = self
            .usr
            .iter()
            .flat_map(|usr| self.entry_icons(usr, db, package))
            .collect();
        if let Some(icon) = self
            .usr
            .iter()
            .flat_map(|usr| own.iter().filter_map(|n| local(usr, n)))
            .next()
        {
            return Some(icon);
        }
        let found = names
            .iter()
            .copied()
            .chain(own.iter().map(String::as_str))
            .chain([package])
            .filter(|n| is_safe_icon_name(n))
            .find_map(|n| self.papirus(n));
        found
    }

    fn entry_icons(&self, usr: &Path, db: &Database, package: &str) -> Vec<String> {
        db.menu_entries(package)
            .iter()
            .filter_map(|f| under_usr(usr, f))
            .filter_map(|f| DesktopEntry::read(&f)?.get("Icon").map(str::to_owned))
            .collect()
    }

    fn papirus(&self, name: &str) -> Option<Icon> {
        let cached = self.cache.join(format!("{name}.svg"));
        let miss = self.cache.join(format!("{name}.miss"));
        if let Ok(data) = std::fs::read(&cached) {
            return Some(Icon::Svg(data));
        }
        let fresh_miss = std::fs::metadata(&miss)
            .and_then(|m| m.modified())
            .is_ok_and(|t| {
                SystemTime::now()
                    .duration_since(t)
                    .is_ok_and(|age| age < MISS_TTL)
            });
        if fresh_miss {
            return None;
        }
        match self.http.bytes(&format!("{PAPIRUS}{name}.svg"), 500_000) {
            Ok(Some(data)) if data[..data.len().min(300)].windows(4).any(|w| w == b"<svg") => {
                let _ = droiddesk_core::fsutil::write_atomic(&cached, &data);
                Some(Icon::Svg(data))
            }
            // Remember real misses only; network errors are retried next time.
            Ok(_) => {
                let _ = droiddesk_core::fsutil::write(&miss, "");
                None
            }
            Err(e) => {
                log::debug!("icon {name}: {e}");
                None
            }
        }
    }
}

/// Maps `/usr/...` or Termux's prefix onto the real directory.
fn under_usr(usr: &Path, path: &str) -> Option<PathBuf> {
    path.split_once("/usr/")
        .map(|(_, rest)| usr.join(rest))
        .filter(|p| !p.components().any(|c| c.as_os_str() == ".."))
}

fn local(usr: &Path, name: &str) -> Option<Icon> {
    let mut candidates = vec![];
    if name.starts_with('/') {
        candidates.extend(under_usr(usr, name));
    } else if is_safe_icon_name(name) {
        for theme in ["hicolor", "elementary-xfce", "Papirus", "Adwaita"] {
            for size in ["256x256", "128x128", "96x96", "64x64", "48x48", "scalable"] {
                for ext in ["png", "svg"] {
                    candidates
                        .push(usr.join(format!("share/icons/{theme}/{size}/apps/{name}.{ext}")));
                }
            }
        }
        candidates
            .extend(["png", "svg"].map(|ext| usr.join(format!("share/pixmaps/{name}.{ext}"))));
    }
    let file = candidates.into_iter().find(|f| {
        std::fs::metadata(f).is_ok_and(|m| m.is_file() && (1..2_000_000).contains(&m.len()))
    })?;
    let data = std::fs::read(&file).ok()?;
    Some(
        if file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
        {
            Icon::Svg(data)
        } else {
            Icon::Png(data)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use droiddesk_core::fsutil::write;

    #[test]
    fn prefers_the_package_then_the_cache() {
        let d = tempfile::tempdir().unwrap();
        let usr = d.path().join("usr");
        let info = d.path().join("info");
        write(
            &info.join("gimp.list"),
            "/data/data/com.termux/files/usr/share/applications/gimp.desktop\n",
        )
        .unwrap();
        write(
            &usr.join("share/applications/gimp.desktop"),
            "[Desktop Entry]\nIcon=gimp\n",
        )
        .unwrap();
        write(&usr.join("share/icons/hicolor/64x64/apps/gimp.png"), "PNG").unwrap();
        let db = Database::read(Path::new("/nonexistent"), Some(info));
        let http = Http::insecure_for_tests();
        let finder = IconFinder {
            usr: Some(usr),
            cache: d.path().join("cache"),
            http: &http,
        };
        assert_eq!(
            finder.find(&db, "gimp", &[]),
            Some(Icon::Png(b"PNG".to_vec()))
        );
        write(&d.path().join("cache/vlc.svg"), "<svg/>").unwrap();
        write(&d.path().join("cache/nothing.miss"), "").unwrap();
        assert_eq!(
            finder.find(&db, "vlc", &["nothing"]),
            Some(Icon::Svg(b"<svg/>".to_vec()))
        );
        assert_eq!(finder.find(&db, "nothing", &["../../etc/passwd"]), None);
        assert_eq!(under_usr(Path::new("/u"), "/usr/../../etc/shadow"), None);
    }
}
