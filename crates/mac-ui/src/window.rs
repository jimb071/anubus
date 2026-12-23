//! A desktop window that shows egui, drawn by the software rasteriser into a
//! softbuffer surface: the emulator's settings window and the disk manager
//! both are one. It has its own egui context and input state; the
//! application gives it window events, asks it to [`EguiWindow::tick`] in
//! its event loop, and draws it when winit asks.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Icon, Window, WindowAttributes, WindowId};

/// A window icon from a square picture of RGBA bytes (the applications
/// embed theirs, made from the pictures in `icon/`). `None` when the bytes
/// are not a square's worth.
pub fn icon(rgba: &[u8]) -> Option<Icon> {
    let side = ((rgba.len() / 4) as f64).sqrt() as u32;
    if side == 0 || (side * side * 4) as usize != rgba.len() {
        return None;
    }
    Icon::from_rgba(rgba.to_vec(), side, side).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_icon_is_made_from_a_squares_worth_of_rgba_only() {
        assert!(super::icon(&[0x80; 16 * 16 * 4]).is_some());
        assert!(super::icon(&[]).is_none());
        assert!(super::icon(&[0; 16 * 15 * 4]).is_none());
        assert!(super::icon(&[0; 16 * 16 * 4 + 1]).is_none());
    }
}

/// `attrs` with the application's icon: the window's own (the title bar,
/// Alt-Tab) and, on Windows, the task bar's.
pub fn with_icon(attrs: WindowAttributes, icon: Option<Icon>) -> WindowAttributes {
    #[cfg(windows)]
    let attrs = {
        use winit::platform::windows::WindowAttributesExtWindows;
        attrs.with_taskbar_icon(icon.clone())
    };
    attrs.with_window_icon(icon)
}

/// How a window opens.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    /// The application's icon as square RGBA bytes (see [`icon`]); empty
    /// for none.
    pub icon: &'a [u8],
    pub title: &'a str,
    /// First and smallest size, in logical pixels.
    pub size: (f64, f64),
    pub min_size: (f64, f64),
    /// Behind egui's panels (0x00RRGGBB).
    pub background: u32,
    /// Drawn again this often without input (for what changes under it).
    pub refresh: Duration,
}

pub struct EguiWindow {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    ctx: egui::Context,
    state: egui_winit::State,
    textures: HashMap<egui::TextureId, crate::soft::Texture>,
    drawn: Instant,
    background: u32,
    refresh: Duration,
}

impl EguiWindow {
    pub fn open(event_loop: &ActiveEventLoop, o: Options<'_>) -> Result<EguiWindow, String> {
        let attrs = Window::default_attributes()
            .with_title(o.title)
            .with_inner_size(LogicalSize::new(o.size.0, o.size.1))
            .with_min_inner_size(LogicalSize::new(o.min_size.0, o.min_size.1));
        let attrs = with_icon(attrs, icon(o.icon));
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface =
            softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let ctx = egui::Context::default();
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        window.focus_window();
        Ok(EguiWindow {
            window,
            surface,
            ctx,
            state,
            textures: HashMap::new(),
            drawn: Instant::now(),
            background: o.background,
            refresh: o.refresh,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    /// Give a window event to egui; asks for a redraw when egui wants one.
    /// Returns whether egui used it.
    pub fn on_event(&mut self, event: &WindowEvent) -> bool {
        let r = self.state.on_window_event(&self.window, event);
        if r.repaint {
            self.window.request_redraw();
        }
        r.consumed
    }

    /// Ask for a redraw when egui wants one or the last is getting old.
    pub fn tick(&self) {
        if self.ctx.has_requested_repaint() || self.drawn.elapsed() >= self.refresh {
            self.window.request_redraw();
        }
    }

    /// Draw the window: `build` lays out its contents and collects what was
    /// chosen (command ids), which is returned.
    pub fn draw<T>(&mut self, mut build: impl FnMut(&mut egui::Ui, &mut Vec<T>)) -> Vec<T> {
        self.drawn = Instant::now();
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Vec::new();
        };
        if self.surface.resize(w, h).is_err() {
            return Vec::new();
        }
        let Ok(mut buf) = self.surface.buffer_mut() else {
            return Vec::new();
        };
        buf.fill(self.background);
        let raw = self.state.take_egui_input(&self.window);
        let mut chosen = Vec::new();
        let platform = crate::soft::render(
            &self.ctx,
            raw,
            &mut self.textures,
            &mut buf,
            (size.width, size.height),
            |ui| build(ui, &mut chosen),
        );
        self.state.handle_platform_output(&self.window, platform);
        let _ = buf.present();
        chosen
    }
}
