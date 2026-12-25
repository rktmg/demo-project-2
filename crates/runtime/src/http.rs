// SPDX-License-Identifier: GPL-3.0-only
//! HTTPS downloads with resume, stall detection and cancellation.
use droiddesk_core::{Error, IoContext, Result};
use droiddesk_process::CancelToken;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
#[cfg(feature = "extra-ca")]
use std::sync::Arc;
use std::time::{Duration, Instant};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const STALL: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

fn net(e: ureq::Error) -> Error {
    Error::Network(e.to_string())
}

impl Http {
    pub fn new() -> Self {
        Self::build(true)
    }

    /// Plain HTTP is only for tests against a local server.
    #[doc(hidden)]
    pub fn insecure_for_tests() -> Self {
        Self::build(false)
    }

    fn build(https_only: bool) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(roots())
            .build();
        let config = ureq::Agent::config_builder()
            .https_only(https_only)
            .http_status_as_error(false)
            .user_agent(concat!("DroidDesk/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(STALL))
            .max_redirects(5)
            .tls_config(tls)
            .build();
        Self {
            agent: config.into(),
        }
    }

    /// Body of a small document; `None` when the server says it does not exist.
    pub fn bytes(&self, url: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let mut response = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(STALL))
            .build()
            .call()
            .map_err(net)?;
        match response.status().as_u16() {
            200 => response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map(Some)
                .map_err(net),
            404 | 410 => Ok(None),
            code => Err(Error::Network(format!("server returned {code}"))),
        }
    }

    pub fn text(&self, url: &str, limit: u64) -> Result<String> {
        let data = self
            .bytes(url, limit)?
            .ok_or_else(|| Error::Network(format!("{url} was not found")))?;
        String::from_utf8(data).map_err(|_| Error::Network("response is not text".into()))
    }

    /// Downloads to `target`. An existing partial file is continued when the server allows it.
    /// `progress` receives (bytes so far, total if known).
    pub fn download(
        &self,
        url: &str,
        target: &Path,
        expected: Option<u64>,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<()> {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).context(format!("create {}", parent.display()))?;
        }
        let mut have = std::fs::metadata(target).map(|m| m.len()).unwrap_or(0);
        if expected.is_some() && Some(have) == expected {
            progress(have, expected);
            return Ok(());
        }
        let ask = |from: u64| {
            let mut request = self.agent.get(url);
            if from > 0 {
                request = request.header("Range", format!("bytes={from}-"));
            }
            request.call().map_err(net)
        };
        let mut response = ask(have)?;
        if response.status().as_u16() == 416 {
            // Our partial file is longer than what the server has now.
            have = 0;
            response = ask(0)?;
        }
        let append = match response.status().as_u16() {
            206 => true,
            200 => {
                have = 0;
                false
            }
            code => return Err(Error::Network(format!("server returned {code}"))),
        };
        let length = response
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let total = expected.or(length.map(|l| l + have));
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(target)
            .context(format!("open {}", target.display()))?;

        // Reading happens on its own thread, so a dead connection cannot block cancellation.
        let (tx, rx) = mpsc::sync_channel::<std::io::Result<Vec<u8>>>(8);
        let mut reader = response.into_body().into_reader();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let item = match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => Ok(buf[..n].to_vec()),
                    Err(e) => Err(e),
                };
                let failed = item.is_err();
                if tx.send(item).is_err() || failed {
                    break;
                }
            }
        });
        let mut last_data = Instant::now();
        let mut reported = Instant::now();
        progress(have, total);
        loop {
            cancel.check()?;
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(Ok(data)) => {
                    file.write_all(&data)
                        .context(format!("write {}", target.display()))?;
                    have += data.len() as u64;
                    last_data = Instant::now();
                    if reported.elapsed() > Duration::from_millis(150) {
                        reported = Instant::now();
                        progress(have, total);
                    }
                }
                Ok(Err(e)) => return Err(Error::Network(e.to_string())),
                Err(RecvTimeoutError::Timeout) if last_data.elapsed() > STALL => {
                    return Err(Error::Network("the connection stalled".into()));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        file.sync_all().context("sync download")?;
        progress(have, total);
        match total {
            Some(total) if total != have => Err(Error::Network(format!(
                "download is incomplete ({have} of {total} bytes)"
            ))),
            _ => Ok(()),
        }
    }
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(feature = "extra-ca"))]
fn roots() -> RootCerts {
    RootCerts::WebPki
}

#[cfg(feature = "extra-ca")]
fn roots() -> RootCerts {
    use ureq::tls::{parse_pem, Certificate, PemItem};
    let pem = std::env::var_os("SSL_CERT_FILE")
        .and_then(|f| std::fs::read(f).ok())
        .unwrap_or_default();
    let certs: Vec<Certificate<'static>> = parse_pem(&pem)
        .filter_map(|i| {
            if let Ok(PemItem::Certificate(c)) = i {
                Some(c)
            } else {
                None
            }
        })
        .collect();
    if certs.is_empty() {
        RootCerts::WebPki
    } else {
        RootCerts::Specific(Arc::new(certs))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Tiny HTTP/1.1 server. `respond` maps (path, Range header) to raw response bytes.
    pub(crate) fn server(
        respond: impl Fn(&str, Option<&str>) -> Vec<u8> + Send + 'static,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut data = vec![];
                let mut buf = [0u8; 1024];
                while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(n) if n > 0 => data.extend_from_slice(&buf[..n]),
                        _ => break,
                    }
                }
                let text = String::from_utf8_lossy(&data).into_owned();
                let path = text.split(' ').nth(1).unwrap_or("/").to_owned();
                let range = text
                    .lines()
                    .find_map(|l| l.to_lowercase().strip_prefix("range: ").map(str::to_owned));
                let _ = stream.write_all(&respond(&path, range.as_deref()));
            }
        });
        url
    }

    pub(crate) fn reply(status: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn ranged(body: &'static [u8]) -> impl Fn(&str, Option<&str>) -> Vec<u8> {
        move |_, range| match range.and_then(|r| {
            r.strip_prefix("bytes=")?
                .strip_suffix('-')?
                .parse::<usize>()
                .ok()
        }) {
            Some(from) if from >= body.len() => reply("416 Range Not Satisfiable", b""),
            Some(from) => reply("206 Partial Content", &body[from..]),
            None => reply("200 OK", body),
        }
    }

    fn get(url: &str, target: &Path, expected: Option<u64>) -> Result<()> {
        Http::insecure_for_tests().download(
            url,
            target,
            expected,
            &CancelToken::new(),
            &mut |_, _| {},
        )
    }

    #[test]
    fn downloads_resume_and_restart() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("sub/x");
        let url = server(ranged(b"0123456789"));
        get(&url, &file, Some(10)).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"0123456789");
        std::fs::write(&file, b"0123").unwrap();
        get(&url, &file, None).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"0123456789");
        // Longer than the server's copy: start again instead of keeping garbage.
        std::fs::write(&file, b"garbage-garbage").unwrap();
        get(&url, &file, None).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"0123456789");
    }

    #[test]
    fn server_without_range_support() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("x");
        std::fs::write(&file, b"old").unwrap();
        get(&server(|_, _| reply("200 OK", b"fresh")), &file, None).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"fresh");
    }

    #[test]
    fn truncated_and_failed_downloads_are_errors() {
        let d = tempfile::tempdir().unwrap();
        let cut = server(|_, _| b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort".to_vec());
        assert!(get(&cut, &d.path().join("a"), None).is_err());
        assert!(get(
            &server(|_, _| reply("500 Oops", b"")),
            &d.path().join("b"),
            None
        )
        .is_err());
        assert!(get(
            &server(|_, _| reply("200 OK", b"1234")),
            &d.path().join("c"),
            Some(9)
        )
        .is_err());
        let http = Http::insecure_for_tests();
        assert_eq!(
            http.bytes(&server(|_, _| reply("404 Not Found", b"x")), 10)
                .unwrap(),
            None
        );
        assert!(
            http.bytes(&server(|_, _| reply("200 OK", &[b'x'; 50])), 10)
                .is_err(),
            "size limit"
        );
    }

    #[test]
    fn cancelling_is_quick_and_plain_http_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let url = server(|_, _| {
            std::thread::sleep(Duration::from_millis(300));
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nx".to_vec()
        });
        let token = CancelToken::new();
        token.cancel();
        let r = Http::insecure_for_tests().download(
            &url,
            &d.path().join("x"),
            None,
            &token,
            &mut |_, _| {},
        );
        assert!(r.unwrap_err().is_cancelled());
        assert!(Http::new().bytes("http://127.0.0.1:1/", 10).is_err());
    }
}
