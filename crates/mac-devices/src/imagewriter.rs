//! A virtual ImageWriter II: turns the byte stream the Mac's printer driver
//! sends over the serial port into page images.
//!
//! Coordinates are in 1/160 inch horizontally and 1/144 inch vertically, so
//! a US Letter page is 1360 x 1584 dots. The driver's own conventions fit
//! this grid: text at 10 characters per inch is 16 dots per character, a
//! graphics swath (`ESC G`, eight pins at 1/72 inch) is 16 dots high, which
//! is the `ESC T16` line feed the driver sends after each swath, and the
//! default line spacing of 6 lines per inch is 24 dots.
//!
//! Supported: printable text (drawn with an 8x8 bitmap font, doubled), CR,
//! LF, FF, BS and TAB; `ESC G nnnn` (80 dpi) and `ESC g nnn` (160 dpi) bit
//! images, `ESC K nnnn` (treated as `ESC G`); `ESC T nn` (line feed in
//! 1/144 in), `ESC L nnn` (left margin in characters), `ESC A`/`ESC B`
//! (6/8 lines per inch) and the pitch selects `ESC N`/`ESC E`/`ESC q`/`ESC Q`
//! (10/12/15/17 per inch, approximate). Other escape sequences are skipped
//! (their parameters, if any, then print as text). Bit images assume bit 7 is
//! the top pin.

use font8x8::legacy::BASIC_LEGACY;

pub const PAGE_W: u32 = 1360;
pub const PAGE_H: u32 = 1584;

/// One finished page: 8-bit gray, 255 = paper, 0 = ink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub gray: Vec<u8>,
}

impl Page {
    fn blank() -> Page {
        Page {
            width: PAGE_W,
            height: PAGE_H,
            gray: vec![255; (PAGE_W * PAGE_H) as usize],
        }
    }

    /// Number of ink dots on the page.
    pub fn ink(&self) -> usize {
        self.gray.iter().filter(|&&p| p == 0).count()
    }

    fn dot(&mut self, x: u32, y: u32) {
        if x < self.width && y < self.height {
            self.gray[(y * self.width + x) as usize] = 0;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Normal,
    Esc,
    /// Reading the decimal parameter of an escape command.
    Digits {
        cmd: u8,
        need: u8,
        value: u32,
        got: u8,
    },
    /// Reading `left` bytes of bit image, `step` dots wide each.
    Graphics {
        left: u32,
        step: u32,
    },
}

#[derive(Debug)]
pub struct ImageWriter {
    pages: Vec<Page>,
    cur: Page,
    x: u32,
    y: u32,
    margin: u32,
    /// Dots between characters (16 = 10 per inch).
    pitch: u32,
    /// Line feed distance in 1/144 inch.
    line: u32,
    state: State,
    /// Bytes fed so far.
    pub bytes: u64,
}

impl Default for ImageWriter {
    fn default() -> Self {
        ImageWriter::new()
    }
}

impl ImageWriter {
    pub fn new() -> ImageWriter {
        ImageWriter {
            pages: Vec::new(),
            cur: Page::blank(),
            x: 0,
            y: 0,
            margin: 0,
            pitch: 16,
            line: 24,
            state: State::Normal,
            bytes: 0,
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        for &b in data {
            self.byte(b);
        }
        self.bytes += data.len() as u64;
    }

    /// The pages printed so far plus the one in progress (when it has ink).
    pub fn finish(mut self) -> Vec<Page> {
        if self.cur.ink() > 0 {
            self.pages.push(self.cur);
        }
        self.pages
    }

    fn new_page(&mut self) {
        let done = std::mem::replace(&mut self.cur, Page::blank());
        if done.ink() > 0 {
            self.pages.push(done);
        }
        self.x = self.margin;
        self.y = 0;
    }

    fn line_feed(&mut self) {
        self.y += self.line;
        if self.y + 16 > PAGE_H {
            self.new_page();
        }
    }

    fn glyph(&mut self, ch: u8) {
        if self.x + 16 > PAGE_W {
            // Wrap like the printer does at the right edge.
            self.x = self.margin;
            self.line_feed();
        }
        for (ry, bits) in BASIC_LEGACY[usize::from(ch & 0x7F)].iter().enumerate() {
            for rx in 0..8u32 {
                if bits >> rx & 1 != 0 {
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        self.cur
                            .dot(self.x + rx * 2 + dx, self.y + ry as u32 * 2 + dy);
                    }
                }
            }
        }
        self.x += self.pitch;
    }

    /// One column of eight pins at the current position, `step` dots wide.
    fn column(&mut self, bits: u8, step: u32) {
        for pin in 0..8u32 {
            if bits >> (7 - pin) & 1 != 0 {
                for dy in 0..2 {
                    for dx in 0..step {
                        self.cur.dot(self.x + dx, self.y + pin * 2 + dy);
                    }
                }
            }
        }
        self.x += step;
    }

    fn byte(&mut self, b: u8) {
        match self.state {
            State::Graphics { left, step } => {
                self.column(b, step);
                self.state = if left > 1 {
                    State::Graphics {
                        left: left - 1,
                        step,
                    }
                } else {
                    State::Normal
                };
            }
            State::Digits {
                cmd,
                need,
                value,
                got,
            } => {
                if b.is_ascii_digit() {
                    let value = value * 10 + u32::from(b - b'0');
                    if got + 1 == need {
                        self.command(cmd, value);
                    } else {
                        self.state = State::Digits {
                            cmd,
                            need,
                            value,
                            got: got + 1,
                        };
                    }
                } else {
                    // Malformed: drop the command and treat the byte normally.
                    self.state = State::Normal;
                    self.byte(b);
                }
            }
            State::Esc => {
                self.state = State::Normal;
                match b {
                    b'G' | b'K' => self.digits(b'G', 4),
                    b'g' => self.digits(b'g', 3),
                    b'T' => self.digits(b'T', 2),
                    b'L' => self.digits(b'L', 3),
                    b'A' => self.line = 24,
                    b'B' => self.line = 18,
                    b'N' => self.pitch = 16,
                    b'E' => self.pitch = 13,
                    b'q' => self.pitch = 11,
                    b'Q' => self.pitch = 9,
                    _ => {} // unknown: skipped
                }
            }
            State::Normal => match b {
                0x1B => self.state = State::Esc,
                0x0D => self.x = self.margin,
                0x0A => self.line_feed(),
                0x0C => self.new_page(),
                0x08 => self.x = self.x.saturating_sub(self.pitch).max(self.margin),
                0x09 => {
                    let col = (self.x - self.margin) / self.pitch;
                    self.x = self.margin + (col / 8 + 1) * 8 * self.pitch;
                }
                0x20..=0x7E => self.glyph(b),
                _ => {}
            },
        }
    }

    fn digits(&mut self, cmd: u8, need: u8) {
        self.state = State::Digits {
            cmd,
            need,
            value: 0,
            got: 0,
        };
    }

    fn command(&mut self, cmd: u8, value: u32) {
        self.state = State::Normal;
        match cmd {
            b'G' if value > 0 => {
                self.state = State::Graphics {
                    left: value,
                    step: 2,
                }
            }
            b'g' if value > 0 => {
                self.state = State::Graphics {
                    left: value,
                    step: 1,
                }
            }
            b'T' => self.line = value.clamp(1, 255),
            b'L' => {
                self.margin = (value * self.pitch).min(PAGE_W - 16);
                self.x = self.x.max(self.margin);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(data: &[u8]) -> Vec<Page> {
        let mut w = ImageWriter::new();
        w.feed(data);
        w.finish()
    }

    #[test]
    fn text_prints_ink_at_the_top_left() {
        let pages = print(b"Hello\r\n");
        assert_eq!(pages.len(), 1);
        let p = &pages[0];
        assert!(p.ink() > 100);
        // Nothing to the right of five 16-dot characters, nothing below one line.
        assert!(p.gray[..(24 * PAGE_W) as usize]
            .chunks(PAGE_W as usize)
            .all(|row| row[80..].iter().all(|&v| v == 255)));
        assert!(p.gray[(24 * PAGE_W) as usize..].iter().all(|&v| v == 255));
    }

    #[test]
    fn line_feed_and_form_feed_move_down_and_start_new_pages() {
        let pages = print(b"A\r\nB\x0cC");
        assert_eq!(pages.len(), 2);
        // Second line sits 24 dots below the first.
        let row_ink = |p: &Page, y0: u32, y1: u32| {
            p.gray[(y0 * PAGE_W) as usize..(y1 * PAGE_W) as usize]
                .iter()
                .filter(|&&v| v == 0)
                .count()
        };
        assert!(row_ink(&pages[0], 0, 16) > 0 && row_ink(&pages[0], 24, 40) > 0);
        assert_eq!(row_ink(&pages[0], 16, 24), 0);
        assert!(row_ink(&pages[1], 0, 16) > 0);
        // A trailing form feed does not add a blank page.
        assert_eq!(print(b"A\x0c").len(), 1);
        assert_eq!(print(b"\x0c\x0c").len(), 0);
    }

    #[test]
    fn graphics_columns_draw_eight_pins_with_the_top_pin_on_bit_7() {
        // ESC G 0003: three columns; the first has only the top pin, the
        // second only the bottom pin, the third all pins.
        let mut data = b"\x1bG0003".to_vec();
        data.extend_from_slice(&[0x80, 0x01, 0xFF]);
        let p = &print(&data)[0];
        let at = |x: u32, y: u32| p.gray[(y * PAGE_W + x) as usize] == 0;
        assert!(
            at(0, 0) && at(1, 0) && at(0, 1),
            "top pin, 2 dots wide and tall"
        );
        assert!(!at(0, 2) && !at(0, 14));
        assert!(
            at(2, 14) && at(3, 15) && !at(2, 0),
            "bottom pin of column 2"
        );
        assert!(at(4, 0) && at(5, 15), "full column");
        assert_eq!(p.ink(), 4 + 4 + 32, "dots drawn");
    }

    #[test]
    fn graphics_at_160_dpi_are_one_dot_wide_and_swaths_stack_with_esc_t() {
        let mut data = b"\x1bT16\x1bg002".to_vec();
        data.extend_from_slice(&[0x80, 0x80]);
        data.extend_from_slice(b"\r\n\x1bg001");
        data.push(0x80);
        let p = &print(&data)[0];
        let at = |x: u32, y: u32| p.gray[(y * PAGE_W + x) as usize] == 0;
        assert!(at(0, 0) && at(1, 0) && !at(2, 0), "two 1-dot columns");
        assert!(at(0, 16), "next swath 16 dots down");
    }

    #[test]
    fn commands_split_across_feeds_and_unknown_escapes_are_skipped() {
        let mut w = ImageWriter::new();
        w.feed(b"\x1bG00");
        w.feed(b"02\xFF");
        w.feed(&[0xFF, 0x1B, b'?', b'A']);
        let p = &w.finish()[0];
        assert!(p.ink() > 2 * 16 * 2, "both graphics columns and the letter");
    }

    #[test]
    fn a_malformed_graphics_count_does_not_swallow_the_text() {
        let p = &print(b"\x1bGxyzA")[0];
        assert!(p.ink() > 0);
    }

    #[test]
    fn long_text_wraps_and_pages_overflow_into_new_ones() {
        let text = "X".repeat(100) + "\r\n";
        let one = print(text.as_bytes());
        assert_eq!(one.len(), 1);
        let many = print("Line\r\n".repeat(80).as_bytes());
        assert_eq!(
            many.len(),
            2,
            "80 lines of 24 dots overflow a 1584-dot page"
        );
    }
}
