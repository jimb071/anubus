//! The Rage 128's 2D engine, as the Mac OS driver drives it: through type-3
//! packets of the Concurrent Command Engine (in indirect buffers or the PIO
//! FIFO), which carry a `DP_GUI_MASTER_CNTL` word (GMC) and the operation's
//! data.
//!
//! The GMC says which optional dwords follow it, in this order: the source
//! pitch/offset (bit 0), the destination pitch/offset (bit 1), the source
//! scissor's bottom-right (bit 2), the destination scissor's top-left and
//! bottom-right (bit 3), then the brush (bits 7-4: 13 a solid colour, one
//! dword; 15 none; 0 and 1 the 8x8 one-bit patterns, row 0 in the low byte
//! of the first pattern dword and bit 0 of each row the leftmost pixel;
//! any other brush type refuses the packet). Bits 11-8 are the
//! destination's pixel format (2: 8 bits, 3: 1-5-5-5, 4: 5-6-5, 5: 24,
//! 6: 32), bits 13-12 the source's (3 colour, 0 and 1 one bit a pixel, set
//! bits in the foreground colour, clear ones in the background or left),
//! bit 14 the bit order of one-bit data (0: most significant first), bits
//! 23-16 the raster operation (ROP3 of pattern, source and destination).
//! Bit 31 (`GMC_LD_BRUSH_Y_X`) adds one more dword after the brush, the
//! pattern's origin: the Mac OS driver sets it for the grey XOR outline of
//! a window being dragged (brush type 1, pattern `AA55AA55`, ROP `0x55`).
//!
//! Operations: PAINT (`0x91`: y1<<16|x1, y2<<16|x2, exclusive),
//! PAINT_MULTI (`0x9A`: pairs x<<16|y, w<<16|h), BITBLT (`0x92`:
//! xs<<16|ys, xd<<16|yd, w<<16|h: a window dragged by (260, 310) landed at
//! (310, 260) read the other way), BITBLT_MULTI (`0x9B`: triples in the
//! same order; not seen from the Mac OS driver) and HOSTDATA_BLT (`0x94`: the
//! source's foreground and background colours, y<<16|x, h<<16|w, a dword
//! count, then the pixels packed little-endian, the first pixel in the low
//! bits) and SCALE (`0x96`, QuickTime's movies through the ATI video
//! driver; see [`Canvas::scale`]). Video RAM holds pixels little-endian, as the chip reads them.
//! With `DP_DATATYPE` bit 29 (`HOST_BIG_ENDIAN_EN`), as the Mac OS driver
//! sets it, host pixels come big-endian, each swapped within its own size
//! (`FFFFFF00` is white at 32 bits, the halves of a dword two 16-bit
//! pixels, the first in the low half); one-bit data is not swapped.
//!
//! Every pixel drawn passes the destination colour compare ([`Compare`])
//! and changes only the bits of `DP_WRITE_MASK`: the Mac OS driver's
//! selection highlights at 16 and 32 bits are fills under a compare,
//! started by register writes rather than packets (`Rage128::register_fill`).

/// What the packet's GMC and its optional dwords say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub gmc: u32,
    /// Destination: byte offset in video RAM and pitch in pixels.
    pub dst_offset: u32,
    pub dst_pitch: u32,
    pub src_offset: u32,
    pub src_pitch: u32,
    /// Destination clip, inclusive-exclusive: x0, y0, x1, y1.
    pub clip: (i32, i32, i32, i32),
    pub brush_fg: u32,
    pub brush_bg: u32,
    pub pattern: [u8; 8],
    /// Brush type 1: pixels where the pattern is clear are left alone.
    pub leave_bg: bool,
    /// The pattern's origin (x, y), from `GMC_LD_BRUSH_Y_X`.
    pub brush_origin: (i32, i32),
    /// Dwords used by the GMC and its optional fields.
    pub used: usize,
    pub compare: Compare,
    /// `DP_WRITE_MASK`: the destination bits a pixel may change.
    pub write_mask: u32,
}

/// The colour compare registers (`CLR_CMP_CNTL`, `CLR_CMP_CLR_DST`,
/// `CLR_CMP_MASK`). Bits 10-8 of the control word compare what is at the
/// destination with the colour, under the mask: 0 always draws, 1 never,
/// 4 draws where they are equal, 5 where they differ. (The source compare,
/// bits 2-0 with bit 24, is not modelled: the Mac OS driver was not seen to
/// use it.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compare {
    pub cntl: u32,
    pub dst: u32,
    pub mask: u32,
}

impl Default for Compare {
    /// Compare off.
    fn default() -> Compare {
        Compare {
            cntl: 0,
            dst: 0,
            mask: !0,
        }
    }
}

impl Compare {
    /// Whether a destination pixel holding `old` may be drawn (`pixel` is
    /// the mask of the pixel's own bits).
    pub fn draws(&self, old: u32, pixel: u32) -> bool {
        let same = (old ^ self.dst) & self.mask & pixel == 0;
        match (self.cntl >> 8) & 7 {
            1 => false,
            4 => same,
            5 => !same,
            _ => true,
        }
    }
}

/// The source colour key of a TRANS_BITBLT (`CLR_CMP_CNTL`,
/// `CLR_CMP_CLR_SRC`, `CLR_CMP_MASK`): with bit 24 set the compare looks at
/// the source, and bits 2-0 say which source pixels are transparent (left
/// out): 4 those equal to the key under the mask, 5 those that differ. ATI's
/// Mac OS 9 driver draws icons with 4 and a key of 0, as XFree86 does for
/// a transparent copy.
#[derive(Clone, Copy, Debug)]
pub struct SourceKey {
    pub cntl: u32,
    pub key: u32,
    pub mask: u32,
}

impl SourceKey {
    /// Whether the source pixel `v` (of the bits `pixel`) is drawn.
    pub fn draws(&self, v: u32, pixel: u32) -> bool {
        if self.cntl & 1 << 24 == 0 {
            return true;
        }
        let same = (v ^ self.key) & self.mask & pixel == 0;
        match self.cntl & 7 {
            1 => false,
            4 => !same,
            5 => same,
            _ => true,
        }
    }
}

/// The engine registers a packet falls back on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Defaults {
    pub offset: u32,
    /// Pitch in units of 8 pixels (`DEFAULT_PITCH`).
    pub pitch8: u32,
    /// The Radeon: pitch/offset dwords (and `offset`, then the packed
    /// `DEFAULT_PITCH_OFFSET`) are its layout, their offsets GPU
    /// addresses with video RAM starting at this one ([`radeon_pitch_offset`]).
    pub radeon_fb: Option<u32>,
    /// `DEFAULT_SC_BOTTOM_RIGHT`: bottom<<16 | right.
    pub sc_bottom_right: u32,
    /// `DP_DATATYPE` bit 29: host pixels are big-endian.
    pub host_big_endian: bool,
    pub compare: Compare,
    /// `DP_WRITE_MASK`.
    pub write_mask: u32,
    /// The scaler blends its source over the destination by the source's
    /// alpha (`MISC_3D_STATE_CNTL_REG` with the source factor `SRCALPHA`
    /// and the destination's `INVSRCALPHA`).
    pub alpha_blend: bool,
    /// The scaler filters (`SCALE_3D_CNTL` bit 8 clear, `SCALE_PIX_BLEND`)
    /// a source of this width and height (`SCALE_SRC_HEIGHT_WIDTH`):
    /// bilinear, the two nearest texels each way weighted by the step's
    /// fraction and clamped at the source's edges. `None`: nearest
    /// (`SCALE_PIX_REPLICATE`, and the `SCALE` packet, whose source size
    /// is not in the packet).
    pub scale_filter: Option<(u32, u32)>,
    /// The Radeon's `SRC_PITCH` and `DST_PITCH` in bytes, for an operation
    /// the registers start: finer than the 64-byte units of a pitch/offset
    /// dword (Mac OS X uploads a texture 103 pixels wide at a pitch of
    /// 416 bytes), so they replace the pitches the dwords give.
    pub pitch_bytes: Option<(u32, u32)>,
    /// The parts of the Radeon's `SRC_OFFSET` and `DST_OFFSET` (byte
    /// addresses) below the 1 KB units of a pitch/offset dword, added to
    /// the offsets an operation the registers start takes from the
    /// dwords. Mac OS X 10.2 uploads a window shadow's 8-bit tiles, 256
    /// texels wide, from one picture with the source 256 bytes further
    /// each time.
    pub offset_low: (u32, u32),
}

/// Bytes per pixel of a GMC pixel format.
pub fn bytes_per_pixel(format: u32) -> u32 {
    match format {
        3 | 4 => 2,
        5 => 3,
        6 => 4,
        _ => 1,
    }
}

/// A pitch/offset dword: pitch in units of 8 pixels in bits 31-21, the
/// offset in units of 32 bytes below.
fn pitch_offset(v: u32) -> (u32, u32) {
    ((v & 0x1F_FFFF) << 5, (v >> 21) * 8)
}

/// A Radeon pitch/offset dword: the pitch in units of 64 bytes in bits
/// 31-22, the GPU address in units of 1 KB below; as a byte offset in video
/// RAM (video RAM at GPU address `fb`) and a pitch in pixels of
/// `bytes_pp` bytes.
pub fn radeon_pitch_offset(v: u32, fb: u32, bytes_pp: u32) -> (u32, u32) {
    (
        ((v & 0x3F_FFFF) << 10).wrapping_sub(fb),
        // (Bits 31-30 are tiling flags; the surfaces are kept linear.)
        ((v >> 22) & 0xFF) * 64 / bytes_pp.max(1),
    )
}

/// Parse the GMC and the optional dwords that follow it.
pub fn setup(d: &[u32], defaults: &Defaults) -> Option<Setup> {
    let gmc = *d.first()?;
    let bytes_pp = bytes_per_pixel((gmc >> 8) & 0xF);
    let pitch_offset = |v: u32| match defaults.radeon_fb {
        Some(fb) => radeon_pitch_offset(v, fb, bytes_pp),
        None => pitch_offset(v),
    };
    let (default_offset, default_pitch) = match defaults.radeon_fb {
        Some(fb) => radeon_pitch_offset(defaults.offset, fb, bytes_pp),
        None => (defaults.offset, defaults.pitch8 * 8),
    };
    let mut s = Setup {
        gmc,
        dst_offset: default_offset,
        dst_pitch: default_pitch,
        src_offset: default_offset,
        src_pitch: default_pitch,
        clip: (
            0,
            0,
            (defaults.sc_bottom_right & 0x3FFF) as i32,
            ((defaults.sc_bottom_right >> 16) & 0x3FFF) as i32,
        ),
        compare: defaults.compare,
        write_mask: defaults.write_mask,
        ..Setup::default()
    };
    let mut i = 1;
    let mut take = || {
        let v = d.get(i).copied();
        i += 1;
        v
    };
    if gmc & 1 != 0 {
        (s.src_offset, s.src_pitch) = pitch_offset(take()?);
    }
    if gmc & 2 != 0 {
        (s.dst_offset, s.dst_pitch) = pitch_offset(take()?);
    }
    if gmc & 1 != 0 {
        s.src_offset = s.src_offset.wrapping_add(defaults.offset_low.0);
    }
    if gmc & 2 != 0 {
        s.dst_offset = s.dst_offset.wrapping_add(defaults.offset_low.1);
    }
    if let Some((src, dst)) = defaults.pitch_bytes {
        let bpp = bytes_pp.max(1);
        if gmc & 1 != 0 && src != 0 {
            s.src_pitch = src / bpp;
        }
        if gmc & 2 != 0 && dst != 0 {
            s.dst_pitch = dst / bpp;
        }
    }
    if gmc & 4 != 0 {
        take()?;
    }
    if gmc & 8 != 0 {
        // Scissors are bottom/top in the high half, right/left in the low.
        // The Rage 128's bottom-right is inclusive; the Radeon's is not:
        // ATI's Mac OS 9 driver for it sends host data in rows padded to
        // four pixels with the scissor's right at the picture's end, and
        // its bottom at 768 on a 1024x768 screen (the pixels past the end
        // are filler, drawn as stray columns while the edge was
        // inclusive). The X.org driver adds one to both edges likewise.
        let tl = take()?;
        let br = take()?;
        let past = i32::from(defaults.radeon_fb.is_none());
        let (l, t) = ((tl & 0x3FFF) as i32, ((tl >> 16) & 0x3FFF) as i32);
        let (r, b) = (
            (br & 0x3FFF) as i32 + past,
            ((br >> 16) & 0x3FFF) as i32 + past,
        );
        s.clip = (
            s.clip.0.max(l),
            s.clip.1.max(t),
            s.clip.2.min(r),
            s.clip.3.min(b),
        );
    }
    match (gmc >> 4) & 0xF {
        // 8x8 one-bit pattern: background, foreground, the 64 bits.
        0 => {
            s.brush_bg = take()?;
            s.brush_fg = take()?;
            let (a, b) = (take()?, take()?);
            s.pattern = pattern_bytes(a, b);
        }
        // Foreground and the 64 bits; where a bit is clear the destination
        // is left alone.
        1 => {
            s.brush_fg = take()?;
            let (a, b) = (take()?, take()?);
            s.pattern = pattern_bytes(a, b);
            s.leave_bg = true;
        }
        13 => {
            s.brush_fg = take()?;
            s.pattern = [0xFF; 8];
        }
        15 => s.pattern = [0xFF; 8],
        // The other one-bit brushes (1x8, 32x1, 32x32) and the colour ones
        // carry data of other sizes: not modelled, so the packet is refused
        // rather than read with the wrong layout (the caller logs it).
        _ => return None,
    }
    if gmc & 1 << 31 != 0 {
        let o = take()?;
        s.brush_origin = ((o & 7) as i32, (o >> 16 & 7) as i32);
    }
    s.used = i;
    Some(s)
}

fn pattern_bytes(a: u32, b: u32) -> [u8; 8] {
    let mut p = [0u8; 8];
    p[..4].copy_from_slice(&a.to_le_bytes());
    p[4..].copy_from_slice(&b.to_le_bytes());
    p
}

/// A raster operation of three operands, bit by bit: bit `p<<2|s<<1|d` of
/// `rop` is the result for those input bits.
pub fn rop3(rop: u32, p: u32, s: u32, d: u32) -> u32 {
    match rop {
        0xF0 => p,
        0xCC => s,
        0xAA => d,
        0x00 => 0,
        0xFF => !0,
        _ => {
            let mut r = 0;
            for i in 0..8 {
                if rop >> i & 1 != 0 {
                    let pick = |bit: u32, v: u32| if i & bit != 0 { v } else { !v };
                    r |= pick(4, p) & pick(2, s) & pick(1, d);
                }
            }
            r
        }
    }
}

/// Draw onto video RAM.
pub struct Canvas<'a> {
    pub vram: &'a mut [u8],
    pub setup: Setup,
    pub host_big_endian: bool,
    /// See [`Defaults::alpha_blend`].
    pub alpha_blend: bool,
    /// See [`Defaults::scale_filter`].
    pub scale_filter: Option<(u32, u32)>,
    /// Pixels drawn (diagnostics).
    pub pixels: u64,
    /// The bytes of video RAM written, first and last + 1 (`None`:
    /// nothing).
    pub written: Option<(usize, usize)>,
}

impl Canvas<'_> {
    fn format(&self) -> u32 {
        (self.setup.gmc >> 8) & 0xF
    }

    fn bpp(&self) -> u32 {
        bytes_per_pixel(self.format())
    }

    fn mask(&self) -> u32 {
        match self.bpp() {
            1 => 0xFF,
            2 => 0xFFFF,
            3 => 0xFF_FFFF,
            _ => 0xFFFF_FFFF,
        }
    }

    fn addr(&self, x: i32, y: i32, offset: u32, pitch: u32) -> usize {
        (offset as usize)
            + (y as usize) * (pitch * self.bpp()) as usize
            + x as usize * self.bpp() as usize
    }

    fn get(&self, a: usize) -> u32 {
        (0..self.bpp() as usize).fold(0, |v, k| {
            v | u32::from(self.vram.get(a + k).copied().unwrap_or(0)) << (8 * k)
        })
    }

    fn put(&mut self, a: usize, v: u32) {
        let n = self.bpp() as usize;
        self.written = Some(match self.written {
            Some((lo, hi)) => (lo.min(a), hi.max(a + n)),
            None => (a, a + n),
        });
        for k in 0..n {
            if let Some(b) = self.vram.get_mut(a + k) {
                *b = (v >> (8 * k)) as u8;
            }
        }
    }

    fn inside(&self, x: i32, y: i32) -> bool {
        let (x0, y0, x1, y1) = self.setup.clip;
        x >= x0 && x < x1 && y >= y0 && y < y1
    }

    /// One destination pixel: the ROP of the pattern (brush), the source
    /// value given, and what is there.
    fn plot(&mut self, x: i32, y: i32, src: u32) {
        if !self.inside(x, y) {
            return;
        }
        let a = self.addr(x, y, self.setup.dst_offset, self.setup.dst_pitch);
        let (ox, oy) = self.setup.brush_origin;
        let bit = self.setup.pattern[((y - oy) & 7) as usize] >> ((x - ox) & 7) & 1 != 0;
        if !bit && self.setup.leave_bg {
            return;
        }
        let pat = if bit {
            self.setup.brush_fg
        } else {
            self.setup.brush_bg
        };
        let rop = (self.setup.gmc >> 16) & 0xFF;
        let m = self.mask();
        let old = self.get(a);
        if !self.setup.compare.draws(old, m) {
            return;
        }
        let keep = !self.setup.write_mask;
        let v = (rop3(rop, pat, src, old) & !keep | old & keep) & m;
        self.put(a, v);
        self.pixels += 1;
    }

    /// Fill the rectangle (`w` x `h` at `x`, `y`) with the brush.
    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.plot(xx, yy, 0);
            }
        }
    }

    /// Copy a rectangle on the screen (overlapping copies keep the source).
    pub fn copy(&mut self, xs: i32, ys: i32, xd: i32, yd: i32, w: i32, h: i32) {
        let (so, sp) = (self.setup.src_offset, self.setup.src_pitch);
        let mut rows = Vec::with_capacity((w.max(0) * h.max(0)) as usize);
        for yy in 0..h {
            for xx in 0..w {
                let a = self.addr(xs + xx, ys + yy, so, sp);
                rows.push(self.get(a));
            }
        }
        for yy in 0..h {
            for xx in 0..w {
                let v = rows[(yy * w + xx) as usize];
                self.plot(xd + xx, yd + yy, v);
            }
        }
    }

    /// Copy a rectangle, leaving out the source pixels `key` makes
    /// transparent.
    pub fn copy_keyed(
        &mut self,
        (xs, ys): (i32, i32),
        (xd, yd): (i32, i32),
        (w, h): (i32, i32),
        key: SourceKey,
    ) {
        let (so, sp) = (self.setup.src_offset, self.setup.src_pitch);
        let m = self.mask();
        let mut rows = Vec::with_capacity((w.max(0) * h.max(0)) as usize);
        for yy in 0..h {
            for xx in 0..w {
                let a = self.addr(xs + xx, ys + yy, so, sp);
                rows.push(self.get(a));
            }
        }
        for yy in 0..h {
            for xx in 0..w {
                let v = rows[(yy * w + xx) as usize];
                if key.draws(v, m) {
                    self.plot(xd + xx, yd + yy, v);
                }
            }
        }
    }

    /// SCALE (`0x96`): a scaled copy from video RAM with colour conversion,
    /// as the ATI video driver sends it for QuickTime movies (Alpha
    /// Centauri's intro: a 400x192 frame drawn at 800x384). After the GMC
    /// and its dwords: two words `0x100` and a zero (not decoded), the
    /// source format, its byte offset, its pitch in units of 8 pixels, a
    /// zero (taken as the accumulators' start, not decoded), the
    /// horizontal and vertical source steps per destination pixel (16.16),
    /// the destination's x<<16|y and h<<16|w. Sources: 3, 4, 6 (RGB, as
    /// for the GMC) and the 4:2:2 YUV formats 12 (`YVYU422` in ATI's
    /// most-significant-first naming: U, Y0, V, Y1 in memory, what the
    /// driver writes) and 11 (`VYUY422`: Y0, U, Y1, V; Mac OS X's Setup
    /// Assistant film, through the registers), and 15 (`ARGB4444`, Mac OS
    /// X's colour pointers); 15 and 6 (`ARGB8888`, its 16 by 16 I-beam)
    /// are blended by their alpha with [`Canvas::alpha_blend`]. Nearest sampling, or bilinear with
    /// [`Canvas::scale_filter`]. BT.601 video-range YUV (the GMC's colour
    /// temperature bit, 15, is not modelled). False for a destination or
    /// source format not handled.
    pub fn scale(&mut self, r: &[u32]) -> bool {
        let [_, _, _, format, offset, pitch8, _acc, xinc, yinc, xy, hw, ..] = *r else {
            return false;
        };
        let dst = self.format();
        if !matches!(dst, 3 | 4 | 6) || !matches!(format, 3 | 4 | 6 | 11 | 12 | 15) {
            return false;
        }
        let src_bpp = if format >= 11 {
            2
        } else {
            bytes_per_pixel(format)
        } as usize;
        let pitch = pitch8 as usize * 8 * src_bpp;
        let (x0, y0) = ((xy >> 16) as i16 as i32, xy as i16 as i32);
        let (w, h) = ((hw & 0xFFFF) as i32, (hw >> 16) as i32);
        let rop = (self.setup.gmc >> 16) & 0xFF;
        // One source texel: red, green, blue, alpha.
        let texel = |vram: &[u8], sx: usize, sy: usize| -> [u32; 4] {
            let byte = |a: usize| u32::from(vram.get(a).copied().unwrap_or(0));
            let row = offset as usize + sy * pitch;
            if format == 15 {
                let a = row + sx * 2;
                let v = byte(a) | byte(a + 1) << 8;
                let n = |s: u32| (v >> s & 15) * 17;
                [n(8), n(4), n(0), n(12)]
            } else if format >= 11 {
                let g = row + (sx & !1) * 2;
                let (u, v, y0, y1) = if format == 12 {
                    (byte(g), byte(g + 2), byte(g + 1), byte(g + 3))
                } else {
                    (byte(g + 1), byte(g + 3), byte(g), byte(g + 2))
                };
                let [r, gr, b] = yuv_to_rgb(if sx & 1 == 0 { y0 } else { y1 }, u, v);
                [r, gr, b, 255]
            } else {
                let a = row + sx * src_bpp;
                let v = (0..src_bpp).fold(0, |v, k| v | byte(a + k) << (8 * k));
                let [r, g, b] = to_rgb(format, v);
                // ARGB8888's alpha byte: Mac OS X's 16 by 16 pointers (its
                // I-beam) are clear around the shape.
                [r, g, b, if format == 6 { v >> 24 } else { 255 }]
            }
        };
        let filter = self.scale_filter;
        for dy in 0..h {
            let fy = u64::from(dy as u32) * u64::from(yinc);
            let (sy, wy) = ((fy >> 16) as usize, (fy >> 8 & 0xFF) as u32);
            for dx in 0..w {
                let (x, y) = (x0 + dx, y0 + dy);
                if !self.inside(x, y) {
                    continue;
                }
                let fx = u64::from(dx as u32) * u64::from(xinc);
                let (sx, wx) = ((fx >> 16) as usize, (fx >> 8 & 0xFF) as u32);
                let t = match filter {
                    Some((sw, sh)) if wx | wy != 0 => {
                        let (sx1, sy1) = (
                            (sx + 1).min((sw as usize).max(1) - 1),
                            (sy + 1).min((sh as usize).max(1) - 1),
                        );
                        let (a, b) = (texel(self.vram, sx, sy), texel(self.vram, sx1, sy));
                        let (c, d) = (texel(self.vram, sx, sy1), texel(self.vram, sx1, sy1));
                        std::array::from_fn(|k| {
                            let top = a[k] * (256 - wx) + b[k] * wx;
                            let bottom = c[k] * (256 - wx) + d[k] * wx;
                            (top * (256 - wy) + bottom * wy + (1 << 15)) >> 16
                        })
                    }
                    _ => texel(self.vram, sx, sy),
                };
                let (rgb, alpha) = ([t[0], t[1], t[2]], t[3]);
                if self.alpha_blend && alpha < 255 {
                    let a = self.addr(x, y, self.setup.dst_offset, self.setup.dst_pitch);
                    let old = to_rgb(dst, self.get(a));
                    let mix = |k: usize| (rgb[k] * alpha + old[k] * (255 - alpha) + 127) / 255;
                    let v = from_rgb(dst, [mix(0), mix(1), mix(2)]);
                    self.put(a, v);
                    self.pixels += 1;
                    continue;
                }
                let v = from_rgb(dst, rgb);
                if rop == 0xCC {
                    let a = self.addr(x, y, self.setup.dst_offset, self.setup.dst_pitch);
                    self.put(a, v);
                    self.pixels += 1;
                } else {
                    self.plot(x, y, v);
                }
            }
        }
        true
    }

    /// Pixels from the command stream, row after row: colour data packed
    /// little-endian in the destination's format, or one bit a pixel
    /// expanded to `fg`/`bg` (clear bits left alone for source format 1).
    pub fn host_data(
        &mut self,
        (x, y): (i32, i32),
        (w, h): (i32, i32),
        fg: u32,
        bg: u32,
        data: &[u32],
    ) {
        let src_format = (self.setup.gmc >> 12) & 3;
        let lsb_first = self.setup.gmc & (1 << 14) != 0;
        if src_format == 3 {
            let bits = self.bpp() * 8;
            let mut n = 0u64;
            for yy in 0..h {
                for xx in 0..w {
                    let bit = n * u64::from(bits);
                    n += 1;
                    let word = data.get((bit / 32) as usize).copied().unwrap_or(0);
                    let v = if bits == 32 && self.host_big_endian {
                        word.swap_bytes()
                    } else if bits == 32 {
                        word
                    } else if bits == 24 {
                        // (24-bit pixels may straddle two dwords.)
                        let lo = u64::from(word)
                            | u64::from(data.get((bit / 32) as usize + 1).copied().unwrap_or(0))
                                << 32;
                        (lo >> (bit % 32)) as u32 & 0xFF_FFFF
                    } else if bits == 16 && self.host_big_endian {
                        u32::from((word >> (bit % 32)) as u16).swap_bytes() >> 16
                    } else {
                        word >> (bit % 32) & ((1 << bits) - 1)
                    };
                    self.plot(x + xx, y + yy, v);
                }
            }
        } else {
            // One bit a pixel; rows start on a byte boundary? No: packed.
            let mut n = 0usize;
            for yy in 0..h {
                for xx in 0..w {
                    let byte = data
                        .get(n / 32)
                        .map_or(0, |wd| (wd >> (8 * ((n % 32) / 8))) as u8);
                    let shift = if lsb_first { n % 8 } else { 7 - n % 8 };
                    let set = byte >> shift & 1 != 0;
                    n += 1;
                    if set {
                        self.plot(x + xx, y + yy, fg);
                    } else if src_format == 0 {
                        self.plot(x + xx, y + yy, bg);
                    }
                }
            }
        }
    }
}

/// A pixel of RGB format 3 (1-5-5-5), 4 (5-6-5) or 6 (xRGB) as 8-bit
/// components.
fn to_rgb(format: u32, v: u32) -> [u32; 3] {
    let x5 = |c: u32| (c & 31) * 255 / 31;
    match format {
        3 => [x5(v >> 10), x5(v >> 5), x5(v)],
        4 => [x5(v >> 11), ((v >> 5) & 63) * 255 / 63, x5(v)],
        _ => [(v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF],
    }
}

/// 8-bit components as a pixel of RGB format 3, 4 or 6.
fn from_rgb(format: u32, [r, g, b]: [u32; 3]) -> u32 {
    match format {
        3 => (r >> 3) << 10 | (g >> 3) << 5 | b >> 3,
        4 => (r >> 3) << 11 | (g >> 2) << 5 | b >> 3,
        _ => r << 16 | g << 8 | b,
    }
}

/// BT.601 video-range Y'CbCr to RGB (16-235 luma, 16-240 chroma).
fn yuv_to_rgb(y: u32, u: u32, v: u32) -> [u32; 3] {
    let c = 298 * (y as i32 - 16);
    let (d, e) = (u as i32 - 128, v as i32 - 128);
    let k = |x: i32| ((x + 128) >> 8).clamp(0, 255) as u32;
    [k(c + 409 * e), k(c - 100 * d - 208 * e), k(c + 516 * d)]
}

/// Run one drawing packet; false for an operation not drawn here.
pub fn packet(op: u32, d: &[u32], defaults: &Defaults, vram: &mut [u8], pixels: &mut u64) -> bool {
    packet_written(op, d, defaults, vram, pixels).0
}

/// [`packet`], with the bytes of video RAM it wrote (first and last + 1).
pub fn packet_written(
    op: u32,
    d: &[u32],
    defaults: &Defaults,
    vram: &mut [u8],
    pixels: &mut u64,
) -> (bool, Option<(usize, usize)>) {
    let Some(s) = setup(d, defaults) else {
        return (false, None);
    };
    let rest = &d[s.used..];
    let mut c = Canvas {
        vram,
        setup: s,
        host_big_endian: defaults.host_big_endian,
        alpha_blend: defaults.alpha_blend,
        scale_filter: defaults.scale_filter,
        pixels: 0,
        written: None,
    };
    let hi = |v: u32| ((v >> 16) & 0xFFFF) as i16 as i32;
    let lo = |v: u32| (v & 0xFFFF) as i16 as i32;
    let ok = match op {
        // PAINT: y1<<16|x1, y2<<16|x2 (a PAINT of y 27-77 at x 693 is the
        // Finder's window edge: the order is not PAINT_MULTI's).
        0x91 => {
            if let [a, b, ..] = rest {
                c.fill(lo(*a), hi(*a), lo(*b) - lo(*a), hi(*b) - hi(*a));
            }
            true
        }
        // PAINT_MULTI: x<<16|y, w<<16|h, ...
        0x9A => {
            for r in rest.as_chunks::<2>().0 {
                c.fill(hi(r[0]), lo(r[0]), hi(r[1]), lo(r[1]));
            }
            true
        }
        // BITBLT: xs<<16|ys, xd<<16|yd, w<<16|h; BITBLT_MULTI: several.
        0x92 | 0x9B => {
            for r in rest
                .as_chunks::<3>()
                .0
                .iter()
                .take(if op == 0x92 { 1 } else { usize::MAX })
            {
                c.copy(hi(r[0]), lo(r[0]), hi(r[1]), lo(r[1]), hi(r[2]), lo(r[2]));
            }
            true
        }
        // HOSTDATA_BLT: fg, bg, y<<16|x, h<<16|w, count, data.
        0x94 => {
            if let [fg, bg, yx, hw, count, data @ ..] = rest {
                let n = (*count as usize).min(data.len());
                c.host_data((lo(*yx), hi(*yx)), (lo(*hw), hi(*hw)), *fg, *bg, &data[..n]);
            }
            true
        }
        0x96 => c.scale(rest),
        // TRANS_BITBLT: CLR_CMP_CNTL, the key colour, its mask, then
        // xs<<16|ys, xd<<16|yd, w<<16|h.
        0x9C => {
            if let [cntl, key, mask, s, d, wh, ..] = rest {
                let key = SourceKey {
                    cntl: *cntl,
                    key: *key,
                    mask: *mask,
                };
                c.copy_keyed((hi(*s), lo(*s)), (hi(*d), lo(*d)), (hi(*wh), lo(*wh)), key);
            }
            true
        }
        _ => false,
    };
    *pixels += c.pixels;
    (ok, c.written)
}

/// The bytes of video RAM packet `op` may read or write, known before it
/// runs: the destination's rows within the clip, and a copy's source.
/// `None` when the packet does not say (the scaler, or coordinates below
/// zero): any of it. The destination is one span, whatever lies between
/// its rectangles included. A card whose video RAM a GPU holds brings down only
/// these before the packet runs ([`crate::rage128::Rage128::engine_packet`]).
pub fn touches(op: u32, d: &[u32], defaults: &Defaults) -> Option<Vec<(usize, usize)>> {
    let Some(s) = setup(d, defaults) else {
        return Some(Vec::new());
    };
    let rest = &d[s.used..];
    let bpp = bytes_per_pixel((s.gmc >> 8) & 0xF) as usize;
    let hi = |v: u32| ((v >> 16) & 0xFFFF) as i16 as i32;
    let lo = |v: u32| (v & 0xFFFF) as i16 as i32;
    // Columns `x` and rows `y` (first, last + 1) of a surface: `Err` when
    // a coordinate is below zero, `Ok(None)` when there is nothing.
    let span = |offset: u32, pitch: u32, x: (i32, i32), y: (i32, i32)| {
        if x.0 >= x.1 || y.0 >= y.1 {
            return Ok(None);
        }
        if x.0 < 0 || y.0 < 0 {
            return Err(());
        }
        let row = pitch as usize * bpp;
        let at = |x: i32, y: i32| offset as usize + y as usize * row + x as usize * bpp;
        Ok(Some((at(x.0, y.0), at(x.1, y.1 - 1))))
    };
    let (cx0, cy0, cx1, cy1) = s.clip;
    // Rows `y` to `y + h` of the destination, inside the clip.
    let dst = |y: i32, h: i32| {
        let rows = (y.max(cy0), y.saturating_add(h).min(cy1));
        span(s.dst_offset, s.dst_pitch, (cx0, cx1), rows)
    };
    // A copy: the destination's rows and the source's rectangle.
    let copy = |from: u32, to: u32, wh: u32| {
        let (w, h) = (hi(wh), lo(wh));
        if w <= 0 || h <= 0 {
            return Ok([None, None]);
        }
        let (xs, ys) = (hi(from), lo(from));
        let src = span(s.src_offset, s.src_pitch, (xs, xs + w), (ys, ys + h))?;
        Ok([dst(lo(to), h)?, src])
    };
    // The destination's spans as one (what the packet wrote is reported
    // as one stretch too, and goes up to the GPU whole), then the sources.
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut whole: Option<(usize, usize)> = None;
    let mut add = |r: Result<[Option<(usize, usize)>; 2], ()>| match r {
        Ok([to, from]) => {
            if let Some((a, b)) = to {
                whole = Some(whole.map_or((a, b), |(lo, hi)| (lo.min(a), hi.max(b))));
            }
            out.extend(from);
            true
        }
        Err(()) => false,
    };
    let known = match op {
        0x91 => match rest {
            [a, b, ..] => add(dst(hi(*a), hi(*b) - hi(*a)).map(|r| [r, None])),
            _ => true,
        },
        0x9A => rest
            .as_chunks::<2>()
            .0
            .iter()
            .all(|r| add(dst(lo(r[0]), lo(r[1])).map(|r| [r, None]))),
        0x92 | 0x9B => {
            let n = if op == 0x92 { 1 } else { usize::MAX };
            rest.as_chunks::<3>()
                .0
                .iter()
                .take(n)
                .all(|r| add(copy(r[0], r[1], r[2])))
        }
        0x94 => match rest {
            [_, _, yx, hw, ..] => add(dst(hi(*yx), hi(*hw)).map(|r| [r, None])),
            _ => true,
        },
        0x9C => match rest {
            [_, _, _, from, to, wh, ..] => add(copy(*from, *to, *wh)),
            _ => true,
        },
        _ => false,
    };
    out.extend(whole);
    known.then_some(out)
}

/// A packet's work as plain fills and copies of rectangles, which a GPU
/// holding video RAM can do where it is (no read-back): see [`gpu_plan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuOp {
    /// `rect` (x0, y0, x1, y1, ends exclusive) of the surface at `offset`
    /// (`pitch` bytes a row, `bytes` a pixel) set to the low `bytes` of
    /// `value`.
    Fill {
        offset: usize,
        pitch: usize,
        bytes: usize,
        rect: [u32; 4],
        value: u32,
    },
    /// `rect` of the destination surface from the source surface's
    /// rectangle of the same size at `from`; an overlap reads the source
    /// as it was before the copy, as [`Canvas::copy`] does.
    Copy {
        src: (usize, usize),
        dst: (usize, usize),
        bytes: usize,
        from: [u32; 2],
        rect: [u32; 4],
    },
    /// `rect` of the surface set to `pixels`, row after row (a host-data
    /// blit's pixels, decoded on the host).
    Put {
        offset: usize,
        pitch: usize,
        bytes: usize,
        rect: [u32; 4],
        pixels: Vec<u32>,
    },
}

/// Packet `op` as [`GpuOp`]s, when every pixel it draws is a plain fill
/// or copy: PAINT, PAINT_MULTI, BITBLT and BITBLT_MULTI at 8, 16 or 32
/// bits, with the colour compare off, the write mask over the whole
/// pixel, a solid brush (or none), and the raster operation `0xF0` (the
/// brush), `0x00`, `0xFF` (fills) or `0xCC` (the source: copies), and
/// HOSTDATA_BLT with `0xCC` from colour data or from one-bit data with a
/// background (its pixels are decoded here and written whole). `None`
/// for anything else (the CPU draws it), and when a coordinate is below
/// zero. Rectangles are cut to the clip, and a copy's source with them.
/// The second value is the pixels drawn.
pub fn gpu_plan(op: u32, d: &[u32], defaults: &Defaults) -> Option<(Vec<GpuOp>, u64)> {
    let s = setup(d, defaults)?;
    let bytes = bytes_per_pixel((s.gmc >> 8) & 0xF) as usize;
    if !matches!(bytes, 1 | 2 | 4) {
        return None;
    }
    let m = if bytes == 4 {
        u32::MAX
    } else {
        (1u32 << (8 * bytes)) - 1
    };
    if (s.compare.cntl >> 8) & 7 != 0 || s.write_mask & m != m {
        return None;
    }
    if s.pattern != [0xFF; 8] || s.leave_bg {
        return None;
    }
    let rop = (s.gmc >> 16) & 0xFF;
    let rest = &d[s.used..];
    let hi = |v: u32| ((v >> 16) & 0xFFFF) as i16 as i32;
    let lo = |v: u32| (v & 0xFFFF) as i16 as i32;
    let (cx0, cy0, cx1, cy1) = s.clip;
    let dst = (s.dst_offset as usize, s.dst_pitch as usize * bytes);
    let src = (s.src_offset as usize, s.src_pitch as usize * bytes);
    let mut ops = Vec::new();
    let mut pixels = 0u64;
    // A rectangle cut to the clip: `None` below zero, `Some(None)` empty.
    let cut = |x: i32, y: i32, w: i32, h: i32| -> Option<Option<[i32; 4]>> {
        if w <= 0 || h <= 0 {
            return Some(None);
        }
        if x < 0 || y < 0 {
            return None;
        }
        let r = [
            x.max(cx0),
            y.max(cy0),
            x.saturating_add(w).min(cx1),
            y.saturating_add(h).min(cy1),
        ];
        Some((r[0] < r[2] && r[1] < r[3]).then_some(r))
    };
    let mut fill = |x: i32, y: i32, w: i32, h: i32| -> Option<()> {
        let value = match rop {
            0xF0 => s.brush_fg & m,
            0x00 => 0,
            0xFF => m,
            _ => return None,
        };
        if let Some(r) = cut(x, y, w, h)? {
            pixels += ((r[2] - r[0]) * (r[3] - r[1])) as u64;
            ops.push(GpuOp::Fill {
                offset: dst.0,
                pitch: dst.1,
                bytes,
                rect: r.map(|v| v as u32),
                value,
            });
        }
        Some(())
    };
    match op {
        0x91 => {
            if let [a, b, ..] = rest {
                fill(lo(*a), hi(*a), lo(*b) - lo(*a), hi(*b) - hi(*a))?;
            }
        }
        0x9A => {
            for r in rest.as_chunks::<2>().0 {
                fill(hi(r[0]), lo(r[0]), hi(r[1]), lo(r[1]))?;
            }
        }
        0x92 | 0x9B => {
            if rop != 0xCC {
                return None;
            }
            let n = if op == 0x92 { 1 } else { usize::MAX };
            for r in rest.as_chunks::<3>().0.iter().take(n) {
                let (xs, ys, xd, yd) = (hi(r[0]), lo(r[0]), hi(r[1]), lo(r[1]));
                let (w, h) = (hi(r[2]), lo(r[2]));
                if xs < 0 || ys < 0 {
                    return None;
                }
                if let Some(c) = cut(xd, yd, w, h)? {
                    pixels += ((c[2] - c[0]) * (c[3] - c[1])) as u64;
                    ops.push(GpuOp::Copy {
                        src,
                        dst,
                        bytes,
                        from: [(xs + c[0] - xd) as u32, (ys + c[1] - yd) as u32],
                        rect: c.map(|v| v as u32),
                    });
                }
            }
        }
        0x94 => {
            let src_format = (s.gmc >> 12) & 3;
            if rop != 0xCC || !matches!(src_format, 0 | 3) {
                return None;
            }
            if let [fg, bg, yx, hw, count, data @ ..] = rest {
                let (x, y, w, h) = (lo(*yx), hi(*yx), lo(*hw), hi(*hw));
                if let Some(c) = cut(x, y, w, h)? {
                    // The pixels drawn into a surface of the rectangle's
                    // own size, clipped as the destination is.
                    let (cw, ch) = (c[2] - c[0], c[3] - c[1]);
                    let mut temp = vec![0u8; (cw * ch) as usize * bytes];
                    let mut setup = s;
                    setup.dst_offset = 0;
                    setup.dst_pitch = cw as u32;
                    setup.clip = (0, 0, cw, ch);
                    let mut canvas = Canvas {
                        vram: &mut temp,
                        setup,
                        host_big_endian: defaults.host_big_endian,
                        alpha_blend: false,
                        scale_filter: None,
                        pixels: 0,
                        written: None,
                    };
                    let n = (*count as usize).min(data.len());
                    canvas.host_data((x - c[0], y - c[1]), (w, h), *fg, *bg, &data[..n]);
                    pixels += canvas.pixels;
                    let px = temp
                        .chunks_exact(bytes)
                        .map(|b| {
                            b.iter()
                                .rev()
                                .fold(0u32, |v, &byte| v << 8 | u32::from(byte))
                        })
                        .collect();
                    ops.push(GpuOp::Put {
                        offset: dst.0,
                        pitch: dst.1,
                        bytes,
                        rect: c.map(|v| v as u32),
                        pixels: px,
                    });
                }
            }
        }
        _ => return None,
    }
    Some((ops, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16x8 screen at 32 bits (pitch 16 pixels: 2 x 8) at offset 0.
    fn defaults() -> Defaults {
        Defaults {
            offset: 0,
            pitch8: 2,
            radeon_fb: None,
            sc_bottom_right: 8 << 16 | 16,
            host_big_endian: false,
            compare: Compare::default(),
            write_mask: !0,
            alpha_blend: false,
            scale_filter: None,
            pitch_bytes: None,
            offset_low: (0, 0),
        }
    }

    fn px(v: &[u8], x: usize, y: usize) -> u32 {
        let a = (y * 16 + x) * 4;
        u32::from_le_bytes([v[a], v[a + 1], v[a + 2], v[a + 3]])
    }

    /// Solid brush, 32-bit destination, ROP3 `rop`.
    fn gmc(rop: u32) -> u32 {
        0x7000_0000 | rop << 16 | 3 << 12 | 6 << 8 | 13 << 4
    }

    #[test]
    fn trans_bitblt_leaves_out_the_source_pixels_of_the_key_colour() {
        // ATI's Mac OS 9 driver draws icons this way: CLR_CMP_CNTL
        // 0x01000004 (the source, equal to the key) with a key of 0.
        let mut v = vec![0u8; 0x2000];
        let put = |v: &mut [u8], x: usize, y: usize, c: u32| {
            let a = (y * 16 + x) * 4;
            v[a..a + 4].copy_from_slice(&c.to_le_bytes());
        };
        put(&mut v, 0, 0, 0x00FF_0000);
        put(&mut v, 1, 0, 0);
        put(&mut v, 0, 1, 0x0000_00FF);
        for x in 8..10 {
            for y in 0..2 {
                put(&mut v, x, y, 0x0012_3456);
            }
        }
        let gmc = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4;
        let d = [gmc, 0x0100_0004, 0, !0, 0, 8 << 16, 2 << 16 | 2];
        let mut n = 0;
        assert!(packet(0x9C, &d, &defaults(), &mut v, &mut n));
        assert_eq!(px(&v, 8, 0), 0x00FF_0000);
        assert_eq!(px(&v, 9, 0), 0x0012_3456, "the key colour is left out");
        assert_eq!(px(&v, 8, 1), 0x0000_00FF);
        assert_eq!(n, 2, "two pixels differ from the key");
    }

    /// The Radeon's scissor stops before its bottom-right: ATI's Mac OS 9
    /// driver sends a picture 3 pixels wide as rows of 4 with the
    /// scissor's right at 2 + 3 = 5, and the filler pixel stays off the
    /// screen (the Rage 128's scissor takes in its right edge).
    #[test]
    fn the_radeons_scissor_leaves_out_its_bottom_right_edge() {
        let mut v = vec![0u8; 0x2000];
        // GMC as captured: the destination's pitch/offset and a scissor,
        // no brush, 32 bits, colour host data.
        let gmc = 0x53CC_36FA;
        let fill = |radeon: bool, v: &mut Vec<u8>| {
            v.fill(0);
            let (d0, defaults) = if radeon {
                // 64 bytes a row (one unit of 64), at GPU address 0.
                let d = Defaults {
                    radeon_fb: Some(0),
                    offset: 1 << 22,
                    sc_bottom_right: 0x1FFF_1FFF,
                    ..defaults()
                };
                (1 << 22, d)
            } else {
                (2 << 21, defaults())
            };
            let d = [
                gmc,
                d0,
                2,
                8 << 16 | 5,
                0,
                0,
                1 << 16 | 2,
                1 << 16 | 4,
                4,
                0x11,
                0x22,
                0x33,
                0xBAD,
            ];
            let mut n = 0;
            assert!(packet(0x94, &d, &defaults, v, &mut n));
        };
        fill(true, &mut v);
        assert_ne!(px(&v, 4, 1), 0, "the picture's last column");
        assert_eq!(px(&v, 5, 1), 0, "the filler is clipped");
        fill(false, &mut v);
        assert_ne!(px(&v, 5, 1), 0, "the Rage 128 draws its right edge");
    }

    #[test]
    fn scale_converts_yuv_and_doubles_the_picture_with_clipping() {
        let mut v = vec![0u8; 0x2000];
        let mut n = 0;
        // A 2x2 source at 0x1000, U Y0 V Y1, pitch 8 pixels (16 bytes):
        // white and black above, two reds below.
        v[0x1000..0x1004].copy_from_slice(&[128, 235, 128, 16]);
        v[0x1010..0x1014].copy_from_slice(&[90, 81, 240, 81]);
        let gmc = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4;
        let scale = |x: u32, y: u32, format: u32| {
            [
                gmc,
                0x100,
                0x100,
                0,
                format,
                0x1000,
                1,
                0,
                0x8000,
                0x8000,
                x << 16 | y,
                4 << 16 | 4,
            ]
        };
        assert!(packet(0x96, &scale(4, 2, 12), &defaults(), &mut v, &mut n));
        assert_eq!(n, 16);
        let row = |v: &[u8], y| (4..8).map(|x| px(v, x, y)).collect::<Vec<_>>();
        let (w, k, red) = (0xFF_FFFF, 0, 0xFF_0000);
        assert_eq!(row(&v, 2), [w, w, k, k]);
        assert_eq!(row(&v, 3), [w, w, k, k]);
        assert_eq!(row(&v, 4), [red; 4]);
        assert_eq!(row(&v, 5), [red; 4]);
        assert_eq!((px(&v, 3, 2), px(&v, 8, 2), px(&v, 4, 6)), (0, 0, 0));
        // Hanging off the bottom-right corner: only what is on the screen.
        let mut n = 0;
        packet(0x96, &scale(14, 6, 12), &defaults(), &mut v, &mut n);
        assert_eq!((n, px(&v, 15, 7)), (4, w));
        // A source format not handled (8 bits) is refused.
        assert!(!packet(0x96, &scale(0, 0, 2), &defaults(), &mut v, &mut n));
        // The colour conversions round-trip at full intensity.
        for f in [3, 4, 6] {
            assert_eq!(to_rgb(f, from_rgb(f, [255, 0, 255])), [255, 0, 255]);
        }
    }

    #[test]
    fn paint_and_paint_multi_fill_with_the_brush_and_clip() {
        let mut v = vec![0u8; 16 * 8 * 4];
        let mut n = 0;
        // PAINT from (2,1) to (5,3), exclusive: y<<16|x.
        assert!(packet(
            0x91,
            &[gmc(0xF0), 0x00AB_CDEF, 1 << 16 | 2, 3 << 16 | 5],
            &defaults(),
            &mut v,
            &mut n
        ));
        assert_eq!(n, 6);
        assert_eq!(
            (px(&v, 2, 1), px(&v, 4, 2), px(&v, 5, 2), px(&v, 2, 3)),
            (0xAB_CDEF, 0xAB_CDEF, 0, 0)
        );
        // PAINT_MULTI: two rectangles, one partly off the screen.
        packet(
            0x9A,
            &[gmc(0xF0), 7, 0, 1 << 16 | 1, 14 << 16 | 6, 4 << 16 | 4],
            &defaults(),
            &mut v,
            &mut n,
        );
        assert_eq!((px(&v, 0, 0), px(&v, 15, 7), px(&v, 14, 6)), (7, 7, 7));
        // XOR (ROP 0x5A: pattern XOR destination) inverts what is there.
        packet(
            0x91,
            &[gmc(0x5A), 0xFF, 0, 1 << 16 | 1],
            &defaults(),
            &mut v,
            &mut n,
        );
        assert_eq!(px(&v, 0, 0), 7 ^ 0xFF);
    }

    #[test]
    fn the_drag_outline_inverts_through_a_pattern_and_undoes_itself() {
        // The driver's packet: brush type 1 (white, 50% grey pattern), ROP
        // 0x55 (invert the destination), GMC bit 31 adding the brush origin.
        let mut v = vec![0u8; 16 * 8 * 4];
        for (k, b) in v.iter_mut().enumerate() {
            *b = k as u8;
        }
        let before = v.clone();
        let mut n = 0;
        let g = 0xF255_0610;
        let pkt = [g, 0x00FF_FFFF, 0xAA55_AA55, 0xAA55_AA55, 0, 0, 2 << 16 | 4];
        assert!(packet(0x91, &pkt, &defaults(), &mut v, &mut n));
        assert_eq!(n, 4, "half of the 4x2 rectangle");
        assert_ne!(v, before);
        packet(0x91, &pkt, &defaults(), &mut v, &mut n);
        assert_eq!(v, before, "drawn twice, gone");
    }

    #[test]
    fn a_scissor_in_the_packet_limits_the_drawing() {
        let mut v = vec![0u8; 16 * 8 * 4];
        let mut n = 0;
        // Bit 3: scissor top-left (y<<16|x) and bottom-right, inclusive.
        let g = gmc(0xF0) | 8;
        packet(
            0x91,
            &[g, 1 << 16 | 1, 2 << 16 | 2, 9, 0, 8 << 16 | 16],
            &defaults(),
            &mut v,
            &mut n,
        );
        assert_eq!(n, 4, "a 2x2 window");
        assert_eq!((px(&v, 1, 1), px(&v, 2, 2), px(&v, 3, 2)), (9, 9, 0));
    }

    #[test]
    fn host_data_lands_pixel_by_pixel_in_each_format() {
        // 32 bits: one pixel a dword.
        let mut v = vec![0u8; 16 * 8 * 4];
        let mut n = 0;
        let g = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4 | 3 << 24;
        packet(
            0x94,
            &[g, 0, 0, 2 << 16 | 3, 2 << 16 | 2, 4, 1, 2, 3, 4],
            &defaults(),
            &mut v,
            &mut n,
        );
        assert_eq!(
            (px(&v, 3, 2), px(&v, 4, 2), px(&v, 3, 3), px(&v, 4, 3)),
            (1, 2, 3, 4)
        );
        // Big-endian host data (the Mac OS driver's): white is FFFFFF00.
        let be = Defaults {
            host_big_endian: true,
            ..defaults()
        };
        packet(
            0x94,
            &[g, 0, 0, 0, 1 << 16 | 1, 1, 0xFFFF_FF00],
            &be,
            &mut v,
            &mut n,
        );
        assert_eq!(px(&v, 0, 0), 0x00FF_FFFF);
        // 1-5-5-5: two pixels a dword, the first in the low half; video RAM
        // little-endian.
        let mut v = vec![0u8; 64];
        let d = Defaults {
            offset: 0,
            pitch8: 2,
            sc_bottom_right: 2 << 16 | 16,
            ..defaults()
        };
        let g = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 3 << 8 | 15 << 4;
        packet(
            0x94,
            &[g, 0, 0, 0, 1 << 16 | 3, 2, 0x7C00_001F, 0x0000_03E0],
            &d,
            &mut v,
            &mut n,
        );
        assert_eq!(v[0..6], [0x1F, 0x00, 0x00, 0x7C, 0xE0, 0x03]);
        // Big-endian: each 16-bit pixel byte-swapped, the first still in
        // the low half (the bytes as the processor stored them: 7F FF 00 1F).
        let be = Defaults {
            host_big_endian: true,
            ..d
        };
        packet(
            0x94,
            &[g, 0, 0, 0, 1 << 16 | 2, 1, 0x1F00_FF7F],
            &be,
            &mut v,
            &mut n,
        );
        assert_eq!(v[0..4], [0xFF, 0x7F, 0x1F, 0x00]);
        // One bit a pixel, most significant first: set bits in the
        // foreground colour, clear bits in the background.
        let mut v = vec![0u8; 16 * 8 * 4];
        let g = 0x7000_0000 | 0xCC << 16 | 6 << 8 | 15 << 4;
        packet(
            0x94,
            &[g, 5, 6, 0, 1 << 16 | 4, 1, 0b1010_0000],
            &defaults(),
            &mut v,
            &mut n,
        );
        assert_eq!(
            (px(&v, 0, 0), px(&v, 1, 0), px(&v, 2, 0), px(&v, 3, 0)),
            (5, 6, 5, 6)
        );
    }

    #[test]
    fn bitblt_multi_copies_overlapping_rectangles() {
        let mut v = vec![0u8; 16 * 8 * 4];
        for x in 0..4u32 {
            v[(x * 4) as usize] = x as u8 + 1;
        }
        let mut n = 0;
        let g = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4 | 2 << 24;
        // Copy (0,0) 4x1 to (2,0): overlapping to the right.
        assert!(packet(
            0x9B,
            &[g, 0, 2 << 16, 4 << 16 | 1],
            &defaults(),
            &mut v,
            &mut n
        ));
        let row: Vec<u32> = (0..6).map(|x| px(&v, x, 0)).collect();
        assert_eq!(row, [1, 2, 1, 2, 3, 4]);
        // BITBLT, x<<16|y: row 0's first two pixels down one row, right one.
        assert!(packet(
            0x92,
            &[g, 0, 1 << 16 | 1, 2 << 16 | 1],
            &defaults(),
            &mut v,
            &mut n
        ));
        assert_eq!((px(&v, 1, 1), px(&v, 2, 1), px(&v, 3, 1)), (1, 2, 0));
    }

    /// What a packet may touch is known before it runs: a fill's rows
    /// inside the clip, a copy's rows and its source, and nothing known of
    /// the scaler.
    #[test]
    fn a_packets_reach_is_known_before_it_runs() {
        let d = defaults();
        let row = 16 * 4;
        let g = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4 | 2 << 24;
        // Copy (0,0) 4x1 to (2,3).
        let blt = [g, 0, 2 << 16 | 3, 4 << 16 | 1];
        let spans = touches(0x92, &blt, &d).expect("known");
        let mut v = vec![0u8; 16 * 8 * 4];
        let mut n = 0;
        let (_, written) = packet_written(0x92, &blt, &d, &mut v, &mut n);
        let (lo, hi) = written.expect("it drew");
        assert!(spans.iter().any(|&(a, b)| a <= lo && hi <= b), "{spans:?}");
        // The destination's row 3 and the source's four pixels, no more.
        assert!(spans.contains(&(0, 16)), "{spans:?}");
        assert!(spans
            .iter()
            .all(|&(a, b)| b <= 16 || a >= 3 * row && b <= 4 * row));
        // A fill of rows 2 and 3.
        let fill = [gmc(0xF0), 0xFF, 1 << 16 | 2, 3 << 16 | 2];
        let spans = touches(0x9A, &fill, &d).expect("known");
        assert!(!spans.is_empty());
        assert!(
            spans.iter().all(|&(a, b)| a >= 2 * row && b <= 4 * row),
            "{spans:?}"
        );
        // A source above the surface, and the scaler: anything.
        let above = [g, 0xFFFF, 2 << 16 | 3, 4 << 16 | 1];
        assert_eq!(touches(0x92, &above, &d), None);
        assert_eq!(touches(0x96, &[g], &d), None);
    }

    /// [`GpuOp`]s carried out byte by byte, as a GPU holding video RAM
    /// would.
    fn apply(ops: &[GpuOp], v: &mut [u8]) {
        for op in ops {
            match *op {
                GpuOp::Fill {
                    offset,
                    pitch,
                    bytes,
                    rect,
                    value,
                } => {
                    for y in rect[1]..rect[3] {
                        for x in rect[0]..rect[2] {
                            let a = offset + y as usize * pitch + x as usize * bytes;
                            v[a..a + bytes].copy_from_slice(&value.to_le_bytes()[..bytes]);
                        }
                    }
                }
                GpuOp::Put {
                    offset,
                    pitch,
                    bytes,
                    rect,
                    ref pixels,
                } => {
                    let w = (rect[2] - rect[0]) as usize;
                    for y in rect[1]..rect[3] {
                        for x in rect[0]..rect[2] {
                            let i = (y - rect[1]) as usize * w + (x - rect[0]) as usize;
                            let a = offset + y as usize * pitch + x as usize * bytes;
                            v[a..a + bytes].copy_from_slice(&pixels[i].to_le_bytes()[..bytes]);
                        }
                    }
                }
                GpuOp::Copy {
                    src,
                    dst,
                    bytes,
                    from,
                    rect,
                } => {
                    let old = v.to_vec();
                    for y in 0..rect[3] - rect[1] {
                        for x in 0..rect[2] - rect[0] {
                            let s = src.0
                                + (from[1] + y) as usize * src.1
                                + (from[0] + x) as usize * bytes;
                            let d = dst.0
                                + (rect[1] + y) as usize * dst.1
                                + (rect[0] + x) as usize * bytes;
                            v[d..d + bytes].copy_from_slice(&old[s..s + bytes]);
                        }
                    }
                }
            }
        }
    }

    /// Fills and copies the GPU can take give the bytes the engine gives,
    /// clipped and overlapping alike; patterns, the compare, a partial
    /// write mask and other raster operations are left to the engine.
    #[test]
    fn plain_fills_and_copies_are_planned_for_the_gpu() {
        let mut start = vec![0u8; 16 * 8 * 4];
        for (i, b) in start.iter_mut().enumerate() {
            *b = (i * 7) as u8;
        }
        let copy = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4;
        let mono = 0x7000_0000 | 0xCC << 16 | 6 << 8 | 15 << 4;
        let cases: [(u32, Vec<u32>); 7] = [
            // HOSTDATA_BLT of colour: fg, bg, y<<16|x, h<<16|w, count,
            // data; 3x2 at (14,6), cut at the right.
            (
                0x94,
                vec![copy, 0, 0, 6 << 16 | 14, 2 << 16 | 3, 6, 1, 2, 3, 4, 5, 6],
            ),
            // One bit a pixel with a background, 8x2 at (2,1).
            (
                0x94,
                vec![
                    mono,
                    0x00FF_0000,
                    0x0000_00FF,
                    1 << 16 | 2,
                    2 << 16 | 8,
                    1,
                    0x0000_3CA5,
                ],
            ),
            // PAINT_MULTI: two rectangles, the second past the clip.
            (
                0x9A,
                vec![
                    gmc(0xF0),
                    0x00AB_CDEF,
                    1 << 16 | 2,
                    3 << 16 | 2,
                    12 << 16 | 6,
                    9 << 16 | 9,
                ],
            ),
            // PAINT, y1<<16|x1, y2<<16|x2, whiteness.
            (0x91, vec![gmc(0xFF), 0, 1 << 16 | 1, 4 << 16 | 5]),
            // BITBLT overlapping itself: (0,0) 6x4 to (2,1).
            (0x92, vec![copy, 0, 2 << 16 | 1, 6 << 16 | 4]),
            // BITBLT_MULTI, the second triple's destination cut at the right.
            (
                0x9B,
                vec![
                    copy,
                    1 << 16,
                    8 << 16 | 4,
                    3 << 16 | 2,
                    0,
                    14 << 16 | 6,
                    5 << 16 | 2,
                ],
            ),
            // PAINT_MULTI of blackness.
            (0x9A, vec![gmc(0x00), 0x1234, 0, 16 << 16 | 8]),
        ];
        for (op, d) in cases {
            let (ops, pixels) = gpu_plan(op, &d, &defaults()).expect("plain");
            let mut cpu = start.clone();
            let mut n = 0;
            assert!(packet(op, &d, &defaults(), &mut cpu, &mut n));
            let mut gpu = start.clone();
            apply(&ops, &mut gpu);
            assert!(cpu == gpu, "packet {op:#X} {d:X?}: {ops:?}");
            assert_eq!(pixels, n, "packet {op:#X}");
        }
        // Left to the engine.
        let pattern = 0x7000_0000 | 0xF0 << 16 | 3 << 12 | 6 << 8;
        assert!(gpu_plan(0x9A, &[pattern, 0, !0, 1, 2, 0, 1 << 16 | 1], &defaults()).is_none());
        assert!(gpu_plan(0x9A, &[gmc(0x5A), 1, 0, 1 << 16 | 1], &defaults()).is_none());
        let mut compare = defaults();
        compare.compare.cntl = 4 << 8;
        assert!(gpu_plan(0x9A, &[gmc(0xF0), 1, 0, 1 << 16 | 1], &compare).is_none());
        let mut mask = defaults();
        mask.write_mask = 0x00FF_FFFF;
        assert!(gpu_plan(0x9A, &[gmc(0xF0), 1, 0, 1 << 16 | 1], &mask).is_none());
        assert!(gpu_plan(0x92, &[copy, 0xFFFF, 0, 1 << 16 | 1], &defaults()).is_none());
        // One-bit data that leaves the clear bits alone.
        let leave = mono | 1 << 12;
        assert!(gpu_plan(0x94, &[leave, 1, 0, 0, 1 << 16 | 8, 1, 0xA5], &defaults()).is_none());
    }

    /// Several rectangles in one BITBLT_MULTI, each x<<16|y like BITBLT,
    /// clipped to the destination scissor; a trailing incomplete triple is
    /// ignored.
    #[test]
    fn bitblt_multi_runs_every_triple_and_clips_each() {
        let mut v = vec![0u8; 16 * 8 * 4];
        for y in 0..8 {
            for x in 0..16 {
                let a = (y * 16 + x) * 4;
                v[a] = (y * 16 + x) as u8;
            }
        }
        let src = v.clone();
        let mut n = 0;
        let g = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4 | 2 << 24;
        assert!(packet(
            0x9B,
            &[
                g,
                // (0,0) 2x2 to (10,4).
                0,
                10 << 16 | 4,
                2 << 16 | 2,
                // (4,0) 3x1 to (14,7): only (14,7) and (15,7) are on screen.
                4 << 16,
                14 << 16 | 7,
                3 << 16 | 1,
                // An incomplete triple.
                1 << 16 | 1,
                3 << 16 | 3,
            ],
            &defaults(),
            &mut v,
            &mut n
        ));
        assert_eq!(n, 4 + 2, "the second rectangle clipped to 2 pixels");
        let at = |v: &[u8], x: usize, y: usize| px(v, x, y) & 0xFF;
        assert_eq!(
            (at(&v, 10, 4), at(&v, 11, 4), at(&v, 10, 5), at(&v, 11, 5)),
            (0, 1, 16, 17)
        );
        assert_eq!((at(&v, 14, 7), at(&v, 15, 7)), (4, 5));
        assert_eq!(
            at(&v, 3, 3),
            at(&src, 3, 3),
            "the incomplete triple did nothing"
        );
        // 16 bits a pixel: the same copy moves two bytes a pixel.
        let mut v = vec![0u8; 16 * 8 * 2];
        v[..4].copy_from_slice(&[0x34, 0x12, 0x78, 0x56]);
        let g16 = (g & !0xF00) | 4 << 8;
        packet(
            0x9B,
            &[g16, 0, 3 << 16 | 1, 2 << 16 | 1],
            &defaults(),
            &mut v,
            &mut n,
        );
        let a = (16 + 3) * 2;
        assert_eq!(v[a..a + 4], [0x34, 0x12, 0x78, 0x56]);
    }

    /// The 8x8 one-bit brush: row 0 is the low byte of the first pattern
    /// dword, rows 4-7 the second dword; in each row bit 0 is the leftmost
    /// pixel. The pattern repeats every 8 pixels and is anchored at the
    /// brush origin (`GMC_LD_BRUSH_Y_X`).
    #[test]
    fn brush_pattern_bits_run_lsb_first_from_row_zero() {
        // Brush type 0 (background and foreground), copy the pattern.
        let g = 0x7000_0000 | 0xF0 << 16 | 3 << 12 | 6 << 8;
        // Row 0: 0x01 (x = 0), row 1: 0x80 (x = 7), row 2: 0x03, row 3: 0,
        // row 4: 0x10 (x = 4), rows 5-7: 0xFF.
        let (a, b) = (0x0003_8001u32, 0xFFFF_FF10u32);
        let mut v = vec![0u8; 16 * 8 * 4];
        let mut n = 0;
        packet(
            0x91,
            &[g, 0xB, 0xF, a, b, 0, 8 << 16 | 16],
            &defaults(),
            &mut v,
            &mut n,
        );
        let row = |v: &[u8], y: usize| -> String {
            (0..16)
                .map(|x| if px(v, x, y) == 0xF { '#' } else { '.' })
                .collect()
        };
        assert_eq!(row(&v, 0), "#.......#.......");
        assert_eq!(row(&v, 1), ".......#.......#");
        assert_eq!(row(&v, 2), "##......##......");
        assert_eq!(row(&v, 3), "................");
        assert_eq!(row(&v, 4), "....#.......#...");
        assert_eq!(row(&v, 7), "################");
        assert_eq!(px(&v, 1, 0), 0xB, "clear bits in the background colour");
        // The same brush anchored at (3, 1): pixel (3, 1) takes row 0 bit 0.
        let mut v = vec![0u8; 16 * 8 * 4];
        packet(
            0x91,
            &[g | 1 << 31, 0xB, 0xF, a, b, 1 << 16 | 3, 0, 8 << 16 | 16],
            &defaults(),
            &mut v,
            &mut n,
        );
        assert_eq!(row(&v, 1), "...#.......#....");
        assert_eq!(row(&v, 2), "..#.......#.....");
        // Type 1 (foreground, leave alone): clear bits keep the destination.
        let mut v = vec![0x22u8; 16 * 8 * 4];
        let g1 = (g & !0xF0) | 1 << 4;
        packet(
            0x91,
            &[g1, 0xF, a, b, 0, 8 << 16 | 16],
            &defaults(),
            &mut v,
            &mut n,
        );
        assert_eq!(row(&v, 0), "#.......#.......");
        assert_eq!(px(&v, 1, 0), 0x2222_2222, "left alone");
    }

    /// The brush types the engine does not model (the 1x8, 32x1 and 32x32
    /// one-bit brushes, the colour brushes) carry data of other sizes: the
    /// packet is refused, not drawn wrongly, and the caller logs it.
    #[test]
    fn the_colour_compare_and_the_write_mask_limit_a_fill() {
        let mut v = vec![0u8; 16 * 8 * 4];
        let mut n = 0;
        // Red at even columns of row 0, black elsewhere.
        for x in (0..16).step_by(2) {
            v[x * 4..x * 4 + 4].copy_from_slice(&0x00FF_0000u32.to_le_bytes());
        }
        let paint = [gmc(0xF0), 0x1234_5678, 0, 1 << 16 | 16];
        // Function 4: only where the destination equals the colour, under
        // the compare mask (the top byte is not compared).
        let mut d = defaults();
        d.compare = Compare {
            cntl: 4 << 8,
            dst: 0xAAFF_0000,
            mask: 0x00FF_FFFF,
        };
        assert!(packet(0x91, &paint, &d, &mut v, &mut n));
        assert_eq!(px(&v, 0, 0), 0x1234_5678);
        assert_eq!(px(&v, 1, 0), 0);
        assert_eq!(n, 8);
        // Function 5: only where it differs; the write mask keeps the top
        // byte of what was there.
        d.compare.cntl = 5 << 8;
        d.compare.dst = 0;
        d.write_mask = 0x00FF_FFFF;
        let paint = [gmc(0xF0), 0x00AB_CDEF, 0, 1 << 16 | 16];
        assert!(packet(0x91, &paint, &d, &mut v, &mut n));
        assert_eq!(px(&v, 0, 0), 0x12AB_CDEF);
        assert_eq!(px(&v, 1, 0), 0);
        // Function 1 never draws.
        d.compare.cntl = 1 << 8;
        assert!(packet(
            0x91,
            &[gmc(0xF0), 0x55, 0, 1 << 16 | 16],
            &d,
            &mut v,
            &mut n
        ));
        assert_eq!(px(&v, 0, 0), 0x12AB_CDEF);
        assert_eq!(n, 16);
    }

    #[test]
    fn unknown_brush_types_are_refused() {
        let mut v = vec![0u8; 16 * 8 * 4];
        let mut n = 0;
        for brush in [2, 4, 8, 10, 12] {
            let g = 0x7000_0000 | 0xF0 << 16 | 3 << 12 | 6 << 8 | brush << 4;
            assert!(
                !packet(0x91, &[g, 1, 2, 3, 4], &defaults(), &mut v, &mut n),
                "brush type {brush}"
            );
        }
        assert_eq!(n, 0);
        assert!(v.iter().all(|&b| b == 0));
        // No brush and the solid brush still draw.
        let g = gmc(0xF0);
        assert!(packet(
            0x91,
            &[g, 5, 0, 1 << 16 | 1],
            &defaults(),
            &mut v,
            &mut n
        ));
        let g = (gmc(0xCC) & !0xF0) | 15 << 4;
        assert!(packet(
            0x92,
            &[g, 0, 1 << 16, 1 << 16 | 1],
            &defaults(),
            &mut v,
            &mut n
        ));
        assert_eq!(px(&v, 1, 0), 5);
    }

    #[test]
    fn rop3_covers_the_sixteen_two_operand_cases() {
        assert_eq!(
            rop3(0x66, 0, 0b1100, 0b1010),
            0b0110,
            "source XOR destination"
        );
        assert_eq!(rop3(0x88, 0, 0b1100, 0b1010), 0b1000, "AND");
        assert_eq!(rop3(0xEE, 0, 0b1100, 0b1010), 0b1110, "OR");
        assert_eq!(rop3(0x55, 0, 0, 0b1010) & 0xF, 0b0101, "invert destination");
        assert_eq!(rop3(0x33, 0, 0b1100, 0) & 0xF, 0b0011, "NOT source");
    }
}
