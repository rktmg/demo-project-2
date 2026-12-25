// SPDX-License-Identifier: GPL-3.0-only
//! Zip container and APK Signature Scheme v2, which every supported Android (9 and later)
//! verifies. <https://source.android.com/docs/security/features/apksigning/v2>
use aws_lc_rs::{rand::SystemRandom, signature as sig};
use flate2::{write::DeflateEncoder, Compression, Crc};
use sha2::{Digest, Sha256};
use std::io::Write;

/// 1 January 1981, so that equal inputs give equal files.
const DOS_DATE: u16 = (1 << 9) | (1 << 5) | 1;

pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
    /// Stored entries are aligned so that Android can map them.
    pub store: bool,
}

struct Zip {
    entries: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
}

fn le16(v: usize) -> [u8; 2] {
    u16::try_from(v).expect("zip field").to_le_bytes()
}
fn le32(v: usize) -> [u8; 4] {
    u32::try_from(v).expect("APK below 4 GB").to_le_bytes()
}

fn zip(files: &[Entry]) -> Zip {
    let mut z = Zip {
        entries: vec![],
        directory: vec![],
        count: files.len() as u16,
    };
    for f in files {
        let mut crc = Crc::new();
        crc.update(&f.data);
        let (method, data) = if f.store {
            (0u16, f.data.clone())
        } else {
            let mut e = DeflateEncoder::new(vec![], Compression::best());
            e.write_all(&f.data).expect("write to memory");
            (8, e.finish().expect("write to memory"))
        };
        let offset = z.entries.len();
        let unpadded = offset + 30 + f.name.len();
        // Zero padding in the extra field, like zipalign.
        let padding = if f.store { (4 - unpadded % 4) % 4 } else { 0 };
        // Version, flags (UTF-8 names), method, time, date, CRC, sizes, name length.
        let mut common = vec![20, 0, 0, 8];
        common.extend(method.to_le_bytes());
        common.extend([0, 0]);
        common.extend(DOS_DATE.to_le_bytes());
        common.extend(crc.sum().to_le_bytes());
        common.extend(le32(data.len()));
        common.extend(le32(f.data.len()));
        common.extend(le16(f.name.len()));
        z.entries.extend(b"PK\x03\x04");
        z.entries.extend(&common);
        z.entries.extend(le16(padding));
        z.entries.extend(f.name.as_bytes());
        z.entries.extend(vec![0; padding]);
        z.entries.extend(&data);
        z.directory.extend(b"PK\x01\x02");
        z.directory.extend([20, 0]);
        z.directory.extend(&common);
        z.directory.extend([0; 12]);
        z.directory.extend(le32(offset));
        z.directory.extend(f.name.as_bytes());
    }
    z
}

fn end_record(z: &Zip, directory_offset: usize) -> Vec<u8> {
    let mut e = b"PK\x05\x06\0\0\0\0".to_vec();
    e.extend(z.count.to_le_bytes());
    e.extend(z.count.to_le_bytes());
    e.extend(le32(z.directory.len()));
    e.extend(le32(directory_offset));
    e.extend([0, 0]);
    e
}

/// Private key with its certificate.
pub enum Key {
    Ec(sig::EcdsaKeyPair),
    Rsa(sig::RsaKeyPair),
}

pub struct Signer {
    key: Key,
    certificate: Vec<u8>,
}

fn pem_block(pem: &str, label: &str) -> Option<Vec<u8>> {
    let start = pem.find(&format!("-----BEGIN {label}-----"))?;
    let body = &pem[start..].split_once('\n')?.1;
    let body = body.split_once("-----END")?.0;
    base64(body)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut acc, mut bits) = (vec![], 0u32, 0);
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        acc = acc << 6 | ALPHABET.iter().position(|a| *a == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

impl Signer {
    /// `key` is an unencrypted PKCS#8 key (RSA or P-256) and `certificate` an X.509 certificate,
    /// both PEM.
    pub fn from_pem(key: &str, certificate: &str) -> Result<Self, String> {
        let der = pem_block(key, "PRIVATE KEY")
            .ok_or("the key is not an unencrypted PKCS#8 PEM file (BEGIN PRIVATE KEY)")?;
        let certificate =
            pem_block(certificate, "CERTIFICATE").ok_or("the certificate is not a PEM file")?;
        let key = sig::EcdsaKeyPair::from_pkcs8(&sig::ECDSA_P256_SHA256_ASN1_SIGNING, &der)
            .map(Key::Ec)
            .or_else(|_| sig::RsaKeyPair::from_pkcs8(&der).map(Key::Rsa))
            .map_err(|e| format!("unsupported key: {e}"))?;
        Ok(Self { key, certificate })
    }

    /// Self-signed key for development builds, as (key, certificate) PEM.
    pub fn generate() -> Result<(String, String), String> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|e| e.to_string())?;
        let mut params = rcgen::CertificateParams::default();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "DroidDesk development build");
        params.not_before = rcgen::date_time_ymd(2024, 1, 1);
        params.not_after = rcgen::date_time_ymd(2054, 1, 1);
        let certificate = params.self_signed(&key).map_err(|e| e.to_string())?;
        Ok((key.serialize_pem(), certificate.pem()))
    }

    fn algorithm(&self) -> u32 {
        match self.key {
            Key::Ec(_) => 0x0201,
            Key::Rsa(_) => 0x0103,
        }
    }

    fn sign(&self, data: &[u8]) -> Vec<u8> {
        let rng = SystemRandom::new();
        match &self.key {
            Key::Ec(k) => k.sign(&rng, data).expect("sign").as_ref().to_vec(),
            Key::Rsa(k) => {
                let mut out = vec![0; k.public_modulus_len()];
                k.sign(&sig::RSA_PKCS1_SHA256, &rng, data, &mut out)
                    .expect("sign");
                out
            }
        }
    }

    fn public_key(&self) -> Vec<u8> {
        use aws_lc_rs::encoding::{AsDer, PublicKeyX509Der};
        use sig::KeyPair;
        let der: PublicKeyX509Der = match &self.key {
            Key::Ec(k) => k.public_key().as_der().expect("encode key"),
            Key::Rsa(k) => k.public_key().as_der().expect("encode key"),
        };
        der.as_ref().to_vec()
    }
}

/// Length-prefixed.
fn lp(data: &[u8]) -> Vec<u8> {
    [&le32(data.len())[..], data].concat()
}

/// Digest over 1 MB chunks of the three signed sections.
fn content_digest(sections: [&[u8]; 3]) -> Vec<u8> {
    let mut chunks = vec![];
    let mut count = 0;
    for c in sections.iter().flat_map(|s| s.chunks(1 << 20)) {
        let mut h = Sha256::new();
        h.update([0xa5]);
        h.update(le32(c.len()));
        h.update(c);
        chunks.extend(h.finalize());
        count += 1;
    }
    let mut h = Sha256::new();
    h.update([0x5a]);
    h.update(le32(count));
    h.update(chunks);
    h.finalize().to_vec()
}

pub fn build(files: &[Entry], signer: &Signer) -> Vec<u8> {
    let z = zip(files);
    // The directory offset is hashed as if there were no signing block.
    let digest = content_digest([&z.entries, &z.directory, &end_record(&z, z.entries.len())]);
    let algorithm = signer.algorithm().to_le_bytes();
    let digests = lp(&[&algorithm[..], &lp(&digest)].concat());
    let signed = [lp(&digests), lp(&lp(&signer.certificate)), lp(&[])].concat();
    let signature = lp(&[&algorithm[..], &lp(&signer.sign(&signed))].concat());
    let one = [lp(&signed), lp(&signature), lp(&signer.public_key())].concat();
    let value = lp(&lp(&one));

    // Block: size, (length, id, value) pairs, size, magic.
    const V2: u32 = 0x7109_871a;
    let pair = [
        &((value.len() + 4) as u64).to_le_bytes()[..],
        &V2.to_le_bytes(),
        &value,
    ]
    .concat();
    let size = ((pair.len() + 24) as u64).to_le_bytes();
    let block = [&size[..], &pair, &size, b"APK Sig Block 42"].concat();

    let mut out = z.entries.clone();
    out.extend(&block);
    let directory = out.len();
    out.extend(&z.directory);
    out.extend(end_record(&z, directory));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("SGVs\nbG8=").unwrap(), b"Hello");
        assert!(base64("a*b").is_none());
    }

    #[test]
    fn stored_entries_are_aligned() {
        let files: Vec<Entry> = (0..9)
            .map(|i| Entry {
                name: "n".repeat(i + 1),
                data: vec![i as u8; 5 + i],
                store: true,
            })
            .collect();
        let z = zip(&files);
        let mut at = 0;
        for f in &files {
            let extra =
                u16::from_le_bytes(z.entries[at + 28..at + 30].try_into().unwrap()) as usize;
            let data = at + 30 + f.name.len() + extra;
            assert_eq!(data % 4, 0);
            assert_eq!(z.entries[data..data + f.data.len()], f.data);
            at = data + f.data.len();
        }
    }

    #[test]
    fn output_is_reproducible_apart_from_the_signature() {
        let (key, cert) = Signer::generate().unwrap();
        let signer = Signer::from_pem(&key, &cert).unwrap();
        let files = || {
            vec![Entry {
                name: "a".into(),
                data: vec![1; 3000],
                store: false,
            }]
        };
        let (a, b) = (build(&files(), &signer), build(&files(), &signer));
        assert_eq!(zip(&files()).entries, zip(&files()).entries);
        // ECDSA signatures are randomised and vary by a few bytes in length.
        assert!(a.len().abs_diff(b.len()) < 16);
        assert!(a.windows(16).any(|w| w == b"APK Sig Block 42"));
    }
}
