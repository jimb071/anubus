//! Apple's Valkyrie video controller, on the Quadra/LC/Performa 630 family
//! (and the LC/Performa 580): 1 MB of video RAM at `$F900_0000`, registers at
//! `$50F2_A000` and the RAMDAC at `$50F2_4000`.
//!
//! The register and mode layout follows MAME's `valkyrie.cpp` (R. Belmont):
//! - registers are bytes, 4 apart from `$50F2_A000`: `$00` timing (the mode
//!   code in bits 6-0, bit 7 = blanked; a write with bit 7 clear sets the
//!   mode), `$04` pixel depth (0 = 1 bit ... 4 = 16 bits), `$08` status (any
//!   write resets the chip), `$0C` depth latch (writing 1 applies the
//!   mode), `$10` configuration (read: bit 7 blanked, bit 0 the vertical-
//!   blank latch; writing bit 0 clears the latch), `$14` interrupt status
//!   (`$81` while an enabled blank is pending), `$18` interrupt enable (bit
//!   7 set ORs bits 1-0 in, clear takes them out; the ROM writes `$81`),
//!   `$1C` monitor sense (writes drive lines, reads return the sense in the
//!   high nibble);
//! - the RAMDAC, 32-bit words from `$50F2_4000`: `+0` the palette address
//!   (the top byte), `+4` palette data (red, green, blue in turn, the
//!   address moving on after blue);
//! - the picture starts `$1000` into video RAM; its row length is the
//!   mode's 1-bit stride shifted left by the depth code.

use mac_core::colorfb::{Clut, ColorFrame, Depth};

/// Video RAM, 1 MB.
pub const VRAM_BYTES: usize = 0x10_0000;
/// Where the picture starts in video RAM.
pub const FRAME_BASE: usize = 0x1000;

/// Monitor sense codes (`Valkyrie::monitor`): the Mac 13-inch (640x480,
/// 67 Hz), the 12-inch RGB (512x384), the 16-inch (832x624) and VGA.
pub mod monitor {
    pub const RGB_12: u8 = 0x02;
    pub const HI_RES_13: u8 = 0x06;
    pub const VGA: u8 = 0x57;
    pub const RGB_16: u8 = 0x6D;
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Valkyrie {
    pub vram: Vec<u8>,
    #[serde(with = "serde_clut")]
    pub clut: Clut,
    timing: u8,
    mode: u8,
    config: u8,
    int_enable: u8,
    int_status: u8,
    monitor_id: u8,
    /// The monitor attached (a sense code from [`monitor`]).
    pub monitor: u8,
    pal_addr: u8,
    pal_comp: u8,
    pal_latch: [u8; 3],
    /// The applied mode: width, height and 1-bit stride (0 = none yet).
    width: u32,
    height: u32,
    stride1: u32,
    /// Register writes (diagnostics).
    #[serde(skip)]
    pub writes: u64,
}

mod serde_clut {
    use mac_core::colorfb::Clut;
    pub fn serialize<S: serde::Serializer>(c: &Clut, s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&c.concat(), s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Clut, D::Error> {
        let v: Vec<u8> = serde::Deserialize::deserialize(d)?;
        let mut c = [[0u8; 3]; 256];
        for (i, e) in v.chunks(3).take(256).enumerate() {
            c[i].copy_from_slice(e);
        }
        Ok(c)
    }
}

impl Default for Valkyrie {
    fn default() -> Self {
        Valkyrie::new()
    }
}

impl Valkyrie {
    pub fn new() -> Valkyrie {
        Valkyrie {
            vram: vec![0; VRAM_BYTES],
            clut: [[0; 3]; 256],
            timing: 0x80,
            mode: 0,
            config: 0,
            int_enable: 0,
            int_status: 0,
            monitor_id: 0,
            monitor: monitor::HI_RES_13,
            pal_addr: 0,
            pal_comp: 0,
            pal_latch: [0; 3],
            width: 0,
            height: 0,
            stride1: 0,
            writes: 0,
        }
    }

    /// The chip's reset (the machine's reset line, or a write to status).
    pub fn reset(&mut self) {
        self.timing = 0x9F;
        self.mode = 0;
        self.int_enable = 0;
        self.int_status = 0;
    }

    fn stopped(&self) -> bool {
        self.timing & 0x7F == 0x1F
    }

    fn blanked(&self) -> bool {
        self.timing & 0x80 != 0 || self.width == 0
    }

    /// Apply the timing register's mode code.
    fn recalc(&mut self) {
        let (w, h, s) = match self.timing & 0x7F {
            2 => (512, 384, 64),
            6 => (640, 480, 80),
            9 => (832, 624, 104),
            11 => (640, 480, 80),
            12 => (800, 600, 104),
            13 => (800, 600, 104),
            _ => (0, 0, 0),
        };
        self.width = w;
        self.height = h;
        self.stride1 = s;
    }

    /// A register read (`off` = the byte offset from `$50F2_A000`).
    pub fn read_reg(&mut self, off: u32) -> u8 {
        match off & 0xFC {
            0x00 => self.timing,
            0x04 => self.mode,
            0x10 => {
                (self.config & 0x7E) | if self.blanked() { 0x80 } else { 0 } | (self.int_status & 1)
            }
            0x14 => {
                if self.int_status & self.int_enable & 1 != 0 {
                    0x81
                } else {
                    0
                }
            }
            0x18 => self.int_enable,
            0x1C => {
                let mon = self.monitor;
                // MAME's decode: with an extended-sense monitor, the line
                // driven (one bit of the three) reads 1 and the other two
                // read the pair the monitor ties to it; otherwise all 1s.
                let bit = |n: u8| (mon >> n) & 1;
                let res = if mon & 0x40 != 0 {
                    match self.monitor_id {
                        4 => 4 | bit(5) << 1 | bit(4),
                        2 => bit(3) << 2 | 2 | bit(2),
                        1 => bit(1) << 2 | bit(0) << 1 | 1,
                        _ => 7,
                    }
                } else {
                    mon
                };
                (res & 7) << 4
            }
            _ => 0,
        }
    }

    /// A register write.
    pub fn write_reg(&mut self, off: u32, v: u8) {
        self.writes += 1;
        match off & 0xFC {
            0x00 => {
                self.timing = v;
                if v & 0x80 == 0 {
                    self.recalc();
                }
            }
            0x04 => self.mode = v & 7,
            0x08 => self.reset(),
            0x0C => {
                if v == 1 {
                    self.recalc();
                }
            }
            0x10 => {
                self.config = v;
                if v & 1 != 0 {
                    self.int_status &= !1;
                }
            }
            0x18 => {
                if v & 0x80 != 0 {
                    self.int_enable |= v & 3;
                } else {
                    self.int_enable &= !(v & 3);
                }
            }
            0x1C => self.monitor_id = v & 7,
            _ => {}
        }
    }

    /// A RAMDAC read (`off` = the byte offset from `$50F2_4000`).
    pub fn read_dac(&mut self, off: u32) -> u8 {
        match off & 0xC {
            0 => self.pal_addr,
            4 => {
                let c = self.clut[usize::from(self.pal_addr)][usize::from(self.pal_comp)];
                self.pal_comp += 1;
                if self.pal_comp == 3 {
                    self.pal_comp = 0;
                    self.pal_addr = self.pal_addr.wrapping_add(1);
                }
                c
            }
            _ => 0,
        }
    }

    /// A RAMDAC write: the bytes of the 32-bit word arrive one at a time;
    /// only the top byte (`off & 3 == 0`) carries the value.
    pub fn write_dac(&mut self, off: u32, v: u8) {
        if off & 3 != 0 {
            return;
        }
        match off & 0xC {
            0 => {
                self.pal_addr = v;
                self.pal_comp = 0;
            }
            4 => {
                self.pal_latch[usize::from(self.pal_comp)] = v;
                self.pal_comp += 1;
                if self.pal_comp == 3 {
                    self.pal_comp = 0;
                    self.clut[usize::from(self.pal_addr)] = self.pal_latch;
                    self.pal_addr = self.pal_addr.wrapping_add(1);
                }
            }
            _ => {}
        }
    }

    /// The start of a vertical blank: latch the interrupt.
    pub fn vblank(&mut self) {
        if !self.stopped() {
            self.int_status |= 1;
        }
    }

    /// The interrupt line (to the pseudo-VIA's slot bit 6).
    pub fn irq(&self) -> bool {
        self.int_status & self.int_enable & 1 != 0
    }

    fn depth(&self) -> Depth {
        match self.mode {
            0 => Depth::Bpp1,
            1 => Depth::Bpp2,
            2 => Depth::Bpp4,
            3 => Depth::Bpp8,
            _ => Depth::Bpp16,
        }
    }

    /// The picture, once a mode is set.
    pub fn color_frame(&self) -> Option<ColorFrame<'_>> {
        if self.width == 0 || self.mode > 4 {
            return None;
        }
        let stride = (self.stride1 << self.mode) as usize;
        let need = stride * self.height as usize;
        let vram = self.vram.get(FRAME_BASE..FRAME_BASE + need)?;
        Some(ColorFrame {
            width: self.width,
            height: self.height,
            depth: self.depth(),
            stride,
            vram,
            clut: &self.clut,
        })
    }

    /// The size of the applied mode.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rom_s_mode_set_gives_a_640x480_picture_with_its_palette() {
        let mut v = Valkyrie::new();
        v.write_reg(0x08, 0);
        assert!(v.color_frame().is_none());
        v.write_reg(0x04, 3);
        v.write_reg(0x00, 6);
        let f = v.color_frame().expect("a mode");
        assert_eq!((f.width, f.height, f.stride), (640, 480, 640));
        v.write_dac(0, 5);
        for c in [0x11, 0x22, 0x33] {
            v.write_dac(4, c);
        }
        assert_eq!(v.clut[5], [0x11, 0x22, 0x33]);
        v.write_dac(0, 5);
        assert_eq!(
            [v.read_dac(4), v.read_dac(4), v.read_dac(4)],
            [0x11, 0x22, 0x33]
        );
    }

    #[test]
    fn the_blank_interrupt_needs_its_enable_and_clears_through_config() {
        let mut v = Valkyrie::new();
        v.write_reg(0x00, 6);
        v.vblank();
        assert!(!v.irq());
        v.write_reg(0x18, 0x81);
        assert!(v.irq());
        assert_eq!(v.read_reg(0x14), 0x81);
        v.write_reg(0x10, 1);
        assert!(!v.irq());
        assert_eq!(v.read_reg(0x1C), 6 << 4, "the 13-inch monitor's sense");
    }
}
