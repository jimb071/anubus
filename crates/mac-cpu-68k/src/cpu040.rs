//! 68040-only instructions and control registers: MOVE16, CINV, CPUSH,
//! PFLUSH, PTEST, the MOVEC registers (TC, ITT0/1, DTT0/1, MMUSR, URP, SRP)
//! and the format-7 access-error frame.
//!
//! The caches are not modelled (CINV and CPUSH validate their operands and
//! change nothing; there is nothing to push), and timing is the same fixed
//! per-instruction count as the 68020/030 paths.

use crate::bus::Bus;
use crate::cpu::{Cpu, Exception};
use crate::regs::{self, Size};

type R = Result<u32, Exception>;

impl Cpu {
    /// F-line opcodes of the 68040: `$F4xx` CINV / CPUSH, `$F5xx` PFLUSH and
    /// PTEST, `$F6xx` MOVE16. `None` means "not one of them".
    pub(crate) fn line_f_040<B: Bus>(&mut self, bus: &mut B, ir: u16) -> Option<R> {
        let r = usize::from(ir & 7);
        Some(match ir & 0xFF00 {
            0xF400 => {
                // CINV / CPUSH: 1111 0100 CC P SS RRR (cache, push, scope).
                if (ir >> 6) & 3 == 0 || (ir >> 3) & 3 == 0 {
                    return Some(Err(Exception::IllegalInstruction));
                }
                self.privileged().map(|()| 16)
            }
            0xF500 => match ir & 0xFFE0 {
                // PFLUSH family: 00 PFLUSHN (An), 01 PFLUSH (An), 10 PFLUSHAN, 11 PFLUSHA.
                0xF500 => (|| {
                    self.privileged()?;
                    let fc = self.dfc & 7;
                    let a = self.a[r];
                    match (ir >> 3) & 3 {
                        0 => self.mmu.flush040(fc, Some(a), true),
                        1 => self.mmu.flush040(fc, Some(a), false),
                        2 => self.mmu.flush040(fc, None, true),
                        _ => self.mmu.flush_all040(),
                    }
                    Ok(16)
                })(),
                // PTESTW / PTESTR (An).
                0xF540 | 0xF560 if (ir >> 3) & 3 == 1 => (|| {
                    self.privileged()?;
                    let write = ir & 0x20 == 0;
                    let a = self.a[r];
                    let fc = self.dfc & 7;
                    self.mmu.test(bus, a, fc, write);
                    Ok(20)
                })(),
                _ => Err(Exception::IllegalInstruction),
            },
            0xF600 => self.op_move16(bus, ir),
            _ => return None,
        })
    }

    /// MOVE16: copy an aligned 16-byte line.
    fn op_move16<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let x = usize::from(ir & 7);
        let (src, dst);
        if ir & 0xFFF8 == 0xF620 {
            // (Ax)+,(Ay)+
            let ext = self.fetch16(bus)?;
            if ext & 0x8FFF != 0x8000 {
                return Err(Exception::IllegalInstruction);
            }
            let y = usize::from((ext >> 12) & 7);
            src = self.a[x] & !15;
            dst = self.a[y] & !15;
            self.line_copy(bus, src, dst)?;
            self.a[x] = self.a[x].wrapping_add(16);
            if y != x {
                self.a[y] = self.a[y].wrapping_add(16);
            }
            return Ok(16);
        }
        if ir & 0xFFE0 != 0xF600 {
            return Err(Exception::IllegalInstruction);
        }
        let abs = self.fetch32(bus)? & !15;
        let ax = self.a[x] & !15;
        let post = ir & 0x18 == 0 || ir & 0x18 == 0x08;
        match (ir >> 3) & 3 {
            0 => (src, dst) = (ax, abs), // (Ax)+,abs.L
            1 => (src, dst) = (abs, ax), // abs.L,(Ax)+
            2 => (src, dst) = (ax, abs), // (Ax),abs.L
            _ => (src, dst) = (abs, ax), // abs.L,(Ax)
        }
        self.line_copy(bus, src, dst)?;
        if post {
            self.a[x] = self.a[x].wrapping_add(16);
        }
        Ok(16)
    }

    /// Read a whole line, then write it (so a fault leaves memory unchanged).
    fn line_copy<B: Bus>(&mut self, bus: &mut B, src: u32, dst: u32) -> Result<(), Exception> {
        let mut w = [0u32; 4];
        for (i, v) in w.iter_mut().enumerate() {
            *v = self.read_mem(bus, src.wrapping_add(4 * i as u32), Size::Long)?;
        }
        for (i, v) in w.iter().enumerate() {
            self.write_mem(bus, dst.wrapping_add(4 * i as u32), Size::Long, *v)?;
        }
        Ok(())
    }

    /// MOVEC for the 68040: `None` when `code` is not a 68040 control
    /// register; otherwise the value read (or 0 after a write).
    pub(crate) fn movec_040(&mut self, code: u16, write: Option<u32>) -> Option<u32> {
        match (code, write) {
            (2, None) => Some(self.cacr),
            // Instruction and data cache enables only.
            (2, Some(v)) => {
                self.cacr = v & 0x8000_8000;
                Some(0)
            }
            (0x003..=0x007 | 0x805..=0x807, None) => self.mmu.read_reg040(code),
            (0x003..=0x007 | 0x805..=0x807, Some(v)) => self.mmu.write_reg040(code, v).map(|()| 0),
            _ => None,
        }
    }

    /// The 68040 access-error frame, format 7 (thirty words): the stacked PC
    /// is the start of the instruction so RTE restarts it; the write-back
    /// and push-data slots are left zero (the core completes or discards
    /// every access itself).
    pub(crate) fn frame_040_access_error<B: Bus>(
        &mut self,
        bus: &mut B,
        old_sr: u16,
        vector: u32,
        addr: u32,
        write: bool,
        program: bool,
    ) {
        let fc: u16 = (if old_sr & regs::S != 0 { 4 } else { 0 }) | if program { 2 } else { 1 };
        // ATC fault, read/write, transfer modifier (function code).
        let ssw = 0x0400 | if write { 0 } else { 0x0100 } | fc;
        let pc = self.start_pc;
        let mut w = [0u16; 30];
        w[0] = old_sr;
        w[1] = (pc >> 16) as u16;
        w[2] = pc as u16;
        w[3] = 0x7000 | (vector * 4) as u16;
        w[4] = (addr >> 16) as u16; // effective address
        w[5] = addr as u16;
        w[6] = ssw;
        w[10] = (addr >> 16) as u16; // fault address
        w[11] = addr as u16;
        for v in w.iter().rev() {
            self.xpush16(bus, *v);
        }
    }
}
