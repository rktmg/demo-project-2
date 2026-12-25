// SPDX-License-Identifier: GPL-3.0-only
//! Quoting, escaping and terminal text handling.

/// Quotes one argument for `su -c`, the only place DroidDesk still talks to a shell.
pub fn shell_quote(input: &str) -> String {
    format!("'{}'", input.replace('\'', r#"'"'"'"#))
}

pub fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// Value of a freedesktop `.desktop` key. Newlines would start a new key, so they are dropped.
pub fn desktop_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace(['\n', '\r'], " ")
}

/// Last `max` bytes of `s`, cut at a character boundary.
pub fn tail(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

pub fn format_bytes(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b >= K * K * K {
        format!("{:.1} GB", b / (K * K * K))
    } else if b >= K * K {
        format!("{:.0} MB", b / (K * K))
    } else if b >= K {
        format!("{:.0} KB", b / K)
    } else {
        format!("{bytes} B")
    }
}

/// Append-only log with a size cap that understands `\r` progress bars and drops ANSI escapes.
#[derive(Clone, Debug)]
pub struct LogBuffer {
    text: String,
    cap: usize,
    state: Esc,
    /// Undecoded tail of a multi-byte character split across chunks.
    pending: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Esc {
    Ground,
    Escape,
    Csi,
    Osc,
    /// A `\r` was seen; the current line is replaced unless `\n` follows.
    Return,
}

impl LogBuffer {
    pub fn new(cap: usize) -> Self {
        Self {
            text: String::new(),
            cap,
            state: Esc::Ground,
            pending: Vec::new(),
        }
    }
    pub fn as_str(&self) -> &str {
        &self.text
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.pending.clear();
        self.state = Esc::Ground;
    }

    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
        let data = std::mem::take(&mut self.pending);
        let mut rest = &data[..];
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    self.push_str(s);
                    return;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    self.push_str(std::str::from_utf8(good).unwrap_or_default());
                    match e.error_len() {
                        None => {
                            self.pending = bad.to_vec();
                            return;
                        }
                        Some(n) => {
                            self.push_str("\u{fffd}");
                            rest = &bad[n..];
                        }
                    }
                }
            }
        }
    }

    pub fn push_str(&mut self, chunk: &str) {
        for c in chunk.chars() {
            self.push_char(c);
        }
        if self.text.len() > self.cap {
            let cut = self.text.len() - tail(&self.text, self.cap * 3 / 4).len();
            self.text.drain(..cut);
        }
    }

    fn push_char(&mut self, c: char) {
        match self.state {
            Esc::Return => {
                self.state = Esc::Ground;
                if c != '\n' {
                    let line = self.text.rfind('\n').map_or(0, |i| i + 1);
                    self.text.truncate(line);
                }
                self.push_char(c);
            }
            Esc::Ground => match c {
                '\u{1b}' => self.state = Esc::Escape,
                '\r' => self.state = Esc::Return,
                '\u{8}' => {
                    if !self.text.ends_with('\n') {
                        self.text.pop();
                    }
                }
                '\n' | '\t' => self.text.push(c),
                c if c.is_control() => {}
                c => self.text.push(c),
            },
            Esc::Escape => {
                self.state = match c {
                    '[' => Esc::Csi,
                    ']' => Esc::Osc,
                    _ => Esc::Ground,
                }
            }
            Esc::Csi => {
                if ('@'..='~').contains(&c) {
                    self.state = Esc::Ground;
                }
            }
            Esc::Osc => {
                if c == '\u{7}' {
                    self.state = Esc::Ground;
                } else if c == '\u{1b}' {
                    self.state = Esc::Escape;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_survive_a_real_shell() {
        for s in ["plain", "it's", "a'\"b $HOME `id` \\ \n x", ""] {
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!("printf %s {}", shell_quote(s)))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap(), s);
        }
    }

    #[test]
    fn desktop_values_cannot_inject_keys() {
        assert_eq!(desktop_escape("Evil\nExec=rm"), "Evil Exec=rm");
    }

    #[test]
    fn log_handles_progress_bars_ansi_and_split_utf8() {
        let mut log = LogBuffer::new(1000);
        log.push_str("Get 10%\rGet 100%\r\n\u{1b}[1;32mdone\u{1b}[0m\n\u{1b}]0;title\u{7}ok");
        assert_eq!(log.as_str(), "Get 100%\ndone\nok");
        let bytes = "→".as_bytes();
        log.push_bytes(&bytes[..1]);
        log.push_bytes(&bytes[1..]);
        assert!(log.as_str().ends_with("ok→"));
        log.push_bytes(&[0xff, b'x']);
        assert!(log.as_str().ends_with("\u{fffd}x"));
    }

    #[test]
    fn log_is_capped() {
        let mut log = LogBuffer::new(100);
        for _ in 0..50 {
            log.push_str("äbcdefgh\n");
        }
        assert!(log.as_str().len() <= 100);
        assert!(log.as_str().ends_with("gh\n"));
    }

    #[test]
    fn byte_formatting() {
        assert_eq!(format_bytes(900), "900 B");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3 MB");
        assert_eq!(format_bytes(1610612736), "1.5 GB");
    }
}
