// SPDX-License-Identifier: GPL-3.0-only
use droiddesk_config::ThemeMode;
use std::path::Path;
use std::sync::Arc;
use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub background: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
}

pub const PRIMARY: Color32 = Color32::from_rgb(0x0A, 0x84, 0xFF);
pub const SUCCESS: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
pub const WARNING: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
pub const ERROR: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);

const DARK: Palette = Palette {
    dark: true,
    background: Color32::BLACK,
    card: Color32::from_rgb(0x1C, 0x1C, 0x1E),
    raised: Color32::from_rgb(0x2C, 0x2C, 0x2E),
    border: Color32::from_rgb(0x38, 0x38, 0x3A),
    text: Color32::from_rgb(0xF5, 0xF5, 0xF7),
    muted: Color32::from_rgb(0xA0, 0xA0, 0xA6),
};
const LIGHT: Palette = Palette {
    dark: false,
    background: Color32::from_rgb(0xF2, 0xF2, 0xF7),
    card: Color32::WHITE,
    raised: Color32::from_rgb(0xE9, 0xE9, 0xEE),
    border: Color32::from_rgb(0xD1, 0xD1, 0xD6),
    text: Color32::from_rgb(0x1C, 0x1C, 0x1E),
    muted: Color32::from_rgb(0x66, 0x66, 0x6B),
};

pub fn palette(mode: ThemeMode, system_dark: bool) -> Palette {
    match mode {
        ThemeMode::Light => LIGHT,
        ThemeMode::System if !system_dark => LIGHT,
        _ => DARK,
    }
}

const SYSTEM_FONTS: &str = "/system/fonts";
/// Scripts the built-in fonts lack, by the start of the file name in Android. Chinese, Japanese
/// and Korean are left out: their font alone would take 20 MB of memory.
const SCRIPTS: &[&str] = &[
    "NotoSansDevanagari", "NotoSansBengali", "NotoSansTamil", "NotoSansTelugu", "NotoSansGujarati", "NotoSansGurmukhi",
    "NotoSansKannada", "NotoSansMalayalam", "NotoSansSinhala", "NotoNaskhArabic", "NotoSansHebrew", "NotoSansThai", "NotoSansTibetan",
];

pub fn install_fonts(ctx: &egui::Context) {
    install_fonts_from(ctx, Path::new(SYSTEM_FONTS));
}

/// The built-in fonts and icons, then the phone's own fonts for other scripts. egui places
/// letters one by one, so such text is readable but conjuncts are not joined.
pub fn install_fonts_from(ctx: &egui::Context, system: &Path) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    for (name, data) in script_fonts(system) {
        fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_owned(data)));
        for family in fonts.families.values_mut() {
            family.push(name.clone());
        }
    }
    ctx.set_fonts(fonts);
}

fn script_fonts(dir: &Path) -> Vec<(String, Vec<u8>)> {
    const LIMIT: u64 = 2 << 20;
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.len() < LIMIT))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.contains("Bold") && !n.contains("Medium") && !n.contains("Italic"))
        .collect();
    names.sort();
    SCRIPTS
        .iter()
        .filter_map(|script| names.iter().find(|n| n.starts_with(script)))
        .filter_map(|name| Some((name.clone(), std::fs::read(dir.join(name)).ok()?)))
        // egui panics on fonts it cannot read.
        .filter(|(_, data)| ab_glyph::FontRef::try_from_slice(data).is_ok())
        .collect()
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut style = (*ctx.style()).clone();
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.background;
    v.window_fill = p.card;
    v.extreme_bg_color = p.raised;
    v.override_text_color = Some(p.text);
    v.selection.bg_fill = PRIMARY.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0_f32, PRIMARY);
    v.hyperlink_color = PRIMARY;
    v.window_corner_radius = CornerRadius::same(18);
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(10);
        w.bg_stroke = Stroke::NONE;
        w.expansion = 0.0;
    }
    v.widgets.inactive.bg_fill = p.raised;
    v.widgets.inactive.weak_bg_fill = p.raised;
    v.widgets.hovered.weak_bg_fill = p.border;
    v.widgets.active.weak_bg_fill = p.border;
    style.visuals = v;
    let font = |size| FontId::new(size, FontFamily::Proportional);
    style.text_styles = [
        (TextStyle::Heading, font(28.0)),
        (TextStyle::Body, font(16.0)),
        (TextStyle::Button, font(16.0)),
        (TextStyle::Small, font(13.5)),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 10.0);
    // Comfortable for fingers.
    style.spacing.interact_size = egui::vec2(48.0, 44.0);
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    style.interaction.selectable_labels = false;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_fonts_are_picked_carefully() {
        let d = std::env::temp_dir().join(format!("droiddesk-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let real = egui::FontDefinitions::default().font_data["Ubuntu-Light"].font.to_vec();
        for (name, data) in [
            ("NotoSansThai-Bold.ttf", &real[..]),
            ("NotoSansThai-Regular.ttf", &real),
            ("NotoSansTamil-Regular.ttf", b"not a font"),
            ("Roboto-Regular.ttf", &real),
        ] {
            std::fs::write(d.join(name), data).unwrap();
        }
        let found: Vec<String> = script_fonts(&d).into_iter().map(|f| f.0).collect();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(found, ["NotoSansThai-Regular.ttf"]);
        assert!(script_fonts(&d).is_empty(), "a missing folder is fine");
    }
}
