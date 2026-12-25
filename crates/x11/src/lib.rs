// SPDX-License-Identifier: GPL-3.0-only
//! Hosting the embedded X server.
//!
//! The server is Termux:X11's `libXlorie.so` (X.Org, C). It runs in its own Android process;
//! this crate prepares its environment, hands its connection to the UI process over a private
//! Unix socket, and can ask a running server for its screen size.
#![forbid(unsafe_code)]

pub mod control;

use droiddesk_core::{fsutil, AppPaths, Error, IoContext, Result};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Arguments of the embedded server.
pub const SERVER_ARGS: &[&str] = &[":0", "-nolock"];

pub fn display_socket(paths: &AppPaths) -> PathBuf {
    paths.x11_socket_dir().join("X0")
}

/// Keyboard data comes from whichever userspace is installed.
pub fn xkb_root(paths: &AppPaths) -> Option<PathBuf> {
    [paths.prefix(), paths.rootfs().join("usr")]
        .into_iter()
        .flat_map(|usr| ["share/X11/xkb", "share/xkeyboard-config-2"].map(|d| usr.join(d)))
        .find(|p| p.is_dir())
}

/// Environment the server must see before it is started.
pub fn server_env(paths: &AppPaths) -> Result<Vec<(&'static str, String)>> {
    let xkb = xkb_root(paths).ok_or_else(|| {
        Error::NotReady("X keyboard data is missing; finish the Linux setup first".into())
    })?;
    let tmp = paths.tmp().display().to_string();
    Ok(vec![
        ("TMPDIR", tmp.clone()),
        ("XDG_RUNTIME_DIR", tmp),
        ("PREFIX", paths.prefix().display().to_string()),
        ("HOME", paths.files.display().to_string()),
        ("XKB_CONFIG_ROOT", xkb.display().to_string()),
    ])
}

/// Creates the socket directory and clears a socket left by a killed server.
pub fn prepare_socket(paths: &AppPaths) -> Result<()> {
    let dir = paths.x11_socket_dir();
    std::fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
    fsutil::remove_any(&display_socket(paths))
}

/// Connects like any X11 client and returns the first screen's size in pixels.
pub fn screen_size(socket: &Path, limit: Duration) -> Result<(u16, u16)> {
    let mut stream = UnixStream::connect(socket).context("connect to the X server")?;
    stream
        .set_read_timeout(Some(limit))
        .context("set timeout")?;
    stream
        .set_write_timeout(Some(limit))
        .context("set timeout")?;
    // Little-endian, protocol 11.0, no authorization.
    stream
        .write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        .context("X11 setup request")?;
    let mut head = [0u8; 8];
    stream.read_exact(&mut head).context("X11 setup reply")?;
    let mut body = vec![0u8; usize::from(u16::from_le_bytes([head[6], head[7]])) * 4];
    stream.read_exact(&mut body).context("X11 setup reply")?;
    if head[0] != 1 {
        return Err(Error::other("the X server refused the connection"));
    }
    parse_setup(&body).ok_or_else(|| Error::other("malformed X11 setup reply"))
}

fn parse_setup(body: &[u8]) -> Option<(u16, u16)> {
    let u16_at = |at: usize| Some(u16::from_le_bytes([*body.get(at)?, *body.get(at + 1)?]));
    // Offsets are relative to the 8 bytes already consumed.
    let vendor = usize::from(u16_at(16)?);
    let formats = usize::from(*body.get(21)?);
    let screen = 32 + vendor.div_ceil(4) * 4 + formats * 8;
    Some((u16_at(screen + 20)?, u16_at(screen + 22)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(d: &Path) -> AppPaths {
        AppPaths::new(d.join("files"), d.join("cache"), d.join("lib"))
    }

    #[test]
    fn server_environment_needs_keyboard_data() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        assert!(server_env(&p).is_err());
        let chroot = p.rootfs().join("usr/share/X11/xkb");
        std::fs::create_dir_all(&chroot).unwrap();
        assert_eq!(xkb_root(&p), Some(chroot));
        let native = p.prefix().join("share/X11/xkb");
        std::fs::create_dir_all(&native).unwrap();
        assert_eq!(xkb_root(&p), Some(native));
        assert_eq!(server_env(&p).unwrap().len(), 5);
        fsutil::write(&display_socket(&p), "stale").unwrap();
        prepare_socket(&p).unwrap();
        assert!(!display_socket(&p).exists());
    }

    #[test]
    fn malformed_setup_is_not_a_panic() {
        for len in 0..80 {
            let _ = parse_setup(&vec![0xff; len]);
        }
    }

    /// Talks to a real X server when one is installed.
    #[test]
    fn asks_a_real_server_for_its_size() {
        let Ok(mut server) = std::process::Command::new("Xvfb")
            .args([":87", "-screen", "0", "733x1234x24", "-nolisten", "tcp"])
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            return eprintln!("skipped: Xvfb is not installed");
        };
        let socket = Path::new("/tmp/.X11-unix/X87");
        let mut size = Err(Error::other("not started"));
        for _ in 0..100 {
            size = screen_size(socket, Duration::from_secs(1));
            if size.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        server.kill().unwrap();
        server.wait().unwrap();
        assert_eq!(size.unwrap(), (733, 1234));
    }
}
