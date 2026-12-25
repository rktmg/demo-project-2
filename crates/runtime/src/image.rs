// SPDX-License-Identifier: GPL-3.0-only
//! Downloading Ubuntu's base image. Only an image that Ubuntu signed is ever unpacked.
use crate::http::Http;
use crate::signature::{self, PublicKey};
use droiddesk_core::{fsutil, Error, Progress, Result};
use droiddesk_process::CancelToken;
use droiddesk_security as security;
use std::path::Path;

const FOLDER: &str = "https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release";
const LABEL: &str = "Ubuntu 24.04";
/// What Ubuntu calls the processor. A phone is always `arm64`; the other is for tests on a PC.
pub const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "amd64"
};

pub fn download(
    http: &Http,
    target: &Path,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<()> {
    let end = format!("-base-{ARCH}.tar.gz");
    let source = ImageSource {
        folder: FOLDER,
        // Ubuntu puts the point release in between.
        name: ("ubuntu-base-24.04", &end),
        label: LABEL,
        key: Some(signature::ubuntu_images()?),
    };
    fetch_image(http, &source, target, cancel, progress)
}

struct ImageSource<'a> {
    folder: &'a str,
    name: (&'a str, &'a str),
    label: &'a str,
    /// Has to have signed the checksum list.
    key: Option<PublicKey>,
}

/// Downloads the newest image that the folder's checksum list names, continuing an earlier attempt.
fn fetch_image(
    http: &Http,
    source: &ImageSource,
    target: &Path,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<()> {
    let ImageSource {
        folder,
        name,
        label,
        key,
    } = source;
    progress.step(0.0, "Connecting to download server...");
    let list = http.text(&format!("{folder}/SHA256SUMS"), 1 << 20)?;
    if let Some(key) = key {
        key.check(
            list.as_bytes(),
            http.text(&format!("{folder}/SHA256SUMS.gpg"), 1 << 16)?
                .as_bytes(),
        )?;
    }
    let (file, sum) = security::newest_in_checksums(&list, name.0, name.1).ok_or_else(|| {
        Error::Network(format!(
            "no published checksum for {label}; not installing an unverified system"
        ))
    })?;
    for attempt in 0..2 {
        http.download(
            &format!("{folder}/{file}"),
            target,
            None,
            cancel,
            &mut |done, total| {
                let mb = |b: u64| b / (1 << 20);
                match total {
                    Some(total) if total > 0 => {
                        progress.step(
                            done as f32 / total as f32,
                            &format!("Downloading {label}: {} MB / {} MB", mb(done), mb(total)),
                        );
                    }
                    _ => progress.step(0.0, &format!("Downloading {label}: {} MB", mb(done))),
                }
            },
        )?;
        if security::sha256_file(target)? == sum {
            return Ok(());
        }
        // A resumed file may mix two releases of the image; try once from scratch.
        fsutil::remove_any(target)?;
        log::warn!("checksum mismatch on attempt {attempt}");
    }
    Err(Error::Network(
        "the downloaded system image is damaged".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{reply, server};
    use droiddesk_core::NoProgress;

    const NAME: (&str, &str) = ("base-24.04", "-arm64.tar.gz");

    fn fetch(list: String, image: &'static [u8], target: &Path) -> Result<()> {
        fetch_signed(list, None, None, image, target)
    }

    fn fetch_signed(
        list: String,
        signature: Option<&'static [u8]>,
        key: Option<PublicKey>,
        image: &'static [u8],
        target: &Path,
    ) -> Result<()> {
        let url = server(move |path, range| match (path, range) {
            ("/f/SHA256SUMS", _) => reply("200 OK", list.as_bytes()),
            ("/f/SHA256SUMS.gpg", _) if signature.is_some() => reply("200 OK", signature.unwrap()),
            ("/f/base-24.04.5-arm64.tar.gz", None) => reply("200 OK", image),
            ("/f/base-24.04.5-arm64.tar.gz", Some(r)) => {
                let from: usize = r
                    .trim_start_matches("bytes=")
                    .trim_end_matches('-')
                    .parse()
                    .unwrap();
                reply("206 Partial Content", &image[from..])
            }
            _ => reply("404 Not Found", b""),
        });
        let source = ImageSource {
            folder: &format!("{url}/f"),
            name: NAME,
            label: "Test",
            key,
        };
        fetch_image(
            &Http::insecure_for_tests(),
            &source,
            target,
            &CancelToken::new(),
            &NoProgress,
        )
    }

    /// Somebody who controls the server can replace the image and its checksum, but cannot sign.
    #[test]
    fn an_image_needs_the_publishers_signature() {
        use crate::signature::tests::{key, LIST, SIGNED};
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("image");
        let list = String::from_utf8(LIST.into()).unwrap();
        let image = b"a complete image";
        fetch_signed(list.clone(), Some(SIGNED), Some(key()), image, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), image);
        std::fs::remove_file(&target).unwrap();
        let replaced = format!(
            "{} *base-24.04.5-arm64.tar.gz\n",
            security::sha256_hex(b"something bad   ")
        );
        let e = fetch_signed(
            replaced.clone(),
            Some(SIGNED),
            Some(key()),
            b"something bad   ",
            &target,
        )
        .unwrap_err();
        assert!(e.to_string().contains("signature does not match"), "{e}");
        assert!(
            fetch_signed(replaced, None, Some(key()), b"something bad   ", &target).is_err(),
            "left out is refused too"
        );
        assert!(!target.exists());
    }

    #[test]
    fn the_newest_image_is_fetched_and_verified() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("image");
        let image = b"a complete image";
        let list = |sum: &str| {
            format!(
                "{} *base-24.04.4-arm64.tar.gz\n{sum} *base-24.04.5-arm64.tar.gz\n",
                "0".repeat(64)
            )
        };
        let good = list(&security::sha256_hex(image));
        fetch(good.clone(), image, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), image);
        // Continues an interrupted download.
        std::fs::write(&target, &image[..6]).unwrap();
        fetch(good.clone(), image, &target).unwrap();
        // The interrupted download was an older release: starts again.
        std::fs::write(&target, b"older ").unwrap();
        fetch(good, image, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), image);
        // Never keeps something that is not what was published.
        assert!(fetch(list(&"1".repeat(64)), image, &target)
            .unwrap_err()
            .to_string()
            .contains("damaged"));
        assert!(!target.exists());
        assert!(fetch("".into(), image, &target)
            .unwrap_err()
            .to_string()
            .contains("no published checksum"));
    }
}
