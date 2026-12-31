//! Instruction decode and execution, with 68000 timing.
//!
//! Every handler returns the instruction's cycle count. Cycle formulas follow
//! the M68000 User's Manual timing tables: a base per instruction plus an
//! effective-address time from [`ea_time`].

use crate::bus::Bus;
use crate::cpu::{Cpu, Exception};
use crate::ea::Ea;
use crate::regs::{self, Size};

type R = Result<u32, Exception>;

// Addressing-mode classes (bit set per mode) used for validity checks.
const DN: u16 = 1;
const AN: u16 = 2;
const IND: u16 = 4;
const POST: u16 = 8;
const PRE: u16 = 0x10;
const D16: u16 = 0x20;
const IDX: u16 = 0x40;
const ABSW: u16 = 0x80;
const ABSL: u16 = 0x100;
const PCD: u16 = 0x200;
const PCI: u16 = 0x400;
const IMM: u16 = 0x800;
const ALL: u16 = 0xFFF;
pub(crate) const DATA: u16 = ALL & !AN;
pub(crate) const CTRL: u16 = IND | D16 | IDX | ABSW | ABSL | PCD | PCI;
const ALT: u16 = ALL & !(PCD | PCI | IMM);
pub(crate) const DATA_ALT: u16 = ALT & !AN;
pub(crate) const MEM_ALT: u16 = DATA_ALT & !DN;
pub(crate) const CTRL_ALT: u16 = CTRL & !(PCD | PCI);

const fn ea_class(mode: u8, reg: u8) -> u16 {
    match mode {
        0 => DN,
        1 => AN,
        2 => IND,
        3 => POST,
        4 => PRE,
        5 => D16,
        6 => IDX,
        _ => match reg {
            0 => ABSW,
            1 => ABSL,
            2 => PCD,
            3 => PCI,
            4 => IMM,
            _ => 0,
        },
    }
}

pub(crate) fn check(mode: u8, reg: u8, mask: u16) -> Result<(), Exception> {
    if ea_class(mode, reg) & mask != 0 {
        Ok(())
    } else {
        Err(Exception::IllegalInstruction)
    }
}

/// Effective-address calculation time (byte/word vs long).
const fn ea_time(mode: u8, reg: u8, long: bool) -> u32 {
    let (w, l) = match mode {
        0 | 1 => (0, 0),
        2 | 3 => (4, 8),
        4 => (6, 10),
        5 => (8, 12),
        6 => (10, 14),
        _ => match reg {
            0 | 2 => (8, 12),
            1 => (12, 16),
            3 => (10, 14),
            _ => (4, 8),
        },
    };
    if long {
        l
    } else {
        w
    }
}

const fn is_long(size: Size) -> bool {
    matches!(size, Size::Long)
}

fn size_of(ir: u16) -> Result<Size, Exception> {
    Size::from_bits((ir >> 6) & 3).ok_or(Exception::IllegalInstruction)
}

impl Cpu {
    pub(crate) fn execute<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        if self.is_020() {
            if let Some(r) = self.execute_020(bus, ir) {
                return r;
            }
        }
        match ir >> 12 {
            0x0 => self.grp0(bus, ir),
            0x1..=0x3 => self.op_move(bus, ir),
            0x4 => self.grp4(bus, ir),
            0x5 => self.grp5(bus, ir),
            0x6 => self.op_bcc(bus, ir),
            0x7 => {
                if ir & 0x100 != 0 {
                    return Err(Exception::IllegalInstruction);
                }
                let v = ir as u8 as i8 as i32 as u32;
                self.d[usize::from((ir >> 9) & 7)] = v;
                self.set_logic_flags(Size::Long, v);
                Ok(4)
            }
            0x8 => self.grp8(bus, ir),
            0x9 => self.addsub(bus, ir, true),
            0xA => Err(Exception::LineA),
            0xB => self.grp_b(bus, ir),
            0xC => self.grp_c(bus, ir),
            0xD => self.addsub(bus, ir, false),
            0xE => self.grp_e(bus, ir),
            _ => self.line_f(bus, ir),
        }
    }

    pub(crate) fn privileged(&self) -> Result<(), Exception> {
        if self.supervisor() {
            Ok(())
        } else {
            Err(Exception::PrivilegeViolation)
        }
    }

    // ----- flag helpers ---------------------------------------------------

    pub(crate) fn set_nz(&mut self, size: Size, res: u32) {
        let r = res & size.mask();
        self.set_flag(regs::N, r & size.msb() != 0);
        self.set_flag(regs::Z, r == 0);
    }

    /// dst + src + carry-in. `extended` keeps Z sticky (ADDX).
    fn alu_add(&mut self, size: Size, src: u32, dst: u32, cin: u32, extended: bool) -> u32 {
        let m = u64::from(size.mask());
        let (s, d) = (u64::from(src) & m, u64::from(dst) & m);
        let full = s + d + u64::from(cin);
        let res = (full & m) as u32;
        let c = full > m;
        let v = ((src ^ res) & (dst ^ res) & size.msb()) != 0;
        self.set_flag(regs::C, c);
        self.set_flag(regs::X, c);
        self.set_flag(regs::V, v);
        self.set_flag(regs::N, res & size.msb() != 0);
        if extended {
            if res != 0 {
                self.set_flag(regs::Z, false);
            }
        } else {
            self.set_flag(regs::Z, res == 0);
        }
        res
    }

    /// dst - src - borrow-in. `update_x` false for CMP.
    pub(crate) fn alu_sub(
        &mut self,
        size: Size,
        src: u32,
        dst: u32,
        bin: u32,
        extended: bool,
        update_x: bool,
    ) -> u32 {
        let m = u64::from(size.mask());
        let (s, d) = (u64::from(src) & m, u64::from(dst) & m);
        let res = (d.wrapping_sub(s).wrapping_sub(u64::from(bin)) & m) as u32;
        let c = s + u64::from(bin) > d;
        let v = ((src ^ dst) & (res ^ dst) & size.msb()) != 0;
        self.set_flag(regs::C, c);
        if update_x {
            self.set_flag(regs::X, c);
        }
        self.set_flag(regs::V, v);
        self.set_flag(regs::N, res & size.msb() != 0);
        if extended {
            if res != 0 {
                self.set_flag(regs::Z, false);
            }
        } else {
            self.set_flag(regs::Z, res == 0);
        }
        res
    }

    fn logic_result(&mut self, size: Size, res: u32) -> u32 {
        self.set_logic_flags(size, res);
        res & size.mask()
    }

    /// Transfer control. An odd target raises an instruction-fetch address
    /// error whose stacked PC is `ae_pc`.
    pub(crate) fn jump<B: Bus>(
        &mut self,
        _bus: &mut B,
        target: u32,
        ae_pc: u32,
    ) -> Result<(), Exception> {
        self.pc = target;
        if target & 1 != 0 {
            self.ae_pc = ae_pc;
            return Err(Exception::AddressError {
                addr: target,
                write: false,
                program: true,
            });
        }
        Ok(())
    }

    pub(crate) fn push32<B: Bus>(&mut self, bus: &mut B, v: u32) -> Result<(), Exception> {
        self.a[7] = self.a[7].wrapping_sub(4);
        self.write_mem(bus, self.a[7], Size::Long, v)
    }

    pub(crate) fn pop16<B: Bus>(&mut self, bus: &mut B) -> Result<u16, Exception> {
        let v = self.read_mem(bus, self.a[7], Size::Word)? as u16;
        self.a[7] = self.a[7].wrapping_add(2);
        Ok(v)
    }

    pub(crate) fn pop32<B: Bus>(&mut self, bus: &mut B) -> Result<u32, Exception> {
        let v = self.read_mem(bus, self.a[7], Size::Long)?;
        self.a[7] = self.a[7].wrapping_add(4);
        Ok(v)
    }

    // ----- MOVE -------------------------------------------------------------

    fn op_move<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let size = match ir >> 12 {
            1 => Size::Byte,
            3 => Size::Word,
            _ => Size::Long,
        };
        let (sm, sr) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let (dm, dr) = (((ir >> 6) & 7) as u8, ((ir >> 9) & 7) as u8);
        let src_mask = if size == Size::Byte { DATA } else { ALL };
        check(sm, sr, src_mask)?;
        let long = is_long(size);
        let src = self.decode_ea(bus, sm, sr, size)?;
        let val = self.read_ea(bus, src, size)?;
        if dm == 1 {
            if size == Size::Byte {
                return Err(Exception::IllegalInstruction);
            }
            self.a[usize::from(dr)] = size.sign_extend(val);
            return Ok(4 + ea_time(sm, sr, long));
        }
        check(dm, dr, DATA_ALT)?;
        let dst = self.decode_ea(bus, dm, dr, size)?;
        if !long {
            self.set_logic_flags(size, val);
        }
        // A faulting destination write stacks a PC that depends on how many
        // extension words the source consumed, and happens earlier than the
        // generic accounting assumes for -(An) and absolute-long.
        let src_ext = match ea_class(sm, sr) {
            D16 | IDX | ABSW | PCD | PCI => 1,
            ABSL => 2,
            IMM => {
                if long {
                    2
                } else {
                    1
                }
            }
            _ => 0,
        };
        let mut ae = 4 + 2 * src_ext;
        if matches!(sm, 0 | 1) && ea_class(dm, dr) == ABSL {
            ae += 2;
        }
        self.ae_pc = self.start_pc.wrapping_add(ae);
        if long {
            // Flags are updated in stages while the destination address is
            // formed; how far that got before a faulting write depends on
            // the destination mode.
            if matches!(sm, 0 | 1) || ea_class(sm, sr) == IMM {
                match ea_class(dm, dr) {
                    IND | POST => {}
                    D16 | IDX => self.set_nz(size, val),
                    _ => self.set_logic_flags(size, val),
                }
            } else if matches!(ea_class(dm, dr), IND | POST | ABSL) {
                // The long value is evaluated one word at a time: N and Z
                // reflect only the low word when the write faults.
                self.set_logic_flags(Size::Word, val);
            } else {
                self.set_logic_flags(size, val);
            }
        }
        match ea_class(dm, dr) {
            PRE => {
                self.acc += 2;
                if !long && !self.is_020() {
                    // The next opcode is already in IR when the write happens
                    // (a 68000 prefetch quirk; the 68020 and up do not have it).
                    self.ir = bus.read16(self.pc);
                }
                if long && !self.is_020() {
                    if let Ea::Mem(addr) = dst {
                        if addr & 1 != 0 {
                            // Low word first: fault address is the old An - 2
                            // and An is left unchanged.
                            let init = addr.wrapping_add(4);
                            self.a[usize::from(dr)] = init;
                            return Err(Exception::AddressError {
                                addr: init.wrapping_sub(2),
                                write: true,
                                program: false,
                            });
                        }
                    }
                }
            }
            ABSL if !matches!(sm, 0 | 1) => self.acc -= 4,
            _ => {}
        }
        self.write_ea(bus, dst, size, val)?;
        if long {
            self.set_logic_flags(size, val);
        }
        let dt = if dm == 4 {
            ea_time(2, 0, long)
        } else {
            ea_time(dm, dr, long)
        };
        Ok(4 + ea_time(sm, sr, long) + dt)
    }

    // ----- group 0: immediate, bit ops, MOVEP --------------------------------

    fn grp0<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        if ir & 0x100 != 0 {
            if mode == 1 {
                return self.op_movep(bus, ir);
            }
            let bit = self.d[usize::from((ir >> 9) & 7)];
            return self.op_bit(bus, ir, bit, false);
        }
        match (ir >> 9) & 7 {
            4 => {
                let bit = u32::from(self.fetch16(bus)?);
                self.op_bit(bus, ir, bit, true)
            }
            7 => Err(Exception::IllegalInstruction),
            op => {
                if ir & 0x3F == 0x3C && matches!(op, 0 | 1 | 5) {
                    return self.imm_to_sr_ccr(bus, ir, op);
                }
                let size = size_of(ir)?;
                let imm = match size {
                    Size::Byte => u32::from(self.fetch16(bus)?) & 0xFF,
                    Size::Word => u32::from(self.fetch16(bus)?),
                    Size::Long => self.fetch32(bus)?,
                };
                let imm_words = if is_long(size) { 2 } else { 1 };
                // CMPI takes a PC-relative operand on the 68020 and up.
                let allowed = if op == 6 && self.is_020() {
                    DATA_ALT | PCD | PCI
                } else {
                    DATA_ALT
                };
                check(mode, reg, allowed)?;
                let ea = self.decode_ea(bus, mode, reg, size)?;
                self.acc += 4 * imm_words;
                self.ae_pc = self
                    .start_pc
                    .wrapping_add(2 + 2 * imm_words + Self::ea_ae_offset(mode, reg, size) - 2);
                let dst = self.read_ea(bus, ea, size)?;
                let long = is_long(size);
                let res = match op {
                    0 => self.logic_result(size, dst | imm),
                    1 => self.logic_result(size, dst & imm),
                    2 => self.alu_sub(size, imm, dst, 0, false, true),
                    3 => self.alu_add(size, imm, dst, 0, false),
                    5 => self.logic_result(size, dst ^ imm),
                    _ => {
                        self.alu_sub(size, imm, dst, 0, false, false);
                        dst
                    }
                };
                if op != 6 {
                    self.write_ea(bus, ea, size, res)?;
                }
                let base = if mode == 0 {
                    match (op == 6, long) {
                        (_, false) => 8,
                        (true, true) => 14,
                        (false, true) => 16,
                    }
                } else {
                    let rmw = if op == 6 { 8 } else { 12 };
                    (if long {
                        rmw + if op == 6 { 4 } else { 8 }
                    } else {
                        rmw
                    }) + ea_time(mode, reg, long)
                };
                Ok(base)
            }
        }
    }

    fn imm_to_sr_ccr<B: Bus>(&mut self, bus: &mut B, ir: u16, op: u16) -> R {
        let imm = self.fetch16(bus)?;
        let apply = |cur: u16| match op {
            0 => cur | imm,
            1 => cur & imm,
            _ => cur ^ imm,
        };
        match (ir >> 6) & 3 {
            0 => {
                let ccr = apply(self.sr() & 0xFF) & 0x1F;
                self.set_ccr(ccr as u8);
            }
            1 => {
                self.privileged()?;
                let v = apply(self.sr());
                self.set_sr(v);
            }
            _ => return Err(Exception::IllegalInstruction),
        }
        Ok(20)
    }

    fn op_bit<B: Bus>(&mut self, bus: &mut B, ir: u16, bitnum: u32, immediate: bool) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let kind = (ir >> 6) & 3; // 0 BTST, 1 BCHG, 2 BCLR, 3 BSET
        let mask = if kind == 0 {
            if immediate {
                DATA & !IMM
            } else {
                DATA
            }
        } else {
            DATA_ALT
        };
        check(mode, reg, mask)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Byte)?;
        let size = if mode == 0 { Size::Long } else { Size::Byte };
        let bit = bitnum & if mode == 0 { 31 } else { 7 };
        let val = self.read_ea(bus, ea, size)?;
        self.set_flag(regs::Z, val & (1 << bit) == 0);
        let new = match kind {
            1 => val ^ (1 << bit),
            2 => val & !(1 << bit),
            3 => val | (1 << bit),
            _ => val,
        };
        if kind != 0 {
            self.write_ea(bus, ea, size, new)?;
        }
        let ea_t = ea_time(mode, reg, false);
        Ok(match (kind, mode == 0, immediate) {
            (0, true, false) => 6,
            (0, true, true) => 10,
            (0, false, false) => {
                if ea_class(mode, reg) == IMM {
                    10
                } else {
                    4 + ea_t
                }
            }
            (0, false, true) => 8 + ea_t,
            (k, true, imm) => {
                let base = if imm { 10 } else { 6 };
                base + if k == 2 { 2 } else { 0 } + if bit > 15 { 2 } else { 0 }
            }
            (_, false, imm) => (if imm { 12 } else { 8 }) + ea_t,
        })
    }

    fn op_movep<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let dreg = usize::from((ir >> 9) & 7);
        let areg = usize::from(ir & 7);
        let long = ir & 0x40 != 0;
        let to_mem = ir & 0x80 != 0;
        let disp = self.fetch16(bus)? as i16 as i32 as u32;
        let addr = self.a[areg].wrapping_add(disp);
        let n = if long { 4 } else { 2 };
        if to_mem {
            let v = self.d[dreg];
            for i in 0..n {
                let byte = (v >> (8 * (n - 1 - i))) as u8;
                bus.write8(addr.wrapping_add(2 * i), byte);
            }
        } else {
            let mut v = 0u32;
            for i in 0..n {
                v = (v << 8) | u32::from(bus.read8(addr.wrapping_add(2 * i)));
            }
            if long {
                self.d[dreg] = v;
            } else {
                self.d[dreg] = (self.d[dreg] & 0xFFFF_0000) | v;
            }
        }
        Ok(if long { 24 } else { 16 })
    }

    // ----- group 4: miscellaneous --------------------------------------------

    fn grp4<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        if ir & 0xF1C0 == 0x41C0 {
            return self.op_lea(bus, ir);
        }
        if ir & 0xF1C0 == 0x4180 {
            return self.op_chk(bus, ir);
        }
        match ir & 0xFFC0 {
            0x40C0 => {
                check(mode, reg, DATA_ALT)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
                if mode != 0 {
                    self.read_ea(bus, ea, Size::Word)?;
                }
                let sr = u32::from(self.sr());
                self.write_ea(bus, ea, Size::Word, sr)?;
                return Ok(if mode == 0 {
                    6
                } else {
                    8 + ea_time(mode, reg, false)
                });
            }
            // MOVE from CCR (68010 and later; on a 68000 the pattern is
            // illegal): the condition codes as a word, its high byte zero.
            0x42C0 if self.is_020() => {
                check(mode, reg, DATA_ALT)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
                let ccr = u32::from(self.sr() & 0x1F);
                self.write_ea(bus, ea, Size::Word, ccr)?;
                return Ok(if mode == 0 {
                    4
                } else {
                    8 + ea_time(mode, reg, false)
                });
            }
            0x44C0 | 0x46C0 => {
                let to_sr = ir & 0x0200 != 0;
                if to_sr {
                    self.privileged()?;
                }
                check(mode, reg, DATA)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
                let v = self.read_ea(bus, ea, Size::Word)? as u16;
                if to_sr {
                    self.set_sr(v);
                } else {
                    self.set_ccr((v & 0x1F) as u8);
                }
                return Ok(12 + ea_time(mode, reg, false));
            }
            0x4800 => return self.op_nbcd(bus, mode, reg),
            0x4840 => {
                if mode == 0 {
                    let v = self.d[usize::from(reg)].rotate_left(16);
                    self.d[usize::from(reg)] = v;
                    self.set_logic_flags(Size::Long, v);
                    return Ok(4);
                }
                check(mode, reg, CTRL)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
                if let Ea::Mem(addr) = ea {
                    self.push32(bus, addr)?;
                }
                let idx = if mode == 6 || mode == 7 && reg == 3 {
                    2
                } else {
                    0
                };
                return Ok(8 + ea_time(mode, reg, false) + idx);
            }
            0x4880 | 0x48C0 if mode == 0 => {
                let long = ir & 0x40 != 0;
                let r = usize::from(reg);
                if long {
                    self.d[r] = self.d[r] as u16 as i16 as i32 as u32;
                    self.set_logic_flags(Size::Long, self.d[r]);
                } else {
                    let v = self.d[r] as u8 as i8 as i16 as u16;
                    self.d[r] = (self.d[r] & 0xFFFF_0000) | u32::from(v);
                    self.set_logic_flags(Size::Word, u32::from(v));
                }
                return Ok(4);
            }
            0x4880 | 0x48C0 | 0x4C80 | 0x4CC0 => return self.op_movem(bus, ir),
            0x4AC0 => return self.op_tas(bus, mode, reg),
            0x4E80 | 0x4EC0 => return self.op_jmp_jsr(bus, ir),
            _ => {}
        }
        match ir & 0xFF00 {
            0x4000 | 0x4200 | 0x4400 | 0x4600 | 0x4A00 => {
                let size = size_of(ir)?;
                return self.op_unary(bus, ir, size, mode, reg);
            }
            _ => {}
        }
        match ir {
            0x4E70 => {
                self.privileged()?;
                bus.reset_devices();
                Ok(132)
            }
            0x4E71 => Ok(4),
            0x4E72 => {
                self.privileged()?;
                let v = self.fetch16(bus)?;
                self.set_sr(v);
                self.stopped = true;
                Ok(4)
            }
            0x4E73 => {
                self.privileged()?;
                let sr = self.pop16(bus)?;
                let pc = self.pop32(bus)?;
                self.set_sr(sr);
                self.jump(bus, pc, self.start_pc.wrapping_add(2))?;
                Ok(20)
            }
            0x4E75 => {
                let pc = self.pop32(bus)?;
                self.jump(bus, pc, self.start_pc.wrapping_add(2))?;
                Ok(16)
            }
            0x4E76 => {
                if self.flag(regs::V) {
                    Err(Exception::TrapV)
                } else {
                    Ok(4)
                }
            }
            0x4E77 => {
                let ccr = self.pop16(bus)?;
                self.set_ccr((ccr & 0x1F) as u8);
                let pc = self.pop32(bus)?;
                self.jump(bus, pc, self.start_pc.wrapping_add(2))?;
                Ok(20)
            }
            0x4E40..=0x4E4F => Err(Exception::Trap((ir & 0xF) as u8)),
            0x4E50..=0x4E57 => {
                let disp = self.fetch16(bus)? as i16 as i32 as u32;
                let r = usize::from(reg);
                let an = self.a[r];
                self.push32(bus, an)?;
                self.a[r] = self.a[7];
                self.a[7] = self.a[7].wrapping_add(disp);
                Ok(16)
            }
            0x4E58..=0x4E5F => {
                let r = usize::from(reg);
                self.ae_pc = self.start_pc.wrapping_add(4);
                let v = self.read_mem(bus, self.a[r], Size::Long)?;
                self.a[7] = self.a[r].wrapping_add(4);
                self.a[r] = v;
                Ok(12)
            }
            0x4E60..=0x4E6F => {
                self.privileged()?;
                let r = usize::from(reg);
                if ir & 8 == 0 {
                    let v = self.a[r];
                    self.set_usp(v);
                } else {
                    self.a[r] = self.usp();
                }
                Ok(4)
            }
            _ => Err(Exception::IllegalInstruction),
        }
    }

    fn op_lea<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        check(mode, reg, CTRL)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
        if let Ea::Mem(addr) = ea {
            self.a[usize::from((ir >> 9) & 7)] = addr;
        }
        Ok(ea_time(mode, reg, false)
            + if mode == 6 || mode == 7 && reg == 3 {
                2
            } else {
                0
            })
    }

    fn op_chk<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        check(mode, reg, DATA)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
        let bound = self.read_ea(bus, ea, Size::Word)? as u16 as i16;
        let dn = self.d[usize::from((ir >> 9) & 7)] as u16 as i16;
        let t = ea_time(mode, reg, false);
        self.set_flag(regs::Z, false);
        self.set_flag(regs::V, false);
        self.set_flag(regs::C, false);
        if dn > bound {
            self.set_flag(regs::N, dn < 0);
            self.pending = t;
            return Err(Exception::Chk);
        }
        if dn < 0 {
            // The bound-minus-Dn subtraction overflowing 16 bits shortens
            // the microcode path by two cycles.
            let overflow = i32::from(bound) - i32::from(dn) > 0x7FFF;
            self.set_flag(regs::N, true);
            self.pending = if overflow { t } else { t + 2 };
            return Err(Exception::Chk);
        }
        self.set_flag(regs::N, false);
        Ok(10 + t)
    }

    fn op_unary<B: Bus>(&mut self, bus: &mut B, ir: u16, size: Size, mode: u8, reg: u8) -> R {
        let kind = ir & 0xFF00;
        // TST accepts an address register (word and long) on the 68020 and up.
        let tst_an = kind == 0x4A00 && self.is_020() && !matches!(size, Size::Byte);
        let allowed = if tst_an {
            ALL
        } else if kind == 0x4A00 {
            DATA
        } else {
            DATA_ALT
        };
        check(mode, reg, allowed)?;
        let ea = self.decode_ea(bus, mode, reg, size)?;
        let v = self.read_ea(bus, ea, size)?;
        let long = is_long(size);
        match kind {
            0x4000 => {
                let x = u32::from(self.flag(regs::X));
                let r = self.alu_sub(size, v, 0, x, true, true);
                self.write_ea(bus, ea, size, r)?;
            }
            0x4200 => {
                self.set_logic_flags(size, 0);
                self.set_flag(regs::Z, true);
                self.write_ea(bus, ea, size, 0)?;
            }
            0x4400 => {
                let r = self.alu_sub(size, v, 0, 0, false, true);
                self.write_ea(bus, ea, size, r)?;
            }
            0x4600 => {
                let r = self.logic_result(size, !v);
                self.write_ea(bus, ea, size, r)?;
            }
            _ => {
                self.set_logic_flags(size, v);
                return Ok(4 + ea_time(mode, reg, long));
            }
        }
        Ok(if mode == 0 {
            if long {
                6
            } else {
                4
            }
        } else {
            (if long { 12 } else { 8 }) + ea_time(mode, reg, long)
        })
    }

    fn op_nbcd<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8) -> R {
        check(mode, reg, DATA_ALT)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Byte)?;
        let src = self.read_ea(bus, ea, Size::Byte)?;
        let x = u32::from(self.flag(regs::X));
        let (res, carry, v) = Self::bcd_sub(src, 0, x);
        self.bcd_flags(res, carry, v);
        self.write_ea(bus, ea, Size::Byte, res)?;
        Ok(if mode == 0 {
            6
        } else {
            8 + ea_time(mode, reg, false)
        })
    }

    fn op_tas<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8) -> R {
        check(mode, reg, DATA_ALT)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Byte)?;
        let v = self.read_ea(bus, ea, Size::Byte)?;
        self.set_logic_flags(Size::Byte, v);
        self.write_ea(bus, ea, Size::Byte, v | 0x80)?;
        Ok(if mode == 0 {
            4
        } else {
            10 + ea_time(mode, reg, false)
        })
    }

    fn op_jmp_jsr<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        check(mode, reg, CTRL)?;
        let jsr = ir & 0x0040 == 0;
        let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
        let Ea::Mem(target) = ea else {
            return Err(Exception::IllegalInstruction);
        };
        let base = match ea_class(mode, reg) {
            IND => 8,
            D16 | ABSW | PCD => 10,
            ABSL => 12,
            _ => 14,
        };
        // Time already spent when an odd target is detected.
        self.acc = base - 8;
        if jsr {
            let ext = match ea_class(mode, reg) {
                D16 | IDX | ABSW | PCD | PCI => 1,
                ABSL => 2,
                _ => 0,
            };
            let ae_pc = self.start_pc.wrapping_add(2 + 2 * ext);
            if target & 1 != 0 {
                self.pc = target;
                self.ae_pc = ae_pc;
                return Err(Exception::AddressError {
                    addr: target,
                    write: false,
                    program: true,
                });
            }
            let ret = self.pc;
            self.push32(bus, ret)?;
            self.jump(bus, target, ae_pc)?;
            Ok(base + 8)
        } else {
            self.jump(bus, target, self.start_pc.wrapping_add(2))?;
            Ok(base)
        }
    }

    fn op_movem<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let to_reg = ir & 0x0400 != 0;
        let size = if ir & 0x40 != 0 {
            Size::Long
        } else {
            Size::Word
        };
        let sz = size.bytes();
        let mask = self.fetch16(bus)?;
        self.acc += 4;
        let n = mask.count_ones();
        let r = usize::from(reg);
        let ext_words = match ea_class(mode, reg) {
            D16 | IDX | ABSW | PCD | PCI => 1,
            ABSL => 2,
            _ => 0,
        };
        let movem_ae = self.start_pc.wrapping_add(6 + 2 * ext_words);
        if to_reg {
            check(mode, reg, CTRL | POST)?;
            let mut addr = if mode == 3 {
                self.a[r]
            } else {
                match self.decode_ea(bus, mode, reg, size)? {
                    Ea::Mem(a) => a,
                    _ => return Err(Exception::IllegalInstruction),
                }
            };
            self.ae_pc = movem_ae;
            for i in 0..16usize {
                if mask & (1 << i) != 0 {
                    let v = self.read_mem(bus, addr, size)?;
                    let v = size.sign_extend(v);
                    if i < 8 {
                        self.d[i] = v;
                    } else {
                        self.a[i - 8] = v;
                    }
                    addr = addr.wrapping_add(sz);
                }
            }
            if mode == 3 {
                self.a[r] = addr;
            }
            Ok(8 + ea_time(mode, reg, false) + n * sz * 2)
        } else {
            check(mode, reg, CTRL_ALT | PRE)?;
            self.ae_pc = movem_ae;
            if mode == 4 {
                let mut addr = self.a[r];
                let init = self.a[r];
                if size == Size::Long && n > 0 && init & 1 != 0 && !self.is_020() {
                    return Err(Exception::AddressError {
                        addr: init.wrapping_sub(2),
                        write: true,
                        program: false,
                    });
                }
                for i in 0..16usize {
                    if mask & (1 << i) != 0 {
                        let ri = 15 - i;
                        let v = if ri == 8 + r {
                            init
                        } else if ri < 8 {
                            self.d[ri]
                        } else {
                            self.a[ri - 8]
                        };
                        addr = addr.wrapping_sub(sz);
                        self.write_mem(bus, addr, size, v)?;
                    }
                }
                self.a[r] = addr;
                Ok(8 + n * sz * 2)
            } else {
                let mut addr = match self.decode_ea(bus, mode, reg, size)? {
                    Ea::Mem(a) => a,
                    _ => return Err(Exception::IllegalInstruction),
                };
                self.ae_pc = movem_ae;
                for i in 0..16usize {
                    if mask & (1 << i) != 0 {
                        let v = if i < 8 { self.d[i] } else { self.a[i - 8] };
                        self.write_mem(bus, addr, size, v)?;
                        addr = addr.wrapping_add(sz);
                    }
                }
                Ok(4 + ea_time(mode, reg, false) + n * sz * 2)
            }
        }
    }

    // ----- group 5: ADDQ/SUBQ/Scc/DBcc ----------------------------------------

    fn grp5<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let cc = ((ir >> 8) & 0xF) as u8;
        if (ir >> 6) & 3 == 3 {
            if mode == 1 {
                // DBcc
                let disp = self.fetch16(bus)? as i16 as i32 as u32;
                if regs::condition(cc, self.sr()) {
                    return Ok(12);
                }
                let r = usize::from(reg);
                let cnt = (self.d[r] as u16).wrapping_sub(1);
                if cnt == 0xFFFF {
                    self.d[r] = (self.d[r] & 0xFFFF_0000) | u32::from(cnt);
                    return Ok(14);
                }
                let target = self.pc.wrapping_sub(2).wrapping_add(disp);
                self.acc = 2;
                self.jump(bus, target, self.start_pc.wrapping_add(4))?;
                self.d[r] = (self.d[r] & 0xFFFF_0000) | u32::from(cnt);
                return Ok(10);
            }
            check(mode, reg, DATA_ALT)?;
            let ea = self.decode_ea(bus, mode, reg, Size::Byte)?;
            if mode != 0 {
                self.read_ea(bus, ea, Size::Byte)?;
            }
            let t = regs::condition(cc, self.sr());
            self.write_ea(bus, ea, Size::Byte, if t { 0xFF } else { 0 })?;
            return Ok(if mode == 0 {
                if t {
                    6
                } else {
                    4
                }
            } else {
                8 + ea_time(mode, reg, false)
            });
        }
        let size = size_of(ir)?;
        let mut data = u32::from((ir >> 9) & 7);
        if data == 0 {
            data = 8;
        }
        let sub = ir & 0x100 != 0;
        let long = is_long(size);
        if mode == 1 {
            if size == Size::Byte {
                return Err(Exception::IllegalInstruction);
            }
            let r = usize::from(reg);
            self.a[r] = if sub {
                self.a[r].wrapping_sub(data)
            } else {
                self.a[r].wrapping_add(data)
            };
            return Ok(8);
        }
        check(mode, reg, DATA_ALT)?;
        let ea = self.decode_ea(bus, mode, reg, size)?;
        let dst = self.read_ea(bus, ea, size)?;
        let res = if sub {
            self.alu_sub(size, data, dst, 0, false, true)
        } else {
            self.alu_add(size, data, dst, 0, false)
        };
        self.write_ea(bus, ea, size, res)?;
        Ok(if mode == 0 {
            if long {
                8
            } else {
                4
            }
        } else {
            (if long { 12 } else { 8 }) + ea_time(mode, reg, long)
        })
    }

    // ----- group 6: branches -----------------------------------------------------

    fn op_bcc<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let cc = ((ir >> 8) & 0xF) as u8;
        let base = self.pc; // address of displacement word
        let (disp, word) = match ir & 0xFF {
            0 => (self.fetch16(bus)? as i16 as i32 as u32, true),
            d => (d as u8 as i8 as i32 as u32, false),
        };
        let target = base.wrapping_add(disp);
        match cc {
            0 => {
                self.acc = 2;
                self.jump(bus, target, self.start_pc.wrapping_add(2))?;
                Ok(10)
            }
            1 => {
                let ret = self.pc;
                self.acc = 2;
                self.push32(bus, ret)?;
                self.jump(bus, target, target)?;
                Ok(18)
            }
            _ => {
                if regs::condition(cc, self.sr()) {
                    self.acc = 2;
                    self.jump(bus, target, self.start_pc.wrapping_add(2))?;
                    Ok(10)
                } else if word {
                    Ok(12)
                } else {
                    Ok(8)
                }
            }
        }
    }

    // ----- ADD/SUB family (groups 9, D) ----------------------------------------------

    fn addsub<B: Bus>(&mut self, bus: &mut B, ir: u16, sub: bool) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let dn = usize::from((ir >> 9) & 7);
        let opmode = (ir >> 6) & 7;
        if opmode == 3 || opmode == 7 {
            // ADDA/SUBA
            let size = if opmode == 3 { Size::Word } else { Size::Long };
            check(mode, reg, ALL)?;
            let ea = self.decode_ea(bus, mode, reg, size)?;
            let v = size.sign_extend(self.read_ea(bus, ea, size)?);
            self.a[dn] = if sub {
                self.a[dn].wrapping_sub(v)
            } else {
                self.a[dn].wrapping_add(v)
            };
            let t = ea_time(mode, reg, is_long(size));
            return Ok(if size == Size::Word {
                8 + t
            } else {
                6 + t
                    + if matches!(mode, 0 | 1) || ea_class(mode, reg) == IMM {
                        2
                    } else {
                        0
                    }
            });
        }
        let size = size_of(ir)?;
        let long = is_long(size);
        if opmode < 3 {
            // <ea>,Dn
            check(mode, reg, ALL)?;
            if mode == 1 && size == Size::Byte {
                return Err(Exception::IllegalInstruction);
            }
            let ea = self.decode_ea(bus, mode, reg, size)?;
            let src = self.read_ea(bus, ea, size)?;
            let dst = self.d[dn];
            let res = if sub {
                self.alu_sub(size, src, dst, 0, false, true)
            } else {
                self.alu_add(size, src, dst, 0, false)
            };
            self.write_ea(bus, Ea::DataReg(dn as u8), size, res)?;
            let t = ea_time(mode, reg, long);
            return Ok(if long {
                6 + t
                    + if matches!(mode, 0 | 1) || ea_class(mode, reg) == IMM {
                        2
                    } else {
                        0
                    }
            } else {
                4 + t
            });
        }
        // Dn,<ea> or ADDX/SUBX
        if mode <= 1 {
            let x = u32::from(self.flag(regs::X));
            let (src, dst, dst_ea, cycles);
            if mode == 0 {
                src = self.d[usize::from(reg)] & size.mask();
                dst = self.d[dn] & size.mask();
                dst_ea = Ea::DataReg(dn as u8);
                cycles = if long { 8 } else { 4 };
            } else {
                // Predecrement and read the source first, then the destination.
                self.acc += 2;
                self.ae_pc = self.start_pc.wrapping_add(4);
                let ry = usize::from(reg);
                let step = Self::pd_step(reg, size);
                self.a[ry] = self.a[ry].wrapping_sub(step);
                if long && self.a[ry] & 1 != 0 && !self.is_020() {
                    let init = self.a[ry].wrapping_add(step);
                    self.a[ry] = init;
                    return Err(Exception::AddressError {
                        addr: init.wrapping_sub(2),
                        write: false,
                        program: false,
                    });
                }
                src = self.read_mem(bus, self.a[ry], size)?;
                self.a[dn] = self.a[dn].wrapping_sub(Self::pd_step(dn as u8, size));
                if long && self.a[dn] & 1 != 0 && !self.is_020() {
                    let init = self.a[dn].wrapping_add(4);
                    self.a[dn] = init;
                    return Err(Exception::AddressError {
                        addr: init.wrapping_sub(2),
                        write: false,
                        program: false,
                    });
                }
                dst = self.read_mem(bus, self.a[dn], size)?;
                dst_ea = Ea::Mem(self.a[dn]);
                cycles = if long { 30 } else { 18 };
            }
            let res = if sub {
                self.alu_sub(size, src, dst, x, true, true)
            } else {
                self.alu_add(size, src, dst, x, true)
            };
            self.write_ea(bus, dst_ea, size, res)?;
            return Ok(cycles);
        }
        check(mode, reg, MEM_ALT)?;
        let ea = self.decode_ea(bus, mode, reg, size)?;
        let dst = self.read_ea(bus, ea, size)?;
        let src = self.d[dn];
        let res = if sub {
            self.alu_sub(size, src, dst, 0, false, true)
        } else {
            self.alu_add(size, src, dst, 0, false)
        };
        self.write_ea(bus, ea, size, res)?;
        Ok((if long { 12 } else { 8 }) + ea_time(mode, reg, long))
    }

    const fn pd_step(reg: u8, size: Size) -> u32 {
        if reg == 7 && matches!(size, Size::Byte) {
            2
        } else {
            size.bytes()
        }
    }

    // ----- group 8: OR, DIVU/DIVS, SBCD -----------------------------------------------

    fn grp8<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let dn = usize::from((ir >> 9) & 7);
        let opmode = (ir >> 6) & 7;
        match opmode {
            3 | 7 => self.op_div(bus, ir, opmode == 7),
            4 if mode <= 1 => self.op_bcd(bus, ir, true),
            _ => self.logic_family(bus, ir, mode, reg, dn, opmode, 0),
        }
    }

    /// OR / AND / EOR. `kind`: 0 OR, 1 AND, 2 EOR.
    // Shared decode path for OR/AND/EOR; the operand fields are already
    // split out by the caller, so bundling them would only add indirection.
    #[allow(clippy::too_many_arguments)]
    fn logic_family<B: Bus>(
        &mut self,
        bus: &mut B,
        ir: u16,
        mode: u8,
        reg: u8,
        dn: usize,
        opmode: u16,
        kind: u8,
    ) -> R {
        let size = size_of(ir)?;
        let long = is_long(size);
        let op = |a: u32, b: u32| match kind {
            0 => a | b,
            1 => a & b,
            _ => a ^ b,
        };
        if opmode < 3 {
            check(mode, reg, DATA)?;
            let ea = self.decode_ea(bus, mode, reg, size)?;
            let src = self.read_ea(bus, ea, size)?;
            let res = self.logic_result(size, op(src, self.d[dn]));
            self.write_ea(bus, Ea::DataReg(dn as u8), size, res)?;
            let t = ea_time(mode, reg, long);
            return Ok(if long {
                6 + t
                    + if mode == 0 || ea_class(mode, reg) == IMM {
                        2
                    } else {
                        0
                    }
            } else {
                4 + t
            });
        }
        check(mode, reg, DATA_ALT)?;
        let ea = self.decode_ea(bus, mode, reg, size)?;
        let dst = self.read_ea(bus, ea, size)?;
        let res = self.logic_result(size, op(dst, self.d[dn]));
        self.write_ea(bus, ea, size, res)?;
        Ok(if mode == 0 {
            if long {
                8
            } else {
                4
            }
        } else {
            (if long { 12 } else { 8 }) + ea_time(mode, reg, long)
        })
    }

    /// Decimal add: returns (result, carry, V).
    fn bcd_add(src: u32, dst: u32, x: u32) -> (u32, bool, bool) {
        let lo = (src & 0xF) + (dst & 0xF) + x;
        let hi = (src & 0xF0) + (dst & 0xF0);
        let tmp = lo + hi;
        let mut res = tmp;
        if lo > 9 {
            res += 6;
        }
        let carry = (res & 0x3F0) > 0x90;
        if carry {
            res += 0x60;
        }
        let v = tmp & 0x80 == 0 && res & 0x80 != 0;
        (res & 0xFF, carry, v)
    }

    /// Decimal subtract dst - src - x: returns (result, borrow, V).
    /// Matches hardware behaviour for non-BCD operands (verified by the
    /// Harte suite): corrections are applied to the binary difference.
    fn bcd_sub(src: u32, dst: u32, x: u32) -> (u32, bool, bool) {
        let (s, d) = (src & 0xFF, dst & 0xFF);
        let t = d as i32 - s as i32 - x as i32;
        let mut r = t;
        if (d & 0xF) < (s & 0xF) + x {
            r -= 6;
        }
        let mut borrow = d < s + x;
        if borrow {
            r -= 0x60;
        } else if r < 0 {
            borrow = true;
        }
        let res = (r & 0xFF) as u32;
        let v = t & 0x80 != 0 && res & 0x80 == 0;
        (res, borrow, v)
    }

    fn bcd_flags(&mut self, res: u32, carry: bool, v: bool) {
        self.set_flag(regs::V, v);
        self.set_flag(regs::N, res & 0x80 != 0);
        self.set_flag(regs::C, carry);
        self.set_flag(regs::X, carry);
        if res != 0 {
            self.set_flag(regs::Z, false);
        }
    }

    fn op_bcd<B: Bus>(&mut self, bus: &mut B, ir: u16, sub: bool) -> R {
        let (rx, ry) = (usize::from((ir >> 9) & 7), usize::from(ir & 7));
        let mem = ir & 8 != 0;
        let (src_ea, dst_ea) = if mem {
            self.a[ry] = self.a[ry].wrapping_sub(Self::pd_step(ry as u8, Size::Byte));
            let s = Ea::Mem(self.a[ry]);
            self.a[rx] = self.a[rx].wrapping_sub(Self::pd_step(rx as u8, Size::Byte));
            (s, Ea::Mem(self.a[rx]))
        } else {
            (Ea::DataReg(ry as u8), Ea::DataReg(rx as u8))
        };
        let src = self.read_ea(bus, src_ea, Size::Byte)?;
        let dst = self.read_ea(bus, dst_ea, Size::Byte)?;
        let x = u32::from(self.flag(regs::X));
        let (res, carry, v) = if sub {
            Self::bcd_sub(src, dst, x)
        } else {
            Self::bcd_add(src, dst, x)
        };
        self.bcd_flags(res, carry, v);
        self.write_ea(bus, dst_ea, Size::Byte, res)?;
        Ok(if mem { 18 } else { 6 })
    }

    fn op_div<B: Bus>(&mut self, bus: &mut B, ir: u16, signed: bool) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let dn = usize::from((ir >> 9) & 7);
        check(mode, reg, DATA)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
        let divisor = self.read_ea(bus, ea, Size::Word)?;
        let t = ea_time(mode, reg, false);
        if divisor == 0 {
            self.set_flag(regs::N, false);
            self.set_flag(regs::Z, false);
            self.set_flag(regs::V, false);
            self.set_flag(regs::C, false);
            self.pending = t;
            return Err(Exception::ZeroDivide);
        }
        let dividend = self.d[dn];
        if !signed {
            let (cycles, ovf) = divu_cycles(dividend, divisor);
            if ovf {
                self.set_flag(regs::V, true);
                self.set_flag(regs::C, false);
                self.set_flag(regs::N, true);
                self.set_flag(regs::Z, false);
                return Ok(cycles + t);
            }
            let q = dividend / divisor;
            let r = dividend % divisor;
            self.d[dn] = (r << 16) | q;
            self.set_nz(Size::Word, q);
            self.set_flag(regs::V, false);
            self.set_flag(regs::C, false);
            Ok(cycles + t)
        } else {
            let dvd = dividend as i32;
            let dvs = i32::from(divisor as u16 as i16);
            let (cycles, ovf_pre) = divs_cycles(dvd, dvs);
            let q = i64::from(dvd) / i64::from(dvs);
            if ovf_pre || !(-32768..=32767).contains(&q) {
                self.set_flag(regs::V, true);
                self.set_flag(regs::C, false);
                self.set_flag(regs::N, true);
                self.set_flag(regs::Z, false);
                return Ok(cycles + t);
            }
            let r = i64::from(dvd) % i64::from(dvs);
            self.d[dn] = ((r as u32 & 0xFFFF) << 16) | (q as u32 & 0xFFFF);
            self.set_nz(Size::Word, q as u32);
            self.set_flag(regs::V, false);
            self.set_flag(regs::C, false);
            Ok(cycles + t)
        }
    }

    // ----- group B: CMP, CMPA, CMPM, EOR --------------------------------------------------

    fn grp_b<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let dn = usize::from((ir >> 9) & 7);
        let opmode = (ir >> 6) & 7;
        match opmode {
            0..=2 => {
                let size = size_of(ir)?;
                check(mode, reg, ALL)?;
                if mode == 1 && size == Size::Byte {
                    return Err(Exception::IllegalInstruction);
                }
                let ea = self.decode_ea(bus, mode, reg, size)?;
                let src = self.read_ea(bus, ea, size)?;
                self.alu_sub(size, src, self.d[dn], 0, false, false);
                let t = ea_time(mode, reg, is_long(size));
                Ok(if is_long(size) { 6 + t } else { 4 + t })
            }
            3 | 7 => {
                let size = if opmode == 3 { Size::Word } else { Size::Long };
                check(mode, reg, ALL)?;
                let ea = self.decode_ea(bus, mode, reg, size)?;
                let src = size.sign_extend(self.read_ea(bus, ea, size)?);
                self.alu_sub(Size::Long, src, self.a[dn], 0, false, false);
                Ok(6 + ea_time(mode, reg, is_long(size)))
            }
            _ => {
                let size = size_of(ir)?;
                if mode == 1 {
                    // CMPM (Ay)+,(Ax)+: each post-increment follows its read.
                    let (ay, ax) = (usize::from(reg), dn);
                    self.ae_pc = self.start_pc.wrapping_add(4);
                    let sa = self.a[ay];
                    self.a[ay] = sa.wrapping_add(Self::pd_step(reg, size));
                    self.postinc_undo = Some((reg, 2, is_long(size)));
                    let src = self.read_mem(bus, sa, size)?;
                    let da = self.a[ax];
                    self.a[ax] = da.wrapping_add(Self::pd_step(dn as u8, size));
                    self.postinc_undo = Some((dn as u8, Self::pd_step(dn as u8, size), true));
                    let dst = self.read_mem(bus, da, size)?;
                    self.alu_sub(size, src, dst, 0, false, false);
                    return Ok(if is_long(size) { 20 } else { 12 });
                }
                self.logic_family(bus, ir, mode, reg, dn, opmode, 2)
            }
        }
    }

    // ----- group C: AND, MULU/MULS, ABCD, EXG -------------------------------------------------

    fn grp_c<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let dn = usize::from((ir >> 9) & 7);
        let opmode = (ir >> 6) & 7;
        match opmode {
            3 | 7 => {
                check(mode, reg, DATA)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
                let src = self.read_ea(bus, ea, Size::Word)?;
                let t = ea_time(mode, reg, false);
                let (res, extra) = if opmode == 3 {
                    (src * (self.d[dn] & 0xFFFF), src.count_ones())
                } else {
                    let s = src as u16 as i16 as i32;
                    let d = self.d[dn] as u16 as i16 as i32;
                    let pat = (u32::from(src as u16)) << 1;
                    let n = ((pat ^ (pat >> 1)) & 0xFFFF).count_ones();
                    ((s * d) as u32, n)
                };
                self.d[dn] = res;
                self.set_nz(Size::Long, res);
                self.set_flag(regs::V, false);
                self.set_flag(regs::C, false);
                Ok(38 + 2 * extra + t)
            }
            4 if mode <= 1 => self.op_bcd(bus, ir, false),
            5 | 6 if mode <= 1 => self.op_exg(ir),
            _ => self.logic_family(bus, ir, mode, reg, dn, opmode, 1),
        }
    }

    fn op_exg(&mut self, ir: u16) -> R {
        let rx = usize::from((ir >> 9) & 7);
        let ry = usize::from(ir & 7);
        match ir & 0xF1F8 {
            0xC140 => self.d.swap(rx, ry),
            0xC148 => self.a.swap(rx, ry),
            0xC188 => core::mem::swap(&mut self.d[rx], &mut self.a[ry]),
            _ => return Err(Exception::IllegalInstruction),
        }
        Ok(6)
    }

    // ----- group E: shifts and rotates -----------------------------------------------------------

    fn grp_e<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let left = ir & 0x100 != 0;
        if (ir >> 6) & 3 == 3 {
            let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
            check(mode, reg, MEM_ALT)?;
            let kind = (ir >> 9) & 3;
            let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
            let v = self.read_ea(bus, ea, Size::Word)?;
            let r = self.shift(kind, left, Size::Word, v, 1);
            self.write_ea(bus, ea, Size::Word, r)?;
            return Ok(8 + ea_time(mode, reg, false));
        }
        let size = size_of(ir)?;
        let kind = (ir >> 3) & 3;
        let count = if ir & 0x20 != 0 {
            self.d[usize::from((ir >> 9) & 7)] & 63
        } else {
            let c = u32::from((ir >> 9) & 7);
            if c == 0 {
                8
            } else {
                c
            }
        };
        let r = usize::from(ir & 7);
        let v = self.d[r];
        let res = self.shift(kind, left, size, v, count);
        self.d[r] = (v & !size.mask()) | res;
        Ok((if is_long(size) { 8 } else { 6 }) + 2 * count)
    }

    fn shift(&mut self, kind: u16, left: bool, size: Size, val: u32, count: u32) -> u32 {
        let m = size.mask();
        let msb = size.msb();
        let mut v = val & m;
        let mut c = false;
        let mut ovf = false;
        let mut xf = self.flag(regs::X);
        for _ in 0..count {
            match (kind, left) {
                (0, true) => {
                    c = v & msb != 0;
                    let nv = (v << 1) & m;
                    if (nv ^ v) & msb != 0 {
                        ovf = true;
                    }
                    v = nv;
                }
                (0, false) => {
                    c = v & 1 != 0;
                    v = (v >> 1) | (v & msb);
                }
                (1, true) => {
                    c = v & msb != 0;
                    v = (v << 1) & m;
                }
                (1, false) => {
                    c = v & 1 != 0;
                    v >>= 1;
                }
                (2, true) => {
                    c = v & msb != 0;
                    v = ((v << 1) & m) | u32::from(xf);
                    xf = c;
                }
                (2, false) => {
                    c = v & 1 != 0;
                    v = (v >> 1) | if xf { msb } else { 0 };
                    xf = c;
                }
                (_, true) => {
                    c = v & msb != 0;
                    v = ((v << 1) & m) | u32::from(c);
                }
                (_, false) => {
                    c = v & 1 != 0;
                    v = (v >> 1) | if c { msb } else { 0 };
                }
            }
        }
        if count == 0 {
            c = kind == 2 && self.flag(regs::X);
        } else if kind != 3 {
            self.set_flag(regs::X, c);
        }
        self.set_flag(regs::C, c);
        self.set_flag(regs::V, ovf);
        self.set_nz(size, v);
        v
    }
}

/// Returns (cycles, overflow) for DIVU.
fn divu_cycles(dividend: u32, divisor: u32) -> (u32, bool) {
    if (dividend >> 16) >= divisor {
        return (10, true);
    }
    let mut mcycles = 38u32;
    let hdivisor = divisor << 16;
    let mut dvd = dividend;
    for _ in 0..15 {
        let temp = dvd;
        dvd <<= 1;
        if temp & 0x8000_0000 != 0 {
            dvd = dvd.wrapping_sub(hdivisor);
        } else {
            mcycles += 2;
            if dvd >= hdivisor {
                dvd = dvd.wrapping_sub(hdivisor);
                mcycles -= 1;
            }
        }
    }
    (mcycles * 2, false)
}

/// Returns (cycles, early overflow) for DIVS.
fn divs_cycles(dividend: i32, divisor: i32) -> (u32, bool) {
    let mut mcycles = 6u32;
    if dividend < 0 {
        mcycles += 1;
    }
    let adividend = dividend.unsigned_abs();
    let adivisor = divisor.unsigned_abs();
    if (adividend >> 16) >= adivisor {
        return ((mcycles + 2) * 2, true);
    }
    let mut aquot = adividend / adivisor;
    mcycles += 55;
    if divisor >= 0 {
        if dividend >= 0 {
            mcycles -= 1;
        } else {
            mcycles += 1;
        }
    }
    for _ in 0..15 {
        if (aquot as u16 as i16) >= 0 {
            mcycles += 1;
        }
        aquot <<= 1;
    }
    (mcycles * 2, false)
}
