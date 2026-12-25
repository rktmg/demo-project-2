// SPDX-License-Identifier: GPL-3.0-only
//! Accepts "open this Android app" requests from launchers inside the Linux desktop.
use droiddesk_core::{IoContext, Result};
use droiddesk_linux::LAUNCHER_SOCKET;
use droiddesk_security as security;
use std::io::{BufRead, BufReader, Read};
#[cfg(target_os = "android")]
use std::os::android::net::SocketAddrExt;
#[cfg(target_os = "linux")]
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    App(String),
    Setting(String),
}

pub fn parse(line: &str) -> Option<Request> {
    let line = line.trim();
    if let Some(id) = line.strip_prefix("action:") {
        return security::is_safe_icon_name(id).then(|| Request::Setting(id.to_owned()));
    }
    security::is_safe_android_package(line).then(|| Request::App(line.to_owned()))
}

pub struct Bridge {
    stop: Arc<AtomicBool>,
    name: String,
}

impl Bridge {
    /// `allow_root` admits launchers running inside the chroot.
    pub fn start(allow_root: bool, handle: impl Fn(Request) + Send + 'static) -> Result<Self> {
        Self::start_named(LAUNCHER_SOCKET, allow_root, handle)
    }

    fn start_named(
        name: &str,
        allow_root: bool,
        handle: impl Fn(Request) + Send + 'static,
    ) -> Result<Self> {
        let address = SocketAddr::from_abstract_name(name).context("launcher socket name")?;
        let listener = UnixListener::bind_addr(&address).context("bind launcher socket")?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("android-app-bridge".into())
            .spawn(move || {
                for client in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Some(request) = client.ok().and_then(|c| read(c, allow_root)) {
                        handle(request);
                    }
                }
            })
            .context("start launcher bridge")?;
        Ok(Self {
            stop,
            name: name.to_owned(),
        })
    }
}

fn read(client: UnixStream, allow_root: bool) -> Option<Request> {
    let peer = security::peer(&client).ok()?;
    if !security::is_trusted_peer(peer, security::own_uid(), allow_root) {
        log::warn!("refused a launch request from uid {}", peer.uid);
        return None;
    }
    client.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = String::new();
    BufReader::new(client.take(512)).read_line(&mut line).ok()?;
    let request = parse(&line);
    if request.is_none() {
        log::warn!("ignored a malformed launch request");
    }
    request
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop.
        if let Ok(address) = SocketAddr::from_abstract_name(&self.name) {
            let _ = UnixStream::connect_addr(&address);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::mpsc;

    #[test]
    fn requests_are_validated() {
        assert_eq!(
            parse("com.android.chrome\n"),
            Some(Request::App("com.android.chrome".into()))
        );
        assert_eq!(parse("action:wifi"), Some(Request::Setting("wifi".into())));
        for bad in ["", "a b", "x;y", "action:", "action:../x", "/bin/sh"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn serves_and_releases_the_socket() {
        let name = format!("droiddesk.test.{}", std::process::id());
        for _ in 0..2 {
            let (tx, rx) = mpsc::channel();
            let bridge = (0..50)
                .find_map(|_| {
                    let tx = tx.clone();
                    let b = Bridge::start_named(&name, false, move |r| tx.send(r).unwrap()).ok();
                    if b.is_none() {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    b
                })
                .expect("the name is free again after drop");
            let address = SocketAddr::from_abstract_name(&name).unwrap();
            UnixStream::connect_addr(&address)
                .unwrap()
                .write_all(b"org.x\n")
                .unwrap();
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(2)).unwrap(),
                Request::App("org.x".into())
            );
            drop(bridge);
        }
    }
}
