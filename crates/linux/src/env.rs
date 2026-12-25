// SPDX-License-Identifier: GPL-3.0-only
//! Environments of the two userspaces. Always complete: nothing is inherited implicitly.
use droiddesk_core::{AppPaths, APP_ID, TERMUX_PREFIX};
use droiddesk_gpu::{self as gpu, Renderer};
use droiddesk_process::Env;

fn inherited(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.into())
}

/// Installed location of the path hook inside the prefix.
pub fn hook_path(paths: &AppPaths) -> std::path::PathBuf {
    paths.lib().join("libdroiddesk_hook.so")
}

/// Environment for programs of the relocated Termux userspace.
pub fn native(paths: &AppPaths, renderer: Renderer) -> Env {
    let prefix = paths.prefix().display().to_string();
    let tmp = paths.tmp().display().to_string();
    let home = paths.home().display().to_string();
    let mut env = gpu::native_env(renderer, &paths.prefix());
    let mut set = |k: &str, v: String| {
        env.insert(k.into(), v);
    };
    set("ANDROID_DATA", inherited("ANDROID_DATA", "/data"));
    set("ANDROID_ROOT", inherited("ANDROID_ROOT", "/system"));
    set("EXTERNAL_STORAGE", inherited("EXTERNAL_STORAGE", "/sdcard"));
    set("PREFIX", prefix.clone());
    set("TMPDIR", tmp.clone());
    set("HOME", home.clone());
    // proot-distro 5.x derives all container paths from these; without them it falls back to
    // the original com.termux sandbox.
    set("TERMUX_APP__PACKAGE_NAME", APP_ID.into());
    set("TERMUX__PREFIX", prefix.clone());
    set("TERMUX__HOME", home);
    set("TERMUX_VERSION", "DroidDesk".into());
    set("LD_LIBRARY_PATH", format!("{prefix}/lib"));
    set(
        "PATH",
        format!(
            "{prefix}/bin:{prefix}/lib/xfce4/panel:{}",
            inherited("PATH", "/system/bin")
        ),
    );
    // Android's account database names /system/bin/sh, which VTE terminals would otherwise use.
    set("SHELL", format!("{prefix}/bin/bash"));
    set("TERM", "xterm-256color".into());
    set("COLORTERM", "truecolor".into());
    set("LANG", "en_US.UTF-8".into());
    set("DISPLAY", ":0".into());
    set("XDG_RUNTIME_DIR", tmp.clone());
    set(
        "DBUS_SESSION_BUS_ADDRESS",
        format!("unix:path={tmp}/dbus-session"),
    );
    set(
        "PERL5LIB",
        ["core_perl", "site_perl", "vendor_perl", ""]
            .map(|d| {
                format!("{prefix}/lib/perl5/{d}")
                    .trim_end_matches('/')
                    .to_owned()
            })
            .join(":"),
    );
    set("PYTHONHOME", prefix.clone());
    set("PIP_CONFIG_FILE", format!("{prefix}/etc/pip.conf"));
    set("XDG_DATA_DIRS", format!("{prefix}/share"));
    // Xfce insists on seeing its compile-time SYSCONFDIR here, although access is relocated.
    set(
        "XDG_CONFIG_DIRS",
        format!("{prefix}/etc/xdg:{prefix}/etc:{TERMUX_PREFIX}/etc"),
    );
    set(
        "GDK_PIXBUF_MODULEDIR",
        format!("{prefix}/lib/gdk-pixbuf-2.0/2.10.0/loaders"),
    );
    set(
        "GDK_PIXBUF_MODULE_FILE",
        format!("{prefix}/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"),
    );
    set("DPKG_ADMINDIR", format!("{prefix}/var/lib/dpkg"));
    set(
        "APT_CONFIG",
        format!("{prefix}/etc/apt/apt.conf.d/99-droiddesk-paths.conf"),
    );
    set("DROIDDESK_PREFIX", prefix);
    let hook = hook_path(paths);
    if hook.is_file() {
        set("LD_PRELOAD", hook.display().to_string());
    }
    env
}

/// Environment for programs inside the chroot. The library shim only exists there.
pub fn chroot(with_close_range_shim: bool) -> Env {
    let mut env = gpu::chroot_env();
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
        ("XDG_SESSION_TYPE", "x11"),
        ("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        ("XDG_CONFIG_DIRS", "/etc/xdg"),
        ("NO_AT_BRIDGE", "1"),
        ("GTK_A11Y", "none"),
        // Lets xfwm4 draw title bars, whose maximize button works on this X server.
        ("GTK_CSD", "0"),
        ("LANG", "C.UTF-8"),
        ("LC_ALL", "C.UTF-8"),
        ("LANGUAGE", "C.UTF-8"),
        ("DEBIAN_FRONTEND", "noninteractive"),
        ("TZ", "Etc/UTC"),
    ] {
        env.insert(k.into(), v.into());
    }
    if with_close_range_shim {
        env.insert("LD_PRELOAD".into(), crate::chroot::CLOSE_RANGE_SHIM.into());
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_environment() {
        let d = tempfile::tempdir().unwrap();
        let p = AppPaths::new(d.path(), "/c", "/n");
        let env = native(&p, Renderer::Llvmpipe);
        assert!(
            !env.contains_key("LD_PRELOAD"),
            "hook is only preloaded once installed"
        );
        assert!(env["PATH"].starts_with(&format!("{}/usr/bin:", d.path().display())));
        assert!(env["PERL5LIB"].ends_with("/lib/perl5"));
        droiddesk_core::fsutil::write(&hook_path(&p), "x").unwrap();
        assert_eq!(
            native(&p, Renderer::Llvmpipe)["LD_PRELOAD"],
            hook_path(&p).display().to_string()
        );
    }

    #[test]
    fn chroot_environment_has_no_android_paths() {
        let env = chroot(true);
        assert!(env
            .values()
            .all(|v| !v.contains("/data/") && !v.contains("/system")));
        assert_eq!(env["LD_PRELOAD"], crate::chroot::CLOSE_RANGE_SHIM);
        assert!(!chroot(false).contains_key("LD_PRELOAD"));
    }
}
