// SPDX-License-Identifier: GPL-3.0-only
//! Android's binary formats for the manifest and the resource table, limited to what one
//! manifest and one icon need. Layout: `ResourceTypes.h` in AOSP.

/// Resource id of the launcher icon: package 0x7f, type 1, entry 0.
pub const ICON: u32 = 0x7f01_0000;
pub const ICON_PATH: &str = "res/mipmap-xxxhdpi-v4/launcher_icon.png";

/// Framework attributes (`android.R.attr`), sorted by id as the format requires.
const ATTRIBUTES: &[(&str, u32)] = &[
    ("theme", 0x0101_0000),
    ("label", 0x0101_0001),
    ("icon", 0x0101_0002),
    ("name", 0x0101_0003),
    ("exported", 0x0101_0010),
    ("process", 0x0101_0011),
    ("taskAffinity", 0x0101_0012),
    ("launchMode", 0x0101_001d),
    ("configChanges", 0x0101_001f),
    ("minSdkVersion", 0x0101_020c),
    ("versionCode", 0x0101_021b),
    ("versionName", 0x0101_021c),
    ("windowSoftInputMode", 0x0101_022b),
    ("targetSdkVersion", 0x0101_0270),
    ("allowBackup", 0x0101_0280),
    ("glEsVersion", 0x0101_0281),
    ("required", 0x0101_028e),
    ("hardwareAccelerated", 0x0101_02d3),
    ("largeHeap", 0x0101_035a),
    ("extractNativeLibs", 0x0101_04ea),
];

#[derive(Clone, Debug)]
pub enum Value {
    Text(String),
    Int(u32),
    /// Written in hexadecimal by tools; same meaning as `Int`.
    Flags(u32),
    Bool(bool),
    Reference(u32),
}

pub struct Element {
    pub name: &'static str,
    pub attributes: Vec<(&'static str, Value)>,
    pub children: Vec<Element>,
}

pub fn el(
    name: &'static str,
    attributes: Vec<(&'static str, Value)>,
    children: Vec<Element>,
) -> Element {
    Element {
        name,
        attributes,
        children,
    }
}

pub fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn chunk(kind: u16, header: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    out.extend(kind.to_le_bytes());
    out.extend((8 + header.len() as u16).to_le_bytes());
    out.extend((8 + header.len() as u32 + body.len() as u32).to_le_bytes());
    out.extend(header);
    out.extend(body);
    out
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// UTF-16 string pool without styles.
fn string_pool(strings: &[String]) -> Vec<u8> {
    let (mut offsets, mut data) = (vec![], vec![]);
    for s in strings {
        offsets.push(data.len() as u32);
        let units: Vec<u16> = s.encode_utf16().collect();
        assert!(units.len() < 0x8000);
        for u in std::iter::once(units.len() as u16).chain(units).chain([0]) {
            data.extend(u.to_le_bytes());
        }
    }
    while data.len() % 4 != 0 {
        data.push(0);
    }
    let start = 28 + 4 * strings.len() as u32;
    let mut body = words(&offsets);
    body.extend(data);
    chunk(
        0x0001,
        &words(&[strings.len() as u32, 0, 0, start, 0]),
        &body,
    )
}

const NONE: u32 = u32::MAX;
const ANDROID: &str = "http://schemas.android.com/apk/res/android";

struct Xml {
    strings: Vec<String>,
    body: Vec<u8>,
}

impl Xml {
    fn string(&mut self, s: &str) -> u32 {
        let at = self.strings.iter().position(|x| x == s).unwrap_or_else(|| {
            self.strings.push(s.into());
            self.strings.len() - 1
        });
        at as u32
    }

    /// Like `string`, but never an attribute name: those carry resource ids.
    fn plain(&mut self, s: &str) -> u32 {
        let from = ATTRIBUTES.len();
        let at = self.strings[from..]
            .iter()
            .position(|x| x == s)
            .map(|i| i + from)
            .unwrap_or_else(|| {
                self.strings.push(s.into());
                self.strings.len() - 1
            });
        at as u32
    }

    fn node(&mut self, kind: u16, body: &[u8]) {
        // Line number and comment.
        let c = chunk(kind, &words(&[1, NONE]), body);
        self.body.extend(c);
    }

    fn element(&mut self, e: &Element) {
        let ns = self.plain(ANDROID);
        let name = self.plain(e.name);
        let mut list: Vec<(u32, u32, &Value)> = vec![];
        for (key, value) in &e.attributes {
            // `package` is the only attribute without the android prefix.
            if *key == "package" {
                list.push((NONE, self.plain(key), value));
            } else {
                assert!(
                    ATTRIBUTES.iter().any(|a| a.0 == *key),
                    "unknown attribute {key}"
                );
                list.push((ns, self.string(key), value));
            }
        }
        list.sort_by_key(|(_, name, _)| *name);
        let mut body = words(&[NONE, name]);
        // Offset and size of attributes, their count, no id/class/style attribute.
        for v in [20u16, 20, list.len() as u16, 0, 0, 0] {
            body.extend(v.to_le_bytes());
        }
        for (ns, name, value) in list {
            let (raw, kind, data) = match value {
                Value::Text(s) => {
                    let i = self.plain(s);
                    (i, 0x03, i)
                }
                Value::Int(v) => (NONE, 0x10, *v),
                Value::Flags(v) => (NONE, 0x11, *v),
                Value::Bool(v) => (NONE, 0x12, if *v { u32::MAX } else { 0 }),
                Value::Reference(v) => (NONE, 0x01, *v),
            };
            body.extend(words(&[ns, name, raw]));
            body.extend([8, 0, 0, kind]);
            body.extend(words(&[data]));
        }
        self.node(0x0102, &body);
        e.children.iter().for_each(|c| self.element(c));
        self.node(0x0103, &words(&[NONE, name]));
    }
}

/// Compiles a manifest.
pub fn manifest(root: &Element) -> Vec<u8> {
    // Attribute names come first, matching the resource map by position.
    let mut x = Xml {
        strings: ATTRIBUTES.iter().map(|a| a.0.to_owned()).collect(),
        body: vec![],
    };
    let namespace = [x.plain("android"), x.plain(ANDROID)];
    x.node(0x0100, &words(&namespace));
    x.element(root);
    x.node(0x0101, &words(&namespace));
    let mut body = string_pool(&x.strings);
    body.extend(chunk(
        0x0180,
        &[],
        &words(&ATTRIBUTES.iter().map(|a| a.1).collect::<Vec<_>>()),
    ));
    body.extend(x.body);
    chunk(0x0003, &[], &body)
}

/// `resources.arsc` with `@mipmap/launcher_icon` at 640 dpi.
pub fn table(package: &str) -> Vec<u8> {
    let mut name = [0u8; 256];
    for (slot, unit) in name.chunks_mut(2).zip(package.encode_utf16()) {
        slot.copy_from_slice(&unit.to_le_bytes());
    }
    let types = string_pool(&["mipmap".to_owned()]);
    let keys = string_pool(&["launcher_icon".to_owned()]);
    // One entry that varies by density.
    const CONFIG_DENSITY: u32 = 0x0100;
    let spec = chunk(0x0202, &words(&[1, 1]), &words(&[CONFIG_DENSITY]));
    let mut config = vec![0u8; 64];
    config[0] = 64;
    config[14..16].copy_from_slice(&640u16.to_le_bytes());
    config[24..26].copy_from_slice(&4u16.to_le_bytes());
    let entries_start = 8 + 12 + 64 + 4;
    let mut header = words(&[1, 1, entries_start]);
    header.extend(config);
    let mut entry = words(&[0]);
    entry.extend([8, 0, 0, 0]);
    entry.extend(words(&[0]));
    entry.extend([8, 0, 0, 3]);
    entry.extend(words(&[0]));
    let entry = chunk(0x0201, &header, &entry);

    const HEADER: u32 = 288;
    let mut package_header = words(&[0x7f]);
    package_header.extend(name);
    package_header.extend(words(&[HEADER, 1, HEADER + types.len() as u32, 1, 0]));
    let body = [types, keys, spec, entry].concat();
    let package = chunk(0x0200, &package_header, &body);
    let values = string_pool(&[ICON_PATH.to_owned()]);
    chunk(0x0002, &words(&[1]), &[values, package].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_sorted_and_unique() {
        assert!(ATTRIBUTES.windows(2).all(|w| w[0].1 < w[1].1));
    }

    #[test]
    fn chunk_sizes_add_up() {
        let m = manifest(&el(
            "manifest",
            vec![("package", text("a.b")), ("versionCode", Value::Int(7))],
            vec![el("application", vec![("label", text("नमस्ते"))], vec![])],
        ));
        assert_eq!(
            u32::from_le_bytes(m[4..8].try_into().unwrap()) as usize,
            m.len()
        );
        // Every chunk inside starts where the previous one ends.
        let mut at = 8;
        let mut kinds = vec![];
        while at < m.len() {
            kinds.push(u16::from_le_bytes(m[at..at + 2].try_into().unwrap()));
            at += u32::from_le_bytes(m[at + 4..at + 8].try_into().unwrap()) as usize;
        }
        assert_eq!(at, m.len());
        assert_eq!(
            kinds,
            [0x0001, 0x0180, 0x0100, 0x0102, 0x0102, 0x0103, 0x0103, 0x0101]
        );
    }
}
