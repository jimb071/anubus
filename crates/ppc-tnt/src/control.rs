//! Control, the on-board video of the 7500, 8500 and 9500, and the
//! RaDACal, its colour lookup table and DAC.
//!
//! Control sits on the Chaos bus (device 11, `106B:0003`). Its registers
//! are in its BAR1 window: one 32-bit little-endian register every 16
//! bytes, the 512-byte block repeated through the 4 KB. Its video RAM is
//! behind BAR2 (64 MB of address space): a little-endian aperture at `+0`,
//! which swaps the bytes of each pixel, and the big-endian one at
//! `+0x80_0000`, which the Mac OS uses. The RaDACal is on Grand Central's
//! I/O bus at `+0x1B000`: an address register, the cursor's colours, an
//! indirect register (the address selects which) and the colour table, one
//! byte each, 16 bytes apart. See docs/power-mac-8500.md, "Control video".

/// Control's registers by index (byte offset / 16).
pub mod reg {
    /// The line being scanned (read-only).
    pub const VCOUNT: usize = 0x00;
    /// Vertical timing, in half lines: start of blanking (the end of the
    /// active picture), end of blanking (its start), the period.
    pub const VSBLANK: usize = 0x02;
    pub const VEBLANK: usize = 0x03;
    pub const VSSYNC: usize = 0x06;
    pub const VPERIOD: usize = 0x07;
    /// The pipeline delay (which decides where pixel 0 is fetched).
    pub const PIPED: usize = 0x08;
    /// Horizontal timing, in units of two pixels (of the RaDACal's clock
    /// divider): the period, start and end of blanking, sync.
    pub const HPERIOD: usize = 0x09;
    pub const HSBLANK: usize = 0x0A;
    pub const HEBLANK: usize = 0x0B;
    pub const HSSYNC: usize = 0x0D;
    /// A counter test register (reads 0).
    pub const CNTTST: usize = 0x11;
    /// The timing generator's control: bit 10 stops it (the screen goes
    /// dark), bits 0-8 load and stop the counters and set sync polarity.
    pub const CTRL: usize = 0x12;
    /// The frame's start in VRAM (32-byte units).
    pub const START_ADDR: usize = 0x13;
    /// Bytes from one line to the next (32-byte units).
    pub const PITCH: usize = 0x14;
    /// Monitor sense: bits 2-0 the levels driven, bits 5-3 the drivers
    /// turned off (one per line), bits 8-6 the lines as read.
    pub const MON_SENSE: usize = 0x15;
    /// VRAM and output enables: bit 0 progressive scan, bit 6 the wide
    /// (128-bit, both banks) VRAM bus, bit 11 blanking off.
    pub const VRAM_ATTR: usize = 0x16;
    pub const MODE: usize = 0x17;
    pub const RFRCNT: usize = 0x18;
    /// The interrupt enable: bit 2 the VBL interrupt, bit 3 clears it when
    /// it goes from 1 to 0.
    pub const INT_ENABLE: usize = 0x19;
    /// The interrupt status (read-only): bit 2 the VBL.
    pub const INT_STATUS: usize = 0x1A;
}

/// Control's register write masks, by index (DingusPPC's; the rest 12 bits).
fn reg_mask(r: usize) -> u32 {
    match r {
        reg::PIPED => 0x3FF,
        0x0E => 0xFF,
        reg::CTRL => 0x7FF,
        reg::START_ADDR => 0x3F_FFE0,
        reg::PITCH => 0x7FE0,
        reg::MON_SENSE => 0x3F,
        reg::MODE => 3,
        reg::RFRCNT => 0x3FF,
        reg::INT_ENABLE => 0xF,
        _ => 0xFFF,
    }
}

const CTRL_DISABLE_TIMING: u32 = 1 << 10;
const ATTR_PROGRESSIVE: u32 = 1;
/// The standard VRAM bank turned off (the optional bank alone).
const ATTR_STD_BANK_OFF: u32 = 1 << 3;
const ATTR_WIDE: u32 = 1 << 6;
const INT_VBL: u32 = 1 << 2;
const INT_VBL_CLEAR: u32 = 1 << 3;

/// The big-endian aperture's offset in BAR2's window.
pub const BE_APERTURE: u32 = 0x80_0000;
/// One VRAM bank.
pub const BANK: usize = 0x20_0000;

/// The RaDACal's indirect registers (reached by writing the number to the
/// address register, then the value to the `dat` register).
pub mod dac {
    pub const CURSOR_POS_HI: u8 = 0x10;
    pub const CURSOR_POS_LO: u8 = 0x11;
    /// Bit 1 the hardware cursor ([`CURSOR_ON`]), bits 3-2 the depth (0 8 bits, 1 16, 2
    /// 32), bits 7-6 the clock divider (0 two pixels a clock).
    pub const MISC_CTRL: u8 = 0x20;
    pub const DBL_BUF_CTRL: u8 = 0x21;
    /// [`MISC_CTRL`]'s hardware cursor bit.
    pub const CURSOR_ON: u8 = 0x02;
    pub const TEST_CTRL: u8 = 0x22;
    /// The vendor (chip) ID: 0x3C for the RaDACal.
    pub const VENDOR_ID: u8 = 0x40;
    pub const RADACAL_ID: u8 = 0x3C;
}

pub use mac_devices::sense::Monitor;

/// The RaDACal: 256 colours of 8-bit red, green and blue, the cursor's
/// colours and the indirect registers.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Radacal {
    pub addr: u8,
    /// Which of red, green and blue comes next.
    comp: u8,
    /// The colour being written, until its blue arrives.
    pending: [u8; 3],
    #[serde(with = "mac_devices::bytes::palette")]
    pub clut: [[u8; 3]; 256],
    pub cursor_clut: [[u8; 3]; 8],
    #[serde(with = "mac_devices::bytes")]
    pub regs: [u8; 256],
}

impl Default for Radacal {
    fn default() -> Self {
        Radacal {
            addr: 0,
            comp: 0,
            pending: [0; 3],
            clut: [[0; 3]; 256],
            cursor_clut: [[0; 3]; 8],
            regs: [0; 256],
        }
    }
}

impl Radacal {
    /// A read of register `r` (0 address, 1 cursor colours, 2 indirect, 3
    /// colour table).
    pub fn read(&mut self, r: u32) -> u8 {
        match r & 3 {
            0 => self.addr,
            1 => {
                let v = self.cursor_clut[usize::from(self.addr & 7)][usize::from(self.comp)];
                self.step();
                v
            }
            2 => match self.addr {
                dac::VENDOR_ID => dac::RADACAL_ID,
                a => self.regs[usize::from(a)],
            },
            _ => {
                let v = self.clut[usize::from(self.addr)][usize::from(self.comp)];
                self.step();
                v
            }
        }
    }

    /// Next component; after blue, the next entry.
    fn step(&mut self) {
        self.comp += 1;
        if self.comp == 3 {
            self.comp = 0;
            self.addr = self.addr.wrapping_add(1);
        }
    }

    pub fn write(&mut self, r: u32, v: u8) {
        match r & 3 {
            0 => {
                self.addr = v;
                self.comp = 0;
            }
            2 => self.regs[usize::from(self.addr)] = v,
            r => {
                self.pending[usize::from(self.comp)] = v;
                if self.comp == 2 {
                    if r == 1 {
                        self.cursor_clut[usize::from(self.addr & 7)] = self.pending;
                    } else {
                        self.clut[usize::from(self.addr)] = self.pending;
                    }
                }
                self.step();
            }
        }
    }

    /// Bits per pixel (8, 16 or 32), or `None` for the code with no depth.
    pub fn depth(&self) -> Option<usize> {
        match (self.regs[usize::from(dac::MISC_CTRL)] >> 2) & 3 {
            0 => Some(8),
            1 => Some(16),
            2 => Some(32),
            _ => None,
        }
    }

    /// Pixels per unit of Control's horizontal timing.
    pub fn clock_divider(&self) -> usize {
        1 << (((self.regs[usize::from(dac::MISC_CTRL)] >> 6) + 1) & 3)
    }
}

/// The mode the registers describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: usize,
    pub height: usize,
    /// Bits per pixel: 8 (through the colour table), 16 (1-5-5-5) or 32.
    pub depth: usize,
    /// Byte offset of the top-left pixel in VRAM.
    pub start: usize,
    /// Bytes from one line to the next.
    pub pitch: usize,
    /// Byte offset in VRAM of the hardware cursor's first line, when the
    /// frame is shown 16 bytes in: the 16 bytes before each line's pixel
    /// 0 hold that line of the cursor (see [`Control::render_xrgb`]).
    pub cursor: Option<usize>,
}

/// Control: its registers, video RAM, the RaDACal and the monitor.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Control {
    pub regs: [u32; 32],
    pub vram: Vec<u8>,
    pub dac: Radacal,
    pub monitor: Monitor,
    /// The sense lines as last read (bits 2-0).
    sense: u8,
    /// VIA cycles into the current frame.
    frame_pos: u32,
    pub frames: u64,
    /// Diagnostics: writes through the little- and big-endian apertures,
    /// by size (1, 2, 4 bytes).
    #[serde(skip)]
    pub aperture_writes: [[u64; 3]; 2],
}

/// VIA cycles the VBL interrupt stays raised at the start of a frame when
/// software does not clear it (about the vertical blanking of a 480-line
/// mode).
const VBL_CYCLES: u32 = crate::FRAME_CYCLES / 12;

impl Control {
    /// Control with `vram_mb` (2 or 4) of video RAM.
    pub fn new(vram_mb: usize) -> Control {
        let vram = if vram_mb >= 4 { 2 * BANK } else { BANK };
        let mut c = Control {
            regs: [0; 32],
            vram: vec![0; vram],
            dac: Radacal::default(),
            monitor: Monitor::HIRES_13,
            sense: 0,
            frame_pos: 0,
            frames: 0,
            aperture_writes: [[0; 3]; 2],
        };
        c.update_sense();
        c
    }

    fn update_sense(&mut self) {
        let w = self.regs[reg::MON_SENSE];
        let driven = (((w >> 3) & 7) ^ 7) as u8;
        let levels = (w & 7) as u8 & driven | (driven ^ 7);
        self.sense = self.monitor.sense(driven, levels);
    }

    /// Plug in another monitor (the next sense reading sees it).
    pub fn set_monitor(&mut self, m: Monitor) {
        self.monitor = m;
        self.update_sense();
    }

    /// Register `r` (index), as the little-endian register holds it.
    pub fn read_reg(&self, r: usize) -> u32 {
        match r {
            // The beam is not followed: line 0.
            reg::VCOUNT => 0,
            reg::MON_SENSE => u32::from(self.sense) << 6 | self.regs[r] & 0x3F,
            reg::CNTTST | reg::RFRCNT => 0,
            _ => self.regs[r & 31],
        }
    }

    pub fn write_reg(&mut self, r: usize, v: u32) {
        let r = r & 31;
        if matches!(r, reg::VCOUNT | reg::INT_STATUS) || r > reg::INT_STATUS {
            return;
        }
        let v = v & reg_mask(r);
        if r == reg::INT_ENABLE {
            let was = self.regs[r];
            if was & INT_VBL_CLEAR != 0 && v & INT_VBL_CLEAR == 0 {
                self.regs[reg::INT_STATUS] &= !INT_VBL;
            }
        }
        self.regs[r] = v;
        if r == reg::MON_SENSE {
            self.update_sense();
        }
    }

    /// The VBL interrupt's line to Grand Central.
    pub fn irq(&self) -> bool {
        self.regs[reg::INT_STATUS] & self.regs[reg::INT_ENABLE] & INT_VBL != 0
    }

    /// Whether the timing generator runs (and a picture is shown).
    pub fn enabled(&self) -> bool {
        self.regs[reg::CTRL] & CTRL_DISABLE_TIMING == 0 && self.mode().is_some()
    }

    /// Advance `cycles` VIA cycles: a VBL at the start of each frame while
    /// the display runs, dropped again after the blanking interval.
    pub fn advance(&mut self, cycles: u32) {
        let running = self.enabled();
        self.frame_pos += cycles;
        if self.frame_pos >= VBL_CYCLES && self.frame_pos - cycles < VBL_CYCLES {
            self.regs[reg::INT_STATUS] &= !INT_VBL;
        }
        while self.frame_pos >= crate::FRAME_CYCLES {
            self.frame_pos -= crate::FRAME_CYCLES;
            self.frames += 1;
            if running {
                self.regs[reg::INT_STATUS] |= INT_VBL;
            }
        }
    }

    /// Whether the optional (second) bank is fitted.
    fn optional_bank(&self) -> bool {
        self.vram.len() > BANK
    }

    /// The VRAM byte (standard bank at 0, optional bank at `BANK`) that
    /// address `a` of the wide (128-bit) bus reaches: bit 3 picks the bank,
    /// eight bytes from each in turn; with one bank fitted bit 3 is not
    /// decoded and the bank shows twice. The ROM's probe depends on that: it
    /// writes `'Nano'` at 0 and reads it back at 8 with only one bank.
    fn wide_index(&self, a: u32) -> usize {
        let a = a as usize;
        let within = ((a >> 4) << 3 | a & 7) & (BANK - 1);
        if self.optional_bank() && a & 8 != 0 {
            BANK + within
        } else {
            within
        }
    }

    /// The VRAM byte a big-endian aperture offset reaches, if any. On the
    /// wide bus the aperture is the wide bus's addresses. Otherwise the
    /// 8 MB are four 2 MB windows: the first three show the standard bank,
    /// the fourth the optional one (DingusPPC's decode).
    fn vram_index(&self, off: u32) -> Option<usize> {
        if self.regs[reg::VRAM_ATTR] & ATTR_WIDE != 0 {
            return Some(self.wide_index(off));
        }
        let off = off as usize;
        match (off >> 21) & 3 {
            3 => self.optional_bank().then_some(BANK + (off & (BANK - 1))),
            _ => Some(off & (BANK - 1)),
        }
    }

    /// The VRAM byte the display fetches for frame address `a` (the
    /// address space of `START_ADDR`): the wide bus's, or one bank's (the
    /// optional one when the standard bank is turned off).
    pub fn display_index(&self, a: usize) -> usize {
        let attr = self.regs[reg::VRAM_ATTR];
        if attr & ATTR_WIDE != 0 {
            self.wide_index(a as u32)
        } else if attr & ATTR_STD_BANK_OFF != 0 && self.optional_bank() {
            BANK + (a & (BANK - 1))
        } else {
            a & (BANK - 1)
        }
    }

    /// BAR2's window: the byte at offset `off`, through the little-endian
    /// aperture's swap of the bytes of each pixel.
    fn aperture_index(&self, off: u32) -> Option<usize> {
        let off = off & 0xFF_FFFF;
        if off >= BE_APERTURE {
            return self.vram_index(off - BE_APERTURE);
        }
        let swap = match self.dac.depth() {
            Some(16) => 1,
            Some(32) => 3,
            _ => 0,
        };
        self.vram_index(off ^ swap)
    }

    /// Read `size` bytes of BAR2's window, big-endian.
    pub fn vram_read(&self, off: u32, size: u32) -> u32 {
        (0..size).fold(0, |v, i| {
            v << 8
                | self
                    .aperture_index(off + i)
                    .map_or(0, |a| u32::from(self.vram[a]))
        })
    }

    pub fn vram_write(&mut self, off: u32, size: u32, v: u32) {
        let be = usize::from(off & 0xFF_FFFF >= BE_APERTURE);
        self.aperture_writes[be][(size as usize).min(4) / 2] += 1;
        for i in 0..size {
            if let Some(a) = self.aperture_index(off + i) {
                self.vram[a] = (v >> (8 * (size - 1 - i))) as u8;
            }
        }
    }

    /// The programmed mode, or `None` before the timing registers and the
    /// RaDACal describe a picture.
    pub fn mode(&self) -> Option<Mode> {
        let r = &self.regs;
        let units = r[reg::HSBLANK].checked_sub(r[reg::HEBLANK])? as usize;
        let mut lines = r[reg::VSBLANK].checked_sub(r[reg::VEBLANK])? as usize;
        if r[reg::VRAM_ATTR] & ATTR_PROGRESSIVE != 0 {
            // Half lines.
            lines /= 2;
        }
        let depth = self.dac.depth()?;
        let width = units * self.dac.clock_divider();
        let pitch = r[reg::PITCH] as usize;
        if width < 64 || lines < 64 || pitch * 8 < width * depth {
            return None;
        }
        // Pixel 0 is 16 bytes into the frame unless the pipeline delay
        // already accounts for it (DingusPPC's rule; Linux's controlfb
        // always shows the frame 16 bytes in).
        let skip =
            r[reg::HEBLANK] != r[reg::PIPED] + 1 || depth == 32 || (depth == 16 && width == 1280);
        Some(Mode {
            width,
            height: lines,
            depth,
            start: r[reg::START_ADDR] as usize + if skip { 16 } else { 0 },
            pitch,
            cursor: skip.then_some(r[reg::START_ADDR] as usize),
        })
    }

    /// The picture as `00RRGGBB` words into `out` (resized to width x
    /// height): the size, or `None` while the display is off.
    pub fn render_xrgb(&self, out: &mut Vec<u32>) -> Option<(usize, usize)> {
        if !self.enabled() {
            return None;
        }
        let m = self.mode()?;
        out.clear();
        out.resize(m.width * m.height, 0);
        let bytes = m.depth / 8;
        let mut row = vec![0u8; m.width * bytes];
        for y in 0..m.height {
            let first = m.start + y * m.pitch;
            for (i, b) in row.iter_mut().enumerate() {
                *b = self.vram[self.display_index(first + i)];
            }
            let dst = &mut out[y * m.width..(y + 1) * m.width];
            match m.depth {
                8 => {
                    for (d, p) in dst.iter_mut().zip(&row) {
                        let [r, g, b] = self.dac.clut[usize::from(*p)];
                        *d = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
                    }
                }
                16 => {
                    for (d, p) in dst.iter_mut().zip(row.as_chunks::<2>().0) {
                        let v = u32::from(p[0]) << 8 | u32::from(p[1]);
                        let c = |s: u32| {
                            let c = (v >> s) & 31;
                            c << 3 | c >> 2
                        };
                        *d = c(10) << 16 | c(5) << 8 | c(0);
                    }
                }
                _ => {
                    for (d, p) in dst.iter_mut().zip(row.as_chunks::<4>().0) {
                        *d = u32::from(p[1]) << 16 | u32::from(p[2]) << 8 | u32::from(p[3]);
                    }
                }
            }
            self.draw_cursor(&m, y, dst);
        }
        Some((m.width, m.height))
    }

    /// The RaDACal's hardware cursor over line `y`, when it is on. The Mac
    /// OS's driver uses it (System 7.5.3 turns it on and does not draw the
    /// pointer in the frame): it writes each line's part of the cursor in
    /// the 16 bytes before that line's pixel 0, 32 pixels of 4 bits, the
    /// leftmost in the high half of the first byte. A pixel with bit 3 set
    /// is drawn in the cursor colour its bits 2-0 choose; the others are
    /// clear. The cursor's left edge is the RaDACal's horizontal position
    /// (registers `0x10`-`0x11`); there is no vertical one, the lines that
    /// hold the cursor's pixels being where it is.
    fn draw_cursor(&self, m: &Mode, y: usize, dst: &mut [u32]) {
        let Some(base) = m.cursor else { return };
        let regs = &self.dac.regs;
        if regs[usize::from(dac::MISC_CTRL)] & dac::CURSOR_ON == 0 {
            return;
        }
        let x0 = i16::from_be_bytes([
            regs[usize::from(dac::CURSOR_POS_HI)],
            regs[usize::from(dac::CURSOR_POS_LO)],
        ]) as isize;
        let line = base + y * m.pitch;
        for i in 0..16 {
            let byte = self.vram[self.display_index(line + i)];
            for (k, nib) in [byte >> 4, byte & 15].into_iter().enumerate() {
                if nib & 8 == 0 {
                    continue;
                }
                let x = x0 + (2 * i + k) as isize;
                if let Some(d) = usize::try_from(x).ok().and_then(|x| dst.get_mut(x)) {
                    let [r, g, b] = self.dac.cursor_clut[usize::from(nib & 7)];
                    *d = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
                }
            }
        }
    }
}
