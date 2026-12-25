// SPDX-License-Identifier: GPL-3.0-only
//! Stops an installation that will not fit before it begins to unpack.
use droiddesk_core::{text::format_bytes, Error};
use std::cell::{Cell, RefCell};

/// Android itself needs room to work.
const RESERVE: u64 = 100 << 20;

/// Reads apt's own estimate while apt runs.
pub struct SpaceGuard {
    free: Option<u64>,
    text: RefCell<String>,
    /// Set once the estimate was read; `true` if it does not fit.
    short: Cell<Option<bool>>,
    needed: Cell<u64>,
}

impl SpaceGuard {
    /// `free` is what the storage has left, if that is known.
    pub fn new(free: Option<u64>) -> Self {
        Self {
            free,
            text: RefCell::default(),
            short: Cell::new(None),
            needed: Cell::new(0),
        }
    }

    pub fn feed(&self, data: &[u8]) {
        let Some(free) = self.free.filter(|_| self.short.get().is_none()) else {
            return;
        };
        let mut text = self.text.borrow_mut();
        text.push_str(&String::from_utf8_lossy(data));
        if let Some(needed) = needed(&text) {
            self.needed.set(needed);
            self.short.set(Some(needed + RESERVE > free));
        } else if text.len() > 1 << 20 {
            self.short.set(Some(false));
        }
    }

    /// apt should be asked to stop.
    pub fn is_short(&self) -> bool {
        self.short.get() == Some(true)
    }

    pub fn error(&self) -> Error {
        let free = self.free.unwrap_or(0);
        Error::StorageFull(format!(
            "This needs {}, and {} are free. Nothing was installed.",
            format_bytes(self.needed.get() + RESERVE),
            format_bytes(free)
        ))
    }
}

/// Bytes for the download and for the installed files, from the lines that apt prints before it
/// begins. `None` until both are there.
fn needed(text: &str) -> Option<u64> {
    let line = |start: &str| text.lines().find_map(|l| l.strip_prefix(start));
    // The last line may still be cut in the middle.
    let after = line("After this operation, ").filter(|l| l.ends_with('.'))?;
    let used = if after.contains("will be used") {
        amount(after)?
    } else {
        0
    };
    // "Need to get 59.1 MB/70.0 MB of archives.": the first is what is still missing.
    let download = line("Need to get ").and_then(amount).unwrap_or(0);
    Some(used + download)
}

/// "1,024 kB of ..." or "59.1 MB/70.0 MB ...", in powers of 1000 like apt.
fn amount(text: &str) -> Option<u64> {
    let (number, rest) = text.split_once(' ')?;
    let number: f64 = number.replace(',', "").parse().ok()?;
    let unit: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
    let factor = match unit.as_str() {
        "B" => 1.0,
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        _ => return None,
    };
    Some((number * factor) as u64)
}

/// The reason behind a failure if it was a full storage. apt itself only repeats that dpkg was
/// interrupted.
pub fn is_full(output: &str) -> bool {
    output.contains("No space left on device") || output.contains("enough free space in")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_are_read_from_pieces() {
        let text = "0 upgraded, 5 newly installed.\nNeed to get 59.1 MB/70.0 MB of archives.\nAfter this operation, 261 MB of additional disk space will be used.\nGet:1 x\n";
        for (free, short) in [(500 << 20, false), (300 << 20, true), (0, true)] {
            let g = SpaceGuard::new(Some(free));
            for piece in text.as_bytes().chunks(7) {
                g.feed(piece);
            }
            assert_eq!(g.is_short(), short);
            assert_eq!(g.needed.get(), 320_100_000);
        }
        let g = SpaceGuard::new(None);
        g.feed(text.as_bytes());
        assert!(!g.is_short(), "without knowledge nothing is stopped");
        assert_eq!(needed("Need to get 1,024 kB of archives.\nAfter this operation, 12 MB disk space will be freed.\n"), Some(1_024_000));
        assert_eq!(
            needed("Need to get 5 MB of archives.\nAfter this operation, 26"),
            None
        );
    }

    #[test]
    fn full_storage_is_recognised() {
        assert!(is_full(
            "cannot copy extracted data: failed to write (No space left on device)"
        ));
        assert!(is_full(
            "E: You don't have enough free space in /var/cache/apt/archives/."
        ));
        assert!(!is_full("E: dpkg was interrupted"));
    }
}
