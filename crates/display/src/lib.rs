// SPDX-License-Identifier: GPL-3.0-only
//! Desktop geometry and the translation of Android input into X11 input. Platform-free, so the
//! whole gesture behaviour is testable on any machine.
#![forbid(unsafe_code)]

pub mod gesture;
pub mod keys;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

pub const fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Size of the X11 screen for a surface, at `scale` percent.
pub fn desktop_size(width: u32, height: u32, scale: u32) -> (u32, u32) {
    let scale = scale.max(1);
    ((width * 100 / scale).max(1), (height * 100 / scale).max(1))
}

/// Part of the X11 screen that is currently drawn, and where on the surface it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Viewport {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub source_left: f32,
    pub source_top: f32,
    pub source_width: f32,
    pub source_height: f32,
}

impl Viewport {
    /// The whole desktop stretched over the whole surface.
    pub fn full(surface: (u32, u32), desktop: (u32, u32)) -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            width: surface.0 as f32,
            height: surface.1 as f32,
            source_left: 0.0,
            source_top: 0.0,
            source_width: desktop.0 as f32,
            source_height: desktop.1 as f32,
        }
    }
    pub fn scale(&self) -> Point {
        if self.width <= 0.0 || self.height <= 0.0 {
            return pt(1.0, 1.0);
        }
        pt(
            self.source_width / self.width,
            self.source_height / self.height,
        )
    }
    pub fn to_desktop(&self, p: Point) -> Point {
        let s = self.scale();
        pt(
            (p.x - self.left) * s.x + self.source_left,
            (p.y - self.top) * s.y + self.source_top,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_desktop_and_mapping() {
        let surface = (1080, 2400);
        let desktop = desktop_size(1080, 2400, 150);
        assert_eq!(desktop, (720, 1600));
        let v = Viewport::full(surface, desktop);
        assert_eq!(v.to_desktop(pt(540.0, 1200.0)), pt(360.0, 800.0));
        assert_eq!(desktop_size(10, 10, 0), (1000, 1000));
        assert_eq!(Viewport::default().scale(), pt(1.0, 1.0));
    }
}
