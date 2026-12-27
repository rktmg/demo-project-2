// SPDX-License-Identifier: GPL-3.0-only
//! Collects the source of everything in the APK that is not in this repository. The licenses ask
//! for it next to the APK, and other people's servers may go away.
use crate::{cargo, read, root, run, write, Res};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

const README: &str = "\
Third-party source of DroidDesk VERSION
=======================================

Together with DroidDesk's own source archive of the same version this is the complete source of the
APK. The notices are in THIRD_PARTY_NOTICES.md of that archive.

termux-x11/    The X server libXlorie.so with all its parts, and DroidDesk's change already applied.
               Build: vendor/libXlorie/README.md of DroidDesk.
mesa_*.tar.xz  The Turnip driver, unchanged. Build: vendor/turnip/README.md of DroidDesk.
rust-crates/   All Rust libraries that Cargo.lock names. To build with them, add the lines of
               config.toml to .cargo/config.toml of DroidDesk and correct the path in them.

Tools that are not included: RUST, Android's NDK or another Clang, and for the X server CMake,
Bison and Python.

PRoot and talloc are in DroidDesk's own archive, in the folder vendor.
";

fn at(e: impl std::fmt::Display, path: &Path) -> String {
    format!("{}: {e}", path.display())
}

/// Puts one commit into `folder`. Git itself refuses content that does not belong to the commit.
fn fetch_commit(folder: &Path, commit: &str, addresses: &[&str]) -> Res<()> {
    let git =
        |args: &[&str]| -> Res<()> { run(Command::new("git").arg("-C").arg(folder).args(args)) };
    std::fs::create_dir_all(folder).map_err(|e| at(e, folder))?;
    git(&["init", "-q"])?;
    let found = addresses
        .iter()
        .any(|a| git(&["fetch", "-q", "--depth", "1", a, commit]).is_ok());
    if !found {
        return Err(format!("{}: no address has {commit}", folder.display()));
    }
    git(&["checkout", "-q", commit])?;
    git(&["fsck", "--no-dangling"])?;
    let git_dir = folder.join(".git");
    std::fs::remove_dir_all(&git_dir).map_err(|e| at(e, &git_dir))
}

fn fetch_file(target: &Path, sum: &str, addresses: &[&str], local: Option<&Path>) -> Res<()> {
    let name = target.file_name().unwrap_or_default();
    let good = |path: &Path| -> bool {
        read(path).is_ok_and(|d| {
            let hex: String = Sha256::digest(d)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            hex == sum
        })
    };
    if let Some(file) = local.map(|d| d.join(name)).filter(|f| good(f)) {
        std::fs::copy(&file, target).map_err(|e| at(e, &file))?;
        return Ok(());
    }
    for a in addresses {
        let got = run(Command::new("curl").args(["-fL", "-o"]).arg(target).arg(a));
        if got.is_ok() && good(target) {
            return Ok(());
        }
    }
    Err(format!(
        "{}: not found with checksum {sum}",
        target.display()
    ))
}

fn rustc(args: &[&str]) -> Res<String> {
    let out = Command::new("rustc").args(args).output();
    let out = out.map_err(|e| format!("rustc: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn rust_library() -> Res<PathBuf> {
    let path = PathBuf::from(rustc(&["--print", "sysroot"])?)
        .join("lib/rustlib/src/rust/library/Cargo.toml");
    path.exists()
        .then_some(path)
        .ok_or_else(|| "rustup component add rust-src".into())
}

/// Writes the archive to `out`. Files of the list that are already in `local` are not downloaded.
pub fn collect(out: &Path, local: Option<&Path>) -> Res<()> {
    let version = env!("CARGO_PKG_VERSION");
    let name = format!("DroidDesk-{version}-third-party-source");
    let work = root().join("target/sources");
    let folder: PathBuf = work.join(&name);
    if work.exists() {
        std::fs::remove_dir_all(&work).map_err(|e| at(e, &work))?;
    }
    std::fs::create_dir_all(&folder).map_err(|e| at(e, &folder))?;
    let list = root().join("vendor/sources.txt");
    let list = String::from_utf8(read(&list)?).map_err(|e| at(e, &list))?;
    for line in list.lines().filter(|l| !l.starts_with('#')) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts[..] {
            ["git", path, commit, ref addresses @ ..] => {
                fetch_commit(&folder.join(path), commit, addresses)?
            }
            ["file", name, sum, ref addresses @ ..] => {
                fetch_file(&folder.join(name), sum, addresses, local)?
            }
            _ => return Err(format!("vendor/sources.txt: {line}")),
        }
    }
    let patch = root().join("vendor/libXlorie/droiddesk.patch");
    run(Command::new("patch")
        .args(["-p1", "-i"])
        .arg(&patch)
        .arg("-d")
        .arg(folder.join("termux-x11")))?;
    let mut vendor = cargo();
    vendor
        .current_dir(root())
        .args(["vendor", "--locked", "--quiet", "--versioned-dirs"]);
    if std::env::var_os("DROIDDESK_BUILD_STD").is_some() {
        // Also what Rust's own library needs, for those who compile that too.
        vendor.arg("--sync").arg(rust_library()?);
    }
    run(vendor.arg(folder.join("rust-crates")))?;
    write(
        &folder.join("rust-crates/config.toml"),
        b"[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n[source.vendored-sources]\ndirectory = \"/path/to/rust-crates\"\n",
    )?;
    write(
        &folder.join("README.txt"),
        README
            .replace("VERSION", version)
            .replace("RUST", &rustc(&["--version"])?)
            .as_bytes(),
    )?;
    // The same content always gives the same archive.
    run(Command::new("tar")
        .args([
            "--sort=name",
            "--mtime=@0",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
        ])
        .args(["--mode=u+rw,go=rX", "-cJf"])
        .arg(out)
        .arg("-C")
        .arg(&work)
        .arg(&name))?;
    std::fs::remove_dir_all(&work).map_err(|e| at(e, &work))?;
    println!("{}", out.display());
    Ok(())
}
