//! The on-board ATI 3D Rage II+ (mach64 GT-B, PCI `1002:4754`) of the Beige
//! G3, as far as Open Firmware's built-in `ATY,mach64_3DU` driver uses it: a
//! PCI function with three base address registers, the linear frame buffer,
//! the mach64 register block, the PLL behind `CLOCK_CNTL` and the palette
//! DAC. No acceleration engine, no video-in, no interrupts.
//!
//! # Address map
//!
//! | BAR | Size | What |
//! |---|---|---|
//! | 0 (memory) | 16 MB | `+0x000000` VRAM (little-endian aperture), `+0x7FF800` register block 1, `+0x7FFC00` register block 0, `+0x800000` VRAM again (big-endian aperture) |
//! | 1 (I/O) | 256 bytes | register block 0, offsets `0x00`-`0xFF` |
//! | 2 (memory) | 4 KB | register block 1 at `+0x000`, block 0 at `+0x400` |
//!
//! Registers are little-endian and kept as bytes; the ones with behaviour are
//! listed at [`reg`].

use crate::PciFunction;

/// Register block 0 offsets (bytes).
pub mod reg {
    /// Bits 23-16: displayed width in characters (8 pixels) minus one.
    pub const CRTC_H_TOTAL_DISP: usize = 0x00;
    /// Bits 26-16: displayed lines minus one.
    pub const CRTC_V_TOTAL_DISP: usize = 0x08;
    /// Bits 26-16: the line being drawn (it counts so that waits end).
    pub const CRTC_VLINE_CRNT_VLINE: usize = 0x10;
    /// Bits 19-0: frame start in 8-byte units; bits 31-22: pitch in 8 pixels.
    pub const CRTC_OFF_PITCH: usize = 0x14;
    /// Bit 0: in vertical blanking (toggles on every read).
    pub const CRTC_INT_CNTL: usize = 0x18;
    pub const CUR_CLR0: usize = 0x60;
    pub const CUR_CLR1: usize = 0x64;
    pub const CUR_OFFSET: usize = 0x68;
    pub const CUR_HORZ_VERT_POSN: usize = 0x6C;
    pub const CUR_HORZ_VERT_OFF: usize = 0x70;
    pub const GEN_TEST_CNTL: usize = 0xD0;
    /// Bits 15-0: the pins; bits 31-16: their direction (1 = output). The
    /// monitor sense lines are pins 13 (A), 12 (B) and 8 (C).
    pub const GP_IO: usize = 0x78;
    /// Bits 10-8: pixel width (1 = 4, 2 = 8, 3 = 15, 4 = 16, 5 = 24, 6 = 32 bits).
    pub const CRTC_GEN_CNTL: usize = 0x1C;
    /// Byte 1: PLL register number << 2, bit 1 = write; byte 2: PLL data.
    pub const CLOCK_CNTL: usize = 0x90;
    /// Palette: write index, data (R, G, B in turn), mask, read index.
    pub const DAC_REGS: usize = 0xC0;
    /// Low word: the PCI device ID; byte 3: chip revision.
    pub const CONFIG_CHIP_ID: usize = 0xE0;
    pub const CONFIG_STAT0: usize = 0xE4;
}

/// What an address inside one of the card's windows reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Vram(usize),
    /// A byte of the 2 KB register area (block 1 at 0, block 0 at 0x400).
    Reg(usize),
    /// The same byte address in the register area's copy at the top of
    /// the big-endian aperture: the byte lanes of each 32-bit register
    /// are reversed there (a big-endian word store sets the register to
    /// the word's value). The Mac OS driver sends its `HOST_DATA` pixels
    /// this way, in memory order.
    RegBe(usize),
    /// Inside a window, nothing there.
    Nothing,
}

/// Entries of the drawing engine's command FIFO (as `GUI_STAT` reports
/// them free).
pub const FIFO_DEPTH: u8 = 32;

/// A rendered picture: width, height and `0x00RRGGBB` pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct AtiRage {
    pub(crate) cfg: PciFunction,
    pub vram: Vec<u8>,
    #[serde(with = "crate::bytes")]
    regs: [u8; 0x800],
    #[serde(with = "crate::bytes")]
    pll: [u8; 64],
    #[serde(with = "crate::bytes::palette")]
    pub palette: [[u8; 3]; 256],
    dac_write: u8,
    dac_read: u8,
    dac_phase: u8,
    /// The first access to each register byte: (offset in the 2 KB area,
    /// is write, value) in order (diagnostics, capped).
    #[serde(skip)]
    pub log: Vec<(usize, bool, u8)>,
    #[serde(skip, default = "crate::bytes::zeros")]
    seen: [u8; 0x800],
    /// Vertical blanks so far.
    pub vblanks: u64,
    /// Accesses to `GP_IO` (the monitor sense lines): (is write, register
    /// value after the access), the first 4000 (diagnostics).
    #[serde(skip)]
    pub gpio_log: Vec<(bool, u32)>,
    /// The monitor on the video connector.
    #[serde(default)]
    pub monitor: Monitor,
    /// The monitor's DDC EEPROM on sense lines B (SCL) and A (SDA); an
    /// empty image is a monitor without DDC. Not saved: a restored machine
    /// has the default EDID and an idle bus.
    #[serde(skip)]
    pub ddc: mac_devices::ddc::Eeprom,
    /// Draws the 2D engine was asked for and the pixels it wrote.
    #[serde(default)]
    pub engine_draws: u64,
    /// The bytes of a register write through the big-endian aperture.
    #[serde(default)]
    be_latch: [u8; 4],
    /// A draw that takes its pixels from the host, and how many it has
    /// had so far (with the bytes of a pixel that is not complete yet).
    #[serde(default)]
    host_draw: Option<(crate::ati2d::Draw, usize)>,
    #[serde(default)]
    host_partial: Vec<u8>,
    /// When `Some`, every completed 32-bit write to a drawing engine
    /// register (block 0 offset, value), for diagnostics.
    #[serde(skip)]
    pub engine_log: Option<Vec<(u16, u32)>>,
    #[serde(default)]
    pub engine_pixels: u64,
}

/// The DDC lines on `GP_IO`: SCL is sense line B (pin 12), SDA sense line
/// A (pin 13).
pub const DDC_SCL: u32 = 0x1000;
pub const DDC_SDA: u32 = 0x2000;

pub use mac_devices::ddc::Monitor;

/// `CRTC_INT_CNTL` bits: in vertical blank, the vertical-blank interrupt
/// enable, and the interrupt (acknowledged by writing a one).
pub const VBLANK: u8 = 0x01;
pub const VBLANK_INT_EN: u8 = 0x02;
pub const VBLANK_INT: u8 = 0x04;

const BAR0_SIZE: u32 = 0x0100_0000;
const BAR1_SIZE: u32 = 0x100;
const BAR2_SIZE: u32 = 0x1000;

impl AtiRage {
    /// A Rage II+ with `vram_mb` megabytes of SGRAM (1, 2, 4 or 6; the
    /// Beige G3 shipped with 2).
    pub fn new(vram_mb: usize) -> AtiRage {
        AtiRage::with_device(0x4754, vram_mb)
    }

    /// The same chip model under another PCI device ID (`0x4750` makes the
    /// firmware load its `ATY,mach64_3DUPro` driver instead).
    pub fn with_device(device: u16, vram_mb: usize) -> AtiRage {
        let mut cfg = PciFunction::new(0x1002, device, 0x03_0000, 0x9A);
        cfg.set_bar(0, BAR0_SIZE, 0x08); // memory, prefetchable
        cfg.set_bar(1, BAR1_SIZE, 0x01); // I/O
        cfg.set_bar(2, BAR2_SIZE, 0x00); // memory
        cfg.cfg[0x3D] = 1; // INTA
        cfg.cfg[0x3E] = 8; // minimum grant
        let mut regs = [0u8; 0x800];
        let b0 = 0x400;
        regs[b0 + reg::CONFIG_CHIP_ID..][..2].copy_from_slice(&device.to_le_bytes());
        regs[b0 + reg::CONFIG_CHIP_ID + 3] = 0x9A;
        // PCI bus, SGRAM.
        regs[b0 + reg::CONFIG_STAT0] = 0x05;
        // The DAC mask passes every bit.
        regs[b0 + reg::DAC_REGS + 2] = 0xFF;
        let mut pll = [0u8; 64];
        // Reference divider and the feedback dividers a reset leaves.
        pll[2] = 0x21;
        AtiRage {
            cfg,
            vram: vec![0; vram_mb.clamp(1, 8) << 20],
            regs,
            pll,
            palette: [[0; 3]; 256],
            dac_write: 0,
            dac_read: 0,
            dac_phase: 0,
            log: Vec::new(),
            seen: [0; 0x800],
            vblanks: 0,
            gpio_log: Vec::new(),
            monitor: Monitor::default(),
            ddc: mac_devices::ddc::Eeprom::default(),
            engine_draws: 0,
            be_latch: [0; 4],
            host_draw: None,
            host_partial: Vec::new(),
            engine_log: None,
            engine_pixels: 0,
        }
    }

    fn mem_enabled(&self) -> bool {
        self.cfg.cfg[4] & 2 != 0
    }

    fn io_enabled(&self) -> bool {
        self.cfg.cfg[4] & 1 != 0
    }

    /// The assigned base of a BAR (flag bits removed), if it is non-zero.
    pub fn bar(&self, n: usize) -> u32 {
        let v = self.cfg.read(0x10 + 4 * n as u32);
        if v & 1 != 0 {
            v & !3
        } else {
            v & !0xF
        }
    }

    /// Decode a PCI memory address.
    pub fn decode_mem(&self, addr: u32) -> Option<Target> {
        if !self.mem_enabled() {
            return None;
        }
        let b0 = self.bar(0);
        if b0 != 0 && addr.wrapping_sub(b0) < BAR0_SIZE {
            let off = (addr - b0) as usize;
            let half = off & 0x7F_FFFF;
            return Some(if half >= 0x7F_F800 {
                if off < 0x80_0000 {
                    Target::Reg(half - 0x7F_F800)
                } else {
                    Target::RegBe(half - 0x7F_F800)
                }
            } else if half < self.vram.len() {
                Target::Vram(half)
            } else {
                Target::Nothing
            });
        }
        let b2 = self.bar(2);
        if b2 != 0 && addr.wrapping_sub(b2) < BAR2_SIZE {
            let off = (addr - b2) as usize;
            return Some(if off < 0x800 {
                Target::Reg(off)
            } else {
                Target::Nothing
            });
        }
        None
    }

    /// Decode a PCI I/O address.
    /// The memory windows the chip answers in now, as (base, size).
    pub fn mem_windows(&self) -> impl Iterator<Item = (u32, u32)> {
        let on = self.mem_enabled();
        [(self.bar(0), BAR0_SIZE), (self.bar(2), BAR2_SIZE)]
            .into_iter()
            .filter(move |&(b, _)| on && b != 0)
    }

    pub fn decode_io(&self, addr: u32) -> Option<Target> {
        let b1 = self.bar(1);
        if self.io_enabled() && b1 != 0 && addr.wrapping_sub(b1) < BAR1_SIZE {
            return Some(Target::Reg(0x400 + (addr - b1) as usize));
        }
        None
    }

    fn note(&mut self, off: usize, write: bool, v: u8) {
        let bit = if write { 2 } else { 1 };
        if self.seen[off] & bit == 0 && self.log.len() < 4096 {
            self.seen[off] |= bit;
            self.log.push((off, write, v));
        }
    }

    pub fn read(&mut self, t: Target) -> u8 {
        match t {
            Target::Vram(o) => self.vram[o],
            Target::Nothing => 0xFF,
            Target::RegBe(off) => self.read(Target::Reg(off ^ 3)),
            Target::Reg(off) => {
                let v = self.read_reg(off);
                self.note(off, false, v);
                if off >= 0x500 && off & 3 == 0 {
                    // A read of an engine register (logged with bit 15).
                    let w = self.reg32(off - 0x400);
                    if let Some(log) = self.engine_log.as_mut() {
                        log.push(((off - 0x400) as u16 | 0x8000, w));
                    }
                }
                if (0x478..0x47C).contains(&off) && self.gpio_log.len() < 4000 {
                    let r = self.reg32(0x78);
                    if self.gpio_log.last() != Some(&(false, r)) {
                        self.gpio_log.push((false, r));
                    }
                }
                v
            }
        }
    }

    pub fn write(&mut self, t: Target, v: u8) {
        match t {
            Target::Vram(o) => self.vram[o] = v,
            Target::Nothing => {}
            Target::RegBe(off) => {
                // The lanes go to the register in the order that makes a
                // complete write end on its last (most significant) byte.
                self.be_latch[off & 3] = v;
                if off & 3 == 3 {
                    let word = off & !3;
                    let host = (0x400 + crate::ati2d::reg::HOST_DATA0
                        ..0x400 + crate::ati2d::reg::HOST_CNTL)
                        .contains(&word);
                    if host {
                        // Pixels, in the order the host wrote them.
                        let bytes = self.be_latch;
                        self.host_data(&bytes);
                    }
                    for k in 0..4 {
                        self.reg_byte(word + k, self.be_latch[3 - k], false);
                    }
                }
            }
            Target::Reg(off) => self.reg_byte(off, v, true),
        }
    }

    /// A byte written to the register file (`off` from the start of block
    /// 1). `host` is false for the bytes of a big-endian aperture write,
    /// whose `HOST_DATA` pixels were taken already.
    fn reg_byte(&mut self, off: usize, v: u8, host: bool) {
        self.note(off, true, v);
        self.write_reg(off, v);
        if (0x500..0x800).contains(&off) {
            self.engine_write(off - 0x400);
        }
        // HOST_DATA through the little-endian block (the Mac OS driver
        // sends the pixels of narrow draws one word at a time this way,
        // with `HOST_CNTL` bit 1, big-endian host data, set): the pixels
        // are the bytes in the order of their addresses, as through the
        // big-endian aperture.
        if host && off & 3 == 3 {
            let word = off & !3;
            let data = 0x400 + crate::ati2d::reg::HOST_DATA0..0x400 + crate::ati2d::reg::HOST_CNTL;
            if data.contains(&word) {
                let mut bytes = [0u8; 4];
                bytes.copy_from_slice(&self.regs[word..word + 4]);
                self.host_data(&bytes);
            }
        }
        if (0x478..0x47C).contains(&off) && self.gpio_log.len() < 4000 {
            self.gpio_log.push((true, self.reg32(0x78)));
        }
        if off == 0x47B {
            // A whole GP_IO write (its last byte holds the direction
            // bits): the DDC lines as the driver leaves them.
            let r = self.reg32(reg::GP_IO);
            let high = |bit: u32| (r >> 16) & bit == 0 || r & bit != 0;
            self.ddc.lines(high(DDC_SCL), high(DDC_SDA));
        }
    }

    fn read_reg(&mut self, off: usize) -> u8 {
        if off < 0x400 {
            return self.regs[off];
        }
        let r = off - 0x400;
        match r {
            // In and out of vertical blanking on alternate reads (bit 0);
            // bit 1 is the vertical-blank interrupt enable, bit 2 the
            // interrupt itself.
            reg::CRTC_INT_CNTL => {
                self.regs[off] ^= VBLANK;
                self.regs[off]
            }
            // The current line counts up (bits 26-16).
            0x12 => {
                let line = u16::from_le_bytes([self.regs[off], self.regs[off + 1]]);
                let line = (line + 1) & 0x7FF;
                self.regs[off..off + 2].copy_from_slice(&line.to_le_bytes());
                self.regs[off]
            }
            0x92 => self.pll[usize::from(self.regs[0x400 + 0x91] >> 2) & 63],
            0xC1 => {
                let v = self.palette[usize::from(self.dac_read)][usize::from(self.dac_phase)];
                self.step_dac(false);
                v
            }
            0xC0 => self.dac_write,
            0xC3 => self.dac_read,
            // GUI_STAT bits 23-16: free entries of the command FIFO (the
            // engine is always idle, so all of them). The Mac OS driver
            // reads its FIFO depth here and sends host data in bursts of
            // that many words; with 0 its burst loop never ended.
            0x33A => FIFO_DEPTH,
            // GP_IO: the low word reads the pins.
            0x78 => self.gpio_pins() as u8,
            0x79 => (self.gpio_pins() >> 8) as u8,
            _ => self.regs[off],
        }
    }

    /// The general-purpose I/O pins as `GP_IO`'s low word reads them. The
    /// high word of the register holds the direction bits (1 = output) of
    /// the same pins. Three of them are the monitor sense lines of the
    /// Apple video connector: A = bit 13, B = bit 12, C = bit 8. Each is
    /// pulled up; the monitor grounds some and links others, and the
    /// driver reads them undriven (the sense code) and then with each line
    /// driven low in turn (the extended code).
    fn gpio_pins(&self) -> u16 {
        const LINES: [u16; 3] = [0x2000, 0x1000, 0x0100];
        let r = self.reg32(reg::GP_IO);
        let (out, dir) = (r as u16, (r >> 16) as u16);
        let driven_low = |n: usize| dir & LINES[n] != 0 && out & LINES[n] == 0;
        let mut pins = out & dir;
        let ddc_low = self.ddc.sda_low && !self.ddc.image.is_empty();
        for (n, bit) in LINES.iter().enumerate() {
            if dir & bit != 0 {
                continue;
            }
            let grounded = self.monitor.grounded & (4 >> n) != 0;
            let pulled = (0..3).any(|m| m != n && driven_low(m) && self.monitor.linked(m, n));
            let ddc = ddc_low && u32::from(*bit) == DDC_SDA;
            if !grounded && !pulled && !ddc {
                pins |= bit;
            }
        }
        pins
    }

    fn step_dac(&mut self, write: bool) {
        self.dac_phase += 1;
        if self.dac_phase == 3 {
            self.dac_phase = 0;
            if write {
                self.dac_write = self.dac_write.wrapping_add(1);
            } else {
                self.dac_read = self.dac_read.wrapping_add(1);
            }
        }
    }

    fn write_reg(&mut self, off: usize, v: u8) {
        if off < 0x400 {
            self.regs[off] = v;
            return;
        }
        let r = off - 0x400;
        match r {
            // The chip ID is read-only, and so are the engine's status
            // registers (FIFO_STAT, GUI_STAT: always idle).
            0xE0..=0xE3 | 0x310..=0x313 | 0x338..=0x33B => {}
            0x92 => {
                let sel = self.regs[0x400 + 0x91];
                if sel & 2 != 0 {
                    self.pll[usize::from(sel >> 2) & 63] = v;
                }
            }
            // The interrupt bits acknowledge with a one; the enables and the
            // rest are stored; the blanking flag is the chip's.
            reg::CRTC_INT_CNTL => {
                let old = self.regs[off];
                let pending = old & VBLANK_INT & !v;
                self.regs[off] = (v & !(VBLANK | VBLANK_INT)) | (old & VBLANK) | pending;
            }
            0xC0 => {
                self.dac_write = v;
                self.dac_phase = 0;
            }
            // DAC_MASK: stored, and applied to the pixel value in `frame`.
            0xC2 => self.regs[off] = v,
            0xC3 => {
                self.dac_read = v;
                self.dac_phase = 0;
            }
            0xC1 => {
                self.palette[usize::from(self.dac_write)][usize::from(self.dac_phase)] = v;
                self.step_dac(true);
            }
            _ => self.regs[off] = v,
        }
    }

    fn set_half(&mut self, r: usize, high: bool, from: usize) {
        let v = (self.reg32(from) & 0xFFFF) as u16;
        let o = 0x400 + r + if high { 2 } else { 0 };
        self.regs[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }

    /// Bytes for the host draw in progress, in video RAM order: whole
    /// pixels are placed, row after row; what comes after the last pixel
    /// (the padding of the final word) is dropped.
    fn host_data(&mut self, bytes: &[u8]) {
        let Some((d, mut k)) = self.host_draw else {
            return;
        };
        if d.bytes == 0 {
            self.host_draw = None;
            return;
        }
        if d.mono_host() {
            // One bit a pixel, the leftmost in bit 7; with byte alignment
            // the bits left in a byte at the end of a row are skipped.
            let width = d.width.max(1) as usize;
            for b in bytes {
                for bit in 0..8 {
                    if k >= d.host_pixels() {
                        break;
                    }
                    if d.put_host_bit(&mut self.vram, k, b & (0x80 >> bit) != 0) {
                        self.engine_pixels += 1;
                    }
                    k += 1;
                    if d.byte_align && k % width == 0 {
                        break;
                    }
                }
            }
            self.host_draw = (k < d.host_pixels()).then_some((d, k));
            return;
        }
        for b in bytes {
            if k >= d.host_pixels() {
                break;
            }
            self.host_partial.push(*b);
            if self.host_partial.len() == d.bytes {
                if d.put_host_pixel(&mut self.vram, k, &self.host_partial) {
                    self.engine_pixels += 1;
                }
                self.host_partial.clear();
                k += 1;
            }
        }
        self.host_draw = (k < d.host_pixels()).then_some((d, k));
    }

    /// A byte of a drawing engine register (block 0 offset `r`) was
    /// written: the single-coordinate registers are views of the combined
    /// ones, and the last byte of `DST_HEIGHT_WIDTH` starts the draw
    /// (see [`crate::ati2d`]).
    fn engine_write(&mut self, r: usize) {
        use crate::ati2d::reg as e;
        // (The host data itself is left out of the log.)
        if r & 3 == 3 && !(e::HOST_DATA0..e::HOST_CNTL).contains(&r) {
            let v = self.reg32(r & !3);
            if let Some(log) = self.engine_log.as_mut() {
                log.push(((r & !3) as u16, v));
            }
        }
        match r & !3 {
            e::DST_X => self.set_half(e::DST_Y_X, true, e::DST_X),
            e::DST_Y => self.set_half(e::DST_Y_X, false, e::DST_Y),
            e::DST_WIDTH => self.set_half(e::DST_HEIGHT_WIDTH, true, e::DST_WIDTH),
            e::DST_HEIGHT => self.set_half(e::DST_HEIGHT_WIDTH, false, e::DST_HEIGHT),
            e::SRC_X => self.set_half(e::SRC_Y_X, true, e::SRC_X),
            e::SRC_Y => self.set_half(e::SRC_Y_X, false, e::SRC_Y),
            e::SC_LEFT => self.set_half(e::SC_LEFT_RIGHT, false, e::SC_LEFT),
            e::SC_RIGHT => self.set_half(e::SC_LEFT_RIGHT, true, e::SC_RIGHT),
            e::SC_TOP => self.set_half(e::SC_TOP_BOTTOM, false, e::SC_TOP),
            e::SC_BOTTOM => self.set_half(e::SC_TOP_BOTTOM, true, e::SC_BOTTOM),
            _ => {}
        }
        if r == e::GUI_TRAJ_CNTL + 3 {
            // The combined register: `DST_CNTL` in its low half, the low
            // bits of `SRC_CNTL` from bit 16, the pattern control from
            // bit 24. The Mac OS driver sets the directions only here.
            let v = self.reg32(e::GUI_TRAJ_CNTL);
            let put = |regs: &mut [u8; 0x800], at: usize, v: u32| {
                regs[0x400 + at..0x400 + at + 4].copy_from_slice(&v.to_le_bytes());
            };
            put(&mut self.regs, e::DST_CNTL, v & 0x7FFF);
            let src = (self.reg32(e::SRC_CNTL) & !0x1F) | ((v >> 16) & 0x1F);
            put(&mut self.regs, e::SRC_CNTL, src);
            put(&mut self.regs, e::PAT_CNTL, (v >> 24) & 7);
        }
        // A draw starts with the write of the rectangle's size, or of its
        // width alone (the height stays: the Mac OS driver draws the
        // screen's rounded corners as rows that way).
        if r == e::DST_HEIGHT_WIDTH + 3 || r == e::DST_WIDTH + 3 {
            let d = crate::ati2d::Draw::from_regs(|n| self.reg32(n));
            // `SRC_CNTL` bit 13 (colour register write): the "draw" loads
            // the video RAM's block-write colour register and leaves the
            // pixels alone (the Mac OS driver does a 4-pixel one at the
            // left edge before each block-write fill).
            self.host_draw = None;
            self.host_partial.clear();
            if self.reg32(e::SRC_CNTL) & 0x2000 != 0 {
                // Nothing to draw.
            } else if d.from_host() {
                // The pixels follow through `HOST_DATA`.
                self.host_draw = Some((d, 0));
            } else {
                self.engine_pixels += d.run(&mut self.vram) as u64;
            }
            self.engine_draws += 1;
            // The destination moves on by the height, as on the chip.
            let y = if d.top_to_bottom {
                d.dst_y + d.height
            } else {
                d.dst_y - d.height
            };
            let o = 0x400 + e::DST_Y_X;
            self.regs[o..o + 2].copy_from_slice(&(y as u16).to_le_bytes());
        }
    }

    /// The start of a vertical blank (60 times a second): the interrupt
    /// flag goes up.
    pub fn vblank(&mut self) {
        self.regs[0x400 + reg::CRTC_INT_CNTL] |= VBLANK_INT;
        self.vblanks += 1;
    }

    /// The chip's interrupt line (PCI INTA, Heathrow interrupt 22): a
    /// vertical blank happened and its interrupt is enabled.
    pub fn irq(&self) -> bool {
        let v = self.regs[0x400 + reg::CRTC_INT_CNTL];
        v & VBLANK_INT_EN != 0 && v & VBLANK_INT != 0
    }

    /// The DAC mask register (ANDed with every palette index).
    pub fn dac_mask(&self) -> u8 {
        self.regs[0x400 + reg::DAC_REGS + 2]
    }

    /// The picture as the frontends take it: indexed bytes or direct
    /// colour straight from video RAM. (width, height, bits per pixel,
    /// frame start, bytes per line), with the start clipped to the VRAM.
    pub fn scanout(&self) -> Option<(usize, usize, usize, &[u8], usize)> {
        let (w, h, bpp, start, stride) = self.mode()?;
        let end = start + stride * (h - 1) + w * bpp.div_ceil(8);
        let bytes = self.vram.get(start..end)?;
        Some((w, h, bpp, bytes, stride))
    }

    /// A 32-bit register of block 0.
    pub fn reg32(&self, r: usize) -> u32 {
        let o = 0x400 + r;
        u32::from_le_bytes([
            self.regs[o],
            self.regs[o + 1],
            self.regs[o + 2],
            self.regs[o + 3],
        ])
    }

    /// A PLL register (diagnostics).
    pub fn pll(&self, n: usize) -> u8 {
        self.pll[n & 63]
    }

    /// The programmed mode: (width, height, bits per pixel, frame start in
    /// VRAM, bytes per line). `None` until the CRTC has a size and a depth
    /// this model draws (8, 15/16, 32 bits).
    pub fn mode(&self) -> Option<(usize, usize, usize, usize, usize)> {
        let width = (((self.reg32(reg::CRTC_H_TOTAL_DISP) >> 16) & 0xFF) as usize + 1) * 8;
        let height = ((self.reg32(reg::CRTC_V_TOTAL_DISP) >> 16) & 0x7FF) as usize + 1;
        let bpp = match (self.reg32(reg::CRTC_GEN_CNTL) >> 8) & 7 {
            2 => 8,
            3 => 15,
            4 => 16,
            6 => 32,
            _ => return None,
        };
        let op = self.reg32(reg::CRTC_OFF_PITCH);
        let start = (op & 0xF_FFFF) as usize * 8;
        let pitch_px = ((op >> 22) & 0x3FF) as usize * 8;
        if width <= 8 || height <= 1 || pitch_px < width {
            return None;
        }
        Some((width, height, bpp, start, pitch_px * bpp.div_ceil(8)))
    }

    /// The picture the CRTC would show, or `None` before a mode is set.
    pub fn frame(&self) -> Option<Frame> {
        let mut pixels = Vec::new();
        let (width, height) = self.render_xrgb(&mut pixels)?;
        Some(Frame {
            width,
            height,
            pixels,
        })
    }

    /// Render the picture as `00RRGGBB` words into `out` (resized to
    /// width x height; a frontend keeps the buffer between frames) with the
    /// hardware cursor on top. Returns the size, or `None` before a mode is
    /// set.
    pub fn render_xrgb(&self, out: &mut Vec<u32>) -> Option<(usize, usize)> {
        let (width, height, bpp, start, stride) = self.mode()?;
        out.resize(width * height, 0);
        let mask = usize::from(self.dac_mask());
        let bytes = bpp.div_ceil(8);
        for y in 0..height {
            let row = start + y * stride;
            let Some(src) = self.vram.get(row..row + width * bytes) else {
                out[y * width..(y + 1) * width].fill(0);
                continue;
            };
            let dst = &mut out[y * width..(y + 1) * width];
            match bpp {
                8 => {
                    for (d, p) in dst.iter_mut().zip(src) {
                        let [r, g, b] = self.palette[usize::from(*p) & mask];
                        *d = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
                    }
                }
                15 | 16 => {
                    // Big-endian 1-5-5-5 as the Mac OS draws it.
                    for (d, p) in dst.iter_mut().zip(src.as_chunks::<2>().0) {
                        let v = u32::from(p[0]) << 8 | u32::from(p[1]);
                        let c = |s: u32| ((v >> s) & 31) * 255 / 31;
                        *d = c(10) << 16 | c(5) << 8 | c(0);
                    }
                }
                _ => {
                    for (d, p) in dst.iter_mut().zip(src.as_chunks::<4>().0) {
                        *d = u32::from(p[1]) << 16 | u32::from(p[2]) << 8 | u32::from(p[3]);
                    }
                }
            }
        }
        self.draw_cursor(out, width, height);
        Some((width, height))
    }

    /// The hardware cursor: enabled by `GEN_TEST_CNTL` bit 7; a 64x64
    /// image of 2-bit pixels at `CUR_OFFSET` * 8 in video RAM, 16 bytes a
    /// row with the leftmost pixel in the low bits of each byte (0 = colour
    /// 0, 1 = colour 1, 2 = transparent, 3 = the complement of the
    /// picture); `CUR_HORZ_VERT_POSN` is where its visible part starts.
    /// `CUR_HORZ_VERT_OFF` bits 5-0 skip that many columns at the left of
    /// each row; bits 21-16 take that many rows off the image's height. A
    /// driver whose pointer is above the top edge advances `CUR_OFFSET`
    /// past the hidden rows itself (as Linux's atyfb does, two quadwords
    /// a row) and sets the vertical offset to their number: the rows are
    /// not skipped a second time here. Skipping them again read past the
    /// image's end and drew a dotted line under a pointer at the top of
    /// the screen. The colours are `RRGGBB00`.
    fn draw_cursor(&self, out: &mut [u32], width: usize, height: usize) {
        if self.reg32(reg::GEN_TEST_CNTL) & 0x80 == 0 {
            return;
        }
        let colour = |r: usize| self.reg32(r) >> 8;
        let (c0, c1) = (colour(reg::CUR_CLR0), colour(reg::CUR_CLR1));
        let base = (self.reg32(reg::CUR_OFFSET) & 0xF_FFFF) as usize * 8;
        let posn = self.reg32(reg::CUR_HORZ_VERT_POSN);
        let (px, py) = ((posn & 0x7FF) as usize, ((posn >> 16) & 0x7FF) as usize);
        let off = self.reg32(reg::CUR_HORZ_VERT_OFF);
        let (ox, oy) = ((off & 0x3F) as usize, ((off >> 16) & 0x3F) as usize);
        for cy in 0..64 - oy {
            let y = py + cy;
            if y >= height {
                break;
            }
            for cx in ox..64 {
                let x = px + cx - ox;
                if x >= width {
                    break;
                }
                let Some(b) = self.vram.get(base + cy * 16 + cx / 4) else {
                    return;
                };
                let d = &mut out[y * width + x];
                match (b >> (2 * (cx % 4))) & 3 {
                    0 => *d = c0,
                    1 => *d = c1,
                    2 => {}
                    _ => *d ^= 0x00FF_FFFF,
                }
            }
        }
    }
}

impl Frame {
    /// A binary PPM (P6) of the picture.
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        for p in &self.pixels {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        out
    }
}
