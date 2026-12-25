// SPDX-License-Identifier: GPL-3.0-only
//! egui on OpenGL ES through EGL. Used unchanged on Android (window surface) and in tests
//! (off-screen surface).
#![allow(unsafe_code)]

use droiddesk_core::{Error, Result};
use glow::HasContext;
use khronos_egl as egl;
use std::ffi::c_void;
use std::sync::Arc;

type Egl = egl::DynamicInstance<egl::EGL1_4>;

fn egl_err(what: &str) -> impl Fn(egl::Error) -> Error + '_ {
    move |e| Error::other(format!("{what}: {e}"))
}

/// An OpenGL ES context with the surface it currently draws to. Lives and dies on one thread.
///
/// Android takes the window away whenever the app is hidden. The context, with the font and icon
/// textures in it, stays; see [`detach`](Self::detach).
pub struct Renderer {
    egl: Egl,
    display: egl::Display,
    config: egl::Config,
    context: egl::Context,
    surface: egl::Surface,
    gl: Arc<glow::Context>,
    painter: egui_glow::Painter,
    size: (u32, u32),
}

fn pbuffer(
    egl: &Egl,
    display: egl::Display,
    config: egl::Config,
    size: (u32, u32),
) -> Result<egl::Surface> {
    let attributes = [
        egl::WIDTH,
        size.0 as egl::Int,
        egl::HEIGHT,
        size.1 as egl::Int,
        egl::NONE,
    ];
    egl.create_pbuffer_surface(display, config, &attributes)
        .map_err(egl_err("create pbuffer"))
}

impl Renderer {
    /// Draws into memory; read the result with [`pixels`](Self::pixels).
    pub fn offscreen(size: (u32, u32)) -> Result<Self> {
        Self::create(size, egl::PBUFFER_BIT)
    }

    /// Without a window yet, but able to draw to one.
    pub fn windowless() -> Result<Self> {
        Self::create((1, 1), egl::WINDOW_BIT | egl::PBUFFER_BIT)
    }

    /// Draws into an `ANativeWindow` from now on.
    ///
    /// # Safety
    /// `window` must be a valid native window that stays alive until [`detach`](Self::detach),
    /// the next `attach` or drop.
    pub unsafe fn attach(&mut self, window: *mut c_void, size: (u32, u32)) -> Result<()> {
        // A window can have only one surface at a time.
        self.detach()?;
        // SAFETY: guaranteed by the caller.
        let surface = unsafe {
            self.egl
                .create_window_surface(self.display, self.config, window, None)
        }
        .map_err(egl_err("create window surface"))?;
        self.replace(surface, size)
    }

    /// Lets go of the window, keeping all textures.
    pub fn detach(&mut self) -> Result<()> {
        let surface = pbuffer(&self.egl, self.display, self.config, (1, 1))?;
        self.replace(surface, (1, 1))
    }

    #[doc(hidden)]
    pub fn resize_for_tests(&mut self, size: (u32, u32)) -> Result<()> {
        let surface = pbuffer(&self.egl, self.display, self.config, size)?;
        self.replace(surface, size)
    }

    fn replace(&mut self, surface: egl::Surface, size: (u32, u32)) -> Result<()> {
        if let Err(e) = self.egl.make_current(
            self.display,
            Some(surface),
            Some(surface),
            Some(self.context),
        ) {
            let _ = self.egl.destroy_surface(self.display, surface);
            return Err(egl_err("make current")(e));
        }
        let old = std::mem::replace(&mut self.surface, surface);
        self.size = size;
        self.egl
            .destroy_surface(self.display, old)
            .map_err(egl_err("destroy surface"))
    }

    fn create(size: (u32, u32), surface_bits: egl::Int) -> Result<Self> {
        let library = if cfg!(target_os = "android") {
            "libEGL.so"
        } else {
            "libEGL.so.1"
        };
        // SAFETY: loads the system's EGL library; its initialisers are safe to run.
        let egl = unsafe { Egl::load_required_from_filename(library) }
            .map_err(|e| Error::other(format!("load EGL: {e:?}")))?;
        // SAFETY: the default display needs no native handle.
        let display = unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }
            .ok_or_else(|| Error::other("no EGL display"))?;
        egl.initialize(display).map_err(egl_err("initialize EGL"))?;
        egl.bind_api(egl::OPENGL_ES_API)
            .map_err(egl_err("bind OpenGL ES"))?;
        const ES3_BIT: egl::Int = 0x40;
        let choose = |renderable: egl::Int| {
            let attributes = [
                egl::SURFACE_TYPE,
                surface_bits,
                egl::RENDERABLE_TYPE,
                renderable,
                egl::RED_SIZE,
                8,
                egl::GREEN_SIZE,
                8,
                egl::BLUE_SIZE,
                8,
                egl::ALPHA_SIZE,
                8,
                egl::NONE,
            ];
            egl.choose_first_config(display, &attributes).ok().flatten()
        };
        let (config, version) = choose(ES3_BIT)
            .map(|c| (c, 3))
            .or_else(|| choose(egl::OPENGL_ES2_BIT).map(|c| (c, 2)))
            .ok_or_else(|| Error::other("no usable EGL configuration"))?;
        let context = egl
            .create_context(
                display,
                config,
                None,
                &[egl::CONTEXT_CLIENT_VERSION, version, egl::NONE],
            )
            .map_err(egl_err("create context"))?;
        let surface = match pbuffer(&egl, display, config, size) {
            Ok(s) => s,
            Err(e) => {
                let _ = egl.destroy_context(display, context);
                return Err(e);
            }
        };
        egl.make_current(display, Some(surface), Some(surface), Some(context))
            .map_err(egl_err("make current"))?;
        // SAFETY: the context is current on this thread, and EGL returns valid functions.
        let gl = Arc::new(unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        });
        let painter = egui_glow::Painter::new(gl.clone(), "", None, false)
            .map_err(|e| Error::other(format!("egui painter: {e}")))?;
        Ok(Self {
            egl,
            display,
            config,
            context,
            surface,
            gl,
            painter,
            size,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn set_size(&mut self, size: (u32, u32)) {
        self.size = size;
    }

    pub fn max_texture_side(&self) -> usize {
        self.painter.max_texture_side()
    }

    /// Paints one frame on `background` (premultiplied; transparent for the overlay).
    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        mut output: egui::FullOutput,
        background: egui::Color32,
    ) -> Result<()> {
        let [r, g, b, a] = background.to_normalized_gamma_f32();
        // SAFETY: our context is current on this thread.
        unsafe {
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.clear_color(r, g, b, a);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
        let scale = output.pixels_per_point;
        let primitives = ctx.tessellate(output.shapes, scale);
        self.painter.paint_and_update_textures(
            self.size.into(),
            scale,
            &primitives,
            &mut output.textures_delta,
        );
        self.egl
            .swap_buffers(self.display, self.surface)
            .map_err(egl_err("swap buffers"))
    }

    /// RGBA rows, top to bottom.
    pub fn pixels(&self) -> Vec<u8> {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let mut data = vec![0u8; w * h * 4];
        // SAFETY: the buffer holds exactly width * height RGBA pixels.
        unsafe {
            self.gl.read_pixels(
                0,
                0,
                w as i32,
                h as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut data)),
            );
        }
        data.chunks_exact(w * 4).rev().flatten().copied().collect()
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.painter.destroy();
        let _ = self.egl.make_current(self.display, None, None, None);
        let _ = self.egl.destroy_surface(self.display, self.surface);
        let _ = self.egl.destroy_context(self.display, self.context);
        // The display stays initialised: other renderers in this process share it.
    }
}
