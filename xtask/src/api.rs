// SPDX-License-Identifier: GPL-3.0-only
//! `cargo xtask api android.jar`: does every Android method, constructor and field that we name
//! in a string exist in that version of Android? The compiler cannot tell; a wrong one only
//! shows when it is called on a phone.
use crate::{read, root, Res};
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Names that Android 9 lacks, with the version that introduced them. The code in front of
/// each use has to test for that version.
const NEWER: &[(&str, u32)] = &[
    ("createRequestRoleIntent", 29),
    ("getInsets", 30),
    ("android/view/WindowInsets$Type", 30),
    ("invalidateInput", 33),
];

#[derive(Default)]
struct Class {
    parents: Vec<String>,
    members: BTreeSet<(String, String)>,
}

#[derive(Default)]
struct Api(HashMap<String, Class>);

/// Big-endian reader over a class file.
struct Bytes<'a>(&'a [u8]);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        if n > self.0.len() {
            return Err("truncated class file".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u16(&mut self) -> Res<usize> {
        self.take(2)
            .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
    }
    fn u32(&mut self) -> Res<usize> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }
}

fn parse_class(data: &[u8]) -> Res<(String, Class)> {
    let mut b = Bytes(data);
    b.take(8)?;
    let count = b.u16()?;
    let (mut texts, mut names) = (HashMap::new(), HashMap::new());
    let mut i = 1;
    while i < count {
        match b.take(1)?[0] {
            1 => {
                let n = b.u16()?;
                texts.insert(i, String::from_utf8_lossy(b.take(n)?).into_owned());
            }
            7 => drop(names.insert(i, b.u16()?)),
            8 | 16 | 19 | 20 => drop(b.take(2)?),
            15 => drop(b.take(3)?),
            3 | 4 | 9..=12 | 17 | 18 => drop(b.take(4)?),
            5 | 6 => {
                b.take(8)?;
                i += 1;
            }
            t => return Err(format!("unknown constant {t}")),
        }
        i += 1;
    }
    let class = |i: usize| names.get(&i).and_then(|n| texts.get(n)).cloned();
    b.take(2)?;
    let name = class(b.u16()?).ok_or("class without a name")?;
    let mut out = Class {
        parents: class(b.u16()?).into_iter().collect(),
        members: BTreeSet::new(),
    };
    for _ in 0..b.u16()? {
        out.parents.extend(class(b.u16()?));
    }
    // Fields, then methods.
    for _ in 0..2 {
        for _ in 0..b.u16()? {
            b.take(2)?;
            let (n, d) = (b.u16()?, b.u16()?);
            if let (Some(n), Some(d)) = (texts.get(&n), texts.get(&d)) {
                out.members.insert((n.clone(), d.clone()));
            }
            for _ in 0..b.u16()? {
                b.take(2)?;
                let n = b.u32()?;
                b.take(n)?;
            }
        }
    }
    Ok((name, out))
}

impl Api {
    fn load(jar: &Path) -> Res<Self> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(read(jar)?))
            .map_err(|e| format!("{}: {e}", jar.display()))?;
        let mut api = Self::default();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
            if f.name()
                .map_err(|e| format!("{}: {e}", jar.display()))?
                .ends_with(".class")
            {
                let mut data = vec![];
                f.read_to_end(&mut data).map_err(|e| e.to_string())?;
                let (name, class) = parse_class(&data)?;
                api.0.insert(name, class);
            }
        }
        for c in droiddesk_glue::CLASSES {
            let parents = std::iter::once(c.parent)
                .chain(c.interfaces.iter().copied())
                .map(str::to_owned)
                .collect();
            let members = c
                .methods
                .iter()
                .map(|m| (m.name.to_owned(), m.sig.to_owned()));
            let members = members
                .chain(c.field.map(|(n, d)| (n.to_owned(), d.to_owned())))
                .collect();
            api.0.insert(c.name.to_owned(), Class { parents, members });
        }
        Ok(api)
    }

    fn has(&self, class: &str, name: &str, sig: &str) -> bool {
        let Some(c) = self.0.get(class) else {
            return false;
        };
        c.members.contains(&(name.to_owned(), sig.to_owned()))
            || (name != "<init>" && c.parents.iter().any(|p| self.has(p, name, sig)))
    }

    fn anywhere(&self, name: &str, sig: impl Fn(&str) -> bool) -> bool {
        self.0
            .values()
            .any(|c| c.members.iter().any(|(n, d)| n == name && sig(d)))
    }
}

/// String literals of a source file: position, end, content.
fn literals(source: &str) -> Vec<(usize, usize, &str)> {
    let mut out = vec![];
    let mut rest = 0;
    for line in source.split_inclusive('\n') {
        // Cutting at `//` also ends URLs, which are of no interest here.
        let code = line.split("//").next().unwrap_or(line);
        let mut at = 0;
        while let Some(start) = code[at..].find('"').map(|i| at + i) {
            let Some(end) = code[start + 1..].find('"').map(|i| start + 1 + i) else {
                break;
            };
            out.push((rest + start, rest + end + 1, &code[start + 1..end]));
            at = end + 1;
        }
        rest += line.len();
    }
    out
}

/// Only what may stand between two arguments that belong together.
fn adjacent(between: &str) -> bool {
    let t: String = between
        .replace("jni_str!", "")
        .replace("jni_sig!", "")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    !t.is_empty() && t.chars().all(|c| "(),".contains(c)) && t.matches(',').count() == 1
}

fn is_class(text: &str) -> bool {
    text.contains('/')
        && !text.contains(['(', ' ', '.', ':'])
        && !text.starts_with('/')
        && !text.ends_with(';')
}

fn check_source(api: &Api, file: &str, source: &str, problems: &mut Vec<String>) -> usize {
    let all = literals(source);
    let mut checked = 0;
    let guarded = |at: usize, name: &str| {
        let from = source[..at]
            .char_indices()
            .rev()
            .nth(600)
            .map_or(0, |(i, _)| i);
        NEWER
            .iter()
            .any(|(n, sdk)| *n == name && source[from..at].contains(&format!("sdk() >= {sdk}")))
    };
    for (i, &(at, end, text)) in all.iter().enumerate() {
        let previous = i
            .checked_sub(1)
            .map(|p| all[p])
            .filter(|p| adjacent(&source[p.1..at]));
        let is_method = text.starts_with('(') && text.contains(')');
        let is_field = !is_method
            && previous.is_some()
            && (matches!(text, "I" | "Z" | "F" | "J")
                || (text.starts_with('L') && text.ends_with(';')))
            && source[..at].rfind("_field").is_some_and(|f| at - f < 200);
        if !is_method && !is_field {
            // `call_int` and `call_float` build their signature.
            let before = source[..at].trim_end();
            let kind = [("call_int(", 'I'), ("call_float(", 'F')]
                .into_iter()
                .find(|(f, _)| {
                    before.rfind(f).is_some_and(|p| {
                        !before[p..].contains([';', '"', '{']) && before.ends_with(',')
                    })
                });
            if let Some((_, result)) = kind {
                checked += 1;
                let fits = |d: &str| {
                    d.ends_with(result)
                        && d[1..]
                            .split(')')
                            .next()
                            .is_some_and(|p| p.chars().all(|c| c == 'I'))
                };
                if !api.anywhere(text, fits) && !guarded(at, text) {
                    problems.push(format!("{file}: {text}: no such method returning {result}"));
                }
            }
            continue;
        }
        let Some((name_at, _, name)) = previous else {
            continue;
        };
        checked += 1;
        let (ok, shown) = if is_class(name) && is_method {
            (
                api.has(name, "<init>", text),
                format!("{name}.<init>{text}"),
            )
        } else {
            let class = i
                .checked_sub(2)
                .map(|p| all[p])
                .filter(|p| adjacent(&source[p.1..name_at]) && is_class(p.2));
            match class {
                Some((_, _, class)) => (
                    api.has(class, name, text) || guarded(at, class),
                    format!("{class}.{name}{text}"),
                ),
                None => (api.anywhere(name, |d| d == text), format!("{name}{text}")),
            }
        };
        if !ok && !guarded(end, name) {
            problems.push(format!("{file}: {shown}"));
        }
    }
    checked
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) -> Res<()> {
    for e in std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
    {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out)?;
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
    out.sort();
    Ok(())
}

/// Source folder of the accessibility adapter, which calls Android on its own.
fn adapter() -> Res<PathBuf> {
    let out = Command::new("cargo")
        .args(["metadata", "--format-version=1"])
        .current_dir(root())
        .output()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let packages = v["packages"].as_array().ok_or("cargo metadata")?;
    let p = packages
        .iter()
        .find(|p| p["name"] == "accesskit_android")
        .ok_or("accesskit_android is not a dependency")?;
    Ok(Path::new(p["manifest_path"].as_str().ok_or("manifest_path")?).with_file_name("src"))
}

pub fn check(jar: &Path) -> Res<()> {
    let api = Api::load(jar)?;
    let mut files = vec![];
    sources(&root().join("crates/android/src"), &mut files)?;
    let adapter = adapter()?;
    sources(&adapter, &mut files)?;
    let (mut problems, mut checked) = (vec![], 0);
    for f in &files {
        // Offered by the adapter for apps without glue classes of their own; we do not use it.
        // By folder: the list is sorted as a whole, so its order depends on where the two lie.
        if f.starts_with(&adapter) && f.ends_with("inject.rs") {
            continue;
        }
        let source = String::from_utf8(read(f)?).map_err(|e| e.to_string())?;
        checked += check_source(
            &api,
            &f.file_name().unwrap_or_default().to_string_lossy(),
            &source,
            &mut problems,
        );
    }
    for c in droiddesk_glue::CLASSES {
        for parent in std::iter::once(c.parent).chain(c.interfaces.iter().copied()) {
            checked += 1;
            let Some(p) = api.0.get(parent) else {
                problems.push(format!("{}: no class {parent}", c.name));
                continue;
            };
            // An override with a mistyped signature would never be called.
            // libXlorie adds an overload of its own.
            for m in c
                .methods
                .iter()
                .filter(|m| m.name != "<init>" && m.body != droiddesk_glue::Body::Xlorie)
            {
                if p.members.iter().any(|(n, _)| n == m.name) && !api.has(parent, m.name, m.sig) {
                    problems.push(format!(
                        "{}.{}{}: {parent} declares it differently",
                        c.name, m.name, m.sig
                    ));
                }
            }
        }
    }
    if problems.is_empty() {
        println!(
            "{checked} names checked, all exist in {} or are guarded",
            jar.display()
        );
        return Ok(());
    }
    Err(format!(
        "missing from {}:\n  {}",
        jar.display(),
        problems.join("\n  ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api() -> Api {
        let class = |parents: &[&str], members: &[(&str, &str)]| Class {
            parents: parents.iter().map(|p| (*p).to_owned()).collect(),
            members: members
                .iter()
                .map(|(n, d)| ((*n).to_owned(), (*d).to_owned()))
                .collect(),
        };
        Api(HashMap::from([
            (
                "a/Base".to_owned(),
                class(&[], &[("size", "()I"), ("<init>", "(I)V")]),
            ),
            (
                "a/View".to_owned(),
                class(&["a/Base"], &[("<init>", "()V"), ("kind", "I")]),
            ),
        ]))
    }

    fn problems(source: &str) -> Vec<String> {
        let mut p = vec![];
        check_source(&api(), "f", source, &mut p);
        p
    }

    #[test]
    fn finds_wrong_names() {
        assert!(problems(r#"new(env, "a/View", "()V", &[]); call(env, &v, "size", "()I", &[]); static_call(env, "a/View", "size", "()I", &[])"#).is_empty());
        assert!(
            problems(r#"env.get_field(&v, "kind", "I"); call_int(env, &v, "size", &[])"#)
                .is_empty()
        );
        assert!(
            problems("call_method(\n v,\n jni_str!(\"size\"),\n jni_sig!(\"()I\"),\n &[])")
                .is_empty()
        );
        // Constructors are not inherited.
        assert_eq!(
            problems(r#"new(env, "a/View", "(I)V", &[])"#),
            ["f: a/View.<init>(I)V"]
        );
        assert_eq!(
            problems(r#"call(env, &v, "size", "()J", &[])"#),
            ["f: size()J"]
        );
        assert_eq!(problems(r#"env.get_field(&v, "kind", "J")"#).len(), 1);
        assert_eq!(problems(r#"call_float(env, &v, "size", &[])"#).len(), 1);
        assert_eq!(
            problems(r#"static_call(env, "a/Gone", "size", "()I", &[])"#).len(),
            1
        );
    }

    #[test]
    fn newer_names_need_a_guard() {
        let call = r#"call(env, &v, "getInsets", "(I)V", &[])"#;
        assert_eq!(problems(call).len(), 1);
        assert_eq!(problems(&format!("if sdk() >= 29 {{ {call} }}")).len(), 1);
        assert!(problems(&format!("if sdk() >= 30 {{ {call} }}")).is_empty());
    }
}
