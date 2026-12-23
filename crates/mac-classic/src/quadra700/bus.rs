//! The Quadra 700's bus: RAM, ROM overlay, the I/O decode at `$50Fx_xxxx`,
//! DAFB video, NuBus slots, and the devices' interrupts and timing.

use super::*;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct QuadraBus {
    pub ram: Vec<u8>,
    #[serde(skip)]
    pub rom: Vec<u8>,
    pub via: Via6522,
    pub via2: Via6522,
    pub dafb: Dafb,
    pub rtc: Rtc,
    pub scc: Scc,
    /// The Quadra 900's SCC IOP (host registers at $50F0_C000).
    #[serde(default)]
    pub iop_scc: mac_devices::iop::Iop,
    /// The Quadra 900's SWIM IOP (host registers at $50F1_E000): ADB and the
    /// floppy drives, and its firmware's work.
    #[serde(default)]
    pub iop_swim: mac_devices::iop::Iop,
    #[serde(default)]
    pub swim_fw: mac_devices::iop::SwimIop,
    pub iwm: Iwm,
    /// Disks in the internal and external floppy drives (512-byte sectors).
    #[serde(default)]
    pub floppy: Option<Vec<u8>>,
    #[serde(default)]
    pub floppy2: Option<Vec<u8>>,
    /// The `.Sony` driver's current drive number, refreshed from the guest.
    #[serde(default)]
    pub sony_drive: u16,
    /// The IWM was touched by the last instruction.
    #[serde(skip)]
    pub iwm_touched: bool,
    pub scsi: Ncr5380,
    /// The NCR 53C96 in front of the targets.
    pub esp: Ncr53c96,
    /// The Quadra 900's second 53C96 at $50F0_F402 (registers 16 bytes
    /// apart, its pseudo-DMA port at $F502): a bus with no devices. The
    /// first chip, `esp` with the disks of `scsi`, is at $F000 (pseudo-DMA
    /// $F100) as on the Quadra 700; the ROM's start-up code moves its data
    /// through that one. SCSI Manager 4.3 drives both buses; with one chip at
    /// both addresses a selection on one looked like the Mac being selected
    /// as a target on the other, and System 7.5 stopped at "Starting up".
    #[serde(default)]
    pub esp_ext: Ncr53c96,
    #[serde(default)]
    pub scsi_ext: Ncr5380,
    /// Slot interrupt lines (bit n = slot $9+n, bit 6 = DAFB in slot $F), active high here.
    slot_irq: u8,
    /// VIA2 PB7 as last seen (it drives VIA1 CA1).
    via2_pb7: bool,
    last_esp_irq: bool,
    last_asc_irq: bool,
    pub adb: AdbTransceiver,
    /// The Quadra 900's Egret/Caboose microcontroller (PRAM, clock, ADB).
    #[serde(default)]
    pub egret: mac_devices::egret::Egret,
    pub asc: Asc,
    #[serde(skip)]
    pub nubus: NubusSlots,
    pub bus_errors: u32,
    #[serde(skip)]
    pub fault_log: Vec<(u32, u32)>,
    /// The most recent unmapped accesses (address, pc), diagnostics.
    #[serde(skip)]
    pub last_unmapped: Vec<(u32, u32)>,
    /// ROM overlay at $0: set at reset, follows VIA1 PA4 while that is an output.
    overlay: bool,
    last_pb: u8,
    pub cur_pc: u32,
    /// (pc, address, value, is_write) of I/O accesses, while `io_log_limit` > 0.
    #[serde(skip)]
    pub io_log: Vec<(u32, u32, u32, bool)>,
    #[serde(skip)]
    pub io_log_limit: usize,
    /// Only log accesses whose offset in the I/O space lies in this range (diagnostics).
    #[serde(skip)]
    pub io_log_filter: Option<(u32, u32)>,
    /// The Macintosh Quadra 900: the Quadra 700's I/O map with the 53C96 at
    /// $50F0_F402, VIA1 PA = $D1 (the ROM's decoder entry for kind $0E) and five
    /// NuBus slots $A-$E.
    #[serde(default)]
    pub q900: bool,
    /// The Quadra 950 on the Quadra 900's board (with `q900`): VIA1 PA =
    /// $91, the board ID its own ROM (`3DC27823`) knows as the 950. Not in
    /// saved states (their format stays the 900's); a state loads only on
    /// the same ROM, and the machine it loads into keeps its own.
    #[serde(skip)]
    pub q950: bool,
    /// The Quadra 650 and 800 (the Wombat board, `wombat.rs`): its model and
    /// registers. Saved after the machine, not in it.
    #[serde(skip)]
    pub wombat: WombatState,
    /// The first I/O accesses nothing answered: (address, pc, value, write).
    #[serde(skip)]
    pub io_misses: Vec<(u32, u32, u8, bool)>,
    /// Log writes to this RAM range (diagnostics): (start, end).
    #[serde(skip)]
    pub watch: Option<(u32, u32)>,
    /// Top address bytes ($F9, $FD ...) whose unmapped accesses raise a bus error.
    #[serde(skip, default = "no_fault_tops")]
    pub fault_tops: [bool; 256],
    #[serde(skip)]
    fault: bool,
    /// RESET instructions run (the ROM's at each start, a restart's too).
    #[serde(default)]
    pub resets: u32,
    #[serde(skip)]
    pub watch_log: Vec<(u32, u32, u8)>,
}

impl QuadraBus {
    /// What the IWM needs to know from the rest of the machine.
    fn iwm_glue(&mut self) {
        self.iwm_touched = true;
        self.iwm.sel = self.via.pa_pins() & 0x20 != 0;
        self.iwm.internal_selected = !self.iwm.drive_line();
        self.iwm.drive = self.sony_drive;
    }

    pub fn new(rom: Vec<u8>, ram: usize) -> Self {
        Self::with_model(rom, ram, false)
    }

    /// The Quadra 700, or with `q900` the Quadra 900.
    pub fn with_model(rom: Vec<u8>, ram: usize, q900: bool) -> Self {
        Self::with_board(rom, ram, q900, None)
    }

    /// A machine on the Wombat board with `ram` bytes: the board's own
    /// memory and the SIMMs that make up the rest ([`wombat_banks`]; a size
    /// no SIMMs make is one bank of that size).
    pub fn with_wombat(rom: Vec<u8>, ram: usize, model: Wombat) -> Self {
        let mut b = Self::with_board(rom, ram, false, Some(model));
        let banks = wombat_banks(model, ram).unwrap_or_else(|| vec![ram as u32]);
        b.wombat = WombatState::with_banks(Some(model), banks);
        b
    }

    fn with_board(rom: Vec<u8>, ram: usize, q900: bool, wombat: Option<Wombat>) -> Self {
        assert!(rom.len() >= 0x10_0000, "the Quadra ROMs are 1 MB");
        let mut b = QuadraBus {
            ram: vec![0; ram],
            rom,
            via: Via6522::new(),
            via2: Via6522::new(),
            dafb: Dafb::new(VRAM_BYTES),
            rtc: Rtc::with_default_pram(),
            scc: Scc::new(),
            iop_scc: mac_devices::iop::Iop::new(),
            iop_swim: mac_devices::iop::Iop::new(),
            swim_fw: mac_devices::iop::SwimIop::new(),
            iwm: Iwm::new(),
            floppy: None,
            floppy2: None,
            sony_drive: 0,
            iwm_touched: false,
            scsi: Ncr5380::default(),
            esp: Ncr53c96::new(),
            esp_ext: Ncr53c96::new(),
            scsi_ext: Ncr5380::default(),
            slot_irq: 0,
            via2_pb7: true,
            last_esp_irq: false,
            last_asc_irq: false,
            adb: AdbTransceiver::new(),
            egret: mac_devices::egret::Egret::new(),
            asc: Asc::new_easc(DEV_HZ as u32),
            nubus: NubusSlots::new(),
            bus_errors: 0,
            fault_log: Vec::new(),
            last_unmapped: Vec::new(),
            overlay: true,
            last_pb: 0,
            cur_pc: 0,
            io_log: Vec::new(),
            io_log_limit: 0,
            io_log_filter: None,
            io_misses: Vec::new(),
            q900,
            q950: false,
            wombat: WombatState::new(wombat),
            watch: None,
            fault_tops: [false; 256],
            fault: false,
            resets: 0,
            watch_log: Vec::new(),
        };
        b.iwm.int_drive = INT_DRIVE;
        b.iwm.ext_drive = EXT_DRIVE;
        b.iwm.ext_present = true;
        b.reset();
        b
    }

    /// Parameter RAM names the start-up screen by slot (`$80`) and spID
    /// (`$81`), and the ROM opens that video sResource. A video card with
    /// monitor settings is one sResource per setting, so when the card is
    /// that screen (or the only one), the spID is made the setting the card
    /// starts with: what a card's PrimaryInit does on real hardware. Done
    /// at a reset (the IIci's ROM reads the two bytes before it scans the
    /// slots) and again when the Slot Manager scans the slot, which is
    /// after the ROM has checked parameter RAM (a first start clears it).
    pub fn name_start_up_screen(&mut self) {
        let Some((slot, card)) = self.nubus.video_card() else {
            return;
        };
        let Some(id) = card.start_id() else {
            return;
        };
        let alone = self.dafb.monitor_code == mac_devices::dafb::SENSE_NONE;
        if alone || self.rtc.pram[0x80] == slot {
            self.rtc.pram[0x80] = slot;
            self.rtc.pram[0x81] = id;
        }
    }

    pub fn reset(&mut self) {
        self.nubus.reset();
        self.name_start_up_screen();
        self.via.reset();
        // VIA1 PA: bits 7-6 high, PA0 = diagnostic mode off; on the Wombat
        // board PA7 and the model's bits.
        self.via.pa_in = match self.wombat.model {
            Some(m) => m.via_pa(),
            None if self.q950 => 0x91,
            None if self.q900 => 0xD1,
            None => 0xC1,
        };
        self.via.pb_in = 0xFF;
        self.via2.reset();
        // VIA2 PA: slot interrupt lines (active low, none asserted); PB: no
        // NuBus transaction error.
        self.via2.pa_in = 0xFF;
        self.via2.pb_in = 0xCF;
        // The monitor stays plugged in (or unplugged: a NuBus video card as
        // the main display leaves the on-board video without one).
        let monitor = self.dafb.monitor_code;
        self.dafb = Dafb::new(self.vram_bytes());
        self.dafb.monitor_code = monitor;
        self.set_dafb_version();
        self.esp = Ncr53c96::new();
        self.esp_ext = Ncr53c96::new();
        self.slot_irq = 0;
        self.via2_pb7 = true;
        self.overlay = true;
        self.adb = AdbTransceiver::new();
        self.last_pb = self.via.pb_pins();
        // The reset line stops the IOPs (the ROM loads them again) and ends
        // any Egret session; PRAM and the clock live in `rtc` and stay.
        self.iop_scc = mac_devices::iop::Iop::new();
        self.iop_swim = mac_devices::iop::Iop::new();
        self.swim_fw = mac_devices::iop::SwimIop::new();
        self.egret = mac_devices::egret::Egret::new();
    }

    pub fn overlay(&self) -> bool {
        self.overlay
    }

    /// The Wombat board (Quadra 650 or 800).
    pub fn is_wombat(&self) -> bool {
        self.wombat.model.is_some()
    }

    /// The on-board video RAM: 2 MB on the Quadra 700, 1 MB in djMEMC.
    pub fn vram_bytes(&self) -> usize {
        if self.is_wombat() {
            WOMBAT_VRAM
        } else {
            VRAM_BYTES
        }
    }

    /// The DAFB's version register follows the board (it is not saved).
    pub fn set_dafb_version(&mut self) {
        self.dafb.version = if self.is_wombat() { DAFB_II_VERSION } else { 1 };
    }

    /// Physical addresses are offsets in `ram` (always, except on the Wombat
    /// board before the ROM has packed its memory banks).
    fn ram_direct(&self) -> bool {
        !self.is_wombat() || self.wombat.packed
    }

    /// The offset in `ram` of physical address `a`, through djMEMC's banks
    /// on the Wombat board.
    fn ram_index(&self, a: u32) -> Option<usize> {
        if self.ram_direct() {
            ((a as usize) < self.ram.len()).then_some(a as usize)
        } else {
            self.wombat.ram_offset(a)
        }
    }

    /// A Wombat board register wider than a byte (djMEMC's, the IOSB's).
    fn is_wombat_wide(&self, a: u32) -> bool {
        self.is_wombat() && self.is_io(a) && WombatState::is_wide(a & self.io_mask())
    }

    /// The 53C96's DRQ is the pseudo-VIA2's CA2 flag on the Wombat board, a
    /// level the ROM's SCSI code polls (as on the LC 580's PrimeTime).
    fn sync_wombat_drq(&mut self) {
        if self.esp.drq() {
            self.via2.ifr |= IRQ_CA2;
        } else {
            self.via2.ifr &= !IRQ_CA2;
        }
    }

    fn sync_via_pins(&mut self) {
        if self.q900 {
            if std::mem::take(&mut self.via.sr_written) {
                self.egret.sr_written(self.via.sr, self.via.acr);
            }
            self.egret.pb_changed(
                self.via.pb_pins(),
                self.via.acr,
                &mut self.rtc,
                &mut self.adb,
            );
            self.update_adb_int();
            return;
        }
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

    pub fn update_adb_int(&mut self) {
        let level = if self.q900 {
            self.egret.treq_high()
        } else {
            self.adb.int_level()
        };
        self.via.pb_in = (self.via.pb_in & !0x08) | if level { 0x08 } else { 0 };
    }

    pub fn advance_adb(&mut self, cycles: u32) {
        let done = if self.q900 {
            self.egret.advance(cycles, &self.rtc)
        } else {
            self.adb.advance(cycles)
        };
        if let Some(done) = done {
            if let Some(v) = done.value {
                self.via.sr = v;
            }
            self.via.raise(mac_devices::via6522::IRQ_SR);
            self.update_adb_int();
        }
    }

    /// Interrupt priority level: SCC 4 (on the Quadra 900 the SCC IOP's
    /// interrupt), VIA2 2, VIA1 1.
    pub fn ipl(&self) -> u8 {
        if self.scc.irq() || (self.q900 && self.iop_scc.irq()) {
            4
        } else if self.via2.irq() {
            2
        } else {
            u8::from(self.via.irq())
        }
    }

    fn unmapped(&mut self, a: u32) -> u8 {
        self.bus_errors += 1;
        if self.fault_log.len() < 64 {
            self.fault_log.push((a, self.cur_pc));
        }
        if self.last_unmapped.len() >= 8 {
            self.last_unmapped.remove(0);
        }
        self.last_unmapped.push((a, self.cur_pc));
        if self.fault_tops[(a >> 24) as usize] {
            self.fault = true;
        }
        0
    }

    fn log(&mut self, a: u32, v: u32, w: bool) {
        if let Some((lo, hi)) = self.io_log_filter {
            if !(lo..hi).contains(&(a & 0x3_FFFF)) {
                return;
            }
            // A filtered log is a ring: the newest entries stay.
            if self.io_log.len() >= self.io_log_limit.max(2) {
                self.io_log.drain(..self.io_log_limit / 2);
            }
            self.io_log.push((self.cur_pc, a, v, w));
            return;
        }
        if self.io_log.len() < self.io_log_limit {
            self.io_log.push((self.cur_pc, a, v, w));
        }
    }

    /// The MAC address PROM the ROM reads at $5000_8000: the six bytes bit
    /// reversed, then a checksum.
    fn ethernet_prom(i: u32) -> u8 {
        const MAC: [u8; 6] = [0x00, 0x05, 0x02, 0x12, 0x34, 0x56];
        match i {
            0..=5 => MAC[i as usize].reverse_bits(),
            7 => MAC.iter().fold(0, |a, b| a ^ b.reverse_bits()),
            _ => 0,
        }
    }

    /// What a read of `a` would return, for RAM, ROM, the DAFB's video RAM
    /// and the NuBus cards' memory only, without a read's side effects:
    /// `None` for the devices and registers. A debugger's view.
    pub fn peek8(&self, a: u32) -> Option<u8> {
        match a >> 28 {
            0 if self.overlay() && (a as usize) < self.rom.len() => Some(self.rom[a as usize]),
            0 => Some(self.ram_index(a).map_or(0, |i| self.ram[i])),
            4 | 6 => Some(self.rom[(a as usize) & (self.rom.len() - 1)]),
            0xF if a >> 21 == 0x7C8 => Some(
                self.dafb
                    .vram
                    .get((a & 0x1F_FFFF) as usize)
                    .copied()
                    .unwrap_or(0),
            ),
            0xF if self.slot_window(a >> 24) => self.nubus.peek8(a),
            n if self.slot_super(n) => self.nubus.peek8(a),
            _ => None,
        }
    }

    /// The SCSI pseudo-DMA window (`$F100`-`$F1FF` of the I/O block).
    fn is_dma_port(&self, a: u32) -> bool {
        if self.is_wombat() {
            return self.is_io(a) && (a & 0x3_FF00) == 0x1_0100;
        }
        self.is_io(a) && ((a & 0x3_FF00) == 0xF100 || (self.q900 && (a & 0x3_FF00) == 0xF500))
    }

    /// The first NuBus slot: $D on the Quadra 700, $A on the Quadra 900, $C
    /// on the Quadra 650 and 800.
    pub fn first_slot(&self) -> u32 {
        if self.q900 {
            0xA
        } else if self.is_wombat() {
            0xC
        } else {
            0xD
        }
    }

    /// The top address byte ($Fs) of a standard-space slot window the machine
    /// has.
    fn slot_window(&self, top: u32) -> bool {
        (0xF0 | self.first_slot()..=0xFE).contains(&top)
    }

    /// The top nibble ($s) of a super-slot window the machine has.
    fn slot_super(&self, nibble: u32) -> bool {
        (self.first_slot()..=0xE).contains(&nibble)
    }

    /// The I/O block is mirrored every 256 KB (A18-A23 are not decoded) inside
    /// `$50xxxxxx`; the same register offsets as in the MAME driver:
    /// VIA1 $0000, VIA2 $2000, Ethernet PROM $8000, SONIC $A000, SCC $C000,
    /// SCSI chip $F000 (registers 16 bytes apart) with the DMA port at $F100,
    /// EASC $14000, SWIM $1E000. Everything else reads as zero. The Quadra
    /// 900 has its IOPs at $C000 (SCC) and $1E000 (SWIM) and a second 53C96
    /// at $F402 (DMA port $F500).
    fn io_mask(&self) -> u32 {
        0x3_FFFF
    }

    /// An address in the I/O space.
    fn is_io(&self, a: u32) -> bool {
        a >> 24 == 0x50
    }

    /// Remember the first I/O accesses nothing answered (diagnostics).
    fn note_io_miss(&mut self, a: u32, v: u8, w: bool) {
        if self.io_misses.len() < 600 {
            self.io_misses.push((a, self.cur_pc, v, w));
        }
    }

    /// The Wombat board's I/O block where it differs from the Quadra 700's:
    /// djMEMC's and the IOSB's registers, the 53C96 at `$1_0000` (its DMA
    /// port at `$1_0100`) and the DRQ on the pseudo-VIA2.
    fn wombat_io_read(&mut self, off: u32) -> Option<u8> {
        if let Some(v) = self.wombat.read(off) {
            return Some(v);
        }
        match off {
            0x8000..=0x8007 => Some(wombat_mac_prom(off & 7)),
            0xA000..=0xA0FF => Some(self.wombat.sonic.read8(off - 0xA000)),
            0x2000..=0x3FFF => {
                self.sync_wombat_drq();
                None
            }
            0x1_0000..=0x1_00FF => Some(self.esp.read(((off >> 4) & 0xF) as u8)),
            0x1_0100..=0x1_01FF => Some(self.esp.dma_read()),
            _ => None,
        }
    }

    fn wombat_io_write(&mut self, off: u32, v: u8) -> bool {
        if self.wombat.write(off, v) {
            return true;
        }
        match off {
            // The Sonic moves frames to and from RAM as the bus master (the
            // Mac OS drives it once the ROM has packed the memory banks, so
            // physical addresses are offsets in `ram`).
            0xA000..=0xA0FF => {
                let ram = &mut self.ram[..];
                self.wombat.sonic.write8(off - 0xA000, v, ram);
                self.sync_slot_irq();
            }
            0x1_0000..=0x1_00FF => {
                self.esp.write(((off >> 4) & 0xF) as u8, v, &mut self.scsi);
                self.sync_esp_irq();
            }
            0x1_0100..=0x1_01FF => {
                self.esp.dma_write(v, &mut self.scsi);
                self.sync_esp_irq();
            }
            _ => return false,
        }
        true
    }

    fn io_read(&mut self, a: u32) -> u8 {
        let off = a & self.io_mask();
        if self.is_wombat() {
            if let Some(v) = self.wombat_io_read(off) {
                self.log(a, u32::from(v), false);
                return v;
            }
        }
        let v = match off {
            0x0000..=0x1FFF => {
                let reg = ((off >> 9) & 0xF) as u8;
                if reg == 0 && self.via.ddrb & PB_RTC_DATA == 0 {
                    let level = self.rtc.data_out();
                    self.via.pb_in = (self.via.pb_in & !PB_RTC_DATA) | u8::from(level);
                }
                let v = self.via.read(reg);
                self.sync_via_pins();
                v
            }
            0x2000..=0x3FFF => {
                self.via2.pa_in = 0x80 | (!self.slot_irq & 0x7F);
                self.via2.read(((off >> 9) & 0xF) as u8)
            }
            0x8000..=0x8007 => Self::ethernet_prom(off & 7),
            0xC000..=0xC01F if self.q900 => self.iop_scc.read((off & 0x1F) as u8),
            0xC000..=0xDFFF => {
                let ch = ((off >> 1) & 1) as usize;
                if (off >> 2) & 1 != 0 {
                    self.scc.read_data(ch)
                } else {
                    self.scc.read_ctrl(ch)
                }
            }
            // The Quadra 900's second 53C96.
            0xF400..=0xF4FF if self.q900 => self.esp_ext.read(((off >> 4) & 0xF) as u8),
            0xF500..=0xF5FF if self.q900 => self.esp_ext.dma_read(),
            0xF000..=0xF0FF => self.esp.read(((off >> 4) & 0xF) as u8),
            0xF100..=0xF1FF => self.esp.dma_read(),
            0x14000..=0x15FFF => self.asc.read(off & 0x1FFF),
            0x1E000..=0x1E01F if self.q900 => self.iop_swim.read((off & 0x1F) as u8),
            0x1E000..=0x1FFFF => {
                self.iwm_glue();
                self.iwm.read(((off >> 9) & 0xF) as u8)
            }
            _ => {
                self.note_io_miss(a, 0, false);
                0
            }
        };
        self.log(a, u32::from(v), false);
        v
    }

    fn io_write(&mut self, a: u32, v: u8) {
        self.log(a, u32::from(v), true);
        let off = a & self.io_mask();
        if self.is_wombat() && self.wombat_io_write(off, v) {
            return;
        }
        match off {
            0x0000..=0x1FFF => {
                let reg = ((off >> 9) & 0xF) as u8;
                self.via.write(reg, v);
                if matches!(reg, 1 | 3 | 15) && self.via.ddra & 0x10 != 0 {
                    self.overlay = self.via.ora & 0x10 != 0;
                }
                self.sync_via_pins();
            }
            0x2000..=0x3FFF => {
                let reg = ((off >> 9) & 0xF) as u8;
                self.via2.write(reg, v);
                self.sync_via2_pb7();
            }
            0xC000..=0xC01F if self.q900 => self.iop_scc.write((off & 0x1F) as u8, v),
            0xC000..=0xDFFF => {
                let ch = ((off >> 1) & 1) as usize;
                if (off >> 2) & 1 != 0 {
                    self.scc.write_data(ch, v);
                } else {
                    self.scc.write_ctrl(ch, v);
                }
            }
            0xF400..=0xF4FF if self.q900 => {
                self.esp_ext
                    .write(((off >> 4) & 0xF) as u8, v, &mut self.scsi_ext);
                self.sync_esp_irq();
            }
            0xF500..=0xF5FF if self.q900 => {
                self.esp_ext.dma_write(v, &mut self.scsi_ext);
                self.sync_esp_irq();
            }
            0xF000..=0xF0FF => {
                self.esp.write(((off >> 4) & 0xF) as u8, v, &mut self.scsi);
                self.sync_esp_irq();
            }
            0xF100..=0xF1FF => {
                self.esp.dma_write(v, &mut self.scsi);
                self.sync_esp_irq();
            }
            0x14000..=0x15FFF => self.asc.write(off & 0x1FFF, v),
            0x1E000..=0x1E01F if self.q900 => {
                self.iop_swim.write((off & 0x1F) as u8, v);
                self.sync_iop_irq();
            }
            0x1E000..=0x1FFFF => {
                self.iwm_glue();
                self.iwm.write(((off >> 9) & 0xF) as u8, v);
            }
            _ => self.note_io_miss(a, v, true),
        }
    }

    /// The SWIM IOP interrupts the host through VIA2 CA2 (the ROM puts its
    /// handler in the first entry of the VIA2 dispatch table, `$D70`): each
    /// interrupt the IOP raises sets the CA2 flag.
    pub fn sync_iop_irq(&mut self) {
        if self.iop_swim.take_new_interrupt() {
            self.via2.raise(IRQ_CA2);
        }
    }

    /// VIA2 PB7 drives VIA1 CA1 (the 60 Hz tick: VIA2 timer 1 toggles PB7). An
    /// edge of the polarity VIA1's PCR selects raises its CA1 flag.
    pub fn sync_via2_pb7(&mut self) {
        let level = self.via2.pb_pins() & 0x80 != 0;
        if level != self.via2_pb7 {
            self.via2_pb7 = level;
            let positive_edge = self.via.pcr & 1 != 0;
            if level == positive_edge {
                self.via.raise(IRQ_CA1);
            }
        }
    }

    /// The 53C96's interrupt output is VIA2 CB2 (inverted): a new interrupt
    /// is a falling edge. The Quadra 900's two chips share the line.
    pub fn sync_esp_irq(&mut self) {
        let irq = self.esp.irq() || (self.q900 && self.esp_ext.irq());
        if irq && !self.last_esp_irq {
            self.via2.raise(IRQ_CB2);
        }
        self.last_esp_irq = irq;
    }

    /// The ASC's interrupt goes to VIA2 CB1.
    pub fn sync_asc_irq(&mut self) {
        let irq = self.asc.irq();
        if irq && !self.last_asc_irq {
            self.via2.raise(IRQ_CB1);
        }
        self.last_asc_irq = irq;
    }

    /// DAFB's interrupt is slot $F on the slot interrupt lines: VIA2 PA6 (active
    /// low) and a CA1 edge when it asserts.
    pub fn sync_slot_irq(&mut self) {
        // NuBus cards: bit n = slot $9 + n (slots $D and $E on the Quadra 700).
        let lines = (self.nubus.irq_lines() & 0x3F)
            | if self.dafb.irq() { 0x40 } else { 0 }
            // The Wombat board's Sonic is slot line 0 (no slot $9 there).
            | u8::from(self.is_wombat() && self.wombat.sonic.irq());
        let new = lines & !self.slot_irq;
        self.slot_irq = lines;
        self.via2.pa_in = 0x80 | (!self.slot_irq & 0x7F);
        if new != 0 {
            self.via2.raise(IRQ_CA1);
        }
    }

    fn dafb_read32(&mut self, a: u32) -> u32 {
        self.dafb.scsi_drq = self.esp.drq();
        let v = self.dafb.read32(a & 0x3FF);
        self.log(a, v, false);
        v
    }

    fn dafb_write32(&mut self, a: u32, v: u32) {
        self.log(a, v, true);
        self.dafb.write32(a & 0x3FF, v);
        self.sync_slot_irq();
    }

    fn read_byte(&mut self, a: u32) -> u8 {
        match a >> 28 {
            0 => {
                if self.overlay() && a < 0x1000_0000 && (a as usize) < self.rom.len() {
                    self.rom[a as usize]
                } else {
                    self.ram_index(a).map_or(0, |i| self.ram[i])
                }
            }
            // djMEMC's bank windows reach past 256 MB while the ROM sizes
            // the memory.
            1..=3 if self.is_wombat() => self.ram_index(a).map_or(0, |i| self.ram[i]),
            4 | 6 => self.rom[(a as usize) & (self.rom.len() - 1)],
            5 if self.is_io(a) => self.io_read(a),
            5 if self.is_wombat() && a >= 0x5FFF_0000 => (IOSB_ID >> (8 * (3 - (a & 3)))) as u8,
            5 | 7 => 0,
            0xF if a >> 21 == 0x7C8 => self
                .dafb
                .vram
                .get((a & 0x1F_FFFF) as usize)
                .copied()
                .unwrap_or(0),
            0xF if a >> 20 == 0xF98 => {
                self.dafb.scsi_drq = self.esp.drq();
                self.dafb.read8(a & 0x3FF)
            }
            // Empty NuBus slots do not fault: the ROM's start-up code looks for a
            // diagnostic card signature in every slot and treats a bus error as
            // a failed test. The open bus reads as ones.
            0xF if self.slot_window(a >> 24) => {
                let v = self.nubus.read8(a).unwrap_or(0xFF);
                // The Slot Manager scanning a slot (it starts at the last
                // byte): after the ROM has checked parameter RAM, which a
                // first start clears.
                if a & 0x00FF_FFFF == 0x00FF_FFFF {
                    self.name_start_up_screen();
                }
                if NubusSlots::is_register(a) {
                    self.sync_slot_irq();
                }
                v
            }
            n if self.slot_super(n) => self.nubus.read8(a).unwrap_or(0xFF),
            _ => self.unmapped(a),
        }
    }

    fn write_byte(&mut self, a: u32, v: u8) {
        match a >> 28 {
            1..=3 if self.is_wombat() => {
                if let Some(i) = self.ram_index(a) {
                    self.ram[i] = v;
                }
            }
            0 => {
                if let Some(i) = self.ram_index(a) {
                    self.ram[i] = v;
                    if let Some((lo, hi)) = self.watch {
                        if (lo..hi).contains(&a)
                            && !matches!(v, 0xDB | 0x6D | 0xB6)
                            && self.watch_log.len() < 4000
                        {
                            self.watch_log.push((self.cur_pc, a, v));
                        }
                    }
                }
            }
            4 | 6 => {}
            5 if self.is_io(a) => self.io_write(a, v),
            5 | 7 => {}
            0xF if a >> 21 == 0x7C8 => {
                if let Some(b) = self.dafb.vram.get_mut((a & 0x1F_FFFF) as usize) {
                    *b = v;
                }
            }
            0xF if a >> 20 == 0xF98 => {
                self.dafb.write8(a & 0x3FF, v);
                self.sync_slot_irq();
            }
            0xF if self.slot_window(a >> 24) => {
                self.nubus.write8(a, v);
                if NubusSlots::is_register(a) {
                    self.sync_slot_irq();
                }
            }
            n if self.slot_super(n) => {
                self.nubus.write8(a, v);
            }
            _ => {
                self.unmapped(a);
            }
        }
    }

    /// Plain memory (RAM or ROM) containing `a..a+n`, for the fast paths.
    fn mem(&self, a: u32, n: usize) -> Option<&[u8]> {
        let i = a as usize;
        match a >> 28 {
            0 if !self.overlay() && self.ram_direct() && i + n <= self.ram.len() => {
                Some(&self.ram[i..i + n])
            }
            0 if self.overlay() && i + n <= self.rom.len() => Some(&self.rom[i..i + n]),
            4 | 6 => {
                let m = i & (self.rom.len() - 1);
                (m + n <= self.rom.len()).then(|| &self.rom[m..m + n])
            }
            _ => None,
        }
    }
}

impl QuadraBus {
    /// The first access to the ROM at its real address ($4xxxxxxx) takes the
    /// overlay off: RAM then shows at $0 (the Quadra has no VIA1 PA4 latch
    /// for this; the ROM writes DDRA = 0 and relies on this behaviour).
    fn rom_touch(&mut self, a: u32) {
        if self.overlay && a >> 28 == 4 {
            self.overlay = false;
        }
    }
}

impl Bus for QuadraBus {
    fn read8(&mut self, a: u32) -> u8 {
        self.rom_touch(a);
        self.read_byte(a)
    }

    fn read16(&mut self, a: u32) -> u16 {
        self.rom_touch(a);
        if let Some(m) = self.mem(a, 2) {
            return u16::from_be_bytes([m[0], m[1]]);
        }
        if self.slot_super(a >> 28) {
            if let Some(m) = self.nubus.super_slice(a, 2) {
                return u16::from_be_bytes([m[0], m[1]]);
            }
        }
        if self.is_dma_port(a) {
            let hi = self.read_byte(a);
            return u16::from(hi) << 8 | u16::from(self.read_byte(a));
        }
        if a >> 20 == 0xF98 {
            let v = self.dafb_read32(a & !3);
            return (v >> (8 * (2 - (a & 2)))) as u16;
        }
        if self.is_io(a) && !self.is_wombat_wide(a) {
            let v = self.read_byte(a);
            return u16::from(v) << 8 | u16::from(v);
        }
        u16::from(self.read_byte(a)) << 8 | u16::from(self.read_byte(a.wrapping_add(1)))
    }

    fn read32(&mut self, a: u32) -> u32 {
        self.rom_touch(a);
        if let Some(m) = self.mem(a, 4) {
            return u32::from_be_bytes([m[0], m[1], m[2], m[3]]);
        }
        if self.slot_super(a >> 28) {
            if let Some(m) = self.nubus.super_slice(a, 4) {
                return u32::from_be_bytes([m[0], m[1], m[2], m[3]]);
            }
        }
        if self.is_dma_port(a) {
            let hi = u32::from(self.read16(a));
            return hi << 16 | u32::from(self.read16(a));
        }
        if a >> 20 == 0xF98 && a & 3 == 0 {
            return self.dafb_read32(a);
        }
        if self.is_io(a) && !self.is_wombat_wide(a) {
            let v = u32::from(self.read_byte(a));
            return v << 24 | v << 16 | v << 8 | v;
        }
        let hi = u32::from(self.read16(a));
        hi << 16 | u32::from(self.read16(a.wrapping_add(2)))
    }

    fn write8(&mut self, a: u32, v: u8) {
        self.write_byte(a, v);
    }

    fn write16(&mut self, a: u32, v: u16) {
        // A NuBus card's frame buffer (the super slot space): the bytes go
        // straight into its memory.
        if self.slot_super(a >> 28) {
            if let Some(m) = self.nubus.super_slice(a, 2) {
                m.copy_from_slice(&v.to_be_bytes());
                return;
            }
        }
        if self.is_dma_port(a) {
            self.write_byte(a, (v >> 8) as u8);
            self.write_byte(a, v as u8);
            return;
        }
        if self.is_io(a) && !self.is_wombat_wide(a) {
            self.write_byte(a, if a & 1 == 0 { (v >> 8) as u8 } else { v as u8 });
            return;
        }
        self.write_byte(a, (v >> 8) as u8);
        self.write_byte(a.wrapping_add(1), v as u8);
    }

    fn write32(&mut self, a: u32, v: u32) {
        if self.slot_super(a >> 28) {
            if let Some(m) = self.nubus.super_slice(a, 4) {
                m.copy_from_slice(&v.to_be_bytes());
                return;
            }
        }
        if self.is_dma_port(a) {
            self.write16(a, (v >> 16) as u16);
            self.write16(a, v as u16);
            return;
        }
        if a >> 20 == 0xF98 && a & 3 == 0 {
            self.dafb_write32(a, v);
            return;
        }
        if self.is_io(a) && !self.is_wombat_wide(a) {
            self.write_byte(a, (v >> 24) as u8);
            return;
        }
        self.write16(a, (v >> 16) as u16);
        self.write16(a.wrapping_add(2), v as u16);
    }

    fn reset_devices(&mut self) {
        // The ROM's RESET instruction at start-up (also after a restart from
        // the Finder): NuBus cards stop interrupting.
        self.nubus.reset();
        self.name_start_up_screen();
        self.sync_slot_irq();
        if self.q900 {
            // A restart from the Finder starts the ROM over with Egret still
            // talking: its session ends and the one-second packets stop until
            // the start-up code asks for them again.
            self.egret.reset_session();
            self.update_adb_int();
        }
        self.resets = self.resets.wrapping_add(1);
    }

    fn take_bus_error(&mut self) -> bool {
        std::mem::take(&mut self.fault)
    }
}
