// SPDX-License-Identifier: GPL-3.0-only
//! Environment inside Ubuntu. Always complete: nothing of Android's is inherited.
use droiddesk_gpu as gpu;
pub use droiddesk_process::Env;

/// Environment for programs inside Ubuntu.
pub fn ubuntu() -> Env {
    let mut env = gpu::env(gpu::Renderer::Llvmpipe);
    for (k, v) in [
        (
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        ),
        ("HOME", "/root"),
        ("USER", "root"),
        ("LOGNAME", "root"),
        ("SHELL", "/bin/bash"),
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("TMPDIR", "/tmp"),
        ("DISPLAY", ":0"),
        ("XDG_RUNTIME_DIR", "/tmp/runtime-root"),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/tmp/dbus-session"),
        ("PULSE_SERVER", "unix:/tmp/pulse/native"),
        ("XDG_SESSION_TYPE", "x11"),
        ("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        ("XDG_CONFIG_DIRS", "/etc/xdg"),
        ("NO_AT_BRIDGE", "1"),
        ("GTK_A11Y", "none"),
        // Lets xfwm4 draw title bars, whose maximize button works on this X server.
        ("GTK_CSD", "0"),
        // This way into the kernel passes by PRoot, so Node.js would look for files outside of
        // Ubuntu. Android closes it to apps; other systems may not.
        ("UV_USE_IO_URING", "0"),
        ("LANG", "C.UTF-8"),
        ("LC_ALL", "C.UTF-8"),
        ("LANGUAGE", "C.UTF-8"),
        ("DEBIAN_FRONTEND", "noninteractive"),
        ("TZ", "Etc/UTC"),
    ] {
        env.insert(k.into(), v.into());
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_of_android_gets_in() {
        let env = ubuntu();
        assert!(env
            .values()
            .all(|v| !v.contains("/data/") && !v.contains("/system")));
        assert!(!env.contains_key("LD_PRELOAD"));
        assert_eq!(env["HOME"], "/root");
    }
}
