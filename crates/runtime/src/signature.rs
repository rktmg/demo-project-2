// SPDX-License-Identifier: GPL-3.0-only
//! Checks OpenPGP signatures of system images against a key that is built into the app.
//!
//! Only what the publishers use: a detached version 4 RSA signature over a file, with SHA-256 or
//! SHA-512. The arithmetic is done by the library that also protects the connections.
use aws_lc_rs::signature::{
    RsaParameters, RsaPublicKeyComponents, RSA_PKCS1_2048_8192_SHA256, RSA_PKCS1_2048_8192_SHA512,
};
use droiddesk_core::{Error, Result};

/// An RSA key as `gpg --export` writes it.
pub struct PublicKey {
    n: Vec<u8>,
    e: Vec<u8>,
}

/// "Ubuntu CD Image Automatic Signing Key (2012)", from Ubuntu's package `ubuntu-keyring`.
/// Fingerprint 8439 38DF 228D 22F7 B374 2BC0 D94A A3F0 EFE2 1092.
const UBUNTU_IMAGES: &[u8] = include_bytes!("../keys/ubuntu-cdimage-2012.gpg");

pub fn ubuntu_images() -> Result<PublicKey> {
    // For tests with a server of their own. Not part of a release build.
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("DROIDDESK_TEST_IMAGE_KEY") {
        return PublicKey::parse(
            &std::fs::read(file).map_err(|e| Error::other(format!("test key: {e}")))?,
        );
    }
    PublicKey::parse(UBUNTU_IMAGES)
}

fn damaged() -> Error {
    Error::Network("the publisher's signature cannot be read".into())
}

/// The next `n` bytes.
fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (head, rest) = data.split_at_checked(n).ok_or_else(damaged)?;
    *data = rest;
    Ok(head)
}

fn number(data: &mut &[u8], bytes: usize) -> Result<usize> {
    Ok(take(data, bytes)?
        .iter()
        .fold(0, |n, b| n << 8 | usize::from(*b)))
}

/// A big number: its length in bits, then its bytes.
fn big<'a>(data: &mut &'a [u8]) -> Result<&'a [u8]> {
    let bits = number(data, 2)?;
    take(data, bits.div_ceil(8))
}

/// Type and content of the next packet.
fn packet<'a>(data: &mut &'a [u8]) -> Result<(u8, &'a [u8])> {
    let head = number(data, 1)? as u8;
    let (kind, len) = match head {
        0xc0.. => {
            let len = match number(data, 1)? {
                first @ 0..=191 => first,
                first @ 192..=223 => ((first - 192) << 8) + number(data, 1)? + 192,
                255 => number(data, 4)?,
                _ => return Err(damaged()),
            };
            (head & 0x3f, len)
        }
        0x80.. if head & 3 != 3 => (head >> 2 & 0xf, number(data, 1 << (head & 3))?),
        _ => return Err(damaged()),
    };
    Ok((kind, take(data, len)?))
}

impl PublicKey {
    fn parse(mut data: &[u8]) -> Result<Self> {
        let (kind, mut body) = packet(&mut data)?;
        // Version 4, date, RSA.
        if kind != 6
            || number(&mut body, 1)? != 4
            || number(&mut body, 4).is_err()
            || number(&mut body, 1)? != 1
        {
            return Err(damaged());
        }
        Ok(Self {
            n: big(&mut body)?.into(),
            e: big(&mut body)?.into(),
        })
    }

    /// `signature` may hold signatures by several keys; one by this key has to be good.
    pub fn check(&self, content: &[u8], signature: &[u8]) -> Result<()> {
        let binary = if signature.starts_with(b"-----BEGIN PGP SIGNATURE-----") {
            dearmor(signature)?
        } else {
            signature.to_vec()
        };
        let mut rest = &binary[..];
        while !rest.is_empty() {
            let (kind, body) = packet(&mut rest)?;
            if kind == 2 && self.is_good(content, body).unwrap_or(false) {
                return Ok(());
            }
        }
        Err(Error::Network(
            "the publisher's signature does not match; the download is not used".into(),
        ))
    }

    fn is_good(&self, content: &[u8], body: &[u8]) -> Result<bool> {
        let mut data = body;
        let head = take(&mut data, 4)?;
        // Version 4, over a file as it is, RSA.
        if head[..3] != [4, 0, 1] {
            return Ok(false);
        }
        let hash: &RsaParameters = match head[3] {
            8 => &RSA_PKCS1_2048_8192_SHA256,
            10 => &RSA_PKCS1_2048_8192_SHA512,
            _ => return Ok(false),
        };
        let len = number(&mut data, 2)?;
        take(&mut data, len)?;
        let signed = &body[..6 + len];
        let len = number(&mut data, 2)?;
        take(&mut data, len + 2)?;
        let value = big(&mut data)?;
        // Leading zeros are not written, but the calculation wants the key's full length.
        let mut padded = vec![0; self.n.len().checked_sub(value.len()).ok_or_else(damaged)?];
        padded.extend(value);
        let message = [
            content,
            signed,
            &[4, 0xff],
            &(signed.len() as u32).to_be_bytes(),
        ]
        .concat();
        Ok(RsaPublicKeyComponents {
            n: &self.n,
            e: &self.e,
        }
        .verify(hash, &message, &padded)
        .is_ok())
    }
}

/// The bytes inside the text form.
fn dearmor(text: &[u8]) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(text).map_err(|_| damaged())?;
    let mut lines = text
        .lines()
        .map(str::trim_end)
        .skip_while(|l| !l.is_empty())
        .skip(1);
    let mut out = vec![];
    // The checksum line begins with "=". It only finds accidents, which the signature does too.
    for line in lines.by_ref().take_while(|l| !l.starts_with(['=', '-'])) {
        for group in line.as_bytes().chunks(4) {
            let mut bits = 0u32;
            let mut count = 0;
            for c in group.iter().filter(|c| **c != b'=') {
                let value = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
                    .iter()
                    .position(|a| a == c);
                bits = bits << 6 | value.ok_or_else(damaged)? as u32;
                count += 1;
            }
            if group.len() != 4 || count < 2 {
                return Err(damaged());
            }
            out.extend(&(bits << (6 * (4 - count)) << 8).to_be_bytes()[..count - 1]);
        }
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    // Made with gpg and a key that was thrown away; see tests/data/README.md.
    pub const KEY: &[u8] = include_bytes!("../tests/data/test-key.gpg");
    pub const LIST: &[u8] = include_bytes!("../tests/data/SHA256SUMS");
    pub const SIGNED: &[u8] = include_bytes!("../tests/data/SHA256SUMS.gpg");
    const SIGNED_256: &[u8] = include_bytes!("../tests/data/SHA256SUMS.sha256.sig");

    pub fn key() -> PublicKey {
        PublicKey::parse(KEY).unwrap()
    }

    #[test]
    fn genuine_signatures_are_accepted() {
        assert!(SIGNED.starts_with(b"-----BEGIN"));
        key().check(LIST, SIGNED).unwrap();
        assert!(!SIGNED_256.starts_with(b"-----BEGIN"));
        key().check(LIST, SIGNED_256).unwrap();
        // A signature by another key in front does not matter.
        let mut both = SIGNED_256.to_vec();
        *both.last_mut().unwrap() ^= 1;
        both.extend(SIGNED_256);
        key().check(LIST, &both).unwrap();
    }

    #[test]
    fn everything_else_is_refused() {
        let mut list = LIST.to_vec();
        list[0] ^= 1;
        assert!(key()
            .check(&list, SIGNED)
            .unwrap_err()
            .to_string()
            .contains("does not match"));
        assert!(
            PublicKey::parse(UBUNTU_IMAGES)
                .unwrap()
                .check(LIST, SIGNED)
                .is_err(),
            "somebody else's key"
        );
        for bad in [
            &b""[..],
            b"-----BEGIN PGP SIGNATURE-----\n\n!!!!\n",
            b"<html>",
            &SIGNED[..200],
            &SIGNED_256[..100],
        ] {
            assert!(key().check(LIST, bad).is_err());
        }
        // No changed byte is accepted, nor does one stop the program.
        for i in 0..SIGNED_256.len() {
            let mut s = SIGNED_256.to_vec();
            s[i] ^= 0x41;
            let result = key().check(LIST, &s);
            // The part that is not signed only repeats which key it was.
            assert!(result.is_err() || unsigned_part(i), "byte {i}");
        }
    }

    /// Unsigned packets and the two bytes of the digest are hints, not part of what is checked.
    fn unsigned_part(i: usize) -> bool {
        let hashed = usize::from(SIGNED_256[7]) << 8 | usize::from(SIGNED_256[8]);
        let start = 9 + hashed;
        let unhashed = usize::from(SIGNED_256[start]) << 8 | usize::from(SIGNED_256[start + 1]);
        (start + 2..start + 4 + unhashed).contains(&i)
    }

    #[test]
    fn the_built_in_key_is_ubuntus() {
        let mut data = UBUNTU_IMAGES;
        let (_, body) = packet(&mut data).unwrap();
        let mut hashed = vec![0x99];
        hashed.extend((body.len() as u16).to_be_bytes());
        hashed.extend(body);
        let print =
            aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY, &hashed);
        let hex: String = print.as_ref().iter().map(|b| format!("{b:02X}")).collect();
        assert_eq!(hex, "843938DF228D22F7B3742BC0D94AA3F0EFE21092");
    }

    /// A real signature of Ubuntu's servers, if the files are given: `KEY`, `FILE`, `FILE.gpg`.
    #[test]
    #[ignore = "needs downloaded files in DROIDDESK_SIGNED"]
    fn a_real_signature() {
        let files = std::env::var("DROIDDESK_SIGNED").unwrap();
        let [key, file, sig] = files
            .split(' ')
            .map(|f| std::fs::read(f).unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        PublicKey::parse(&key).unwrap().check(&file, &sig).unwrap();
        println!("good signature over {} bytes", file.len());
    }
}
