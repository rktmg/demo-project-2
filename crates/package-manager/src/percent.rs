// SPDX-License-Identifier: GPL-3.0-only
//! How far apt is. With `APT::Status-Fd=1` it writes lines for programs between its text:
//! `dlstatus:12:45.6:Retrieving file 12 of 80` and `pmstatus:vlc:80.5:Unpacking vlc (arm64)`.
use droiddesk_core::Progress;
use std::cell::RefCell;

/// Asks apt for these lines.
pub const OPTION: [&str; 2] = ["-o", "APT::Status-Fd=1"];
const STARTS: [&str; 4] = ["dlstatus:", "pmstatus:", "pmerror:", "pmconffile:"];
/// Share of the time that the download takes.
const DOWNLOAD: f32 = 0.35;

/// Text without the lines for programs. apt may begin one in the middle of its own line.
pub fn strip(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|l| {
            STARTS
                .iter()
                .find_map(|s| l.find(s))
                .map_or(l, |at| &l[..at])
        })
        .collect()
}

/// (0..=1, what to show)
fn parse(line: &str) -> Option<(f32, String)> {
    let at = STARTS[..2].iter().find_map(|s| line.find(s))?;
    let mut parts = line[at..].trim_end().splitn(4, ':');
    let (kind, item) = (parts.next()?, parts.next()?);
    let share = parts.next()?.parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0;
    if kind == "dlstatus" {
        let text = format!("Downloading packages: {:.0}%", share * 100.0);
        return Some((share * DOWNLOAD, text));
    }
    let text = match item {
        "dpkg-exec" => "Installing packages...".into(),
        _ => format!("Installing {}...", item.split(':').next().unwrap_or(item)),
    };
    Some((DOWNLOAD + share * (1.0 - DOWNLOAD), text))
}

/// Splits what apt writes into progress and text for people.
pub struct Reader<'a> {
    pub progress: &'a dyn Progress,
    line: RefCell<String>,
}

impl<'a> Reader<'a> {
    pub fn new(progress: &'a dyn Progress) -> Self {
        Self {
            progress,
            line: RefCell::default(),
        }
    }

    /// Returns the text. A line that is not complete yet is held back only if it may be one for
    /// programs.
    pub fn feed(&self, data: &[u8]) -> String {
        let mut open = self.line.borrow_mut();
        open.push_str(&String::from_utf8_lossy(data));
        let end = open.rfind('\n').map_or(0, |at| at + 1);
        let rest = open.split_off(end);
        let mut text = String::new();
        for line in open.split_inclusive('\n') {
            if let Some((fraction, status)) = parse(line) {
                self.progress.step(fraction, &status);
            }
            text.push_str(&strip(line));
        }
        *open = rest;
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Seen(Mutex<Vec<(u32, String)>>);
    impl Progress for Seen {
        fn step(&self, fraction: f32, status: &str) {
            let percent = (fraction * 100.0).round() as u32;
            self.0.lock().unwrap().push((percent, status.into()));
        }
    }

    #[test]
    fn progress_and_text_are_told_apart() {
        let text = "Reading package lists...\nGet:1 http://x noble/main vlc\ndlstatus:1:50.0:Retrieving file 1 of 2\nFetched 3 MB pmstatus:dpkg-exec:0.0:Running dpkg\n\npmstatus:vlc:x86:80.0:odd\npmstatus:libc6:amd64:50:odd\npmstatus:vlc:60.0:Unpacking vlc (amd64)\nSetting up vlc ...\npmerror:x:1:y\nlast";
        for size in [1, 7, 1000] {
            let seen = Seen::default();
            let reader = Reader::new(&seen);
            let shown: String = text
                .as_bytes()
                .chunks(size)
                .map(|c| reader.feed(c))
                .collect();
            assert_eq!(
                shown,
                "Reading package lists...\nGet:1 http://x noble/main vlc\nFetched 3 MB \nSetting up vlc ...\n"
            );
            let seen = seen.0.into_inner().unwrap();
            assert_eq!(seen[0], (18, "Downloading packages: 50%".into()));
            assert_eq!(seen[1], (35, "Installing packages...".into()));
            assert_eq!(seen.last().unwrap(), &(74, "Installing vlc...".into()));
        }
        assert!(strip(text).ends_with("last") && !strip(text).contains("status:"));
    }
}
