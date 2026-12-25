// SPDX-License-Identifier: GPL-3.0-only
//! Reading and writing freedesktop `.desktop` files.
use droiddesk_core::{fsutil, text::desktop_escape, Result};
use std::path::{Path, PathBuf};

/// The `[Desktop Entry]` group; localized keys and actions are ignored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DesktopEntry {
    fields: Vec<(String, String)>,
}

impl DesktopEntry {
    pub fn application(name: &str, exec: &str) -> Self {
        Self::default()
            .with("Type", "Application")
            .with("Name", name)
            .with("Exec", exec)
    }

    pub fn with(mut self, key: &str, value: &str) -> Self {
        self.set(key, value);
        self
    }

    pub fn set(&mut self, key: &str, value: &str) {
        match self.fields.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value.to_owned(),
            None => self.fields.push((key.to_owned(), value.to_owned())),
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.fields.retain(|(k, _)| k != key);
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn flag(&self, key: &str) -> bool {
        self.get(key)
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }

    pub fn is_hidden(&self) -> bool {
        self.flag("NoDisplay") || self.flag("Hidden")
    }

    pub fn parse(text: &str) -> Self {
        let mut entry = Self::default();
        let mut active = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                if active {
                    break;
                }
                active = line == "[Desktop Entry]";
            } else if active && !line.starts_with('#') {
                if let Some((k, v)) = line.split_once('=') {
                    entry.set(k.trim(), v.trim());
                }
            }
        }
        entry
    }

    pub fn read(path: &Path) -> Option<Self> {
        let data = std::fs::read(path).ok()?;
        Some(Self::parse(&String::from_utf8_lossy(&data)))
    }

    pub fn render(&self) -> String {
        let mut out = String::from("[Desktop Entry]\n");
        for (k, v) in &self.fields {
            out.push_str(k);
            out.push('=');
            // Exec has its own escaping rules; only line breaks are never acceptable there.
            if k == "Exec" || k == "TryExec" {
                out.push_str(&v.replace(['\n', '\r'], " "));
            } else {
                out.push_str(&desktop_escape(v));
            }
            out.push('\n');
        }
        out
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        fsutil::write(path, self.render())
    }
}

/// Splits an `Exec` value into arguments, dropping field codes such as `%U`.
pub fn exec_args(exec: &str) -> Vec<String> {
    let (mut args, mut current, mut quoted, mut any) = (vec![], String::new(), false, false);
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' => current.extend(chars.next()),
            '%' => {
                if chars.next() == Some('%') {
                    current.push('%');
                }
            }
            c if c.is_whitespace() && !quoted => {
                if any || !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
                any = false;
            }
            c => current.push(c),
        }
    }
    if any || !current.is_empty() {
        args.push(current);
    }
    args
}

/// Quotes one argument for an `Exec` value.
pub fn exec_quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/._-+:@,=".contains(&c))
    {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Desktop files in a directory and its direct subdirectories.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut dirs = vec![(dir.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        for path in std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
        {
            if path.is_dir() && depth < 1 {
                dirs.push((path, depth + 1));
            } else if path.extension().is_some_and(|e| e == "desktop") && path.is_file() {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_the_main_group() {
        let e = DesktopEntry::parse("# c\n[Other]\nName=no\n[Desktop Entry]\nName=GIMP\nName[de]=G\nExec=gimp-3.0 %U\nNoDisplay=True\n[Desktop Action x]\nExec=evil\n");
        assert_eq!(
            (e.get("Name"), e.get("Exec")),
            (Some("GIMP"), Some("gimp-3.0 %U"))
        );
        assert!(e.is_hidden());
    }

    #[test]
    fn labels_cannot_add_keys() {
        let e = DesktopEntry::application("Bad\nExec=rm -rf /", "ok");
        let back = DesktopEntry::parse(&e.render());
        assert_eq!(back.get("Exec"), Some("ok"));
        assert_eq!(back.get("Name"), Some("Bad Exec=rm -rf /"));
    }

    #[test]
    fn exec_round_trip() {
        assert_eq!(
            exec_args(r#"env A="b c" app --x %U 100%%"#),
            ["env", "A=b c", "app", "--x", "100%"]
        );
        for arg in [
            "plain",
            "with space",
            "quo\"te",
            "$HOME",
            "back\\slash",
            "50%",
            "",
        ] {
            assert_eq!(exec_args(&exec_quote(arg)), [arg], "{arg}");
        }
    }
}
