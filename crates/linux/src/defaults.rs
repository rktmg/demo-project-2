// SPDX-License-Identifier: GPL-3.0-only
//! First settings of the desktops that keep their own look. Each file is written only where
//! none exists, so it is a default and never undoes a choice.
use droiddesk_core::DesktopEnv;

/// (path below the home folder, contents)
pub fn files(desktop: DesktopEnv) -> &'static [(&'static str, &'static str)] {
    match desktop {
        DesktopEnv::Kde => &[
            // The Linux user has no password, so a locked screen could not be unlocked. The
            // phone's own lock protects the desktop.
            (".config/kscreenlockerrc", "[Daemon]\nAutolock=false\nLockOnResume=false\nTimeout=0\n"),
            // Effects are drawn by the processor in rooted mode.
            (".config/kwinrc", "[Compositing]\nEnabled=false\n"),
            // Indexing every file costs battery all the time.
            (".config/baloofilerc", "[Basic Settings]\nIndexing-Enabled=false\n"),
        ],
        // Without a window manager here, LXQt asks for one and waits. It also sets the text size
        // of all programs itself.
        DesktopEnv::Lxqt => &[(
            ".config/lxqt/session.conf",
            "[General]\nwindow_manager=openbox\nleave_confirmation=true\n\n[Environment]\nGTK_CSD=0\nGTK_OVERLAY_SCROLLING=0\n\n[Mouse]\ncursor_size=32\n\n[Font]\nantialias=true\nhinting=true\ndpi=140\n",
        )],
        // Caja leaves the desktop black for root unless it is told not to. The phase makes it start
        // with the panel, for which the session otherwise waits 30 seconds.
        DesktopEnv::Mate => &[(
            ".config/autostart/droiddesk-caja.desktop",
            "[Desktop Entry]\nType=Application\nName=Desktop background and icons\nExec=caja --no-default-window --force-desktop\nOnlyShowIn=MATE;\nNoDisplay=true\nX-MATE-Autostart-Phase=Panel\n",
        )],
        DesktopEnv::Xfce4 => &[],
    }
}

/// Where GSettings looks for changed defaults, below `usr`.
pub const MATE_SCHEMA: &str = "share/glib-2.0/schemas/95_droiddesk.gschema.override";

/// Changed defaults for MATE. Ubuntu's own panel layout needs applets that are only recommended
/// packages, and each missing one opens an error message; its background is such a package too.
pub fn mate_schema(wallpaper: &str) -> String {
    format!(
        "[org.mate.panel]\ndefault-layout='default'\n\n[org.mate.background]\npicture-filename='{wallpaper}'\npicture-options='zoom'\n\n[org.mate.font-rendering]\ndpi=140.0\n\n[org.mate.peripherals-mouse]\ncursor-size=32\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_entry::DesktopEntry;

    #[test]
    fn a_window_manager_is_chosen_and_nothing_locks_the_screen() {
        let text = |desktop, name: &str| {
            files(desktop)
                .iter()
                .find(|(p, _)| p.ends_with(name))
                .unwrap()
                .1
        };
        assert!(text(DesktopEnv::Lxqt, "session.conf").contains("\nwindow_manager=openbox\n"));
        assert!(DesktopEnv::Lxqt.debian_packages().contains(&"openbox"));
        assert!(text(DesktopEnv::Kde, "kscreenlockerrc").contains("Autolock=false"));
        assert!(DesktopEnv::Kde.debian_packages().contains(&"kwin-x11"));
        for desktop in DesktopEnv::ALL {
            for (path, text) in files(desktop) {
                assert!(!path.starts_with('/') && text.ends_with('\n'));
                if path.ends_with(".desktop") {
                    assert_eq!(DesktopEntry::parse(text).get("OnlyShowIn"), Some("MATE;"));
                }
            }
        }
    }
}
