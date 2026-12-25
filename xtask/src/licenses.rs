// SPDX-License-Identifier: GPL-3.0-only
//! Collects the licenses of every library compiled into the app.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// Packages whose code ends up on the phone.
const SHIPPED: [&str; 4] = [
    "droiddesk-android",
    "droiddesk-helper",
    "droiddesk-hook",
    "droiddesk-cli",
];

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// Everything the shipped packages use when they run, without build and test tools.
fn shipped(meta: &Value) -> BTreeSet<&str> {
    let list = |v: &'static str| meta[v].as_array().map(Vec::as_slice).unwrap_or_default();
    let nodes: BTreeMap<&str, &Value> = meta["resolve"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|n| (text(n, "id"), n))
        .collect();
    let mut open: Vec<&str> = list("packages")
        .iter()
        .filter(|p| SHIPPED.contains(&text(p, "name")))
        .map(|p| text(p, "id"))
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = open.pop() {
        if !seen.insert(id) {
            continue;
        }
        for d in nodes
            .get(id)
            .and_then(|n| n["deps"].as_array())
            .into_iter()
            .flatten()
        {
            if d["dep_kinds"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k["kind"].is_null()))
            {
                open.push(text(d, "pkg"));
            }
        }
    }
    seen
}

fn license_files(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    for d in [dir.to_owned(), dir.join("fonts")] {
        let mut files: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        for f in files {
            let name = f
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase();
            if [
                "LICENSE",
                "LICENCE",
                "COPYING",
                "COPYRIGHT",
                "NOTICE",
                "UNLICENSE",
                "OFL",
                "UFL",
            ]
            .iter()
            .any(|k| name.starts_with(k))
            {
                out.extend(
                    std::fs::read_to_string(&f)
                        .ok()
                        .map(|t| t.replace("\r\n", "\n").trim().to_owned()),
                );
            }
        }
    }
    out
}

pub fn collect(root: &Path, target: &str) -> Result<String, String> {
    let out = Command::new("cargo")
        .current_dir(root)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            target,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let meta: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let ids = shipped(&meta);
    let mut list = String::new();
    // The same text is used by many packages.
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in meta["packages"].as_array().into_iter().flatten() {
        if !ids.contains(text(p, "id")) || p["source"].is_null() {
            continue;
        }
        let name = format!("{} {}", text(p, "name"), text(p, "version"));
        list.push_str(&format!(
            "{name}\n    License: {}\n    Source:  {}\n",
            text(p, "license"),
            text(p, "repository")
        ));
        let authors: Vec<&str> = p["authors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !authors.is_empty() {
            list.push_str(&format!("    Authors: {}\n", authors.join(", ")));
        }
        let files = license_files(Path::new(text(p, "manifest_path")).parent().unwrap_or(root));
        if files.is_empty() {
            list.push_str(
                "    (the package contains no license file; the texts it names are below)\n",
            );
        }
        for t in files {
            texts.entry(t).or_default().push(name.clone());
        }
    }
    let line = "=".repeat(72);
    let mut all = format!("Rust libraries in DroidDesk\nWritten by `cargo xtask licenses` from Cargo.lock.\nRust's standard library: MIT OR Apache-2.0, https://github.com/rust-lang/rust\n\n{list}");
    for (t, users) in &texts {
        all.push_str(&format!("\n{line}\n{}\n{line}\n{t}\n", users.join(", ")));
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use crate::{read, root};
    use sha2::{Digest, Sha256};
    use std::io::Read;

    fn text(path: &str) -> String {
        String::from_utf8(read(&root().join(path)).unwrap()).unwrap()
    }

    /// Whoever replaces one of these files must also say where the new one comes from.
    #[test]
    fn bundled_binaries_are_the_documented_ones() {
        let compliance = text("COMPLIANCE.md");
        for file in [
            "vendor/arm64-v8a/libXlorie.so",
            "assets/bootstrap-aarch64.zip",
            "assets/sunset-wave-wallpaper.jpg",
        ] {
            let sum: String = Sha256::digest(read(&root().join(file)).unwrap())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert!(
                compliance.contains(&sum),
                "{file} has SHA-256 {sum}, which COMPLIANCE.md does not list"
            );
            if file.ends_with(".so") {
                assert!(text("vendor/libXlorie/README.md").contains(&sum));
            }
        }
    }

    #[test]
    fn every_bootstrap_package_has_a_source() {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(
            read(&root().join("assets/bootstrap-aarch64.zip")).unwrap(),
        ))
        .unwrap();
        let mut status = String::new();
        zip.by_name("var/lib/dpkg/status")
            .unwrap()
            .read_to_string(&mut status)
            .unwrap();
        let list = text("LICENSES/BOOTSTRAP.txt");
        let field = |p: &str, name: &str| {
            p.lines()
                .find_map(|l| l.strip_prefix(name))
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let packages: Vec<&str> = status
            .split("\n\n")
            .filter(|p| p.contains("Package: "))
            .collect();
        assert_eq!(packages.len(), 79);
        for p in packages {
            let head = format!(
                "\n{} {}\n    Recipe: ",
                field(p, "Package:"),
                field(p, "Version:")
            );
            let entry = list
                .split_once(&head)
                .unwrap_or_else(|| panic!("{head} is not in LICENSES/BOOTSTRAP.txt"))
                .1;
            assert!(
                entry.lines().nth(1).unwrap().starts_with("    Source: "),
                "{head}"
            );
        }
    }
}
