//! The PCI Power Macintoshes of 1995 (Apple's "TNT" family, the 7500, 8500
//! and 9500): a PowerPC 604, the Bandit PCI bridge, the Grand Central I/O
//! controller, the Hammerhead memory controller and Control video. The
//! machine modelled is the Power Macintosh 8500/120 (`Pm8500`).
//!
//! The ROM (`96CD923D` or `9630C68B`, 4 MB) is an Old World one: its
//! start-up code, then Open Firmware 1.0.5, then the Mac OS ROM's
//! nanokernel and 68k emulator. See docs/power-mac-8500.md.

use std::collections::{BTreeMap, VecDeque};

pub mod control;
pub mod scsi;
pub mod sound;

use control::Control;

use mac_devices::cuda::Cuda;
use mac_devices::pci::PciFunction;
use mac_devices::{Ncr5380, Scc, Via6522};
use ppc_core::{Bus, Cpu, CpuModel};

pub use mac_devices::console::plain_text;

pub const ROM_BASE: u32 = 0xFFC0_0000;
pub const ROM_SIZE: usize = 0x40_0000;

/// Bandit, the PCI bridge for the slots and Grand Central: its
/// configuration address register at `+0x80_0000` and data window at
/// `+0xC0_0000`, little-endian.
pub const BANDIT_BASE: u32 = 0xF200_0000;
/// Chaos, the bridge that carries Control video: the same layout.
pub const CHAOS_BASE: u32 = 0xF000_0000;
/// Grand Central's 128 KB of registers (its base address register; the
/// ROM places it here).
pub const GC_BASE: u32 = 0xF300_0000;
pub const GC_SIZE: u32 = 0x2_0000;
/// The Hammerhead memory controller's registers.
pub const HAMMERHEAD_BASE: u32 = 0xF800_0000;

/// Grand Central's NVRAM: 8 KB, reached a 32-byte page at a time.
pub const NVRAM_SIZE: usize = 0x2000;
/// The Mac OS's extended PRAM in it, and the start-up disk's record there.
const XPRAM: usize = 0x1300;
const STARTUP_RECORD: usize = XPRAM + 0x78;
/// The page register (`address >> 5`, written little-endian).
pub const NVRAM_PAGE: u32 = 0x1D000;
/// The page's 32 bytes, one every 16 bytes.
pub const NVRAM_DATA: u32 = 0x1F000;
/// The RaDACal, Control's colour table and DAC, on Grand Central's I/O bus.
pub const RADACAL: u32 = 0x1B000;

/// Bit 31 of Grand Central's interrupt mask: 68k-style interrupts.
pub const INT_68K_MODE: u32 = 0x8000_0000;

/// The interrupt inputs that read high with nothing driving them: input
/// 11, as DingusPPC models it (not one the ROM's start-up depends on so
/// far: it starts the same with the bit clear).
pub const LEVEL_IDLE_HIGH: u32 = 1 << 11;

/// Grand Central's board register 1 on the 8500: the six PRSNT inputs
/// pulled up (bits 5-0), bit 8 set (no "emmo" jumper), bit 13 clear (the
/// composite video board is fitted), bit 14 set (fast SCSI on MESH), bit
/// 15 set.
pub const BOARD_REG_8500: u16 = 0xC13F;

/// The Ethernet address ROM's eight bytes (an Apple address prefix).
pub const ENET_ADDRESS: [u8; 8] = [0x08, 0x00, 0x07, 0x44, 0x55, 0x66, 0x00, 0x00];

/// Bandit's device number on its own bus (it answers configuration cycles
/// for itself there).
pub const BANDIT_DEV: u32 = 11;
/// Grand Central's device number behind Bandit.
pub const GC_DEV: u32 = 16;

/// The Hammerhead memory controller: its registers are one byte each, 16
/// bytes apart, read in the top byte of a word.
pub mod hammerhead {
    pub const ID: u32 = 0x00;
    /// The memory controller of the TNT boards.
    pub const ID_TNT: u8 = 0x39;
    /// Which bridges are fitted (bit 7: Chaos, the video bridge; bit 6: a
    /// second Bandit) and the ROM type (bit 4: burst).
    pub const MOTHERBOARD_ID: u32 = 0x20;
    pub const MOTHERBOARD_8500: u8 = 0x90;
    /// The bus clock in bits 7-5: 3 = 50 MHz.
    pub const CPU_SPEED: u32 = 0x30;
    pub const BUS_50_MHZ: u8 = 0x60;
    /// The bus master reading it: 0x10 = the primary processor.
    pub const WHO_AM_I: u32 = 0xB0;
    pub const PRIMARY_CPU: u8 = 0x10;
    pub const L2_CACHE: u32 = 0xE0;
    /// The 26 RAM banks' base registers: bank n's high byte at
    /// `0x1C0 + 0x20 n`, low byte 16 bytes after (4 MB units).
    pub const BANK_BASE: u32 = 0x1C0;
}

/// Grand Central's interrupt numbers (bits of its one interrupt bank).
pub mod irq {
    /// The VIA (Cuda).
    pub const VIA: u32 = 18;
    /// The SCC's channels.
    pub const SCC_A: u32 = 15;
    pub const SCC_B: u32 = 16;
    /// The 53C94 (external SCSI) and its DMA channel (0).
    pub const CURIO: u32 = 12;
    pub const CURIO_DMA: u32 = 0;
    /// MESH (internal SCSI) and its DMA channel (10).
    pub const MESH: u32 = 13;
    pub const MESH_DMA: u32 = 10;
    /// AWACS (sound) and its DMA channels: output 8, input 9.
    pub const AWACS: u32 = 17;
    pub const SOUND_OUT_DMA: u32 = 8;
    pub const SOUND_IN_DMA: u32 = 9;
    /// Control's VBL interrupt (on the Chaos side).
    pub const CONTROL: u32 = 26;
}

/// The 8500/120's processor, 120 MHz; about as many instructions a second.
pub const REAL_MIPS: u32 = 120;

/// One video frame (60 Hz) in VIA cycles (7.8336 MHz).
pub const FRAME_CYCLES: u32 = 130_560;

/// VIA cycles of quiet on the serial line before the next typed byte.
const SERIAL_QUIET_CYCLES: u32 = 6_000;
/// Device cycles a DBDMA channel's interrupt stays raised at most (a pulse,
/// about 130 microseconds, as on the Beige G3's Heathrow).
pub(crate) const DMA_PULSE_CYCLES: u32 = 1024;

/// An access to an address nothing answers: (address, size, written?).
pub type Unmapped = (u32, u8, bool);

/// The board: memory, ROM and the devices, as the processor sees them.
/// Saved whole in a state, but for the ROM and the diagnostics.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct TntBus {
    pub ram: Vec<u8>,
    #[serde(skip)]
    pub rom: Vec<u8>,
    /// Bandit's configuration address register, as the PCI value.
    bandit_addr: u32,
    /// Chaos's configuration address register.
    chaos_addr: u32,
    /// Bandit's own function (106B:0001).
    pub bandit: PciFunction,
    /// Grand Central (106B:0002).
    pub gc_cfg: PciFunction,
    /// Control video's configuration space (device 11 on the Chaos bus).
    pub chaos: PciFunction,
    /// Control video: its registers, VRAM and the RaDACal.
    pub control: Control,
    /// MESH and the 53C94 with their DBDMA channels.
    pub scsi: scsi::Scsi,
    /// The AWACS sound cell with its DBDMA channels.
    pub sound: sound::Sound,
    /// The disks on the internal (MESH) and external (53C94) buses.
    pub internal: Ncr5380,
    pub external: Ncr5380,
    /// Grand Central's interrupt registers: events latched on rising
    /// edges, the enable mask, the input levels.
    pub int_event: u32,
    pub int_enable: u32,
    pub int_level: u32,
    pub via: Via6522,
    pub cuda: Cuda,
    pub scc: Scc,
    /// What the guest wrote to SCC channel A (Open Firmware's `ttya`).
    pub console: Vec<u8>,
    /// Bytes typed on the serial console, fed to channel A's receiver one
    /// at a time once the guest has read the previous one and the line
    /// has been quiet (Open Firmware's type-ahead is short).
    pub serial_in: VecDeque<u8>,
    serial_outstanding: Option<u8>,
    serial_quiet: u32,
    /// The 8 KB NVRAM: Open Firmware's variables and, early in the
    /// start-up, the ROM's scratch memory (it keeps return addresses there
    /// before RAM is set up).
    pub nvram: Vec<u8>,
    /// The start-up disk chosen from outside
    /// (`mac_devices::rtc::startup_record_for_scsi_bus`), put into the
    /// extended PRAM when the ROM reads its record there
    /// ([`TntBus::read_nvram`]).
    #[serde(skip)]
    pub startup_record: Option<[u8; 4]>,
    /// The NVRAM page (32 bytes) the window at `+0x1F000` shows, set by
    /// writing `address >> 5` to `+0x1D000`.
    nvram_page: u32,
    /// Hammerhead's registers, latched (by 8-byte offset).
    pub hammerhead: BTreeMap<u32, u32>,
    /// Grand Central's cells nothing models yet, latched by offset.
    gc_latch: BTreeMap<u32, u32>,
    /// Count of accesses to each unmodelled address.
    #[serde(skip)]
    pub unmapped: BTreeMap<Unmapped, u64>,
    /// The first accesses to unmodelled addresses, in order, with the
    /// value written (or 0).
    #[serde(skip)]
    pub unmapped_log: VecDeque<(Unmapped, u32)>,
    /// PCI configuration accesses: (bridge, address register, register
    /// read or written, value, write?).
    #[serde(skip)]
    pub pci_log: Vec<(char, u32, u32, bool)>,
    /// Diagnostics: the last accesses to Grand Central's interrupt
    /// registers (offset, value, write?).
    #[serde(skip)]
    pub int_log: VecDeque<(u32, u32, bool)>,
    /// Diagnostics: Control's accesses (VRAM?, offset, size, value, write?).
    #[serde(skip)]
    pub control_log: Vec<(bool, u32, u8, u32, bool)>,
    /// Diagnostics: stores of this word are recorded in `watched`.
    #[serde(skip)]
    pub watch_value: Option<u32>,
    /// (address, value) of watched stores, and of loads from addresses a
    /// watched store went to.
    #[serde(skip)]
    pub watched: Vec<(u32, u32, bool)>,
    via_accum: u64,
    frame_accum: u32,
    pub frames: u64,
}

/// The board's Cuda. An I2C request to an address nothing answers at gets
/// Cuda's error packet, as on the real board (`Cuda::i2c_errors`): with an
/// empty answer instead, System 7.5.3's `'gpch'` 750 found every chip of
/// the TV models on the I2C bus, published Gestalt `'tv  '` = `0x3F`, and a
/// QuickTime video digitizer (`'vdig'` -16731) that then opened read the
/// 68k ROM's address `0x40800012`, which nothing maps here: a bus error at
/// start-up whenever the DR emulator was on (docs/power-mac-8500.md).
fn board_cuda() -> Cuda {
    let mut cuda = Cuda::new();
    cuda.i2c_errors = true;
    cuda
}

impl TntBus {
    /// The board with `ram_mb` of RAM and 2 MB of VRAM.
    pub fn new(ram_mb: usize) -> TntBus {
        TntBus::with_vram(ram_mb, 2)
    }

    /// The board with `ram_mb` of RAM and `vram_mb` (2 or 4) of VRAM.
    pub fn with_vram(ram_mb: usize, vram_mb: usize) -> TntBus {
        let mut bandit = PciFunction::new(0x106B, 0x0001, 0x06_0000, 3);
        bandit.cfg[0x0E] = 0;
        let mut gc_cfg = PciFunction::new(0x106B, 0x0002, 0xFF_0000, 0);
        gc_cfg.set_bar(0, GC_SIZE, 0);
        // Control video, the one function on the Chaos bus: its
        // registers (4 KB) in BAR1, its VRAM aperture (64 MB) in BAR2.
        let mut chaos = PciFunction::new(0x106B, 0x0003, 0, 0);
        chaos.set_bar(1, 0x1000, 0);
        chaos.set_bar(2, 0x400_0000, 0);
        TntBus {
            ram: vec![0; ram_mb << 20],
            rom: vec![0xFF; ROM_SIZE],
            bandit_addr: 0,
            chaos_addr: 0,
            bandit,
            gc_cfg,
            chaos,
            control: Control::new(vram_mb),
            scsi: scsi::Scsi::new(),
            sound: sound::Sound::new(),
            internal: Ncr5380::default(),
            external: Ncr5380::default(),
            int_event: 0,
            int_enable: 0,
            int_level: 0,
            via: Via6522::new(),
            cuda: board_cuda(),
            scc: Scc::new(),
            console: Vec::new(),
            serial_in: VecDeque::new(),
            serial_outstanding: None,
            serial_quiet: 0,
            nvram: vec![0; NVRAM_SIZE],
            startup_record: None,
            nvram_page: 0,
            hammerhead: BTreeMap::new(),
            gc_latch: BTreeMap::new(),
            unmapped: BTreeMap::new(),
            unmapped_log: VecDeque::new(),
            pci_log: Vec::new(),
            int_log: VecDeque::new(),
            control_log: Vec::new(),
            watch_value: None,
            watched: Vec::new(),
            via_accum: 0,
            frame_accum: 0,
            frames: 0,
        }
    }

    /// A byte of RAM or ROM at physical address `pa`, read without side
    /// effects (the debugger's memory view); `None` elsewhere.
    pub fn peek8(&self, pa: u32) -> Option<u8> {
        let a = pa as usize;
        if a < self.ram.len() {
            return Some(self.ram[a]);
        }
        pa.checked_sub(ROM_BASE)
            .and_then(|o| self.rom.get(o as usize).copied())
    }

    fn note_unmapped(&mut self, pa: u32, size: u8, write: bool, v: u32) {
        let key = (pa, size, write);
        *self.unmapped.entry(key).or_insert(0) += 1;
        if self.unmapped_log.len() < 4096 {
            self.unmapped_log.push_back((key, v));
        }
    }

    // ---- interrupts ----

    /// Drive Grand Central's input `n`: the event latches on a rising edge.
    pub fn set_irq(&mut self, n: u32, level: bool) {
        let bit = 1u32 << n;
        let was = self.int_level & bit != 0;
        if level == was {
            return;
        }
        // An event on the rising edge; in 68k mode (bit 31 of the mask)
        // on the falling one too, so the nanokernel works out the 68k
        // interrupt level again when a source is cleared.
        if level || self.int_enable & INT_68K_MODE != 0 {
            self.int_event |= bit;
        }
        if level {
            self.int_level |= bit;
        } else {
            self.int_level &= !bit;
        }
    }

    /// Bring a DBDMA channel's interrupt up to date: a pulse of
    /// [`DMA_PULSE_CYCLES`] at most, of which `line` is what is left.
    /// `asked`: a descriptor asked for one just now. Each one that asks
    /// gives an edge, also while the last pulse is up: a driver that
    /// starts its next program from the interrupt of the one before waits
    /// for each one's (as on the Beige G3, docs/ppc-g3.md).
    pub(crate) fn pulse_irq(&mut self, n: u32, asked: bool, line: u32) {
        if asked {
            self.set_irq(n, false);
        }
        self.set_irq(n, line > 0);
    }

    pub fn irq_pending(&self) -> bool {
        self.int_event & self.int_enable != 0
    }

    // ---- PCI configuration ----

    /// Which function a configuration address names on Bandit's bus:
    /// type 0 cycles select a device by a one-hot bit from 11 up.
    fn bandit_function(&mut self, addr: u32) -> Option<&mut PciFunction> {
        if addr & 1 != 0 {
            // Type 1: a bus behind a bridge; there is none.
            return None;
        }
        let func = (addr >> 8) & 7;
        let idsel = addr & 0xFFFF_F800;
        if func != 0 || idsel.count_ones() != 1 {
            return None;
        }
        match idsel.trailing_zeros() {
            BANDIT_DEV => Some(&mut self.bandit),
            GC_DEV => Some(&mut self.gc_cfg),
            _ => None,
        }
    }

    fn chaos_function(&mut self, addr: u32) -> Option<&mut PciFunction> {
        if addr & 1 != 0 || (addr >> 8) & 7 != 0 {
            return None;
        }
        let idsel = addr & 0xFFFF_F800;
        if idsel.count_ones() == 1 && idsel.trailing_zeros() == BANDIT_DEV {
            Some(&mut self.chaos)
        } else {
            None
        }
    }

    /// A configuration data read of `size` bytes at byte `lane` of the
    /// selected register, as the bytes appear in memory (PCI order).
    fn config_read(&mut self, chaos: bool, lane: u32, size: u8) -> u32 {
        let addr = if chaos {
            self.chaos_addr
        } else {
            self.bandit_addr
        };
        let reg = addr & 0xFC;
        let word = match if chaos {
            self.chaos_function(addr)
        } else {
            self.bandit_function(addr)
        } {
            Some(f) => f.read(reg),
            None => 0xFFFF_FFFF,
        };
        self.pci_log
            .push((if chaos { 'C' } else { 'B' }, addr, word, false));
        // The word in memory is little-endian; a big-endian load of `size`
        // bytes at `lane` sees them in that order.
        let bytes = word.to_le_bytes();
        let mut v = 0u32;
        for i in 0..u32::from(size) {
            v = v << 8 | u32::from(bytes[((lane + i) & 3) as usize]);
        }
        v
    }

    fn config_write(&mut self, chaos: bool, lane: u32, size: u8, v: u32) {
        let addr = if chaos {
            self.chaos_addr
        } else {
            self.bandit_addr
        };
        let reg = addr & 0xFC;
        self.pci_log
            .push((if chaos { 'C' } else { 'B' }, addr, v, true));
        let f = if chaos {
            self.chaos_function(addr)
        } else {
            self.bandit_function(addr)
        };
        let Some(f) = f else { return };
        let mut bytes = f.read(reg).to_le_bytes();
        for i in 0..u32::from(size) {
            let shift = 8 * (u32::from(size) - 1 - i);
            bytes[((lane + i) & 3) as usize] = (v >> shift) as u8;
        }
        f.write(reg, u32::from_le_bytes(bytes));
    }

    /// A bridge's register window: (is Chaos, offset), for an address in
    /// one of the two bridges' ranges.
    fn bridge(pa: u32) -> Option<(bool, u32)> {
        match pa {
            0xF280_0000..=0xF2FF_FFFF => Some((false, pa - BANDIT_BASE)),
            0xF080_0000..=0xF0FF_FFFF => Some((true, pa - CHAOS_BASE)),
            _ => None,
        }
    }

    fn bridge_read(&mut self, chaos: bool, off: u32, size: u8) -> u32 {
        if off >= 0xC0_0000 {
            return self.config_read(chaos, off & 3, size);
        }
        // The address register reads back as written.
        let a = if chaos {
            self.chaos_addr
        } else {
            self.bandit_addr
        };
        let bytes = a.to_le_bytes();
        let mut v = 0u32;
        for i in 0..u32::from(size) {
            v = v << 8 | u32::from(bytes[((off + i) & 3) as usize]);
        }
        v
    }

    fn bridge_write(&mut self, chaos: bool, off: u32, size: u8, v: u32) {
        if off >= 0xC0_0000 {
            self.config_write(chaos, off & 3, size, v);
            return;
        }
        let a = if chaos {
            &mut self.chaos_addr
        } else {
            &mut self.bandit_addr
        };
        let mut bytes = a.to_le_bytes();
        for i in 0..u32::from(size) {
            let shift = 8 * (u32::from(size) - 1 - i);
            bytes[((off + i) & 3) as usize] = (v >> shift) as u8;
        }
        *a = u32::from_le_bytes(bytes);
    }

    // ---- Grand Central ----

    fn sync_cuda(&mut self) {
        if std::mem::take(&mut self.via.sr_written) {
            self.cuda.sr_written(self.via.sr);
        }
        self.cuda.pb_changed(&mut self.via);
    }

    fn sample_via_irq(&mut self) {
        let line = self.via.irq();
        self.set_irq(irq::VIA, line);
    }

    /// Which SCC register an offset is: (channel, 1 = A; data?). At
    /// `+0x12000` the Mac-compatible layout (B control, A control, B data,
    /// A data, two bytes apart); at `+0x13000` the `escc` one (B control
    /// `+0x00`, B data `+0x10`, A control `+0x20`, A data `+0x30`).
    fn scc_reg(off: u32) -> (usize, bool) {
        if off < 0x13000 {
            let r = (off >> 1) & 3;
            ((r & 1) as usize, r & 2 != 0)
        } else {
            let r = (off >> 4) & 3;
            ((r >> 1) as usize, r & 1 != 0)
        }
    }

    fn gc_read8(&mut self, off: u32) -> Option<u8> {
        if let Some(v) = self.scsi_read8(off) {
            return Some(v);
        }
        Some(match off {
            0x12000..=0x13FFF => {
                let (ch, data) = Self::scc_reg(off);
                if data {
                    if ch == 1 {
                        self.serial_outstanding = None;
                        self.serial_quiet = 0;
                    }
                    self.scc.read_data(ch)
                } else {
                    self.scc.read_ctrl(ch)
                }
            }
            0x16000..=0x17FFF => {
                let reg = ((off - 0x16000) >> 9) as u8 & 15;
                let v = self.via.read(reg);
                self.log_int(0x1000 | u32::from(reg), u32::from(v), false);
                self.sample_via_irq();
                v
            }
            NVRAM_DATA..=0x1F1FF => self.read_nvram(self.nvram_index(off)),
            // The Ethernet address, one byte every 16.
            0x19000..=0x1907F => ENET_ADDRESS[((off >> 4) & 7) as usize],
            // Board register 1, a little-endian word (the ROM reads it with
            // `lwbrx`).
            0x1A000..=0x1A00F => (u32::from(BOARD_REG_8500) >> (8 * (off & 3))) as u8,
            NVRAM_PAGE..=0x1D003 => self.nvram_page.to_le_bytes()[(off & 3) as usize],
            // The RaDACal: four byte registers, 16 bytes apart.
            RADACAL..=0x1BFFF => self.control.dac.read((off >> 4) & 3),
            _ => return None,
        })
    }

    fn gc_write8(&mut self, off: u32, v: u8) -> bool {
        if self.scsi_write8(off, v) {
            return true;
        }
        match off {
            0x12000..=0x13FFF => {
                let (ch, data) = Self::scc_reg(off);
                if data {
                    self.scc.write_data(ch, v);
                    if ch == 1 {
                        self.console.push(v);
                        self.serial_quiet = 0;
                    }
                } else {
                    self.scc.write_ctrl(ch, v);
                    // A channel reset empties the receiver: the byte in
                    // flight is typed again once it is enabled.
                    if !self.scc.rx_enabled(1) {
                        if let Some(b) = self.serial_outstanding.take() {
                            self.serial_in.push_front(b);
                        }
                    }
                }
            }
            0x16000..=0x17FFF => {
                let reg = ((off - 0x16000) >> 9) as u8 & 15;
                self.log_int(0x1000 | u32::from(reg), u32::from(v), true);
                self.via.write(reg, v);
                self.sync_cuda();
                self.sample_via_irq();
            }
            NVRAM_DATA..=0x1F1FF => {
                let i = self.nvram_index(off);
                self.nvram[i] = v;
            }
            // The page register is a little-endian halfword (address bits
            // 5-14): the Mac OS's NVRAM routine stores `address >> 5`
            // byte-swapped, the low byte at `+0x1D000` and the high byte
            // at `+0x1D001`.
            NVRAM_PAGE..=0x1D00F => {
                let shift = 8 * (off & 1);
                self.nvram_page = self.nvram_page & !(0xFF << shift) | u32::from(v) << shift;
            }
            RADACAL..=0x1BFFF => self.control.dac.write((off >> 4) & 3, v),
            _ => return false,
        }
        true
    }

    /// Grand Central's 32-bit registers (little-endian; the value as the
    /// register holds it).
    fn gc_read32(&mut self, off: u32) -> Option<u32> {
        let v = self.gc_read32_inner(off)?;
        if off < 0x40 {
            self.log_int(off, v, false);
        }
        Some(v)
    }

    fn log_int(&mut self, off: u32, v: u32, w: bool) {
        if self.int_log.len() == 64 {
            self.int_log.pop_front();
        }
        self.int_log.push_back((off, v, w));
    }

    fn gc_read32_inner(&mut self, off: u32) -> Option<u32> {
        if let Some(v) = self.scsi_dma_read(off) {
            return Some(v);
        }
        if let Some(v) = self.sound_read32(off) {
            return Some(v);
        }
        Some(match off {
            0x1A000..=0x1A00F => u32::from(BOARD_REG_8500),
            // Events read through the mask.
            0x20 => self.int_event & self.int_enable,
            0x24 => self.int_enable,
            0x2C => self.int_level | LEVEL_IDLE_HIGH,
            _ => return None,
        })
    }

    /// Read a byte of NVRAM. The read of the start-up disk's record puts a
    /// disk chosen from outside there first, once the extended PRAM is
    /// signed: on a blank PRAM the ROM first sets its defaults, which would
    /// wipe a record already there.
    fn read_nvram(&mut self, at: usize) -> u8 {
        if at == STARTUP_RECORD && self.nvram[XPRAM + 0x0C..XPRAM + 0x10] == *b"NuMc" {
            if let Some(r) = self.startup_record.take() {
                self.nvram[at..at + 4].copy_from_slice(&r);
            }
        }
        self.nvram[at]
    }

    fn nvram_index(&self, off: u32) -> usize {
        ((self.nvram_page << 5 | ((off - NVRAM_DATA) >> 4) & 0x1F) as usize) % NVRAM_SIZE
    }

    fn gc_write32(&mut self, off: u32, v: u32) -> bool {
        if off < 0x40 {
            self.log_int(off, v, true);
        }
        if self.scsi_dma_write(off, v) || self.sound_write32(off, v) {
            return true;
        }
        match off {
            NVRAM_PAGE => self.nvram_page = v & 0xFFFF,
            0x24 => self.int_enable = v,
            0x28 if v & 0x8000_0000 != 0 => self.int_event = 0,
            0x28 => {
                self.int_event &= !v;
                // The sound channels' interrupts end when acknowledged.
                self.ack_sound(v);
            }
            _ => return false,
        }
        true
    }

    // ---- time ----

    /// Bring the devices up to date after `instructions` instructions.
    pub fn advance(&mut self, instructions: u32) {
        self.via_accum += u64::from(instructions) * 7_834;
        let per = u64::from(REAL_MIPS) * 1000;
        let cycles = (self.via_accum / per) as u32;
        self.via_accum %= per;
        if cycles == 0 {
            return;
        }
        self.scc.advance(cycles);
        self.via.advance(cycles);
        self.cuda.advance(cycles, &mut self.via);
        self.cuda.tick_clock(cycles);
        self.serial_quiet = self.serial_quiet.saturating_add(cycles);
        if self.serial_outstanding.is_none()
            && self.serial_quiet >= SERIAL_QUIET_CYCLES
            && self.scc.rx_enabled(1)
        {
            if let Some(b) = self.serial_in.pop_front() {
                self.scc.push_rx_bytes(1, &[b]);
                self.serial_outstanding = Some(b);
            }
        }
        let scc = self.scc.irq();
        self.set_irq(irq::SCC_A, scc);
        self.sample_via_irq();
        self.advance_scsi(cycles);
        self.advance_sound(cycles);
        self.control.advance(cycles);
        let vbl = self.control.irq();
        self.set_irq(irq::CONTROL, vbl);
        self.frame_accum += cycles;
        while self.frame_accum >= FRAME_CYCLES {
            self.frame_accum -= FRAME_CYCLES;
            self.frames += 1;
        }
    }

    /// A Hammerhead register's offset (16 bytes apart; one byte each, in
    /// the top byte of a word).
    fn hammerhead_offset(pa: u32) -> Option<u32> {
        (HAMMERHEAD_BASE..HAMMERHEAD_BASE + 0x500)
            .contains(&pa)
            .then(|| (pa - HAMMERHEAD_BASE) & !0xF)
    }

    fn hammerhead_read(&mut self, off: u32) -> u8 {
        match off {
            hammerhead::ID => hammerhead::ID_TNT,
            hammerhead::MOTHERBOARD_ID => hammerhead::MOTHERBOARD_8500,
            hammerhead::CPU_SPEED => hammerhead::BUS_50_MHZ,
            hammerhead::WHO_AM_I => hammerhead::PRIMARY_CPU,
            hammerhead::L2_CACHE => 0,
            _ => {
                let v = self.hammerhead.get(&off).copied();
                if v.is_none() {
                    self.note_unmapped(HAMMERHEAD_BASE + off, 1, false, 0);
                }
                v.unwrap_or(0) as u8
            }
        }
    }

    // ---- Control ----

    /// Control's windows: (VRAM?, offset) for an address in BAR2 (VRAM) or
    /// BAR1 (registers) as Open Firmware placed them.
    fn control_window(&self, pa: u32) -> Option<(bool, u32)> {
        for (n, vram) in [(2, true), (1, false)] {
            if let Some((base, size)) = self.chaos.memory_window(n) {
                if pa.wrapping_sub(base) < size {
                    return Some((vram, pa - base));
                }
            }
        }
        None
    }

    /// A read of `size` bytes in Control's windows, as they appear in
    /// memory (registers are little-endian words).
    fn control_read(&mut self, pa: u32, size: u32) -> Option<u32> {
        let (vram, off) = self.control_window(pa)?;
        if vram {
            let v = self.control.vram_read(off, size);
            self.log_control(vram, off, size, v, false);
            return Some(v);
        }
        let bytes = self
            .control
            .read_reg((off as usize >> 4) & 31)
            .to_le_bytes();
        Some((0..size).fold(0, |v, i| {
            v << 8 | u32::from(bytes[((off + i) & 3) as usize])
        }))
    }

    /// Diagnostics: Control's register accesses, and VRAM accesses outside
    /// long runs of stores, while the log has room.
    fn log_control(&mut self, vram: bool, off: u32, size: u32, v: u32, write: bool) {
        if self.control_log.len() >= 600 {
            return;
        }
        if vram {
            if let Some(&(true, last, _, _, true)) = self.control_log.last() {
                if write && off.wrapping_sub(last) < 0x100 {
                    return;
                }
            }
        }
        self.control_log.push((vram, off, size as u8, v, write));
    }

    fn control_write(&mut self, pa: u32, size: u32, v: u32) -> bool {
        let Some((vram, off)) = self.control_window(pa) else {
            return false;
        };
        if vram {
            self.control.vram_write(off, size, v);
            self.log_control(vram, off, size, v, true);
            return true;
        }
        self.log_control(vram, off, size, v, true);
        let r = (off as usize >> 4) & 31;
        let mut bytes = self.control.regs[r].to_le_bytes();
        for i in 0..size {
            bytes[((off + i) & 3) as usize] = (v >> (8 * (size - 1 - i))) as u8;
        }
        self.control.write_reg(r, u32::from_le_bytes(bytes));
        true
    }

    fn gc_offset(pa: u32) -> Option<u32> {
        (GC_BASE..GC_BASE + GC_SIZE)
            .contains(&pa)
            .then(|| pa - GC_BASE)
    }
}

impl Bus for TntBus {
    fn external_interrupt(&mut self) -> bool {
        self.irq_pending()
    }

    fn read8(&mut self, pa: u32) -> u8 {
        if (pa as usize) < self.ram.len() {
            return self.ram[pa as usize];
        }
        if pa >= ROM_BASE {
            return self.rom[(pa - ROM_BASE) as usize];
        }
        if let Some((chaos, off)) = Self::bridge(pa) {
            return self.bridge_read(chaos, off, 1) as u8;
        }
        if let Some(v) = self.control_read(pa, 1) {
            return v as u8;
        }
        if let Some(off) = Self::hammerhead_offset(pa) {
            return self.hammerhead_read(off);
        }
        if let Some(off) = Self::gc_offset(pa) {
            if let Some(v) = self.gc_read8(off) {
                return v;
            }
            if let Some(w) = self.gc_read32(off & !3) {
                return w.to_le_bytes()[(off & 3) as usize];
            }
            let v = self.gc_latch.get(&off).copied().unwrap_or(0) as u8;
            self.note_unmapped(pa, 1, false, 0);
            return v;
        }
        self.note_unmapped(pa, 1, false, 0);
        0xFF
    }

    fn write8(&mut self, pa: u32, v: u8) {
        if (pa as usize) < self.ram.len() {
            self.ram[pa as usize] = v;
            return;
        }
        if let Some((chaos, off)) = Self::bridge(pa) {
            self.bridge_write(chaos, off, 1, u32::from(v));
            return;
        }
        if self.control_write(pa, 1, u32::from(v)) {
            return;
        }
        if let Some(off) = Self::gc_offset(pa) {
            if self.gc_write8(off, v) {
                return;
            }
            self.gc_latch.insert(off, u32::from(v));
        }
        self.note_unmapped(pa, 1, true, u32::from(v));
    }

    fn read16(&mut self, pa: u32) -> u16 {
        if (pa as usize) + 1 < self.ram.len() {
            let i = pa as usize;
            return u16::from_be_bytes([self.ram[i], self.ram[i + 1]]);
        }
        if pa >= ROM_BASE {
            let i = (pa - ROM_BASE) as usize;
            return u16::from_be_bytes([self.rom[i], self.rom[i + 1]]);
        }
        if let Some((chaos, off)) = Self::bridge(pa) {
            return self.bridge_read(chaos, off, 2) as u16;
        }
        if let Some(v) = self.control_read(pa, 2) {
            return v as u16;
        }
        if Self::gc_offset(pa).is_some() || Self::hammerhead_offset(pa).is_some() {
            // Byte registers: the two bytes in address order.
            return u16::from(self.read8(pa)) << 8 | u16::from(self.read8(pa + 1));
        }
        self.note_unmapped(pa, 2, false, 0);
        0xFFFF
    }

    fn write16(&mut self, pa: u32, v: u16) {
        if (pa as usize) + 1 < self.ram.len() {
            let i = pa as usize;
            self.ram[i..i + 2].copy_from_slice(&v.to_be_bytes());
            return;
        }
        if let Some((chaos, off)) = Self::bridge(pa) {
            self.bridge_write(chaos, off, 2, u32::from(v));
            return;
        }
        if self.control_write(pa, 2, u32::from(v)) {
            return;
        }
        if Self::gc_offset(pa).is_some() {
            self.write8(pa, (v >> 8) as u8);
            self.write8(pa + 1, v as u8);
            return;
        }
        self.note_unmapped(pa, 2, true, u32::from(v));
    }

    fn read32(&mut self, pa: u32) -> u32 {
        if (pa as usize) + 3 < self.ram.len() {
            let i = pa as usize;
            return u32::from_be_bytes(self.ram[i..i + 4].try_into().unwrap());
        }
        if pa >= ROM_BASE {
            let i = (pa - ROM_BASE) as usize;
            return u32::from_be_bytes(self.rom[i..i + 4].try_into().unwrap());
        }
        if let Some((chaos, off)) = Self::bridge(pa) {
            return self.bridge_read(chaos, off, 4);
        }
        if let Some(v) = self.control_read(pa, 4) {
            return v;
        }
        if let Some(off) = Self::gc_offset(pa) {
            if let Some(v) = self.gc_read32(off) {
                return v.swap_bytes();
            }
            let v = self.gc_latch.get(&off).copied().unwrap_or(0);
            self.note_unmapped(pa, 4, false, 0);
            return v;
        }
        if let Some(off) = Self::hammerhead_offset(pa) {
            return u32::from(self.hammerhead_read(off)) << 24;
        }
        self.note_unmapped(pa, 4, false, 0);
        0xFFFF_FFFF
    }

    fn write32(&mut self, pa: u32, v: u32) {
        if self.watch_value == Some(v) && self.watched.len() < 400 {
            self.watched.push((pa, v, true));
        }
        if (pa as usize) + 3 < self.ram.len() {
            let i = pa as usize;
            self.ram[i..i + 4].copy_from_slice(&v.to_be_bytes());
            return;
        }
        if let Some((chaos, off)) = Self::bridge(pa) {
            self.bridge_write(chaos, off, 4, v);
            return;
        }
        if self.control_write(pa, 4, v) {
            return;
        }
        if let Some(off) = Self::gc_offset(pa) {
            if self.gc_write32(off, v.swap_bytes()) {
                return;
            }
            self.gc_latch.insert(off, v);
        }
        if let Some(off) = Self::hammerhead_offset(pa) {
            self.hammerhead.insert(off, v >> 24);
            return;
        }
        self.note_unmapped(pa, 4, true, v);
    }

    fn ram(&mut self) -> Option<&mut [u8]> {
        if self.watch_value.is_some() {
            // Every access through the methods above, so stores are seen.
            return None;
        }
        Some(&mut self.ram)
    }

    fn rom(&self) -> Option<(u32, &[u8])> {
        Some((ROM_BASE, &self.rom))
    }
}

/// The Power Macintosh 8500/120.
pub struct Pm8500 {
    pub cpu: Cpu,
    pub bus: TntBus,
    /// Resets since the machine was made: Cuda's (the Mac OS's Restart)
    /// and [`Pm8500::reset`]'s. Not in a state.
    pub resets: u32,
}

const STATE_MAGIC: &[u8; 8] = b"PM8500D\0";

impl Pm8500 {
    /// A machine with `ram_mb` of RAM and no ROM (see [`Pm8500::load_rom`]).
    pub fn new(ram_mb: usize) -> Pm8500 {
        Pm8500::with_vram(ram_mb, 2)
    }

    /// A machine with `ram_mb` of RAM and `vram_mb` (2 or 4) of VRAM.
    pub fn with_vram(ram_mb: usize, vram_mb: usize) -> Pm8500 {
        let mut cpu = Cpu::with_model(CpuModel::Ppc604);
        // The 604's time base counts at a quarter of the 50 MHz bus: about
        // ten instructions a tick at 120 MHz.
        cpu.tb_div = 10;
        Pm8500 {
            cpu,
            bus: TntBus::with_vram(ram_mb, vram_mb),
            resets: 0,
        }
    }

    /// A hardware reset (Cuda's reset line, the emulator's Reset): the
    /// processor and the devices start over. RAM, the ROM, NVRAM (with the
    /// PRAM), the clock, the monitor and the disks stay.
    pub fn reset(&mut self) {
        let old = &mut self.bus;
        let mut bus = TntBus::with_vram(0, old.control.vram.len() / control::BANK * 2);
        bus.ram = std::mem::take(&mut old.ram);
        bus.rom = std::mem::take(&mut old.rom);
        bus.nvram = std::mem::take(&mut old.nvram);
        bus.startup_record = old.startup_record;
        bus.internal = std::mem::take(&mut old.internal);
        bus.external = std::mem::take(&mut old.external);
        bus.cuda = std::mem::replace(&mut old.cuda, Cuda::new());
        bus.cuda.host_reset(&mut bus.via);
        bus.control.set_monitor(old.control.monitor);
        bus.frames = old.frames;
        let mut cpu = Cpu::with_model(CpuModel::Ppc604);
        cpu.tb_div = self.cpu.tb_div;
        cpu.use_jit = self.cpu.use_jit;
        self.cpu = cpu;
        self.bus = bus;
        self.cpu
            .set_code_memory(self.bus.ram.len() as u32, ROM_BASE, ROM_SIZE as u32);
        self.resets += 1;
    }

    /// Install the 4 MB boot ROM.
    pub fn load_rom(&mut self, image: &[u8]) -> bool {
        if image.len() != ROM_SIZE {
            return false;
        }
        self.bus.rom.copy_from_slice(image);
        self.cpu
            .set_code_memory(self.bus.ram.len() as u32, ROM_BASE, ROM_SIZE as u32);
        true
    }

    /// The whole machine as bytes: the processor, RAM, NVRAM and the
    /// devices, tied to the ROM by its CRC32.
    pub fn save_state(&self) -> Vec<u8> {
        let mut out = STATE_MAGIC.to_vec();
        out.extend_from_slice(&mac_core::rom_db::crc32(&self.bus.rom).to_le_bytes());
        out.extend(postcard::to_stdvec(&(&self.cpu, &self.bus)).expect("state serializes"));
        out
    }

    /// Restore a state [`Pm8500::save_state`] made with the same ROM.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let body = mac_core::state::strip_magic(data, STATE_MAGIC)?;
        let (sum, body) = body.split_at_checked(4).ok_or("the state is cut short")?;
        if sum != mac_core::rom_db::crc32(&self.bus.rom).to_le_bytes() {
            return Err("the state was saved with a different ROM".into());
        }
        let (mut cpu, mut bus): (Cpu, TntBus) =
            postcard::from_bytes(body).map_err(|e| format!("the state does not load: {e}"))?;
        // The board's Cuda answers absent I2C devices with an error; states
        // saved before that was set carry the old setting.
        bus.cuda.i2c_errors = true;
        cpu.flush_tlb();
        cpu.use_jit = self.cpu.use_jit;
        bus.rom = std::mem::take(&mut self.bus.rom);
        self.cpu = cpu;
        self.bus = bus;
        self.cpu
            .set_code_memory(self.bus.ram.len() as u32, ROM_BASE, ROM_SIZE as u32);
        Ok(())
    }

    /// The screen as `00RRGGBB` words into `out`: its size, or `None`
    /// while Control's display is off.
    pub fn render_xrgb(&self, out: &mut Vec<u32>) -> Option<(usize, usize)> {
        self.bus.control.render_xrgb(out)
    }

    /// Move the sound played since the last call to `out`: 44,100 Hz,
    /// 16-bit, interleaved left and right
    /// ([`mac_devices::screamer::HOST_RATE`]). While nothing plays the
    /// stream goes on as silence, so it keeps pace with the machine.
    pub fn drain_audio(&mut self, out: &mut Vec<i16>) {
        self.bus.sound.awacs.drain(out);
    }

    /// Run a sixtieth of a second of machine time.
    pub fn step_frame(&mut self) {
        self.run(u64::from(REAL_MIPS) * 1_000_000 / 60);
    }

    /// The ADB mouse moved (counts; positive is right and down).
    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        self.bus.cuda.adb.mouse_move(dx, dy);
    }

    /// The ADB mouse button went down or up.
    pub fn mouse_button(&mut self, down: bool) {
        self.bus.cuda.adb.mouse_button(down);
    }

    /// A key of the ADB keyboard went down or up (ADB key code).
    pub fn key_event(&mut self, code: u8, down: bool) {
        self.bus.cuda.key_event(code, down);
    }

    /// Where the Mac OS has the pointer: the low-memory global `Mouse`
    /// (`$830`, vertical then horizontal), as (x, y). The Mac OS shows it
    /// with the RaDACal's hardware cursor (`Control::render_xrgb` draws
    /// it), not in the frame.
    pub fn pointer(&self) -> (i32, i32) {
        let word = |a: usize| i32::from(i16::from_be_bytes([self.bus.ram[a], self.bus.ram[a + 1]]));
        (word(0x832), word(0x830))
    }

    /// Move the pointer to (`x`, `y`) in steps, a few frames each, within
    /// `frames` frames; false if it did not get there.
    pub fn point_at(&mut self, x: i32, y: i32, frames: u32) -> bool {
        let mut near = 0;
        for _ in 0..frames / 2 {
            let (cx, cy) = self.pointer();
            let (dx, dy) = (x - cx, y - cy);
            if dx == 0 && dy == 0 {
                return true;
            }
            // The Mac OS's mouse scaling can step over a position for
            // good: one pixel off is taken after a few tries.
            if dx.abs() <= 1 && dy.abs() <= 1 {
                near += 1;
                if near > 8 {
                    return true;
                }
            }
            let step = |d: i32| {
                if d.abs() > 24 {
                    d.signum() * 6
                } else {
                    d.signum()
                }
            };
            self.mouse_move(step(dx), step(dy));
            self.step_frame();
            self.step_frame();
        }
        false
    }

    /// Point at (`x`, `y`) and click there.
    pub fn click_at(&mut self, x: i32, y: i32) -> bool {
        let ok = self.point_at(x, y, 1200);
        self.mouse_button(true);
        for _ in 0..8 {
            self.step_frame();
        }
        self.mouse_button(false);
        for _ in 0..8 {
            self.step_frame();
        }
        ok
    }

    /// The Finder is the running application: CurApName (68k low memory
    /// `$910`, where logical and physical addresses agree) is "Finder".
    pub fn finder_running(&self) -> bool {
        self.bus.ram.get(0x910..0x917) == Some(b"\x06Finder")
    }

    /// Put a disk image on the internal SCSI bus (MESH) at `id`.
    pub fn attach_internal_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.internal.attach_disk(id, image);
    }

    /// Put a disk image on the external SCSI bus (the 53C94) at `id`.
    pub fn attach_external_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.external.attach_disk(id, image);
    }

    /// Type on the serial console (SCC channel A).
    pub fn serial_send(&mut self, text: &str) {
        self.bus.serial_in.extend(text.bytes());
    }

    /// Run until the console output from byte `from` on contains `needle`
    /// (checked every 100,000 instructions), at most `max` instructions.
    pub fn run_until_console(&mut self, from: usize, needle: &str, max: u64) -> bool {
        let n = needle.as_bytes();
        let mut done = 0;
        loop {
            let tail = &self.bus.console[from.min(self.bus.console.len())..];
            if tail.windows(n.len().max(1)).any(|w| w == n) {
                return true;
            }
            if done >= max {
                return false;
            }
            self.run(100_000);
            done += 100_000;
        }
    }

    /// Type a line at the Open Firmware prompt and run to the next prompt
    /// (at most `max` instructions): the command and what it printed, as a
    /// terminal shows them, or `None` if no prompt came back.
    pub fn of_command(&mut self, line: &str, max: u64) -> Option<String> {
        let at = self.bus.console.len();
        let line_start = self.bus.console[..at]
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |i| i + 1);
        self.serial_send(line);
        self.serial_send("\r");
        if !self.run_until_console(at, " ok\r\n", max) {
            return None;
        }
        let ok = self.bus.console.len() - 1;
        if !self.run_until_console(ok, "> ", max) {
            return None;
        }
        Some(plain_text(&self.bus.console[line_start..]))
    }

    /// Run `n` instructions, bringing the devices up to date every few
    /// hundred.
    pub fn run(&mut self, n: u64) {
        let mut left = n;
        while left > 0 {
            let chunk = left.min(256);
            self.cpu.run(&mut self.bus, chunk);
            self.bus.advance(chunk as u32);
            let mut wrote = self.bus.take_dma_writes();
            wrote.append(&mut self.bus.take_sound_writes());
            for (lo, hi) in wrote {
                self.cpu.invalidate_code(lo, hi - lo);
            }
            self.cpu.ext_irq = self.bus.irq_pending();
            if std::mem::take(&mut self.bus.cuda.reset_requested) {
                // Cuda pulls the reset line (the Mac OS's Restart).
                self.reset();
            }
            left -= chunk;
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_control;

#[cfg(test)]
mod tests_scsi;

#[cfg(test)]
mod tests_sound;
