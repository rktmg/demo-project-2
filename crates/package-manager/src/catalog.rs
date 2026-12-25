// SPDX-License-Identifier: GPL-3.0-only
//! Hand-picked applications shown first in the app store.
use droiddesk_core::RuntimeMode;

pub struct Featured {
    /// Package in the Termux repositories.
    pub native: &'static str,
    /// Package in Ubuntu/Kali (after its vendor repository was added, where needed).
    pub debian: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub color: [u8; 3],
    /// Papirus icon names, best first.
    pub icons: &'static [&'static str],
}

impl Featured {
    pub fn package(&self, mode: RuntimeMode) -> &'static str {
        match mode {
            RuntimeMode::Native => self.native,
            RuntimeMode::Chroot => self.debian,
        }
    }
}

const fn app(
    native: &'static str,
    debian: &'static str,
    name: &'static str,
    summary: &'static str,
    color: [u8; 3],
    icons: &'static [&'static str],
) -> Featured {
    Featured {
        native,
        debian,
        name,
        summary,
        color,
        icons,
    }
}

pub const FEATURED: &[Featured] = &[
    app(
        "firefox",
        "firefox",
        "Firefox",
        "Fast, private desktop web browser.",
        [0xFF, 0x71, 0x39],
        &["firefox"],
    ),
    app(
        "code-oss",
        "code",
        "Code OSS",
        "Powerful desktop code editor and IDE.",
        [0x23, 0xA8, 0xF2],
        &["vscode", "code-oss"],
    ),
    app(
        "libreoffice",
        "libreoffice",
        "LibreOffice",
        "Documents, spreadsheets, and presentations.",
        [0x18, 0xA3, 0x03],
        &["libreoffice-startcenter", "libreoffice-main"],
    ),
    app(
        "gimp",
        "gimp",
        "GIMP",
        "Professional image editing and design tools.",
        [0x9A, 0x76, 0x54],
        &["gimp"],
    ),
    app(
        "blender",
        "blender",
        "Blender",
        "Complete open-source 3D creation suite.",
        [0xF5, 0x79, 0x2A],
        &["blender"],
    ),
    app(
        "vlc",
        "vlc",
        "VLC",
        "Play almost every audio and video format.",
        [0xFF, 0x88, 0x00],
        &["vlc"],
    ),
    app(
        "nodejs",
        "nodejs",
        "Node.js + npm",
        "JavaScript runtime and package manager.",
        [0x68, 0xA0, 0x63],
        &[],
    ),
    app(
        "python",
        "python3",
        "Python",
        "Popular programming language and tools.",
        [0xFF, 0xD4, 0x3B],
        &["python"],
    ),
    app(
        "imagemagick",
        "imagemagick",
        "ImageMagick",
        "Image conversion and processing toolkit.",
        [0x64, 0xD2, 0xFF],
        &["display-im6.q16"],
    ),
];

pub fn find(package: &str) -> Option<&'static Featured> {
    FEATURED
        .iter()
        .find(|f| f.native == package || f.debian == package)
}

/// "code-oss" → "Code Oss"
pub fn display_name(package: &str) -> String {
    if let Some(f) = find(package) {
        return f.name.into();
    }
    package
        .split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn featured_packages_are_installable_names() {
        for f in FEATURED {
            assert!(
                droiddesk_security::is_safe_package_name(f.native)
                    && droiddesk_security::is_safe_package_name(f.debian)
            );
            assert!(f
                .icons
                .iter()
                .all(|i| droiddesk_security::is_safe_icon_name(i)));
        }
        assert_eq!(display_name("xfce4-terminal"), "Xfce4 Terminal");
        assert_eq!(display_name("code"), "Code OSS");
    }
}
