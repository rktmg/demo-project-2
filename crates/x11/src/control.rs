// SPDX-License-Identifier: GPL-3.0-only
//! Passing the X server's client descriptor from its process to the UI process.
//!
//! The previous release used an AIDL interface. Here the UI connects to a socket in the app's
//! private directory and receives the server's pid plus the descriptors as `SCM_RIGHTS`.
use droiddesk_core::{fsutil, AppPaths, Error, IoContext, Result};
use droiddesk_security as security;
use rustix::net::{
    recvmsg, sendmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags,
};
use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MAX_FDS: usize = 2;
const OK: u8 = 1;
const FAILED: u8 = 0;

/// Ready-to-use connection to the server.
pub struct Connection {
    pub server_pid: i32,
    /// First the X connection, then optionally the server's log pipe.
    pub fds: Vec<OwnedFd>,
}

pub fn socket_path(paths: &AppPaths) -> PathBuf {
    paths.tmp().join("x11-control.sock")
}

pub fn listen(paths: &AppPaths) -> Result<UnixListener> {
    let path = socket_path(paths);
    fsutil::remove_any(&path)?;
    std::fs::create_dir_all(paths.tmp()).context("create tmp")?;
    let listener = UnixListener::bind(&path).context("bind X11 control socket")?;
    fsutil::set_mode(&path, 0o600)?;
    Ok(listener)
}

fn errno(what: &str) -> impl Fn(rustix::io::Errno) -> Error + '_ {
    move |e| Error::io(what, e.into())
}

fn reply(stream: &UnixStream, status: u8, fds: &[OwnedFd]) -> Result<()> {
    let mut data = vec![status];
    data.extend_from_slice(&(std::process::id() as i32).to_le_bytes());
    let borrowed: Vec<_> = fds.iter().map(|f| f.as_fd()).collect();
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !borrowed.is_empty() && !control.push(SendAncillaryMessage::ScmRights(&borrowed)) {
        return Err(Error::other("too many descriptors"));
    }
    sendmsg(
        stream,
        &[IoSlice::new(&data)],
        &mut control,
        SendFlags::NOSIGNAL,
    )
    .map_err(errno("send X11 connection"))?;
    Ok(())
}

/// Serves requests until `connect` asks to stop by returning `None`.
pub fn serve(listener: &UnixListener, mut connect: impl FnMut() -> Option<Result<Vec<OwnedFd>>>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let trusted = security::peer(&stream)
            .is_ok_and(|p| security::is_trusted_peer(p, security::own_uid(), false));
        if !trusted {
            log::warn!("refused a foreign X11 control client");
            continue;
        }
        let result = match connect() {
            None => return,
            Some(Ok(fds)) => reply(&stream, OK, &fds),
            Some(Err(e)) => {
                log::error!("X server: {e}");
                reply(&stream, FAILED, &[])
            }
        };
        if let Err(e) = result {
            log::warn!("{e}");
        }
    }
}

/// Requests a connection, waiting for the server process to come up.
pub fn request(paths: &AppPaths, limit: Duration) -> Result<Connection> {
    let deadline = Instant::now() + limit;
    let stream = loop {
        match UnixStream::connect(socket_path(paths)) {
            Ok(s) => break s,
            Err(e) if Instant::now() >= deadline => {
                return Err(Error::io("the X11 service did not start", e))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(30)),
        }
    };
    stream
        .set_read_timeout(Some(limit))
        .context("set timeout")?;
    let mut data = [0u8; 5];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let got = recvmsg(
        &stream,
        &mut [IoSliceMut::new(&mut data)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )
    .map_err(errno("receive X11 connection"))?;
    let fds: Vec<OwnedFd> = control
        .drain()
        .filter_map(|m| {
            if let RecvAncillaryMessage::ScmRights(fds) = m {
                Some(fds)
            } else {
                None
            }
        })
        .flatten()
        .collect();
    if got.bytes != data.len() || data[0] != OK || fds.is_empty() {
        return Err(Error::other(
            "The X11 service could not start the native server",
        ));
    }
    Ok(Connection {
        server_pid: i32::from_le_bytes([data[1], data[2], data[3], data[4]]),
        fds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn descriptors_cross_the_socket() {
        let d = tempfile::tempdir().unwrap();
        let p = AppPaths::new(d.path(), "/c", "/n");
        let listener = listen(&p).unwrap();
        let server = std::thread::spawn(move || {
            let mut round = 0;
            serve(&listener, || {
                round += 1;
                match round {
                    1 => Some(Err(Error::other("not yet"))),
                    2 => {
                        let (a, mut b) = UnixStream::pair().unwrap();
                        b.write_all(b"X11!").unwrap();
                        Some(Ok(vec![a.into()]))
                    }
                    _ => None,
                }
            });
        });
        assert!(request(&p, Duration::from_secs(2)).is_err());
        let c = request(&p, Duration::from_secs(2)).unwrap();
        assert_eq!(c.server_pid, std::process::id() as i32);
        let mut text = String::new();
        UnixStream::from(c.fds.into_iter().next().unwrap())
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "X11!");
        let _ = request(&p, Duration::from_millis(300));
        server.join().unwrap();
        assert!(request(
            &AppPaths::new("/nonexistent", "/", "/"),
            Duration::from_millis(50)
        )
        .is_err());
    }
}
