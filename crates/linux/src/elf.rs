// SPDX-License-Identifier: GPL-3.0-only
//! In-place RPATH/RUNPATH rewriting for 64-bit little-endian ELF files.
//!
//! Termux binaries carry `/data/data/com.termux/files/usr/lib` as their library path. The string
//! table cannot grow, so a replacement must fit; `${ORIGIN}`-relative forms cover long prefixes.
use droiddesk_core::{fsutil, IoContext, Result, TERMUX_PREFIX};
use std::io::Read;
use std::path::Path;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const DT_NULL: u64 = 0;
const DT_STRTAB: u64 = 5;
const DT_STRSZ: u64 = 10;
const DT_RPATH: u64 = 15;
const DT_RUNPATH: u64 = 29;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)?.try_into().ok().map(u32::from_le_bytes)
}
fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at.checked_add(8)?)?
        .try_into()
        .ok()
        .map(u64::from_le_bytes)
}
fn usize_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u64_at(b, at)?).ok()
}

pub fn is_elf64(header: &[u8]) -> bool {
    header.len() >= 6 && header.starts_with(b"\x7fELF\x02\x01")
}

struct Segment {
    kind: u32,
    offset: usize,
    vaddr: u64,
    filesz: usize,
}

fn segments(b: &[u8]) -> Option<Vec<Segment>> {
    let phoff = usize_at(b, 32)?;
    let entsize = u16_at(b, 54)? as usize;
    let count = u16_at(b, 56)? as usize;
    if entsize < 56 {
        return None;
    }
    (0..count)
        .map(|i| {
            let at = phoff.checked_add(i * entsize)?;
            Some(Segment {
                kind: u32_at(b, at)?,
                offset: usize_at(b, at + 8)?,
                vaddr: u64_at(b, at + 16)?,
                filesz: usize_at(b, at + 32)?,
            })
        })
        .collect()
}

/// File ranges (start, length) of every RPATH and RUNPATH string.
fn library_paths(b: &[u8]) -> Option<Vec<(usize, usize)>> {
    let segments = segments(b)?;
    let dynamic = segments.iter().find(|s| s.kind == PT_DYNAMIC)?;
    let (mut strtab, mut strsz, mut offsets) = (None, None, vec![]);
    for i in 0..dynamic.filesz / 16 {
        let at = dynamic.offset.checked_add(i * 16)?;
        let value = u64_at(b, at + 8)?;
        match u64_at(b, at)? {
            DT_NULL => break,
            DT_STRTAB => strtab = Some(value),
            DT_STRSZ => strsz = usize::try_from(value).ok(),
            DT_RPATH | DT_RUNPATH => offsets.push(usize::try_from(value).ok()?),
            _ => {}
        }
    }
    let (strtab, strsz) = (strtab?, strsz?);
    let load = segments
        .iter()
        .find(|s| s.kind == PT_LOAD && strtab >= s.vaddr && strtab - s.vaddr < s.filesz as u64)?;
    let table = load
        .offset
        .checked_add(usize::try_from(strtab - load.vaddr).ok()?)?;
    let end = table.checked_add(strsz)?.min(b.len());
    Some(
        offsets
            .into_iter()
            .filter_map(|o| {
                let start = table.checked_add(o).filter(|s| *s < end)?;
                let len = b[start..end].iter().position(|c| *c == 0)?;
                Some((start, len))
            })
            .collect(),
    )
}

/// Current library search paths, for diagnostics and tests.
pub fn runpaths(b: &[u8]) -> Vec<String> {
    library_paths(b)
        .unwrap_or_default()
        .into_iter()
        .map(|(s, l)| String::from_utf8_lossy(&b[s..s + l]).into_owned())
        .collect()
}

/// Rewrites the paths in `bytes`; `in_lib_dir` tells whether the file sits directly in `new_lib`.
pub fn patch_bytes(bytes: &mut [u8], new_lib: &str, in_lib_dir: bool) -> bool {
    if !is_elf64(bytes) {
        return false;
    }
    let old = format!("{TERMUX_PREFIX}/lib");
    let old_dri = format!("{old}/dri");
    let origin = "${ORIGIN}";
    let replacement = if new_lib.len() <= old.len() {
        new_lib
    } else if in_lib_dir {
        origin
    } else {
        "${ORIGIN}/../lib"
    };
    let mut changed = false;
    for (start, len) in library_paths(bytes).unwrap_or_default() {
        let Ok(current) = std::str::from_utf8(&bytes[start..start + len]) else {
            continue;
        };
        if !current.contains(&old) {
            continue;
        }
        let next = current.replace(&old_dri, origin).replace(&old, replacement);
        if next.len() <= len {
            bytes[start..start + len].fill(0);
            bytes[start..start + next.len()].copy_from_slice(next.as_bytes());
            changed = true;
        }
    }
    changed
}

pub fn patch_file(path: &Path, new_lib: &Path) -> Result<bool> {
    let mut head = [0u8; 6];
    let mut file = std::fs::File::open(path).context(format!("open {}", path.display()))?;
    if file.read_exact(&mut head).is_err() || !is_elf64(&head) {
        return Ok(false);
    }
    drop(file);
    let mut bytes = std::fs::read(path).context(format!("read {}", path.display()))?;
    if !patch_bytes(
        &mut bytes,
        &new_lib.to_string_lossy(),
        path.parent() == Some(new_lib),
    ) {
        return Ok(false);
    }
    fsutil::replace_contents(path, &bytes)?;
    Ok(true)
}

/// Patches every ELF file below `lib_dir`; returns how many changed.
pub fn patch_tree(lib_dir: &Path) -> usize {
    let mut files = vec![];
    fsutil::walk_files(lib_dir, &mut |path, _| files.push(path.to_path_buf()));
    let patch = |f: &std::path::PathBuf| match patch_file(f, lib_dir) {
        Ok(changed) => changed,
        Err(e) => {
            log::warn!("runpath not patched: {e}");
            false
        }
    };
    files.iter().filter(|f| patch(f)).count()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Minimal ELF64 with one PT_LOAD, one PT_DYNAMIC and a RUNPATH string.
    pub(crate) fn sample(runpath: &str) -> Vec<u8> {
        let mut b = vec![0u8; 64 + 2 * 56];
        b[..6].copy_from_slice(b"\x7fELF\x02\x01");
        let dynamic = b.len();
        let strtab = dynamic + 4 * 16;
        let strings = format!("\0{runpath}\0libc.so\0");
        let vbase = 0x10000u64;
        b[32..40].copy_from_slice(&64u64.to_le_bytes());
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&2u16.to_le_bytes());
        let total = strtab + strings.len();
        for (i, (kind, off, size)) in [(PT_LOAD, 0usize, total), (PT_DYNAMIC, dynamic, 64)]
            .into_iter()
            .enumerate()
        {
            let at = 64 + i * 56;
            b[at..at + 4].copy_from_slice(&kind.to_le_bytes());
            b[at + 8..at + 16].copy_from_slice(&(off as u64).to_le_bytes());
            b[at + 16..at + 24].copy_from_slice(&(vbase + off as u64).to_le_bytes());
            b[at + 32..at + 40].copy_from_slice(&(size as u64).to_le_bytes());
        }
        for (tag, val) in [
            (DT_STRTAB, vbase + strtab as u64),
            (DT_STRSZ, strings.len() as u64),
            (DT_RUNPATH, 1),
            (DT_NULL, 0),
        ] {
            b.extend_from_slice(&tag.to_le_bytes());
            b.extend_from_slice(&val.to_le_bytes());
        }
        b.extend_from_slice(strings.as_bytes());
        b
    }

    #[test]
    fn long_prefixes_become_origin_relative() {
        let lib = "/data/user/0/com.orailnoor.droiddesk/files/usr/lib";
        let mut b = sample("/data/data/com.termux/files/usr/lib");
        let len = b.len();
        assert!(patch_bytes(&mut b, lib, true));
        assert_eq!(runpaths(&b), ["${ORIGIN}"]);
        assert_eq!(b.len(), len);
        assert!(
            b.windows(9).any(|w| w == b"\0libc.so\0"),
            "neighbouring strings must survive"
        );
        let mut b = sample("/data/data/com.termux/files/usr/lib");
        assert!(patch_bytes(&mut b, lib, false));
        assert_eq!(runpaths(&b), ["${ORIGIN}/../lib"]);
    }

    #[test]
    fn combined_and_short_paths() {
        let mut b =
            sample("/data/data/com.termux/files/usr/lib/dri:/data/data/com.termux/files/usr/lib");
        assert!(patch_bytes(&mut b, "/f/usr/lib", false));
        assert_eq!(runpaths(&b), ["${ORIGIN}:/f/usr/lib"]);
        assert!(
            !patch_bytes(&mut b, "/f/usr/lib", false),
            "second pass changes nothing"
        );
    }

    #[test]
    fn damaged_files_are_left_alone() {
        let good = sample("/data/data/com.termux/files/usr/lib");
        for cut in 0..good.len() {
            let mut b = good[..cut].to_vec();
            let _ = patch_bytes(&mut b, "/f", false);
        }
        for i in 0..good.len() {
            let mut b = good.clone();
            b[i] = 0xff;
            let _ = patch_bytes(&mut b, "/f", false);
        }
    }

    #[test]
    fn real_bootstrap_binaries() {
        let zip = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/bootstrap-aarch64.zip"
        );
        let mut zip = zip::ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
        for name in ["bin/bash", "bin/dpkg", "bin/apt"] {
            let mut bytes = vec![];
            zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
            assert_eq!(
                runpaths(&bytes),
                ["/data/data/com.termux/files/usr/lib"],
                "{name}"
            );
            assert!(patch_bytes(
                &mut bytes,
                "/data/user/0/com.orailnoor.droiddesk/files/usr/lib",
                false
            ));
            assert_eq!(runpaths(&bytes), ["${ORIGIN}/../lib"]);
        }
    }
}
