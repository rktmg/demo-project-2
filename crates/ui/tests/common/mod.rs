// SPDX-License-Identifier: GPL-3.0-only
//! A pretend phone for UI tests: records platform calls and drives the app by visible text.
#![allow(dead_code)]
use droiddesk_core::{AppPaths, Error, Result};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_runtime::platform::ReadSeek;
use droiddesk_runtime::{http::Http, DeviceInfo, Engine, Platform};
use droiddesk_ui::{App, Insets};
use egui::{pos2, Event, PointerButton, Pos2, Rect, Shape};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub struct Phone {
    pub dir: tempfile::TempDir,
    pub calls: Mutex<Vec<String>>,
}

impl Phone {
    fn call(&self, what: impl Into<String>) {
        self.calls.lock().unwrap().push(what.into());
    }
}

impl Platform for Phone {
    fn paths(&self) -> AppPaths {
        AppPaths::new(
            self.dir.path().join("files"),
            self.dir.path().join("cache"),
            self.dir.path().join("lib"),
        )
    }
    fn dev(&self) -> std::path::PathBuf {
        self.dir.path().join("dev")
    }
    fn asset(&self, name: &str) -> Result<Box<dyn ReadSeek>> {
        Err(Error::other(format!("no asset {name}")))
    }
    fn version(&self) -> String {
        "3.0.0".into()
    }
    fn device(&self) -> DeviceInfo {
        DeviceInfo {
            model: "Pixel 9".into(),
            android: "16".into(),
            abi: "arm64-v8a".into(),
            gpu: "mali".into(),
            ram_mb: 12000,
        }
    }
    fn android_apps(&self) -> Vec<AndroidApp> {
        [
            ("com.android.chrome", "Chrome"),
            ("com.maps", "Maps"),
            ("com.camera", "Camera"),
        ]
        .map(|(p, l)| AndroidApp {
            package: p.into(),
            label: l.into(),
        })
        .into()
    }
    fn app_icon_png(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn launch_app(&self, p: &str) -> Result<()> {
        self.call(format!("launch {p}"));
        Ok(())
    }
    fn open_setting(&self, id: &str) {
        self.call(format!("setting {id}"));
    }
    fn open_url(&self, url: &str) {
        self.call(format!("url {url}"));
    }
    fn keep_alive(&self, on: bool) {
        self.call(format!("keep_alive {on}"));
    }
    fn show_desktop(&self) {
        self.call("show_desktop");
    }
    fn close_desktop(&self) {
        self.call("close_desktop");
    }
    fn stop_x_server(&self) {
        self.call("stop_x");
    }
    fn verify_update(&self, _: &Path) -> Result<()> {
        Ok(())
    }
    fn install_update(&self, _: &Path) -> Result<()> {
        Ok(())
    }
    fn battery_unrestricted(&self) -> bool {
        false
    }
    fn request_battery_exemption(&self) {
        self.call("battery");
    }
    fn is_home_app(&self) -> bool {
        false
    }
    fn request_home_role(&self) {
        self.call("home");
    }
    fn choose_other_home(&self) {}
    fn repaint(&self) {}
}

pub const SIZE: (u32, u32) = (1080, 2340);
pub const SCALE: f32 = 2.625;
pub const INSETS: Insets = Insets {
    top: 36.0,
    bottom: 20.0,
    keyboard: 0.0,
};

pub struct Rig {
    pub phone: Arc<Phone>,
    pub engine: Engine,
    pub ctx: egui::Context,
    pub app: App,
    pub insets: Insets,
    time: f64,
    texts: Vec<(String, Rect)>,
    /// What a screen reader gets, after `ctx.enable_accesskit()`.
    pub spoken: Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>,
    /// All texture changes since the start.
    textures: egui::TexturesDelta,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.textures.clear();
    }
}

impl Rig {
    pub fn new() -> Self {
        let phone = Arc::new(Phone {
            dir: tempfile::tempdir().unwrap(),
            calls: Mutex::default(),
        });
        std::fs::create_dir_all(phone.paths().files).unwrap();
        let engine = Engine::new(phone.clone(), Http::new());
        // No network in tests.
        engine.update_settings(|s| s.update_last_check = u64::MAX);
        let ctx = egui::Context::default();
        let app = App::new(engine.clone(), &ctx);
        Self {
            phone,
            engine,
            ctx,
            app,
            insets: INSETS,
            time: 0.0,
            texts: vec![],
            spoken: vec![],
            textures: Default::default(),
        }
    }

    /// An installation fails before it needs the network: a file is where a folder belongs.
    pub fn break_setup(&self) {
        std::fs::write(self.phone.paths().stand_ins(), "in the way").unwrap();
    }

    pub fn screen() -> Rect {
        Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(SIZE.0 as f32 / SCALE, SIZE.1 as f32 / SCALE),
        )
    }

    /// Draws once. The texture changes are kept for `picture`.
    pub fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.time += 0.1;
        let mut input = egui::RawInput {
            screen_rect: Some(Self::screen()),
            time: Some(self.time),
            events,
            max_texture_side: Some(8192),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(SCALE);
        let (app, insets) = (&mut self.app, self.insets);
        let mut out = self.ctx.run_ui(input, |ui| app.update(ui, insets));
        if let Some(update) = out.platform_output.accesskit_update.take() {
            self.spoken = update.nodes;
        }
        self.textures
            .append(std::mem::take(&mut out.textures_delta));
        self.texts.clear();
        for s in &out.shapes {
            collect(&s.shape, s.clip_rect, &mut self.texts);
        }
        out
    }

    /// Lets animations finish.
    pub fn settle(&mut self) {
        for _ in 0..12 {
            self.frame(vec![]);
        }
    }

    /// The screen with every texture since the start, for a new renderer.
    pub fn picture(&mut self) -> egui::FullOutput {
        self.settle();
        let mut out = self.frame(vec![]);
        out.textures_delta = self.textures.clone();
        out
    }

    pub fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    pub fn all_text(&self) -> String {
        self.texts
            .iter()
            .map(|t| t.0.as_str())
            .collect::<Vec<_>>()
            .join(" | ")
    }

    pub fn tap(&mut self, text: &str) {
        self.settle();
        // The last match is the topmost one, for example inside a dialog.
        let rect = self
            .texts
            .iter()
            .rev()
            .find(|(t, _)| t == text)
            .unwrap_or_else(|| panic!("{text:?} is not on screen: {}", self.all_text()))
            .1;
        self.tap_at(rect.center());
    }

    pub fn tap_at(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Event::PointerMoved(at), button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![Event::PointerGone]);
        self.settle();
    }

    pub fn swipe_up(&mut self, distance: f32) {
        let from = Self::screen().center();
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Event::PointerMoved(from), button(from, true)]);
        for i in 1..=10 {
            self.frame(vec![Event::PointerMoved(pos2(
                from.x,
                from.y - distance * i as f32 / 10.0,
            ))]);
        }
        let end = pos2(from.x, from.y - distance);
        self.frame(vec![button(end, false), Event::PointerGone]);
        self.settle();
    }

    pub fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..200 {
            if done(self) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("timed out: {what}");
    }

    pub fn calls(&self) -> Vec<String> {
        self.phone.calls.lock().unwrap().clone()
    }
}

fn collect(shape: &Shape, clip: Rect, out: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Text(t) => {
            let rect = Rect::from_min_size(t.pos, t.galley.size()).intersect(clip);
            if rect.is_positive() {
                out.push((t.galley.text().to_owned(), rect));
            }
        }
        Shape::Vec(v) => v.iter().for_each(|s| collect(s, clip, out)),
        _ => {}
    }
}
