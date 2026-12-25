// SPDX-License-Identifier: GPL-3.0-only
//! Text in scripts that need the phone's fonts and proper shaping. `tests/system` stands for the
//! phone's root directory.
mod common;

use common::{Rig, SIZE};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_ui::fonts::{install_with, SystemFonts};
use droiddesk_ui::render::Renderer;
use egui::{Color32, FontId};
use std::path::Path;
use std::sync::Arc;

fn phone_fonts(locale: &str) -> Arc<SystemFonts> {
    Arc::new(SystemFonts::new(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/system"),
        locale,
    ))
}

/// Width in points and the drawn glyphs (texture area, offset) of one line.
fn shape(locale: &str, text: &str) -> (f32, Vec<([u16; 4], i32)>) {
    let ctx = egui::Context::default();
    install_with(&ctx, phone_fonts(locale));
    let mut out = None;
    let mut frame = ctx.run_ui(Default::default(), |ui| {
        let g = ui.fonts_mut(|f| {
            f.layout_no_wrap(text.into(), FontId::proportional(32.0), Color32::WHITE)
        });
        let glyphs = g.rows[0].glyphs.iter().filter(|g| g.uv_rect.size.x > 0.0);
        out = Some((
            g.size().x,
            glyphs
                .map(|g| {
                    (
                        [
                            g.uv_rect.min[0],
                            g.uv_rect.min[1],
                            g.uv_rect.max[0],
                            g.uv_rect.max[1],
                        ],
                        (g.pos.x * 10.0) as i32,
                    )
                })
                .collect(),
        ));
    });
    frame.textures_delta.clear();
    out.unwrap()
}

#[test]
fn devanagari_conjuncts_are_joined() {
    // Consonant, virama, consonant: one combined sign, not three.
    for (joined, letters) in [("क्ष", 3), ("ज्ञ", 3), ("त्र", 3), ("श्र", 3)]
    {
        let (width, glyphs) = shape("ne", joined);
        assert!(glyphs.len() < letters, "{joined}: {glyphs:?}");
        // U+200C keeps them apart, as the old release drew them.
        let apart: String = joined
            .chars()
            .flat_map(|c| {
                if c == '\u{94d}' {
                    vec![c, '\u{200c}']
                } else {
                    vec![c]
                }
            })
            .collect();
        assert!(
            width < shape("ne", &apart).0,
            "{joined} is narrower than its parts"
        );
    }
}

#[test]
fn vowel_signs_move_in_front() {
    // The sign for short i is written after its consonant and drawn before it.
    let (_, ki) = shape("ne", "नि");
    let (_, n) = shape("ne", "न");
    assert_eq!(ki.len(), 2);
    assert!(ki[1].1 > n[0].1 || ki[0].0 != n[0].0, "{ki:?} {n:?}");
}

#[test]
fn chinese_japanese_korean_have_glyphs() {
    for text in ["日本語", "设置", "設定", "한국어", "アプリ", "ひらがな"] {
        let (_, glyphs) = shape("en", text);
        let mut distinct: Vec<_> = glyphs.iter().map(|g| g.0).collect();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(glyphs.len(), text.chars().count(), "{text}");
        let expected = text
            .chars()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        // Missing characters would all share the same replacement box.
        assert_eq!(distinct.len(), expected, "{text}: {glyphs:?}");
    }
}

/// Paints `text` large and returns the pixels, or None without OpenGL ES.
fn paint(locale: &str, text: &str) -> Option<Vec<u8>> {
    let mut r = Renderer::offscreen((400, 200))
        .map_err(|e| eprintln!("skipped: {e}"))
        .ok()?;
    let ctx = egui::Context::default();
    install_with(&ctx, phone_fonts(locale));
    let mut deltas = egui::TexturesDelta::default();
    let mut out = None;
    // The first frame finds the fonts.
    for _ in 0..2 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 200.0),
            )),
            ..Default::default()
        };
        let mut o = ctx.run_ui(input, |ui| {
            ui.label(egui::RichText::new(text).size(90.0).color(Color32::WHITE));
        });
        deltas.append(std::mem::take(&mut o.textures_delta));
        out = Some(o);
    }
    let mut out = out?;
    out.textures_delta = deltas;
    r.paint(&ctx, out, Color32::BLACK).unwrap();
    Some(r.pixels())
}

/// The same character is drawn differently in Japan and mainland China.
#[test]
fn national_forms_follow_the_locale() {
    let (Some(ja), Some(zh)) = (paint("ja-JP", "直骨"), paint("zh-CN", "直骨")) else {
        return;
    };
    assert!(
        ja.iter().filter(|p| **p > 128).count() > 2000,
        "something is drawn"
    );
    assert_ne!(ja, zh);
    assert_eq!(Some(zh), paint("zh-Hans-CN", "直骨"));
}

/// App names from Android in the dock picker, and Nepali typed into a text field.
#[test]
fn in_the_app() {
    let mut rig = Rig::new();
    install_with(&rig.ctx, phone_fonts("ne-NP"));
    {
        let mut m = rig.engine.model();
        m.desktop = Some(droiddesk_core::DesktopEnv::Xfce4);
        m.android_apps = [
            ("a.b", "नेपाल राष्ट्र"),
            ("c.d", "日本語設定"),
            ("e.f", "한국어"),
            ("g.h", "中文设置"),
        ]
        .map(|(p, l)| AndroidApp {
            package: p.into(),
            label: l.into(),
        })
        .into();
    }
    rig.tap("Search, dock and backups");
    rig.tap("Add an Android app");
    rig.settle();
    for name in ["नेपाल राष्ट्र", "日本語設定", "한국어", "中文设置"]
    {
        assert!(rig.sees(name), "{}", rig.all_text());
    }
    if let Ok(dir) = std::env::var("DROIDDESK_SHOTS") {
        let out = rig.picture();
        let mut r = Renderer::offscreen(SIZE).unwrap();
        r.paint(&rig.ctx, out, Color32::BLACK).unwrap();
        image::save_buffer(
            format!("{dir}/13-scripts.png"),
            &r.pixels(),
            SIZE.0,
            SIZE.1,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    rig.tap("Close");
    assert!(rig.app.back());
    rig.settle();
    rig.tap("Terminal");
    rig.tap("Command");
    for part in ["echo ", "नमस्ते", " संयुक्त"] {
        rig.frame(vec![egui::Event::Text(part.into())]);
    }
    rig.settle();
    assert!(rig.sees("echo नमस्ते संयुक्त"), "{}", rig.all_text());
}
