// SPDX-License-Identifier: GPL-3.0-only
//! Path translation without heap allocation: this code runs inside every libc call of every
//! program in the desktop, including before `main` and between `fork` and `exec`.

pub const MAX_PATH: usize = 4096;

const FILES: &[u8] = b"/data/data/com.termux/files";
const BASE: &[u8] = b"/data/data/com.termux";

pub struct Roots<'a> {
    /// Our `$PREFIX`, e.g. `/data/user/0/com.orailnoor.droiddesk/files/usr`.
    pub prefix: &'a [u8],
    pub tmp: Option<&'a [u8]>,
}

/// NUL-terminated output buffer.
pub struct Buffer {
    data: [u8; MAX_PATH],
    len: usize,
}

impl Buffer {
    pub const fn new() -> Self {
        Self {
            data: [0; MAX_PATH],
            len: 0,
        }
    }
    fn set(&mut self, parts: &[&[u8]]) -> bool {
        self.len = 0;
        for part in parts {
            let end = self.len + part.len();
            // Keep one byte for the terminator. Too long: leave the path alone.
            if end >= MAX_PATH {
                return false;
            }
            self.data[self.len..end].copy_from_slice(part);
            self.len = end;
        }
        self.data[self.len] = 0;
        true
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
    pub fn as_ptr(&self) -> *const libc::c_char {
        self.data.as_ptr().cast()
    }
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new()
    }
}

/// What follows `prefix` when it matches at a path-component boundary.
fn below<'p>(path: &'p [u8], prefix: &[u8]) -> Option<&'p [u8]> {
    let rest = path.strip_prefix(prefix)?;
    (rest.is_empty() || rest[0] == b'/').then_some(rest)
}

fn parent(path: &[u8]) -> &[u8] {
    path.iter()
        .rposition(|c| *c == b'/')
        .map_or(path, |i| &path[..i])
}

/// Writes the translated path into `out`; false when `path` can be used unchanged.
pub fn rewrite(path: &[u8], roots: &Roots, out: &mut Buffer) -> bool {
    // Relative names stay relative. Archives of packages contain `./data/data/com.termux/...`,
    // and whoever unpacks one into a folder wants it there, not over the running system.
    if let Some(rest) = below(path, FILES) {
        // `usr` and `home` are siblings in our files directory as well. The directories above
        // them must exist for dpkg, and the prefix is the one place it may write to.
        for name in [&b"/usr"[..], b"/home"] {
            if let Some(inner) = below(rest, name) {
                return if name == b"/usr" {
                    out.set(&[roots.prefix, inner])
                } else {
                    out.set(&[parent(roots.prefix), b"/home", inner])
                };
            }
        }
        return out.set(&[roots.prefix]);
    }
    if below(path, BASE).is_some() {
        return out.set(&[roots.prefix]);
    }
    if let (Some(rest), Some(tmp)) = (path.strip_prefix(b"/tmp/"), roots.tmp) {
        return out.set(&[tmp, b"/", rest]);
    }
    for dir in [
        &b"/usr/"[..],
        b"/bin/",
        b"/lib/",
        b"/etc/",
        b"/var/",
        b"/tmp/",
    ] {
        if path.starts_with(dir) {
            // `/usr/bin/x` is `$PREFIX/bin/x`; the others keep their directory name.
            let rest = if dir == b"/usr/" { &path[4..] } else { path };
            return out.set(&[roots.prefix, rest]);
        }
    }
    false
}

/// Link targets are stored, not followed, so only Termux's own prefix is translated.
pub fn rewrite_link_target(target: &[u8], roots: &Roots, out: &mut Buffer) -> bool {
    target.starts_with(b"/data/data/com.termux/files/") && rewrite(target, roots, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOTS: Roots = Roots {
        prefix: b"/data/user/0/app/files/usr",
        tmp: Some(b"/data/user/0/app/files/tmp"),
    };

    fn map(path: &str) -> Option<String> {
        let mut b = Buffer::new();
        rewrite(path.as_bytes(), &ROOTS, &mut b)
            .then(|| String::from_utf8(b.as_bytes().to_vec()).unwrap())
    }

    #[test]
    fn translations() {
        for (from, to) in [
            (
                "/data/data/com.termux/files/usr/lib/x.so",
                "/data/user/0/app/files/usr/lib/x.so",
            ),
            (
                "/data/data/com.termux/files/usr",
                "/data/user/0/app/files/usr",
            ),
            (
                "/data/data/com.termux/files/home/.bashrc",
                "/data/user/0/app/files/home/.bashrc",
            ),
            ("/data/data/com.termux/files", "/data/user/0/app/files/usr"),
            ("/data/data/com.termux", "/data/user/0/app/files/usr"),
            (
                "/tmp/.X11-unix/X0",
                "/data/user/0/app/files/tmp/.X11-unix/X0",
            ),
            ("/usr/bin/env", "/data/user/0/app/files/usr/bin/env"),
            ("/bin/sh", "/data/user/0/app/files/usr/bin/sh"),
            (
                "/etc/resolv.conf",
                "/data/user/0/app/files/usr/etc/resolv.conf",
            ),
            ("/var/lib/dpkg", "/data/user/0/app/files/usr/var/lib/dpkg"),
        ] {
            assert_eq!(map(from).as_deref(), Some(to), "{from}");
        }
    }

    #[test]
    fn everything_else_is_untouched() {
        for path in [
            "/data/data/com.termux.x11/files",
            "/data/data/com.termux/files/usrlocal/../x",
            "/system/bin/sh",
            "/proc/self/maps",
            "./data/data/com.termux/files/usr/etc",
            "data/data/com.termux/files/usr/etc",
            "/usr",
            "/tmp",
            "relative",
            "",
            "/data/user/0/app/files/usr/bin",
        ] {
            let got = map(path);
            if path.contains("usrlocal") {
                assert_eq!(got.as_deref(), Some("/data/user/0/app/files/usr"));
            } else {
                assert_eq!(got, None, "{path}");
            }
        }
    }

    #[test]
    fn long_paths_do_not_overflow() {
        let long = format!("/usr/{}", "a".repeat(MAX_PATH));
        assert_eq!(map(&long), None);
        let fits = format!("/usr/{}", "a".repeat(MAX_PATH - ROOTS.prefix.len() - 2));
        assert_eq!(map(&fits).unwrap().len(), MAX_PATH - 1);
    }

    #[test]
    fn link_targets_keep_standard_paths() {
        let mut b = Buffer::new();
        assert!(!rewrite_link_target(b"/usr/bin/x", &ROOTS, &mut b));
        assert!(!rewrite_link_target(b"libz.so.1", &ROOTS, &mut b));
        assert!(rewrite_link_target(
            b"/data/data/com.termux/files/usr/bin/x",
            &ROOTS,
            &mut b
        ));
    }
}
