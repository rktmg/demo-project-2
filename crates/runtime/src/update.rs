// SPDX-License-Identifier: GPL-3.0-only
//! In-app updates from GitHub Releases.
use crate::http::Http;
use droiddesk_core::{Error, Result};
use std::path::{Path, PathBuf};

pub const REPOSITORY: &str = "orailnoor/DroidDesk";
pub const CHECK_INTERVAL_MS: u64 = 6 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    pub version: String,
    pub notes: String,
    pub page: String,
    pub apk_url: String,
    pub apk_size: u64,
    /// `sha256:...` as published by GitHub for newer assets.
    pub digest: Option<String>,
}

fn clean(version: &str) -> &str {
    let v = version.trim();
    let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    v.split(['-', '+', ' ']).next().unwrap_or(v)
}

/// Compares the first three numeric components.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parts = |v: &str| -> [u64; 3] {
        let mut out = [0; 3];
        for (slot, part) in out.iter_mut().zip(clean(v).split('.')) {
            *slot = part.parse().unwrap_or(0);
        }
        out
    };
    parts(candidate) > parts(current)
}

/// The release described by GitHub's JSON if it is newer than `installed`.
pub fn parse(json: &str, installed: &str) -> Result<Option<Release>> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| Error::Network(format!("unexpected reply: {e}")))?;
    let text = |v: &serde_json::Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let tag = text(&v, "tag_name");
    if tag.is_empty() || v["draft"] == true || v["prerelease"] == true || !is_newer(&tag, installed)
    {
        return Ok(None);
    }
    let apk = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| text(a, "name").to_lowercase().ends_with(".apk"));
    let Some(apk) = apk else { return Ok(None) };
    let url = text(apk, "browser_download_url");
    if !url.starts_with("https://github.com/") {
        return Err(Error::Network(
            "the release points to an unexpected download location".into(),
        ));
    }
    Ok(Some(Release {
        version: clean(&tag).to_owned(),
        notes: text(&v, "body").trim().to_owned(),
        page: Some(text(&v, "html_url"))
            .filter(|u| u.starts_with("https://"))
            .unwrap_or_else(|| format!("https://github.com/{REPOSITORY}/releases")),
        apk_url: url,
        apk_size: apk["size"].as_u64().unwrap_or(0),
        digest: apk["digest"].as_str().map(str::to_owned),
        tag,
    }))
}

pub fn check(http: &Http, installed: &str) -> Result<Option<Release>> {
    parse(
        &http.text(
            &format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"),
            1 << 20,
        )?,
        installed,
    )
}

pub fn apk_path(dir: &Path, release: &Release) -> PathBuf {
    let tag: String = release
        .tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(format!("DroidDesk-{tag}.apk"))
}

/// Integrity of the finished file against what GitHub published.
pub fn verify_download(file: &Path, release: &Release) -> Result<()> {
    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    if release.apk_size > 0 && size != release.apk_size {
        return Err(Error::Network("Downloaded file is incomplete".into()));
    }
    if let Some(sum) = release
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
    {
        if !droiddesk_security::sha256_file(file)?.eq_ignore_ascii_case(sum) {
            return Err(Error::Network("Downloaded file is damaged".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"tag_name":"v2.1.0","draft":false,"prerelease":false,"body":" notes ","html_url":"https://github.com/x/y/releases/1",
      "assets":[{"name":"source.zip"},{"name":"App.APK","size":3,"browser_download_url":"https://github.com/x/y/a.apk","digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}]}"#;

    #[test]
    fn version_order() {
        for (a, b, newer) in [
            ("v1.10.0", "1.9.9", true),
            ("1.2", "1.2.0", false),
            ("v2.0.0-rc1", "1.9", true),
            ("1.2.3+4", "1.2.3", false),
            ("junk", "0.0.1", false),
        ] {
            assert_eq!(is_newer(a, b), newer, "{a} {b}");
        }
    }

    #[test]
    fn release_selection() {
        let r = parse(JSON, "2.0.0").unwrap().unwrap();
        assert_eq!(
            (r.version.as_str(), r.notes.as_str(), r.apk_size),
            ("2.1.0", "notes", 3)
        );
        assert_eq!(parse(JSON, "2.1.0").unwrap(), None);
        assert_eq!(
            parse(
                &JSON.replace("\"prerelease\":false", "\"prerelease\":true"),
                "1.0"
            )
            .unwrap(),
            None
        );
        assert!(parse(
            &JSON.replace("https://github.com/x/y/a.apk", "http://evil/a.apk"),
            "1.0"
        )
        .is_err());
        assert!(parse("<html>", "1.0").is_err());
    }

    #[test]
    fn integrity() {
        let d = tempfile::tempdir().unwrap();
        let r = parse(JSON, "1.0").unwrap().unwrap();
        let f = apk_path(
            d.path(),
            &Release {
                tag: "v1/../x".into(),
                ..r.clone()
            },
        );
        assert_eq!(f.parent(), Some(d.path()));
        std::fs::write(&f, "abc").unwrap();
        verify_download(&f, &r).unwrap();
        std::fs::write(&f, "abd").unwrap();
        assert!(verify_download(&f, &r).is_err());
        std::fs::write(&f, "ab").unwrap();
        assert!(verify_download(&f, &r).is_err());
    }
}
