// SPDX-License-Identifier: GPL-3.0-only
//! Where things are in Termux, what the user chose, and running programs there.
use droiddesk_core::{fsutil, DesktopEnv, Error, IoContext, Result, TERMUX_PREFIX};
use droiddesk_process::{self as process, CancelToken, CommandSpec};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    #[default]
    Ubuntu,
    Debian,
    Kali,
    None,
}

impl Container {
    /// Name used by proot-distro.
    pub fn alias(self) -> Option<&'static str> {
        match self {
            Self::Ubuntu => Some("ubuntu"),
            Self::Debian => Some("debian"),
            Self::Kali => Some("kali-nethunter"),
            Self::None => None,
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        [
            ("ubuntu", Self::Ubuntu),
            ("debian", Self::Debian),
            ("kali", Self::Kali),
            ("none", Self::None),
        ]
        .into_iter()
        .find(|(n, _)| *n == id)
        .map(|(_, c)| c)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vnc {
    pub geometry: String,
    /// Accept other devices. Off means only programs on the phone can connect.
    pub network: bool,
}

/// Remembered by `setup` for the other commands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub desktop: DesktopEnv,
    pub container: Container,
    pub user: String,
    pub vnc: Option<Vnc>,
}

pub struct Termux {
    pub prefix: PathBuf,
    pub home: PathBuf,
}

impl Termux {
    pub fn detect() -> Result<Self> {
        let prefix =
            PathBuf::from(std::env::var_os("PREFIX").unwrap_or_else(|| TERMUX_PREFIX.into()));
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| Error::NotReady("HOME is not set".into()))?;
        if !prefix.join("bin/apt-get").exists() {
            return Err(Error::NotReady(
                "this command runs inside the Termux app".into(),
            ));
        }
        Ok(Self { prefix, home })
    }

    pub fn tmp(&self) -> PathBuf {
        std::env::var_os("TMPDIR").map_or_else(|| self.prefix.join("tmp"), PathBuf::from)
    }
    pub fn x11_dir(&self) -> PathBuf {
        self.tmp().join(".X11-unix")
    }
    fn choices_file(&self) -> PathBuf {
        self.home.join(".config/droiddesk/termux.json")
    }
    pub fn choices(&self) -> Choices {
        std::fs::read(self.choices_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, c: &Choices) -> Result<()> {
        fsutil::write(
            &self.choices_file(),
            serde_json::to_string_pretty(c).map_err(|e| Error::other(e.to_string()))?,
        )
    }
    /// This program, as the desktop's menu entries should call it.
    pub fn own_binary(&self) -> PathBuf {
        self.prefix.join("bin/droiddesk")
    }

    pub fn has(&self, program: &str) -> bool {
        self.prefix.join("bin").join(program).exists()
    }

    /// A program from Termux with the shell's environment: `termux-exec` and the search paths
    /// set by the Termux app are needed.
    pub fn command(&self, program: &str) -> CommandSpec {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        CommandSpec::new(self.prefix.join("bin").join(program)).envs(&env)
    }

    /// Runs quietly; the output is only part of the error.
    pub fn quiet<const N: usize>(&self, program: &str, args: [&str; N]) -> Result<String> {
        process::capture(&self.command(program).args(args))
    }

    pub fn quiet_all<'a>(
        &self,
        program: &str,
        args: impl IntoIterator<Item = &'a str>,
    ) -> Result<String> {
        process::capture(&self.command(program).args(args))
    }

    /// Runs with a one-line progress display.
    pub fn step(&self, text: &str, spec: &CommandSpec) -> Result<()> {
        let tty = std::io::stdout().is_terminal();
        if tty {
            print!("  [ ] {text}");
            let _ = std::io::stdout().flush();
        }
        let mut turn = 0;
        let result = process::run(spec, &CancelToken::new(), &mut |_| {
            if tty {
                turn = (turn + 1) % 4;
                print!("\r  [{}] {text}", ["-", "\\", "|", "/"][turn]);
                let _ = std::io::stdout().flush();
            }
        })
        .and_then(|o| o.check(&spec.name()));
        let mark = if result.is_ok() { "+" } else { "!" };
        println!("{}  [{mark}] {text}", if tty { "\r" } else { "" });
        result.map(drop)
    }
}

/// Asks on the terminal. An empty answer, or no terminal, means `default`.
pub fn ask(question: &str, default: &str) -> Result<String> {
    print!("{question} [{default}]: ");
    std::io::stdout().flush().context("write")?;
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .context("read answer")?;
    let line = line.trim();
    Ok(if line.is_empty() {
        default.to_owned()
    } else {
        line.to_owned()
    })
}

pub fn ask_yes(question: &str, default: bool) -> Result<bool> {
    let hint = if default { "Y/n" } else { "y/N" };
    let a = ask(question, hint)?;
    Ok(if a == hint {
        default
    } else {
        a.to_lowercase().starts_with('y')
    })
}

/// Lets the user pick by number until the answer makes sense.
pub fn choose<T: Copy>(question: &str, options: &[(T, &str)]) -> Result<T> {
    println!("\n{question}");
    for (i, (_, label)) in options.iter().enumerate() {
        println!("  {}) {label}", i + 1);
    }
    for _ in 0..5 {
        let n = ask("Number", "1")?.parse::<usize>().unwrap_or(0);
        if let Some((value, _)) = n.checked_sub(1).and_then(|i| options.get(i)) {
            return Ok(*value);
        }
        println!("Please enter a number from 1 to {}.", options.len());
    }
    Err(Error::Cancelled)
}
