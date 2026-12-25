// SPDX-License-Identifier: GPL-3.0-only
//! DroidDesk's touch-friendly XFCE defaults, installed once per home directory.
use crate::desktop_entry::DesktopEntry;
use droiddesk_core::{fsutil, text::xml_escape, Result};
use std::path::Path;

/// Same marker as release 1.3.1, so upgrades do not reset a customised desktop.
const MARKER: &str = ".droiddesk-xfce-mobile-v14";
/// Height of the bottom dock in X11 pixels; Android overlays sit above it.
pub const DOCK_SIZE_PX: u32 = 88;

const XFCONF: &str = ".config/xfce4/xfconf/xfce-perchannel-xml";
const CSS_START: &str = "/* DroidDesk mobile panel start */";
const CSS_END: &str = "/* DroidDesk mobile panel end */";
/// GTK cannot wrap the text of Thunar's "you are using the root account" bar. At full size it
/// is wider than many phones, and a window manager does not maximize a window that does not fit.
const CSS_RULES: &str = "\
.xfce4-panel button {
  padding: 4px 8px;
}
infobar label {
  font-size: 65%;
}";
const RULE_OWNER: &str = "-- Managed by DroidDesk";

pub const PANEL: &str = ".config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml";
pub const WINDOW_RULE: &str = ".config/devilspie2/droiddesk-maximize.lua";
pub const GTK_CSS: &str = ".config/gtk-3.0/gtk.css";

pub fn needs_install(home: &Path) -> bool {
    !home.join(MARKER).exists()
}

/// Writes the profile. `wallpaper` is the image path as the session sees it.
pub fn install(home: &Path, wallpaper: &str) -> Result<()> {
    if !needs_install(home) {
        return Ok(());
    }
    let xfconf = home.join(XFCONF);
    for (name, content) in [
        (
            "xfce4-panel.xml",
            include_str!("../templates/xfce4-panel.xml"),
        ),
        ("xfwm4.xml", include_str!("../templates/xfwm4.xml")),
        ("xsettings.xml", include_str!("../templates/xsettings.xml")),
        (
            "xfce4-terminal.xml",
            include_str!("../templates/xfce4-terminal.xml"),
        ),
        ("displays.xml", include_str!("../templates/displays.xml")),
    ] {
        fsutil::write(&xfconf.join(name), content)?;
    }
    let desktop = include_str!("../templates/xfce4-desktop.xml")
        .replace("@WALLPAPER@", &xml_escape(wallpaper));
    fsutil::write(&xfconf.join("xfce4-desktop.xml"), desktop)?;
    // The native runtime's fontconfig also scans Android's fonts, where "monospace" can resolve
    // to a proportional face.
    fsutil::write(
        &home.join(".config/fontconfig/conf.d/60-droiddesk-monospace.conf"),
        include_str!("../templates/60-droiddesk-monospace.conf"),
    )?;
    fsutil::write(
        &home.join(WINDOW_RULE),
        include_str!("../templates/droiddesk-maximize.lua"),
    )?;
    DesktopEntry::application("DroidDesk window fitting", "devilspie2")
        // Without the helper package the session manager skips this entry.
        .with("TryExec", "devilspie2")
        .with("Comment", "Maximize new windows on small screens")
        .with("OnlyShowIn", "XFCE;")
        .with("NoDisplay", "true")
        .write(&home.join(".config/autostart/droiddesk-automax.desktop"))?;
    install_panel_css(home)?;
    for (dir, file, name, comment, exec, icon) in [
        (
            "launcher-21",
            "droiddesk-terminal",
            "Terminal",
            "Open the Linux terminal",
            "xfce4-terminal",
            "org.xfce.terminalemulator",
        ),
        (
            "launcher-22",
            "droiddesk-files",
            "Files",
            "Browse files",
            "thunar %u",
            "org.xfce.filemanager",
        ),
        (
            "launcher-23",
            "droiddesk-browser",
            "Web Browser",
            "Browse the web",
            "exo-open --launch WebBrowser %u",
            "org.xfce.webbrowser",
        ),
    ] {
        DesktopEntry::application(name, exec)
            .with("Version", "1.0")
            .with("Comment", comment)
            .with("Icon", icon)
            .with("StartupNotify", "true")
            .with("Terminal", "false")
            .write(&home.join(format!(".config/xfce4/panel/{dir}/{file}.desktop")))?;
    }
    fsutil::write_atomic(&home.join(MARKER), b"1\n")
}

/// Adds our block to the user's GTK style sheet, replacing an older version of it.
fn install_panel_css(home: &Path) -> Result<()> {
    let file = home.join(GTK_CSS);
    let existing = std::fs::read_to_string(&file).unwrap_or_default();
    fsutil::write(&file, with_css(&existing))
}

fn with_css(existing: &str) -> String {
    let kept = match (existing.find(CSS_START), existing.find(CSS_END)) {
        (Some(start), Some(end)) if start < end => {
            format!("{}{}", &existing[..start], &existing[end + CSS_END.len()..])
        }
        _ => existing.to_owned(),
    };
    let block = format!("{CSS_START}\n{CSS_RULES}\n{CSS_END}\n");
    let kept = kept.trim_end();
    if kept.is_empty() {
        block
    } else {
        format!("{kept}\n\n{block}")
    }
}

/// Updates the parts we manage in a home that already has the profile and returns what changed.
/// Everything the user can set stays, and what the user removed is not brought back.
pub fn refresh(home: &Path) -> Result<Vec<&'static str>> {
    let mut changed = vec![];
    let css = std::fs::read_to_string(home.join(GTK_CSS)).unwrap_or_default();
    if css.contains(CSS_START) && !css.contains(CSS_RULES) {
        fsutil::write(&home.join(GTK_CSS), with_css(&css))?;
        changed.push(GTK_CSS);
    }
    let rule = std::fs::read_to_string(home.join(WINDOW_RULE)).unwrap_or_default();
    let ours = include_str!("../templates/droiddesk-maximize.lua");
    if rule.starts_with(RULE_OWNER) && rule != ours {
        fsutil::write(&home.join(WINDOW_RULE), ours)?;
        changed.push(WINDOW_RULE);
    }
    Ok(changed)
}

/// Dark theme of the stand-alone Termux setup. Existing files are left alone.
pub fn install_termux_theme(home: &Path) -> Result<()> {
    for (name, content) in [
        (
            "xsettings.xml",
            include_str!("../templates/termux/xsettings.xml"),
        ),
        ("xfwm4.xml", include_str!("../templates/termux/xfwm4.xml")),
        (
            "xfce4-terminal.xml",
            include_str!("../templates/termux/xfce4-terminal.xml"),
        ),
        (
            "xfce4-keyboard-shortcuts.xml",
            include_str!("../templates/termux/xfce4-keyboard-shortcuts.xml"),
        ),
        (
            "xfce4-desktop.xml",
            include_str!("../templates/termux/xfce4-desktop.xml"),
        ),
    ] {
        let file = home.join(XFCONF).join(name);
        if !file.exists() {
            fsutil::write(&file, content)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn all_templates_are_well_formed() {
        let d = tempfile::tempdir().unwrap();
        install(d.path(), "/w/a&b.jpg").unwrap();
        install_termux_theme(d.path()).unwrap();
        for file in fs::read_dir(d.path().join(XFCONF)).unwrap() {
            let text = fs::read_to_string(file.unwrap().path()).unwrap();
            // roxmltree only knows XML 1.0; xfconf writes a 1.1 header.
            roxmltree::Document::parse(
                &text.replace("version=\"1.1\" encoding", "version=\"1.0\" encoding"),
            )
            .unwrap();
        }
        let desktop = fs::read_to_string(d.path().join(XFCONF).join("xfce4-desktop.xml")).unwrap();
        assert!(desktop.contains("/w/a&amp;b.jpg"));
        let panel = fs::read_to_string(d.path().join(XFCONF).join("xfce4-panel.xml")).unwrap();
        assert!(panel.contains(&format!("value=\"{DOCK_SIZE_PX}\"")));
    }

    #[test]
    fn installs_once_and_respects_user_css() {
        let d = tempfile::tempdir().unwrap();
        let css = d.path().join(".config/gtk-3.0/gtk.css");
        fsutil::write(
            &css,
            format!("a {{}}\n{CSS_START}\nold\n{CSS_END}\nb {{}}\n"),
        )
        .unwrap();
        install(d.path(), "/w").unwrap();
        let text = fs::read_to_string(&css).unwrap();
        assert!(
            text.contains("a {}")
                && text.contains("b {}")
                && !text.contains("old")
                && text.matches(CSS_START).count() == 1
        );
        let panel = d.path().join(PANEL);
        fs::write(&panel, "customised").unwrap();
        install(d.path(), "/w").unwrap();
        assert_eq!(fs::read_to_string(&panel).unwrap(), "customised");
    }

    #[test]
    fn refresh_only_touches_what_is_ours() {
        let d = tempfile::tempdir().unwrap();
        // Nothing there: nothing is created.
        assert!(refresh(d.path()).unwrap().is_empty() && !d.path().join(GTK_CSS).exists());
        install(d.path(), "/w").unwrap();
        assert!(refresh(d.path()).unwrap().is_empty());
        // As release 2.0.0 and 1.3.1 left it, with the user's own additions.
        let old = format!(
            "a {{}}\n\n{CSS_START}\n.xfce4-panel button {{\n  padding: 4px 8px;\n}}\n{CSS_END}\n"
        );
        fs::write(d.path().join(GTK_CSS), old).unwrap();
        fs::write(
            d.path().join(WINDOW_RULE),
            "-- Managed by DroidDesk: old\nmaximize()\n",
        )
        .unwrap();
        assert_eq!(refresh(d.path()).unwrap(), [GTK_CSS, WINDOW_RULE]);
        let css = fs::read_to_string(d.path().join(GTK_CSS)).unwrap();
        assert!(
            css.starts_with("a {}")
                && css.contains("infobar label")
                && css.matches(CSS_START).count() == 1
        );
        assert!(refresh(d.path()).unwrap().is_empty());
        fs::write(d.path().join(GTK_CSS), "mine").unwrap();
        fs::write(d.path().join(WINDOW_RULE), "-- mine").unwrap();
        assert!(refresh(d.path()).unwrap().is_empty());
    }
}
