//! The second screen: a window of its own for a display card in a Power
//! Mac's PCI slot (a PCI Rage 128 beside the machine's own screen). The Mac
//! OS puts it beside the main screen and moves the pointer onto it itself,
//! so the window takes no input: the mouse and keyboard stay with the main
//! window (a click here hands the focus back to it), and the picture,
//! with the card's palette and hardware cursor, is drawn through
//! softbuffer, placed in the window as the main window's scale places its
//! picture (`viewport`: Fit, Integer Scale, Stretch; nearest pixel). A
//! frame in which the card's picture did not change is not drawn again.

use std::num::NonZeroU32;
use std::sync::Arc;

use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use crate::gpu::Rect;
use crate::menu::Scale;
use crate::viewport;
use mac_devices::pci::PictureChange;

pub struct SecondScreen {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    /// The card's picture as last taken, and its size.
    frame: Vec<u32>,
    size: Option<(u32, u32)>,
    /// The picture size the window was last sized for.
    sized_for: Option<(u32, u32)>,
    /// What `frame` holds of the card's picture (the card's token).
    seen: u64,
    /// Pictures taken that asked for a redraw (the rest were unchanged).
    pub redraws: u64,
}

impl SecondScreen {
    /// Open the window (640x480 until the card shows a picture).
    pub fn open(event_loop: &ActiveEventLoop, title: &str) -> Result<SecondScreen, String> {
        let attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(PhysicalSize::new(640, 480));
        let attrs = mac_ui::window::with_icon(attrs, mac_ui::window::icon(crate::ICON));
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface =
            softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        Ok(SecondScreen {
            window,
            surface,
            frame: Vec::new(),
            size: None,
            sized_for: None,
            seen: u64::MAX,
            redraws: 0,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Take the card's picture (`take` brings the buffer, which holds the
    /// picture the token stands for, up to date and gives its size and
    /// what changed; `None` while the card shows nothing) and ask for a
    /// redraw if it changed. The first picture sizes the window to it; a
    /// later change of its size does only when `follow` (the "Resize
    /// Window" scales), and otherwise the picture is scaled into the
    /// window as it is.
    pub fn update(
        &mut self,
        follow: bool,
        take: impl FnOnce(&mut Vec<u32>, &mut u64) -> Option<((u32, u32), PictureChange)>,
    ) {
        let taken = take(&mut self.frame, &mut self.seen);
        let size = taken.map(|t| t.0);
        if !needs_redraw(self.size, taken) {
            return;
        }
        self.size = size;
        if let Some(s) = self.size {
            if self.sized_for != Some(s) && (follow || self.sized_for.is_none()) {
                self.sized_for = Some(s);
                let _ = self.window.request_inner_size(PhysicalSize::new(s.0, s.1));
            }
        }
        self.redraws += 1;
        self.window.request_redraw();
    }

    /// Draw the last picture into the window, placed as `scale` places the
    /// main window's.
    pub fn present(&mut self, scale: Scale) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buf) = self.surface.buffer_mut() else {
            return;
        };
        match self.size {
            Some((sw, sh)) => {
                let r = viewport::picture(scale, w.get(), h.get(), 0, sw, sh);
                scale_into(&self.frame, (sw, sh), &mut buf, w.get(), r);
            }
            None => buf.fill(0),
        }
        let _ = buf.present();
    }

    /// Give the keyboard and mouse back to the main window.
    pub fn refocus(main: &Window) {
        main.focus_window();
    }
}

/// Whether a picture just taken has to be drawn: its size is not the one
/// shown (the card turned on or off, or changed mode), or something in it
/// changed.
pub fn needs_redraw(shown: Option<(u32, u32)>, taken: Option<((u32, u32), PictureChange)>) -> bool {
    match taken {
        Some((size, change)) => shown != Some(size) || change != PictureChange::Same,
        None => shown.is_some(),
    }
}

/// `src` (`sw` x `sh` pixels) into the rectangle `r` of `dst` (rows of
/// `dw` pixels), nearest pixel, on black. A rectangle that does not lie
/// in `dst` is not drawn.
pub fn scale_into(src: &[u32], (sw, sh): (u32, u32), dst: &mut [u32], dw: u32, r: Rect) {
    dst.fill(0);
    let dh = (dst.len() as u32).checked_div(dw).unwrap_or(0);
    let (w, h, x0, y0) = (r.w, r.h, r.x, r.y);
    if sw == 0
        || sh == 0
        || w == 0
        || h == 0
        || x0 + w > dw
        || y0 + h > dh
        || src.len() < (sw * sh) as usize
    {
        return;
    }
    for y in 0..h {
        let sy = (u64::from(y) * u64::from(sh) / u64::from(h)) as u32;
        let src_row = &src[(sy * sw) as usize..((sy + 1) * sw) as usize];
        let dst_row = &mut dst[((y0 + y) * dw + x0) as usize..((y0 + y) * dw + x0 + w) as usize];
        for (x, d) in dst_row.iter_mut().enumerate() {
            let sx = (x as u64 * u64::from(sw) / u64::from(w)) as usize;
            *d = src_row[sx];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the window draws with `scale`.
    fn scale_into(src: &[u32], s: (u32, u32), dst: &mut [u32], d: (u32, u32)) {
        scale_as(Scale::Fit, src, s, dst, d);
    }

    fn scale_as(scale: Scale, src: &[u32], s: (u32, u32), dst: &mut [u32], d: (u32, u32)) {
        let r = viewport::picture(scale, d.0, d.1, 0, s.0, s.1);
        super::scale_into(src, s, dst, d.0, r);
    }

    #[test]
    fn a_voodoo_picture_is_placed_by_the_scale_in_an_ultrawide_window() {
        // A Voodoo4's or Voodoo5's 640x480 in a 5120x1440 window: one
        // colour a pixel row and column, so where each lands is checked.
        let (sw, sh, dw, dh) = (640u32, 480u32, 5120u32, 1440u32);
        let src: Vec<u32> = (0..sw * sh)
            .map(|i| (i % sw) << 12 | (i / sw) | 1 << 23)
            .collect();
        let at = |dst: &[u32], x: u32, y: u32| dst[(y * dw + x) as usize];
        let px = |x: u32, y: u32| x << 12 | y | 1 << 23;
        let mut dst = vec![7; (dw * dh) as usize];
        // Fit and Integer Scale: 3x, centred, 1600 columns of black each
        // side; not pinned to the corner.
        for scale in [Scale::Fit, Scale::Integer] {
            scale_as(scale, &src, (sw, sh), &mut dst, (dw, dh));
            assert_eq!(at(&dst, 0, 0), 0, "{scale:?}: black at the corner");
            assert_eq!(at(&dst, 1599, 700), 0, "{scale:?}");
            assert_eq!(at(&dst, 1600, 0), px(0, 0), "{scale:?}");
            assert_eq!(at(&dst, 1602, 2), px(0, 0), "{scale:?}: a 3x3 block");
            assert_eq!(at(&dst, 1603, 3), px(1, 1), "{scale:?}");
            assert_eq!(at(&dst, 3519, 1439), px(639, 479), "{scale:?}");
            assert_eq!(at(&dst, 3520, 1439), 0, "{scale:?}");
        }
        // Stretch and Desktop (CRT): the whole window, 8x across and 3x
        // down.
        for scale in [Scale::Stretch, Scale::Desktop] {
            scale_as(scale, &src, (sw, sh), &mut dst, (dw, dh));
            assert_eq!(at(&dst, 0, 0), px(0, 0), "{scale:?}");
            assert_eq!(at(&dst, 7, 2), px(0, 0), "{scale:?}");
            assert_eq!(at(&dst, 8, 3), px(1, 1), "{scale:?}");
            assert_eq!(at(&dst, 5119, 1439), px(639, 479), "{scale:?}");
        }
        // 1x in a window larger than the picture: whole pixels, centred
        // (the largest whole scale that fits, as in the main window).
        let mut small = vec![7; 700 * 500];
        let r = viewport::picture(Scale::X1, 700, 500, 0, sw, sh);
        assert_eq!((r.x, r.y, r.w, r.h), (30, 10, 640, 480));
        super::scale_into(&src, (sw, sh), &mut small, 700, r);
        assert_eq!(small[10 * 700 + 30], px(0, 0));
        assert_eq!(small[0], 0);
        // A rectangle that is not in the window draws nothing.
        let bad = Rect {
            x: 100,
            y: 0,
            w: 640,
            h: 480,
        };
        super::scale_into(&src, (sw, sh), &mut small, 700, bad);
        assert!(small.iter().all(|&p| p == 0));
    }

    #[test]
    fn an_unchanged_picture_is_not_drawn_again() {
        use PictureChange::*;
        let s = (640, 480);
        assert!(needs_redraw(None, Some((s, All))), "the first picture");
        assert!(!needs_redraw(Some(s), Some((s, Same))), "nothing changed");
        assert!(needs_redraw(Some(s), Some((s, Rows(3, 4)))));
        assert!(
            needs_redraw(Some(s), Some(((800, 600), Same))),
            "a new size"
        );
        assert!(needs_redraw(Some(s), None), "the card turned off");
        assert!(!needs_redraw(None, None), "still off");
    }

    #[test]
    fn a_picture_fills_the_window_with_its_proportions_kept() {
        // 2x1: red, blue.
        let src = [0xFF_0000, 0x00_00FF];
        // The same size: copied.
        let mut dst = vec![7; 2];
        scale_into(&src, (2, 1), &mut dst, (2, 1));
        assert_eq!(dst, src);
        // Twice as large each way.
        let mut dst = vec![0; 8];
        scale_into(&src, (2, 1), &mut dst, (4, 2));
        assert_eq!(dst, [0xFF_0000, 0xFF_0000, 0x0000FF, 0x0000FF].repeat(2));
        // A taller window: black bars above and below.
        let mut dst = vec![9; 2 * 3];
        scale_into(&src, (2, 1), &mut dst, (2, 3));
        assert_eq!(dst, [0, 0, 0xFF_0000, 0x00_00FF, 0, 0]);
        // A wider one: bars at the sides.
        let mut dst = vec![9; 6];
        scale_into(&src, (2, 1), &mut dst, (6, 1));
        assert_eq!(dst, [0, 0, 0xFF_0000, 0x00_00FF, 0, 0]);
        // 4x2 into 8x2: as large as the height allows, centred.
        let src = [1, 2, 3, 4, 5, 6, 7, 8];
        let mut dst = vec![9; 16];
        scale_into(&src, (4, 2), &mut dst, (8, 2));
        assert_eq!(dst, [0, 0, 1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8, 0, 0]);
    }
}
