// SPDX-License-Identifier: GPL-3.0-only
//! Installing the bundled Termux bootstrap into the app's private prefix.
use crate::aside::{self, State};
use crate::{debian, dpkg_shim, elf, env, relocate};
use droiddesk_core::{fsutil, AppPaths, Error, IoContext, Progress, Result, TERMUX_PREFIX};
use droiddesk_security as security;
use std::fs;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

const ARROW: char = '\u{2190}';
const ELF_MARKER: &str = ".elf_runpaths_patched";
const TEXT_MARKER: &str = ".relocated_text_paths_v5";

/// Files that must be marked executable; zip entries carry no modes here.
const EXECUTABLE_DIRS: &[&str] = &["bin", "libexec", "lib/apt/methods", "lib/bash"];

pub fn is_installed(paths: &AppPaths) -> bool {
    paths.bootstrap_marker().exists() && paths.bin().join("bash").exists()
}

/// What is at the place of the prefix.
pub fn state(paths: &AppPaths) -> Result<State> {
    aside::state(&paths.prefix(), |p| p.join("bin/bash").exists())
}

/// Copy of the helper inside the prefix. Commands in `bin` are symlinks to it.
pub fn installed_helper(paths: &AppPaths) -> PathBuf {
    paths.prefix().join("libexec/droiddesk/helper")
}

/// Unpacks the bootstrap when it is missing, then refreshes everything DroidDesk manages inside
/// the prefix. The refresh runs on every start because an app update replaces the helper.
/// A prefix that lacks its shell is left alone: it holds the packages and data of the user.
pub fn ensure<R: Read + Seek>(
    paths: &AppPaths,
    open: impl FnOnce() -> Result<R>,
    progress: &dyn Progress,
) -> Result<()> {
    crate::snapshot::recover_home(&paths.home())?;
    for dir in [paths.tmp(), paths.home(), paths.x11_socket_dir()] {
        fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
    }
    let state = state(paths)?;
    if state == State::Unusable {
        return Err(Error::NotReady("The Linux system is damaged: its shell is missing. Nothing was changed. Run the setup again to begin anew beside it.".into()));
    }
    if state == State::Absent {
        progress.step(0.0, "Extracting native Termux bootstrap...");
        fsutil::remove_any(&paths.bootstrap_marker())?;
        // Unpack beside the prefix and rename, so an interrupted extraction is never mistaken
        // for a finished one.
        let staging = paths.files.join("usr-staging");
        fsutil::remove_any(&staging)?;
        extract(open()?, &staging, progress)?;
        restore_symlinks(&staging, &paths.prefix())?;
        // Fails if the folder is not empty.
        fs::rename(&staging, paths.prefix()).context("activate bootstrap")?;
    }
    refresh(paths)?;
    if !paths.bootstrap_marker().exists() {
        fsutil::write_atomic(&paths.bootstrap_marker(), b"DroidDesk native bootstrap\n")?;
    }
    progress.step(1.0, "Bootstrap environment ready");
    Ok(())
}

fn extract<R: Read + Seek>(source: R, target: &Path, progress: &dyn Progress) -> Result<()> {
    let mut zip = zip::ZipArchive::new(source)
        .map_err(|e| Error::other(format!("bootstrap archive: {e}")))?;
    let count = zip.len();
    for i in 0..count {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| Error::other(format!("bootstrap entry {i}: {e}")))?;
        let out = security::safe_join(
            target,
            &entry
                .name()
                .map_err(|e| Error::other(format!("bootstrap entry {i}: {e}")))?,
        )?;
        if entry.is_dir() {
            fs::create_dir_all(&out).context(format!("create {}", out.display()))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).context(format!("create {}", parent.display()))?;
        }
        let mut file = fs::File::create(&out).context(format!("create {}", out.display()))?;
        std::io::copy(&mut entry, &mut file).context(format!("extract {}", out.display()))?;
        drop(file);
        let relative = out.strip_prefix(target).unwrap_or(&out);
        if EXECUTABLE_DIRS.iter().any(|d| relative.starts_with(d)) {
            fsutil::set_mode(&out, 0o755)?;
        }
        if i % 200 == 0 {
            progress.step(
                i as f32 / count as f32 * 0.8,
                "Extracting native Termux bootstrap...",
            );
        }
    }
    Ok(())
}

/// Recreates the links listed in `SYMLINKS.txt` (`target←./link`).
fn restore_symlinks(staging: &Path, final_prefix: &Path) -> Result<()> {
    let list = staging.join("SYMLINKS.txt");
    let text = fs::read_to_string(&list).context("read SYMLINKS.txt")?;
    let mut created = 0;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((target, link)) = line.split_once(ARROW) else {
            return Err(Error::Invalid(format!(
                "malformed SYMLINKS.txt line: {line}"
            )));
        };
        let link = security::safe_join(staging, link.trim())?;
        let target = target.trim();
        let target = match target.strip_prefix(TERMUX_PREFIX) {
            Some(rest) => final_prefix.join(rest.trim_start_matches('/')),
            None => PathBuf::from(target),
        };
        fsutil::replace_symlink(&target, &link)?;
        created += 1;
    }
    fsutil::remove_any(&list)?;
    log::info!("restored {created} symlinks");
    Ok(())
}

/// Files owned by DroidDesk inside the prefix. Idempotent.
pub fn refresh(paths: &AppPaths) -> Result<()> {
    write_apt_config(paths)?;
    ensure_dpkg_state(paths)?;
    install_programs(paths)?;
    install_dpkg_root(paths)?;
    Ok(())
}

/// One-time migrations that touch many files; cheap once the markers exist.
pub fn relocate_all(paths: &AppPaths) -> Result<()> {
    let text = paths.prefix().join(TEXT_MARKER);
    if !text.exists() {
        let configs = relocate::relocate_prefix(paths);
        let scripts = relocate::relocate_scripts(paths, None);
        log::info!("relocated {configs} files and {scripts} scripts");
        fsutil::write_atomic(&text, b"done")?;
    }
    let elf = paths.prefix().join(ELF_MARKER);
    if !elf.exists() {
        let patched = elf::patch_tree(&paths.lib());
        log::info!("patched library paths in {patched} files");
        fsutil::write_atomic(&elf, format!("patched {patched} files").as_bytes())?;
    }
    Ok(())
}

fn write_apt_config(paths: &AppPaths) -> Result<()> {
    let p = paths.prefix().display().to_string();
    let conf = format!(
        r#"Dir "{p}";
Dir::Etc "{p}/etc/apt";
Dir::State "{p}/var/lib/apt";
Dir::State::dpkg "{p}/var/lib/dpkg";
Dir::Cache "{p}/var/cache/apt";
Dir::Log "{p}/var/log/apt";
Dir::Bin::Methods "{p}/lib/apt/methods";
Dir::Bin::dpkg "{p}/bin/dpkg";
Dir::Bin::apt-key "{p}/bin/apt-key";
Acquire::gpgv::Options:: "--homedir={p}/etc/apt/trusted.gpg.d";
Acquire::Retries "3";
Acquire::http::Timeout "30";
Acquire::https::Timeout "30";
DPkg::Lock::Timeout "60";
"#
    );
    fsutil::write(
        &paths
            .prefix()
            .join("etc/apt/apt.conf.d/99-droiddesk-paths.conf"),
        conf,
    )
}

fn ensure_dpkg_state(paths: &AppPaths) -> Result<()> {
    for dir in [
        "etc/dpkg/dpkg.cfg.d",
        "var/cache/apt/archives/partial",
        "var/lib/apt/lists/partial",
        "var/lib/dpkg/info",
        "var/lib/dpkg/alternatives",
        "var/lib/dpkg/updates",
        "var/lib/dpkg/parts",
        "var/lib/dpkg/triggers",
        "var/log/apt",
    ] {
        let dir = paths.prefix().join(dir);
        fs::create_dir_all(&dir).context(format!("create {}", dir.display()))?;
    }
    for file in ["status", "available", "diversions"] {
        let file = paths.prefix().join("var/lib/dpkg").join(file);
        if !file.exists() {
            fsutil::write(&file, "")?;
        }
    }
    Ok(())
}

/// Copies `source` when the installed copy differs.
fn install_file(source: &Path, target: &Path) -> Result<()> {
    let data = fs::read(source).context(format!("read {}", source.display()))?;
    if fs::read(target).is_ok_and(|old| old == data) {
        return Ok(());
    }
    fsutil::write_atomic(target, &data)?;
    fsutil::set_mode(target, 0o755)
}

fn install_programs(paths: &AppPaths) -> Result<()> {
    install_file(&paths.hook(), &env::hook_path(paths))?;
    let helper = installed_helper(paths);
    install_file(&paths.helper(), &helper)?;
    install_file(
        &paths.launch_shim(),
        &paths.prefix().join("libexec/droiddesk/launch"),
    )?;
    let bin = paths.bin();
    dpkg_shim::take_over(&bin.join("dpkg"), &bin.join("dpkg.real"), &helper)?;
    // dpkg enumerates its configuration directory through calls the path hook cannot see on
    // every Android build. Point that one path at the wrapper's working directory.
    relocate::patch_embedded(
        &bin.join("dpkg.real"),
        &format!("{TERMUX_PREFIX}/etc/dpkg"),
        "/proc/self/cwd/etc/dpkg",
    )?;
    dpkg_shim::take_over(
        &bin.join("update-alternatives"),
        &bin.join("update-alternatives.real"),
        &helper,
    )?;
    for name in debian::COMMANDS {
        fsutil::replace_symlink(&helper, &bin.join(name))?;
    }
    Ok(())
}

/// Miniature root in which dpkg finds Termux's absolute paths.
fn install_dpkg_root(paths: &AppPaths) -> Result<()> {
    let root = paths.dpkg_root();
    fsutil::replace_symlink(
        &paths.prefix(),
        &root.join("data/data/com.termux/files/usr"),
    )?;
    fsutil::replace_symlink(
        &paths.prefix().join("var/lib/dpkg"),
        &root.join("var/lib/dpkg"),
    )?;
    fsutil::replace_symlink(&paths.tmp(), &root.join("tmp"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use droiddesk_core::NoProgress;

    pub(crate) fn asset() -> fs::File {
        fs::File::open(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/bootstrap-aarch64.zip"
        ))
        .unwrap()
    }

    pub(crate) fn fake_app(dir: &Path) -> AppPaths {
        let p = AppPaths::new(dir.join("files"), dir.join("cache"), dir.join("lib"));
        for f in [p.helper(), p.hook(), p.launch_shim(), p.close_range_shim()] {
            fsutil::write(&f, format!("payload {}", f.display())).unwrap();
        }
        p
    }

    #[test]
    fn installs_the_shipped_bootstrap() {
        let d = tempfile::tempdir().unwrap();
        let p = fake_app(d.path());
        ensure(&p, || Ok(asset()), &NoProgress).unwrap();
        relocate_all(&p).unwrap();
        assert!(is_installed(&p));
        assert!(fsutil::is_executable(&p.bin().join("bash")));
        assert!(!p.prefix().join("SYMLINKS.txt").exists());
        // Links resolve inside the prefix.
        let readline = p.lib().join("libreadline.so");
        assert!(fs::canonicalize(&readline)
            .unwrap()
            .starts_with(fs::canonicalize(p.prefix()).unwrap()));
        // dpkg and update-alternatives now lead to the helper, the originals are kept.
        assert_eq!(
            fs::read_link(p.bin().join("dpkg")).unwrap(),
            installed_helper(&p)
        );
        assert!(elf::is_elf64(&fs::read(p.bin().join("dpkg.real")).unwrap()));
        assert!(p
            .dpkg_root()
            .join("data/data/com.termux/files/usr/bin/bash")
            .exists());
        // No executable script still points at Termux.
        let mut left = vec![];
        fsutil::walk_files(&p.bin(), &mut |f, _| {
            let data = fs::read(f).unwrap();
            if data.starts_with(b"#!")
                && relocate::find(&data, b"/data/data/com.termux/files").is_some()
            {
                left.push(f.to_path_buf());
            }
        });
        assert!(left.is_empty(), "{left:?}");
        let mut termux_runpaths = 0;
        fsutil::walk_files(&p.lib(), &mut |f, _| {
            termux_runpaths += elf::runpaths(&fs::read(f).unwrap())
                .iter()
                .filter(|r| r.contains("com.termux"))
                .count();
        });
        assert_eq!(termux_runpaths, 0);
    }

    #[test]
    fn update_refreshes_the_helper_and_keeps_user_files() {
        let d = tempfile::tempdir().unwrap();
        let p = fake_app(d.path());
        ensure(&p, || Ok(asset()), &NoProgress).unwrap();
        fsutil::write(&p.home().join("notes"), "mine").unwrap();
        fsutil::write(&p.helper(), "new helper").unwrap();
        ensure(
            &p,
            || -> Result<fs::File> { panic!("must not unpack twice") },
            &NoProgress,
        )
        .unwrap();
        assert_eq!(fs::read(installed_helper(&p)).unwrap(), b"new helper");
        assert_eq!(fs::read(p.home().join("notes")).unwrap(), b"mine");
        assert!(
            elf::is_elf64(&fs::read(p.bin().join("dpkg.real")).unwrap()),
            "the helper must not be saved as dpkg.real"
        );
    }

    #[test]
    fn interrupted_extraction_is_recovered() {
        let d = tempfile::tempdir().unwrap();
        let p = fake_app(d.path());
        let truncated = std::io::Cursor::new(vec![0u8; 100]);
        assert!(ensure(&p, || Ok(truncated), &NoProgress).is_err());
        assert!(!is_installed(&p));
        fsutil::write(&p.files.join("usr-staging/bin/bash"), "half").unwrap();
        ensure(&p, || Ok(asset()), &NoProgress).unwrap();
        assert!(is_installed(&p) && !p.files.join("usr-staging").exists());
    }

    #[test]
    fn hostile_archives_cannot_escape() {
        let d = tempfile::tempdir().unwrap();
        let p = fake_app(d.path());
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        zip.start_file("../../evil", zip::write::SimpleFileOptions::default())
            .unwrap();
        let data = zip.finish().unwrap();
        assert!(ensure(&p, || Ok(data), &NoProgress).is_err());
        assert!(!d.path().join("evil").exists());
    }

    #[test]
    fn a_damaged_prefix_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let p = fake_app(d.path());
        ensure(&p, || Ok(asset()), &NoProgress).unwrap();
        fsutil::write(&p.prefix().join("var/lib/mysql/data"), "mine").unwrap();
        fs::remove_file(p.bin().join("bash")).unwrap();
        for _ in 0..2 {
            let r = ensure(
                &p,
                || -> Result<fs::File> { panic!("must not unpack over it") },
                &NoProgress,
            );
            assert!(r.unwrap_err().to_string().contains("Nothing was changed"));
            assert_eq!(
                fs::read(p.prefix().join("var/lib/mysql/data")).unwrap(),
                b"mine"
            );
        }
        // The user agreed to begin again.
        let old = aside::set_aside(&p.files, droiddesk_core::RuntimeMode::Native)
            .unwrap()
            .unwrap();
        ensure(&p, || Ok(asset()), &NoProgress).unwrap();
        assert!(is_installed(&p));
        assert_eq!(
            fs::read(p.files.join(old).join("var/lib/mysql/data")).unwrap(),
            b"mine"
        );
    }
}
