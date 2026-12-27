//! The NuBus Power Macintoshes of 1994 (Apple's "PDM" family: the 6100,
//! 7100 and 8100): a PowerPC 601, the HMC memory and L2 cache controller,
//! AMIC (Apple's memory-mapped I/O controller: the VIA and Cuda, the SCC,
//! the 53C94 SCSI chip, MACE Ethernet, the AWACS sound cell, SWIM3, the
//! on-board video's DAC and their DMA), and NuBus. There is no Open
//! Firmware: the 4 MB ROM (`9FEB69B3`) starts the Mac OS ROM's nanokernel
//! and 68k emulator itself.
//!
//! The board's map, the machine IDs, the HMC's control register and
//! AMIC's registers are as DingusPPC models them (its `machinepdm`, `hmc`
//! and `amic` sources, read for the facts). See docs/power-mac-pdm.md.

use std::collections::{BTreeMap, VecDeque};

use mac_devices::cuda::Cuda;
use mac_devices::via6522::IRQ_CA1;
use mac_devices::{Ncr5380, Scc, Via6522};
use ppc_core::{Bus, Cpu, CpuModel};

pub mod scsi;
pub mod sound;
pub mod video;

/// The ROM, 4 MB, at `0x40000000`, mirrored at the top of the address
/// space where the processor starts.
pub const ROM_BASE: u32 = 0x4000_0000;
pub const ROM_MIRROR: u32 = 0xFFC0_0000;
pub const ROM_SIZE: usize = 0x40_0000;

/// The RAM soldered on the board (the "motherboard bank"), at 0.
pub const BOARD_RAM: usize = 8 << 20;
/// The SIMM sockets' windows: socket n at `SOCKET_BASE + n *
/// SOCKET_STRIDE`, each with up to `SOCKET_MAX` of RAM from its start. The
/// ROM sizes each window from its top down in 2 MB steps (writing "David"
/// at the last 8 bytes of each step) and hands the nanokernel the banks it
/// found; nothing answers between them.
pub const SOCKET_BASE: u32 = 0x0100_0000;
pub const SOCKET_STRIDE: u32 = 0x0400_0000;
pub const SOCKET_MAX: usize = 32 << 20;
/// The windows the ROM looks at.
pub const SOCKETS: usize = 8;
/// The most SIMM memory the 7100 and 8100 models take (every window full).
pub const SIMM_MAX: usize = SOCKETS * SOCKET_MAX;
/// The 6100's SIMMs: its two sockets are filled as a pair and are one
/// bank, which the ROM looks for in one window from `0x08000000` to
/// `0x17FFFFFF` (the same "David" probes from the top down in 2 MB steps).
pub const SOCKET_BASE_6100: u32 = 0x0800_0000;
pub const SOCKET_MAX_6100: usize = 256 << 20;

/// Where a model's SIMM banks are in the physical map: bank n in the
/// window at `base + n * stride`, up to `max` from its start, `count`
/// windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SocketLayout {
    pub base: u32,
    pub stride: u32,
    pub max: usize,
    pub count: usize,
}

impl SocketLayout {
    /// The most SIMM memory the model takes (every window full).
    pub fn simm_max(self) -> usize {
        self.count * self.max
    }

    /// Where physical address `pa` is in a board's `ram` with SIMM banks
    /// of these sizes, if RAM: the board's RAM and bank 0 where they are,
    /// the other banks one after another behind bank 0.
    fn ram_index(self, sockets: &[usize], pa: u32) -> Option<usize> {
        let a = pa as usize;
        if a < BOARD_RAM {
            return Some(a);
        }
        let n = (pa.checked_sub(self.base)? / self.stride) as usize;
        let size = *sockets.get(n)?;
        let off = (pa - self.base) as usize - n * self.stride as usize;
        if off >= size {
            return None;
        }
        if n == 0 {
            return Some(a);
        }
        let before: usize = sockets[1..n].iter().sum();
        Some(self.base as usize + sockets[0] + before + off)
    }
}

/// How `simm_mb` of SIMMs fill `model`'s banks, in bytes: powers of two of
/// at most the window's size, largest first. On the 7100 and 8100 24 MB is
/// a 16 MB bank and an 8 MB one, as real SIMMs would be; the 6100 has one
/// bank (a pair of equal SIMMs), so what is over a power of two is left
/// out there.
pub fn socket_sizes(model: Model, simm_mb: usize) -> Vec<usize> {
    let layout = model.sockets();
    let mut left = (simm_mb << 20).min(layout.simm_max());
    let mut out = Vec::new();
    while left >= 1 << 20 && out.len() < layout.count {
        let size = (1usize << left.ilog2()).min(layout.max);
        out.push(size);
        left -= size;
    }
    out
}

/// `ram` in a state: its length and the 64 KB pages that are not all
/// zero. The 6100's bank starts at 128 MB, and the 120 MB between the
/// board's RAM and it are in `ram` (so that the processor's direct view is
/// the physical map) but hold nothing.
mod sparse_ram {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    const PAGE: usize = 0x1_0000;

    pub fn serialize<S: Serializer>(ram: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let pages: Vec<(u32, &[u8])> = ram
            .chunks(PAGE)
            .enumerate()
            .filter(|(_, page)| page.iter().any(|&b| b != 0))
            .map(|(n, page)| (n as u32, page))
            .collect();
        (ram.len() as u64, pages).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let (len, pages): (u64, Vec<(u32, Vec<u8>)>) = Deserialize::deserialize(d)?;
        let len = usize::try_from(len).map_err(serde::de::Error::custom)?;
        if len > super::RAM_LEN_MAX {
            return Err(serde::de::Error::custom("more RAM than any model has"));
        }
        let mut ram = vec![0; len];
        for (n, page) in pages {
            let at = n as usize * PAGE;
            ram.get_mut(at..at + page.len())
                .ok_or_else(|| serde::de::Error::custom("a page outside the RAM"))?
                .copy_from_slice(&page);
        }
        Ok(ram)
    }
}

/// The longest `ram` any model has (the 6100's window full).
const RAM_LEN_MAX: usize = SOCKET_BASE_6100 as usize + SOCKET_MAX_6100;

/// AMIC's 256 KB of registers.
pub const AMIC_BASE: u32 = 0x50F0_0000;
pub const AMIC_SIZE: u32 = 0x4_0000;
/// The HMC's control register (35 bits, one at a time).
pub const HMC_BASE: u32 = 0x50F4_0000;
pub const HMC_SIZE: u32 = 0x1_0000;
pub const HMC_BITS: u32 = 35;
/// The machine ID register: `A5 5A`, then the machine (`0x30`, a Power
/// Macintosh) and the model.
pub const MACHINE_ID: u32 = 0x5FFF_FFFC;

/// Time is counted in parts of a processor cycle: [`INSTRUCTION`] of them
/// for an instruction, [`CYCLE`] for a cycle. The 601 folds a branch into
/// the instructions around it, so the ROM's timing loop of eight additions
/// and a branch takes it eight cycles, not nine; the model has no pipeline
/// and spreads that over every instruction. The ratio is that of the whole
/// measurement: 9,218 instructions, for which the ROM's constant allows
/// 8,214 cycles (1,024 turns of eight and 22 around them).
const INSTRUCTION: u64 = 4107;
const CYCLE: u64 = 4609;
/// `Cpu::tb_step`'s units in one of those parts.
const CLOCK_UNIT: u32 = 125;
/// The processor's clock over the bus clock: 30, 33 and 40 MHz buses.
const BUS_RATIO: u64 = 2;
/// The HMC's register: while this bit is clear, a read of RAM takes a bus
/// clock more. The ROM finds the bus clock by timing the same uncached reads
/// with the bit clear and set (docs/power-mac-pdm.md).
const HMC_FAST_READ: u32 = 8;

/// Which PDM machine: its model byte in the machine ID register, its
/// processor clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Model {
    /// The 6100/60 ("PDM").
    Pm6100,
    /// The 7100/66 ("Carl Sagan").
    Pm7100,
    /// The 8100/80 ("Cold Fusion").
    Pm8100,
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Model::Pm6100 => "Power Macintosh 6100",
            Model::Pm7100 => "Power Macintosh 7100",
            Model::Pm8100 => "Power Macintosh 8100",
        }
    }

    pub fn id_byte(self) -> u8 {
        match self {
            Model::Pm6100 => 0x11,
            Model::Pm7100 => 0x12,
            Model::Pm8100 => 0x13,
        }
    }

    /// What one instruction and one tick of the 601's real-time clock
    /// (7.8125 MHz) are to each other, for `Cpu::tb_step` and
    /// `Cpu::tb_div`: 8.62, 9.48 and 11.49 instructions a tick.
    ///
    /// The ROM finds the processor's clock by timing 1,024 turns of a loop
    /// with the decrementer, and picks the machine's kind (`BoxFlag`) from
    /// the answer. At these rates it measures 60, 66 and 80 MHz
    /// (docs/power-mac-pdm.md).
    pub fn time_base(self) -> (u32, u32) {
        // A tick is MHz / 7.8125 cycles: MHz * 16 / 125.
        (
            INSTRUCTION as u32 * CLOCK_UNIT,
            self.mhz() * 16 * CYCLE as u32,
        )
    }

    /// Instructions a second.
    pub fn instructions_per_second(self) -> u64 {
        u64::from(self.mhz()) * 1_000_000 * CYCLE / INSTRUCTION
    }

    /// Where the model's SIMM banks are: the 7100's and 8100's eight
    /// windows, the 6100's one.
    pub fn sockets(self) -> SocketLayout {
        match self {
            Model::Pm6100 => SocketLayout {
                base: SOCKET_BASE_6100,
                stride: SOCKET_MAX_6100 as u32,
                max: SOCKET_MAX_6100,
                count: 1,
            },
            Model::Pm7100 | Model::Pm8100 => SocketLayout {
                base: SOCKET_BASE,
                stride: SOCKET_STRIDE,
                max: SOCKET_MAX,
                count: SOCKETS,
            },
        }
    }

    /// The processor's clock in MHz.
    pub fn mhz(self) -> u32 {
        match self {
            Model::Pm6100 => 60,
            Model::Pm7100 => 66,
            Model::Pm8100 => 80,
        }
    }
}

/// AMIC's register offsets (from `AMIC_BASE`).
pub mod amic {
    /// VIA1 (with Cuda): register n at `n << 9`.
    pub const VIA1: u32 = 0x0_0000;
    /// The SCC, in the Mac-compatible layout.
    pub const SCC: u32 = 0x0_4000;
    /// The Ethernet address ROM.
    pub const ENET_ROM: u32 = 0x0_8000;
    /// MACE.
    pub const MACE: u32 = 0x0_A000;
    /// The 53C94: register n at `n << 4`; pseudo-DMA at `+0x100`.
    pub const SCSI: u32 = 0x1_0000;
    /// The sound cell.
    pub const SOUND: u32 = 0x1_4000;
    /// SWIM3: register n at `n << 9`.
    pub const SWIM3: u32 = 0x1_6000;
    /// The video DAC (Ariel II): index, colour, configuration.
    pub const ARIEL_INDEX: u32 = 0x2_4000;
    pub const ARIEL_COLOR: u32 = 0x2_4001;
    pub const ARIEL_CONFIG: u32 = 0x2_4002;
    /// The pseudo VIA2: the slot interrupts' flags and enables (the flags
    /// active low) and its own flags and enables.
    pub const VIA2_SLOT_IFR: u32 = 0x2_6002;
    pub const VIA2_IFR: u32 = 0x2_6003;
    pub const VIA2_SLOT_IER: u32 = 0x2_6012;
    pub const VIA2_IER: u32 = 0x2_6013;
    /// Mirrors of VIA2_IFR and VIA2_IER where the RBV had them.
    pub const VIA2_IFR_RBV: u32 = 0x2_7A03;
    pub const VIA2_IER_RBV: u32 = 0x2_7C13;
    /// The on-board video's mode, depth and monitor sense.
    pub const VIDEO_MODE: u32 = 0x2_8000;
    pub const PIXEL_DEPTH: u32 = 0x2_8001;
    pub const MONITOR_ID: u32 = 0x2_8002;
    /// The CPU interrupt register: the sources (bits 0-5), 68k mode (6),
    /// the latched interrupt (7, cleared by writing it).
    pub const INT_CTRL: u32 = 0x2_A000;
    pub const DMA_IFR_0: u32 = 0x2_A008;
    pub const DMA_IFR_1: u32 = 0x2_A00A;
    /// Bit 0: the factory test ("EMMO") pin, active low.
    pub const DIAG: u32 = 0x2_C000;
    /// The DMA buffers' base (256 KB aligned), four bytes.
    pub const DMA_BASE: u32 = 0x3_1000;
}

/// Bits of AMIC's CPU interrupt register.
pub mod cpu_int {
    pub const VIA1: u8 = 0x01;
    pub const VIA2: u8 = 0x02;
    pub const SCC: u8 = 0x04;
    pub const ENET: u8 = 0x08;
    pub const DMA: u8 = 0x10;
    pub const NMI: u8 = 0x20;
    pub const MODE_68K: u8 = 0x40;
    pub const FLAG: u8 = 0x80;
}

/// Bits of the pseudo VIA2's flags.
pub mod via2_int {
    pub const SCSI_DRQ: u8 = 0x01;
    pub const SLOTS: u8 = 0x02;
    /// The 8100's second chip (internal bus): its DMA request.
    pub const SCSI2_DRQ: u8 = 0x04;
    pub const SCSI_IRQ: u8 = 0x08;
    pub const SOUND: u8 = 0x10;
    pub const SWIM3: u8 = 0x20;
    /// The 8100's second chip: its interrupt.
    pub const SCSI2_IRQ: u8 = 0x40;
    pub const ANY: u8 = 0x80;
}

/// The slot interrupts (VIA2's slot flags, active low).
pub mod slot_int {
    pub const VBL: u8 = 0x40;
}

/// VIA cycles in a second (the VIA's clock input, 7.8336 MHz, which the
/// VIA model divides by 10).
pub const VIA_HZ: u64 = 7_833_600;
/// AMIC's 60.15 Hz pulse on VIA1's CA1, in VIA cycles.
pub const PSEUDO_VBL_CYCLES: u32 = 130_235;
/// One 60 Hz frame of the emulation, in VIA cycles.
pub const FRAME_CYCLES: u32 = 130_560;

/// Instructions run between two looks at the devices.
const RUN_CHUNK: u64 = 256;

/// An access to an address nothing answers: (address, size, written?).
pub type Unmapped = (u32, u8, bool);

/// The board: memory, ROM and the devices, as the processor sees them.
/// Saved whole in a state, but for the ROM and the diagnostics.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PdmBus {
    pub model: Model,
    /// The board's 8 MB at 0 and socket 0's window as they are in the
    /// physical map (the 8 MB between them unused), then the other
    /// sockets' RAM one after another ([`PdmBus::ram_index`]). On the
    /// 6100 its one bank is at `0x08000000`, with 120 MB unused before it.
    #[serde(with = "sparse_ram")]
    pub ram: Vec<u8>,
    /// The SIMM sockets' sizes in bytes, socket 0 first.
    pub sockets: Vec<usize>,
    #[serde(skip)]
    pub rom: Vec<u8>,
    /// The HMC's control register and the next bit to shift.
    pub hmc: u64,
    hmc_bit: u32,
    pub via: Via6522,
    pub cuda: Cuda,
    pub scc: Scc,
    /// The 53C94 and AMIC's DMA channel for it.
    pub scsi: scsi::Scsi,
    /// The disks on the SCSI bus, and on the 8100's internal bus (in a
    /// state as they were when it was saved, like the RAM that knows what
    /// is on them).
    pub targets: Ncr5380,
    pub targets2: Ncr5380,
    /// RAM written by DMA since the processor last heard: (address,
    /// length), for its instruction cache.
    #[serde(skip)]
    pub dma_writes: Vec<(u32, u32)>,
    /// The first `scsi_log_max` accesses to the SCSI chip and its channel:
    /// (written?, offset from AMIC, value). Diagnostics; off by default.
    #[serde(skip)]
    pub scsi_log: Vec<(bool, u32, u8)>,
    #[serde(skip)]
    pub scsi_log_max: usize,
    /// AMIC's CPU interrupt register (mode and latch; the sources are
    /// `irq_lines`).
    pub int_ctrl: u8,
    /// The interrupt sources' levels, as the register's bits 0-5.
    pub irq_lines: u8,
    pub via2_ifr: u8,
    pub via2_ier: u8,
    /// Active low: a clear bit is a slot interrupt.
    pub via2_slot_ifr: u8,
    pub via2_slot_ier: u8,
    pub dma_base: u32,
    /// AMIC's DMA interrupt flags (`DMA_IFR_0`, `DMA_IFR_1`).
    pub dma_ifr0: u8,
    pub dma_ifr1: u8,
    /// The AWACS codec and AMIC's sound output.
    pub sound: sound::Sound,
    /// The on-board video: its registers, Ariel's colours, the monitor.
    pub video: video::Video,
    /// AMIC's registers nothing models yet, latched by offset.
    latch: BTreeMap<u32, u8>,
    /// Count of accesses to each unmodelled address.
    #[serde(skip)]
    pub unmapped: BTreeMap<Unmapped, u64>,
    /// The first accesses to unmodelled addresses, in order, with the
    /// value written (or 0).
    #[serde(skip)]
    pub unmapped_log: VecDeque<(Unmapped, u32)>,
    /// The processor reads RAM past its cache now: address 0 is in one of
    /// its memory-forced I/O segments, as in the ROM's start-up before the
    /// nanokernel ([`Pdm::run`] keeps this).
    #[serde(skip)]
    uncached: bool,
    /// Bus clocks the processor waited for RAM since the last
    /// [`PdmBus::advance`].
    #[serde(skip)]
    waited: u64,
    via_accum: u64,
    vbl_accum: u32,
    frame_accum: u32,
    pub frames: u64,
}

impl PdmBus {
    /// The board of `model` with `simm_mb` of SIMMs in its sockets (on
    /// top of the board's 8 MB; [`socket_sizes`]).
    pub fn new(model: Model, simm_mb: usize) -> PdmBus {
        let sockets = socket_sizes(model, simm_mb);
        let base = model.sockets().base as usize;
        let len = match sockets.split_first() {
            Some((first, rest)) => base + first + rest.iter().sum::<usize>(),
            None => BOARD_RAM,
        };
        PdmBus {
            model,
            ram: vec![0; len],
            sockets,
            rom: vec![0xFF; ROM_SIZE],
            hmc: 0,
            hmc_bit: 0,
            via: Via6522::new(),
            cuda: Cuda::new(),
            scc: Scc::new(),
            scsi: scsi::Scsi::default(),
            targets: Ncr5380::default(),
            targets2: Ncr5380::default(),
            dma_writes: Vec::new(),
            scsi_log: Vec::new(),
            scsi_log_max: 0,
            int_ctrl: 0,
            irq_lines: 0,
            via2_ifr: 0,
            via2_ier: 0,
            via2_slot_ifr: 0x7F,
            via2_slot_ier: 0,
            dma_base: 0,
            dma_ifr0: 0,
            dma_ifr1: 0,
            sound: sound::Sound::new(),
            video: video::Video::default(),
            latch: BTreeMap::new(),
            unmapped: BTreeMap::new(),
            unmapped_log: VecDeque::new(),
            uncached: false,
            waited: 0,
            via_accum: 0,
            vbl_accum: 0,
            frame_accum: 0,
            frames: 0,
        }
    }

    /// Where the frame buffer starts in RAM (the HMC's VBASE bit).
    pub fn frame_base(&self) -> usize {
        if self.hmc >> video::HMC_VBASE & 1 != 0 {
            0
        } else {
            0x10_0000
        }
    }

    /// The screen as 0x00RRGGBB pixels into `out`: its size, or `None`
    /// while the display is off.
    pub fn render(&self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        self.video.render(&self.ram, self.frame_base(), out)
    }

    /// The SIMMs' size in all.
    pub fn simm_bytes(&self) -> usize {
        self.sockets.iter().sum()
    }

    /// How much of `ram` is the physical map as it is: the board's RAM,
    /// and socket 0's window when it has RAM (what [`ppc_core::Bus::ram`]
    /// gives the processor).
    pub fn identity_len(&self) -> usize {
        match self.sockets.first() {
            Some(first) => self.model.sockets().base as usize + first,
            None => BOARD_RAM,
        }
    }

    /// Where physical address `pa` is in `ram`, if RAM.
    pub fn ram_index(&self, pa: u32) -> Option<usize> {
        self.model.sockets().ram_index(&self.sockets, pa)
    }

    fn rom_index(pa: u32) -> Option<usize> {
        if pa >= ROM_MIRROR {
            return Some((pa - ROM_MIRROR) as usize);
        }
        let off = pa.wrapping_sub(ROM_BASE) as usize;
        (off < ROM_SIZE).then_some(off)
    }

    /// A byte of RAM or ROM at physical address `pa`, read without side
    /// effects; `None` elsewhere.
    pub fn peek8(&self, pa: u32) -> Option<u8> {
        if let Some(i) = self.ram_index(pa) {
            return Some(self.ram[i]);
        }
        Self::rom_index(pa).and_then(|i| self.rom.get(i).copied())
    }

    fn note_unmapped(&mut self, pa: u32, size: u8, write: bool, v: u32) {
        let key = (pa, size, write);
        *self.unmapped.entry(key).or_insert(0) += 1;
        if self.unmapped_log.len() < 4096 {
            self.unmapped_log.push_back((key, v));
        }
    }

    // ---- interrupts ----

    /// A CPU interrupt source changed (bits of `cpu_int`): in 68k mode
    /// AMIC latches the interrupt on every change, so the nanokernel
    /// works out the 68k level again.
    pub(crate) fn set_cpu_int(&mut self, bit: u8, level: bool) {
        let was = self.irq_lines & bit != 0;
        if was == level {
            return;
        }
        if level {
            self.irq_lines |= bit;
        } else {
            self.irq_lines &= !bit;
        }
        if self.int_ctrl & cpu_int::MODE_68K != 0 {
            self.int_ctrl |= cpu_int::FLAG;
        }
    }

    /// The processor's interrupt line: AMIC's latch.
    pub fn irq_pending(&self) -> bool {
        self.int_ctrl & cpu_int::FLAG != 0
    }

    fn update_via2(&mut self) {
        let slots = !self.via2_slot_ifr & self.via2_slot_ier & 0x7F != 0;
        if slots {
            self.via2_ifr |= via2_int::SLOTS;
        } else {
            self.via2_ifr &= !via2_int::SLOTS;
        }
        let any = self.via2_ifr & self.via2_ier & 0x7F != 0;
        self.via2_ifr = (self.via2_ifr & 0x7F) | if any { via2_int::ANY } else { 0 };
        self.set_cpu_int(cpu_int::VIA2, any);
    }

    fn sample_via(&mut self) {
        let line = self.via.irq();
        self.set_cpu_int(cpu_int::VIA1, line);
    }

    fn sync_cuda(&mut self) {
        if std::mem::take(&mut self.via.sr_written) {
            self.cuda.sr_written(self.via.sr);
        }
        self.cuda.pb_changed(&mut self.via);
    }

    // ---- AMIC ----

    fn amic_read(&mut self, off: u32) -> u8 {
        if let Some(v) = self.scsi_read8(off) {
            return v;
        }
        if let Some(v) = self.sound_read8(off) {
            return v;
        }
        match off >> 12 {
            0 | 1 => {
                let v = self.via.read(((off >> 9) & 15) as u8);
                self.sample_via();
                return v;
            }
            4 => {
                let r = (off >> 1) & 3;
                let ch = (r & 1) as usize;
                return if r & 2 != 0 {
                    self.scc.read_data(ch)
                } else {
                    self.scc.read_ctrl(ch)
                };
            }
            _ => {}
        }
        match off {
            amic::VIA2_SLOT_IFR => self.via2_slot_ifr,
            amic::VIA2_IFR | amic::VIA2_IFR_RBV => self.via2_ifr,
            amic::VIA2_SLOT_IER => self.via2_slot_ier,
            amic::VIA2_IER | amic::VIA2_IER_RBV => self.via2_ier,
            amic::VIDEO_MODE => self.video.mode,
            amic::PIXEL_DEPTH => self.video.depth,
            amic::MONITOR_ID => self.video.sense,
            amic::ARIEL_INDEX => self.video.clut_index,
            amic::ARIEL_COLOR => self.video.read_color(),
            amic::ARIEL_CONFIG => self.video.ariel_config,
            amic::INT_CTRL => (self.int_ctrl & 0xC0) | (self.irq_lines & 0x3F),
            amic::DMA_IFR_0 => self.dma_ifr0,
            amic::DMA_IFR_1 => self.dma_ifr1,
            // The test pin not grounded (bit 0 high).
            amic::DIAG => 0xFF,
            amic::DMA_BASE..=0x3_1003 => (self.dma_base >> (8 * (3 - (off & 3)))) as u8,
            _ => {
                let v = self.latch.get(&off).copied();
                if v.is_none() {
                    self.note_unmapped(AMIC_BASE + off, 1, false, 0);
                }
                v.unwrap_or(0)
            }
        }
    }

    fn amic_write(&mut self, off: u32, v: u8) {
        if self.scsi_write8(off, v) || self.sound_write8(off, v) {
            return;
        }
        match off >> 12 {
            0 | 1 => {
                self.via.write(((off >> 9) & 15) as u8, v);
                self.sync_cuda();
                self.sample_via();
                return;
            }
            4 => {
                let r = (off >> 1) & 3;
                let ch = (r & 1) as usize;
                if r & 2 != 0 {
                    self.scc.write_data(ch, v);
                } else {
                    self.scc.write_ctrl(ch, v);
                }
                return;
            }
            _ => {}
        }
        match off {
            amic::VIA2_SLOT_IFR => {
                // Writing the VBL bit acknowledges it (the flag goes high).
                if v & slot_int::VBL != 0 {
                    self.via2_slot_ifr |= slot_int::VBL;
                    self.update_via2();
                }
            }
            amic::VIA2_IFR | amic::VIA2_IFR_RBV => {
                if v & 0x80 != 0 {
                    self.via2_ifr &= !(v & 0x7F);
                    self.update_via2();
                }
            }
            amic::VIA2_SLOT_IER => {
                if v & 0x80 != 0 {
                    self.via2_slot_ier |= v & 0x7F;
                } else {
                    self.via2_slot_ier &= !v;
                }
                self.update_via2();
            }
            amic::VIA2_IER | amic::VIA2_IER_RBV => {
                if v & 0x80 != 0 {
                    self.via2_ier |= v & 0x7F;
                } else {
                    self.via2_ier &= !v;
                }
                self.update_via2();
            }
            amic::VIDEO_MODE => self.video.mode = v,
            amic::PIXEL_DEPTH => self.video.depth = v & 7,
            amic::MONITOR_ID => self.video.write_sense(v),
            amic::ARIEL_INDEX => self.video.write_index(v),
            amic::ARIEL_COLOR => self.video.write_color(v),
            amic::ARIEL_CONFIG => self.video.ariel_config = v,
            amic::INT_CTRL => {
                if v & cpu_int::FLAG != 0 {
                    self.int_ctrl &= !cpu_int::FLAG;
                }
                self.int_ctrl = (self.int_ctrl & !cpu_int::MODE_68K) | (v & cpu_int::MODE_68K);
            }
            amic::DMA_BASE..=0x3_1003 => {
                let sh = 8 * (3 - (off & 3));
                self.dma_base = (self.dma_base & !(0xFF << sh)) | u32::from(v) << sh;
                self.dma_base &= 0xFFFC_0000;
            }
            _ => {
                self.latch.insert(off, v);
                self.note_unmapped(AMIC_BASE + off, 1, true, u32::from(v));
            }
        }
    }

    // ---- the HMC ----

    fn hmc_read(&mut self, off: u32) -> u8 {
        if off != 0 {
            return 0;
        }
        let bit = (self.hmc >> self.hmc_bit) & 1;
        self.hmc_bit = (self.hmc_bit + 1) % HMC_BITS;
        bit as u8
    }

    fn hmc_write(&mut self, off: u32, v: u8) {
        match off {
            0 => {
                let bit = 1u64 << self.hmc_bit;
                if v & 1 != 0 {
                    self.hmc |= bit;
                } else {
                    self.hmc &= !bit;
                }
                self.hmc_bit = (self.hmc_bit + 1) % HMC_BITS;
            }
            8 => self.hmc_bit = 0,
            _ => {}
        }
    }

    // ---- time ----

    /// True while reads of RAM keep the processor waiting: they go past the
    /// cache and the HMC has its slower timing.
    fn slow_reads(&self) -> bool {
        self.uncached && self.hmc >> HMC_FAST_READ & 1 == 0
    }

    /// Bring the devices up to date after `instructions` instructions (and
    /// what the processor waited for RAM meanwhile).
    pub fn advance(&mut self, instructions: u32) {
        let waited = std::mem::take(&mut self.waited) * BUS_RATIO * CYCLE;
        self.via_accum += (u64::from(instructions) * INSTRUCTION + waited) * VIA_HZ;
        let per = u64::from(self.model.mhz()) * 1_000_000 * CYCLE;
        let cycles = (self.via_accum / per) as u32;
        self.via_accum %= per;
        if cycles == 0 {
            return;
        }
        self.scc.advance(cycles);
        self.via.advance(cycles);
        self.cuda.advance(cycles, &mut self.via);
        self.cuda.tick_clock(cycles);
        self.advance_sound(cycles);
        self.vbl_accum += cycles;
        while self.vbl_accum >= PSEUDO_VBL_CYCLES {
            self.vbl_accum -= PSEUDO_VBL_CYCLES;
            self.via.raise(IRQ_CA1);
        }
        self.sample_via();
        let scc = self.scc.irq();
        self.set_cpu_int(cpu_int::SCC, scc);
        self.frame_accum += cycles;
        while self.frame_accum >= FRAME_CYCLES {
            self.frame_accum -= FRAME_CYCLES;
            self.frames += 1;
            // The display's vertical blank: a slot interrupt (active low).
            if self.video.size().is_some() {
                self.via2_slot_ifr &= !slot_int::VBL;
                self.update_via2();
            }
        }
    }

    fn device_read8(&mut self, pa: u32) -> u8 {
        let amic = pa.wrapping_sub(AMIC_BASE);
        if amic < AMIC_SIZE {
            return self.amic_read(amic);
        }
        let hmc = pa.wrapping_sub(HMC_BASE);
        if hmc < HMC_SIZE {
            return self.hmc_read(hmc);
        }
        let id = pa.wrapping_sub(MACHINE_ID);
        if id < 4 {
            return [0xA5, 0x5A, 0x30, self.model.id_byte()][id as usize];
        }
        self.note_unmapped(pa, 1, false, 0);
        0xFF
    }

    fn device_write8(&mut self, pa: u32, v: u8) {
        let amic = pa.wrapping_sub(AMIC_BASE);
        if amic < AMIC_SIZE {
            self.amic_write(amic, v);
            return;
        }
        let hmc = pa.wrapping_sub(HMC_BASE);
        if hmc < HMC_SIZE {
            self.hmc_write(hmc, v);
            return;
        }
        self.note_unmapped(pa, 1, true, u32::from(v));
    }
}

impl Bus for PdmBus {
    fn external_interrupt(&mut self) -> bool {
        self.irq_pending()
    }

    /// The board's RAM and socket 0's window, which are at their own
    /// addresses in `ram` (the 8 MB between them read as RAM here, where
    /// the bus's methods answer nothing; nothing was seen to use them);
    /// the other sockets go through the methods.
    fn ram(&mut self) -> Option<&mut [u8]> {
        // (Slow reads are counted, by the methods.)
        if self.slow_reads() {
            return None;
        }
        let n = self.identity_len();
        Some(&mut self.ram[..n])
    }

    /// The ROM where the nanokernel maps it.
    fn rom(&self) -> Option<(u32, &[u8])> {
        Some((ROM_BASE, &self.rom))
    }

    fn is_device(&self, pa: u32) -> bool {
        self.ram_index(pa).is_none()
    }

    fn read8(&mut self, pa: u32) -> u8 {
        if let Some(i) = self.ram_index(pa) {
            self.waited += u64::from(self.slow_reads());
            return self.ram[i];
        }
        if let Some(i) = Self::rom_index(pa) {
            return self.rom[i];
        }
        self.device_read8(pa)
    }

    fn write8(&mut self, pa: u32, v: u8) {
        if let Some(i) = self.ram_index(pa) {
            self.ram[i] = v;
            return;
        }
        if Self::rom_index(pa).is_some() {
            return;
        }
        self.device_write8(pa, v);
    }

    fn read32(&mut self, pa: u32) -> u32 {
        if let Some(i) = self.ram_index(pa) {
            if let Some(b) = self.ram.get(i..i + 4) {
                self.waited += u64::from(self.slow_reads());
                return u32::from_be_bytes(b.try_into().unwrap());
            }
        }
        if let Some(i) = Self::rom_index(pa) {
            if let Some(b) = self.rom.get(i..i + 4) {
                return u32::from_be_bytes(b.try_into().unwrap());
            }
        }
        u32::from(self.read16(pa)) << 16 | u32::from(self.read16(pa.wrapping_add(2)))
    }

    fn write32(&mut self, pa: u32, v: u32) {
        if let Some(i) = self.ram_index(pa) {
            if let Some(b) = self.ram.get_mut(i..i + 4) {
                b.copy_from_slice(&v.to_be_bytes());
                return;
            }
        }
        self.write16(pa, (v >> 16) as u16);
        self.write16(pa.wrapping_add(2), v as u16);
    }
}

/// The state's magic: the machine and its format.
const STATE_MAGIC: &[u8; 8] = b"PDM601D\0";

/// Tell the processor where code is: RAM, and the ROM at both its
/// addresses. It starts at the upper one; the nanokernel maps the lower,
/// where the Mac OS runs (its 68k emulator nearly all the time).
fn declare_code(cpu: &mut Cpu, bus: &PdmBus) {
    cpu.set_code_memory(bus.identity_len() as u32, ROM_BASE, ROM_SIZE as u32);
    cpu.set_code_mirror(ROM_MIRROR);
}

/// A PDM Power Macintosh: the 601 and the board.
pub struct Pdm {
    pub cpu: Cpu,
    pub bus: PdmBus,
    /// Restarts since the machine was made (Cuda's reset line).
    pub resets: u32,
}

impl Pdm {
    /// `model` with `simm_mb` of SIMMs on top of the board's 8 MB.
    pub fn new(model: Model, simm_mb: usize) -> Pdm {
        let mut cpu = Cpu::with_model(CpuModel::Ppc601);
        (cpu.tb_step, cpu.tb_div) = model.time_base();
        let bus = PdmBus::new(model, simm_mb);
        declare_code(&mut cpu, &bus);
        Pdm {
            cpu,
            bus,
            resets: 0,
        }
    }

    /// A byte of logical memory as data accesses with translation on see
    /// it (the 68k's low memory is not at physical 0 under the
    /// nanokernel), without side effects; `None` where nothing translates.
    pub fn peek_logical(&self, ea: u32) -> Option<u8> {
        self.bus.peek8(self.physical(ea)?)
    }

    /// The physical address of logical address `ea` as data accesses with
    /// translation on see it (the BATs, then the page table), whatever
    /// the processor is doing; `None` where nothing translates.
    pub fn physical(&self, ea: u32) -> Option<u32> {
        let bus = &self.bus;
        let read32 =
            |pa: u32| u32::from_be_bytes([0, 1, 2, 3].map(|k| bus.peek8(pa + k).unwrap_or(0)));
        self.cpu
            .translate_peek_mapped(ea, ppc_core::Access::Read, read32)
    }

    /// True once the Finder is the current application (CurApName,
    /// `$910`, in the 68k's low memory).
    pub fn finder_running(&self) -> bool {
        let name: Option<Vec<u8>> = (0x910..0x917).map(|a| self.peek_logical(a)).collect();
        name.as_deref() == Some(b"\x06Finder")
    }

    /// The screen as `00RRGGBB` pixels into `out`: its width and height, or
    /// `None` while the display is off.
    pub fn render_xrgb(&self, out: &mut Vec<u32>) -> Option<(usize, usize)> {
        self.bus.render(out).map(|(w, h)| (w as usize, h as usize))
    }

    /// Move the sound played since the last call to `out`: 44,100 Hz,
    /// 16-bit, interleaved left and right
    /// ([`mac_devices::screamer::HOST_RATE`]), whatever rate AMIC plays
    /// at. While nothing plays the stream goes on as silence, so it keeps
    /// pace with the machine.
    pub fn drain_audio(&mut self, out: &mut Vec<i16>) {
        self.bus.sound.awacs.drain(out);
    }

    /// Run to the display's next vertical blank: a sixtieth of a second of
    /// machine time, but for the first call.
    ///
    /// The picture read after it is the one the display has just finished
    /// showing, before the processor takes the blank's interrupt, from
    /// which the Mac OS erases and redraws a moving pointer. (A count of
    /// instructions let the end of the step drift against the blank; for
    /// minutes at a time it fell in that redraw and every frame had half a
    /// pointer: docs/power-mac-pdm.md.)
    pub fn step_frame(&mut self) {
        let frame = self.bus.frames;
        while self.bus.frames == frame {
            self.run(RUN_CHUNK);
        }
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
    /// (`$830`, vertical then horizontal), as (x, y), read through the
    /// page table like the rest of the 68k's low memory.
    pub fn pointer(&self) -> (i32, i32) {
        let word = |a: u32| {
            let b = |k| self.peek_logical(a + k).unwrap_or(0);
            i32::from(i16::from_be_bytes([b(0), b(1)]))
        };
        (word(0x832), word(0x830))
    }

    /// Move the pointer to (`x`, `y`) in steps, two frames each, within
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

    /// Put a disk image on the SCSI bus at `id`.
    pub fn attach_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.targets.attach_disk(id, image);
    }

    /// Put a disk image on the 8100's internal SCSI bus at `id`.
    pub fn attach_internal_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.targets2.attach_disk(id, image);
    }

    /// A hardware reset (Cuda's reset line): the processor and the devices
    /// start over. RAM, the ROM, the PRAM, the clock and the disks stay.
    pub fn reset(&mut self) {
        let old = &mut self.bus;
        let mut bus = PdmBus::new(old.model, 0);
        bus.ram = std::mem::take(&mut old.ram);
        bus.sockets = std::mem::take(&mut old.sockets);
        bus.rom = std::mem::take(&mut old.rom);
        bus.targets = std::mem::take(&mut old.targets);
        bus.targets2 = std::mem::take(&mut old.targets2);
        bus.cuda = std::mem::replace(&mut old.cuda, Cuda::new());
        bus.cuda.host_reset(&mut bus.via);
        bus.video.monitor = old.video.monitor;
        bus.frames = old.frames;
        let mut cpu = Cpu::with_model(CpuModel::Ppc601);
        (cpu.tb_step, cpu.tb_div) = (self.cpu.tb_step, self.cpu.tb_div);
        cpu.use_jit = self.cpu.use_jit;
        declare_code(&mut cpu, &bus);
        self.cpu = cpu;
        self.bus = bus;
        self.resets += 1;
    }

    /// Install the 4 MB ROM; false for another size.
    pub fn load_rom(&mut self, image: &[u8]) -> bool {
        if image.len() != ROM_SIZE {
            return false;
        }
        self.bus.rom = image.to_vec();
        self.cpu.flush_icache();
        true
    }

    /// The whole machine as bytes, tied to the ROM by its CRC32.
    pub fn save_state(&self) -> Vec<u8> {
        let mut out = STATE_MAGIC.to_vec();
        out.extend_from_slice(&mac_core::rom_db::crc32(&self.bus.rom).to_le_bytes());
        out.extend(postcard::to_stdvec(&(&self.cpu, &self.bus)).expect("state serializes"));
        out
    }

    /// Restore a state [`Pdm::save_state`] made on the same model with the
    /// same ROM; nothing changes when it is refused.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let body = mac_core::state::strip_magic(data, STATE_MAGIC)?;
        let (sum, body) = body.split_at_checked(4).ok_or("the state is cut short")?;
        if sum != mac_core::rom_db::crc32(&self.bus.rom).to_le_bytes() {
            return Err("the state was saved with a different ROM".into());
        }
        let (mut cpu, mut bus): (Cpu, PdmBus) =
            postcard::from_bytes(body).map_err(|e| format!("the state does not load: {e}"))?;
        // (One ROM serves all three models.)
        if bus.model != self.bus.model {
            return Err(mac_core::state::wrong_machine(
                bus.model.name(),
                self.bus.model.name(),
            ));
        }
        cpu.flush_tlb();
        cpu.use_jit = self.cpu.use_jit;
        // (The step is not saved, and states from before 2026-12-26 have a
        // whole number of instructions a tick.)
        (cpu.tb_step, cpu.tb_div) = bus.model.time_base();
        bus.rom = std::mem::take(&mut self.bus.rom);
        self.cpu = cpu;
        self.bus = bus;
        declare_code(&mut self.cpu, &self.bus);
        Ok(())
    }

    /// Run `n` instructions, the devices kept up every [`RUN_CHUNK`].
    pub fn run(&mut self, n: u64) {
        let mut left = n;
        while left > 0 {
            let chunk = left.min(RUN_CHUNK);
            self.bus.uncached = self.cpu.memory_forced(0);
            self.cpu.run(&mut self.bus, chunk);
            let cycles = self.bus.waited * BUS_RATIO;
            if cycles != 0 {
                self.cpu.stall(cycles * CYCLE * u64::from(CLOCK_UNIT));
            }
            self.bus.advance(chunk as u32);
            for (at, len) in std::mem::take(&mut self.bus.dma_writes) {
                self.cpu.invalidate_code(at, len);
            }
            self.cpu.ext_irq = self.bus.irq_pending();
            if std::mem::take(&mut self.bus.cuda.reset_requested) {
                self.reset();
            }
            left -= chunk;
        }
    }
}

#[cfg(test)]
mod tests;
