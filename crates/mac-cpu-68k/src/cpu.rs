//! CPU state, status register handling, exceptions and instruction dispatch.

use crate::bus::Bus;
use crate::regs::{self, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exception {
    BusError {
        addr: u32,
        write: bool,
        /// The faulting access was an instruction (program-space) fetch.
        program: bool,
    },
    AddressError {
        addr: u32,
        write: bool,
        /// The faulting access was an instruction (program-space) fetch.
        program: bool,
    },
    IllegalInstruction,
    ZeroDivide,
    Chk,
    TrapV,
    PrivilegeViolation,
    Trace,
    LineA,
    LineF,
    Trap(u8),
    /// Autovectored interrupt level 1..=7.
    Interrupt(u8),
}

impl Exception {
    /// Base exception-processing time in cycles.
    pub const fn cycles(self) -> u32 {
        match self {
            Exception::BusError { .. } | Exception::AddressError { .. } => 50,
            Exception::ZeroDivide => 38,
            Exception::Chk => 38,
            Exception::Interrupt(_) => 44,
            _ => 34,
        }
    }

    pub const fn vector(self) -> u32 {
        match self {
            Exception::BusError { .. } => 2,
            Exception::AddressError { .. } => 3,
            Exception::IllegalInstruction => 4,
            Exception::ZeroDivide => 5,
            Exception::Chk => 6,
            Exception::TrapV => 7,
            Exception::PrivilegeViolation => 8,
            Exception::Trace => 9,
            Exception::LineA => 10,
            Exception::LineF => 11,
            Exception::Trap(n) => 32 + (n & 0xF) as u32,
            Exception::Interrupt(l) => 24 + (l & 7) as u32,
        }
    }
}

/// The processor family. The 68000 behaviour (and timing) is the default and
/// is what the SingleStepTests suite checks; the 68020/68030 add the
/// extended instruction set, addressing modes, control registers and
/// exception frames (see `ext020`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Variant {
    #[default]
    M68000,
    M68020,
    M68030,
    /// 68040: the 68030's instruction set plus MOVE16, CINV, CPUSH, PFLUSH
    /// and PTEST, a built-in FPU subset, the three-level MMU (`mmu040`) and
    /// format-7 access-error frames.
    M68040,
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Cpu {
    /// Processor family; leave at the default for a 68000.
    pub variant: Variant,
    /// Vector base register (68020 and up).
    pub vbr: u32,
    /// Source / destination function code registers (68020 and up).
    pub sfc: u8,
    pub dfc: u8,
    /// Cache control and cache address registers (stored; nothing is cached).
    pub cacr: u32,
    pub caar: u32,
    /// USP, ISP and MSP of a 68020/030 (the active one is mirrored in `a[7]`).
    pub(crate) stacks: [u32; 3],
    /// The 68881/68882 coprocessor (F-line, coprocessor id 1).
    pub fpu: crate::fpu::Fpu,
    /// The 68030's paged MMU (PMOVE, PTEST, ...; `mmu.rs`).
    pub mmu: crate::mmu::Mmu,
    pub d: [u32; 8],
    /// `a[7]` is the *active* stack pointer (USP or SSP depending on SR.S).
    pub a: [u32; 8],
    pub pc: u32,
    sr: u16,
    /// The stack pointer of the mode that is not currently active.
    inactive_sp: u32,
    pub halted: bool,
    pub stopped: bool,
    pub cycles: u64,
    /// Opcode word of the instruction being executed.
    pub ir: u16,
    /// Extra cycles accrued before an exception was raised mid-instruction.
    pub pending: u32,
    /// Address of the current instruction's opcode word.
    pub start_pc: u32,
    /// PC value to stack if an address error occurs now (it depends on how
    /// far the microcode had progressed through the instruction).
    pub ae_pc: u32,
    /// Bus/idle time accumulated so far in this instruction, used to time
    /// an address-error exception raised part-way through.
    pub acc: u32,
    /// Post-increment that is rolled back if the long access it belongs to
    /// faults on its first word.
    pub(crate) postinc_undo: Option<(u8, u32, bool)>,
    /// The operand being accessed is PC-relative (program-space function code).
    pub(crate) ea_program: bool,
    /// Current interrupt priority level on the IPL pins (0..=7).
    ipl: u8,
    /// Level 7 is edge-triggered: set when IPL rises into 7, cleared when
    /// that interrupt is taken or the line drops below 7.
    nmi_edge: bool,
    /// Trace exceptions (SR.T) are ignored when false. The SingleStepTests
    /// suite was generated without tracing, so its harness turns this off.
    pub trace_disabled: bool,
    /// The two instruction words a 68030 had already fetched when a PMOVE
    /// changed the translation: (logical address, physical address under
    /// the old translation). The next instruction is fetched from there,
    /// not through the new tables (the Classic II's ROM turns translation
    /// on and jumps away in the instruction after, from an address the new
    /// tables do not map). Only lives for that instruction, so not in save
    /// states.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) prefetch: [Option<(u32, u32)>; 2],
}

impl Cpu {
    pub fn new() -> Self {
        Cpu {
            sr: regs::S | regs::INT_MASK,
            ..Cpu::default()
        }
    }

    /// A CPU of the given family, in reset state.
    pub fn with_variant(variant: Variant) -> Self {
        Cpu {
            variant,
            mmu: if variant == Variant::M68040 {
                crate::mmu::Mmu::for_040()
            } else {
                crate::mmu::Mmu::default()
            },
            ..Cpu::new()
        }
    }

    /// 68040 (integer unit, MMU, caches; the FPU is `fpu`).
    pub const fn is_040(&self) -> bool {
        matches!(self.variant, Variant::M68040)
    }

    /// 68020 or 68030.
    pub const fn is_020(&self) -> bool {
        !matches!(self.variant, Variant::M68000)
    }

    /// Which of USP (0), ISP (1), MSP (2) `sr` selects (68020 and up).
    const fn stack_sel(sr: u16) -> usize {
        if sr & regs::S == 0 {
            0
        } else if sr & regs::M != 0 {
            2
        } else {
            1
        }
    }

    fn get_stack(&self, idx: usize) -> u32 {
        if Self::stack_sel(self.sr) == idx {
            self.a[7]
        } else {
            self.stacks[idx]
        }
    }

    fn put_stack(&mut self, idx: usize, v: u32) {
        if Self::stack_sel(self.sr) == idx {
            self.a[7] = v;
        } else {
            self.stacks[idx] = v;
        }
    }

    /// The interrupt and master stack pointers (68020 and up).
    pub fn isp(&self) -> u32 {
        self.get_stack(1)
    }

    pub fn msp(&self) -> u32 {
        self.get_stack(2)
    }

    pub fn set_isp(&mut self, v: u32) {
        self.put_stack(1, v);
    }

    pub fn set_msp(&mut self, v: u32) {
        self.put_stack(2, v);
    }

    /// Hardware reset: supervisor mode, IPL 7, SSP/PC from vectors 0 and 1.
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        // A reset keeps the processor family and whether an FPU is fitted.
        let (variant, fpu_present) = (self.variant, self.fpu.present);
        *self = Cpu::with_variant(variant);
        if fpu_present {
            self.fpu = crate::fpu::Fpu::attached();
        }
        self.a[7] = bus.read32(0);
        self.pc = bus.read32(4);
    }

    /// Drive the IPL pins. Level 0 = none; 7 = non-maskable (edge-triggered).
    pub fn set_ipl(&mut self, level: u8) {
        let level = level & 7;
        if level == 7 && self.ipl < 7 {
            self.nmi_edge = true;
        } else if level < 7 {
            self.nmi_edge = false;
        }
        self.ipl = level;
    }

    pub const fn ipl(&self) -> u8 {
        self.ipl
    }

    /// The interrupt level to take now, if any.
    fn pending_interrupt(&self) -> Option<u8> {
        let l = self.ipl;
        if l != 0 && (l > self.int_mask() || (l == 7 && self.nmi_edge)) {
            Some(l)
        } else {
            None
        }
    }

    pub const fn sr(&self) -> u16 {
        self.sr
    }

    pub const fn ccr(&self) -> u8 {
        (self.sr & regs::CCR_MASK) as u8
    }

    pub const fn supervisor(&self) -> bool {
        self.sr & regs::S != 0
    }

    pub const fn int_mask(&self) -> u8 {
        ((self.sr & regs::INT_MASK) >> 8) as u8
    }

    /// Write the full SR, swapping stack pointers if the S bit changes.
    pub fn set_sr(&mut self, new: u16) {
        if self.is_020() {
            let new = new & regs::SR_VALID_020;
            let (old_sel, new_sel) = (Self::stack_sel(self.sr), Self::stack_sel(new));
            if old_sel != new_sel {
                self.stacks[old_sel] = self.a[7];
                self.a[7] = self.stacks[new_sel];
            }
            self.sr = new;
            return;
        }
        let new = new & regs::SR_VALID;
        if (self.sr ^ new) & regs::S != 0 {
            core::mem::swap(&mut self.a[7], &mut self.inactive_sp);
        }
        self.sr = new;
    }

    pub fn set_ccr(&mut self, ccr: u8) {
        self.sr = (self.sr & !regs::CCR_MASK) | (u16::from(ccr) & regs::CCR_MASK);
    }

    pub fn usp(&self) -> u32 {
        if self.is_020() {
            return self.get_stack(0);
        }
        if self.supervisor() {
            self.inactive_sp
        } else {
            self.a[7]
        }
    }

    pub fn ssp(&self) -> u32 {
        if self.is_020() {
            return self.get_stack(if self.sr & regs::M != 0 { 2 } else { 1 });
        }
        if self.supervisor() {
            self.a[7]
        } else {
            self.inactive_sp
        }
    }

    pub fn set_usp(&mut self, v: u32) {
        if self.is_020() {
            return self.put_stack(0, v);
        }
        if self.supervisor() {
            self.inactive_sp = v
        } else {
            self.a[7] = v
        }
    }

    pub fn set_ssp(&mut self, v: u32) {
        if self.is_020() {
            return self.put_stack(if self.sr & regs::M != 0 { 2 } else { 1 }, v);
        }
        if self.supervisor() {
            self.a[7] = v
        } else {
            self.inactive_sp = v
        }
    }

    pub fn flag(&self, bit: u16) -> bool {
        self.sr & bit != 0
    }

    pub fn set_flag(&mut self, bit: u16, on: bool) {
        if on {
            self.sr |= bit
        } else {
            self.sr &= !bit
        }
    }

    /// N and Z from `val` at `size`; V and C cleared; X untouched.
    pub fn set_logic_flags(&mut self, size: Size, val: u32) {
        let val = val & size.mask();
        self.sr &= !(regs::N | regs::Z | regs::V | regs::C);
        if val == 0 {
            self.sr |= regs::Z;
        }
        if val & size.msb() != 0 {
            self.sr |= regs::N;
        }
    }

    /// Physical address of a supervisor data access made while taking an
    /// exception (frame stacking, vector fetch). With the PMMU on the
    /// address goes through the translation tables; a failed translation
    /// falls back to the untranslated address (a real double fault would
    /// halt the processor).
    pub(crate) fn sys_phys<B: Bus>(&mut self, bus: &mut B, addr: u32, write: bool) -> u32 {
        if self.mmu.active {
            self.mmu.translate(bus, addr, 5, write).unwrap_or(addr)
        } else {
            addr
        }
    }

    pub(crate) fn xpush16<B: Bus>(&mut self, bus: &mut B, v: u16) {
        self.a[7] = self.a[7].wrapping_sub(2);
        let pa = self.sys_phys(bus, self.a[7], true);
        bus.write16(pa, v);
    }

    pub(crate) fn xpush32<B: Bus>(&mut self, bus: &mut B, v: u32) {
        self.a[7] = self.a[7].wrapping_sub(4);
        let pa = self.sys_phys(bus, self.a[7], true);
        bus.write32(pa, v);
    }

    /// Enter an exception: stack the frame in supervisor mode and load PC
    /// from the vector table. `ir` is the first word of the faulting
    /// instruction (only used by group-0 frames).
    pub fn process_exception<B: Bus>(&mut self, bus: &mut B, exc: Exception, ir: u16) {
        if self.is_020() {
            return self.process_exception_020(bus, exc);
        }
        let old_sr = self.sr;
        self.set_sr((old_sr | regs::S) & !regs::T);
        if let Exception::Interrupt(level) = exc {
            self.set_sr((self.sr & !regs::INT_MASK) | (u16::from(level & 7) << 8));
        }
        let stacked_pc = if matches!(
            exc,
            Exception::AddressError { .. } | Exception::BusError { .. }
        ) {
            self.ae_pc
        } else {
            self.pc
        };
        self.xpush32(bus, stacked_pc);
        self.xpush16(bus, old_sr);
        if let Exception::BusError {
            addr,
            write,
            program,
        }
        | Exception::AddressError {
            addr,
            write,
            program,
        } = exc
        {
            self.xpush16(bus, ir);
            self.xpush32(bus, addr);
            let fc = (if old_sr & regs::S != 0 { 4 } else { 0 }) | if program { 2 } else { 1 };
            self.xpush16(bus, (ir & 0xFFE0) | fc | if write { 0 } else { 0x10 });
        }
        self.pc = bus.read32(exc.vector() * 4);
        self.stopped = false;
    }

    /// Execute one instruction (or enter one exception). Returns cycles
    /// consumed.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> u32 {
        if self.halted {
            return 4;
        }
        if let Some(level) = self.pending_interrupt() {
            if level == 7 {
                self.nmi_edge = false;
            }
            // Exceptions begin from a clean per-instruction state.
            self.ir = 0;
            self.start_pc = self.pc;
            self.process_exception(bus, Exception::Interrupt(level), 0);
            let c = Exception::Interrupt(level).cycles();
            self.cycles += u64::from(c);
            return c;
        }
        if self.stopped {
            return 4;
        }
        let trace = self.sr & regs::T != 0 && !self.trace_disabled;
        let start_pc = self.pc;
        self.start_pc = start_pc;
        self.ae_pc = start_pc.wrapping_add(2);
        self.acc = 0;
        self.postinc_undo = None;
        self.ea_program = false;
        self.pending = 0;
        self.ir = 0;
        // A 68020/030 bus error is restartable: the registers go back to
        // their values at the start of the instruction and the frame points
        // at it, so the RTE after the handler (a page fault, say) re-runs it.
        let snapshot = self
            .is_020()
            .then_some((self.d, self.a, self.sr, self.stacks));
        let result = match self.fetch16(bus) {
            Ok(ir) => {
                self.ir = ir;
                self.execute(bus, ir)
            }
            Err(e) => Err(e),
        };
        if let (Err(Exception::BusError { .. }), Some((d, a, sr, stacks))) = (&result, snapshot) {
            self.d = d;
            self.a = a;
            self.sr = sr;
            self.stacks = stacks;
            self.pc = start_pc;
        }
        let result_was_exception = result.is_err();
        let cycles = match result {
            Ok(c) => c,
            Err(exc) => {
                // Illegal/line-A/F/privilege report the faulting PC.
                if matches!(
                    exc,
                    Exception::IllegalInstruction
                        | Exception::LineA
                        | Exception::LineF
                        | Exception::PrivilegeViolation
                ) {
                    self.pc = start_pc;
                }
                let cycles = if matches!(
                    exc,
                    Exception::AddressError { .. } | Exception::BusError { .. }
                ) {
                    58 + self.acc
                } else {
                    exc.cycles() + self.pending
                };
                self.process_exception(bus, exc, self.ir);
                cycles
            }
        };
        // Trace: taken after an instruction that started with T set. Any
        // interrupt that became pending is then serviced before the trace
        // handler's first instruction (interrupt frame stacks on top).
        let mut cycles = cycles;
        if trace && !self.halted && !result_was_exception {
            self.process_exception(bus, Exception::Trace, self.ir);
            cycles += Exception::Trace.cycles();
        }
        self.cycles += u64::from(cycles);
        cycles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ea::Ea;
    use std::vec::Vec;

    struct Ram(Vec<u8>);

    impl Bus for Ram {
        fn read8(&mut self, a: u32) -> u8 {
            self.0[a as usize]
        }
        fn read16(&mut self, a: u32) -> u16 {
            u16::from_be_bytes([self.0[a as usize], self.0[a as usize + 1]])
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.0[a as usize] = v;
        }
        fn write16(&mut self, a: u32, v: u16) {
            self.0[a as usize..a as usize + 2].copy_from_slice(&v.to_be_bytes());
        }
    }

    fn ram() -> Ram {
        Ram(std::vec![0; 0x10000])
    }

    #[test]
    fn reset_loads_vectors() {
        let mut bus = ram();
        bus.write32(0, 0x8000);
        bus.write32(4, 0x400);
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        assert_eq!((cpu.a[7], cpu.pc), (0x8000, 0x400));
        assert!(cpu.supervisor());
        assert_eq!(cpu.int_mask(), 7);
    }

    #[test]
    fn sr_mode_switch_swaps_stacks() {
        let mut cpu = Cpu::new();
        cpu.a[7] = 0x1000; // SSP
        cpu.set_usp(0x2000);
        cpu.set_sr(0x0000); // drop to user
        assert_eq!(cpu.a[7], 0x2000);
        assert_eq!(cpu.ssp(), 0x1000);
        cpu.set_sr(regs::S);
        assert_eq!(cpu.a[7], 0x1000);
        assert_eq!(cpu.usp(), 0x2000);
    }

    #[test]
    fn moveq_and_flags() {
        let mut bus = ram();
        bus.write16(0x100, 0x70FF); // MOVEQ #-1,D0
        let mut cpu = Cpu::new();
        cpu.pc = 0x100;
        cpu.step(&mut bus);
        assert_eq!(cpu.d[0], 0xFFFF_FFFF);
        assert!(cpu.flag(regs::N) && !cpu.flag(regs::Z));
    }

    #[test]
    fn move_word_ea_modes() {
        let mut bus = ram();
        // MOVE.W #$1234,(A0)+ ; MOVE.W -(A0),D1
        bus.write16(0x100, 0x30FC);
        bus.write16(0x102, 0x1234);
        bus.write16(0x104, 0x3220);
        let mut cpu = Cpu::new();
        cpu.pc = 0x100;
        cpu.a[0] = 0x2000;
        cpu.step(&mut bus);
        assert_eq!(bus.read16(0x2000), 0x1234);
        assert_eq!(cpu.a[0], 0x2002);
        cpu.step(&mut bus);
        assert_eq!(cpu.a[0], 0x2000);
        assert_eq!(cpu.d[1], 0x1234);
    }

    #[test]
    fn byte_postinc_on_a7_steps_two() {
        let mut bus = ram();
        let mut cpu = Cpu::new();
        cpu.a[7] = 0x3000;
        let ea = cpu.decode_ea(&mut bus, 3, 7, Size::Byte).unwrap();
        assert_eq!(ea, Ea::Mem(0x3000));
        assert_eq!(cpu.a[7], 0x3002);
    }

    #[test]
    fn indexed_and_pc_relative() {
        let mut bus = ram();
        let mut cpu = Cpu::new();
        cpu.a[1] = 0x1000;
        cpu.d[2] = 0xFFFF_0004; // .W index -> +4
        cpu.pc = 0x200;
        bus.write16(0x200, 0x2008); // D2.W, disp 8
        assert_eq!(
            cpu.decode_ea(&mut bus, 6, 1, Size::Word).unwrap(),
            Ea::Mem(0x100C)
        );
        cpu.pc = 0x300;
        bus.write16(0x300, 0x0010);
        assert_eq!(
            cpu.decode_ea(&mut bus, 7, 2, Size::Word).unwrap(),
            Ea::Mem(0x310)
        );
    }

    #[test]
    fn illegal_instruction_vectors() {
        let mut bus = ram();
        bus.write32(4 * 4, 0x500);
        bus.write16(0x100, 0x4AFC); // ILLEGAL
        let mut cpu = Cpu::new();
        cpu.pc = 0x100;
        cpu.set_sr(0);
        cpu.set_ssp(0x9000);
        cpu.step(&mut bus);
        assert_eq!(cpu.pc, 0x500);
        assert!(cpu.supervisor());
        assert_eq!(bus.read32(0x9000 - 4), 0x100);
    }

    #[test]
    fn odd_word_access_raises_address_error() {
        let mut bus = ram();
        let mut cpu = Cpu::new();
        assert_eq!(
            cpu.read_mem(&mut bus, 0x101, Size::Word),
            Err(Exception::AddressError {
                addr: 0x101,
                write: false,
                program: false
            })
        );
    }

    #[test]
    fn interrupt_is_taken_when_above_mask() {
        let mut bus = ram();
        bus.write32(25 * 4, 0x500); // level-1 autovector
        bus.write16(0x100, 0x4E71);
        let mut cpu = Cpu::new();
        cpu.pc = 0x100;
        cpu.set_sr(0x2000); // supervisor, mask 0
        cpu.a[7] = 0x9000;
        cpu.set_ipl(1);
        assert_eq!(cpu.step(&mut bus), 44);
        assert_eq!(cpu.pc, 0x500);
        assert_eq!(cpu.int_mask(), 1);
        assert_eq!(bus.read32(0x9000 - 4), 0x100); // stacked PC = next instr
        assert_eq!(bus.read16(0x9000 - 6), 0x2000);
    }

    #[test]
    fn masked_interrupt_waits_and_stop_wakes() {
        let mut bus = ram();
        bus.write32(26 * 4, 0x600); // level 2
        bus.write16(0x100, 0x4E72); // STOP #$2000
        bus.write16(0x102, 0x2000);
        let mut cpu = Cpu::new();
        cpu.pc = 0x100;
        cpu.set_sr(0x2200); // mask 2
        cpu.a[7] = 0x9000;
        cpu.set_ipl(2);
        cpu.step(&mut bus); // STOP executes (interrupt masked)... sets SR=$2000
        assert!(cpu.stopped);
        assert_eq!(cpu.int_mask(), 0);
        assert_eq!(cpu.step(&mut bus), 44); // now level 2 > mask 0: wakes
        assert!(!cpu.stopped);
        assert_eq!(cpu.pc, 0x600);
    }

    #[test]
    fn level7_is_edge_triggered() {
        let mut bus = ram();
        bus.write32(31 * 4, 0x700);
        bus.write16(0x700, 0x4E71);
        bus.write16(0x702, 0x4E71);
        let mut cpu = Cpu::new(); // mask 7
        cpu.pc = 0x100;
        cpu.a[7] = 0x9000;
        cpu.set_ipl(7);
        cpu.step(&mut bus);
        assert_eq!(cpu.pc, 0x700);
        cpu.step(&mut bus); // line still high, mask is 7: not retaken
        assert_eq!(cpu.pc, 0x702);
    }

    #[test]
    fn trace_exception_after_instruction() {
        let mut bus = ram();
        bus.write32(9 * 4, 0x800);
        bus.write16(0x100, 0x4E71);
        let mut cpu = Cpu::new();
        cpu.pc = 0x100;
        cpu.set_sr(0xA000); // T + S
        cpu.a[7] = 0x9000;
        assert_eq!(cpu.step(&mut bus), 4 + 34);
        assert_eq!(cpu.pc, 0x800);
        assert_eq!(cpu.sr() & regs::T, 0);
        assert_eq!(bus.read32(0x9000 - 4), 0x102);
        assert_eq!(bus.read16(0x9000 - 6), 0xA000);
    }

    struct FaultRam {
        ram: Ram,
        fault: bool,
    }

    impl Bus for FaultRam {
        fn read8(&mut self, a: u32) -> u8 {
            self.fault |= a >= 0x8000;
            self.ram.read8(a & 0xFFFF)
        }
        fn read16(&mut self, a: u32) -> u16 {
            self.fault |= a >= 0x8000;
            self.ram.read16(a & 0xFFFF)
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.fault |= a >= 0x8000;
            self.ram.write8(a & 0xFFFF, v);
        }
        fn write16(&mut self, a: u32, v: u16) {
            self.fault |= a >= 0x8000;
            self.ram.write16(a & 0xFFFF, v);
        }
        fn take_bus_error(&mut self) -> bool {
            core::mem::take(&mut self.fault)
        }
    }

    #[test]
    fn unmapped_access_raises_bus_error() {
        let mut bus = FaultRam {
            ram: ram(),
            fault: false,
        };
        bus.ram.write32(2 * 4, 0x400);
        bus.ram.write16(0x100, 0x3039); // MOVE.W $9000.L,D0
        bus.ram.write32(0x102, 0x9000);
        let mut cpu = Cpu::new();
        cpu.pc = 0x100;
        cpu.a[7] = 0x2000;
        cpu.step(&mut bus);
        assert_eq!(cpu.pc, 0x400);
        // Group-0 frame is 14 bytes; the access address is at SP+2.
        assert_eq!(cpu.a[7], 0x2000 - 14);
        assert_eq!(bus.ram.read32(0x2000 - 14 + 2), 0x9000);
    }
}
