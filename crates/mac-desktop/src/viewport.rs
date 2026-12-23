//! Where the Mac's picture goes in the host window, and what a host pointer
//! position or movement is in the Mac's pixels.
//!
//! The window's size is the user's; the guest's video mode only decides
//! the window's size with the two "Resize Window" scales (1x and 2x) and,
//! for the desktop's mode alone, with Desktop (CRT). Everything here is
//! arithmetic on sizes, with no window: the presenters (`draw.rs`) place
//! the picture with [`rect`], and the pointer is mapped with [`to_guest`]
//! and [`delta_to_guest`].

use crate::gpu::{self, Rect};
use crate::menu::Scale;

/// How a picture is placed in the area the window has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// The largest whole-number scale that fits (at least 1), centred:
    /// every Mac pixel the same square block of window pixels.
    Whole,
    /// The largest size that fits with the picture's aspect ratio kept,
    /// centred: bars at the sides (pillarbox) or above and below
    /// (letterbox).
    Fit,
    /// The whole area, whatever that does to the aspect ratio.
    Stretch,
}

impl Scale {
    /// The window follows the guest's video mode: it is sized again when
    /// the mode changes. With the others it keeps the size the user gave
    /// it (Desktop follows the Mac OS desktop's mode only; see
    /// `App::about_to_wait`).
    pub fn resizes_window(self) -> bool {
        matches!(self, Scale::X1 | Scale::X2)
    }

    /// How this scale places an `fw` by `fh` picture in an area `win_w` by
    /// `view_h`. A picture larger than the area is shrunk to fit with every
    /// scale but Stretch: none crops.
    pub fn placement(self, win_w: u32, view_h: u32, fw: u32, fh: u32) -> Placement {
        match self {
            // Desktop (CRT) is a monitor of a fixed size: like a tube, it
            // fills its screen with every mode the Mac sets.
            Scale::Stretch | Scale::Desktop => Placement::Stretch,
            Scale::Fit => Placement::Fit,
            Scale::X1 | Scale::X2 | Scale::Integer => {
                if gpu::picture_fit(false, win_w, view_h, fw, fh) {
                    Placement::Fit
                } else {
                    Placement::Whole
                }
            }
        }
    }
}

/// The picture's rectangle: an `fw` by `fh` picture in the area `win_w`
/// wide and `view_h` high that starts `top` pixels down the window.
pub fn rect(p: Placement, win_w: u32, view_h: u32, top: u32, fw: u32, fh: u32) -> Rect {
    match p {
        Placement::Whole => gpu::picture_rect(win_w, view_h, top, fw, fh, false),
        Placement::Fit => gpu::picture_rect(win_w, view_h, top, fw, fh, true),
        Placement::Stretch => Rect {
            x: 0,
            y: top,
            w: win_w,
            h: view_h,
        },
    }
}

/// The rectangle `scale` gives the picture ([`Scale::placement`], then
/// [`rect`]).
pub fn picture(scale: Scale, win_w: u32, view_h: u32, top: u32, fw: u32, fh: u32) -> Rect {
    rect(
        scale.placement(win_w, view_h, fw, fh),
        win_w,
        view_h,
        top,
        fw,
        fh,
    )
}

/// The inner size a "Resize Window" scale asks for: the guest's mode times
/// `factor`, with `bar` rows for the status strip under it.
pub fn window_size((fw, fh): (u32, u32), factor: u32, bar: u32) -> (u32, u32) {
    (fw * factor, fh * factor + bar)
}

/// The Mac pixel under the window position `(x, y)` (physical pixels, as
/// winit's `CursorMoved` gives them): `None` on the bars around the picture
/// and outside the window. Each Mac pixel owns the window pixels its block
/// covers, so the left half of a 2x block and its right half are the same
/// Mac pixel, and the last Mac pixel ends where the picture ends.
pub fn to_guest(pic: Rect, (fw, fh): (u32, u32), (x, y): (f64, f64)) -> Option<(u32, u32)> {
    if pic.w == 0 || pic.h == 0 || fw == 0 || fh == 0 {
        return None;
    }
    let (px, py) = (x - f64::from(pic.x), y - f64::from(pic.y));
    if px < 0.0 || py < 0.0 || px >= f64::from(pic.w) || py >= f64::from(pic.h) {
        return None;
    }
    let gx = (px * f64::from(fw) / f64::from(pic.w)).floor() as u32;
    let gy = (py * f64::from(fh) / f64::from(pic.h)).floor() as u32;
    Some((gx.min(fw - 1), gy.min(fh - 1)))
}

/// As [`to_guest`], with a position on the bars taken to the nearest edge
/// of the picture: where an absolute pointer is held while the host's is
/// outside the picture.
pub fn to_guest_clamped(pic: Rect, guest: (u32, u32), (x, y): (f64, f64)) -> Option<(u32, u32)> {
    if pic.w == 0 || pic.h == 0 {
        return None;
    }
    let cx = x.clamp(f64::from(pic.x), f64::from(pic.x + pic.w) - 0.5);
    let cy = y.clamp(f64::from(pic.y), f64::from(pic.y + pic.h) - 0.5);
    to_guest(pic, guest, (cx, cy))
}

/// A movement of `(dx, dy)` window pixels in Mac pixels: divided by the
/// picture's scale on each axis (they differ with Stretch), so the Mac's
/// pointer crosses the picture when the host's crosses it. The bars do not
/// matter to a movement.
pub fn delta_to_guest(pic: Rect, (fw, fh): (u32, u32), (dx, dy): (f64, f64)) -> (f64, f64) {
    if pic.w == 0 || pic.h == 0 {
        return (dx, dy);
    }
    (
        dx * f64::from(fw) / f64::from(pic.w),
        dy * f64::from(fh) / f64::from(pic.h),
    )
}

/// Emulated frames (three seconds) the Finder's menu bar must stay drawn in a
/// mode before the Desktop scale takes that mode for the desktop's.
pub(crate) const DESKTOP_SETTLE: u64 = 180;

/// Whether a mode the menu bar has been drawn in since frame `since` is
/// settled at frame `now`.
pub(crate) fn desktop_settled(since: u64, now: u64) -> bool {
    now.saturating_sub(since) >= DESKTOP_SETTLE
}

/// The scale an ordinary window opens at: `wanted`, lowered until the guest
/// screen fits the monitor (never below 1).
pub(crate) fn window_factor(wanted: u32, screen: (u32, u32), monitor: Option<(u32, u32)>) -> u32 {
    let mut f = wanted.max(1);
    if let Some((mw, mh)) = monitor {
        while f > 1 && (screen.0 * f > mw || screen.1 * f > mh) {
            f -= 1;
        }
    }
    f
}

/// A window size no larger than the monitor.
/// Height the title bar and the taskbar take from the monitor, about.
pub(crate) const WINDOW_FRAME: u32 = 96;

pub(crate) fn clamp_to_monitor(size: (u32, u32), monitor: Option<(u32, u32)>) -> (u32, u32) {
    match monitor {
        Some((mw, mh)) => (size.0.min(mw), size.1.min(mh)),
        None => size,
    }
}

/// Index of the video mode for exclusive fullscreen among `modes` (width,
/// height, refresh in mHz, bit depth): the monitor's `native` size if it is
/// offered, else the largest; then the highest refresh rate and depth.
pub(crate) fn best_video_mode(modes: &[(u32, u32, u32, u16)], native: (u32, u32)) -> Option<usize> {
    let at_native = modes.iter().any(|m| (m.0, m.1) == native);
    modes
        .iter()
        .enumerate()
        .filter(|(_, m)| !at_native || (m.0, m.1) == native)
        .max_by_key(|(_, m)| (u64::from(m.0) * u64::from(m.1), m.2, m.3))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VGA: (u32, u32) = (640, 480);
    const FHD: (u32, u32) = (1920, 1080);
    const WIDE: (u32, u32) = (5120, 1440);

    fn pic(scale: Scale, win: (u32, u32)) -> Rect {
        picture(scale, win.0, win.1, 0, VGA.0, VGA.1)
    }

    fn r(x: u32, y: u32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn fit_keeps_the_aspect_ratio_and_centres() {
        // 1080 rows: 2.25x, 1440 columns, 240 at each side.
        assert_eq!(pic(Scale::Fit, FHD), r(240, 0, 1440, 1080));
        // 1440 rows: 3x, 1920 columns, 1600 at each side.
        assert_eq!(pic(Scale::Fit, WIDE), r(1600, 0, 1920, 1440));
        // A window taller than 4:3: bars above and below.
        assert_eq!(
            picture(Scale::Fit, 1000, 1000, 0, 640, 480),
            r(0, 125, 1000, 750)
        );
        // Desktop (CRT) fills its window like Stretch, as a monitor does.
        assert_eq!(pic(Scale::Desktop, FHD), pic(Scale::Stretch, FHD));
    }

    #[test]
    fn integer_takes_the_largest_whole_scale() {
        // 2x in 1080 rows (3x would need 1440).
        assert_eq!(pic(Scale::Integer, FHD), r(320, 60, 1280, 960));
        // 3x exactly in 1440 rows.
        assert_eq!(pic(Scale::Integer, WIDE), r(1600, 0, 1920, 1440));
        // Never under 1x while the picture fits; shrunk when it does not.
        assert_eq!(
            picture(Scale::Integer, 700, 500, 0, 640, 480),
            r(30, 10, 640, 480)
        );
        assert_eq!(
            picture(Scale::Integer, 320, 400, 0, 640, 480),
            r(0, 80, 320, 240)
        );
    }

    #[test]
    fn stretch_fills_the_window() {
        assert_eq!(pic(Scale::Stretch, FHD), r(0, 0, 1920, 1080));
        assert_eq!(pic(Scale::Stretch, WIDE), r(0, 0, 5120, 1440));
        // Under a status strip's worth of rows, with a top offset.
        assert_eq!(
            picture(Scale::Stretch, 1920, 1056, 24, 640, 480),
            r(0, 24, 1920, 1056)
        );
    }

    #[test]
    fn one_to_one_sizes_the_window_for_the_mode() {
        // The window a "Resize Window" scale asks for, and the picture in
        // it: the whole window, each Mac pixel one window pixel (or four).
        assert_eq!(window_size(VGA, 1, 0), (640, 480));
        assert_eq!(pic(Scale::X1, window_size(VGA, 1, 0)), r(0, 0, 640, 480));
        assert_eq!(window_size(VGA, 2, 24), (1280, 984));
        assert_eq!(pic(Scale::X2, (1280, 960)), r(0, 0, 1280, 960));
        // In a window it did not size (a maximised or full-screen one) the
        // picture is whole-number scaled and centred, as before.
        assert_eq!(pic(Scale::X1, FHD), r(320, 60, 1280, 960));
        assert_eq!(pic(Scale::X1, WIDE), r(1600, 0, 1920, 1440));
    }

    #[test]
    fn only_the_resize_scales_follow_the_guests_mode() {
        for s in [Scale::Fit, Scale::Integer, Scale::Stretch, Scale::Desktop] {
            assert!(!s.resizes_window(), "{s:?}");
        }
        assert!(Scale::X1.resizes_window() && Scale::X2.resizes_window());
        // A host window keeps showing the whole guest screen across mode
        // changes: 640x480, 800x600 and 1024x768 all land inside it.
        for win in [FHD, WIDE] {
            for (fw, fh) in [(640, 480), (800, 600), (1024, 768), (1920, 1080)] {
                for s in [Scale::Fit, Scale::Integer, Scale::Stretch] {
                    let p = picture(s, win.0, win.1, 0, fw, fh);
                    assert!(p.x + p.w <= win.0 && p.y + p.h <= win.1, "{s:?} {p:?}");
                    assert!(p.w >= fw.min(win.0) && p.h >= fh.min(win.1), "{s:?} {p:?}");
                }
            }
        }
    }

    #[test]
    fn a_pointer_on_the_picture_is_a_mac_pixel_and_on_the_bars_is_none() {
        // Fit in 1920x1080: the picture is columns 240..1680 at 2.25x.
        let p = pic(Scale::Fit, FHD);
        assert_eq!(to_guest(p, VGA, (240.0, 0.0)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (1679.9, 1079.9)), Some((639, 479)));
        assert_eq!(to_guest(p, VGA, (960.0, 540.0)), Some((320, 240)));
        assert_eq!(to_guest(p, VGA, (239.9, 540.0)), None, "left bar");
        assert_eq!(to_guest(p, VGA, (1680.0, 540.0)), None, "right bar");
        assert_eq!(to_guest(p, VGA, (-1.0, 5.0)), None);
        // 2.25 window pixels a Mac pixel: 242.2 is still pixel 0, 242.3 is 1.
        assert_eq!(to_guest(p, VGA, (242.2, 0.0)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (242.3, 0.0)), Some((1, 0)));

        // Fit in 5120x1440: columns 1600..3520 at 3x.
        let p = pic(Scale::Fit, WIDE);
        assert_eq!(to_guest(p, VGA, (1600.0, 0.0)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (1602.9, 2.9)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (1603.0, 3.0)), Some((1, 1)));
        assert_eq!(to_guest(p, VGA, (3519.0, 1439.0)), Some((639, 479)));
        assert_eq!(to_guest(p, VGA, (2560.0, 720.0)), Some((320, 240)));
        assert_eq!(to_guest(p, VGA, (1599.0, 720.0)), None);
        assert_eq!(to_guest(p, VGA, (3520.0, 720.0)), None);

        // Integer in 1920x1080: 2x at (320, 60).
        let p = pic(Scale::Integer, FHD);
        assert_eq!(to_guest(p, VGA, (320.0, 60.0)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (321.0, 61.0)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (322.0, 62.0)), Some((1, 1)));
        assert_eq!(to_guest(p, VGA, (1599.0, 1019.0)), Some((639, 479)));
        assert_eq!(to_guest(p, VGA, (960.0, 59.0)), None, "above the picture");
        assert_eq!(to_guest(p, VGA, (960.0, 1020.0)), None, "below it");
        // Integer in 5120x1440 is 3x, the same rectangle as Fit's.
        assert_eq!(pic(Scale::Integer, WIDE), pic(Scale::Fit, WIDE));

        // Stretch: no bars; 3 by 2.25 window pixels a Mac pixel in 1920x1080.
        let p = pic(Scale::Stretch, FHD);
        assert_eq!(to_guest(p, VGA, (0.0, 0.0)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (2.9, 2.2)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (3.0, 2.3)), Some((1, 1)));
        assert_eq!(to_guest(p, VGA, (1919.0, 1079.0)), Some((639, 479)));
        // 8 by 3 in 5120x1440.
        let p = pic(Scale::Stretch, WIDE);
        assert_eq!(to_guest(p, VGA, (7.9, 2.9)), Some((0, 0)));
        assert_eq!(to_guest(p, VGA, (8.0, 3.0)), Some((1, 1)));
        assert_eq!(to_guest(p, VGA, (5119.0, 1439.0)), Some((639, 479)));
        assert_eq!(to_guest(p, VGA, (2560.0, 720.0)), Some((320, 240)));

        // 1:1 in the window it sized: the position is the pixel.
        let p = pic(Scale::X1, (640, 480));
        for at in [(0u32, 0u32), (1, 1), (333, 222), (639, 479)] {
            let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5);
            assert_eq!(to_guest(p, VGA, pos), Some(at));
        }
        assert_eq!(to_guest(p, VGA, (640.0, 10.0)), None);
    }

    #[test]
    fn every_mac_pixel_is_reached_and_owns_an_even_share() {
        // Each Mac column's share of the picture's columns differs by at
        // most one window pixel, with every scale and both windows.
        for win in [FHD, WIDE] {
            for s in [Scale::Fit, Scale::Integer, Scale::Stretch] {
                let p = pic(s, win);
                let mut share = vec![0u32; VGA.0 as usize];
                for x in 0..win.0 {
                    if let Some((gx, _)) = to_guest(p, VGA, (f64::from(x) + 0.5, f64::from(p.y))) {
                        share[gx as usize] += 1;
                    }
                }
                let (lo, hi) = (share.iter().min().unwrap(), share.iter().max().unwrap());
                assert!(*lo >= 1 && hi - lo <= 1, "{s:?} {win:?}: {lo}..{hi}");
                assert_eq!(share.iter().sum::<u32>(), p.w);
            }
        }
    }

    #[test]
    fn a_pointer_on_a_bar_clamps_to_the_pictures_edge() {
        let p = pic(Scale::Fit, WIDE);
        assert_eq!(to_guest_clamped(p, VGA, (0.0, 720.0)), Some((0, 240)));
        assert_eq!(to_guest_clamped(p, VGA, (5119.0, 720.0)), Some((639, 240)));
        assert_eq!(to_guest_clamped(p, VGA, (2560.0, -40.0)), Some((320, 0)));
        assert_eq!(to_guest_clamped(p, VGA, (2560.0, 9999.0)), Some((320, 479)));
        // On the picture it is `to_guest`.
        assert_eq!(
            to_guest_clamped(p, VGA, (2560.0, 720.0)),
            to_guest(p, VGA, (2560.0, 720.0))
        );
        assert_eq!(to_guest_clamped(r(0, 0, 0, 0), VGA, (1.0, 1.0)), None);
    }

    #[test]
    fn a_movement_is_divided_by_the_pictures_scale() {
        // Fit: 2.25x and 3x on both axes; the bars change nothing.
        assert_eq!(
            delta_to_guest(pic(Scale::Fit, FHD), VGA, (225.0, -90.0)),
            (100.0, -40.0)
        );
        assert_eq!(
            delta_to_guest(pic(Scale::Fit, WIDE), VGA, (300.0, 30.0)),
            (100.0, 10.0)
        );
        // Integer: 2x in 1920x1080.
        assert_eq!(
            delta_to_guest(pic(Scale::Integer, FHD), VGA, (10.0, 6.0)),
            (5.0, 3.0)
        );
        // Stretch: each axis its own scale (8 and 3 in 5120x1440).
        assert_eq!(
            delta_to_guest(pic(Scale::Stretch, WIDE), VGA, (80.0, 30.0)),
            (10.0, 10.0)
        );
        // Crossing the picture is crossing the Mac's screen.
        let p = pic(Scale::Stretch, FHD);
        assert_eq!(
            delta_to_guest(p, VGA, (f64::from(p.w), f64::from(p.h))),
            (640.0, 480.0)
        );
        // 1:1: unchanged.
        assert_eq!(
            delta_to_guest(pic(Scale::X1, (640, 480)), VGA, (7.0, -3.0)),
            (7.0, -3.0)
        );
        // No picture: unchanged, not a division by zero.
        assert_eq!(delta_to_guest(r(0, 0, 0, 0), VGA, (4.0, 5.0)), (4.0, 5.0));
    }
}
