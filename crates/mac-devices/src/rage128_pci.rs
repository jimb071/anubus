//! An ATI Rage 128 PCI card (Mac edition, `1002:5245`, "Rage 128 GL"): the
//! PCI side (BAR 0 the 64 MB prefetchable frame-buffer window, BAR 1 256
//! bytes of I/O, BAR 2 the 16 KB register window, INTA#) around the same
//! chip model as the G4's built-in AGP Rage 128 ([`crate::rage128`]): its
//! registers and PLL, the 256-entry palette behind `PALETTE_INDEX`/
//! `PALETTE_DATA`, the hardware cursor, the 2D engine and its command
//! processor, the vertical-blank interrupt, the DDC monitor, and the
//! byte-swapping apertures of the frame-buffer window. Command-stream
//! indirect buffers are read from guest memory through the PCI GART
//! (`PCI_GART_PAGE`), as on the G4.
//!
//! The card's expansion ROM's FCode sets a mode and draws Open Firmware's
//! console; the Mac OS 9.2.2 CD's `ATI Driver Update` runs it as a second
//! monitor. [`Rage128Pci::frame`] gives what it shows (8-bit modes through
//! the palette, the hardware cursor drawn over the picture), which the
//! desktop app shows in a second window.

use crate::pci::{PciCard, PciFunction};
use crate::rage128::Rage128;

pub const VENDOR: u16 = 0x1002;
/// Rage 128 GL PCI (`RE`), the Mac card's chip; the Rage 128 Pro PCI
/// (`PF`) and others the same ROM family names.
pub const DEVICES: [u16; 3] = [0x5245, 0x5246, 0x5046];
pub const CLASS: u32 = 0x03_0000;
/// The frame-buffer window (two apertures of the video RAM).
pub const FB_WINDOW: u32 = crate::rage128::FB_WINDOW;
pub const MMIO_SIZE: u32 = crate::rage128::MMIO_SIZE;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Rage128Pci {
    cfg: PciFunction,
    /// The chip.
    pub chip: Box<Rage128>,
    /// Register reads and writes so far (diagnostics).
    pub reads: u64,
    pub writes: u64,
    /// The last register accesses: (offset, value, write), at most 256
    /// (diagnostics).
    #[serde(skip)]
    pub log: std::collections::VecDeque<(u32, u32, bool)>,
}

/// The card's DDC lines on `GPIO_MONID`: SCL on pin 2, SDA on pin 1 (the
/// Apple sense lines B and A), as ATI's Mac OS driver for `ATY,Rage128y`
/// drives them (it clocks the EEPROM's address `A0` out that way); the AGP
/// boards use pins 3 and 0.
pub const DDC_PINS: (u32, u32) = (2, 1);

impl Default for Rage128Pci {
    fn default() -> Self {
        let mut chip: Box<Rage128> = Box::default();
        // A DDC monitor: nothing on the sense lines, which carry DDC here
        // (a VGA adapter's link between A and B would hold SDA low with
        // SCL), its EDID on the DDC lines.
        chip.monitor = crate::ddc::Monitor::NONE;
        chip.ddc_pins = DDC_PINS;
        chip.ddc_header_restart = true;
        Rage128Pci {
            cfg: Rage128Pci::config_space(),
            chip,
            reads: 0,
            writes: 0,
            log: std::collections::VecDeque::new(),
        }
    }
}

impl Rage128Pci {
    fn config_space() -> PciFunction {
        let mut f = PciFunction::new(VENDOR, DEVICES[0], CLASS, 0);
        f.set_bar(0, FB_WINDOW, 0x08);
        f.set_bar(1, 0x100, 0x01);
        f.set_bar(2, MMIO_SIZE, 0x00);
        f.set_interrupt_pin(1);
        f
    }

    /// The bits a pixel of the displayed mode (8 while the CRTC is off).
    pub fn depth(&self) -> u32 {
        self.chip.mode().map_or(8, |m| m.2)
    }

    /// What the card shows, as `0x00RRGGBB` pixels: width, height and
    /// pixels, with 8-bit modes through the palette and the hardware
    /// cursor over the picture; `None` while the CRTC is off.
    pub fn picture(&self) -> Option<(u32, u32, Vec<u32>)> {
        self.chip.frame_xrgb()
    }

    /// [`Rage128Pci::picture`] into a buffer the caller keeps.
    pub fn frame(&self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        self.chip.render_xrgb(out)
    }

    fn note(&mut self, o: u32, v: u32, write: bool) {
        if self.log.len() >= 256 {
            self.log.pop_front();
        }
        self.log.push_back((o, v, write));
    }

    /// Where the bus put the windows, for the aperture registers; and the
    /// card's DDC wiring, which a restored chip does not keep.
    fn sync_bars(&mut self) {
        let base = |n| self.cfg.memory_window(n).map_or(0, |w| w.0);
        self.chip.bars = (base(0), base(2));
        self.chip.ddc_pins = DDC_PINS;
        self.chip.ddc_header_restart = true;
    }

    /// Command-stream indirect buffers the chip asked for, read from guest
    /// memory through the PCI GART.
    fn indirect_buffers(&mut self, ram: &[u8]) {
        let le = |pa: u32| {
            let i = pa as usize;
            ram.get(i..i + 4)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        // (A buffer may ask for another; a bound keeps a bad table from
        // looping.)
        for _ in 0..64 {
            let Some((off, size)) = self.chip.pending_ib.take() else {
                return;
            };
            let words: Vec<u32> = (0..size)
                .map(|k| le(self.chip.gart_address(off.wrapping_add(4 * k), le)))
                .collect();
            self.chip
                .execute_buffer_with(&words, &mut crate::radeon_cp::SystemRam(ram));
        }
    }
}

impl PciCard for Rage128Pci {
    fn config(&self) -> &PciFunction {
        &self.cfg
    }

    fn config_mut(&mut self) -> &mut PciFunction {
        &mut self.cfg
    }

    fn read(&mut self, bar: usize, off: u32) -> u32 {
        match bar {
            // The four bytes in address order, as a little-endian word.
            0 => self.chip.fb_read(off & !3, 4).swap_bytes(),
            // The I/O window: the registers' first 256 bytes again (the
            // indirect MM_INDEX/MM_DATA pair among them).
            1 | 2 => {
                self.sync_bars();
                self.reads += 1;
                let mask = if bar == 1 { 0xFC } else { MMIO_SIZE - 4 };
                let v = self.chip.read(off & mask);
                self.note(off & !3, v, false);
                v
            }
            _ => 0,
        }
    }

    fn read_byte(&mut self, bar: usize, off: u32) -> u8 {
        match bar {
            0 => self.chip.fb_read(off, 1) as u8,
            _ => (self.read(bar, off & !3) >> (8 * (off & 3))) as u8,
        }
    }

    fn write(&mut self, bar: usize, off: u32, le: u32, mask: u32, ram: &mut [u8]) {
        match bar {
            0 => {
                if mask == !0 {
                    self.chip.fb_write(off, le.swap_bytes(), 4);
                } else {
                    for k in 0..4 {
                        if mask >> (8 * k) & 0xFF != 0 {
                            self.chip.fb_write(off + k, (le >> (8 * k)) & 0xFF, 1);
                        }
                    }
                }
            }
            1 | 2 => {
                self.sync_bars();
                self.writes += 1;
                let o = off & if bar == 1 { 0xFC } else { MMIO_SIZE - 4 };
                self.chip.write(o, le, mask);
                self.note(o, le & mask, true);
                // A command stream that wants an indirect buffer gets it now.
                if self.chip.pending_ib.is_some() {
                    self.indirect_buffers(ram);
                }
            }
            _ => {}
        }
    }

    fn advance(&mut self, cycles: u32, ram: &mut [u8]) {
        self.chip.advance(cycles);
        if self.chip.pending_ib.is_some() {
            self.indirect_buffers(ram);
        }
    }

    fn irq(&self) -> bool {
        self.chip.irq()
    }

    fn reset(&mut self) {
        let mut old = std::mem::take(self);
        // Its 3D stays on the GPU it drew on.
        self.chip.adopt_3d(&mut old.chip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rage128::reg;

    fn reg_write(c: &mut Rage128Pci, o: u32, v: u32) {
        c.write(2, o, v, !0, &mut []);
    }

    #[test]
    fn the_pll_and_the_memory_size_answer_as_the_chip_does() {
        let mut c = Rage128Pci::default();
        reg_write(&mut c, reg::CLOCK_CNTL_INDEX, 0x80 | 3);
        reg_write(&mut c, reg::CLOCK_CNTL_DATA, 0x8012);
        assert_eq!(c.read(2, reg::CLOCK_CNTL_DATA), 0x12, "the update is done");
        assert_eq!(
            c.read(2, reg::CONFIG_MEMSIZE),
            crate::rage128::VRAM_BYTES as u32
        );
    }

    /// The I/O window (BAR 1, 256 bytes) is the registers' first 256 bytes
    /// again, as on the chip: the PLL's index and data and the memory size
    /// answer there as in the memory-mapped window.
    #[test]
    fn the_io_window_reaches_the_first_registers() {
        let mut c = Rage128Pci::default();
        c.write(1, reg::CLOCK_CNTL_INDEX, 0x80 | 3, !0, &mut []);
        c.write(1, reg::CLOCK_CNTL_DATA, 0x8034, !0, &mut []);
        assert_eq!(c.read(2, reg::CLOCK_CNTL_DATA), 0x34);
        assert_eq!(c.read(1, reg::CLOCK_CNTL_DATA), 0x34);
        assert_eq!(
            c.read(1, reg::CONFIG_MEMSIZE),
            crate::rage128::VRAM_BYTES as u32
        );
    }

    /// An 8-bit mode on the PCI card goes through its palette, and its
    /// hardware cursor is drawn over the picture: the same chip model as
    /// the G4's AGP card.
    #[test]
    fn an_8_bit_mode_shows_through_the_palette_with_the_cursor_over_it() {
        let mut c = Rage128Pci::default();
        // 64x2 at 8 bits a pixel, the CRTC on.
        reg_write(&mut c, reg::CRTC_H_TOTAL_DISP, 7 << 16);
        reg_write(&mut c, reg::CRTC_V_TOTAL_DISP, 1 << 16);
        reg_write(&mut c, reg::CRTC_PITCH, 8);
        reg_write(&mut c, reg::CRTC_OFFSET, 0);
        reg_write(&mut c, reg::CRTC_GEN_CNTL, 1 << 25 | 2 << 8);
        // Palette entry 5: (0x11, 0x22, 0x33); entry 6: white.
        reg_write(&mut c, reg::PALETTE_INDEX, 5);
        reg_write(&mut c, reg::PALETTE_DATA, 0x0011_2233);
        reg_write(&mut c, reg::PALETTE_DATA, 0x00FF_FFFF);
        // The first row: pixel value 5, written through the window (as
        // the Mac OS does, big-endian words).
        for x in (0..64).step_by(4) {
            c.write(0, x, 0x0505_0505, !0, &mut []);
        }
        assert_eq!(c.depth(), 8);
        let (w, h, px) = c.picture().expect("a picture");
        assert_eq!((w, h), (64, 2));
        assert_eq!(px[0], 0x0011_2233, "through the palette");
        // The cursor: 64x64 at 0x8000 in video RAM, its first pixel's AND
        // bit 0 and XOR bit 1 (CUR_CLR1), at (10, 0).
        reg_write(&mut c, reg::CUR_OFFSET, 0x8000);
        reg_write(&mut c, reg::CUR_CLR1, 0x00AB_CDEF);
        reg_write(&mut c, reg::CUR_HORZ_VERT_POSN, 10 << 16);
        reg_write(&mut c, reg::CUR_HORZ_VERT_OFF, 0);
        // The cursor's image: each row is 8 bytes of AND then 8 of XOR, as
        // the chip reads video RAM (little-endian), so through aperture 0
        // unswapped. Every pixel transparent but the first.
        for row in 0..64u32 {
            let at = 0x8000 + row * 16;
            for k in 0..8 {
                c.chip.fb_write(at + k, 0xFF, 1);
                c.chip.fb_write(at + 8 + k, 0, 1);
            }
        }
        c.chip.fb_write(0x8000, 0x7F, 1);
        c.chip.fb_write(0x8008, 0x80, 1);
        // Now the cursor on (CRTC_GEN_CNTL bit 16).
        reg_write(&mut c, reg::CRTC_GEN_CNTL, 1 << 25 | 2 << 8 | 1 << 16);
        let (_, _, px) = c.picture().expect("a picture");
        assert_eq!(px[10], 0x00AB_CDEF, "the cursor's colour 1 at (10, 0)");
        assert_eq!(px[11], 0x0011_2233, "transparent next to it");
    }

    /// The vertical blank raises INTA# once the driver enables it, and a
    /// saved card comes back with its registers and palette.
    #[test]
    fn the_vertical_blank_interrupts_and_a_card_is_saved() {
        let mut c = Rage128Pci::default();
        reg_write(&mut c, reg::GEN_INT_CNTL, 1);
        assert!(!c.irq());
        c.advance(crate::rage128::FRAME_CYCLES, &mut []);
        assert!(c.irq(), "the vertical blank");
        reg_write(&mut c, reg::GEN_INT_STATUS, 1);
        assert!(!c.irq(), "acknowledged");
        reg_write(&mut c, reg::PALETTE_INDEX, 9);
        reg_write(&mut c, reg::PALETTE_DATA, 0x0012_3456);
        let saved = postcard::to_stdvec(&c).expect("saved");
        let back: Rage128Pci = postcard::from_bytes(&saved).expect("restored");
        assert_eq!(back.chip.palette[9], [0x12, 0x34, 0x56]);
        assert_eq!(back.chip.reg(reg::GEN_INT_CNTL), 1);
        assert_eq!(back.chip.vram.len(), crate::rage128::VRAM_BYTES);
    }

    /// The card's monitor: no sense links, its EDID on `GPIO_MONID` pins 2
    /// (SCL) and 1 (SDA), and a load on the DAC; a restored card has its
    /// wiring back once the bus reaches it.
    #[test]
    fn the_card_wires_ddc_to_the_sense_pins_and_keeps_it_when_restored() {
        let c = Rage128Pci::default();
        assert_eq!(c.chip.ddc_pins, DDC_PINS);
        assert_eq!(c.chip.monitor, crate::ddc::Monitor::NONE);
        assert!(!c.chip.ddc.image.is_empty());
        let saved = postcard::to_stdvec(&c).expect("saved");
        let mut back: Rage128Pci = postcard::from_bytes(&saved).expect("restored");
        let _ = back.read(2, reg::CONFIG_MEMSIZE);
        assert_eq!(back.chip.ddc_pins, DDC_PINS);
        reg_write(&mut back, reg::DAC_CMP_COLOUR, 0x00FF_FFFF);
        reg_write(&mut back, reg::DAC_CNTL, crate::rage128::DAC_CMP_EN);
        assert_ne!(
            back.read(2, reg::DAC_CNTL) & crate::rage128::DAC_CMP_OUTPUT,
            0,
            "a monitor loads the DAC"
        );
    }
}
