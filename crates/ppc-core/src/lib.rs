//! A PowerPC 750 (G3) core: 32-bit big-endian integer unit, double-precision
//! FPU, system registers, exceptions and the BAT / hashed-page-table MMU.
//!
//! The core is machine-agnostic: it talks to physical memory and devices
//! through [`Bus`]. It is interpreted, one instruction per [`Cpu::step`], with
//! no pipeline or cache model; the time base and decrementer advance every
//! `tb_div / tb_step` instructions. Not modelled: little-endian mode (MSR[LE]),
//! the direct-store segments (they fault), the real TLB's size and
//! replacement (a software translation cache stands in; like a real TLB it
//! needs `tlbie` after a page table entry is changed), performance monitor and thermal registers (plain
//! storage), and the exact FPSCR exception-bit semantics.

mod altivec;
mod decode;
mod epochs;
mod exec;
mod fpu;
#[cfg(all(feature = "jit", target_arch = "x86_64"))]
mod jit;
mod mmu;
mod power;

pub use altivec::{vscr, CpuModel};
pub use mmu::Access;
pub use power::MQ;

/// Physical bus: byte-addressed, big-endian. Accesses never fail; a machine
/// answers unmapped addresses with whatever it likes.
pub trait Bus {
    fn read8(&mut self, pa: u32) -> u8;
    fn write8(&mut self, pa: u32, v: u8);
    fn read16(&mut self, pa: u32) -> u16 {
        u16::from(self.read8(pa)) << 8 | u16::from(self.read8(pa.wrapping_add(1)))
    }
    fn read32(&mut self, pa: u32) -> u32 {
        u32::from(self.read16(pa)) << 16 | u32::from(self.read16(pa.wrapping_add(2)))
    }
    /// The instruction word at `pa`. A machine can answer this faster than
    /// a data read (memory first, no device side effects to consider).
    fn fetch32(&mut self, pa: u32) -> u32 {
        self.read32(pa)
    }
    /// True when `pa` belongs to a device rather than memory. `dcbz` there
    /// only claims a cache line: its zeros reach the device solely if the
    /// line is flushed before being written over, and drivers that use
    /// the trick (cacheable frame-buffer and FIFO apertures: `dcbz`, fill
    /// the line with stores, `dcbst`) always write it over first. With no
    /// data cache modelled, the zeros are therefore not sent at all.
    fn is_device(&self, _pa: u32) -> bool {
        false
    }
    fn write16(&mut self, pa: u32, v: u16) {
        self.write8(pa, (v >> 8) as u8);
        self.write8(pa.wrapping_add(1), v as u8);
    }
    fn write32(&mut self, pa: u32, v: u32) {
        self.write16(pa, (v >> 16) as u16);
        self.write16(pa.wrapping_add(2), v as u16);
    }
    /// The machine's RAM, physical `0..len`, when reads and writes there
    /// are plain memory accesses with no side effects (what `read8` ..
    /// `write32` do for those addresses). The JIT reads and writes it
    /// directly; without it (the default) every access goes through the
    /// methods above.
    fn ram(&mut self) -> Option<&mut [u8]> {
        None
    }
    /// Read-only memory whose reads are plain memory accesses too: its
    /// physical address, and the bytes `read8` .. `read32` answer there.
    /// The JIT reads integers from it directly (the 68k emulator in a
    /// Power Mac's ROM reads the ROM's 68k code as data, some 100,000
    /// halfwords a frame); without it (the default) those loads go through
    /// the methods. Memory that answers at several addresses names the one
    /// used most.
    fn rom(&self) -> Option<(u32, &[u8])> {
        None
    }
    /// Asked when the processor is about to take the external interrupt
    /// [`Cpu::ext_irq`] told it of: whether the interrupt controller still
    /// asserts the line. A machine sets `ext_irq` between runs, and the
    /// code run since may have acknowledged or masked the interrupt; a
    /// machine whose controller can say so answers here, and the
    /// interrupt is then not taken (and `ext_irq` cleared) when the line
    /// has gone. The default trusts `ext_irq`.
    fn external_interrupt(&mut self) -> bool {
        true
    }
    /// An instruction of primary opcode 6, which the 750 and the 7400 do
    /// not have: a machine may give one a meaning (a guest driver's call
    /// into a device's model, as the Anubus Virtual Display's Mac OS
    /// driver makes). `true`: done, and execution goes on with the next
    /// instruction; `false` (the default): an illegal instruction, as on
    /// the processor. The machine may read and change the registers; what
    /// it writes to RAM that may hold cached instructions it reports the
    /// way its devices do ([`Cpu::invalidate_code`], between runs).
    fn emulator_call(&mut self, _cpu: &mut Cpu, _instr: u32) -> bool
    where
        Self: Sized,
    {
        false
    }
}

/// Processor version register of the 750 (see [`CpuModel::pvr`]).
pub const PVR: u32 = 0x0008_0202;

/// Machine state register bits.
pub mod msr {
    /// The vector unit is on (7400 only).
    pub const VEC: u32 = 0x0200_0000;
    pub const POW: u32 = 0x0004_0000;
    pub const ILE: u32 = 0x0001_0000;
    pub const EE: u32 = 0x0000_8000;
    pub const PR: u32 = 0x0000_4000;
    pub const FP: u32 = 0x0000_2000;
    pub const ME: u32 = 0x0000_1000;
    pub const FE0: u32 = 0x0000_0800;
    pub const SE: u32 = 0x0000_0400;
    pub const BE: u32 = 0x0000_0200;
    pub const FE1: u32 = 0x0000_0100;
    pub const IP: u32 = 0x0000_0040;
    pub const IR: u32 = 0x0000_0020;
    pub const DR: u32 = 0x0000_0010;
    pub const RI: u32 = 0x0000_0002;
    pub const LE: u32 = 0x0000_0001;
    /// The bits software can set (mtmsr, rfi) on the 750; the 7400 adds
    /// [`VEC`].
    pub const WRITABLE: u32 = 0x0005_FF73;
}

/// Exception vector offsets.
pub mod vector {
    pub const RESET: u32 = 0x0100;
    pub const MACHINE_CHECK: u32 = 0x0200;
    pub const DSI: u32 = 0x0300;
    pub const ISI: u32 = 0x0400;
    pub const EXTERNAL: u32 = 0x0500;
    pub const ALIGNMENT: u32 = 0x0600;
    pub const PROGRAM: u32 = 0x0700;
    pub const FP_UNAVAILABLE: u32 = 0x0800;
    pub const DECREMENTER: u32 = 0x0900;
    pub const SYSCALL: u32 = 0x0C00;
    pub const TRACE: u32 = 0x0D00;
    /// AltiVec unavailable (7400): a vector instruction with MSR[VEC] clear.
    pub const ALTIVEC_UNAVAILABLE: u32 = 0x0F20;
}

/// SRR1 flags of a program exception.
pub mod program {
    pub const FP_ENABLED: u32 = 0x0010_0000;
    pub const ILLEGAL: u32 = 0x0008_0000;
    pub const PRIVILEGED: u32 = 0x0004_0000;
    pub const TRAP: u32 = 0x0002_0000;
}

/// SPR numbers used by the core.
pub mod spr {
    pub const XER: u32 = 1;
    pub const LR: u32 = 8;
    pub const CTR: u32 = 9;
    pub const DSISR: u32 = 18;
    pub const DAR: u32 = 19;
    pub const DEC: u32 = 22;
    pub const SDR1: u32 = 25;
    pub const SRR0: u32 = 26;
    pub const SRR1: u32 = 27;
    pub const TBL_R: u32 = 268;
    pub const TBU_R: u32 = 269;
    pub const SPRG0: u32 = 272;
    pub const PVR: u32 = 287;
    /// The vector registers in use (7400; user mode).
    pub const VRSAVE: u32 = 256;
    pub const IBAT0U: u32 = 528;
    pub const DBAT0U: u32 = 536;
    pub const TBL_W: u32 = 284;
    pub const TBU_W: u32 = 285;
    pub const HID0: u32 = 1008;
    pub const HID1: u32 = 1009;
    pub const L2CR: u32 = 1017;
    /// The 7400's memory subsystem control register.
    pub const MSSCR0: u32 = 1014;
    /// The thermal assist unit: two threshold registers and the control.
    pub const THRM1: u32 = 1020;
    pub const THRM2: u32 = 1021;
    pub const THRM3: u32 = 1022;
    /// The 601's multiply-quotient register (POWER instructions).
    pub const MQ: u32 = 0;
    /// The 601's real-time clock: seconds (RTCU) and nanoseconds (RTCL),
    /// read at 4 and 5 (user mode too), written at 20 and 21.
    pub const RTCU_R: u32 = 4;
    pub const RTCL_R: u32 = 5;
    /// The 601's user-mode read of the decrementer.
    pub const DEC_R: u32 = 6;
    pub const RTCU_W: u32 = 20;
    pub const RTCL_W: u32 = 21;
}

/// The 601's real-time clock input: 7.8125 MHz, so RTCL counts in steps
/// of 128 ns. Its time-base ticks (`Cpu::tb`) are this clock's, and its
/// decrementer counts them in the same unit as RTCL: nanoseconds, 128 a
/// tick ([`DEC_STEP_601`]).
pub const RTC_601_HZ: u64 = 7_812_500;
/// What a tick takes from the 601's decrementer: like RTCL it counts
/// nanoseconds, and its low seven bits are not there. The Power Macintosh
/// 6100's ROM times a loop with it to find the processor's clock, with a
/// constant that is a thousand million (docs/power-mac-pdm.md).
pub const DEC_STEP_601: u32 = 128;

/// A 601 BAT pair (`[upper, lower]`, the 601's layout: upper BEPI, WIM,
/// Ks, Ku and PP; lower BRPN, V and the block size mask) in the 604's
/// layout, for what keeps track of which segments a BAT covers (the
/// translation cache and the JIT's code epochs): the effective block, the
/// size, both valid bits while V is set, and the rest of the upper word in
/// the lower one so that any change shows.
pub(crate) fn bat_601_as_604([u, l]: [u32; 2]) -> [u32; 2] {
    let valid = if l & 0x40 != 0 { 3 } else { 0 };
    [
        (u & 0xFFFE_0000) | (l & 0x3F) << 2 | valid,
        (l & 0xFFFE_0000) | (u & 0x7F),
    ]
}

/// The junction temperature the 7400's thermal assist unit reports, in
/// degrees Celsius.
pub const JUNCTION_TEMP_C: u32 = 40;

/// What stopped an instruction (turned into an exception by `step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exc {
    /// Data storage: DAR and DSISR.
    Dsi {
        dar: u32,
        dsisr: u32,
    },
    /// Instruction storage: SRR1 flags.
    Isi {
        srr1: u32,
    },
    Alignment {
        dar: u32,
        dsisr: u32,
    },
    Program(u32),
    FpUnavailable,
    /// A vector instruction with MSR[VEC] clear (7400).
    VecUnavailable,
    Syscall,
}

/// The `lwarx` reservation: its address while `valid` is non-zero. Laid
/// out for compiled code (`repr(C)`: `valid` at 0, `addr` at 4), and saved
/// as an `Option<u32>`, as it always was.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Reservation {
    pub(crate) valid: u32,
    pub(crate) addr: u32,
}

/// Equal when both hold no reservation or the same one (the address left
/// behind by a cleared one does not count).
impl PartialEq for Reservation {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl Eq for Reservation {}

impl Reservation {
    pub(crate) fn get(self) -> Option<u32> {
        (self.valid != 0).then_some(self.addr)
    }

    pub(crate) fn set(&mut self, addr: u32) {
        *self = Reservation { valid: 1, addr };
    }

    /// The reservation, cleared.
    pub(crate) fn take(&mut self) -> Option<u32> {
        let r = self.get();
        *self = Reservation::default();
        r
    }
}

impl serde::Serialize for Reservation {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.get().serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for Reservation {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let r: Option<u32> = serde::Deserialize::deserialize(d)?;
        let mut v = Reservation::default();
        if let Some(a) = r {
            v.set(a);
        }
        Ok(v)
    }
}

/// The processor.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Cpu {
    /// Which processor this is (PVR, vector unit).
    pub model: CpuModel,
    pub gpr: [u32; 32],
    /// The vector registers (7400), element 0 in the most significant
    /// bytes.
    pub vr: [u128; 32],
    /// Vector status and control (NJ, SAT).
    pub vscr: u32,
    pub vrsave: u32,
    /// Floating-point registers as raw IEEE double bits.
    pub fpr: [u64; 32],
    pub cr: u32,
    pub lr: u32,
    pub ctr: u32,
    pub xer: u32,
    pub msr: u32,
    pub pc: u32,
    pub fpscr: u32,
    pub sr: [u32; 16],
    /// IBAT0-3 and DBAT0-3: `[upper, lower]`.
    pub ibat: [[u32; 2]; 4],
    pub dbat: [[u32; 2]; 4],
    pub sdr1: u32,
    pub srr0: u32,
    pub srr1: u32,
    pub dsisr: u32,
    pub dar: u32,
    pub dec: u32,
    pub tb: u64,
    pub sprg: [u32; 4],
    pub hid0: u32,
    pub hid1: u32,
    pub l2cr: u32,
    /// Every other SPR (performance counters, thermal, IABR, DABR...).
    pub spr_misc: Vec<u32>,
    /// The external interrupt line (level), driven by the machine.
    pub ext_irq: bool,
    /// Instructions per time-base tick, in units of `1 / tb_step`: with a
    /// step of 1, a whole number of instructions.
    pub tb_div: u32,
    /// What each instruction adds towards `tb_div` (1 on most machines):
    /// a tick every `tb_div / tb_step` instructions on average, for clocks
    /// that are not a whole number of instructions apart. Between 1 and
    /// `tb_div`. The machine's, like `tb_div`: not saved, so that a
    /// machine that uses it sets it again after loading a state.
    #[serde(skip, default = "one")]
    pub tb_step: u32,
    pub instructions: u64,
    /// Translations that missed the translation cache (BAT or page table
    /// looked up) and exceptions taken: diagnostics.
    #[serde(skip)]
    pub tlb_misses: u64,
    #[serde(skip)]
    pub exceptions: u64,
    /// When `Some`, the storage and program exceptions taken, for
    /// diagnostics: `[vector, address of the instruction, DAR or SRR1
    /// flags, DSISR]`, the last 4096.
    #[serde(skip)]
    pub fault_log: Option<std::collections::VecDeque<[u32; 4]>>,
    pub(crate) reservation: Reservation,
    pub(crate) dec_pending: bool,
    pub(crate) tb_phase: u32,
    pub(crate) next_pc: u32,
    /// The page instructions are being fetched from: its effective page
    /// with the translation mode bits (0 = none), and where its words are
    /// in the instruction cache. See `Cpu::fetch`. Not saved.
    #[serde(skip)]
    pub(crate) fetch_tag: u32,
    #[serde(skip)]
    pub(crate) fetch_base: usize,
    /// Pages executed lately: effective page with the mode bits (0 = none)
    /// and where the page's words are in the instruction cache, direct
    /// mapped by page number. A jump to another page (the 68k emulator's
    /// dispatch does one every few instructions) finds its page here
    /// without translating again. Emptied with the translation cache and
    /// when the instruction cache reuses a page.
    #[serde(skip, default = "empty_code_tlb")]
    pub(crate) code_tlb: Box<[[u32; 2]; CODE_TLB]>,
    /// The translation cache: one direct-mapped table per kind of access
    /// (fetch, read, write), each entry `[tag, physical page]`. The tag is
    /// the effective page with the MSR's IR/DR/PR state in its low bits and
    /// bit 0 set (`Cpu::tlb_tag`), so a mode change needs no entry dropped;
    /// segment register, SDR1 and BAT writes and `tlbie`/`tlbia` drop what
    /// they change.
    /// The 750's thermal assist unit answers (the 7400's always does).
    /// Off by default: with it on, the Beige G3's Mac OS 9.2.2 start-up
    /// from its hard disk with extensions did not reach the Control Strip
    /// in the time it otherwise takes (not investigated); the G4 board
    /// with a 750 card needs it (its Mac OS waits for the calibration).
    /// Not saved (machines set it when they are built).
    #[serde(skip)]
    pub thermal_750: bool,
    #[serde(skip, default = "empty_tlb")]
    pub(crate) tlb: Box<[[[u32; 2]; TLB_ENTRIES]; 3]>,
    /// For each segment, the translation cache entries made since its
    /// entries were last dropped (`table << 12 | slot`), so that a segment
    /// register write drops them without going through the whole cache;
    /// `None` once there were too many to list (then it does). Mac OS X
    /// writes every segment register at each entry to and exit from its
    /// kernel.
    #[serde(skip, default = "no_fills")]
    pub(crate) tlb_fills: Vec<Option<Vec<u16>>>,
    /// For each segment, the places of code (`code_tlb` slots) filled
    /// since its places were last forgotten, so that a segment register
    /// write forgets them without going through the whole table; `None`
    /// once there were too many to list (then it does).
    #[serde(skip, default = "no_fills")]
    pub(crate) code_fills: Vec<Option<Vec<u16>>>,
    /// The instruction cache (see [`Cpu::set_code_memory`]); not saved, a
    /// restored processor starts with it empty.
    #[serde(skip)]
    pub(crate) icache: ICache,
    /// Run through the JIT where it is built (x86-64 with the `jit`
    /// feature): on by default unless the environment variable
    /// `PPC_NOJIT` is set. Off, `Cpu::run` interprets. Not saved.
    #[serde(skip, default = "jit_default")]
    pub use_jit: bool,
    /// The JIT's code and block table (empty until first used; a clone
    /// starts without). Not saved.
    #[serde(skip)]
    // (Only the JIT reads it; the field stays so a state loads the same
    // way in either build.)
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) jit: JitSlot,
    /// The epochs JIT blocks are stamped with and compare themselves to
    /// (see `epochs`): what is known about where pages of code are.
    #[serde(skip)]
    pub(crate) code_epoch: epochs::CodeEpochs,
    /// Times the JIT interprets a block start before compiling it (again,
    /// after its code changed), so code run only a few times between
    /// changes is never compiled. Not saved.
    #[serde(skip, default = "jit_warm_default")]
    // (Only the JIT reads it; the field stays so a state loads the same
    // way in either build.)
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) jit_warm: u8,
    /// Why the JIT's runs ended and what it left to the interpreter (see
    /// [`Cpu::jit_counts`]). Not saved.
    #[serde(skip)]
    pub(crate) jit_counts: JitCounts,
}

/// A register the translation depends on (see `Cpu::mapping_written`).
#[derive(Clone, Copy)]
pub(crate) enum Mapping {
    /// Segment register `n`.
    Segment(usize),
    Sdr1,
}

/// The segments (bit `n`: segment `n`) a BAT with upper word `upper` maps
/// addresses in: none while neither of its valid bits is set, else those
/// its block (128 KB to 256 MB from its effective address) lies in.
fn bat_segments(upper: u32) -> u16 {
    if upper & 3 == 0 {
        return 0;
    }
    let span = ((upper >> 2) & 0x7FF) << 17 | 0x1_FFFF;
    let start = upper & 0xFFFE_0000 & !span;
    let (first, last) = (start >> 28, (start | span) >> 28);
    (first..=last).fold(0, |m, n| m | 1 << n)
}

/// The JIT's diagnostic counters, one per name in [`JitCounts::NAMES`].
#[derive(Clone, Debug)]
pub(crate) struct JitCounts(pub(crate) [u64; JitCounts::NAMES.len()]);

impl Default for JitCounts {
    fn default() -> Self {
        JitCounts([0; JitCounts::NAMES.len()])
    }
}

impl JitCounts {
    /// Each counter's group and name. `exit`: why a run of compiled code
    /// returned to Rust. `stop`: why an instruction the interpreter ran
    /// inside a block ended the block. `step`: instructions Rust
    /// interpreted outside blocks, by reason. `interp`: instructions the
    /// interpreter ran inside blocks, by kind. `map`: writes that can
    /// change the translation (counted with or without the JIT): to a
    /// segment register, an instruction or data BAT or SDR1 with the value
    /// it already had (`-same`: nothing is forgotten) or another, `tlbie`
    /// (one class of pages) and `tlbia` (everything), and instruction
    /// cache pages given to other memory. `slow`: why an integer load or
    /// store compiled inline went to the interpreter instead (the
    /// `memory-slow-path` and `indexed-load-store` instructions): the
    /// access crosses a page, its page is not in the translation cache, it
    /// is to a device (the frame buffer among them) or read-only memory,
    /// or it is a store over words the instruction cache holds. `device`:
    /// stores compiled code handed straight to the bus (see
    /// `Cpu::jit_device_store`) and loads it asked of the bus
    /// (`Cpu::jit_device_load`), which are in no other count. `tlb`:
    /// translations the translation cache did not have (counted with or
    /// without the JIT), by what its slot held (nothing, or another page
    /// or mode) and by where the translation came from (a BAT, or a walk
    /// of the page table).
    pub(crate) const NAMES: [(&'static str, &'static str); 59] = [
        ("exit", "slice"),
        ("exit", "decrementer"),
        ("exit", "translation"),
        ("exit", "code-changed"),
        ("exit", "unlinked"),
        ("exit", "indirect-miss"),
        ("exit", "interpreter"),
        ("stop", "exception"),
        ("stop", "code-changed"),
        ("stop", "msr-or-translation"),
        ("stop", "branch"),
        ("step", "interrupt"),
        ("step", "not-cached"),
        ("step", "uncompilable"),
        ("step", "short-budget"),
        ("step", "warm-up"),
        ("step", "cold-block"),
        ("interp", "memory-slow-path"),
        ("interp", "fp-arithmetic"),
        ("interp", "fp-load-store"),
        ("interp", "altivec"),
        ("interp", "lmw-stmw-string"),
        ("interp", "indexed-load-store"),
        ("interp", "mfspr-mtspr"),
        ("interp", "mul-div-shift"),
        ("interp", "cr-logic"),
        ("interp", "cache-hint-sync"),
        ("interp", "system"),
        ("interp", "other"),
        ("interp", "msr"),
        ("interp", "segment-tlb"),
        ("interp", "dcbz"),
        ("interp", "lwarx-stwcx"),
        ("map", "sr-same"),
        ("map", "sr-changed"),
        ("map", "ibat-same"),
        ("map", "ibat-changed"),
        ("map", "dbat-same"),
        ("map", "dbat-changed"),
        ("map", "sdr1-same"),
        ("map", "sdr1-changed"),
        ("map", "tlbie"),
        ("map", "page-evicted"),
        ("map", "tlbia"),
        ("slow", "page-crossing"),
        ("slow", "translation-miss"),
        ("slow", "device"),
        ("slow", "code-words"),
        ("slow", "other"),
        ("slow", "rom"),
        ("code", "blocks-killed"),
        ("code", "blocks-spared"),
        ("code", "stores-without-block"),
        ("device", "stores"),
        ("device", "loads"),
        ("tlb", "miss-empty"),
        ("tlb", "miss-other"),
        ("tlb", "bat"),
        ("tlb", "walk"),
    ];
    // (Counted by the JIT's slow path only.)
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) const SLOW: usize = 44;
    pub(crate) const MAP_TLBIA: usize = 43;
    pub(crate) const MAP_SR: usize = 33;
    pub(crate) const MAP_IBAT: usize = 35;
    pub(crate) const MAP_DBAT: usize = 37;
    pub(crate) const MAP_SDR1: usize = 39;
    pub(crate) const MAP_TLBIE: usize = 41;
    pub(crate) const MAP_EVICTED: usize = 42;
    pub(crate) const TLB_MISS: usize = 55;
}

/// Where the JIT counts (indexes into [`JitCounts::NAMES`]).
#[cfg(all(feature = "jit", target_arch = "x86_64"))]
impl JitCounts {
    pub(crate) const EXIT_SLICE: usize = 0;
    pub(crate) const EXIT_DECREMENTER: usize = 1;
    pub(crate) const EXIT_TRANSLATION: usize = 2;
    pub(crate) const EXIT_CODE_CHANGED: usize = 3;
    pub(crate) const EXIT_UNLINKED: usize = 4;
    pub(crate) const STOP: usize = 7;
    pub(crate) const STEP_INTERRUPT: usize = 11;
    pub(crate) const STEP_NOT_CACHED: usize = 12;
    pub(crate) const STEP_UNCOMPILABLE: usize = 13;
    pub(crate) const STEP_SHORT_BUDGET: usize = 14;
    pub(crate) const STEP_WARM: usize = 15;
    pub(crate) const STEP_COLD: usize = 16;
    pub(crate) const INTERP: usize = 17;
    pub(crate) const CODE_KILLED: usize = 50;
    pub(crate) const CODE_SPARED: usize = 51;
    pub(crate) const CODE_NO_BLOCK: usize = 52;
    pub(crate) const DEVICE_STORES: usize = 53;
    pub(crate) const DEVICE_LOADS: usize = 54;
}

/// See `Cpu::jit_warm`.
fn jit_warm_default() -> u8 {
    4
}

/// Whether a new processor uses the JIT (see `Cpu::use_jit`).
fn jit_default() -> bool {
    cfg!(all(feature = "jit", target_arch = "x86_64")) && std::env::var_os("PPC_NOJIT").is_none()
}

/// Holds the JIT (`jit::Jit`) where it is built; a clone starts empty.
#[derive(Default)]
pub(crate) struct JitSlot(
    #[cfg(all(feature = "jit", target_arch = "x86_64"))] pub(crate) Option<Box<jit::Jit>>,
);

impl Clone for JitSlot {
    fn clone(&self) -> Self {
        JitSlot::default()
    }
}

impl std::fmt::Debug for JitSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JitSlot")
    }
}

/// The pages the instruction cache holds unless told otherwise (32 MB of
/// guest code; see [`Cpu::set_code_memory_pages`]). It was 1,024 until a
/// log from a game showed the cache turning over 21 times in three minutes:
/// a page given up loses its compiled blocks, and its place then looks like
/// code that keeps changing. The cache never holds more pages than the
/// declared memory has. Host memory: 8 KB of instruction words a page, and
/// the JIT's block table and warm-up counts 5 KB more (about 100 MB at this
/// size), zeroed allocations the host commits as they are used.
pub const DEFAULT_CODE_PAGES: usize = 8192;
/// The fewest and the most pages a cache may be given.
pub const MIN_CODE_PAGES: usize = 512;
pub const MAX_CODE_PAGES: usize = 16384;

/// The environment variable that sets the instruction cache's pages for
/// every machine, over what a machine or a profile asks for.
pub const CODE_PAGES_ENV: &str = "PPC_JIT_PAGES";

/// `n` brought into `MIN_CODE_PAGES..=MAX_CODE_PAGES` (any count in that
/// range works: the cache gives up its pages round robin).
pub fn clamp_code_pages(n: usize) -> usize {
    n.clamp(MIN_CODE_PAGES, MAX_CODE_PAGES)
}

/// The pages the value of [`CODE_PAGES_ENV`] asks for, clamped; `None` when
/// it is absent, empty or not a number.
pub fn code_pages_from(env: Option<&str>) -> Option<usize> {
    env.and_then(|v| v.trim().parse::<usize>().ok())
        .map(clamp_code_pages)
}

/// The value of [`CODE_PAGES_ENV`] in this process's environment, if any.
pub fn code_pages_env() -> Option<usize> {
    code_pages_from(std::env::var(CODE_PAGES_ENV).ok().as_deref())
}

/// The pages a machine configured for `configured` gets when
/// [`CODE_PAGES_ENV`] has the value `env`: that value when it is a number,
/// else `configured`, clamped either way.
pub fn code_pages_with(env: Option<&str>, configured: usize) -> usize {
    code_pages_from(env).unwrap_or_else(|| clamp_code_pages(configured))
}

/// [`code_pages_with`] with this process's environment.
pub fn code_pages(configured: usize) -> usize {
    code_pages_with(std::env::var(CODE_PAGES_ENV).ok().as_deref(), configured)
}
/// Instruction words in a page.
const PAGE_WORDS: usize = 1024;

/// The instruction cache: in front of translation and the bus for
/// instruction fetches.
///
/// It holds whole pages of instruction words, keyed by *physical* page, from
/// the memory a machine declares with [`Cpu::set_code_memory`] (RAM and
/// read-only memory). Each entry holds the word and, above it, its
/// pre-decoded operation (`decode::entry`). An entry of 0 means "not
/// cached" (0 is not an instruction; a real 0 in memory is simply fetched
/// every time). The
/// processor keeps the page it is executing as its current one
/// (`Cpu::fetch_tag`), so a fetch along a page is one compare and one load.
///
/// Because the key is physical, a change of translation leaves the cache
/// alone (only the processor's current page is dropped). A store clears
/// exactly the words it overwrites; a device write reported with
/// [`Cpu::invalidate_code`] does the same for its range. Read-only memory
/// is never stored to, so it stays cached.
#[derive(Clone, Debug, Default)]
pub(crate) struct ICache {
    /// As many pages of `PAGE_WORDS` entries as `owner` has; empty until
    /// memory is declared.
    pub(crate) words: Vec<u64>,
    /// What each cache page holds: 0 = nothing, else the index + 1 into
    /// `slot` of the memory page.
    owner: Vec<u32>,
    /// For each page of RAM and then of read-only memory: 0 = not cached,
    /// else its cache page + 1.
    pub(crate) slot: Vec<u16>,
    /// The cache page the next new memory page takes (round robin).
    next: usize,
    /// RAM is physical `0..ram_top`.
    pub(crate) ram_top: u32,
    /// Read-only memory: `rom.0 .. rom.0 + rom.1`.
    pub(crate) rom: (u32, u32),
    /// A second physical address the same read-only memory answers at
    /// ([`Cpu::set_code_mirror`]); both share the cached pages.
    mirror: Option<u32>,
    /// Fetches answered by the cache and fetches that missed it.
    pub(crate) hits: u64,
    pub(crate) misses: u64,
    /// For each cache page, a count that moves whenever the page changes
    /// hands or is emptied: a compiled block remembers the count of its
    /// page and is stale once it differs (the block's own code checks it
    /// when it starts). A store over a compiled word does not move it (see
    /// `killed`), unless that list is full. Always
    /// `MAX_CODE_PAGES` long once memory was declared.
    pub(crate) gens: Vec<u32>,
    /// Moves with any of `gens` (the JIT checks it after an instruction
    /// it had the interpreter run, to stop a block whose code changed).
    pub(crate) code_gen: u64,
    /// Pages emptied for others, and stores that hit compiled words.
    pub(crate) evictions: u64,
    pub(crate) code_stores: u64,
    /// The cache entries of compiled words stored to since the JIT last
    /// looked (`Cpu::apply_kills`): it drops the blocks that hold them, and
    /// only those. At most [`KILL_LIMIT`]; past that (nobody is looking: the
    /// JIT is switched off) a store moves its page's generation instead,
    /// which makes every block of the page stale.
    pub(crate) killed: Vec<u32>,
}

/// See `ICache::killed`.
const KILL_LIMIT: usize = 4096;

/// The bit of an instruction cache entry that marks a word compiled into a
/// JIT block (above the pre-decoded operation, which `Cpu::step` reads as
/// a byte, so the interpreter does not see it).
pub(crate) const COMPILED: u64 = 1 << 63;

impl ICache {
    /// Declare the memory and start empty.
    fn declare(&mut self, ram_top: u32, rom_base: u32, rom_len: u32, limit: usize) {
        self.ram_top = ram_top & !0xFFF;
        self.mirror = None;
        // (Read-only memory that does not start on a page is not cached.)
        self.rom = if rom_base & 0xFFF == 0 {
            (rom_base, rom_len & !0xFFF)
        } else {
            (0, 0)
        };
        let pages = ((self.ram_top >> 12) + (self.rom.1 >> 12)) as usize;
        self.slot = vec![0; pages];
        // The generations are kept and moved on (never started again from
        // zero): a block compiled before must not look current afterwards.
        self.gens.resize(MAX_CODE_PAGES, 0);
        for g in &mut self.gens {
            *g = g.wrapping_add(1);
        }
        if pages == 0 {
            self.words = Vec::new();
            self.owner = Vec::new();
        } else {
            // No more cache pages than there are pages to hold (a small
            // memory, as in the tests, makes a small cache to copy).
            let hold = pages.min(clamp_code_pages(limit));
            self.words = vec![0; hold * PAGE_WORDS];
            self.owner = vec![0; hold];
        }
        self.next = 0;
        self.code_gen += 1;
        self.killed.clear();
    }

    /// Forget every cached word.
    pub(crate) fn flush(&mut self) {
        self.words.fill(0);
        self.owner.fill(0);
        self.slot.fill(0);
        self.next = 0;
        for g in &mut self.gens {
            *g = g.wrapping_add(1);
        }
        self.code_gen += 1;
        self.killed.clear();
    }

    /// The index in `slot` of the memory page of physical `pa`, if it is
    /// declared memory.
    #[inline]
    fn memory_page(&self, pa: u32) -> Option<usize> {
        if pa < self.ram_top {
            Some((pa >> 12) as usize)
        } else {
            [Some(self.rom.0), self.mirror]
                .into_iter()
                .flatten()
                .map(|base| pa.wrapping_sub(base))
                .find(|&off| off < self.rom.1)
                .map(|off| ((self.ram_top >> 12) + (off >> 12)) as usize)
        }
    }

    /// Where the words of physical `pa`'s page are (an index into `words`),
    /// giving the page a place in the cache if it has none: the oldest
    /// cache page is emptied for it, and the flag says so (whoever
    /// remembers where pages are has to forget).
    pub(crate) fn page_base(&mut self, pa: u32) -> Option<(usize, bool)> {
        let page = self.memory_page(pa)?;
        let have = self.slot[page];
        if have != 0 {
            return Some(((usize::from(have) - 1) * PAGE_WORDS, false));
        }
        let s = self.next;
        self.next = (s + 1) % self.owner.len();
        let base = s * PAGE_WORDS;
        let old = self.owner[s];
        if old != 0 {
            self.slot[old as usize - 1] = 0;
            self.words[base..base + PAGE_WORDS].fill(0);
            self.gens[s] = self.gens[s].wrapping_add(1);
            self.code_gen += 1;
            self.evictions += 1;
        }
        self.owner[s] = page as u32 + 1;
        self.slot[page] = s as u16 + 1;
        Some((base, old != 0))
    }

    /// A processor store of `n` bytes to physical `pa` (it does not leave
    /// its page): the words it touches are no longer cached.
    #[inline]
    pub(crate) fn stored(&mut self, pa: u32, n: u32) {
        // Only RAM is stored to; its pages come first in `slot`.
        if pa < self.ram_top {
            let s = self.slot[(pa >> 12) as usize];
            if s != 0 {
                let base = (usize::from(s) - 1) * PAGE_WORDS;
                let first = (pa & 0xFFF) >> 2;
                let last = ((pa & 0xFFF) + n.max(1) - 1).min(0xFFF) >> 2;
                for w in first..=last {
                    let e = &mut self.words[base + w as usize];
                    if *e & COMPILED != 0 {
                        // Compiled code changed: the blocks that hold this
                        // word are stale (the JIT drops them before it
                        // enters compiled code again).
                        if self.killed.len() < KILL_LIMIT {
                            self.killed.push((base + w as usize) as u32);
                        } else {
                            self.gens[usize::from(s) - 1] =
                                self.gens[usize::from(s) - 1].wrapping_add(1);
                        }
                        self.code_gen += 1;
                        self.code_stores += 1;
                    }
                    *e = 0;
                }
            }
        }
    }

    /// A write to physical `pa` (`len` bytes) by a device.
    pub(crate) fn written(&mut self, pa: u32, len: u32) {
        if pa >= self.ram_top || self.words.is_empty() {
            return;
        }
        let end = pa.saturating_add(len.max(1) - 1).min(self.ram_top - 1);
        let mut at = pa;
        loop {
            let page_end = at | 0xFFF;
            let stop = end.min(page_end);
            self.stored(at, stop - at + 1);
            if stop >= end {
                break;
            }
            at = stop + 1;
        }
    }
}

/// Entries of the table of pages executed lately (`Cpu::code_tlb`).
pub(crate) const CODE_TLB: usize = 1024;

/// A processor's `tb_step` until its machine sets one.
fn one() -> u32 {
    1
}

pub(crate) fn empty_code_tlb() -> Box<[[u32; 2]; CODE_TLB]> {
    Box::new([[0; 2]; CODE_TLB])
}

/// An empty translation cache (also what a restored processor starts with).
fn empty_tlb() -> Box<[[[u32; 2]; TLB_ENTRIES]; 3]> {
    Box::new([[[0; 2]; TLB_ENTRIES]; 3])
}

/// Entries of each translation cache table.
pub(crate) const TLB_ENTRIES: usize = 1024;

/// The translation cache's slot for effective address `ea`: its page
/// number. The low six bits are the page's `tlbie` class (bits 12-17 of
/// the address), which `Cpu::tlbie` relies on.
#[inline]
pub(crate) fn tlb_slot(ea: u32) -> usize {
    (ea >> 12) as usize & (TLB_ENTRIES - 1)
}

/// The entries listed for a segment in `Cpu::tlb_fills` before it gives up
/// listing them.
const TLB_FILLS: usize = 256;

/// The places of code listed for a segment before `Cpu::code_fills` gives
/// up listing them.
const CODE_FILLS: usize = 64;

fn no_fills() -> Vec<Option<Vec<u16>>> {
    vec![Some(Vec::new()); 16]
}

impl Default for Cpu {
    fn default() -> Self {
        Cpu::new()
    }
}

impl Cpu {
    /// A processor in its power-on state: MSR[IP] set, running at the reset
    /// vector `0xFFF0_0100`.
    pub fn new() -> Cpu {
        let mut c = Cpu {
            model: CpuModel::Ppc750,
            thermal_750: false,
            gpr: [0; 32],
            vr: [0; 32],
            vscr: vscr::NJ,
            vrsave: 0,
            fpr: [0; 32],
            cr: 0,
            lr: 0,
            ctr: 0,
            xer: 0,
            msr: msr::IP,
            pc: 0,
            fpscr: 0,
            sr: [0; 16],
            ibat: [[0; 2]; 4],
            dbat: [[0; 2]; 4],
            sdr1: 0,
            srr0: 0,
            srr1: 0,
            dsisr: 0,
            dar: 0,
            dec: 0xFFFF_FFFF,
            tb: 0,
            sprg: [0; 4],
            hid0: 0,
            hid1: 0,
            l2cr: 0,
            spr_misc: vec![0; 1024],
            ext_irq: false,
            tb_div: 16,
            tb_step: 1,
            instructions: 0,
            tlb_misses: 0,
            exceptions: 0,
            fault_log: None,
            reservation: Reservation::default(),
            dec_pending: false,
            tb_phase: 0,
            next_pc: 0,
            fetch_tag: 0,
            fetch_base: 0,
            code_tlb: empty_code_tlb(),
            tlb: empty_tlb(),
            tlb_fills: no_fills(),
            code_fills: no_fills(),
            icache: ICache::default(),
            use_jit: jit_default(),
            jit: JitSlot::default(),
            code_epoch: epochs::CodeEpochs::default(),
            jit_warm: jit_warm_default(),
            jit_counts: JitCounts::default(),
        };
        c.pc = c.vector_address(vector::RESET);
        c
    }

    /// A processor of the given model in its power-on state.
    pub fn with_model(model: CpuModel) -> Cpu {
        Cpu {
            model,
            ..Cpu::new()
        }
    }

    /// The MSR bits `mtmsr` and `rfi` can change on this model.
    pub(crate) fn msr_writable(&self) -> u32 {
        if self.model.has_altivec() {
            msr::WRITABLE | msr::VEC
        } else {
            msr::WRITABLE
        }
    }

    /// A write of `new` to a segment register or SDR1, which held `old`.
    /// Rewriting the value it has changes no translation (a changed page
    /// table entry is not seen until its `tlbie`, as on the processor), so
    /// nothing is forgotten. A new value drops only what can depend on the
    /// register: for a segment register, the translations of its segment;
    /// for SDR1, all.
    pub(crate) fn mapping_written(&mut self, old: u32, new: u32, what: Mapping) {
        let count = match what {
            Mapping::Segment(_) => JitCounts::MAP_SR,
            Mapping::Sdr1 => JitCounts::MAP_SDR1,
        };
        if old == new {
            self.jit_counts.0[count] += 1;
            return;
        }
        self.jit_counts.0[count + 1] += 1;
        match what {
            Mapping::Segment(n) => {
                let n = n & 15;
                self.forget_segment(n);
                self.forget_code_places(n);
                let bats = self.bat_view();
                self.code_epoch.context_changed(1 << n, &self.sr, &bats);
            }
            Mapping::Sdr1 => self.flush_tlb(),
        }
    }

    /// Drop segment `n`'s translation cache entries: through the list of
    /// those made when there is one, else the whole cache.
    fn forget_segment(&mut self, n: usize) {
        let hit = |tag: u32| (tag >> 28) as usize == n;
        match self.tlb_fills[n].as_mut() {
            Some(list) => {
                for &p in list.iter() {
                    let e = &mut self.tlb[usize::from(p >> 12)][usize::from(p & 0xFFF)];
                    if hit(e[0]) {
                        *e = [0; 2];
                    }
                }
                list.clear();
            }
            None => {
                for table in self.tlb.iter_mut() {
                    for e in table.iter_mut() {
                        if hit(e[0]) {
                            *e = [0; 2];
                        }
                    }
                }
                self.tlb_fills[n] = Some(Vec::new());
            }
        }
    }

    /// Forget where segment `n`'s pages of code are (`code_tlb` and the
    /// page being executed): through the list of places filled for it
    /// when there is one, else the whole table.
    fn forget_code_places(&mut self, n: usize) {
        let hit = |tag: u32| (tag >> 28) as usize == n;
        match self.code_fills[n].as_mut() {
            Some(list) => {
                for &k in list.iter() {
                    let e = &mut self.code_tlb[usize::from(k)];
                    if hit(e[0]) {
                        *e = [0; 2];
                    }
                }
                list.clear();
            }
            None => {
                for e in self.code_tlb.iter_mut() {
                    if hit(e[0]) {
                        *e = [0; 2];
                    }
                }
                self.code_fills[n] = Some(Vec::new());
            }
        }
        if hit(self.fetch_tag) {
            self.fetch_tag = 0;
        }
    }

    /// A write to a BAT register pair that was `before` and is now
    /// `after` (`data`: a data BAT). The same value forgets nothing. A new
    /// one drops the translations of the segments the pair covered or
    /// covers while valid (none for a pair that is and stays invalid): of
    /// loads and stores for a data BAT (where code is does not change), of
    /// fetches and the places of code for an instruction BAT.
    fn bat_written(&mut self, before: [u32; 2], after: [u32; 2], data: bool) {
        let count = if data {
            JitCounts::MAP_DBAT
        } else {
            JitCounts::MAP_IBAT
        };
        if before == after {
            self.jit_counts.0[count] += 1;
            return;
        }
        self.jit_counts.0[count + 1] += 1;
        let mask = bat_segments(before[0]) | bat_segments(after[0]);
        self.forget_segments(mask, data, !data);
        if !data {
            self.code_epoch.context_changed(mask, &self.sr, &self.ibat);
        }
    }

    /// The instruction BATs in the 604's layout (the 601's converted, see
    /// [`bat_601_as_604`]), for the code epochs.
    pub(crate) fn bat_view(&self) -> [[u32; 2]; 4] {
        if self.model == CpuModel::Ppc601 {
            self.ibat.map(bat_601_as_604)
        } else {
            self.ibat
        }
    }

    /// A 601 BAT pair changed: it serves fetches and data alike, so both
    /// kinds of translation of the segments it covered or covers go.
    fn bat_601_written(&mut self, before: [u32; 2], after: [u32; 2]) {
        if before == after {
            self.jit_counts.0[JitCounts::MAP_IBAT] += 1;
            return;
        }
        self.jit_counts.0[JitCounts::MAP_IBAT + 1] += 1;
        let mask = bat_segments(bat_601_as_604(before)[0]) | bat_segments(bat_601_as_604(after)[0]);
        self.forget_segments(mask, true, true);
        let bats = self.bat_view();
        self.code_epoch.context_changed(mask, &self.sr, &bats);
    }

    /// The 601's real-time clock: (seconds, nanoseconds in steps of 128).
    pub fn rtc_601(&self) -> (u32, u32) {
        let secs = self.tb / RTC_601_HZ;
        let ns = (self.tb % RTC_601_HZ) * 128;
        (secs as u32, ns as u32)
    }

    /// Drop the translations remembered for the segments in `mask` (bit
    /// `n`: segment `n`): of loads and stores (`data`), and of fetches with
    /// where those segments' pages of code are (`code`).
    fn forget_segments(&mut self, mask: u16, data: bool, code: bool) {
        // (A tag is the page's address and mode bits; 0 is an empty entry,
        // which clearing again does not hurt.)
        let hit = |tag: u32| mask >> (tag >> 28) & 1 != 0;
        let forget = |table: &mut [[u32; 2]]| {
            for e in table.iter_mut() {
                if hit(e[0]) {
                    *e = [0; 2];
                }
            }
        };
        if data {
            forget(&mut self.tlb[mmu::Access::Read as usize]);
            forget(&mut self.tlb[mmu::Access::Write as usize]);
        }
        if code {
            forget(&mut self.tlb[mmu::Access::Fetch as usize]);
            forget(&mut self.code_tlb[..]);
            if hit(self.fetch_tag) {
                self.fetch_tag = 0;
            }
        }
    }

    /// `tlbie` of effective address `ea`: a page table entry changed. As
    /// on the processor, whose TLB drops the set the address falls in
    /// (bits 12-17 of the address, whatever the segment), every
    /// translation remembered for a page of that class goes: the
    /// translation cache's entries, the places of code, and the class's
    /// epochs (`epochs`). The rest stays.
    pub(crate) fn tlbie(&mut self, ea: u32) {
        let class = (ea >> 12) as usize % epochs::CLASSES;
        for table in self.tlb.iter_mut() {
            for e in table.iter_mut().skip(class).step_by(epochs::CLASSES) {
                *e = [0; 2];
            }
        }
        for e in self
            .code_tlb
            .iter_mut()
            .skip(class)
            .step_by(epochs::CLASSES)
        {
            *e = [0; 2];
        }
        if (self.fetch_tag >> 12) as usize % epochs::CLASSES == class {
            self.fetch_tag = 0;
        }
        self.code_epoch.page_invalidated(class);
    }

    /// Empty the translation cache. The core does it when software changes
    /// a segment register, SDR1 or a BAT, or invalidates TLB entries; code
    /// that writes `sr`, `sdr1`, `ibat` or `dbat` directly must call it.
    pub fn flush_tlb(&mut self) {
        for table in self.tlb.iter_mut() {
            table.fill([0; 2]);
        }
        self.tlb_fills = no_fills();
        // The instruction cache is keyed by physical page and stays; only
        // the pages' translations are forgotten.
        self.forget_code_pages();
    }

    /// Declare the memory instructions may be cached from: RAM at physical
    /// `0..ram_top` and read-only memory at `rom_base..rom_base + rom_len`.
    /// Until this is called nothing is cached. The processor tracks its own
    /// stores to RAM; whoever else writes RAM (a device's DMA, a debugger)
    /// must call [`Cpu::invalidate_code`].
    pub fn set_code_memory(&mut self, ram_top: u32, rom_base: u32, rom_len: u32) {
        self.set_code_memory_pages(ram_top, rom_base, rom_len, DEFAULT_CODE_PAGES);
    }

    /// [`Cpu::set_code_memory`] with a cache of at most `pages` pages
    /// (clamped to [`MIN_CODE_PAGES`]`..=`[`MAX_CODE_PAGES`], and never more
    /// than the declared memory has). Everything cached and compiled before
    /// is dropped.
    pub fn set_code_memory_pages(
        &mut self,
        ram_top: u32,
        rom_base: u32,
        rom_len: u32,
        pages: usize,
    ) {
        self.icache.declare(ram_top, rom_base, rom_len, pages);
        self.forget_code_pages();
    }

    /// The declared read-only memory answers at physical `base` too (a
    /// multiple of the page size): its code is cached and compiled from
    /// there as well. Call it after [`Cpu::set_code_memory`], which forgets
    /// it.
    pub fn set_code_mirror(&mut self, base: u32) {
        debug_assert_eq!(base & 0xFFF, 0);
        self.icache.mirror = Some(base);
        self.forget_code_pages();
    }

    /// The pages the instruction cache has now (0 before memory is
    /// declared).
    pub fn code_cache_pages(&self) -> usize {
        self.icache.words.len() / PAGE_WORDS
    }

    /// Drop what the processor remembers about where pages of code are
    /// (their translation, or their place in the instruction cache, changed).
    pub(crate) fn forget_code_pages(&mut self) {
        self.fetch_tag = 0;
        let bats = self.bat_view();
        self.code_epoch.renew_all(&self.sr, &bats);
        self.code_tlb.fill([0; 2]);
        self.code_fills = no_fills();
    }

    /// Whether [`Cpu::set_code_memory`] has declared any memory (a new or
    /// restored processor has none).
    pub fn code_memory_set(&self) -> bool {
        self.icache.ram_top != 0 || self.icache.rom.1 != 0
    }

    /// RAM at physical `pa`, `len` bytes, was written by something other
    /// than this processor: drop the cached instructions in that range.
    #[inline]
    pub fn invalidate_code(&mut self, pa: u32, len: u32) {
        self.icache.written(pa, len);
    }

    /// Empty the instruction cache.
    pub fn flush_icache(&mut self) {
        self.icache.flush();
        self.forget_code_pages();
    }

    /// The JIT's counters: blocks compiled, blocks entered, instructions
    /// run in blocks, instructions left to `step`, links patched, and
    /// instructions interpreted because their code kept changing, and
    /// changes of the code memory's protection (`None` without it).
    pub fn jit_stats(&self) -> Option<[u64; 7]> {
        #[cfg(all(feature = "jit", target_arch = "x86_64"))]
        if let Some(j) = self.jit.0.as_ref() {
            return Some([
                j.compiled,
                j.entered,
                j.in_blocks,
                j.stepped,
                j.linked,
                j.cold,
                j.code.protects,
            ]);
        }
        None
    }

    /// The compiled blocks, for a profiler that samples the host's
    /// program counter: (first instruction's address, MSR mode bits,
    /// instructions, host address of its code, dead). Empty without the
    /// JIT.
    pub fn jit_blocks(&self) -> Vec<(u32, u32, u32, usize, bool)> {
        #[cfg(all(feature = "jit", target_arch = "x86_64"))]
        if let Some(j) = self.jit.0.as_ref() {
            return j.block_list();
        }
        Vec::new()
    }

    /// The JIT's diagnostic counters since the processor was made, as
    /// (group, name, count): why runs of compiled code returned to Rust
    /// (`exit`), why an interpreted instruction ended its block (`stop`),
    /// instructions interpreted outside blocks by reason (`step`), and
    /// instructions the interpreter ran inside blocks by kind (`interp`).
    pub fn jit_counts(&self) -> Vec<(&'static str, &'static str, u64)> {
        JitCounts::NAMES
            .iter()
            .zip(self.jit_counts.0)
            .map(|(&(g, n), c)| (g, n, c))
            .collect()
    }

    /// Instruction fetches the cache answered and those that missed it.
    pub fn icache_stats(&self) -> (u64, u64) {
        (self.icache.hits, self.icache.misses)
    }

    /// Instruction cache pages emptied for others, and stores that hit
    /// compiled code.
    pub fn code_churn(&self) -> (u64, u64) {
        (self.icache.evictions, self.icache.code_stores)
    }

    /// The address of exception vector `v` (high or low per MSR[IP]).
    pub fn vector_address(&self, v: u32) -> u32 {
        if self.msr & msr::IP != 0 {
            0xFFF0_0000 | v
        } else {
            v
        }
    }

    /// Enter an exception: SRR0/SRR1, MSR cleared down to ME and IP.
    pub fn exception(&mut self, vec: u32, srr0: u32, flags: u32) {
        self.exceptions += 1;
        self.srr0 = srr0;
        // SRR1 keeps MSR bits 16-31, and MSR[VEC] on the 7400.
        self.srr1 = (self.msr & (0x0000_FFFF | msr::VEC)) | flags;
        // ILE stays too (it would give the handler's byte order, which is
        // not modelled: LE is left clear).
        self.msr &= msr::ME | msr::IP | msr::ILE;
        self.reservation = Reservation::default();
        self.pc = self.vector_address(vec);
    }

    /// Assert the system reset exception (the pin).
    pub fn system_reset(&mut self) {
        let pc = self.pc;
        self.exception(vector::RESET, pc, 0);
    }

    /// Execute one instruction, or take a pending interrupt.
    #[inline]
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        self.instructions += 1;
        self.tick_time();
        // (Nothing pending is the common case: one test for both lines.)
        if (self.ext_irq | self.dec_pending) && self.msr & msr::EE != 0 {
            let pc = self.pc;
            if self.ext_irq && !bus.external_interrupt() {
                // The line went away since the machine last looked.
                self.ext_irq = false;
            }
            if self.ext_irq {
                self.exception(vector::EXTERNAL, pc, 0);
                return;
            } else if self.dec_pending {
                self.dec_pending = false;
                self.exception(vector::DECREMENTER, pc, 0);
                return;
            }
        }
        let pc = self.pc;
        let entry = match self.fetch(bus, pc) {
            Ok(e) => e,
            Err(e) => return self.raise(e, pc),
        };
        self.next_pc = pc.wrapping_add(4);
        let trace = self.msr & (msr::SE | msr::BE);
        match self.execute_op(bus, (entry >> 32) as u8, entry as u32) {
            Ok(()) => {
                self.pc = self.next_pc;
                if trace != 0 {
                    self.traced(trace, entry as u32);
                }
            }
            Err(e) => self.raise(e, pc),
        }
    }

    /// An instruction completed with MSR[SE] or MSR[BE] set when it began
    /// (`trace`): the trace exception, with SRR0 the next instruction to
    /// run. Single-step (SE) takes it after every instruction but `rfi`
    /// (a context change); branch trace (BE) after a branch, taken or not.
    /// (`sc` and anything else that raised its own exception never get
    /// here.)
    #[cold]
    fn traced(&mut self, trace: u32, instr: u32) {
        let xo = (instr >> 1) & 0x3FF;
        let op = instr >> 26;
        if op == 19 && xo == 50 {
            return;
        }
        let branch = matches!(op, 16 | 18) || (op == 19 && matches!(xo, 16 | 528));
        if trace & msr::SE != 0 || branch {
            let pc = self.pc;
            self.exception(vector::TRACE, pc, 0);
        }
    }

    /// Run `n` instructions: through the JIT when it is on (`use_jit`),
    /// else one `step` at a time. Both give the same result, instruction
    /// for instruction (`jit` explains how).
    pub fn run<B: Bus>(&mut self, bus: &mut B, n: u64) {
        #[cfg(all(feature = "jit", target_arch = "x86_64"))]
        if self.use_jit {
            self.run_jit(bus, n);
            return;
        }
        for _ in 0..n {
            self.step(bus);
        }
    }

    /// What one time-base tick takes from the decrementer: 1, or 128 on
    /// the 601.
    #[inline]
    pub(crate) fn dec_step(&self) -> u32 {
        if self.model == CpuModel::Ppc601 {
            DEC_STEP_601
        } else {
            1
        }
    }

    /// Time passes without an instruction: `units` of `1 / tb_step`
    /// instructions (memory that keeps the processor waiting).
    pub fn stall(&mut self, units: u64) {
        let div = u64::from(self.tb_div.max(1));
        let phase = u64::from(self.tb_phase) + units;
        self.tb_phase = (phase % div) as u32;
        self.ticks(phase / div);
    }

    /// `ticks` ticks of the time base and the decrementer.
    fn ticks(&mut self, ticks: u64) {
        if ticks == 0 {
            return;
        }
        self.tb = self.tb.wrapping_add(ticks);
        let step = self.dec_step();
        if ticks > u64::from(self.dec / step) {
            self.dec_pending = true;
        }
        self.dec = self.dec.wrapping_sub((ticks as u32).wrapping_mul(step));
    }

    #[inline]
    fn tick_time(&mut self) {
        self.tb_phase += self.tb_step;
        if self.tb_phase >= self.tb_div {
            // (A phase left over from a larger divider does not carry.)
            self.tb_phase = (self.tb_phase - self.tb_div).min(self.tb_step - 1);
            self.tb = self.tb.wrapping_add(1);
            let step = self.dec_step();
            let before = self.dec;
            self.dec = self.dec.wrapping_sub(step);
            if before < step {
                self.dec_pending = true;
            }
        }
    }

    pub(crate) fn raise(&mut self, e: Exc, pc: u32) {
        if let Some(log) = self.fault_log.as_mut() {
            let entry = match e {
                Exc::Dsi { dar, dsisr } => Some([vector::DSI, pc, dar, dsisr]),
                Exc::Isi { srr1 } => Some([vector::ISI, pc, srr1, 0]),
                Exc::Alignment { dar, dsisr } => Some([vector::ALIGNMENT, pc, dar, dsisr]),
                Exc::Program(flags) if flags != program::TRAP => {
                    Some([vector::PROGRAM, pc, flags, 0])
                }
                _ => None,
            };
            if let Some(entry) = entry {
                if log.len() >= 4096 {
                    log.pop_front();
                }
                log.push_back(entry);
            }
        }
        match e {
            Exc::Dsi { dar, dsisr } => {
                self.dar = dar;
                self.dsisr = dsisr;
                self.exception(vector::DSI, pc, 0);
            }
            Exc::Isi { srr1 } => self.exception(vector::ISI, pc, srr1),
            Exc::Alignment { dar, dsisr } => {
                self.dar = dar;
                self.dsisr = dsisr;
                self.exception(vector::ALIGNMENT, pc, 0);
            }
            Exc::Program(flags) => self.exception(vector::PROGRAM, pc, flags),
            Exc::FpUnavailable => self.exception(vector::FP_UNAVAILABLE, pc, 0),
            Exc::VecUnavailable => self.exception(vector::ALTIVEC_UNAVAILABLE, pc, 0),
            Exc::Syscall => self.exception(vector::SYSCALL, pc.wrapping_add(4), 0),
        }
    }

    /// Read an SPR by number (privilege is checked by the caller).
    /// THRM1/THRM2 (the 750's and the 7400's thermal assist unit). With
    /// the unit enabled (THRM3[E], bit 31)
    /// and the register valid (V, bit 31), the comparison is done at once:
    /// TIV (bit 1) set, and TIN (bit 0) set when the junction temperature
    /// is above the threshold (bits 2-8, degrees Celsius), or below it with
    /// TID (bit 29). The Mac OS calibrates by moving the threshold and
    /// polling TIV with interrupts off; without TIV it waited for ever at
    /// start-up. No thermal interrupt is raised.
    fn thrm(&self, n: u32) -> u32 {
        let v = self.spr_misc[(n & 0x3FF) as usize] & !0xC000_0000;
        let enabled = self.spr_misc[(spr::THRM3 & 0x3FF) as usize] & 1 != 0;
        if v & 1 == 0 || !enabled {
            return v;
        }
        let threshold = (v >> 23) & 0x7F;
        let tin = if v & 4 != 0 {
            JUNCTION_TEMP_C < threshold
        } else {
            JUNCTION_TEMP_C > threshold
        };
        v | 0x4000_0000 | if tin { 0x8000_0000 } else { 0 }
    }

    pub fn read_spr(&self, n: u32) -> u32 {
        if self.model == CpuModel::Ppc601 {
            match n {
                spr::RTCU_R => return self.rtc_601().0,
                spr::RTCL_R => return self.rtc_601().1,
                spr::DEC_R => return self.dec,
                536..=543 => return 0,
                _ => {}
            }
        }
        match n {
            spr::XER => self.xer,
            spr::LR => self.lr,
            spr::CTR => self.ctr,
            spr::DSISR => self.dsisr,
            spr::DAR => self.dar,
            spr::DEC => self.dec,
            spr::SDR1 => self.sdr1,
            spr::SRR0 => self.srr0,
            spr::SRR1 => self.srr1,
            spr::TBL_R => self.tb as u32,
            spr::TBU_R => (self.tb >> 32) as u32,
            spr::THRM1 | spr::THRM2 if self.model == CpuModel::Ppc7400 || self.thermal_750 => {
                self.thrm(n)
            }
            272..=275 => self.sprg[(n - spr::SPRG0) as usize],
            spr::PVR => self.model.pvr(),
            spr::VRSAVE => self.vrsave,
            528..=535 => {
                let k = (n - spr::IBAT0U) as usize;
                self.ibat[k / 2][k % 2]
            }
            536..=543 => {
                let k = (n - spr::DBAT0U) as usize;
                self.dbat[k / 2][k % 2]
            }
            spr::HID0 => self.hid0,
            spr::HID1 => self.hid1,
            spr::L2CR => self.l2cr,
            _ => self.spr_misc[(n & 0x3FF) as usize],
        }
    }

    /// Write an SPR by number.
    pub fn write_spr(&mut self, n: u32, v: u32) {
        if self.model == CpuModel::Ppc601 {
            match n {
                spr::RTCU_W => {
                    self.tb = u64::from(v) * RTC_601_HZ + self.tb % RTC_601_HZ;
                    return;
                }
                spr::RTCL_W => {
                    let ticks = (u64::from(v & 0x3FFF_FF80) / 128).min(RTC_601_HZ - 1);
                    self.tb = self.tb / RTC_601_HZ * RTC_601_HZ + ticks;
                    return;
                }
                528..=535 => {
                    let k = (n - spr::IBAT0U) as usize;
                    let before = self.ibat[k / 2];
                    self.ibat[k / 2][k % 2] = v;
                    self.bat_601_written(before, self.ibat[k / 2]);
                    return;
                }
                // (The 601 has no data BATs.)
                536..=543 => return,
                _ => {}
            }
        }
        match n {
            spr::XER => self.xer = v,
            spr::LR => self.lr = v,
            spr::CTR => self.ctr = v,
            spr::DSISR => self.dsisr = v,
            spr::DAR => self.dar = v,
            spr::DEC => {
                // The decrementer interrupt is requested when the
                // register's top bit goes from 0 to 1: by counting through
                // zero, and also by software writing such a value (a
                // kernel whose timer deadline has already passed writes a
                // negative count and expects the interrupt at once).
                // (The 601's has no low seven bits.)
                if self.dec & 0x8000_0000 == 0 && v & 0x8000_0000 != 0 {
                    self.dec_pending = true;
                }
                self.dec = v & !(self.dec_step() - 1);
            }
            spr::SDR1 => {
                let old = std::mem::replace(&mut self.sdr1, v);
                self.mapping_written(old, v, Mapping::Sdr1);
            }
            spr::SRR0 => self.srr0 = v,
            spr::SRR1 => self.srr1 = v,
            spr::TBL_W => self.tb = (self.tb & !0xFFFF_FFFF) | u64::from(v),
            spr::TBU_W => self.tb = (self.tb & 0xFFFF_FFFF) | u64::from(v) << 32,
            272..=275 => self.sprg[(n - spr::SPRG0) as usize] = v,
            spr::PVR => {}
            spr::VRSAVE => self.vrsave = v,
            528..=535 => {
                let k = (n - spr::IBAT0U) as usize;
                let before = self.ibat[k / 2];
                self.ibat[k / 2][k % 2] = v;
                self.bat_written(before, self.ibat[k / 2], false);
            }
            536..=543 => {
                let k = (n - spr::DBAT0U) as usize;
                let before = self.dbat[k / 2];
                self.dbat[k / 2][k % 2] = v;
                self.bat_written(before, self.dbat[k / 2], true);
            }
            spr::HID0 => self.hid0 = v,
            // The 7400's PLL configuration (HID1 bits 31-28) is set by the
            // board's straps; software cannot change it (firmware reads it
            // to work out the processor clock). The 750 keeps what is
            // written.
            spr::HID1 => {
                self.hid1 = match self.model {
                    CpuModel::Ppc7400 => (v & 0x0FFF_FFFF) | (self.hid1 & 0xF000_0000),
                    CpuModel::Ppc750 | CpuModel::Ppc604 | CpuModel::Ppc601 => v,
                }
            }
            spr::L2CR => {
                // The 7400's global invalidate (L2I, bit 10) and hardware
                // flush (L2HWF, bit 20) finish at once and read back clear,
                // as does invalidate-in-progress (L2IP, bit 31): its boot
                // ROM polls them. The 750 keeps what was written.
                self.l2cr = match self.model {
                    CpuModel::Ppc7400 => v & !(0x0020_0000 | 0x0000_0800 | 1),
                    CpuModel::Ppc750 | CpuModel::Ppc604 | CpuModel::Ppc601 => v,
                };
            }
            // The 7400's L1 data cache hardware flush (MSSCR0[DL1HWF], bit
            // 8: 0x0080_0000) is done at once and reads back clear (no data
            // cache is modelled). The Mac OS 9.2.2 sets it at Shut Down and
            // Restart, with interrupts off, and polls it before it asks the
            // PMU for the power-off: kept set, the machine hung on a black
            // screen. The 750 has no MSSCR0.
            spr::MSSCR0 if self.model == CpuModel::Ppc7400 => {
                self.spr_misc[n as usize] = v & !0x0080_0000;
            }
            _ => self.spr_misc[(n & 0x3FF) as usize] = v,
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_601;
#[cfg(test)]
mod tests_altivec;
