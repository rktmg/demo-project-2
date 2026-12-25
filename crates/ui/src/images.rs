// SPDX-License-Identifier: GPL-3.0-only
//! Decodes icons once and keeps them as textures.
use droiddesk_runtime::icons::Icon;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;

/// Larger inputs are damaged or hostile, not icons.
const MAX_SIDE: u32 = 2048;

#[derive(Default)]
pub struct Images {
    textures: HashMap<String, Option<TextureHandle>>,
}

impl Images {
    /// Texture for `key`; `load` runs on first use. `None` from `load` is asked again later.
    pub fn get(
        &mut self,
        ctx: &Context,
        key: &str,
        load: impl FnOnce() -> Option<Icon>,
    ) -> Option<egui::TextureId> {
        if !self.textures.contains_key(key) {
            let icon = load()?;
            let image = decode(&icon);
            if image.is_none() {
                log::debug!("icon {key} could not be decoded");
            }
            let texture = image.map(|i| ctx.load_texture(key, i, TextureOptions::LINEAR));
            self.textures.insert(key.to_owned(), texture);
        }
        self.textures.get(key)?.as_ref().map(TextureHandle::id)
    }
}

pub fn decode(icon: &Icon) -> Option<ColorImage> {
    match icon {
        Icon::Png(data) => {
            let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
                .with_guessed_format()
                .ok()?;
            let mut limits = image::Limits::default();
            (limits.max_image_width, limits.max_image_height) = (Some(MAX_SIDE), Some(MAX_SIDE));
            reader.limits(limits);
            let image = reader.decode().ok()?.thumbnail(144, 144).to_rgba8();
            Some(ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                &image,
            ))
        }
        Icon::Svg(data) => {
            let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
            let size = 128u32;
            let mut map = resvg::tiny_skia::Pixmap::new(size, size)?;
            let scale = size as f32 / tree.size().width().max(tree.size().height());
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(scale, scale),
                &mut map.as_mut(),
            );
            Some(ColorImage::from_rgba_premultiplied(
                [size as usize, size as usize],
                map.data(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_png_and_svg_and_survives_garbage() {
        let logo = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/logo.png"
        ))
        .unwrap();
        assert!(decode(&Icon::Png(logo.clone())).unwrap().resolution()[0] <= 144);
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#f00"/></svg>"##;
        let image = decode(&Icon::Svg(svg.to_vec())).unwrap();
        assert_eq!(image.pixels()[0], egui::Color32::RED);
        assert!(decode(&Icon::Png(logo[..200].to_vec())).is_none());
        assert!(decode(&Icon::Svg(b"<svg".to_vec())).is_none());
    }
}
