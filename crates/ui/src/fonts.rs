// SPDX-License-Identifier: GPL-3.0-only
//! Finds the phone's own fonts for scripts that the built-in ones lack.
//!
//! egui asks for a font when it meets a character nobody can draw, and shapes the text with it
//! afterwards, so Devanagari conjuncts, Arabic joining forms and the like come out right. The
//! fonts are mapped, not read: Chinese, Japanese and Korean share one file of 20 MB, of which
//! only the pages in use take memory.
#![allow(unsafe_code)]

use egui::epaint::text::{FallbackRequest, FontInsert, FontProvider, FontTweak};
use egui::FontData;
use skrifa::{FontRef, MetadataProvider};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// A read-only mapping of a font file.
struct Mapped {
    start: *mut std::ffi::c_void,
    len: usize,
}

// SAFETY: the mapping is private, read-only and lives as long as `Mapped`; nothing mutates it.
unsafe impl Send for Mapped {}
// SAFETY: as above; concurrent reads of immutable memory are fine.
unsafe impl Sync for Mapped {}

impl Mapped {
    fn open(path: &Path) -> std::io::Result<Self> {
        use rustix::mm::{mmap, MapFlags, ProtFlags};
        let file = std::fs::File::open(path)?;
        let len = usize::try_from(file.metadata()?.len()).unwrap_or(0);
        if len == 0 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        // SAFETY: a new private mapping at an address the kernel chooses. System fonts are on a
        // read-only partition, so the file cannot shrink underneath and cause SIGBUS.
        let start = unsafe {
            mmap(
                std::ptr::null_mut(),
                len,
                ProtFlags::READ,
                MapFlags::PRIVATE,
                &file,
                0,
            )
        }?;
        Ok(Self { start, len })
    }
}

impl AsRef<[u8]> for Mapped {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: `start` points to `len` readable bytes until drop.
        unsafe { std::slice::from_raw_parts(self.start.cast(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: exactly the mapping made in `open`, and no borrow outlives `self`.
        let _ = unsafe { rustix::mm::munmap(self.start, self.len) };
    }
}

/// One face the system offers as a fallback.
#[derive(Clone, Debug, PartialEq)]
struct Face {
    file: PathBuf,
    index: u32,
    /// Language tags such as `ja` or `und-Deva`.
    languages: Vec<String>,
    /// Drawn within normal line height, made for user interfaces.
    compact: bool,
    axes: Vec<(String, f32)>,
}

/// The fonts of an Android system.
pub struct SystemFonts {
    faces: Vec<Face>,
    locale: String,
    /// Mapped files by index in `faces`; shared by all contexts.
    open: Mutex<Vec<(PathBuf, Arc<Mapped>)>>,
}

impl SystemFonts {
    /// `root` is `/` on a phone. `locale` is a tag such as `ne-NP`; it decides which national
    /// form Chinese characters take.
    pub fn new(root: &Path, locale: &str) -> Self {
        let fonts = root.join("system/fonts");
        // Android 15 introduced the first name and keeps the second for compatibility.
        let listed = ["font_fallback.xml", "fonts.xml"]
            .iter()
            .filter_map(|f| std::fs::read_to_string(root.join("system/etc").join(f)).ok())
            .map(|xml| parse(&xml, &fonts))
            .find(|f| !f.is_empty());
        // Android calls the format private, so be ready for its end.
        let faces = listed.unwrap_or_else(|| scan(&fonts));
        Self {
            faces,
            locale: locale.replace('_', "-"),
            open: Mutex::default(),
        }
    }

    fn map(&self, file: &Path) -> Option<Arc<Mapped>> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, m)) = open.iter().find(|(p, _)| p == file) {
            return Some(m.clone());
        }
        let m = Arc::new(
            Mapped::open(file)
                .map_err(|e| log::debug!("{}: {e}", file.display()))
                .ok()?,
        );
        open.push((file.to_owned(), m.clone()));
        Some(m)
    }

    /// Lower is better.
    fn rank(&self, f: &Face) -> u8 {
        let language = self.locale.split('-').next().unwrap_or_default();
        let score = |tag: &str| {
            let mut parts = tag.split('-');
            if parts.next() != Some(language) {
                return 3;
            }
            match parts.next() {
                None => 0,
                // Chinese: the script, or the region that implies it.
                Some(script) => {
                    let traditional = ["Hant", "TW", "HK", "MO"]
                        .iter()
                        .any(|s| self.locale.contains(s));
                    if self.locale.contains(script) || (script == "Hant") == traditional {
                        0
                    } else {
                        1
                    }
                }
            }
        };
        let language = f.languages.iter().map(|t| score(t)).min().unwrap_or(3);
        language * 2 + u8::from(!f.compact)
    }

    /// The best face with every character of `cluster`, or else with its first one.
    fn find(&self, cluster: &str) -> Option<(usize, Arc<Mapped>)> {
        let covers = |f: &Face, m: &Mapped, mut text: Box<dyn Iterator<Item = char> + '_>| {
            let Ok(font) = FontRef::from_index(m.as_ref(), f.index) else {
                return false;
            };
            let map = font.charmap();
            text.all(|c| map.map(c).is_some_and(|g| g.to_u32() != 0))
        };
        // Joiners and variation selectors steer shaping; fonts need not contain them.
        let visible = |c: &char| !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}');
        let mut order: Vec<usize> = (0..self.faces.len()).collect();
        order.sort_by_key(|i| self.rank(&self.faces[*i]));
        let first = cluster.chars().next()?;
        let mut partial = None;
        for i in order {
            let f = &self.faces[i];
            let Some(m) = self.map(&f.file) else { continue };
            if !covers(f, &m, Box::new(std::iter::once(first))) {
                continue;
            }
            if covers(f, &m, Box::new(cluster.chars().filter(visible))) {
                return Some((i, m));
            }
            partial.get_or_insert((i, m));
        }
        partial
    }
}

impl FontProvider for SystemFonts {
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let (i, data) = self.find(request.cluster)?;
        let f = &self.faces[i];
        let mut tweak = FontTweak::default();
        for (tag, value) in &f.axes {
            tweak.coords.push(tag.as_str(), *value);
        }
        log::debug!(
            "font for {:?}: {} #{}",
            request.cluster,
            f.file.display(),
            f.index
        );
        let name = format!(
            "{}#{}",
            f.file.file_name().unwrap_or_default().to_string_lossy(),
            f.index
        );
        Some(FontInsert::new(
            &name,
            FontData::from_blob(data, f.index).tweak(tweak),
            vec![],
        ))
    }
}

/// The regular sans-serif faces without a family name, which is how Android marks fallbacks.
fn parse(xml: &str, fonts: &Path) -> Vec<Face> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(xml, options) else {
        return vec![];
    };
    let mut out = vec![];
    for family in doc
        .descendants()
        .filter(|n| n.has_tag_name("family") && n.attribute("name").is_none())
    {
        let best = family
            .children()
            .filter(|n| {
                n.has_tag_name("font")
                    && n.attribute("fallbackFor").is_none()
                    && n.attribute("style") != Some("italic")
            })
            .min_by_key(|n| {
                n.attribute("weight")
                    .and_then(|w| w.parse::<i32>().ok())
                    .unwrap_or(400)
                    .abs_diff(400)
            });
        let Some(font) = best else { continue };
        let name: String = font
            .children()
            .filter_map(|c| c.is_text().then(|| c.text())?)
            .collect();
        // A name, never a path that leads elsewhere.
        let Some(name) = Path::new(name.trim()).file_name() else {
            continue;
        };
        let axes = font.children().filter(|n| n.has_tag_name("axis"));
        out.push(Face {
            file: fonts.join(name),
            index: font
                .attribute("index")
                .and_then(|i| i.parse().ok())
                .unwrap_or(0),
            languages: family
                .attribute("lang")
                .unwrap_or_default()
                .split([' ', ','])
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect(),
            compact: family.attribute("variant") != Some("elegant"),
            axes: axes
                .filter_map(|a| {
                    Some((
                        a.attribute("tag")
                            .filter(|t| t.len() == 4 && t.is_ascii())?
                            .to_owned(),
                        a.attribute("stylevalue")?.parse().ok()?,
                    ))
                })
                .collect(),
        });
    }
    out
}

/// Every plausible regular face in the folder, when there is no list.
fn scan(fonts: &Path) -> Vec<Face> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(fonts)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    let mut out = vec![];
    for file in files {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let font = [".ttf", ".otf", ".ttc"].iter().any(|e| name.ends_with(e));
        let other_style = [
            "Bold",
            "Italic",
            "Thin",
            "Black",
            "Medium",
            "Light",
            "Serif",
            "Mono",
            "Condensed",
            "Emoji",
        ]
        .iter()
        .any(|s| name.contains(s));
        if !font || other_style {
            continue;
        }
        let compact = !name.contains("Devanagari")
            || name.contains("UI")
            || !fonts.join("NotoSansDevanagariUI-Regular.ttf").exists();
        if name.ends_with(".ttc") {
            // The order of faces in Noto's collection.
            for (index, language) in ["ja", "ko", "zh-Hans", "zh-Hant"].iter().enumerate() {
                out.push(Face {
                    file: file.clone(),
                    index: index as u32,
                    languages: vec![(*language).into()],
                    compact,
                    axes: vec![],
                });
            }
        } else {
            out.push(Face {
                file,
                index: 0,
                languages: vec![],
                compact,
                axes: vec![],
            });
        }
    }
    out
}

/// Language of the interface, for [`install`]. Set once before the first screen.
static SYSTEM: OnceLock<Arc<SystemFonts>> = OnceLock::new();

pub fn set_locale(locale: &str) {
    let _ = SYSTEM.set(Arc::new(SystemFonts::new(Path::new("/"), locale)));
}

/// The built-in fonts and icons, then those of the phone.
pub fn install(ctx: &egui::Context) {
    install_with(
        ctx,
        SYSTEM
            .get_or_init(|| Arc::new(SystemFonts::new(Path::new("/"), "en")))
            .clone(),
    );
}

pub fn install_with(ctx: &egui::Context, system: Arc<SystemFonts>) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    ctx.set_font_providers(vec![system]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Excerpt of Android 9's `/system/etc/fonts.xml` (Apache-2.0), shortened.
    const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<!-- comment -->
<familyset version="23">
    <family name="sans-serif"><font weight="400" style="normal">Roboto-Regular.ttf</font></family>
    <alias name="arial" to="sans-serif" />
    <family lang="und-Deva" variant="elegant">
        <font weight="400" style="normal">NotoSansDevanagari-Regular.ttf</font>
        <font weight="700" style="normal">NotoSansDevanagari-Bold.ttf</font>
        <font weight="400" style="normal" fallbackFor="serif">NotoSerifDevanagari-Regular.ttf</font>
    </family>
    <family lang="und-Deva" variant="compact">
        <font weight="700" style="normal">NotoSansDevanagariUI-Bold.ttf</font>
        <font weight="400" style="normal">NotoSansDevanagariUI-Regular.ttf</font>
    </family>
    <family lang="zh-Hans"><font weight="400" style="normal" index="2">NotoSansCJK-Regular.ttc</font></family>
    <family lang="zh-Hant zh-Bopo"><font weight="400" style="normal" index="3">NotoSansCJK-Regular.ttc</font></family>
    <family lang="ja"><font weight="400" style="normal" index="0">NotoSansCJK-Regular.ttc</font></family>
    <family lang="und-Mymr"><font weight="400" style="normal">
        ../../etc/NotoSansMyanmar.ttf
        <axis tag="wght" stylevalue="400"/></font></family>
</familyset>"#;

    fn system(locale: &str) -> SystemFonts {
        SystemFonts {
            faces: parse(XML, Path::new("/f")),
            locale: locale.into(),
            open: Mutex::default(),
        }
    }

    #[test]
    fn reads_androids_list() {
        let s = system("en");
        let names: Vec<_> = s.faces.iter().map(|f| f.file.to_str().unwrap()).collect();
        assert_eq!(
            names[..2],
            [
                "/f/NotoSansDevanagari-Regular.ttf",
                "/f/NotoSansDevanagariUI-Regular.ttf"
            ]
        );
        assert_eq!(names[5], "/f/NotoSansMyanmar.ttf", "stays in the folder");
        assert_eq!(s.faces[5].axes, [("wght".to_owned(), 400.0)]);
        assert!(!s.faces[0].compact && s.faces[1].compact);
        assert!(parse("<broken", Path::new("/f")).is_empty());
    }

    #[test]
    fn han_characters_follow_the_language() {
        for (locale, index) in [
            ("ja-JP", 0),
            ("zh-CN", 2),
            ("zh-Hans-SG", 2),
            ("zh-TW", 3),
            ("zh-Hant-HK", 3),
            ("ne-NP", 2),
            ("en-US", 2),
        ] {
            let s = system(locale);
            // As in `find`: a stable sort keeps the system's order among equals.
            let mut cjk: Vec<&Face> = s
                .faces
                .iter()
                .filter(|f| f.file.ends_with("NotoSansCJK-Regular.ttc"))
                .collect();
            cjk.sort_by_key(|f| s.rank(f));
            assert_eq!(cjk[0].index, index, "{locale}");
        }
    }
}
