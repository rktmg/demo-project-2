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
        _ => &[],
    }
}
