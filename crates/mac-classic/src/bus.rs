//! The compact Macs' 24-bit address decoder and the devices behind it:
//! the SE and Classic, and with `original` set the 128K, 512K and Plus.

use mac_cpu_68k::Bus;
use mac_devices::direct_input::{KbEvent, Keyboard, MouseEdge, QuadMouse};
use mac_devices::{AdbTransceiver, Iwm, Ncr5380, Rtc, Scc, Swim, Via6522};

/// ROM sizes the SE-family bus accepts (mirrored through $4xxxxx).
pub const ROM_SIZE: usize = 0x4_0000;
/// The Macintosh 128K and 512K's ROM.
pub const ROM_SIZE_64K: usize = 0x1_0000;
/// The Macintosh Plus's ROM.
pub const ROM_SIZE_128K: usize = 0x2_0000;
/// The Plus's 2.5 MB: 2 MB in one bank of SIMMs, 512 KB in the other.
pub const RAM_2_5_MB: usize = 0x28_0000;
/// The RAM sizes of the Plus.
pub const PLUS_RAM_SIZES: [usize; 4] = [0x10_0000, 0x20_0000, RAM_2_5_MB, 0x40_0000];
/// VIA port A bit 4 on the 128K, 512K and Plus: the boot overlay (1 = ROM at 0).
pub const PA_OVERLAY: u8 = 0x10;
pub const ADDR_MASK: u32 = 0x00FF_FFFF;

/// VIA port A bits.
pub const PA_PAGE2: u8 = 0x40; // 0 selects the alternate video buffer
/// PA4 selects the internal (1) or external (0) floppy drive on the SE; the
/// boot overlay is not under VIA control (the first ROM access clears it).
pub const PA_DRIVE_SEL: u8 = 0x10;
/// VIA port B bits (RTC lines).
/// VIA port A: sound volume (bits 2:0) and sound-buffer select (bit 3,
/// 0 = alternate buffer). Port B bit 7 disables the sound generator.
pub const PA_VOLUME_MASK: u8 = 0x07;
pub const PA_SOUND_PAGE2: u8 = 0x08;
pub const PB_SOUND_OFF: u8 = 0x80;
/// Samples (one per video line, high byte of each word) per frame.
pub const SOUND_SAMPLES: usize = 370;
pub const PB_RTC_DATA: u8 = 0x01;
pub const PB_RTC_CLK: u8 = 0x02;
pub const PB_RTC_ENB: u8 = 0x04;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct SeBus {
    pub ram: Vec<u8>,
    /// Not part of a save state (the ROM stays what the machine was built with).
    #[serde(skip)]
    pub rom: Vec<u8>,
    pub via: Via6522,
    pub rtc: Rtc,
    pub scc: Scc,
    pub iwm: Iwm,
    /// The SE FDHD's SWIM, which then takes the IWM's addresses and runs
    /// the floppy drives for the ROM's own driver (no driver hooks).
    #[serde(default)]
    pub swim: Option<Swim>,
    /// CPU cycles since power-on, at the start of the instruction running:
    /// the SWIM's clock (the disks turn in real time).
    #[serde(default)]
    pub clock: u64,
    /// Disks the SWIM's drives pushed out (by the driver's eject command)
    /// and the machine has not taken yet: [internal, external].
    #[serde(default)]
    pub swim_ejected: [Option<Vec<u8>>; 2],
    pub scsi: Ncr5380,
    pub adb: AdbTransceiver,
    /// Inserted floppy: 512-byte sectors, no tags (800K = 1600 sectors).
    pub floppy: Option<Vec<u8>>,
    /// Floppy in the external drive.
    pub floppy2: Option<Vec<u8>>,
    /// Boot overlay: ROM mirrored at $000000.
    pub overlay: bool,
    fault: bool,
    /// Number of bus errors raised (diagnostics).
    pub bus_errors: u32,
    /// Raise a bus error for unmapped accesses. Off by default: the SE has
    /// no bus-error circuitry for open space (the ROM probes $F80000 for a
    /// factory-test ROM and expects to read back garbage, not a fault).
    pub fault_on_unmapped: bool,
    /// First few faulting addresses (diagnostics).
    pub fault_log: Vec<u32>,
    last_pb: u8,
    last_addr: u32,
    /// Address of the instruction being executed (diagnostics).
    pub cur_pc: u32,
    /// Device accesses: (pc, address, value, is_write). Enabled by `io_log_limit`.
    pub io_log: Vec<(u32, u32, u8, bool)>,
    pub io_log_limit: usize,
    /// The Macintosh 128K or 512K: the overlay is VIA PA4, the keyboard is
    /// on the VIA's shift register and the mouse on the SCC and PB3-5; no
    /// SCSI, no ADB; the IWM's own line picks the floppy drive.
    #[serde(default)]
    pub original: bool,
    #[serde(default)]
    pub keyboard: Keyboard,
    #[serde(default)]
    pub mouse: QuadMouse,
    /// The Macintosh Plus: the 128K and 512K's board (`original`) with the
    /// NCR 5380 at `$580000`, a 128 KB ROM, 800K drives and the M0110A
    /// keyboard (arrows and keypad).
    #[serde(default)]
    pub plus: bool,
}

impl SeBus {
    pub fn new(rom: Vec<u8>, ram_size: usize) -> Self {
        assert!(
            (ram_size.is_power_of_two() && ram_size <= 0x40_0000) || ram_size == RAM_2_5_MB,
            "RAM must be a power of two up to 4 MB, or 2.5 MB"
        );
        assert!(
            matches!(
                rom.len(),
                ROM_SIZE_64K | ROM_SIZE_128K | ROM_SIZE | 0x8_0000
            ),
            "ROM must be 64 KB, 128 KB, 256 KB or 512 KB"
        );
        let mut b = SeBus {
            ram: vec![0; ram_size],
            rom,
            via: Via6522::new(),
            rtc: Rtc::with_default_pram(),
            scc: Scc::new(),
            iwm: Iwm::new(),
            swim: None,
            clock: 0,
            swim_ejected: [None, None],
            scsi: Ncr5380::default(),
            adb: AdbTransceiver::new(),
            floppy: None,
            floppy2: None,
            overlay: true,
            fault: false,
            bus_errors: 0,
            fault_on_unmapped: false,
            fault_log: Vec::new(),
            last_pb: 0,
            last_addr: 0,
            cur_pc: 0,
            io_log: Vec::new(),
            io_log_limit: 0,
            original: false,
            keyboard: Keyboard::new(),
            mouse: QuadMouse::new(),
            plus: false,
        };
        b.reset();
        b
    }

    /// The bus of the Macintosh Plus: the 128K and 512K's (see `original`)
    /// with the 5380 SCSI chip, a 128 KB ROM and 1, 2, 2.5 or 4 MB of RAM.
    pub fn new_plus(rom: Vec<u8>, ram_size: usize) -> Self {
        assert_eq!(rom.len(), ROM_SIZE_128K, "the Plus has a 128 KB ROM");
        assert!(
            PLUS_RAM_SIZES.contains(&ram_size),
            "the Plus takes 1, 2, 2.5 or 4 MB"
        );
        let mut b = Self::new(rom, ram_size);
        b.original = true;
        b.plus = true;
        b.reset();
        b
    }

    /// Whether the board has the 5380 SCSI chip (all but the 128K and 512K).
    pub fn has_scsi(&self) -> bool {
        !self.original || self.plus
    }

    /// The index in `ram` of address `a` (24-bit, in the RAM space). RAM
    /// repeats through the space: a power-of-two size wraps at its size.
    /// The Plus's 2.5 MB is two banks: the first 2 MB, then the 512 KB
    /// bank repeated up to `$3FFFFF` (the ROM's sizing finds its end at
    /// `$280000`).
    pub fn ram_index(&self, a: u32) -> usize {
        let a = a as usize;
        let len = self.ram.len();
        if len.is_power_of_two() {
            return a & (len - 1);
        }
        let a = a & 0x3F_FFFF;
        const BANK_A: usize = 0x20_0000;
        if a < BANK_A {
            a
        } else {
            BANK_A + (a - BANK_A) % (len - BANK_A)
        }
    }

    /// The bus of the Macintosh 128K or 512K (a 64 KB ROM; see `original`).
    pub fn new_original(rom: Vec<u8>, ram_size: usize) -> Self {
        assert_eq!(
            rom.len(),
            ROM_SIZE_64K,
            "the 128K and 512K have a 64 KB ROM"
        );
        let mut b = Self::new(rom, ram_size);
        b.original = true;
        b.reset();
        b
    }

    pub fn reset(&mut self) {
        self.via.reset();
        // Input pins with their pull-ups/external levels at reset: the
        // overlay line reads high, as do the SCC request and video page lines.
        self.via.pa_in = 0xFF;
        // PB3 = ADB interrupt line (idle high); everything else high.
        self.via.pb_in = 0xFF;
        self.overlay = true;
        self.adb = AdbTransceiver::new();
        if self.original {
            // PB3-5 are the mouse's; PB6 (horizontal blanking) reads low.
            // The Plus came with the M0110A, which has arrows and a keypad.
            self.keyboard = if self.plus {
                Keyboard::new_m0110a()
            } else {
                Keyboard::new()
            };
            self.via.pb_in = 0x87 | self.mouse.pb_bits();
        }
        self.last_pb = self.via.pb_pins();
    }

    /// The 128K and 512K's keyboard and mouse for `cycles` (see `original`).
    pub fn advance_direct_input(&mut self, cycles: u32) {
        match self.keyboard.advance(cycles, self.via.acr) {
            Some(KbEvent::Sent) => self.via.raise(mac_devices::via6522::IRQ_SR),
            Some(KbEvent::Reply(v)) => {
                self.via.sr = v;
                self.via.raise(mac_devices::via6522::IRQ_SR);
            }
            None => {}
        }
        // SCC channel A (index 1) carries X1, channel B (0) Y1.
        let (x_busy, y_busy) = (self.scc.ext_pending(1), self.scc.ext_pending(0));
        match self.mouse.advance(cycles, x_busy, y_busy) {
            Some(MouseEdge::X(level)) => self.scc.set_dcd(1, level),
            Some(MouseEdge::Y(level)) => self.scc.set_dcd(0, level),
            None => {}
        }
        self.via.pb_in = (self.via.pb_in & !0x38) | self.mouse.pb_bits();
    }

    /// Re-evaluate everything driven by VIA output pins.
    fn sync_via_pins(&mut self) {
        if self.original {
            if std::mem::take(&mut self.via.sr_written) {
                self.keyboard.sr_written(self.via.sr, self.via.acr);
            }
            self.overlay = self.via.pa_pins() & PA_OVERLAY != 0;
            let pb = self.via.pb_pins();
            if pb != self.last_pb || self.via.ddrb != 0 {
                let enb_low = pb & PB_RTC_ENB == 0;
                self.rtc
                    .update(enb_low, pb & PB_RTC_CLK != 0, pb & PB_RTC_DATA != 0);
                self.last_pb = pb;
            }
            return;
        }
        // ADB: shift-register writes and ST1:ST0 (PB5:PB4) state changes.
        if std::mem::take(&mut self.via.sr_written) {
            self.adb.sr_pc = self.cur_pc;
            self.adb.sr_written(self.via.sr, self.via.acr);
        }
        self.adb
            .set_state((self.via.pb_pins() >> 4) & 3, self.via.acr);
        self.update_adb_int();
        let pb = self.via.pb_pins();
        if pb != self.last_pb || self.via.ddrb != 0 {
            let enb_low = pb & PB_RTC_ENB == 0;
            self.rtc
                .update(enb_low, pb & PB_RTC_CLK != 0, pb & PB_RTC_DATA != 0);
            self.last_pb = pb;
        }
    }

    /// RAM offset of the sound buffer the generator plays: main buffer at
    /// RAM_TOP - $300, alternate at RAM_TOP - $5F00 (selected by PA3 = 0).
    /// The `.Sony` driver's current drive number (word at +18 of its globals,
    /// pointed to by the low-memory vector at $134).
    fn sony_current_drive(&self) -> u16 {
        let word = |a: usize| {
            let a = self.ram_index(a as u32);
            u16::from_be_bytes([self.ram[a], self.ram[a + 1]])
        };
        let g = (usize::from(word(0x134)) << 16 | usize::from(word(0x136))) & 0xFF_FFFF;
        if g < 0x1000 || g + 20 > self.ram.len() {
            return 0;
        }
        word(g + 18)
    }

    pub fn sound_offset(&self) -> usize {
        let main = self.ram.len() - 0x300;
        // Only the 128K, 512K and Plus have the second sound buffer. On the
        // SE the line picks the modem port's clock, and the Classic's board
        // holds it low to name the model.
        if !self.original || self.via.pa_pins() & PA_SOUND_PAGE2 != 0 {
            main
        } else {
            main - 0x5C00
        }
    }

    /// Volume 0..=7 from VIA PA2:0.
    pub fn sound_volume(&self) -> u8 {
        self.via.pa_pins() & PA_VOLUME_MASK
    }

    pub fn sound_muted(&self) -> bool {
        self.via.pb_pins() & PB_SOUND_OFF != 0
    }

    /// Append this frame's sound samples (signed 16-bit mono, one per video
    /// line = 22,254.5 Hz) to `out`.
    pub fn sample_frame(&self, out: &mut Vec<i16>) {
        if self.sound_muted() {
            out.extend(std::iter::repeat_n(0, SOUND_SAMPLES));
            return;
        }
        let off = self.sound_offset();
        let vol = i32::from(self.sound_volume());
        for i in 0..SOUND_SAMPLES {
            // Each 16-bit word holds one sample in its high byte.
            let unsigned = i32::from(self.ram[off + 2 * i]);
            out.push((((unsigned - 128) * 256 * vol) / 7) as i16);
        }
    }

    /// PB3 is the transceiver's INT output.
    pub fn update_adb_int(&mut self) {
        let level = self.adb.int_level();
        self.via.pb_in = (self.via.pb_in & !0x08) | if level { 0x08 } else { 0 };
    }

    /// Advance ADB timing; completes shift-register transfers.
    pub fn advance_adb(&mut self, cycles: u32) {
        if let Some(done) = self.adb.advance(cycles) {
            if let Some(v) = done.value {
                self.via.sr = v;
            }
            self.via.raise(mac_devices::via6522::IRQ_SR);
            self.update_adb_int();
        }
    }

    pub fn screen_offset(&self) -> usize {
        let main = self.ram.len() - 0x5900;
        if self.via.pa_pins() & PA_PAGE2 != 0 {
            main
        } else {
            main - 0x8000
        }
    }

    /// What a read of `addr` would return, for RAM and ROM only, without
    /// a read's side effects (the ROM-space access that ends the overlay,
    /// the access log): `None` for the devices. A debugger's view.
    pub fn peek8(&self, addr: u32) -> Option<u8> {
        let a = Self::mask(addr);
        match a >> 20 {
            0..=3 if self.overlay => Some(self.rom[(a as usize) & (self.rom.len() - 1)]),
            0..=3 => Some(self.ram[self.ram_index(a)]),
            4 => Some(self.rom_byte(a)),
            6 | 7 if self.original && self.overlay => Some(self.ram[self.ram_index(a)]),
            _ => None,
        }
    }

    fn mask(addr: u32) -> u32 {
        addr & ADDR_MASK
    }

    fn read_byte(&mut self, addr: u32) -> u8 {
        let v = self.read_byte_inner(addr);
        if self.io_log.len() < self.io_log_limit && (addr & ADDR_MASK) >= 0x50_0000 {
            let e = (self.cur_pc, addr & ADDR_MASK, v, false);
            if self.io_log.last() != Some(&e) {
                self.io_log.push(e);
            }
        }
        v
    }

    fn read_byte_inner(&mut self, addr: u32) -> u8 {
        let a = Self::mask(addr);
        self.last_addr = a;
        match a >> 20 {
            0..=3 => {
                if self.overlay {
                    self.rom[(a as usize) & (self.rom.len() - 1)]
                } else {
                    self.ram[self.ram_index(a)]
                }
            }
            4 => {
                // First access to the real ROM space switches the overlay off
                // (the hardware latch the ROM relies on before RAM tests).
                // On the 128K and 512K the overlay is VIA PA4.
                if !self.original {
                    self.overlay = false;
                }
                self.rom_byte(a)
            }
            // While the overlay is on, the 128K and 512K's RAM is at $600000.
            6 | 7 if self.original && self.overlay => self.ram[self.ram_index(a)],
            5 => {
                if a >= 0x58_0000 && self.has_scsi() {
                    self.scsi.read(((a >> 4) & 7) as u8, a & 0x200 != 0)
                } else {
                    self.unmapped()
                }
            }
            8 | 9 => self.scc_read(a),
            0xC | 0xD if self.swim.is_some() => self.swim_access(((a >> 9) & 0xF) as u8, None),
            0xC | 0xD => {
                self.iwm_lines();
                self.iwm.drive = self.sony_current_drive();
                self.iwm.read(((a >> 9) & 0xF) as u8)
            }
            0xE if a >= 0xE8_0000 => {
                let v = self.via_read(((a >> 9) & 0xF) as u8);
                self.sync_via_pins();
                v
            }
            _ => self.unmapped(),
        }
    }

    fn write_byte(&mut self, addr: u32, val: u8) {
        if self.io_log.len() < self.io_log_limit && (addr & ADDR_MASK) >= 0x50_0000 {
            self.io_log.push((self.cur_pc, addr & ADDR_MASK, val, true));
        }
        self.write_byte_inner(addr, val);
    }

    fn write_byte_inner(&mut self, addr: u32, val: u8) {
        let a = Self::mask(addr);
        self.last_addr = a;
        match a >> 20 {
            0..=3 => {
                if !self.overlay {
                    let i = self.ram_index(a);
                    self.ram[i] = val;
                }
            }
            4 => {} // writes to ROM are ignored
            6 | 7 if self.original && self.overlay => {
                let i = self.ram_index(a);
                self.ram[i] = val;
            }
            5 => {
                if a >= 0x58_0000 && self.has_scsi() {
                    self.scsi.write(((a >> 4) & 7) as u8, a & 0x200 != 0, val);
                } else {
                    self.unmapped();
                }
            }
            0xA | 0xB => self.scc_write(a, val),
            0xC | 0xD if self.swim.is_some() => {
                self.swim_access(((a >> 9) & 0xF) as u8, Some(val));
            }
            0xC | 0xD => {
                self.iwm_lines();
                self.iwm.write(((a >> 9) & 0xF) as u8, val);
            }
            0xE if a >= 0xE8_0000 => {
                self.via.write(((a >> 9) & 0xF) as u8, val);
                self.sync_via_pins();
            }
            _ => {
                self.unmapped();
            }
        }
    }

    /// The IWM's head-select line (PA5) and drive choice: PA4 on the SE
    /// and Classic, the IWM's own drive-select line on the 128K, 512K and
    /// Plus (where PA4 is the overlay).
    fn iwm_lines(&mut self) {
        self.iwm.sel = self.via.pa_pins() & 0x20 != 0;
        self.iwm.internal_selected = if self.original {
            !self.iwm.drive_line()
        } else {
            self.via.pa_pins() & PA_DRIVE_SEL != 0
        };
    }

    /// A read (`val` None) or write of SWIM register `reg`. The drives see
    /// VIA PA5 as their head-select line and, through PA4, which internal
    /// drive is cabled. A disk the drive ejected leaves the machine here.
    fn swim_access(&mut self, reg: u8, val: Option<u8>) -> u8 {
        let pa = self.via.pa_pins();
        let now = self.clock;
        let Some(swim) = self.swim.as_mut() else {
            return 0;
        };
        swim.set_via_lines(pa & 0x20 != 0, pa & PA_DRIVE_SEL != 0);
        let mut disks = [self.floppy.as_mut(), self.floppy2.as_mut()];
        let v = match val {
            Some(v) => {
                swim.write(reg, v, now, &mut disks);
                0
            }
            None => swim.read(reg, now, &mut disks),
        };
        if let Some(slot) = swim.take_eject() {
            let image = if slot == 0 {
                self.floppy.take()
            } else {
                self.floppy2.take()
            };
            self.swim_ejected[slot] = image;
        }
        v
    }

    fn via_read(&mut self, reg: u8) -> u8 {
        // Port B: the RTC data line is bidirectional; present the chip's
        // output when the VIA is listening.
        if reg == 0 && self.via.ddrb & PB_RTC_DATA == 0 {
            let level = self.rtc.data_out();
            self.via.pb_in = (self.via.pb_in & !PB_RTC_DATA) | u8::from(level);
        }
        self.via.read(reg)
    }

    fn scc_read(&mut self, a: u32) -> u8 {
        let ch = ((a >> 1) & 1) as usize; // A1 clear = channel B
        if (a >> 2) & 1 != 0 {
            self.scc.read_data(ch)
        } else {
            self.scc.read_ctrl(ch)
        }
    }

    fn scc_write(&mut self, a: u32, val: u8) {
        let ch = ((a >> 1) & 1) as usize;
        if (a >> 2) & 1 != 0 {
            self.scc.write_data(ch, val);
        } else {
            self.scc.write_ctrl(ch, val);
        }
    }

    fn unmapped(&mut self) -> u8 {
        self.fault = self.fault_on_unmapped;
        if self.fault_log.len() < 64 {
            self.fault_log.push(self.last_addr);
        }
        self.bus_errors += 1;
        0
    }
}

impl Bus for SeBus {
    fn read8(&mut self, addr: u32) -> u8 {
        self.read_byte(addr)
    }

    fn read16(&mut self, addr: u32) -> u16 {
        let a = Self::mask(addr);
        // Memory is accessed a word at a time; devices see one byte access
        // whose value appears on the byte lane they are wired to.
        match a >> 20 {
            0..=3 if !self.overlay => {
                let i = self.ram_index(a);
                u16::from_be_bytes([self.ram[i], self.ram[i + 1]])
            }
            6 | 7 if self.original && self.overlay => {
                let i = self.ram_index(a);
                u16::from_be_bytes([self.ram[i], self.ram[i + 1]])
            }
            0..=4 => {
                let hi = u16::from(self.read_byte(a));
                (hi << 8) | u16::from(self.rom_peek(a + 1))
            }
            _ => {
                let v = u16::from(self.read_byte(a));
                (v << 8) | v
            }
        }
    }

    fn write8(&mut self, addr: u32, val: u8) {
        self.write_byte(addr, val);
    }

    fn write16(&mut self, addr: u32, val: u16) {
        let a = Self::mask(addr);
        match a >> 20 {
            0..=3 => {
                if !self.overlay {
                    let i = self.ram_index(a);
                    self.ram[i..i + 2].copy_from_slice(&val.to_be_bytes());
                }
            }
            6 | 7 if self.original && self.overlay => {
                let i = self.ram_index(a);
                self.ram[i..i + 2].copy_from_slice(&val.to_be_bytes());
            }
            // Devices sit on one byte lane: even addresses use the high byte.
            _ => {
                let byte = if a & 1 == 0 {
                    (val >> 8) as u8
                } else {
                    val as u8
                };
                self.write_byte(a, byte);
            }
        }
    }

    fn take_bus_error(&mut self) -> bool {
        std::mem::take(&mut self.fault)
    }
}

impl SeBus {
    /// ROM byte without the overlay side effect (second half of a word).
    fn rom_peek(&self, a: u32) -> u8 {
        if (a >> 20) <= 3 && !self.overlay {
            self.ram[self.ram_index(a)]
        } else if a >> 20 == 4 {
            self.rom_byte(a)
        } else {
            self.rom[(a as usize) & (self.rom.len() - 1)]
        }
    }

    /// A byte of the ROM space (`$4xxxxx`). The ROM repeats through it,
    /// except on the Plus, where it is at `$400000` and `$420000` only and
    /// `$440000`-`$4FFFFF` reads as open bus (0 here). The Plus's ROM tells
    /// the Plus from a 512Ke, which has the same ROM and no SCSI, by
    /// comparing the longs at `$420000` and `$440000` (`$4003E4`): only
    /// when they differ does it set the SCSI flag (`$C0` in `$B22`) that
    /// lets it look for SCSI disks.
    fn rom_byte(&self, a: u32) -> u8 {
        if self.plus && a & 0x0F_FFFF >= 0x4_0000 {
            0
        } else {
            self.rom[(a as usize) & (self.rom.len() - 1)]
        }
    }
}
