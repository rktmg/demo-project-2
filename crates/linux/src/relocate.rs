// SPDX-License-Identifier: GPL-3.0-only
//! Rewriting Termux's absolute paths inside scripts and configuration files.
use droiddesk_core::{fsutil, AppPaths, IoContext, Result, TERMUX_FILES, TERMUX_PREFIX};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Extensions whose content is configuration that may name the prefix.
const CONFIG_EXTENSIONS: &[&str] = &[
    "service", "desktop", "conf", "xml", "pc", "cmake", "la", "prl", "sh", "pl", "py", "rb",
    "json", "ini",
];
/// dpkg compares these with the archive; they must keep Termux's paths.
const DPKG_DATABASE_EXTENSIONS: &[&str] = &["list", "md5sums", "conffiles"];
const MAX_SCRIPT: u64 = 1024 * 1024;

pub fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn replace_all(data: &[u8], from: &[u8], to: &[u8]) -> Option<Vec<u8>> {
    let mut at = find(data, from)?;
    let mut out = Vec::with_capacity(data.len() + 64);
    let mut rest = data;
    loop {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(to);
        rest = &rest[at + from.len()..];
        match find(rest, from) {
            Some(next) => at = next,
            None => break,
        }
    }
    out.extend_from_slice(rest);
    Some(out)
}

/// Relocated text, or `None` when nothing needs to change. `usr` and `home` keep their names
/// below our files directory, so replacing the common parent covers both.
pub fn relocate_text(data: &[u8], paths: &AppPaths) -> Option<Vec<u8>> {
    replace_all(
        data,
        TERMUX_FILES.as_bytes(),
        paths.files.as_os_str().as_encoded_bytes(),
    )
}

fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8192)].contains(&0)
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn relocate_file(path: &Path, paths: &AppPaths) -> Result<bool> {
    let data = fs::read(path).context(format!("read {}", path.display()))?;
    if is_binary(&data) {
        return Ok(false);
    }
    let Some(next) = relocate_text(&data, paths) else {
        return Ok(false);
    };
    fsutil::replace_contents(path, &next)?;
    Ok(true)
}

fn count_ok(results: impl Iterator<Item = Result<bool>>) -> usize {
    results
        .filter(|r| match r {
            Ok(changed) => *changed,
            Err(e) => {
                log::warn!("not relocated: {e}");
                false
            }
        })
        .count()
}

/// Rewrites scripts and configuration files across the prefix.
pub fn relocate_prefix(paths: &AppPaths) -> usize {
    let prefix = paths.prefix();
    let mut files = vec![];
    for dir in ["bin", "libexec", "share", "etc", "var/lib/dpkg/info"] {
        fsutil::walk_files(&prefix.join(dir), &mut |path, _| {
            let ext = extension(path);
            if DPKG_DATABASE_EXTENSIONS.contains(&ext.as_str())
                && path.parent() == Some(&prefix.join("var/lib/dpkg/info"))
            {
                return;
            }
            if CONFIG_EXTENSIONS.contains(&ext.as_str()) || starts_with_shebang(path) {
                files.push(path.to_path_buf());
            }
        });
    }
    count_ok(files.iter().map(|f| relocate_file(f, paths)))
}

fn starts_with_shebang(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 2];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == b"#!"
}

/// Rewrites executable scripts. With `since`, only files whose inode changed at or after that
/// time (seconds) are looked at; this runs after every dpkg invocation.
///
/// apt unpacks and configures in separate dpkg runs, so maintainer scripts are fixed before
/// they execute.
pub fn relocate_scripts(paths: &AppPaths, since: Option<i64>) -> usize {
    let prefix = paths.prefix();
    let info = prefix.join("var/lib/dpkg/info");
    let mut files = vec![];
    for dir in ["bin", "libexec", "lib", "opt", "share", "var/lib/dpkg/info"] {
        fsutil::walk_files(&prefix.join(dir), &mut |path, meta| {
            let recent = since.is_none_or(|t| meta.ctime() >= t);
            if !recent || meta.mode() & 0o100 == 0 || meta.size() > MAX_SCRIPT {
                return;
            }
            let in_info = path.parent() == Some(&info);
            let wanted = if in_info {
                !DPKG_DATABASE_EXTENSIONS.contains(&extension(path).as_str())
            } else {
                starts_with_shebang(path)
            };
            if wanted {
                files.push(path.to_path_buf());
            }
        });
    }
    count_ok(files.iter().map(|f| {
        let data = fs::read(f).context(format!("read {}", f.display()))?;
        if find(&data, TERMUX_FILES.as_bytes()).is_none() {
            Ok(false)
        } else {
            relocate_file(f, paths)
        }
    }))
}

/// Replaces a NUL-terminated path compiled into a binary with a shorter one.
pub fn patch_embedded(path: &Path, old: &str, new: &str) -> Result<bool> {
    if new.len() > old.len() || !path.is_file() {
        return Ok(false);
    }
    let mut data = fs::read(path).context(format!("read {}", path.display()))?;
    let (old, mut changed, mut at) = (old.as_bytes(), false, 0);
    while let Some(i) = find(&data[at..], old) {
        let start = at + i;
        let end = start + old.len();
        // Longer strings that merely start with `old` are kept: they continue with their own suffix.
        if data.get(end).is_none_or(|c| *c == 0) {
            data[start..end].fill(0);
            data[start..start + new.len()].copy_from_slice(new.as_bytes());
            changed = true;
        }
        at = end;
    }
    if changed {
        fsutil::replace_contents(path, &data)?;
    }
    Ok(changed)
}

/// Commands that Xfce compiled in as absolute Termux paths.
pub fn patch_xfce(paths: &AppPaths) -> Result<()> {
    patch_embedded(
        &paths.bin().join("xfce4-session"),
        &format!("{TERMUX_PREFIX}/bin/iceauth"),
        "iceauth",
    )?;
    patch_embedded(
        &paths.bin().join("xfce4-panel"),
        &format!("{TERMUX_PREFIX}/lib/xfce4/panel/migrate"),
        "migrate",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn setup() -> (tempfile::TempDir, AppPaths) {
        let d = tempfile::tempdir().unwrap();
        let p = AppPaths::new(
            d.path().join("files"),
            d.path().join("cache"),
            d.path().join("lib"),
        );
        (d, p)
    }
    fn put(paths: &AppPaths, rel: &str, data: &[u8], mode: u32) -> std::path::PathBuf {
        let f = paths.prefix().join(rel);
        fsutil::write(&f, data).unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(mode)).unwrap();
        f
    }

    #[test]
    fn scripts_and_configs_are_relocated_but_not_the_dpkg_database() {
        let (_d, p) = setup();
        let script = put(
            &p,
            "bin/tool",
            b"#!/data/data/com.termux/files/usr/bin/bash\ncd /data/data/com.termux/files/home\n",
            0o755,
        );
        let conf = put(
            &p,
            "etc/x.conf",
            b"dir=/data/data/com.termux/files/usr/share",
            0o644,
        );
        let list = put(
            &p,
            "var/lib/dpkg/info/x.list",
            b"/data/data/com.termux/files/usr/bin/tool\n",
            0o644,
        );
        let data = put(
            &p,
            "share/data.txt",
            b"/data/data/com.termux/files/usr",
            0o644,
        );
        let elf = put(
            &p,
            "bin/elf",
            b"\x7fELF\0/data/data/com.termux/files/usr",
            0o755,
        );
        assert_eq!(relocate_prefix(&p), 2);
        let text = fs::read_to_string(&script).unwrap();
        assert_eq!(
            text,
            format!("#!{0}/usr/bin/bash\ncd {0}/home\n", p.files.display())
        );
        assert_eq!(
            fs::metadata(&script).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert!(fs::read_to_string(&conf)
            .unwrap()
            .contains(&p.prefix().display().to_string()));
        for untouched in [&list, &data, &elf] {
            assert!(find(&fs::read(untouched).unwrap(), TERMUX_PREFIX.as_bytes()).is_some());
        }
    }

    #[test]
    fn incremental_pass_only_touches_changed_scripts() {
        let (_d, p) = setup();
        let postinst = put(&p, "var/lib/dpkg/info/cups.postinst", b"#!/data/data/com.termux/files/usr/bin/sh\nmkdir -p /data/data/com.termux/files/usr/var\n", 0o755);
        let sums = put(
            &p,
            "var/lib/dpkg/info/cups.md5sums",
            b"data/data/com.termux/files/usr/x /data/data/com.termux/files",
            0o755,
        );
        assert_eq!(relocate_scripts(&p, Some(i64::MAX)), 0);
        assert_eq!(relocate_scripts(&p, Some(0)), 1);
        assert!(!fs::read_to_string(postinst).unwrap().contains("com.termux"));
        assert!(fs::read_to_string(sums).unwrap().contains("com.termux"));
        assert_eq!(relocate_scripts(&p, None), 0);
    }

    #[test]
    fn embedded_paths_keep_the_file_size() {
        let (_d, p) = setup();
        let f = put(&p, "bin/dpkg.real", b"A\0/data/data/com.termux/files/usr/etc/dpkg\0/data/data/com.termux/files/usr/etc/dpkg/origins\0B", 0o755);
        let before = fs::read(&f).unwrap().len();
        assert!(patch_embedded(
            &f,
            "/data/data/com.termux/files/usr/etc/dpkg",
            "/proc/self/cwd/etc/dpkg"
        )
        .unwrap());
        let after = fs::read(&f).unwrap();
        assert_eq!(after.len(), before);
        assert!(find(&after, b"\0/proc/self/cwd/etc/dpkg\0").is_some());
        assert!(find(&after, b"/usr/etc/dpkg/origins\0B").is_some());
        assert!(!patch_embedded(&f, "x", "longer").unwrap());
    }
}
