//! The user's side of the machine: the pointer, the ADB keyboard and
//! mouse, the serial console and Open Firmware's prompt on it, and the
//! text on the screen.

use crate::{ati, plain_text, screen, BeigeG3};
use mac_devices::rage128;

impl BeigeG3 {
    /// The text on the display, read back from the frame buffer with the
    /// firmware's console font (8-bit modes; `None` without a display, a
    /// mode or the font in RAM).
    pub fn screen_text(&self) -> Option<String> {
        let a = self.bus.ati.as_ref()?;
        let (w, h, bpp, start, stride) = a.mode()?;
        if bpp != 8 {
            return None;
        }
        let font_at = screen::find_font(&self.bus.ram)?;
        let font = &self.bus.ram[font_at..font_at + screen::GLYPHS * screen::CELL_H];
        Some(screen::read_text(w, h, font, |x, y| {
            a.vram.get(start + y * stride + x).copied().unwrap_or(0)
        }))
    }

    /// Where the video driver has put the hardware cursor (its hot spot is
    /// assumed at the image's top left, as for the arrow), or `None` while
    /// the cursor is off. On a board without a display chip (the Blue and
    /// White G3) it is the cursor of the first display card in the slots.
    ///
    /// Mac OS X's window server draws some pointers itself and parks the
    /// hardware cursor at 2047 meanwhile: the Installer's arrow into the
    /// frame, where [`rage128::find_arrow`] looks for it, and the I-beam over a text
    /// field with the card's scaler (then it is the middle of the picture
    /// last drawn that way).
    pub fn pointer(&self) -> Option<(i32, i32)> {
        let Some(a) = self.bus.ati.as_ref() else {
            use rage128::reg;
            let chip = &self.bus.slots.display_card()?.chip;
            let posn = chip.reg(reg::CUR_HORZ_VERT_POSN);
            let parked = posn >> 16 & 0x7FF == 0x7FF && posn & 0x7FF == 0x7FF;
            if parked || chip.reg(reg::CRTC_GEN_CNTL) & 1 << 16 == 0 {
                let arrow = chip
                    .frame_xrgb()
                    .and_then(|(w, h, px)| rage128::find_arrow(w, h, &px, None));
                let scaled = chip.sw_cursor.map(|(x, y, w, h)| (x + w / 2, y + h / 2));
                return arrow.or(scaled);
            }
            let off = chip.reg(reg::CUR_HORZ_VERT_OFF);
            return Some((
                (posn >> 16 & 0x7FF) as i32 - (off >> 16 & 0x3F) as i32,
                (posn & 0xFFF) as i32 - (off & 0x3F) as i32,
            ));
        };
        if a.reg32(ati::reg::GEN_TEST_CNTL) & 0x80 == 0 {
            return None;
        }
        let posn = a.reg32(ati::reg::CUR_HORZ_VERT_POSN);
        let off = a.reg32(ati::reg::CUR_HORZ_VERT_OFF);
        Some((
            (posn & 0x7FF) as i32 - (off & 0x3F) as i32,
            ((posn >> 16) & 0x7FF) as i32 - ((off >> 16) & 0x3F) as i32,
        ))
    }

    /// Move the pointer to (`x`, `y`) by feeding the mouse small steps and
    /// watching where the cursor goes (the guest accelerates the mouse).
    /// Returns false if it does not get there (or within a pixel of it)
    /// in `frames` frames. A pointer hidden for a second is nudged into
    /// view (Mac OS X shows none until the mouse first moves).
    pub fn point_at(&mut self, x: i32, y: i32, frames: u32) -> bool {
        let mut near = 0;
        let mut hidden = 0;
        let mut last = None;
        for _ in 0..frames {
            // (Where it was last seen, while it has a shape not known here.)
            last = self.pointer().or(last);
            let Some((cx, cy)) = last else {
                hidden += 1;
                if hidden % 60 == 0 {
                    self.mouse_move(2, 2);
                }
                self.step_frame();
                continue;
            };
            let (dx, dy) = (x - cx, y - cy);
            if dx == 0 && dy == 0 {
                return true;
            }
            // The guest's mouse scaling can step over a position for good:
            // one pixel off is taken after a few tries.
            if dx.abs() <= 1 && dy.abs() <= 1 {
                near += 1;
                if near > 8 {
                    return true;
                }
            }
            let step = |d: i32| {
                if d.abs() > 24 {
                    d.signum() * 6
                } else {
                    d.signum()
                }
            };
            self.mouse_move(step(dx), step(dy));
            self.step_frame();
            self.step_frame();
        }
        false
    }

    /// Point at (`x`, `y`) and click there.
    pub fn click_at(&mut self, x: i32, y: i32) -> bool {
        let ok = self.point_at(x, y, 1200);
        self.mouse_button(true);
        for _ in 0..8 {
            self.step_frame();
        }
        self.mouse_button(false);
        for _ in 0..8 {
            self.step_frame();
        }
        ok
    }

    /// A key of the ADB keyboard went down or up (ADB key code).
    pub fn key_event(&mut self, code: u8, down: bool) {
        self.bus.cuda.key_event(code, down);
    }

    /// The ADB mouse moved (counts; positive is right and down).
    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        self.bus.cuda.adb.mouse_move(dx, dy);
    }

    /// The ADB mouse button went down or up.
    pub fn mouse_button(&mut self, down: bool) {
        self.bus.cuda.adb.mouse_button(down);
    }

    /// Hold ADB keys down from now on (the keyboard queues their key-down
    /// events): `ADB_OPEN_FIRMWARE` is Command-Option-O-F.
    pub fn hold_keys(&mut self, codes: &[u8]) {
        self.bus.cuda.hold_keys(codes);
    }

    /// Release ADB keys.
    pub fn release_keys(&mut self, codes: &[u8]) {
        self.bus.cuda.release_keys(codes);
    }

    /// Type on the ADB keyboard (see `cuda::adb_key_code`).
    pub fn type_text(&mut self, text: &str) {
        self.bus.cuda.type_text(text);
    }

    /// Type on the serial console (SCC channel A): the bytes are fed to the
    /// receiver as the guest reads them.
    pub fn serial_send(&mut self, text: &str) {
        self.bus.serial_in.extend(text.bytes());
    }

    /// Run until the console output from byte `from` on contains `needle`
    /// (checked every 100,000 instructions), at most `max` instructions.
    pub fn run_until_console(&mut self, from: usize, needle: &str, max: u64) -> bool {
        let n = needle.as_bytes();
        let mut done = 0;
        loop {
            let tail = &self.bus.console[from.min(self.bus.console.len())..];
            if tail.windows(n.len().max(1)).any(|w| w == n) {
                return true;
            }
            if done >= max {
                return false;
            }
            self.run(100_000);
            done += 100_000;
        }
    }

    /// Type one line at the Open Firmware prompt on the serial console and
    /// run until the next prompt (at most `max` instructions). Returns the
    /// prompt line with the command and everything printed after it, as a
    /// terminal would show it, or `None` if no prompt came back.
    pub fn of_command(&mut self, line: &str, max: u64) -> Option<String> {
        let at = self.bus.console.len();
        let line_start = self.bus.console[..at]
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |i| i + 1);
        self.serial_send(line);
        self.serial_send("\r");
        // The interpreter answers " ok" on a line of its own, then the
        // stack depth and "> ".
        if !self.run_until_console(at, " ok\r\n", max) {
            return None;
        }
        let ok = self.bus.console.len() - 1;
        if !self.run_until_console(ok, "> ", max) {
            return None;
        }
        Some(plain_text(&self.bus.console[line_start..]))
    }

    /// What the guest has written to the console (SCC channel A) so far.
    pub fn console_text(&self) -> String {
        String::from_utf8_lossy(&self.bus.console).into_owned()
    }
}
