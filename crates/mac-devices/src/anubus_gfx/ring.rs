//! The card's command ring (card version 2, `CAPS` bit 2): a driver in the
//! guest writes commands into a ring in its own RAM and rings the doorbell
//! (`RING_TAIL`); the card then carries out every command from `RING_HEAD`
//! to the tail at once, on the host, reading what the commands name from
//! guest RAM directly. One register write runs any number of commands, so
//! a guest pays for its drawing in stores to RAM rather than in accesses
//! to a device, and the pixel work is the host's.
//!
//! # Registers (BAR 1)
//!
//! | Offset | Name | |
//! |---|---|---|
//! | `80` | `RING_BASE` | the ring's physical address in guest RAM (a multiple of 4) |
//! | `84` | `RING_SIZE` | its bytes: a power of two from 64 to 1 MB (others turn the ring off) |
//! | `88` | `RING_HEAD` | where the card reads next (bytes from the base); a write sets it and the tail, emptying the ring |
//! | `8C` | `RING_TAIL` | the doorbell: where the driver's commands end; the card runs up to it |
//! | `90` | `RING_STATUS` | read only: bit 0 stopped on an error, bits 15-8 the command's opcode, bits 23-16 why ([`Fault`]); cleared by a write of `RING_HEAD` |
//! | `94` | `RING_DONE` | read only: commands carried out since reset |
//!
//! # Commands
//!
//! Words are big-endian, as the guest stores them. Each command is a
//! header, `opcode << 24 | words` (the count includes the header), then
//! its arguments. Coordinates are unsigned pixels. A command reads from
//! the ring past its end at the ring's start again.
//!
//! The 2D commands draw on the *surface*: the shown frame (offset 0, the
//! mode's stride, format and size) until `SURFACE` names another.
//! Rectangles are cut to it. Pixels are values in the surface's format,
//! stored in the guest's byte order as the frame buffer holds them.
//!
//! | Op | Name | Arguments |
//! |---|---|---|
//! | `00` | `NOP` | any words, skipped |
//! | `01` | `SURFACE` | offset, stride, format, width, height (all 0: the shown frame again) |
//! | `02` | `FILL` | x, y, w, h, pixel |
//! | `03` | `PATTERN` | x, y, w, h, fg, bg, rows 0-3, rows 4-7 (8x8, one byte a row, bit 7 the left), flags (bit 0: clear bits leave the surface) |
//! | `04` | `COPY` | sx, sy, dx, dy, w, h (overlap allowed) |
//! | `05` | `HOST_BLIT` | guest address, stride in bytes, dx, dy, w, h: pixels in the surface's format |
//! | `06` | `TEMPLATE` | guest address, stride in bytes, dx, dy, w, h, fg, bg, flags (bit 0 as `PATTERN`): one bit a pixel, bit 7 of each byte the left |
//! | `07` | `CURSOR` | flags (bit 0 shown, bit 1 an image follows), x, y, hot spot (x \| y << 8), guest address of 32x32 `AA RR GG BB` pixels |
//! | `08` | `OVERLAY` | flags (bit 0 on, bit 1 colour key), format, offset, stride, source w, h, U offset, V offset, chroma stride, dx, dy, dw, dh, key (`00RRGGBB`) |
//! | `10` | `TEX_IMAGE_2D` | see below |
//! | `11` | `TEX_SUB_IMAGE_2D` | see below |
//!
//! `OVERLAY` puts video from the card's memory over the picture, scaled
//! from the source's size to the window's (nearest pixel), where the
//! picture's colour is the key (or everywhere without bit 1). Formats: 0
//! `YUY2` (Y0 U Y1 V), 1 `UYVY` (U Y0 V Y1), 2 `YV12` (a Y plane and
//! quarter-size U and V planes at their own offsets). BT.601 video range.
//!
//! The texture commands do for a guest what its own OpenGL would do in
//! software: convert a picture in guest RAM, laid out by OpenGL's unpack
//! rules, into the layout a graphics chip takes, at another guest address
//! (`tools/anubus-gl-shim/` hands the result to the real OpenGL in a
//! format it copies as it is). Arguments: source address, source format
//! ([`TexSource`]), width, height, row length (0: the width), alignment
//! (1, 2, 4 or 8), skip pixels, skip rows, destination address,
//! destination stride in bytes, destination format ([`TexTarget`]). The
//! two commands do the same; they are told apart for a driver's sake.

use super::{AnubusGfx, PixelFormat};

pub mod reg {
    pub const RING_BASE: u32 = 0x80;
    pub const RING_SIZE: u32 = 0x84;
    pub const RING_HEAD: u32 = 0x88;
    pub const RING_TAIL: u32 = 0x8C;
    pub const RING_STATUS: u32 = 0x90;
    pub const RING_DONE: u32 = 0x94;
}

pub mod op {
    pub const NOP: u8 = 0x00;
    pub const SURFACE: u8 = 0x01;
    pub const FILL: u8 = 0x02;
    pub const PATTERN: u8 = 0x03;
    pub const COPY: u8 = 0x04;
    pub const HOST_BLIT: u8 = 0x05;
    pub const TEMPLATE: u8 = 0x06;
    pub const CURSOR: u8 = 0x07;
    pub const OVERLAY: u8 = 0x08;
    pub const TEX_IMAGE_2D: u8 = 0x10;
    pub const TEX_SUB_IMAGE_2D: u8 = 0x11;
}

/// Why the ring stopped (`RING_STATUS` bits 23-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No ring: `RING_SIZE` is not a power of two from 64 to 1 MB, or the
    /// ring is not in guest RAM.
    NoRing = 1,
    UnknownOp = 2,
    /// A header's count of 0, or a command running past the tail.
    BadLength = 3,
    /// An address or a size outside guest RAM or the card's memory.
    OutOfRange = 4,
    /// An argument the command does not take (a format, an alignment).
    BadArgument = 5,
}

/// The pixels a texture command reads, as OpenGL's `format`/`type` lay
/// them out in memory (bytes in order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexSource {
    /// `GL_RGBA`, `GL_UNSIGNED_BYTE`: R, G, B, A.
    Rgba8 = 0,
    /// `GL_BGRA`, `GL_UNSIGNED_BYTE`: B, G, R, A.
    Bgra8 = 1,
    /// `GL_BGRA`, `GL_UNSIGNED_INT_8_8_8_8_REV` on a big-endian guest: A,
    /// R, G, B.
    Argb8 = 2,
    /// `GL_RGB`, `GL_UNSIGNED_BYTE`: R, G, B (alpha 1).
    Rgb8 = 3,
    /// `GL_LUMINANCE`: L (alpha 1).
    L8 = 4,
    /// `GL_LUMINANCE_ALPHA`: L, A.
    La8 = 5,
}

impl TexSource {
    pub fn from_code(c: u32) -> Option<TexSource> {
        use TexSource::*;
        [Rgba8, Bgra8, Argb8, Rgb8, L8, La8]
            .get(c as usize)
            .copied()
    }

    pub fn bytes(self) -> usize {
        match self {
            TexSource::Rgb8 => 3,
            TexSource::L8 => 1,
            TexSource::La8 => 2,
            _ => 4,
        }
    }

    /// A pixel's bytes as (A, R, G, B).
    fn argb(self, p: &[u8]) -> [u32; 4] {
        let b = |i: usize| u32::from(p[i]);
        match self {
            TexSource::Rgba8 => [b(3), b(0), b(1), b(2)],
            TexSource::Bgra8 => [b(3), b(2), b(1), b(0)],
            TexSource::Argb8 => [b(0), b(1), b(2), b(3)],
            TexSource::Rgb8 => [255, b(0), b(1), b(2)],
            TexSource::L8 => [255, b(0), b(0), b(0)],
            TexSource::La8 => [b(1), b(0), b(0), b(0)],
        }
    }
}

/// The layout a texture command writes: big-endian words, as a
/// big-endian guest's OpenGL takes them for `GL_BGRA` with the packed
/// `_REV` types (the Radeon 7500 keeps 32-bit textures of Mac OS X's
/// OpenGL as `ARGB4444`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexTarget {
    /// 16 bits: A in bits 15-12, then R, G, B (`GL_UNSIGNED_SHORT_4_4_4_4_REV`).
    Argb4444 = 0,
    /// 16 bits: A in bit 15 (`GL_UNSIGNED_SHORT_1_5_5_5_REV`).
    Argb1555 = 1,
    /// 16 bits, no alpha (`GL_RGB`, `GL_UNSIGNED_SHORT_5_6_5`).
    Rgb565 = 2,
    /// 32 bits: A, R, G, B bytes (`GL_UNSIGNED_INT_8_8_8_8_REV`).
    Argb8888 = 3,
}

impl TexTarget {
    pub fn from_code(c: u32) -> Option<TexTarget> {
        use TexTarget::*;
        [Argb4444, Argb1555, Rgb565, Argb8888]
            .get(c as usize)
            .copied()
    }

    pub fn bytes(self) -> usize {
        if self == TexTarget::Argb8888 {
            4
        } else {
            2
        }
    }

    /// (A, R, G, B) of 8 bits each as the target's word, each component
    /// rounded to the nearest of its own bits.
    pub fn pack(self, [a, r, g, b]: [u32; 4]) -> u32 {
        let to = |c: u32, bits: u32| (c * ((1 << bits) - 1) + 127) / 255;
        match self {
            TexTarget::Argb4444 => to(a, 4) << 12 | to(r, 4) << 8 | to(g, 4) << 4 | to(b, 4),
            TexTarget::Argb1555 => {
                u32::from(a >= 128) << 15 | to(r, 5) << 10 | to(g, 5) << 5 | to(b, 5)
            }
            TexTarget::Rgb565 => to(r, 5) << 11 | to(g, 6) << 5 | to(b, 5),
            TexTarget::Argb8888 => a << 24 | r << 16 | g << 8 | b,
        }
    }
}

/// A texture command's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexUpload {
    pub src: u32,
    pub src_format: TexSource,
    pub width: u32,
    pub height: u32,
    /// `GL_UNPACK_ROW_LENGTH` (0: the width).
    pub row_length: u32,
    /// `GL_UNPACK_ALIGNMENT`: 1, 2, 4 or 8.
    pub alignment: u32,
    pub skip_pixels: u32,
    pub skip_rows: u32,
    pub dst: u32,
    pub dst_stride: u32,
    pub dst_format: TexTarget,
}

impl TexUpload {
    /// Bytes from one source row to the next, by OpenGL's unpack rules
    /// (components of one byte: the row rounded up to the alignment).
    pub fn src_stride(&self) -> usize {
        let len = if self.row_length == 0 {
            self.width
        } else {
            self.row_length
        } as usize;
        let a = self.alignment as usize;
        (len * self.src_format.bytes()).div_ceil(a) * a
    }

    /// Convert in `ram` (guest RAM from physical address 0): the guest
    /// bytes written (first, last + 1), or the fault.
    pub fn run(&self, ram: &mut [u8]) -> Result<Option<(u32, u32)>, Fault> {
        if !matches!(self.alignment, 1 | 2 | 4 | 8) {
            return Err(Fault::BadArgument);
        }
        if self.width == 0 || self.height == 0 {
            return Ok(None);
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let (sb, db) = (self.src_format.bytes(), self.dst_format.bytes());
        let stride = self.src_stride();
        let first =
            self.src as usize + self.skip_rows as usize * stride + self.skip_pixels as usize * sb;
        let src_end = first + (h - 1) * stride + w * sb;
        let dst_end = self.dst as usize + (h - 1) * self.dst_stride as usize + w * db;
        if src_end > ram.len() || dst_end > ram.len() || (self.dst_stride as usize) < w * db {
            return Err(Fault::OutOfRange);
        }
        for y in 0..h {
            let s = first + y * stride;
            let d = self.dst as usize + y * self.dst_stride as usize;
            for x in 0..w {
                let p = self.src_format.argb(&ram[s + x * sb..s + (x + 1) * sb]);
                let v = self.dst_format.pack(p);
                let at = d + x * db;
                ram[at..at + db].copy_from_slice(&v.to_be_bytes()[4 - db..]);
            }
        }
        Ok(Some((self.dst, dst_end as u32)))
    }
}

/// Where the 2D commands draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    pub offset: u32,
    pub stride: u32,
    pub format: PixelFormat,
    pub width: u32,
    pub height: u32,
}

/// The video overlay `OVERLAY` sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overlay {
    /// 0 `YUY2`, 1 `UYVY`, 2 `YV12`.
    pub format: u32,
    pub offset: u32,
    pub stride: u32,
    pub source: (u32, u32),
    pub chroma: (u32, u32),
    pub chroma_stride: u32,
    /// The window: x, y, width, height.
    pub window: (u32, u32, u32, u32),
    /// The picture's colour the video shows through, when keyed.
    pub key: Option<u32>,
}

/// The ring's registers and what its commands set. Not part of a save
/// state: a driver sets the ring up again after a state is loaded.
#[derive(Clone, Debug, Default)]
pub struct Ring {
    pub base: u32,
    pub size: u32,
    pub head: u32,
    pub tail: u32,
    pub status: u32,
    pub done: u32,
    pub surface: Option<Surface>,
    pub overlay: Option<Overlay>,
}

/// BT.601 video-range YUV as `00RRGGBB`.
pub fn yuv_xrgb(y: u8, u: u8, v: u8) -> u32 {
    let c = 298 * (i32::from(y) - 16) + 128;
    let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
    let k = |x: i32| (x >> 8).clamp(0, 255) as u32;
    k(c + 409 * e) << 16 | k(c - 100 * d - 208 * e) << 8 | k(c + 516 * d)
}

fn be(ram: &[u8], a: usize) -> Option<u32> {
    ram.get(a..a + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

impl AnubusGfx {
    /// A ring register read (`None`: not one of them).
    pub(super) fn ring_read(&self, off: u32) -> Option<u32> {
        let r = &self.ring;
        Some(match off {
            reg::RING_BASE => r.base,
            reg::RING_SIZE => r.size,
            reg::RING_HEAD => r.head,
            reg::RING_TAIL => r.tail,
            reg::RING_STATUS => r.status,
            reg::RING_DONE => r.done,
            _ => return None,
        })
    }

    /// A ring register write; the doorbell runs the commands. False: not
    /// one of them.
    pub(super) fn ring_write(&mut self, off: u32, v: u32, ram: &mut [u8]) -> bool {
        match off {
            reg::RING_BASE => self.ring.base = v & !3,
            reg::RING_SIZE => self.ring.size = v,
            reg::RING_HEAD => {
                let size = self.ring.size.max(1);
                self.ring.head = (v & !3) % size;
                self.ring.tail = self.ring.head;
                self.ring.status = 0;
            }
            reg::RING_TAIL => {
                self.ring.tail = v & !3;
                self.run_ring(ram);
            }
            _ => return false,
        }
        true
    }

    /// The commands from the head to the tail.
    fn run_ring(&mut self, ram: &mut [u8]) {
        let Ring {
            base, size, tail, ..
        } = self.ring;
        let fail =
            |r: &mut Ring, op: u32, f: Fault| r.status = 1 | (op & 0xFF) << 8 | (f as u32) << 16;
        if !size.is_power_of_two()
            || !(64..=1 << 20).contains(&size)
            || base as usize + size as usize > ram.len()
            || tail >= size
        {
            fail(&mut self.ring, 0, Fault::NoRing);
            return;
        }
        if self.ring.status & 1 != 0 {
            return;
        }
        let word = |ram: &[u8], at: u32| be(ram, (base + at % size) as usize).unwrap_or(0);
        while self.ring.head != tail {
            let head = self.ring.head;
            let header = word(ram, head);
            let (code, n) = (header >> 24, header & 0xFFFF);
            let room = (tail + size - head) % size / 4;
            if n == 0 || n > room {
                fail(&mut self.ring, code, Fault::BadLength);
                return;
            }
            let args: Vec<u32> = (1..n).map(|k| word(ram, head + 4 * k)).collect();
            if let Err(f) = self.ring_command(code as u8, &args, ram) {
                fail(&mut self.ring, code, f);
                return;
            }
            self.ring.head = (head + 4 * n) % size;
            self.ring.done = self.ring.done.wrapping_add(1);
        }
    }

    /// The surface the 2D commands draw on.
    pub fn surface(&self) -> Surface {
        self.ring.surface.unwrap_or(Surface {
            offset: 0,
            stride: self.cur.stride(),
            format: self.cur.format,
            width: self.cur.width,
            height: self.cur.height,
        })
    }

    /// One command; its arguments may be more than it takes (the rest is
    /// ignored), not fewer.
    pub fn ring_command(&mut self, code: u8, a: &[u32], ram: &mut [u8]) -> Result<(), Fault> {
        let need = match code {
            op::NOP => 0,
            op::SURFACE | op::FILL => 5,
            op::PATTERN | op::TEMPLATE => 9,
            op::COPY | op::HOST_BLIT => 6,
            op::CURSOR => 5,
            op::OVERLAY => 14,
            op::TEX_IMAGE_2D | op::TEX_SUB_IMAGE_2D => 11,
            _ => return Err(Fault::UnknownOp),
        };
        if a.len() < need {
            return Err(Fault::BadLength);
        }
        match code {
            op::NOP => Ok(()),
            op::SURFACE => {
                if a[..5].iter().all(|&v| v == 0) {
                    self.ring.surface = None;
                    return Ok(());
                }
                let format = PixelFormat::from_code(a[2]).ok_or(Fault::BadArgument)?;
                let s = Surface {
                    offset: a[0],
                    stride: a[1],
                    format,
                    width: a[3],
                    height: a[4],
                };
                let end = u64::from(s.offset) + u64::from(s.stride) * u64::from(s.height);
                if end > self.vram.len() as u64 || s.stride < s.width * format.bytes() {
                    return Err(Fault::OutOfRange);
                }
                self.ring.surface = Some(s);
                Ok(())
            }
            op::FILL => {
                let pixel = a[4];
                self.draw_rect((a[0], a[1], a[2], a[3]), |_, _| Some(pixel));
                Ok(())
            }
            op::PATTERN => {
                let (fg, bg, rows, leave) = (a[4], a[5], [a[6], a[7]], a[8] & 1 != 0);
                self.draw_rect((a[0], a[1], a[2], a[3]), |x, y| {
                    let row = rows[(y as usize % 8) / 4] >> (24 - 8 * (y % 4)) & 0xFF;
                    if row >> (7 - x % 8) & 1 != 0 {
                        Some(fg)
                    } else {
                        (!leave).then_some(bg)
                    }
                });
                Ok(())
            }
            op::COPY => {
                self.copy_rect((a[0], a[1]), (a[2], a[3]), (a[4], a[5]));
                Ok(())
            }
            op::HOST_BLIT => {
                let (addr, stride) = (a[0] as usize, a[1] as usize);
                let bytes = self.surface().format.bytes() as usize;
                let (w, h) = (a[4] as usize, a[5] as usize);
                if w * h > 0 && addr + (h - 1) * stride + w * bytes > ram.len() {
                    return Err(Fault::OutOfRange);
                }
                let (dx, dy) = (a[2], a[3]);
                self.draw_rect((dx, dy, a[4], a[5]), |x, y| {
                    let at = addr + (y - dy) as usize * stride + (x - dx) as usize * bytes;
                    Some(
                        ram[at..at + bytes]
                            .iter()
                            .fold(0, |v, &b| v << 8 | u32::from(b)),
                    )
                });
                Ok(())
            }
            op::TEMPLATE => {
                let (addr, stride) = (a[0] as usize, a[1] as usize);
                let (dx, dy, w, h) = (a[2], a[3], a[4] as usize, a[5] as usize);
                if w * h > 0 && addr + (h - 1) * stride + w.div_ceil(8) > ram.len() {
                    return Err(Fault::OutOfRange);
                }
                let (fg, bg, leave) = (a[6], a[7], a[8] & 1 != 0);
                self.draw_rect((dx, dy, a[4], a[5]), |x, y| {
                    let (cx, cy) = ((x - dx) as usize, (y - dy) as usize);
                    let byte = ram[addr + cy * stride + cx / 8];
                    if byte >> (7 - cx % 8) & 1 != 0 {
                        Some(fg)
                    } else {
                        (!leave).then_some(bg)
                    }
                });
                Ok(())
            }
            op::CURSOR => {
                let flags = a[0];
                if flags & 2 != 0 {
                    let side = super::CURSOR_SIDE as usize;
                    let len = side * side * 4;
                    let src = a[4] as usize;
                    let image = ram.get(src..src + len).ok_or(Fault::OutOfRange)?;
                    if self.cursor_offset == 0
                        || self.cursor_offset as usize + len > self.vram.len()
                    {
                        self.cursor_offset = (self.vram.len() - len) as u32;
                    }
                    let at = self.cursor_offset as usize;
                    self.vram[at..at + len].copy_from_slice(image);
                }
                self.cursor_on = flags & 1 != 0;
                self.cursor_pos = (a[1] as i32, a[2] as i32);
                self.cursor_hot = (a[3] & 0xFF, a[3] >> 8 & 0xFF);
                self.changed.all();
                Ok(())
            }
            op::OVERLAY => {
                self.changed.all();
                if a[0] & 1 == 0 {
                    self.ring.overlay = None;
                    return Ok(());
                }
                if a[1] > 2 {
                    return Err(Fault::BadArgument);
                }
                self.ring.overlay = Some(Overlay {
                    format: a[1],
                    offset: a[2],
                    stride: a[3],
                    source: (a[4], a[5]),
                    chroma: (a[6], a[7]),
                    chroma_stride: a[8],
                    window: (a[9], a[10], a[11], a[12]),
                    key: (a[0] & 2 != 0).then_some(a[13] & 0xFF_FFFF),
                });
                Ok(())
            }
            _ => {
                let t = TexUpload {
                    src: a[0],
                    src_format: TexSource::from_code(a[1]).ok_or(Fault::BadArgument)?,
                    width: a[2],
                    height: a[3],
                    row_length: a[4],
                    alignment: a[5],
                    skip_pixels: a[6],
                    skip_rows: a[7],
                    dst: a[8],
                    dst_stride: a[9],
                    dst_format: TexTarget::from_code(a[10]).ok_or(Fault::BadArgument)?,
                };
                if let Some(span) = t.run(ram)? {
                    self.wrote.push(span);
                }
                Ok(())
            }
        }
    }

    /// The rectangle (x, y, w, h) of the surface, cut to it: each pixel
    /// `pixel(x, y)` gives, or left alone where it gives `None`.
    fn draw_rect(
        &mut self,
        (x, y, w, h): (u32, u32, u32, u32),
        mut pixel: impl FnMut(u32, u32) -> Option<u32>,
    ) {
        let s = self.surface();
        let (x1, y1) = (
            x.saturating_add(w).min(s.width),
            y.saturating_add(h).min(s.height),
        );
        if x >= x1 || y >= y1 {
            return;
        }
        let bytes = s.format.bytes() as usize;
        for yy in y..y1 {
            let row = s.offset as usize + yy as usize * s.stride as usize;
            for xx in x..x1 {
                if let Some(v) = pixel(xx, yy) {
                    let at = row + xx as usize * bytes;
                    self.vram[at..at + bytes].copy_from_slice(&v.to_be_bytes()[4 - bytes..]);
                }
            }
        }
        let first = s.offset + y * s.stride + x * bytes as u32;
        let last = s.offset + (y1 - 1) * s.stride + x1 * bytes as u32;
        self.changed.span(first, last);
    }

    /// A copy within the surface, cut to it at both ends; an overlap reads
    /// the source as it was.
    fn copy_rect(&mut self, (sx, sy): (u32, u32), (dx, dy): (u32, u32), (w, h): (u32, u32)) {
        let s = self.surface();
        let w = w
            .min(s.width.saturating_sub(sx))
            .min(s.width.saturating_sub(dx));
        let h = h
            .min(s.height.saturating_sub(sy))
            .min(s.height.saturating_sub(dy));
        if w == 0 || h == 0 {
            return;
        }
        let bytes = s.format.bytes() as usize;
        let at = |x: u32, y: u32| {
            s.offset as usize + y as usize * s.stride as usize + x as usize * bytes
        };
        let len = w as usize * bytes;
        // Rows in the order that leaves the source's unread rows alone.
        let rows: Box<dyn Iterator<Item = u32>> = if dy > sy {
            Box::new((0..h).rev())
        } else {
            Box::new(0..h)
        };
        for r in rows {
            let from = at(sx, sy + r);
            self.vram.copy_within(from..from + len, at(dx, dy + r));
        }
        let first = at(dx, dy) as u32;
        self.changed.span(first, (at(dx, dy + h - 1) + len) as u32);
    }

    /// The overlay over the converted picture (`out`, the mode's size),
    /// where its key lets it show.
    pub(super) fn draw_ring_overlay(&self, out: &mut [u32]) {
        let Some(o) = self.ring.overlay else {
            return;
        };
        let (w, h) = (self.cur.width, self.cur.height);
        let (x0, y0, ww, wh) = o.window;
        if ww == 0 || wh == 0 || o.source.0 == 0 || o.source.1 == 0 {
            return;
        }
        let byte = |at: usize| self.vram.get(at).copied().unwrap_or(0);
        for y in y0..(y0 + wh).min(h) {
            let sy = (u64::from(y - y0) * u64::from(o.source.1) / u64::from(wh)) as usize;
            for x in x0..(x0 + ww).min(w) {
                let p = &mut out[(y * w + x) as usize];
                if o.key.is_some_and(|k| *p != k) {
                    continue;
                }
                let sx = (u64::from(x - x0) * u64::from(o.source.0) / u64::from(ww)) as usize;
                let row = o.offset as usize + sy * o.stride as usize;
                *p = match o.format {
                    2 => {
                        let c = (sy / 2) * o.chroma_stride as usize + sx / 2;
                        yuv_xrgb(
                            byte(row + sx),
                            byte(o.chroma.0 as usize + c),
                            byte(o.chroma.1 as usize + c),
                        )
                    }
                    f => {
                        let at = row + 4 * (sx / 2);
                        let b = [0, 1, 2, 3].map(|k| byte(at + k));
                        let (ys, u, v) = if f == 0 {
                            ([b[0], b[2]], b[1], b[3])
                        } else {
                            ([b[1], b[3]], b[0], b[2])
                        };
                        yuv_xrgb(ys[sx & 1], u, v)
                    }
                };
            }
        }
    }
}

#[cfg(test)]
mod tests;
