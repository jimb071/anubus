//! Colour framebuffers: 1/2/4/8-bit indexed pixels through a colour lookup
//! table (CLUT) and 16-bit / 24-bit direct RGB, converted to the host's
//! 0x00RRGGBB words.
//!
//! Layouts follow the Macintosh video conventions: indexed pixels are packed
//! most-significant bits first, 16-bit pixels are big-endian 1-5-5-5
//! (`xRRRRRGGGGGBBBBB`), and "24-bit" pixels occupy four bytes (`00 RR GG BB`).
//! Rows are padded to a multiple of four bytes.

/// Pixel depths a colour display supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Bpp1,
    Bpp2,
    Bpp4,
    Bpp8,
    Bpp16,
    Bpp24,
}

impl Depth {
    pub const ALL: [Depth; 6] = [
        Depth::Bpp1,
        Depth::Bpp2,
        Depth::Bpp4,
        Depth::Bpp8,
        Depth::Bpp16,
        Depth::Bpp24,
    ];

    /// Bits of storage per pixel (24-bit colour is stored in 32).
    pub const fn storage_bits(self) -> u32 {
        match self {
            Depth::Bpp1 => 1,
            Depth::Bpp2 => 2,
            Depth::Bpp4 => 4,
            Depth::Bpp8 => 8,
            Depth::Bpp16 => 16,
            Depth::Bpp24 => 32,
        }
    }

    pub const fn indexed(self) -> bool {
        matches!(self, Depth::Bpp1 | Depth::Bpp2 | Depth::Bpp4 | Depth::Bpp8)
    }

    pub fn from_bits(bits: u32) -> Option<Depth> {
        Some(match bits {
            1 => Depth::Bpp1,
            2 => Depth::Bpp2,
            4 => Depth::Bpp4,
            8 => Depth::Bpp8,
            16 => Depth::Bpp16,
            24 | 32 => Depth::Bpp24,
            _ => return None,
        })
    }
}

/// The resolutions of the Macintosh colour displays.
pub const MODES: [(u32, u32); 9] = [
    (512, 384),
    (640, 480),
    (832, 624),
    (1024, 768),
    // The large modes (declared by the virtual video card only when its VRAM
    // holds them): 1280x1024, 1080p, 1440p, ultrawide 21:9 and 32:9.
    (1280, 1024),
    (1920, 1080),
    (2560, 1440),
    (3440, 1440),
    (5120, 1440),
];

/// Number of resolutions the original card declared (IDs rotated so that $80
/// is 640x480 at 1 bit); resolutions from this index on use plain IDs.
pub const CLASSIC_MODES: usize = 4;

/// The Slot Manager video mode ID (sResource ID) of resolution index `ri` at
/// depth index `di` (`Depth::ALL` order): `$80 + (ri * 6 + di + 18) % 24` for
/// the first four resolutions, `$80 + ri * 6 + di` for the large ones.
pub fn mode_id(ri: usize, di: usize) -> u8 {
    if ri < CLASSIC_MODES {
        0x80 + ((ri * 6 + di + 18) % 24) as u8
    } else {
        0x80 + (ri * 6 + di) as u8
    }
}

/// The resolution index and depth index of a mode ID, if it is one.
pub fn mode_from_id(id: u8) -> Option<(usize, usize)> {
    let n = usize::from(id).checked_sub(0x80)?;
    if n < CLASSIC_MODES * 6 {
        let k = (n + 6) % 24;
        Some((k / 6, k % 6))
    } else if n < MODES.len() * 6 {
        Some((n / 6, n % 6))
    } else {
        None
    }
}

/// Bytes per row, padded to a multiple of four.
pub fn row_bytes(width: u32, depth: Depth) -> usize {
    ((width as usize * depth.storage_bits() as usize).div_ceil(8)).next_multiple_of(4)
}

/// QuickDraw keeps the top two bits of a pixel map's `rowBytes` for flags, so
/// a row is shorter than this many bytes.
pub const MAX_ROW_BYTES: usize = 0x4000;

/// The widest screens System 7 starts on in direct colour. Beyond them the
/// start-up ends in "stack collision with heap" (QuickDraw's per-row work
/// space on the stack grows with the width): seen with System 7.0.1 and
/// 7.5.3 on the Quadra 700 at 4800 and 5120 pixels in thousands of colours
/// and at 3840 in millions, while 4096 and 4400 (thousands) and 3440
/// (millions) start. A 5120-pixel screen therefore stops at 256 colours.
pub const MAX_WIDTH_THOUSANDS: u32 = 4096;
pub const MAX_WIDTH_MILLIONS: u32 = 3440;

/// Whether the Mac OS can use a screen `width` pixels wide at `depth`: the
/// row fits QuickDraw's `rowBytes` and, in direct colour, the width is one
/// the system starts on.
pub fn row_fits(width: u32, depth: Depth) -> bool {
    row_bytes(width, depth) < MAX_ROW_BYTES
        && match depth {
            Depth::Bpp16 => width <= MAX_WIDTH_THOUSANDS,
            Depth::Bpp24 => width <= MAX_WIDTH_MILLIONS,
            _ => true,
        }
}

/// The deepest pixel format QuickDraw can use at this width.
pub fn deepest_for_width(width: u32) -> Option<Depth> {
    Depth::ALL
        .iter()
        .rev()
        .copied()
        .find(|&d| row_fits(width, d))
}

/// The largest screen a video card can be given.
pub const MAX_SCREEN: (u32, u32) = (5120, 1440);

/// Screen sizes offered for a video card (any size up to [`MAX_SCREEN`] with
/// an even width works): the classic Macintosh sizes, common monitors and the
/// wide ones.
pub const SCREEN_SIZES: [(u32, u32); 18] = [
    (512, 384),
    (640, 480),
    (800, 600),
    (832, 624),
    (1024, 768),
    (1152, 870),
    (1280, 720),
    (1280, 1024),
    (1600, 1200),
    (1920, 1080),
    (1920, 1200),
    (2560, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 1080),
    (3840, 1440),
    (3840, 1600),
    (5120, 1440),
];

/// Whether a card can show a screen of this size.
pub fn screen_size_ok(width: u32, height: u32) -> bool {
    (320..=MAX_SCREEN.0).contains(&width)
        && (200..=MAX_SCREEN.1.max(1600)).contains(&height)
        && width.is_multiple_of(2)
}

/// Video RAM in KB for a card whose screen is `width`x`height`: enough for
/// the deepest format QuickDraw can use at that width, in 1 to 32 MB steps.
pub fn native_vram_kb(width: u32, height: u32) -> u32 {
    let bits = deepest_for_width(width).map_or(8, |d| d.storage_bits());
    card_vram_kb(width, height, if bits == 32 { 24 } else { bits })
}

/// Video RAM a mode needs.
pub fn vram_required(width: u32, height: u32, depth: Depth) -> usize {
    row_bytes(width, depth) * height as usize
}

/// The smallest card VRAM (in KB, 1, 2, 4, 8, 16 or 32 MB steps from 1 MB) that holds
/// `width`x`height` at `bits` per pixel; 32 MB at most.
pub fn card_vram_kb(width: u32, height: u32, bits: u32) -> u32 {
    let depth = Depth::from_bits(bits).unwrap_or(Depth::Bpp1);
    let need = vram_required(width, height, depth);
    [1024u32, 2048, 4096, 8192, 16384, 32768]
        .into_iter()
        .find(|kb| *kb as usize * 1024 >= need)
        .unwrap_or(32768)
}

/// The deepest pixel format a `vram_bytes` card can show at this resolution.
pub fn max_depth(width: u32, height: u32, vram_bytes: usize) -> Option<Depth> {
    Depth::ALL
        .iter()
        .rev()
        .copied()
        .find(|&d| vram_required(width, height, d) <= vram_bytes)
}

pub type Clut = [[u8; 3]; 256];

/// The Macintosh default palette for an indexed depth (entries past the
/// depth's colour count are black).
pub fn default_clut(depth: Depth) -> Clut {
    let mut c = [[0u8; 3]; 256];
    match depth {
        Depth::Bpp1 => c[0] = [255, 255, 255],
        Depth::Bpp2 => {
            c[0] = [255, 255, 255];
            c[1] = [0xAA, 0xAA, 0xAA];
            c[2] = [0x55, 0x55, 0x55];
        }
        Depth::Bpp4 => {
            let pal: [[u8; 3]; 16] = [
                [255, 255, 255],
                [255, 255, 0],
                [255, 102, 0],
                [221, 0, 0],
                [255, 0, 153],
                [51, 0, 153],
                [0, 0, 204],
                [0, 153, 255],
                [0, 170, 0],
                [0, 102, 0],
                [102, 51, 0],
                [153, 102, 51],
                [187, 187, 187],
                [136, 136, 136],
                [68, 68, 68],
                [0, 0, 0],
            ];
            c[..16].copy_from_slice(&pal);
        }
        Depth::Bpp8 => {
            // 215 colours of the 6x6x6 cube from white down (black excluded),
            // ten-step ramps of red, green, blue and gray, then black.
            const LEVEL: [u8; 6] = [0, 51, 102, 153, 204, 255];
            for (i, e) in c.iter_mut().enumerate().take(215) {
                let n = 215 - i;
                *e = [LEVEL[n / 36], LEVEL[n / 6 % 6], LEVEL[n % 6]];
            }
            const RAMP: [u8; 10] = [238, 221, 187, 170, 136, 119, 85, 68, 34, 17];
            for (k, &v) in RAMP.iter().enumerate() {
                c[215 + k] = [v, 0, 0];
                c[225 + k] = [0, v, 0];
                c[235 + k] = [0, 0, v];
                c[245 + k] = [v, v, v];
            }
            c[255] = [0, 0, 0];
        }
        _ => {}
    }
    c
}

/// A borrowed view of a colour framebuffer.
#[derive(Clone, Copy, Debug)]
pub struct ColorFrame<'a> {
    pub width: u32,
    pub height: u32,
    pub depth: Depth,
    /// Bytes per row.
    pub stride: usize,
    pub vram: &'a [u8],
    pub clut: &'a Clut,
}

fn expand5(v: u16) -> u32 {
    let v = u32::from(v & 31);
    (v << 3) | (v >> 2)
}

impl ColorFrame<'_> {
    /// Convert to 0x00RRGGBB words, row by row, `width * height` of them.
    pub fn to_xrgb(&self, out: &mut Vec<u32>) {
        out.clear();
        out.reserve(self.width as usize * self.height as usize);
        let rgb = |c: [u8; 3]| u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]);
        for y in 0..self.height as usize {
            let row = self.vram.get(y * self.stride..).unwrap_or(&[]);
            for x in 0..self.width as usize {
                let px = match self.depth {
                    d if d.indexed() => {
                        let bits = d.storage_bits() as usize;
                        let byte = row.get(x * bits / 8).copied().unwrap_or(0);
                        let shift = 8 - bits - (x * bits) % 8;
                        let idx = usize::from(byte >> shift) & ((1 << bits) - 1);
                        rgb(self.clut[idx])
                    }
                    Depth::Bpp16 => {
                        let v = row
                            .get(x * 2..x * 2 + 2)
                            .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
                        expand5(v >> 10) << 16 | expand5(v >> 5) << 8 | expand5(v)
                    }
                    _ => row.get(x * 4 + 1..x * 4 + 4).map_or(0, |b| {
                        u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2])
                    }),
                };
                out.push(px);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame<'a>(w: u32, h: u32, depth: Depth, vram: &'a [u8], clut: &'a Clut) -> ColorFrame<'a> {
        ColorFrame {
            width: w,
            height: h,
            depth,
            stride: row_bytes(w, depth),
            vram,
            clut,
        }
    }

    #[test]
    fn row_sizes_and_vram_needs() {
        assert_eq!(row_bytes(640, Depth::Bpp8), 640);
        assert_eq!(row_bytes(640, Depth::Bpp1), 80);
        assert_eq!(row_bytes(10, Depth::Bpp1), 4, "padded to four bytes");
        assert_eq!(row_bytes(640, Depth::Bpp16), 1280);
        assert_eq!(row_bytes(640, Depth::Bpp24), 2560);
        assert_eq!(vram_required(1024, 768, Depth::Bpp8), 786_432);
        // A 1 MB card: 8-bit at 1024x768, 16-bit only up to 832x624 (1.04 MB: no).
        assert_eq!(max_depth(1024, 768, 1 << 20), Some(Depth::Bpp8));
        assert_eq!(max_depth(640, 480, 1 << 20), Some(Depth::Bpp16));
        assert_eq!(max_depth(640, 480, 2 << 20), Some(Depth::Bpp24));
        assert_eq!(max_depth(1024, 768, 2 << 20), Some(Depth::Bpp16));
        assert_eq!(max_depth(1024, 768, 100_000), Some(Depth::Bpp1));
        assert_eq!(max_depth(1024, 768, 10), None);
        for (w, h) in &MODES[..CLASSIC_MODES] {
            assert!(vram_required(*w, *h, Depth::Bpp8) <= 1 << 20, "{w}x{h}");
        }
        assert_eq!(Depth::from_bits(24), Some(Depth::Bpp24));
        assert_eq!(Depth::from_bits(3), None);
    }

    #[test]
    fn mode_ids_are_unique_invertible_and_keep_the_classic_numbers() {
        let mut seen = std::collections::BTreeSet::new();
        for ri in 0..MODES.len() {
            for di in 0..6 {
                let id = mode_id(ri, di);
                assert!(seen.insert(id), "duplicate id {id:#x}");
                assert_eq!(mode_from_id(id), Some((ri, di)));
                assert!((0x80..0xFF).contains(&id));
            }
        }
        // 640x480 at 1 bit is the start-up mode $80; the old IDs did not move.
        assert_eq!(mode_id(1, 0), 0x80);
        assert_eq!(mode_id(2, 2), 0x80 + (12 + 2 + 18) % 24);
        assert_eq!(mode_id(4, 0), 0x98);
        assert_eq!(mode_from_id(0x7F), None);
        assert_eq!(mode_from_id(0x80 + (MODES.len() * 6) as u8), None);
    }

    #[test]
    fn the_large_modes_need_the_vram_they_say() {
        // 5120x1440 (32:9) at 8 bits needs 7.4 MB, at 24 bits 29.5 MB.
        assert_eq!(vram_required(5120, 1440, Depth::Bpp8), 7_372_800);
        assert_eq!(vram_required(5120, 1440, Depth::Bpp24), 29_491_200);
        assert_eq!(vram_required(3440, 1440, Depth::Bpp24), 19_814_400);
        assert_eq!(max_depth(1920, 1080, 4 << 20), Some(Depth::Bpp16));
        assert_eq!(max_depth(1920, 1080, 8 << 20), Some(Depth::Bpp24));
        assert_eq!(max_depth(2560, 1440, 4 << 20), Some(Depth::Bpp8));
        assert_eq!(max_depth(5120, 1440, 8 << 20), Some(Depth::Bpp8));
        assert_eq!(max_depth(5120, 1440, 4 << 20), Some(Depth::Bpp4));
    }

    #[test]
    fn indexed_depths_unpack_msb_first_through_the_clut() {
        let mut clut = [[0u8; 3]; 256];
        for (i, c) in clut.iter_mut().enumerate().take(16) {
            *c = [i as u8 * 16, 0, 255 - i as u8];
        }
        let mut out = Vec::new();
        // 1 bit: 0b1010_0000 at width 4.
        frame(4, 1, Depth::Bpp1, &[0b1010_0000, 0, 0, 0], &clut).to_xrgb(&mut out);
        let want: Vec<u32> = [1usize, 0, 1, 0]
            .iter()
            .map(|&i| u32::from(clut[i][0]) << 16 | u32::from(clut[i][2]))
            .collect();
        assert_eq!(out, want);
        // 2 bits: 0b00_01_10_11
        frame(4, 1, Depth::Bpp2, &[0b0001_1011, 0, 0, 0], &clut).to_xrgb(&mut out);
        let want: Vec<u32> = [0usize, 1, 2, 3]
            .iter()
            .map(|&i| u32::from(clut[i][0]) << 16 | u32::from(clut[i][2]))
            .collect();
        assert_eq!(out, want);
        // 4 bits: 0xAB, 0xC5
        frame(4, 1, Depth::Bpp4, &[0xAB, 0xC5, 0, 0], &clut).to_xrgb(&mut out);
        let want: Vec<u32> = [0xAusize, 0xB, 0xC, 0x5]
            .iter()
            .map(|&i| u32::from(clut[i][0]) << 16 | u32::from(clut[i][2]))
            .collect();
        assert_eq!(out, want);
        // 8 bits.
        let mut c8 = [[0u8; 3]; 256];
        c8[200] = [1, 2, 3];
        frame(2, 1, Depth::Bpp8, &[200, 0, 0, 0], &c8).to_xrgb(&mut out);
        assert_eq!(out, [0x01_02_03, 0]);
    }

    #[test]
    fn direct_color_16_and_24_bit() {
        let clut = [[0u8; 3]; 256];
        let mut out = Vec::new();
        // 1-5-5-5: pure red, pure green, pure blue, white.
        let px: [u16; 4] = [0x7C00, 0x03E0, 0x001F, 0x7FFF];
        let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_be_bytes()).collect();
        frame(4, 1, Depth::Bpp16, &bytes, &clut).to_xrgb(&mut out);
        assert_eq!(out, [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF]);
        // 32-bit storage of 24-bit colour: 00 RR GG BB.
        frame(
            2,
            1,
            Depth::Bpp24,
            &[0, 0x12, 0x34, 0x56, 0xFF, 0xAB, 0xCD, 0xEF],
            &clut,
        )
        .to_xrgb(&mut out);
        assert_eq!(out, [0x123456, 0xABCDEF]);
    }

    #[test]
    fn rows_use_their_stride_and_short_vram_reads_as_black() {
        let mut clut = [[0u8; 3]; 256];
        clut[1] = [255, 255, 255];
        let mut out = Vec::new();
        // 2x2 at 8 bit: stride 4.
        frame(2, 2, Depth::Bpp8, &[1, 0, 9, 9, 0, 1, 9, 9], &clut).to_xrgb(&mut out);
        assert_eq!(out, [0xFFFFFF, 0, 0, 0xFFFFFF]);
        // Truncated VRAM does not panic.
        frame(4, 4, Depth::Bpp8, &[1, 1], &clut).to_xrgb(&mut out);
        assert_eq!(out.len(), 16);
        assert_eq!(out[0], 0xFFFFFF);
        assert_eq!(out[15], 0);
    }

    #[test]
    fn default_palettes_have_the_mac_anchors() {
        let c8 = default_clut(Depth::Bpp8);
        assert_eq!(c8[0], [255, 255, 255], "index 0 is white");
        assert_eq!(c8[255], [0, 0, 0], "index 255 is black");
        assert_eq!(c8[214], [0, 0, 51]);
        assert_eq!(c8[215], [238, 0, 0]);
        assert_eq!(c8[254], [17, 17, 17]);
        let mut seen = std::collections::BTreeSet::new();
        for c in c8 {
            seen.insert(c);
        }
        assert_eq!(seen.len(), 256, "all distinct");
        assert_eq!(default_clut(Depth::Bpp1)[0], [255, 255, 255]);
        assert_eq!(default_clut(Depth::Bpp1)[1], [0, 0, 0]);
        assert_eq!(default_clut(Depth::Bpp4)[15], [0, 0, 0]);
        assert_eq!(default_clut(Depth::Bpp2)[3], [0, 0, 0]);
    }
}
