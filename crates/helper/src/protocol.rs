// SPDX-License-Identifier: GPL-3.0-only
//! Progress reports of the root helper, mixed into its ordinary output.
use droiddesk_core::Progress;
use std::io::Write;

const TAG: &str = "\u{1}DDP ";

/// Prints progress on stdout for [`Parser`].
pub struct StdoutProgress;

impl Progress for StdoutProgress {
    fn step(&self, fraction: f32, status: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{TAG}{fraction:.4} {}", status.replace('\n', " "));
        let _ = out.flush();
    }
}

/// Splits a helper's output into progress reports and plain text.
#[derive(Default)]
pub struct Parser {
    line: Vec<u8>,
}

impl Parser {
    pub fn push(&mut self, data: &[u8], progress: &dyn Progress) {
        for part in data.split_inclusive(|c| *c == b'\n') {
            self.line.extend_from_slice(part);
            // Text that cannot be a report is passed on at once, so prompts and progress bars
            // without a newline stay visible.
            let undecided = self.line.len() < TAG.len() && TAG.as_bytes().starts_with(&self.line);
            let report = self.line.starts_with(TAG.as_bytes());
            if undecided || (report && !part.ends_with(b"\n")) {
                continue;
            }
            let line = std::mem::take(&mut self.line);
            let text = String::from_utf8_lossy(&line);
            match text
                .strip_prefix(TAG)
                .and_then(|r| r.trim_end().split_once(' '))
            {
                Some((fraction, status)) if report => {
                    progress.step(fraction.parse().unwrap_or(0.0), status)
                }
                _ => progress.log(&text),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Rec(Mutex<(Vec<(f32, String)>, String)>);
    impl Progress for Rec {
        fn step(&self, f: f32, s: &str) {
            self.0.lock().unwrap().0.push((f, s.into()));
        }
        fn log(&self, c: &str) {
            self.0.lock().unwrap().1.push_str(c);
        }
    }

    #[test]
    fn reports_and_text_are_separated_at_any_chunk_size() {
        let stream = format!("Reading...\n{TAG}0.2500 Extracting: usr/bin\nE: x\n[Y/n] ");
        for size in 1..stream.len() {
            let (mut parser, rec) = (Parser::default(), Rec::default());
            for chunk in stream.as_bytes().chunks(size) {
                parser.push(chunk, &rec);
            }
            let (steps, log) = rec.0.into_inner().unwrap();
            assert_eq!(steps, [(0.25, "Extracting: usr/bin".to_owned())]);
            assert_eq!(log, "Reading...\nE: x\n[Y/n] ");
        }
    }
}
