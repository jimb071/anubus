//! DAFB: the Quadra 700's on-board video controller. Registers at
//! `$F980_0000` (32-bit), frame buffer RAM at `$F900_0000`.
//!
//! Register map (offsets in the register window; written from the MAME
//! driver's description and the Quadra ROM's own use):
//!
//! | offset | register |
//! |---|---|
//! | `$000` | frame buffer base, bits 20-9 |
//! | `$004` | frame buffer base, bits 8-5 |
//! | `$008` | row stride in long words |
//! | `$01C` | monitor sense (write drives the lines, read returns them inverted) |
//! | `$024` | SCSI bus 1 control (bit 9 reads the SCSI data request line) |
//! | `$02C` | TEST / version (bits 9 and up: 1 on the Quadra 700 and 900, 3 for the DAFB II inside the Quadra 650/800's djMEMC) |
//! | `$100` | swatch mode |
//! | `$104` | interrupt enable (bit 0 = vertical blank) |
//! | `$108` | interrupt status (bit 0 = vertical blank) |
//! | `$10C` | write: clear the cursor scan-line interrupt (status bit 2) |
//! | `$114` | write: clear the vertical-blank interrupt |
//! | `$200` | RAMDAC palette index |
//! | `$210` | RAMDAC palette data (red, green, blue in turn) |
//! | `$220` | RAMDAC pixel mode: `(v & $1C)` 0=1, 8=2, $10=4, $18=8 bits (indexed through the palette), 4=16 bits (1-5-5-5) and $1C=24 bits (32-bit storage `00RRGGBB`) direct colour |
//!
//! Everything else is stored and read back.

use mac_core::colorfb::{Clut, ColorFrame, Depth};

/// Monitor codes (the 3 sense lines): 6 is the 640x480 13" RGB display.
pub const SENSE_13_RGB: u8 = 6;
pub const SENSE_NONE: u8 = 7;

fn blank_clut() -> Clut {
    [[0; 3]; 256]
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Dafb {
    pub vram: Vec<u8>,
    /// All register words (index = offset / 4), 0x400 bytes.
    regs: Vec<u32>,
    /// Frame buffer start inside the VRAM and its row stride in bytes.
    pub base: u32,
    pub stride: u32,
    /// Pixel mode: 0 = 1 bit ... 3 = 8 bits, 4 = 24 bits, 5 = 16 bits.
    pub mode: u8,
    /// The attached monitor's sense code.
    pub monitor_code: u8,
    pub int_enable: u32,
    pub int_status: u32,
    pub palette: Vec<[u8; 3]>,
    /// The palette as the frame helper indexes it: with fewer than 8 bits per
    /// pixel the RAMDAC sees the pixel in its low bits and ones above them, so
    /// pixel `p` at depth `d` reads entry `(0xFF << d | p) & 0xFF`.
    #[serde(skip, default = "blank_clut")]
    view: Clut,
    written: Vec<bool>,
    pal_index: u8,
    pal_phase: u8,
    pub palette_written: bool,
    /// The SCSI chip's data request line (shown in bit 9 of register $24).
    pub scsi_drq: bool,
    /// Register accesses so far (offset, value, write), first 128 (diagnostics).
    #[serde(skip)]
    pub log: Vec<(u32, u32, bool)>,
    /// The version register `$2C` reports (bits 9 and up): 1 for the Quadra
    /// 700's DAFB, 3 for the DAFB II in djMEMC. Not saved: the machine sets
    /// it from its model.
    #[serde(skip, default = "version_1")]
    pub version: u32,
}

fn version_1() -> u32 {
    1
}

impl Dafb {
    pub fn new(vram_bytes: usize) -> Dafb {
        Dafb {
            vram: vec![0; vram_bytes],
            regs: vec![0; 0x100],
            base: 0,
            stride: 1024,
            mode: 0,
            monitor_code: SENSE_13_RGB,
            int_enable: 0,
            int_status: 0,
            palette: vec![[0; 3]; 256],
            view: [[0; 3]; 256],
            written: vec![false; 256],
            pal_index: 0,
            pal_phase: 0,
            palette_written: false,
            scsi_drq: false,
            log: Vec::new(),
            version: 1,
        }
    }

    /// The interrupt output (to the slot-interrupt logic as slot $F).
    pub fn irq(&self) -> bool {
        self.int_status != 0
    }

    /// Raise the vertical-blank interrupt if it is enabled.
    pub fn vblank(&mut self) {
        if self.int_enable & 1 != 0 {
            self.int_status |= 1;
        }
        // The cursor scan-line interrupt is raised once a frame (at the vertical
        // blank rather than at the programmed line).
        if self.int_enable & 4 != 0 {
            self.int_status |= 4;
        }
    }

    pub fn depth(&self) -> Depth {
        match self.mode {
            0 => Depth::Bpp1,
            1 => Depth::Bpp2,
            2 => Depth::Bpp4,
            3 => Depth::Bpp8,
            5 => Depth::Bpp16,
            _ => Depth::Bpp24,
        }
    }

    pub fn read32(&mut self, off: u32) -> u32 {
        let off = off & 0x3FC;
        let v = match off {
            0x00 => (self.base >> 9) & 0xFFF,
            0x04 => (self.base >> 5) & 0xF,
            0x08 => self.stride >> 2,
            // The sense lines read back inverted: a 13" RGB monitor (code 6)
            // grounds line 0.
            0x1C => u32::from(self.monitor_code ^ 7),
            0x24 => (self.regs[0x24 / 4] & 0x1FF) | (u32::from(self.scsi_drq) << 9),
            0x2C => (self.regs[0x2C / 4] & 0x1FF) | (self.version << 9),
            0x104 => self.int_enable,
            0x108 => self.int_status,
            _ => self.regs[(off / 4) as usize],
        };
        if self.log.len() < 20000 {
            self.log.push((off, v, false));
        }
        v
    }

    /// A 32-bit register write.
    pub fn write32(&mut self, off: u32, v: u32) {
        let off = off & 0x3FC;
        if self.log.len() < 20000 {
            self.log.push((off, v, true));
        }
        self.regs[(off / 4) as usize] = v;
        match off {
            0x00 => self.base = (self.base & 0x1FF) | ((v & 0xFFF) << 9),
            0x04 => self.base = (self.base & !0x1E0) | ((v & 0xF) << 5),
            0x08 => self.stride = (v & 0xFFFF) << 2,
            0x104 => self.int_enable = v,
            // Writing clears the cursor and vertical-blank interrupts.
            0x10C => self.int_status &= !4,
            0x114 => self.int_status &= !1,
            0x200 => {
                self.pal_index = v as u8;
                self.pal_phase = 0;
            }
            0x210 => self.palette_byte(v as u8),
            0x220 => {
                self.mode = match v & 0x1C {
                    0x00 => 0,
                    0x08 => 1,
                    0x10 => 2,
                    0x18 => 3,
                    0x04 => 5,
                    0x1C => 4,
                    _ => self.mode,
                };
                self.rebuild_view();
            }
            _ => {}
        }
    }

    /// Rebuild the displayed palette (after loading a saved state).
    pub fn refresh_view(&mut self) {
        self.rebuild_view();
    }

    fn rebuild_view(&mut self) {
        let d = self.depth().storage_bits().min(8);
        let default = mac_core::colorfb::default_clut(self.depth());
        for (p, shown) in self.view.iter_mut().enumerate() {
            let idx = if d >= 8 {
                p
            } else {
                (0xFF << d | (p & ((1 << d) - 1))) & 0xFF
            };
            // An entry the software never programmed shows the standard
            // black-and-white / grey-ramp colour for that pixel value.
            *shown = if self.written[idx] {
                self.palette[idx]
            } else {
                default[p]
            };
        }
    }

    fn palette_byte(&mut self, b: u8) {
        self.palette[usize::from(self.pal_index)][usize::from(self.pal_phase)] = b;
        self.palette_written = true;
        // A whole entry counts as programmed once its third byte arrives.
        if self.pal_phase == 2 {
            self.written[usize::from(self.pal_index)] = true;
        }
        self.rebuild_view();
        self.pal_phase += 1;
        if self.pal_phase == 3 {
            self.pal_phase = 0;
            self.pal_index = self.pal_index.wrapping_add(1);
        }
    }

    /// Byte access: the RAMDAC registers take the byte as it comes; other
    /// registers are assembled from their four byte lanes.
    pub fn write8(&mut self, off: u32, v: u8) {
        let word = off & 0x3FC;
        if matches!(word, 0x200 | 0x210 | 0x220) {
            self.write32(word, u32::from(v));
            return;
        }
        let lane = 3 - (off & 3);
        let cur = self.regs[(word / 4) as usize];
        let v32 = (cur & !(0xFF << (8 * lane))) | (u32::from(v) << (8 * lane));
        self.write32(word, v32);
    }

    pub fn read8(&mut self, off: u32) -> u8 {
        let v = self.read32(off);
        (v >> (8 * (3 - (off & 3)))) as u8
    }

    /// The picture: 640x480 at the programmed depth from the programmed
    /// base address, or `None` when the VRAM cannot hold it.
    pub fn color_frame(&self, width: u32, height: u32) -> Option<ColorFrame<'_>> {
        let depth = self.depth();
        let stride = self.stride.max(1) as usize;
        let start = self.base as usize;
        let need = stride * height as usize;
        let vram = self.vram.get(start..start.checked_add(need)?)?;
        // With fewer than 8 bits per pixel the palette is indexed by the pixel
        // value in the low bits; the frame helper does that with the table as is.
        Some(ColorFrame {
            width,
            height,
            depth,
            stride,
            vram,
            clut: &self.view,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_stride_and_mode_registers() {
        let mut d = Dafb::new(1 << 20);
        d.write32(0x00, 0x1);
        d.write32(0x04, 0x3);
        assert_eq!(d.base, (1 << 9) | (3 << 5));
        assert_eq!(d.read32(0x00), 1);
        assert_eq!(d.read32(0x04), 3);
        d.write32(0x08, 0x100);
        assert_eq!(d.stride, 1024);
        d.write32(0x220, 0x18);
        assert_eq!(d.depth(), Depth::Bpp8);
        d.write8(0x220, 0x00);
        assert_eq!(d.depth(), Depth::Bpp1);
        d.write32(0x220, 0x1C);
        assert_eq!(d.depth(), Depth::Bpp24);
    }

    #[test]
    fn palette_takes_three_bytes_per_entry() {
        let mut d = Dafb::new(1 << 20);
        d.write8(0x200, 4);
        for v in [10u8, 20, 30, 40, 50, 60] {
            d.write8(0x213, v);
        }
        assert_eq!(d.palette[4], [10, 20, 30]);
        assert_eq!(d.palette[5], [40, 50, 60]);
        assert!(d.palette_written);
    }

    #[test]
    fn monitor_sense_reads_inverted_and_version_is_1() {
        let mut d = Dafb::new(1 << 20);
        assert_eq!(d.read32(0x1C), 1, "code 6 reads back inverted");
        d.monitor_code = SENSE_NONE;
        assert_eq!(d.read32(0x1C), 0);
        assert_eq!(d.read32(0x2C) >> 9, 1);
    }

    #[test]
    fn vertical_blank_interrupt_is_enabled_latched_and_cleared() {
        let mut d = Dafb::new(1 << 20);
        d.vblank();
        assert!(!d.irq(), "disabled");
        d.write32(0x104, 1);
        d.vblank();
        assert!(d.irq());
        assert_eq!(d.read32(0x108), 1);
        d.write32(0x114, 1);
        assert!(!d.irq());
    }

    #[test]
    fn the_frame_follows_base_and_stride() {
        let mut d = Dafb::new(1 << 20);
        d.write32(0x220, 0x18);
        d.write32(0x08, 160); // 640 bytes
        d.write32(0x00, 1); // base 512
        d.vram[512] = 7;
        let f = d.color_frame(640, 480).expect("fits");
        assert_eq!((f.width, f.height, f.stride, f.vram[0]), (640, 480, 640, 7));
        d.write32(0x00, 0xFFF);
        assert!(d.color_frame(640, 480).is_none(), "base beyond the VRAM");
    }

    /// A 640x480 frame whose pixel (x, 0) and (x, 1) the caller fills in.
    fn frame_of(d: &Dafb) -> Vec<u32> {
        let mut out = Vec::new();
        d.color_frame(640, 480).expect("fits").to_xrgb(&mut out);
        out
    }

    #[test]
    fn two_megabytes_hold_640x480_at_every_depth() {
        use mac_core::colorfb::{vram_required, Depth};
        for depth in Depth::ALL {
            assert!(vram_required(640, 480, depth) <= 2 << 20, "{depth:?}");
        }
        let d = Dafb::new(2 << 20);
        assert_eq!(d.vram.len(), 2 << 20);
    }

    #[test]
    fn indexed_depths_read_pixels_through_the_palette() {
        let mut d = Dafb::new(2 << 20);
        // Palette entry 5 (and 0x0F, 0xFE at the low depths) are distinctive.
        for (idx, rgb) in [(5u8, [1u8, 2, 3]), (0xF0, [9, 8, 7]), (0xFE, [4, 5, 6])] {
            d.write32(0x200, u32::from(idx));
            for c in rgb {
                d.write32(0x210, u32::from(c));
            }
        }
        // 8 bits: pixel value 5 is palette entry 5.
        d.write32(0x220, 0x18);
        d.write32(0x08, 160); // 640 bytes per row
        d.vram[0] = 5;
        d.vram[1] = 0xF0;
        let f = frame_of(&d);
        assert_eq!((f[0], f[1]), (0x01_02_03, 0x09_08_07));
        // 4 bits: the high nibble 0x0 is pixel 0 (entry $F0 = 1111_0000), the
        // low nibble 0xF is pixel 15 (entry $FF).
        d.write32(0x220, 0x10);
        d.write32(0x08, 80);
        d.vram[0] = 0x0F;
        let f = frame_of(&d);
        assert_eq!(f[0], 0x09_08_07, "pixel 0 reads entry $F0");
        // 2 bits: pixel 2 reads entry $FE.
        d.write32(0x220, 0x08);
        d.write32(0x08, 40);
        d.vram[0] = 0b10_00_00_00;
        let f = frame_of(&d);
        assert_eq!(f[0], 0x04_05_06);
        // 1 bit: pixel 0 reads entry $FE (programmed above), pixel 1 entry $FF.
        d.write32(0x220, 0x00);
        d.write32(0x08, 20);
        d.vram[0] = 0b0100_0000;
        let f = frame_of(&d);
        assert_eq!((f[0], f[1]), (0x04_05_06, 0x00_00_00));
        // With a palette the software never touched, 1 bit is white / black.
        let mut fresh = Dafb::new(2 << 20);
        fresh.write32(0x220, 0x00);
        fresh.write32(0x08, 20);
        fresh.vram[0] = 0b0100_0000;
        let f = frame_of(&fresh);
        assert_eq!((f[0], f[1]), (0xFF_FF_FF, 0x00_00_00));
    }

    #[test]
    fn sixteen_and_twenty_four_bit_modes_are_direct_colour_without_the_palette() {
        let mut d = Dafb::new(2 << 20);
        // Make the palette all red so any lookup would show.
        for i in 0..=255u32 {
            d.write32(0x200, i);
            for c in [255u32, 0, 0] {
                d.write32(0x210, c);
            }
        }
        // 16 bits: 1-5-5-5, 1280 bytes per row.
        d.write32(0x220, 0x04);
        assert_eq!(d.depth(), mac_core::colorfb::Depth::Bpp16);
        d.write32(0x08, 320);
        for (i, px) in [0x7C00u16, 0x03E0, 0x001F, 0x7FFF].iter().enumerate() {
            d.vram[i * 2..i * 2 + 2].copy_from_slice(&px.to_be_bytes());
        }
        let f = frame_of(&d);
        assert_eq!(&f[..4], &[0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF]);
        // 24 bits (32-bit storage 00RRGGBB), 2560 bytes per row; the second row
        // starts at the programmed stride.
        d.write32(0x220, 0x1C);
        assert_eq!(d.depth(), mac_core::colorfb::Depth::Bpp24);
        d.write32(0x08, 640);
        d.vram[..8].copy_from_slice(&[0, 0x12, 0x34, 0x56, 0xFF, 0xAB, 0xCD, 0xEF]);
        d.vram[2560..2564].copy_from_slice(&[0, 1, 2, 3]);
        let f = frame_of(&d);
        assert_eq!((f[0], f[1], f[640]), (0x123456, 0xABCDEF, 0x010203));
        // The whole 24-bit frame (1.2 MB) fits in the 2 MB VRAM.
        assert!(d.color_frame(640, 480).is_some());
    }

    #[test]
    fn a_1_mb_ram_cannot_show_24_bit_but_2_mb_can() {
        let mut small = Dafb::new(1 << 20);
        small.write32(0x220, 0x1C);
        small.write32(0x08, 640);
        assert!(small.color_frame(640, 480).is_none(), "1.2 MB do not fit");
        let mut big = Dafb::new(2 << 20);
        big.write32(0x220, 0x1C);
        big.write32(0x08, 640);
        assert!(big.color_frame(640, 480).is_some());
    }
}
