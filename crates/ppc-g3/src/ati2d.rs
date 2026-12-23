//! The Mach64 drawing engine of the Rage II+, as the Mac OS's ATI
//! accelerator uses it (it does once the extensions are loaded): solid
//! fills, screen-to-screen copies, tiled copies of an off-screen pattern,
//! an 8x8 monochrome pattern, and pixels or bits sent by the host.
//!
//! Registers (block 0 offsets, 32-bit little-endian, as memory-mapped):
//! `DST_OFF_PITCH` `0x100` (bits 19-0 offset in 8-byte units, bits 31-22
//! pitch in 8-pixel units), `DST_Y_X` `0x10C` (x << 16 | y; also `DST_X`
//! `0x104` and `DST_Y` `0x108`), `DST_HEIGHT_WIDTH` `0x118` (width << 16 |
//! height; writing it draws; also `DST_WIDTH` `0x110`, whose write draws
//! too, with the height that is there, and `DST_HEIGHT` `0x114`),
//! `DST_CNTL` `0x130` (bit 0 = left to right, bit 1 = top to bottom),
//! `SRC_OFF_PITCH` `0x180`, `SRC_Y_X` `0x18C` (`SRC_X` `0x184`, `SRC_Y`
//! `0x188`), `SRC_HEIGHT1_WIDTH1` `0x198`, `SRC_Y_X_START` `0x1A4` and
//! `SRC_HEIGHT2_WIDTH2` `0x1B0` (where and how large a tiled source
//! repeats), `SRC_CNTL` `0x1B4` (bit 0 = tiled source, bit 13 = the draw
//! only loads the block-write colour register), `HOST_DATA0`-`F`
//! `0x200`-`0x23C`, `HOST_CNTL` `0x240` (bit 0 = rows of monochrome host
//! data start on a byte), `PAT_REG0`/`1` `0x280`/`0x284` (the 8x8
//! monochrome pattern, a byte a row), `SC_LEFT_RIGHT` `0x2A8` (right << 16
//! | left; `SC_LEFT` `0x2A0`, `SC_RIGHT` `0x2A4`), `SC_TOP_BOTTOM` `0x2B4`
//! (bottom << 16 | top; `SC_TOP` `0x2AC`, `SC_BOTTOM` `0x2B0`),
//! `DP_BKGD_CLR` `0x2C0`, `DP_FRGD_CLR` `0x2C4`, `DP_WRITE_MASK` `0x2C8`,
//! `DP_PIX_WIDTH` `0x2D0` (bits 3-0 destination: 2 = 8, 3 = 15, 4 = 16,
//! 6 = 32 bits), `DP_MIX` `0x2D4` (foreground mix in bits 20-16,
//! background mix in 4-0), `DP_SRC` `0x2D8` (foreground source in bits
//! 10-8 and background source in 2-0: 0 background colour, 1 foreground
//! colour, 2 host, 3 blit; monochrome source in 17-16: 0 always 1, 1 the
//! pattern, 2 host), `GUI_TRAJ_CNTL` `0x330` (`DST_CNTL` in the low half,
//! the low bits of `SRC_CNTL` from bit 16: the Mac OS driver sets the
//! directions only through this one), `FIFO_STAT` `0x310` and `GUI_STAT`
//! `0x338` (always idle: a draw is finished when the write that starts it
//! returns; `GUI_STAT` bits 23-16 report the free FIFO entries).
//!
//! The monochrome source chooses, pixel by pixel, between the foreground
//! path (source and mix) where it is 1 and the background path where it
//! is 0. Pixels of 16 and 32 bits are big-endian in video RAM here, the
//! way the Mac stores them through the chip's big-endian aperture; the
//! colour registers hold pixel values. A copy behaves as if through a
//! temporary buffer, so overlapping source and destination are safe.
//! Host data arrives after the draw is set up, in video RAM order.
//!
//! Not drawn (the write is accepted and nothing happens): colour
//! patterns, monochrome expansion from video RAM, lines, 24-bit packed
//! pixels, colour compares, the averaging mixes.

/// Register offsets (block 0).
pub mod reg {
    pub const DST_OFF_PITCH: usize = 0x100;
    pub const DST_X: usize = 0x104;
    pub const DST_Y: usize = 0x108;
    pub const DST_Y_X: usize = 0x10C;
    pub const DST_WIDTH: usize = 0x110;
    pub const DST_HEIGHT: usize = 0x114;
    pub const DST_HEIGHT_WIDTH: usize = 0x118;
    pub const DST_CNTL: usize = 0x130;
    pub const SRC_OFF_PITCH: usize = 0x180;
    pub const SRC_X: usize = 0x184;
    pub const SRC_Y: usize = 0x188;
    pub const SRC_Y_X: usize = 0x18C;
    pub const SRC_HEIGHT1_WIDTH1: usize = 0x198;
    pub const SRC_Y_X_START: usize = 0x1A4;
    pub const SRC_HEIGHT2_WIDTH2: usize = 0x1B0;
    pub const SRC_CNTL: usize = 0x1B4;
    pub const HOST_DATA0: usize = 0x200;
    pub const HOST_CNTL: usize = 0x240;
    pub const PAT_REG0: usize = 0x280;
    pub const PAT_REG1: usize = 0x284;
    pub const PAT_CNTL: usize = 0x288;
    pub const GUI_TRAJ_CNTL: usize = 0x330;
    pub const SC_LEFT: usize = 0x2A0;
    pub const SC_RIGHT: usize = 0x2A4;
    pub const SC_LEFT_RIGHT: usize = 0x2A8;
    pub const SC_TOP: usize = 0x2AC;
    pub const SC_BOTTOM: usize = 0x2B0;
    pub const SC_TOP_BOTTOM: usize = 0x2B4;
    pub const DP_BKGD_CLR: usize = 0x2C0;
    pub const DP_FRGD_CLR: usize = 0x2C4;
    pub const DP_WRITE_MASK: usize = 0x2C8;
    pub const DP_PIX_WIDTH: usize = 0x2D0;
    pub const DP_MIX: usize = 0x2D4;
    pub const DP_SRC: usize = 0x2D8;
    pub const FIFO_STAT: usize = 0x310;
    pub const GUI_STAT: usize = 0x338;
}

/// Foreground sources (`DP_SRC` bits 10-8).
pub const SRC_BKGD_CLR: u32 = 0;
pub const SRC_FRGD_CLR: u32 = 1;
pub const SRC_HOST: u32 = 2;
pub const SRC_BLIT: u32 = 3;
/// Mixes (`DP_MIX`): what is written from the destination D and source S.
pub const MIX_NOT_D: u32 = 0;
pub const MIX_ZERO: u32 = 1;
pub const MIX_ONE: u32 = 2;
pub const MIX_D: u32 = 3;
pub const MIX_NOT_S: u32 = 4;
pub const MIX_XOR: u32 = 5;
pub const MIX_XNOR: u32 = 6;
pub const MIX_S: u32 = 7;
pub const MIX_NAND: u32 = 8;
pub const MIX_NOT_D_OR_S: u32 = 9;
pub const MIX_D_OR_NOT_S: u32 = 0xA;
pub const MIX_OR: u32 = 0xB;
pub const MIX_AND: u32 = 0xC;
pub const MIX_NOT_D_AND_S: u32 = 0xD;
pub const MIX_D_AND_NOT_S: u32 = 0xE;
pub const MIX_NOR: u32 = 0xF;

fn mix(code: u32, d: u32, s: u32) -> u32 {
    match code & 0x1F {
        MIX_NOT_D => !d,
        MIX_ZERO => 0,
        MIX_ONE => !0,
        MIX_D => d,
        MIX_NOT_S => !s,
        MIX_XOR => d ^ s,
        MIX_XNOR => !(d ^ s),
        MIX_S => s,
        MIX_NAND => !(d & s),
        MIX_NOT_D_OR_S => !d | s,
        MIX_D_OR_NOT_S => d | !s,
        MIX_OR => d | s,
        MIX_AND => d & s,
        MIX_NOT_D_AND_S => !d & s,
        MIX_D_AND_NOT_S => d & !s,
        MIX_NOR => !(d | s),
        // The averaging mixes are not modelled: the source is written.
        _ => s,
    }
}

/// The engine state a draw needs, read from the register file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Draw {
    /// Destination and source: byte offset of the surface in video RAM
    /// and its pitch in pixels.
    pub dst_off: usize,
    pub dst_pitch: usize,
    pub src_off: usize,
    pub src_pitch: usize,
    pub dst_x: i32,
    pub dst_y: i32,
    pub src_x: i32,
    pub src_y: i32,
    pub width: i32,
    pub height: i32,
    /// `DST_CNTL` bit 0 and bit 1.
    pub left_to_right: bool,
    pub top_to_bottom: bool,
    /// Scissors, inclusive.
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
    pub frgd: u32,
    pub bkgd: u32,
    pub write_mask: u32,
    /// Bytes per pixel (1, 2 or 4), or 0 for a width this model does not
    /// draw.
    pub bytes: usize,
    /// The foreground mix and source (`DP_MIX` bits 20-16, `DP_SRC` bits
    /// 10-8): what is drawn where the monochrome source is 1.
    pub mix: u32,
    pub source: u32,
    /// The background mix and source (`DP_MIX` bits 4-0, `DP_SRC` bits
    /// 2-0): what is drawn where the monochrome source is 0.
    pub bkgd_mix: u32,
    pub bkgd_source: u32,
    /// The monochrome source (`DP_SRC` bits 17-16): 0 = always 1, 1 = the
    /// 8x8 pattern.
    pub mono: u32,
    /// The 8x8 monochrome pattern, a byte a row (`PAT_REG0`, `PAT_REG1`),
    /// the leftmost pixel in bit 7.
    pub pattern: [u8; 8],
    /// A tiled source (`SRC_CNTL` bit 0): the first `width1` x `height1`
    /// pixels come from the source position, after that the source wraps
    /// to the start position and repeats every `width2` x `height2`.
    pub tiled: bool,
    /// `HOST_CNTL` bit 0: every row of monochrome host data starts on a
    /// byte boundary.
    pub byte_align: bool,
    pub src_start_x: i32,
    pub src_start_y: i32,
    pub width1: i32,
    pub height1: i32,
    pub width2: i32,
    pub height2: i32,
}

impl Draw {
    /// Read the state from the block-0 registers (`r` reads a 32-bit one).
    pub fn from_regs(r: impl Fn(usize) -> u32) -> Draw {
        let off_pitch = |v: u32| {
            (
                (v & 0xF_FFFF) as usize * 8,
                ((v >> 22) & 0x3FF) as usize * 8,
            )
        };
        let (dst_off, dst_pitch) = off_pitch(r(reg::DST_OFF_PITCH));
        let (src_off, src_pitch) = off_pitch(r(reg::SRC_OFF_PITCH));
        let s16 = |v: u32| i32::from(v as u16 as i16);
        let hw = r(reg::DST_HEIGHT_WIDTH);
        let cntl = r(reg::DST_CNTL);
        let (p0, p1) = (r(reg::PAT_REG0), r(reg::PAT_REG1));
        let mut pattern = [0u8; 8];
        pattern[..4].copy_from_slice(&p0.to_le_bytes());
        pattern[4..].copy_from_slice(&p1.to_le_bytes());
        Draw {
            dst_off,
            dst_pitch,
            src_off,
            src_pitch,
            dst_x: s16(r(reg::DST_Y_X) >> 16),
            dst_y: s16(r(reg::DST_Y_X)),
            src_x: s16(r(reg::SRC_Y_X) >> 16),
            src_y: s16(r(reg::SRC_Y_X)),
            width: (hw >> 16) as i32 & 0x1FFF,
            height: hw as i32 & 0x7FFF,
            left_to_right: cntl & 1 != 0,
            top_to_bottom: cntl & 2 != 0,
            left: s16(r(reg::SC_LEFT_RIGHT)),
            right: s16(r(reg::SC_LEFT_RIGHT) >> 16),
            top: s16(r(reg::SC_TOP_BOTTOM)),
            bottom: s16(r(reg::SC_TOP_BOTTOM) >> 16),
            frgd: r(reg::DP_FRGD_CLR),
            bkgd: r(reg::DP_BKGD_CLR),
            write_mask: r(reg::DP_WRITE_MASK),
            bytes: match r(reg::DP_PIX_WIDTH) & 0xF {
                2 => 1,
                3 | 4 => 2,
                6 => 4,
                _ => 0,
            },
            mix: (r(reg::DP_MIX) >> 16) & 0x1F,
            source: (r(reg::DP_SRC) >> 8) & 7,
            bkgd_mix: r(reg::DP_MIX) & 0x1F,
            bkgd_source: r(reg::DP_SRC) & 7,
            mono: (r(reg::DP_SRC) >> 16) & 3,
            pattern,
            tiled: r(reg::SRC_CNTL) & 1 != 0,
            byte_align: r(reg::HOST_CNTL) & 1 != 0,
            src_start_x: s16(r(reg::SRC_Y_X_START) >> 16),
            src_start_y: s16(r(reg::SRC_Y_X_START)),
            width1: (r(reg::SRC_HEIGHT1_WIDTH1) >> 16) as i32 & 0x1FFF,
            height1: r(reg::SRC_HEIGHT1_WIDTH1) as i32 & 0x7FFF,
            width2: (r(reg::SRC_HEIGHT2_WIDTH2) >> 16) as i32 & 0x1FFF,
            height2: r(reg::SRC_HEIGHT2_WIDTH2) as i32 & 0x7FFF,
        }
    }

    /// The rectangle the draw covers as (x, y) of its top-left corner: the
    /// start position is the corner the directions leave from.
    fn corner(&self) -> (i32, i32) {
        (
            if self.left_to_right {
                self.dst_x
            } else {
                self.dst_x - (self.width - 1)
            },
            if self.top_to_bottom {
                self.dst_y
            } else {
                self.dst_y - (self.height - 1)
            },
        )
    }

    /// True for a draw whose pixels come from the host (`HOST_DATA`):
    /// colour pixels, or one bit a pixel that chooses between the
    /// foreground and the background path (text).
    pub fn from_host(&self) -> bool {
        self.mono_host() || (self.mono == 0 && self.source == SRC_HOST)
    }

    /// True when the host sends one bit a pixel (`DP_SRC` monochrome
    /// source 2), most significant bit first.
    pub fn mono_host(&self) -> bool {
        self.mono == 2
            && matches!(self.source, SRC_BKGD_CLR | SRC_FRGD_CLR)
            && matches!(self.bkgd_source, SRC_BKGD_CLR | SRC_FRGD_CLR)
    }

    /// Write pixel number `k` of a monochrome host draw: a 1 takes the
    /// foreground colour source and mix, a 0 the background ones.
    pub fn put_host_bit(&self, vram: &mut [u8], k: usize, one: bool) -> bool {
        let (source, code) = if one {
            (self.source, self.mix)
        } else {
            (self.bkgd_source, self.bkgd_mix)
        };
        let colour = if source == SRC_BKGD_CLR {
            self.bkgd
        } else {
            self.frgd
        };
        let n = self.bytes;
        let one_path = Draw { mix: code, ..*self };
        n != 0 && one_path.put_host_pixel(vram, k, &colour.to_be_bytes()[4 - n..])
    }

    /// Pixels a host draw takes in all.
    pub fn host_pixels(&self) -> usize {
        (self.width.max(0) as usize) * (self.height.max(0) as usize)
    }

    /// Write pixel number `k` of a host draw (row by row along the draw's
    /// directions), given as its bytes in video RAM order. Pixels outside
    /// the scissors or the surface are taken and dropped. Returns true
    /// when the pixel was written.
    pub fn put_host_pixel(&self, vram: &mut [u8], k: usize, pixel: &[u8]) -> bool {
        let n = self.bytes;
        if n == 0 || pixel.len() != n || self.width <= 0 || self.dst_pitch == 0 {
            return false;
        }
        let (i, j) = (
            (k % self.width as usize) as i32,
            (k / self.width as usize) as i32,
        );
        let x = if self.left_to_right {
            self.dst_x + i
        } else {
            self.dst_x - i
        };
        let y = if self.top_to_bottom {
            self.dst_y + j
        } else {
            self.dst_y - j
        };
        if x < self.left.max(0)
            || x > self.right
            || y < self.top.max(0)
            || y > self.bottom
            || x as usize >= self.dst_pitch
        {
            return false;
        }
        let o = self.dst_off + (y as usize * self.dst_pitch + x as usize) * n;
        let Some(dst) = vram.get_mut(o..o + n) else {
            return false;
        };
        let be = |b: &[u8]| b.iter().fold(0u32, |a, v| a << 8 | u32::from(*v));
        let (d, s) = (be(dst), be(pixel));
        let v = (mix(self.mix, d, s) & self.write_mask) | (d & !self.write_mask);
        dst.copy_from_slice(&v.to_be_bytes()[4 - n..]);
        true
    }

    /// Where the source pixel for the `i`-th pixel along a direction comes
    /// from: `first` pixels from `pos`, then (tiled) `repeat` pixels from
    /// `start` over and over.
    fn source_coordinate(&self, i: i32, pos: i32, start: i32, first: i32, repeat: i32) -> i32 {
        if !self.tiled || i < first {
            pos + i
        } else if repeat > 0 {
            start + (i - first) % repeat
        } else {
            start
        }
    }

    /// Draw into `vram` (pixels of 16 and 32 bits are stored big-endian
    /// there, the way the Mac writes them through the chip's big-endian
    /// aperture). Returns the number of pixels written (0 for an operation
    /// that is not modelled or lies outside the scissors).
    pub fn run(&self, vram: &mut [u8]) -> usize {
        let n = self.bytes;
        if n == 0 || self.width <= 0 || self.height <= 0 || self.dst_pitch == 0 {
            return 0;
        }
        // Which sources the two paths need.
        let paths: &[u32] = if self.mono == 0 {
            &[self.source]
        } else {
            &[self.source, self.bkgd_source]
        };
        if self.mono > 1
            || paths
                .iter()
                .any(|s| !matches!(*s, SRC_BKGD_CLR | SRC_FRGD_CLR | SRC_BLIT))
        {
            return 0;
        }
        let blit = paths.contains(&SRC_BLIT);
        let (dx0, dy0) = self.corner();
        // The part inside the scissors (inclusive) and on the surface.
        let x_lo = dx0.max(self.left).max(0);
        let x_hi = (dx0 + self.width - 1).min(self.right);
        let y_lo = dy0.max(self.top).max(0);
        let y_hi = (dy0 + self.height - 1).min(self.bottom);
        if x_lo > x_hi || y_lo > y_hi || x_hi as usize >= self.dst_pitch {
            return 0;
        }
        let (w, h) = ((x_hi - x_lo + 1) as usize, (y_hi - y_lo + 1) as usize);
        let at =
            |off: usize, pitch: usize, x: i32, y: i32| off + (y as usize * pitch + x as usize) * n;
        let dst_last = at(self.dst_off, self.dst_pitch, x_hi, y_hi) + n;
        if dst_last > vram.len() {
            return 0;
        }
        let get = |v: &[u8], o: usize| -> u32 {
            v[o..o + n].iter().fold(0, |a, b| a << 8 | u32::from(*b))
        };
        // The source pixels, taken before anything is written (overlap in
        // any direction is then safe). The distance of a pixel from the
        // start corner along each direction picks its source pixel.
        let along = |x: i32, y: i32| {
            (
                if self.left_to_right {
                    x - self.dst_x
                } else {
                    self.dst_x - x
                },
                if self.top_to_bottom {
                    y - self.dst_y
                } else {
                    self.dst_y - y
                },
            )
        };
        let mut copied: Vec<u8> = Vec::new();
        if blit {
            if self.src_pitch == 0 {
                return 0;
            }
            copied.reserve(w * h * n);
            for row in 0..h {
                for col in 0..w {
                    let (i, j) = along(x_lo + col as i32, y_lo + row as i32);
                    // A plain copy walks the source the way it walks the
                    // destination; a tiled source is always read left
                    // to right and top to bottom.
                    let (i, j) = if self.tiled {
                        (i, j)
                    } else {
                        (
                            if self.left_to_right { i } else { -i },
                            if self.top_to_bottom { j } else { -j },
                        )
                    };
                    let sx = self.source_coordinate(
                        i,
                        self.src_x,
                        self.src_start_x,
                        self.width1,
                        self.width2,
                    );
                    let sy = self.source_coordinate(
                        j,
                        self.src_y,
                        self.src_start_y,
                        self.height1,
                        self.height2,
                    );
                    if sx < 0 || sy < 0 || sx as usize >= self.src_pitch {
                        return 0;
                    }
                    let o = at(self.src_off, self.src_pitch, sx, sy);
                    match vram.get(o..o + n) {
                        Some(p) => copied.extend_from_slice(p),
                        None => return 0,
                    }
                }
            }
        }
        let keep = !self.write_mask;
        for row in 0..h {
            let y = y_lo + row as i32;
            let o = at(self.dst_off, self.dst_pitch, x_lo, y);
            for col in 0..w {
                let x = x_lo + col as i32;
                let one = self.mono == 0 || self.pattern[(y & 7) as usize] & (0x80 >> (x & 7)) != 0;
                let (source, code) = if one {
                    (self.source, self.mix)
                } else {
                    (self.bkgd_source, self.bkgd_mix)
                };
                let p = o + col * n;
                let d = get(vram, p);
                let s = match source {
                    SRC_BLIT => get(&copied, (row * w + col) * n),
                    SRC_BKGD_CLR => self.bkgd,
                    _ => self.frgd,
                };
                let v = (mix(code, d, s) & self.write_mask) | (d & keep);
                vram[p..p + n].copy_from_slice(&v.to_be_bytes()[4 - n..]);
            }
        }
        w * h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Draw {
        Draw {
            dst_off: 64,
            dst_pitch: 32,
            src_off: 64,
            src_pitch: 32,
            dst_x: 0,
            dst_y: 0,
            src_x: 0,
            src_y: 0,
            width: 0,
            height: 0,
            left_to_right: true,
            top_to_bottom: true,
            left: 0,
            right: 31,
            top: 0,
            bottom: 15,
            frgd: 0,
            bkgd: 0,
            write_mask: !0,
            bytes: 1,
            mix: MIX_S,
            source: SRC_FRGD_CLR,
            bkgd_mix: MIX_S,
            bkgd_source: SRC_BKGD_CLR,
            mono: 0,
            pattern: [0; 8],
            tiled: false,
            byte_align: false,
            src_start_x: 0,
            src_start_y: 0,
            width1: 0,
            height1: 0,
            width2: 0,
            height2: 0,
        }
    }

    fn px(v: &[u8], x: usize, y: usize) -> u8 {
        v[64 + y * 32 + x]
    }

    #[test]
    fn a_solid_fill_respects_the_scissors_the_mask_and_the_mix() {
        let mut v = vec![0x0Fu8; 64 + 32 * 16];
        let mut d = Draw {
            dst_x: 4,
            dst_y: 2,
            width: 8,
            height: 3,
            frgd: 0xA5,
            ..base()
        };
        assert_eq!(d.run(&mut v), 24);
        assert_eq!(px(&v, 4, 2), 0xA5);
        assert_eq!(px(&v, 11, 4), 0xA5);
        assert_eq!(
            (px(&v, 3, 2), px(&v, 12, 2), px(&v, 4, 1), px(&v, 4, 5)),
            (0x0F, 0x0F, 0x0F, 0x0F)
        );
        assert!(
            v[..64].iter().all(|b| *b == 0x0F),
            "nothing before the surface"
        );
        // Scissors cut the rectangle; the count is what was drawn.
        d.left = 6;
        d.right = 9;
        d.top = 3;
        d.frgd = 0x11;
        assert_eq!(d.run(&mut v), 4 * 2);
        assert_eq!(
            (px(&v, 5, 3), px(&v, 6, 3), px(&v, 9, 4), px(&v, 10, 4)),
            (0xA5, 0x11, 0x11, 0xA5)
        );
        assert_eq!(px(&v, 6, 2), 0xA5, "above the top scissor");
        // The write mask keeps the other bits of the destination.
        let mut d = Draw {
            dst_x: 20,
            dst_y: 0,
            width: 1,
            height: 1,
            frgd: 0xFF,
            write_mask: 0xF0,
            ..base()
        };
        d.run(&mut v);
        assert_eq!(px(&v, 20, 0), 0xFF);
        d.frgd = 0x00;
        d.write_mask = 0x0F;
        d.run(&mut v);
        assert_eq!(px(&v, 20, 0), 0xF0);
        // Mixes: invert, xor, zero, one, and.
        for (m, want) in [
            (MIX_NOT_D, 0xF0),
            (MIX_XOR, 0x0F ^ 0x3C),
            (MIX_ZERO, 0x00),
            (MIX_ONE, 0xFF),
        ] {
            d = Draw {
                dst_x: 21,
                dst_y: 0,
                width: 1,
                height: 1,
                frgd: 0x3C,
                mix: m,
                ..base()
            };
            d.run(&mut v);
            assert_eq!(px(&v, 21, 0), want, "mix {m}");
            // Back to 0x0F for the next mix.
            v[64 + 21] = 0x0F;
        }
        // The background colour as the source.
        d = Draw {
            dst_x: 22,
            width: 1,
            height: 1,
            bkgd: 0x77,
            source: SRC_BKGD_CLR,
            ..base()
        };
        d.run(&mut v);
        assert_eq!(px(&v, 22, 0), 0x77);
    }

    #[test]
    fn copies_are_overlap_safe_in_every_direction() {
        let fresh = || -> Vec<u8> {
            let mut v = vec![0u8; 64 + 32 * 16];
            for y in 0..16 {
                for x in 0..32 {
                    v[64 + y * 32 + x] = (y * 16 + x) as u8;
                }
            }
            v
        };
        // The same move of an 8x6 block by (+3, +2), started from each of
        // the four corners: the result is always the plain copy.
        let reference = {
            let src = fresh();
            let mut v = fresh();
            for y in 0..6 {
                for x in 0..8 {
                    v[64 + (y + 4) * 32 + x + 7] = src[64 + (y + 2) * 32 + x + 4];
                }
            }
            v
        };
        for (ltr, ttb) in [(true, true), (false, true), (true, false), (false, false)] {
            let mut v = fresh();
            let d = Draw {
                src_x: if ltr { 4 } else { 11 },
                src_y: if ttb { 2 } else { 7 },
                dst_x: if ltr { 7 } else { 14 },
                dst_y: if ttb { 4 } else { 9 },
                width: 8,
                height: 6,
                left_to_right: ltr,
                top_to_bottom: ttb,
                source: SRC_BLIT,
                ..base()
            };
            assert_eq!(d.run(&mut v), 48);
            assert!(v == reference, "directions {ltr} {ttb}");
        }
        // A copy whose source would leave the surface is not drawn.
        let mut v = fresh();
        let d = Draw {
            src_x: 28,
            dst_x: 0,
            width: 8,
            height: 1,
            source: SRC_BLIT,
            ..base()
        };
        assert_eq!(d.run(&mut v), 0);
        assert!(v == fresh());
    }

    #[test]
    fn sixteen_and_thirty_two_bit_pixels_are_whole_pixels() {
        let mut v = vec![0u8; 64 + 32 * 16 * 4];
        let d = Draw {
            dst_x: 1,
            dst_y: 1,
            width: 2,
            height: 1,
            frgd: 0x1234_5678,
            bytes: 4,
            ..base()
        };
        assert_eq!(d.run(&mut v), 2);
        let o = 64 + (32 + 1) * 4;
        assert_eq!(
            v[o..o + 8],
            [0x12, 0x34, 0x56, 0x78, 0x12, 0x34, 0x56, 0x78],
            "big-endian in video RAM"
        );
        let mut v = vec![0u8; 64 + 32 * 16 * 2];
        let d = Draw {
            dst_x: 3,
            dst_y: 0,
            width: 1,
            height: 1,
            frgd: 0xBEEF,
            bytes: 2,
            ..base()
        };
        d.run(&mut v);
        assert_eq!(v[64 + 6..64 + 8], [0xBE, 0xEF]);
        // A draw past the end of video RAM, an unknown pixel width and an
        // unmodelled source do nothing.
        let far = Draw {
            dst_y: 15,
            dst_x: 0,
            width: 32,
            height: 4,
            bottom: 100,
            frgd: 1,
            bytes: 2,
            ..base()
        };
        assert_eq!(far.run(&mut v), 0);
        assert_eq!(
            Draw {
                width: 4,
                height: 4,
                bytes: 0,
                ..base()
            }
            .run(&mut v),
            0
        );
        assert_eq!(
            Draw {
                width: 4,
                height: 4,
                source: 2,
                ..base()
            }
            .run(&mut v),
            0
        );
    }

    /// The desktop pattern as the Mac OS driver draws it: a blit whose
    /// source is a small off-screen tile that repeats (`SRC_CNTL` pattern
    /// bits), starting part-way into the tile.
    #[test]
    fn a_tiled_source_repeats_from_its_start_position() {
        // The screen: 32 x 16 at 64. The tile: 4 x 4 at (8, 12) of the
        // same surface, pixel (x, y) = 0x10 * y + x + 1.
        let mut v = vec![0u8; 64 + 32 * 16];
        for y in 0..4 {
            for x in 0..4 {
                v[64 + (12 + y) * 32 + 8 + x] = (0x10 * y + x + 1) as u8;
            }
        }
        // Fill (1, 0) 11 x 7, phase (1, 2) into the tile: the first 3
        // columns and 2 rows come from there, then whole tiles.
        let d = Draw {
            dst_x: 1,
            dst_y: 0,
            width: 11,
            height: 7,
            src_x: 9,
            src_y: 14,
            width1: 3,
            height1: 2,
            src_start_x: 8,
            src_start_y: 12,
            width2: 4,
            height2: 4,
            tiled: true,
            source: SRC_BLIT,
            ..base()
        };
        assert_eq!(d.run(&mut v), 77);
        for y in 0..7 {
            for x in 0..11 {
                let (tx, ty) = ((x + 1) % 4, (y + 2) % 4);
                assert_eq!(px(&v, 1 + x, y), (0x10 * ty + tx + 1) as u8, "({x}, {y})");
            }
        }
        assert_eq!(px(&v, 0, 0), 0);
        assert_eq!(px(&v, 12, 0), 0);
    }

    /// Pixels from the host arrive in video RAM order, row after row,
    /// and are clipped and mixed like any other source.
    #[test]
    fn host_pixels_fill_the_rectangle_row_by_row() {
        let mut v = vec![0u8; 64 + 32 * 16 * 2];
        let d = Draw {
            dst_x: 3,
            dst_y: 2,
            width: 5,
            height: 2,
            left: 4,
            source: SRC_HOST,
            bytes: 2,
            ..base()
        };
        assert!(d.from_host());
        assert_eq!(d.host_pixels(), 10);
        // Nothing is drawn by the draw itself.
        assert_eq!(d.run(&mut v), 0);
        for k in 0..10usize {
            let wrote = d.put_host_pixel(&mut v, k, &[0xA0 + k as u8, k as u8]);
            assert_eq!(wrote, k % 5 != 0, "the first column is left of the scissor");
        }
        let at = |x: usize, y: usize| 64 + (y * 32 + x) * 2;
        assert_eq!(v[at(3, 2)..at(3, 2) + 2], [0, 0]);
        assert_eq!(v[at(4, 2)..at(4, 2) + 2], [0xA1, 1]);
        assert_eq!(v[at(7, 2)..at(7, 2) + 2], [0xA4, 4]);
        assert_eq!(v[at(4, 3)..at(4, 3) + 2], [0xA6, 6]);
        assert_eq!(v[at(7, 3)..at(7, 3) + 2], [0xA9, 9]);
        assert_eq!(v[at(8, 3)..at(8, 3) + 2], [0, 0]);
        // A pixel of the wrong size is refused.
        assert!(!d.put_host_pixel(&mut v, 1, &[1]));
        // One bit a pixel (text): 1 = the foreground colour, 0 = here the
        // destination left alone.
        let mut v = vec![0x33u8; 64 + 32 * 16];
        let d = Draw {
            dst_x: 2,
            dst_y: 5,
            width: 4,
            height: 1,
            mono: 2,
            frgd: 0xEE,
            bkgd_mix: MIX_D,
            ..base()
        };
        assert!(d.from_host() && d.mono_host());
        for (k, one) in [true, false, false, true].into_iter().enumerate() {
            assert!(d.put_host_bit(&mut v, k, one));
        }
        let row: Vec<u8> = (2..6).map(|x| px(&v, x, 5)).collect();
        assert_eq!(row, [0xEE, 0x33, 0x33, 0xEE]);
    }

    /// The 8x8 monochrome pattern chooses between the foreground and the
    /// background path, each with its own mix: the Mac OS inverts every
    /// other pixel with it (foreground mix "leave", background mix "not").
    #[test]
    fn a_monochrome_pattern_selects_the_foreground_or_background_mix() {
        let mut v = vec![0x0Fu8; 64 + 32 * 16];
        let d = Draw {
            dst_x: 2,
            dst_y: 1,
            width: 6,
            height: 3,
            mono: 1,
            pattern: [0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA],
            mix: MIX_D,
            bkgd_mix: MIX_NOT_D,
            ..base()
        };
        assert_eq!(d.run(&mut v), 18);
        for y in 1..4usize {
            for x in 2..8usize {
                // Row y of the pattern, leftmost pixel in bit 7.
                let one = [0x55u8, 0xAA][y & 1] & (0x80 >> (x & 7)) != 0;
                assert_eq!(px(&v, x, y), if one { 0x0F } else { 0xF0 }, "({x}, {y})");
            }
        }
        // Colours through the pattern: foreground where 1, background
        // where 0.
        let d = Draw {
            dst_x: 0,
            dst_y: 8,
            width: 8,
            height: 1,
            mono: 1,
            pattern: [0xC3; 8],
            frgd: 0x11,
            bkgd: 0x22,
            ..base()
        };
        d.run(&mut v);
        let row: Vec<u8> = (0..8).map(|x| px(&v, x, 8)).collect();
        assert_eq!(row, [0x11, 0x11, 0x22, 0x22, 0x22, 0x22, 0x11, 0x11]);
    }
}
