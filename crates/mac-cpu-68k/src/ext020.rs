//! The 68020/68030 additions to the 68000 core: unaligned data accesses,
//! full-format index extension words, the extra instructions, MOVEC and its
//! control registers, the M bit and the format-word exception frames.
//!
//! Timing is approximate: the 68020/030 overlap instruction fetch, caching
//! and execution, which this core does not model, so every instruction
//! reports a plausible fixed count.

use crate::bus::Bus;
use crate::cpu::{Cpu, Exception, Variant};
use crate::ea::Ea;
use crate::exec::{check, CTRL, CTRL_ALT, DATA, MEM_ALT};
use crate::regs::{self, Size};

type R = Result<u32, Exception>;

impl Cpu {
    // ----- data access without alignment restrictions --------------------

    pub(crate) fn read_mem_020<B: Bus>(&mut self, bus: &mut B, addr: u32, size: Size) -> R {
        self.postinc_undo = None;
        self.acc += if size == Size::Long { 8 } else { 4 };
        if self.mmu.active {
            // Translate every byte: an access may straddle two pages.
            let mut v = 0u32;
            for i in 0..size.bytes() {
                let la = addr.wrapping_add(i);
                let pa = self.translate_access(bus, la, false, self.ea_program)?;
                v = (v << 8) | u32::from(bus.read8(pa));
                if bus.take_bus_error() {
                    return Err(Exception::BusError {
                        addr: la,
                        write: false,
                        program: self.ea_program,
                    });
                }
            }
            return Ok(v);
        }
        let v = match size {
            Size::Byte => u32::from(bus.read8(addr)),
            Size::Word if addr & 1 == 0 => u32::from(bus.read16(addr)),
            Size::Word => {
                u32::from(bus.read8(addr)) << 8 | u32::from(bus.read8(addr.wrapping_add(1)))
            }
            Size::Long if addr & 1 == 0 => bus.read32(addr),
            Size::Long => (0..4).fold(0u32, |v, i| {
                v << 8 | u32::from(bus.read8(addr.wrapping_add(i)))
            }),
        };
        if bus.take_bus_error() {
            return Err(Exception::BusError {
                addr,
                write: false,
                program: self.ea_program,
            });
        }
        Ok(v)
    }

    pub(crate) fn write_mem_020<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        size: Size,
        val: u32,
    ) -> Result<(), Exception> {
        self.postinc_undo = None;
        self.acc += if size == Size::Long { 8 } else { 4 };
        if self.mmu.active {
            // Check every byte's translation before writing any of them.
            let n = size.bytes();
            let mut pas = [0u32; 4];
            for i in 0..n {
                pas[i as usize] =
                    self.translate_access(bus, addr.wrapping_add(i), true, self.ea_program)?;
            }
            for i in 0..n {
                bus.write8(pas[i as usize], (val >> (8 * (n - 1 - i))) as u8);
                if bus.take_bus_error() {
                    return Err(Exception::BusError {
                        addr: addr.wrapping_add(i),
                        write: true,
                        program: self.ea_program,
                    });
                }
            }
            return Ok(());
        }
        match size {
            Size::Byte => bus.write8(addr, val as u8),
            Size::Word if addr & 1 == 0 => bus.write16(addr, val as u16),
            Size::Word => {
                bus.write8(addr, (val >> 8) as u8);
                bus.write8(addr.wrapping_add(1), val as u8);
            }
            Size::Long if addr & 1 == 0 => bus.write32(addr, val),
            Size::Long => {
                for i in 0..4u32 {
                    bus.write8(addr.wrapping_add(i), (val >> (24 - 8 * i)) as u8);
                }
            }
        }
        if bus.take_bus_error() {
            return Err(Exception::BusError {
                addr,
                write: true,
                program: self.ea_program,
            });
        }
        Ok(())
    }

    // ----- index extension words ----------------------------------------------

    /// Brief and full extension words (68020 and up). `base` is the register
    /// value, or the address of the extension word for PC-relative modes.
    pub(crate) fn indexed_020<B: Bus>(&mut self, bus: &mut B, base: u32, ext: u16) -> R {
        let idx = usize::from((ext >> 12) & 7);
        let xn = if ext & 0x8000 != 0 {
            self.a[idx]
        } else {
            self.d[idx]
        };
        let xn = if ext & 0x0800 != 0 {
            xn
        } else {
            xn as u16 as i16 as i32 as u32
        };
        let scaled = xn << ((ext >> 9) & 3);
        if ext & 0x100 == 0 {
            // Brief format: base + (Xn.size * scale) + 8-bit displacement.
            let disp = ext as u8 as i8 as i32 as u32;
            return Ok(base.wrapping_add(scaled).wrapping_add(disp));
        }
        // Full format.
        let (bs, is, iis) = (ext & 0x80 != 0, ext & 0x40 != 0, ext & 7);
        let bd = match (ext >> 4) & 3 {
            1 => 0,
            2 => self.fetch16(bus)? as i16 as i32 as u32,
            3 => self.fetch32(bus)?,
            _ => return Err(Exception::IllegalInstruction),
        };
        let od = match iis & 3 {
            2 => self.fetch16(bus)? as i16 as i32 as u32,
            3 => self.fetch32(bus)?,
            _ => 0,
        };
        if iis == 4 || (is && iis > 3) {
            return Err(Exception::IllegalInstruction);
        }
        let base = if bs { 0 } else { base };
        let index = if is { 0 } else { scaled };
        let addr = base.wrapping_add(bd);
        Ok(if iis == 0 {
            addr.wrapping_add(index)
        } else if !is && iis < 4 {
            // Pre-indexed: the index goes into the pointer's address.
            let ptr = self.read_mem(bus, addr.wrapping_add(index), Size::Long)?;
            ptr.wrapping_add(od)
        } else {
            // Post-indexed (or memory indirect with the index suppressed).
            let ptr = self.read_mem(bus, addr, Size::Long)?;
            ptr.wrapping_add(index).wrapping_add(od)
        })
    }

    // ----- exceptions ---------------------------------------------------------------

    fn frame_words<B: Bus>(&mut self, bus: &mut B, words: &[u16]) {
        for w in words.iter().rev() {
            self.xpush16(bus, *w);
        }
    }

    /// Exception entry with the 68020/030 frames: format 0 (four words),
    /// format 1 (the interrupt "throwaway"), format 2 (six words, with the
    /// address of the instruction) for the trap-like exceptions, and format A
    /// (sixteen words, internal state zeroed) for bus and address errors.
    pub(crate) fn process_exception_020<B: Bus>(&mut self, bus: &mut B, exc: Exception) {
        let old_sr = self.sr();
        let vector = exc.vector();
        self.set_sr((old_sr | regs::S) & !regs::T);
        if let Exception::Interrupt(level) = exc {
            self.set_sr((self.sr() & !regs::INT_MASK) | (u16::from(level & 7) << 8));
        }
        let pc = self.pc;
        let vw = (vector * 4) as u16;
        match exc {
            Exception::BusError {
                addr,
                write,
                program,
            }
            | Exception::AddressError {
                addr,
                write,
                program,
            } => {
                let fc = (if old_sr & regs::S != 0 { 4 } else { 0 }) | if program { 2 } else { 1 };
                let ssw = fc | if write { 0 } else { 0x40 } | if program { 0 } else { 0x100 };
                // Bus errors get the long format B frame (46 words), with
                // the fault address at +$10 and the SSW at +$0A. The stacked
                // PC is the start of the instruction (the registers were
                // restored), so RTE restarts it; the internal state a real
                // 68030 would resume from is left zero. Address errors keep
                // the short format A frame.
                if self.is_040() {
                    self.frame_040_access_error(bus, old_sr, vector, addr, write, program);
                    let va = self.sys_phys(bus, self.vbr.wrapping_add(vector * 4), false);
                    self.pc = bus.read32(va);
                    self.stopped = false;
                    return;
                }
                let is_bus = matches!(exc, Exception::BusError { .. });
                let mut w = [0u16; 46];
                w[0] = old_sr;
                w[1] = (self.start_pc >> 16) as u16;
                w[2] = self.start_pc as u16;
                w[3] = (if is_bus { 0xB000 } else { 0xA000 }) | vw;
                w[5] = ssw;
                w[8] = (addr >> 16) as u16;
                w[9] = addr as u16;
                if is_bus {
                    // Stage B address (the faulting prefetch address).
                    w[16] = w[8];
                    w[17] = w[9];
                    self.frame_words(bus, &w);
                } else {
                    self.frame_words(bus, &w[..16]);
                }
            }
            Exception::ZeroDivide | Exception::Chk | Exception::TrapV | Exception::Trace => {
                let ia = self.start_pc;
                let w = [
                    old_sr,
                    (pc >> 16) as u16,
                    pc as u16,
                    0x2000 | vw,
                    (ia >> 16) as u16,
                    ia as u16,
                ];
                self.frame_words(bus, &w);
            }
            _ => {
                let w = [old_sr, (pc >> 16) as u16, pc as u16, vw];
                self.frame_words(bus, &w);
            }
        }
        // An interrupt taken on the master stack moves to the interrupt
        // stack and leaves a "throwaway" frame there.
        if matches!(exc, Exception::Interrupt(_)) && old_sr & regs::M != 0 {
            self.set_sr(self.sr() & !regs::M);
            let w = [old_sr | regs::S, (pc >> 16) as u16, pc as u16, 0x1000 | vw];
            self.frame_words(bus, &w);
        }
        let va = self.sys_phys(bus, self.vbr.wrapping_add(vector * 4), false);
        self.pc = bus.read32(va);
        self.stopped = false;
    }

    /// RTE: pops the frame by its format word; a throwaway frame (format 1)
    /// switches to the master stack and returns again.
    fn rte_020<B: Bus>(&mut self, bus: &mut B) -> R {
        loop {
            let sr = self.pop16(bus)?;
            let pc = self.pop32(bus)?;
            let fmt = self.pop16(bus)? >> 12;
            let extra = match fmt {
                0 | 1 => 0,
                2 => 4,
                7 => 52,
                9 => 12,
                0xA => 24,
                0xB => 84,
                _ => return Err(Exception::IllegalInstruction), // format error
            };
            self.a[7] = self.a[7].wrapping_add(extra);
            self.set_sr(sr);
            self.pc = pc;
            if fmt != 1 {
                return Ok(20);
            }
        }
    }

    // ----- instruction decode ------------------------------------------------------

    /// The 68020/030-only encodings and the ones whose meaning differs from
    /// the 68000. `None` means "decode as a 68000 instruction".
    pub(crate) fn execute_020<B: Bus>(&mut self, bus: &mut B, ir: u16) -> Option<R> {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let r = usize::from(reg);
        Some(match ir {
            // EXTB.L
            _ if ir & 0xFFF8 == 0x49C0 => {
                let v = self.d[r] as u8 as i8 as i32 as u32;
                self.d[r] = v;
                self.set_logic_flags(Size::Long, v);
                Ok(4)
            }
            // LINK.L
            _ if ir & 0xFFF8 == 0x4808 => (|| {
                let disp = self.fetch32(bus)?;
                let an = self.a[r];
                self.push32(bus, an)?;
                self.a[r] = self.a[7];
                self.a[7] = self.a[7].wrapping_add(disp);
                Ok(8)
            })(),
            0x4E73 => {
                if let Err(e) = self.privileged() {
                    return Some(Err(e));
                }
                self.rte_020(bus)
            }
            // RTD
            0x4E74 => (|| {
                let disp = self.fetch16(bus)? as i16 as i32 as u32;
                let pc = self.pop32(bus)?;
                self.a[7] = self.a[7].wrapping_add(disp);
                self.jump(bus, pc, self.start_pc.wrapping_add(2))?;
                Ok(10)
            })(),
            0x4E7A | 0x4E7B => self.op_movec(bus, ir),
            _ if ir & 0xFFC0 == 0x4C00 => self.op_mull(bus, mode, reg),
            _ if ir & 0xFFC0 == 0x4C40 => self.op_divl(bus, mode, reg),
            // CHK.L
            _ if ir & 0xF1C0 == 0x4100 => (|| {
                check(mode, reg, DATA)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
                let bound = self.read_ea(bus, ea, Size::Long)? as i32;
                let dn = self.d[usize::from((ir >> 9) & 7)] as i32;
                self.set_flag(regs::Z, false);
                self.set_flag(regs::V, false);
                self.set_flag(regs::C, false);
                if dn < 0 || dn > bound {
                    self.set_flag(regs::N, dn < 0);
                    return Err(Exception::Chk);
                }
                self.set_flag(regs::N, false);
                Ok(14)
            })(),
            // TRAPcc
            _ if ir & 0xF0F8 == 0x50F8 && matches!(reg, 2..=4) => (|| {
                match reg {
                    2 => {
                        self.fetch16(bus)?;
                    }
                    3 => {
                        self.fetch32(bus)?;
                    }
                    _ => {}
                }
                if regs::condition(((ir >> 8) & 0xF) as u8, self.sr()) {
                    Err(Exception::TrapV)
                } else {
                    Ok(4)
                }
            })(),
            // CMP2 / CHK2
            _ if ir & 0xF9C0 == 0x00C0 && (ir >> 9) & 3 != 3 => self.op_chk2(bus, ir),
            // CAS / CAS2
            0x0CFC | 0x0EFC => self.op_cas2(bus, ir),
            // MOVES
            _ if ir & 0xFF00 == 0x0E00 && (ir >> 6) & 3 != 3 => self.op_moves(bus, ir),
            _ if ir & 0xF9C0 == 0x08C0 && (ir >> 9) & 3 != 0 => self.op_cas(bus, ir),
            // Bcc.L / BRA.L / BSR.L
            _ if ir >> 12 == 6 && ir & 0xFF == 0xFF => (|| {
                let base = self.pc;
                let disp = self.fetch32(bus)?;
                let target = base.wrapping_add(disp);
                let cc = ((ir >> 8) & 0xF) as u8;
                match cc {
                    0 => {
                        self.jump(bus, target, self.start_pc.wrapping_add(2))?;
                        Ok(10)
                    }
                    1 => {
                        let ret = self.pc;
                        self.push32(bus, ret)?;
                        self.jump(bus, target, target)?;
                        Ok(18)
                    }
                    _ if regs::condition(cc, self.sr()) => {
                        self.jump(bus, target, self.start_pc.wrapping_add(2))?;
                        Ok(10)
                    }
                    _ => Ok(12),
                }
            })(),
            // PACK / UNPK
            _ if ir & 0xF1F0 == 0x8140 || ir & 0xF1F0 == 0x8180 => self.op_pack(bus, ir),
            // Bit fields
            _ if ir & 0xF8C0 == 0xE8C0 => self.op_bitfield(bus, ir),
            _ => return None,
        })
    }

    fn op_movec<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        self.privileged()?;
        let ext = self.fetch16(bus)?;
        let n = usize::from((ext >> 12) & 7);
        let to_control = ir & 1 != 0;
        let cacr_mask: u32 = if self.variant == Variant::M68030 {
            0x3F1F
        } else {
            0x3
        };
        let cacr_write_only: u32 = if self.variant == Variant::M68030 {
            0x0C0C
        } else {
            0xC
        };
        let code = ext & 0xFFF;
        if self.is_040() {
            // 68040: no CAAR; adds TC, the transparent-translation
            // registers, MMUSR, URP and SRP.
            let src = if ext & 0x8000 != 0 {
                self.a[n]
            } else {
                self.d[n]
            };
            match code {
                0 | 1 | 0x800 | 0x801 | 0x803 | 0x804 => {}
                _ => {
                    let r = self.movec_040(code, to_control.then_some(src));
                    let v = r.ok_or(Exception::IllegalInstruction)?;
                    if !to_control {
                        if ext & 0x8000 != 0 {
                            self.a[n] = v;
                        } else {
                            self.d[n] = v;
                        }
                    }
                    return Ok(12);
                }
            }
        }
        if !matches!(code, 0 | 1 | 2 | 0x800..=0x804) || (self.is_040() && code == 0x802) {
            return Err(Exception::IllegalInstruction);
        }
        if to_control {
            let v = if ext & 0x8000 != 0 {
                self.a[n]
            } else {
                self.d[n]
            };
            match code {
                0 => self.sfc = (v & 7) as u8,
                1 => self.dfc = (v & 7) as u8,
                2 => self.cacr = v & cacr_mask & !cacr_write_only,
                0x800 => self.set_usp(v),
                0x801 => self.vbr = v,
                0x802 => self.caar = v,
                0x803 => self.set_msp(v),
                _ => self.set_isp(v),
            }
        } else {
            let v = match code {
                0 => u32::from(self.sfc),
                1 => u32::from(self.dfc),
                2 => self.cacr,
                0x800 => self.usp(),
                0x801 => self.vbr,
                0x802 => self.caar,
                0x803 => self.msp(),
                _ => self.isp(),
            };
            if ext & 0x8000 != 0 {
                self.a[n] = v;
            } else {
                self.d[n] = v;
            }
        }
        Ok(12)
    }

    fn op_mull<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8) -> R {
        let ext = self.fetch16(bus)?;
        check(mode, reg, DATA)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
        let src = self.read_ea(bus, ea, Size::Long)?;
        let (dl, dh) = (usize::from((ext >> 12) & 7), usize::from(ext & 7));
        let signed = ext & 0x800 != 0;
        let wide = ext & 0x400 != 0;
        let a = self.d[dl];
        let prod: u64 = if signed {
            (i64::from(a as i32).wrapping_mul(i64::from(src as i32))) as u64
        } else {
            u64::from(a) * u64::from(src)
        };
        let low = prod as u32;
        self.set_flag(regs::C, false);
        if wide {
            let high = (prod >> 32) as u32;
            self.d[dh] = high;
            self.d[dl] = low;
            self.set_flag(regs::N, high & 0x8000_0000 != 0);
            self.set_flag(regs::Z, prod == 0);
            self.set_flag(regs::V, false);
        } else {
            let overflow = if signed {
                prod as i64 != i64::from(low as i32)
            } else {
                prod > u64::from(u32::MAX)
            };
            self.d[dl] = low;
            self.set_flag(regs::N, low & 0x8000_0000 != 0);
            self.set_flag(regs::Z, low == 0);
            self.set_flag(regs::V, overflow);
        }
        Ok(44)
    }

    fn op_divl<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8) -> R {
        let ext = self.fetch16(bus)?;
        check(mode, reg, DATA)?;
        let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
        let divisor = self.read_ea(bus, ea, Size::Long)?;
        let (dq, dr) = (usize::from((ext >> 12) & 7), usize::from(ext & 7));
        let signed = ext & 0x800 != 0;
        let wide = ext & 0x400 != 0;
        if divisor == 0 {
            return Err(Exception::ZeroDivide);
        }
        self.set_flag(regs::C, false);
        let (q, r, fits) = if signed {
            let dividend = if wide {
                ((u64::from(self.d[dr]) << 32) | u64::from(self.d[dq])) as i64
            } else {
                i64::from(self.d[dq] as i32)
            };
            let dv = i64::from(divisor as i32);
            let q = dividend.wrapping_div(dv);
            let r = dividend.wrapping_rem(dv);
            let fits = !(dividend == i64::MIN && dv == -1) && q == i64::from(q as i32);
            (q as u32, r as u32, fits)
        } else {
            let dividend = if wide {
                (u64::from(self.d[dr]) << 32) | u64::from(self.d[dq])
            } else {
                u64::from(self.d[dq])
            };
            let dv = u64::from(divisor);
            let (q, r) = (dividend / dv, dividend % dv);
            (q as u32, r as u32, q <= u64::from(u32::MAX))
        };
        if !fits {
            self.set_flag(regs::V, true);
            return Ok(60);
        }
        self.set_flag(regs::V, false);
        self.set_flag(regs::N, q & 0x8000_0000 != 0);
        self.set_flag(regs::Z, q == 0);
        if dr != dq || wide {
            self.d[dr] = r;
        }
        self.d[dq] = q;
        Ok(if signed { 90 } else { 78 })
    }

    fn op_chk2<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let size = Size::from_bits((ir >> 9) & 3).ok_or(Exception::IllegalInstruction)?;
        let ext = self.fetch16(bus)?;
        check(mode, reg, CTRL)?;
        let Ea::Mem(addr) = self.decode_ea(bus, mode, reg, size)? else {
            return Err(Exception::IllegalInstruction);
        };
        let lo = self.read_mem(bus, addr, size)?;
        let hi = self.read_mem(bus, addr.wrapping_add(size.bytes()), size)?;
        let n = usize::from((ext >> 12) & 7);
        let rn = if ext & 0x8000 != 0 {
            // Address registers compare as full sign-extended values.
            let v = self.a[n];
            let (lo, hi) = (size.sign_extend(lo), size.sign_extend(hi));
            return self.range_check(ext, v, lo, hi, Size::Long);
        } else {
            self.d[n] & size.mask()
        };
        self.range_check(ext, rn, lo, hi, size)
    }

    /// Flags (and the CHK2 trap) for a bounds check: out of range iff
    /// `(v - lo) > (hi - lo)` unsigned, which holds for signed and unsigned
    /// bounds alike.
    fn range_check(&mut self, ext: u16, v: u32, lo: u32, hi: u32, size: Size) -> R {
        let m = size.mask();
        let (v, lo, hi) = (v & m, lo & m, hi & m);
        self.set_flag(regs::Z, v == lo || v == hi);
        let out = (v.wrapping_sub(lo) & m) > (hi.wrapping_sub(lo) & m);
        self.set_flag(regs::C, out);
        if out && ext & 0x800 != 0 {
            return Err(Exception::Chk);
        }
        Ok(18)
    }

    fn op_cas<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let size = match (ir >> 9) & 3 {
            1 => Size::Byte,
            2 => Size::Word,
            _ => Size::Long,
        };
        let ext = self.fetch16(bus)?;
        check(mode, reg, MEM_ALT)?;
        let ea = self.decode_ea(bus, mode, reg, size)?;
        let (dc, du) = (usize::from(ext & 7), usize::from((ext >> 6) & 7));
        let dst = self.read_ea(bus, ea, size)?;
        let cmp = self.d[dc] & size.mask();
        self.alu_sub(size, cmp, dst, 0, false, false);
        if self.flag(regs::Z) {
            let v = self.d[du];
            self.write_ea(bus, ea, size, v)?;
        } else {
            self.d[dc] = (self.d[dc] & !size.mask()) | dst;
        }
        Ok(20)
    }

    /// MOVES: a move between a register and memory in the address space
    /// `SFC` (reads) or `DFC` (writes) names. The bus has one address
    /// space, so the spaces 1 to 6 (user and supervisor, data and
    /// program) are the same memory. Space 7 is the processor's own: only
    /// the coprocessor interface of an attached 68881/68882 answers there
    /// (coprocessor 1, `$0002_2000`-`$0002_201F`: reads give 0, writes go
    /// nowhere), and anything else is a bus error. A Macintosh ROM finds
    /// out whether a floating-point unit is fitted by reading there.
    fn op_moves<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        if !self.supervisor() {
            return Err(Exception::PrivilegeViolation);
        }
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let size = match (ir >> 6) & 3 {
            0 => Size::Byte,
            1 => Size::Word,
            _ => Size::Long,
        };
        let ext = self.fetch16(bus)?;
        check(mode, reg, MEM_ALT)?;
        let ea = self.decode_ea(bus, mode, reg, size)?;
        let n = usize::from((ext >> 12) & 7);
        let address_reg = ext & 0x8000 != 0;
        let write = ext & 0x0800 != 0;
        let space = if write { self.dfc } else { self.sfc };
        let cpu_space = |cpu: &Cpu| -> Result<(), Exception> {
            let Ea::Mem(addr) = ea else {
                return Err(Exception::IllegalInstruction);
            };
            let fpu = cpu.fpu.present && !cpu.is_040() && addr & !0x1F == 0x0002_2000;
            if fpu {
                Ok(())
            } else {
                Err(Exception::BusError {
                    addr,
                    write,
                    program: false,
                })
            }
        };
        if write {
            let v = if address_reg { self.a[n] } else { self.d[n] };
            if space == 7 {
                cpu_space(self)?;
            } else {
                self.write_ea(bus, ea, size, v)?;
            }
        } else {
            let v = if space == 7 {
                cpu_space(self)?;
                0
            } else {
                self.read_ea(bus, ea, size)?
            };
            if address_reg {
                self.a[n] = match size {
                    Size::Byte => v as u8 as i8 as u32,
                    Size::Word => v as u16 as i16 as u32,
                    Size::Long => v,
                };
            } else {
                self.d[n] = (self.d[n] & !size.mask()) | (v & size.mask());
            }
        }
        Ok(12)
    }

    fn op_cas2<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let size = if ir == 0x0CFC { Size::Word } else { Size::Long };
        let e1 = self.fetch16(bus)?;
        let e2 = self.fetch16(bus)?;
        let rn = |cpu: &Cpu, e: u16| {
            let n = usize::from((e >> 12) & 7);
            if e & 0x8000 != 0 {
                cpu.a[n]
            } else {
                cpu.d[n]
            }
        };
        let (a1, a2) = (rn(self, e1), rn(self, e2));
        let (dc1, dc2) = (usize::from(e1 & 7), usize::from(e2 & 7));
        let (du1, du2) = (usize::from((e1 >> 6) & 7), usize::from((e2 >> 6) & 7));
        let m1 = self.read_mem(bus, a1, size)?;
        let m2 = self.read_mem(bus, a2, size)?;
        let c1 = self.d[dc1] & size.mask();
        self.alu_sub(size, c1, m1, 0, false, false);
        if self.flag(regs::Z) {
            let c2 = self.d[dc2] & size.mask();
            self.alu_sub(size, c2, m2, 0, false, false);
            if self.flag(regs::Z) {
                let (u1, u2) = (self.d[du1], self.d[du2]);
                self.write_mem(bus, a1, size, u1)?;
                self.write_mem(bus, a2, size, u2)?;
                return Ok(30);
            }
        }
        self.d[dc1] = (self.d[dc1] & !size.mask()) | m1;
        self.d[dc2] = (self.d[dc2] & !size.mask()) | m2;
        Ok(30)
    }

    fn op_pack<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let unpk = ir & 0x0080 != 0;
        let mem = ir & 8 != 0;
        let (rx, ry) = (usize::from(ir & 7), usize::from((ir >> 9) & 7));
        let adj = self.fetch16(bus)?;
        // Source: PACK reads 16 bits, UNPK 8.
        let src = if mem {
            let n = if unpk { 1 } else { 2 };
            self.a[rx] = self.a[rx].wrapping_sub(n);
            let a = self.a[rx];
            if unpk {
                self.read_mem(bus, a, Size::Byte)?
            } else {
                self.read_mem(bus, a, Size::Word)?
            }
        } else if unpk {
            self.d[rx] & 0xFF
        } else {
            self.d[rx] & 0xFFFF
        };
        if unpk {
            let wide = ((src & 0xF0) << 4) | (src & 0x0F);
            let v = wide.wrapping_add(u32::from(adj)) & 0xFFFF;
            if mem {
                self.a[ry] = self.a[ry].wrapping_sub(2);
                let a = self.a[ry];
                self.write_mem(bus, a, Size::Word, v)?;
            } else {
                self.d[ry] = (self.d[ry] & 0xFFFF_0000) | v;
            }
        } else {
            let sum = src.wrapping_add(u32::from(adj)) & 0xFFFF;
            let v = ((sum >> 4) & 0xF0) | (sum & 0x0F);
            if mem {
                self.a[ry] = self.a[ry].wrapping_sub(1);
                let a = self.a[ry];
                self.write_mem(bus, a, Size::Byte, v)?;
            } else {
                self.d[ry] = (self.d[ry] & !0xFF) | v;
            }
        }
        Ok(8)
    }

    fn op_bitfield<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let op = (ir >> 8) & 7;
        let ext = self.fetch16(bus)?;
        let off: i32 = if ext & 0x800 != 0 {
            self.d[usize::from((ext >> 6) & 7)] as i32
        } else {
            i32::from((ext >> 6) & 0x1F)
        };
        let width = if ext & 0x20 != 0 {
            self.d[usize::from(ext & 7)] & 31
        } else {
            u32::from(ext & 31)
        };
        let width = if width == 0 { 32 } else { width };
        let dn = usize::from((ext >> 12) & 7);
        let wmask = if width == 32 {
            u32::MAX
        } else {
            (1u32 << width) - 1
        };
        let read_only = matches!(op, 0 | 1 | 3 | 5);
        // Fetch the field.
        let (field, loc) = if mode == 0 {
            let o = (off as u32) & 31;
            let rot = self.d[usize::from(reg)].rotate_left(o);
            ((rot >> (32 - width)) & wmask, Loc::Reg(o))
        } else {
            check(mode, reg, if read_only { CTRL } else { CTRL_ALT })?;
            let Ea::Mem(addr) = self.decode_ea(bus, mode, reg, Size::Byte)? else {
                return Err(Exception::IllegalInstruction);
            };
            let a = addr.wrapping_add((off >> 3) as u32);
            let bit = (off & 7) as u32;
            let nbytes = (bit + width).div_ceil(8);
            let mut buf = 0u64;
            for i in 0..nbytes {
                buf = (buf << 8) | u64::from(self.read_mem(bus, a.wrapping_add(i), Size::Byte)?);
            }
            let shift = nbytes * 8 - bit - width;
            (
                ((buf >> shift) as u32) & wmask,
                Loc::Mem(a, bit, nbytes, buf),
            )
        };
        // Flags come from the field (for BFINS, from the inserted value).
        let insert = self.d[dn] & wmask;
        let flag_val = if op == 7 { insert } else { field };
        self.set_flag(regs::N, flag_val & (1 << (width - 1)) != 0);
        self.set_flag(regs::Z, flag_val == 0);
        self.set_flag(regs::V, false);
        self.set_flag(regs::C, false);
        let new = match op {
            0 => None,
            1 => {
                self.d[dn] = field;
                None
            }
            3 => {
                self.d[dn] = if field & (1 << (width - 1)) != 0 {
                    field | !wmask
                } else {
                    field
                };
                None
            }
            5 => {
                let start = if mode == 0 {
                    (off as u32) & 31
                } else {
                    off as u32
                };
                let lead = (field << (32 - width)).leading_zeros().min(width);
                self.d[dn] = start.wrapping_add(lead);
                None
            }
            2 => Some(!field & wmask),
            4 => Some(0),
            6 => Some(wmask),
            _ => Some(insert),
        };
        if let Some(nf) = new {
            match loc {
                Loc::Reg(o) => {
                    let rot = self.d[usize::from(reg)].rotate_left(o);
                    let shift = 32 - width;
                    let rot = (rot & !(wmask << shift)) | (nf << shift);
                    self.d[usize::from(reg)] = rot.rotate_right(o);
                }
                Loc::Mem(a, bit, nbytes, buf) => {
                    let shift = nbytes * 8 - bit - width;
                    let buf = (buf & !(u64::from(wmask) << shift)) | (u64::from(nf) << shift);
                    for i in 0..nbytes {
                        let byte = (buf >> (8 * (nbytes - 1 - i))) as u8;
                        self.write_mem(bus, a.wrapping_add(i), Size::Byte, u32::from(byte))?;
                    }
                }
            }
        }
        Ok(if mode == 0 { 12 } else { 24 })
    }
}

enum Loc {
    Reg(u32),
    Mem(u32, u32, u32, u64),
}

#[cfg(test)]
mod tests {
    use super::*;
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

    struct T {
        cpu: Cpu,
        bus: Ram,
        at: u32,
    }

    impl T {
        fn with(variant: Variant) -> T {
            let mut cpu = Cpu::with_variant(variant);
            cpu.pc = 0x1000;
            cpu.a[7] = 0xF000;
            cpu.set_sr(regs::S);
            T {
                cpu,
                bus: Ram(std::vec![0; 0x10000]),
                at: 0x1000,
            }
        }

        fn new() -> T {
            T::with(Variant::M68030)
        }

        fn code(&mut self, words: &[u16]) -> &mut T {
            for w in words {
                self.bus.write16(self.at, *w);
                self.at += 2;
            }
            self
        }

        fn long(&mut self, v: u32) -> &mut T {
            self.code(&[(v >> 16) as u16, v as u16])
        }

        fn step(&mut self) -> &mut T {
            self.cpu.step(&mut self.bus);
            self
        }

        /// N, Z, V, C
        fn flags(&self) -> (bool, bool, bool, bool) {
            let c = &self.cpu;
            (
                c.flag(regs::N),
                c.flag(regs::Z),
                c.flag(regs::V),
                c.flag(regs::C),
            )
        }
    }

    #[test]
    fn the_68000_still_rejects_the_new_opcodes_and_unaligned_access() {
        let mut t = T::with(Variant::M68000);
        t.bus.write32(4 * 4, 0x3000);
        t.code(&[0x49C0]); // EXTB.L D0 is illegal on a 68000
        t.step();
        assert_eq!(t.cpu.pc, 0x3000);
        let mut t = T::with(Variant::M68000);
        t.bus.write32(3 * 4, 0x3100);
        t.cpu.a[0] = 0x2001;
        t.code(&[0x2010]); // MOVE.L (A0),D0
        t.step();
        assert_eq!(t.cpu.pc, 0x3100, "address error on a 68000");
    }

    #[test]
    fn unaligned_data_is_fine_on_a_68020() {
        let mut t = T::new();
        t.cpu.a[0] = 0x2001;
        t.bus.0[0x2001..0x2005].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        t.code(&[0x2010]); // MOVE.L (A0),D0
        t.step();
        assert_eq!(t.cpu.d[0], 0x1122_3344);
        let mut t = T::new();
        t.cpu.a[1] = 0x2101;
        t.cpu.d[0] = 0xAABB_CCDD;
        t.code(&[0x2280]); // MOVE.L D0,(A1)
        t.step();
        assert_eq!(&t.bus.0[0x2101..0x2105], &[0xAA, 0xBB, 0xCC, 0xDD]);
        // An odd program counter still faults.
        let mut t = T::new();
        t.bus.write32(3 * 4, 0x3100);
        t.cpu.pc = 0x1001;
        t.step();
        assert_eq!(t.cpu.pc, 0x3100);
    }

    #[test]
    fn extb_and_link_long_and_rtd() {
        let mut t = T::new();
        t.cpu.d[0] = 0x1234_5680;
        t.code(&[0x49C0]).step();
        assert_eq!(t.cpu.d[0], 0xFFFF_FF80);
        assert_eq!(t.flags(), (true, false, false, false));
        // LINK.L A6,#-$12345
        let mut t = T::new();
        t.cpu.a[6] = 0xDEAD_0000;
        t.code(&[0x480E]).long(0xFFFE_DCBB).step();
        assert_eq!(t.cpu.a[6], 0xF000 - 4);
        assert_eq!(t.bus.read32(0xF000 - 4), 0xDEAD_0000);
        assert_eq!(t.cpu.a[7], (0xF000u32 - 4).wrapping_add(0xFFFE_DCBB));
        // RTD #8
        let mut t = T::new();
        t.cpu.a[7] = 0xE000;
        t.bus.write32(0xE000, 0x2000);
        t.code(&[0x4E74, 0x0008]).step();
        assert_eq!((t.cpu.pc, t.cpu.a[7]), (0x2000, 0xE000 + 4 + 8));
    }

    #[test]
    fn long_branches() {
        let mut t = T::new();
        t.code(&[0x60FF]).long(0x0000_1000).step(); // BRA.L
        assert_eq!(t.cpu.pc, 0x1002 + 0x1000);
        let mut t = T::new();
        t.code(&[0x61FF]).long(0x100).step(); // BSR.L
        assert_eq!(t.cpu.pc, 0x1002 + 0x100);
        assert_eq!(t.bus.read32(t.cpu.a[7]), 0x1006);
        let mut t = T::new();
        t.cpu.set_ccr(regs::Z as u8);
        t.code(&[0x67FF]).long(0x40).step(); // BEQ.L taken
        assert_eq!(t.cpu.pc, 0x1002 + 0x40);
        let mut t = T::new();
        t.code(&[0x67FF]).long(0x40).step(); // not taken
        assert_eq!(t.cpu.pc, 0x1006);
        let mut t = T::new();
        t.code(&[0x60FF]).long(0xFFFF_FF00).step();
        assert_eq!(t.cpu.pc, 0x1002u32.wrapping_sub(0x100));
    }

    #[test]
    fn mull_32_and_64_bit() {
        let mut t = T::new();
        t.cpu.d[0] = 100_000;
        t.cpu.d[1] = 50_000;
        t.code(&[0x4C01, 0x0000]).step(); // MULU.L D1,D0
        assert_eq!(t.cpu.d[0], 5_000_000_000u64 as u32);
        assert!(t.flags().2, "5e9 overflows 32 bits");
        let mut t = T::new();
        t.cpu.d[0] = 100_000;
        t.cpu.d[1] = 50_000;
        t.code(&[0x4C01, 0x0402]).step(); // MULU.L D1,D2:D0
        assert_eq!(
            (u64::from(t.cpu.d[2]) << 32) | u64::from(t.cpu.d[0]),
            5_000_000_000
        );
        assert!(!t.flags().2);
        let mut t = T::new();
        t.cpu.d[0] = (-3i32) as u32;
        t.cpu.d[1] = 7;
        t.code(&[0x4C01, 0x0800]).step(); // MULS.L D1,D0
        assert_eq!(t.cpu.d[0] as i32, -21);
        assert_eq!(t.flags(), (true, false, false, false));
        let mut t = T::new();
        t.cpu.d[0] = (-3i32) as u32;
        t.cpu.d[1] = 7;
        t.code(&[0x4C01, 0x0C02]).step(); // MULS.L D1,D2:D0
        assert_eq!(
            ((u64::from(t.cpu.d[2]) << 32) | u64::from(t.cpu.d[0])) as i64,
            -21
        );
        let mut t = T::new();
        t.cpu.d[0] = 0x4000_0000;
        t.cpu.d[1] = 4;
        t.code(&[0x4C01, 0x0800]).step();
        assert!(t.flags().2, "signed overflow");
    }

    #[test]
    fn divl_forms_and_overflow_and_zero() {
        // DIVU.L D1,D0 (32/32 -> quotient only)
        let mut t = T::new();
        t.cpu.d[0] = 1000;
        t.cpu.d[1] = 7;
        t.cpu.d[2] = 0x5555;
        t.code(&[0x4C41, 0x0000]).step();
        assert_eq!((t.cpu.d[0], t.cpu.d[2]), (142, 0x5555));
        // DIVUL.L D1,D2:D0 -> quotient D0, remainder D2
        let mut t = T::new();
        t.cpu.d[0] = 1000;
        t.cpu.d[1] = 7;
        t.code(&[0x4C41, 0x0002]).step();
        assert_eq!((t.cpu.d[0], t.cpu.d[2]), (142, 6));
        // DIVSL.L with negatives: the remainder has the dividend's sign.
        let mut t = T::new();
        t.cpu.d[0] = (-1000i32) as u32;
        t.cpu.d[1] = 7;
        t.code(&[0x4C41, 0x0802]).step();
        assert_eq!((t.cpu.d[0] as i32, t.cpu.d[2] as i32), (-142, -6));
        assert!(t.flags().0);
        // 64/32 overflow: D2:D0 = 2^40 / 1000 does not fit.
        let mut t = T::new();
        t.cpu.d[2] = 0x1000;
        t.cpu.d[0] = 0;
        t.cpu.d[1] = 1000;
        t.code(&[0x4C41, 0x0402]).step();
        assert!(t.flags().2, "quotient does not fit in 32 bits");
        assert_eq!((t.cpu.d[2], t.cpu.d[0]), (0x1000, 0), "operands untouched");
        // 64/32 that fits: 2^32 / 2^16.
        let mut t = T::new();
        t.cpu.d[2] = 0x1;
        t.cpu.d[0] = 0;
        t.cpu.d[1] = 0x1_0000;
        t.code(&[0x4C41, 0x0402]).step();
        assert!(!t.flags().2);
        assert_eq!((t.cpu.d[0], t.cpu.d[2]), (0x1_0000, 0));
        // Division by zero: vector 5, format-2 frame.
        let mut t = T::new();
        t.bus.write32(5 * 4, 0x3000);
        t.cpu.d[0] = 5;
        t.code(&[0x4C41, 0x0000]).step();
        assert_eq!(t.cpu.pc, 0x3000);
        let sp = t.cpu.a[7];
        assert_eq!(sp, 0xF000 - 12);
        assert_eq!(t.bus.read16(sp + 6), 0x2000 | 0x14);
        assert_eq!(t.bus.read32(sp + 2), 0x1004, "PC of the next instruction");
        assert_eq!(t.bus.read32(sp + 8), 0x1000, "address of the divide");
    }

    #[test]
    fn chk_long_and_chk2_cmp2() {
        let mut t = T::new();
        t.bus.write32(6 * 4, 0x3000);
        t.cpu.d[0] = 10;
        t.cpu.d[1] = 5;
        t.code(&[0x4101]).step(); // CHK.L D1,D0: 10 > 5
        assert_eq!(t.cpu.pc, 0x3000);
        let mut t = T::new();
        t.cpu.d[0] = 3;
        t.cpu.d[1] = 5;
        t.code(&[0x4101]).step();
        assert_eq!(t.cpu.pc, 0x1002);
        // CMP2.B (A0),D1 with bounds 10..20
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.0[0x2000] = 10;
        t.bus.0[0x2001] = 20;
        t.cpu.d[1] = 15;
        t.code(&[0x00D0, 0x1000]).step();
        assert_eq!((t.flags().1, t.flags().3), (false, false));
        t.cpu.d[1] = 10;
        t.code(&[0x00D0, 0x1000]).step();
        assert_eq!(
            (t.flags().1, t.flags().3),
            (true, false),
            "equal to a bound"
        );
        t.cpu.d[1] = 21;
        t.code(&[0x00D0, 0x1000]).step();
        assert!(t.flags().3, "out of range");
        // CHK2.W with signed bounds -5..5 and a value of -9 traps.
        let mut t = T::new();
        t.bus.write32(6 * 4, 0x3000);
        t.cpu.a[0] = 0x2000;
        t.bus.write16(0x2000, (-5i16) as u16);
        t.bus.write16(0x2002, 5);
        t.cpu.d[1] = (-9i16) as u16 as u32;
        t.code(&[0x02D0, 0x1800]).step();
        assert_eq!(t.cpu.pc, 0x3000);
        // Address registers are compared as full values (CMP2.L (A0),A2).
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.write32(0x2000, 0x1000);
        t.bus.write32(0x2004, 0x3000);
        t.cpu.a[2] = 0x2800;
        t.code(&[0x04D0, 0xA000]).step();
        assert!(!t.flags().3);
    }

    #[test]
    fn cas_and_cas2() {
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.write16(0x2000, 0x1111);
        t.cpu.d[0] = 0x1111; // compare
        t.cpu.d[1] = 0x2222; // update
        t.code(&[0x0CD0, 0x0040]).step(); // CAS.W D0,D1,(A0)
        assert!(t.flags().1);
        assert_eq!(t.bus.read16(0x2000), 0x2222);
        t.cpu.d[0] = 0x9999;
        t.code(&[0x0CD0, 0x0040]).step();
        assert!(!t.flags().1);
        assert_eq!(t.cpu.d[0] & 0xFFFF, 0x2222, "compare operand takes memory");
        // CAS2.W (A0),(A1): both match.
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.cpu.a[1] = 0x2100;
        t.bus.write16(0x2000, 0xAAAA);
        t.bus.write16(0x2100, 0xBBBB);
        t.cpu.d[0] = 0xAAAA;
        t.cpu.d[1] = 0xBBBB;
        t.cpu.d[2] = 0x1234;
        t.cpu.d[3] = 0x5678;
        t.code(&[0x0CFC, 0x8080, 0x90C1]).step();
        assert_eq!(
            (t.bus.read16(0x2000), t.bus.read16(0x2100)),
            (0x1234, 0x5678)
        );
        assert!(t.flags().1);
        // The second compare fails: nothing written, both compares loaded.
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.cpu.a[1] = 0x2100;
        t.bus.write16(0x2000, 0xAAAA);
        t.bus.write16(0x2100, 0xBBBB);
        t.cpu.d[0] = 0xAAAA;
        t.cpu.d[1] = 0x0000;
        t.cpu.d[2] = 0x1234;
        t.cpu.d[3] = 0x5678;
        t.code(&[0x0CFC, 0x8080, 0x90C1]).step();
        assert_eq!(
            (t.bus.read16(0x2000), t.bus.read16(0x2100)),
            (0xAAAA, 0xBBBB)
        );
        assert_eq!((t.cpu.d[0] & 0xFFFF, t.cpu.d[1] & 0xFFFF), (0xAAAA, 0xBBBB));
        assert!(!t.flags().1);
    }

    #[test]
    fn pack_unpk_and_trapcc() {
        let mut t = T::new();
        t.cpu.d[0] = 0x0305;
        t.code(&[0x8340, 0x0000]).step(); // PACK D0,D1,#0
        assert_eq!(t.cpu.d[1] & 0xFF, 0x35);
        let mut t = T::new();
        t.cpu.d[0] = 0x35;
        t.code(&[0x8380, 0x3030]).step(); // UNPK D0,D1,#$3030
        assert_eq!(t.cpu.d[1] & 0xFFFF, 0x3335);
        let mut t = T::new();
        t.cpu.a[0] = 0x2002;
        t.cpu.a[1] = 0x2101;
        t.bus.write16(0x2000, 0x0409);
        t.code(&[0x8348, 0x0000]).step(); // PACK -(A0),-(A1)
        assert_eq!((t.cpu.a[0], t.cpu.a[1]), (0x2000, 0x2100));
        assert_eq!(t.bus.0[0x2100], 0x49);
        let mut t = T::new();
        t.cpu.a[0] = 0x2001;
        t.cpu.a[1] = 0x2102;
        t.bus.0[0x2000] = 0x49;
        t.code(&[0x8388, 0x3030]).step(); // UNPK -(A0),-(A1),#$3030
        assert_eq!(t.bus.read16(0x2100), 0x3439);
        // TRAPT.W traps through vector 7 with a format-2 frame.
        let mut t = T::new();
        t.bus.write32(7 * 4, 0x3000);
        t.code(&[0x50FA, 0x1234]).step();
        assert_eq!(t.cpu.pc, 0x3000);
        assert_eq!(t.bus.read16(t.cpu.a[7] + 6), 0x2000 | 0x1C);
        // TRAPF and TRAPEQ (Z clear) fall through.
        let mut t = T::new();
        t.code(&[0x51FC, 0x57FC]).step();
        t.step();
        assert_eq!(t.cpu.pc, 0x1004);
        // TRAPT.L skips its long operand.
        let mut t = T::new();
        t.bus.write32(7 * 4, 0x3000);
        t.code(&[0x50FB]).long(0x1).step();
        assert_eq!(t.cpu.pc, 0x3000);
        assert_eq!(t.bus.read32(t.cpu.a[7] + 2), 0x1006);
    }

    #[test]
    fn movec_control_registers() {
        let mut t = T::new();
        t.cpu.d[0] = 0x4000;
        t.code(&[0x4E7B, 0x0801]).step(); // MOVEC D0,VBR
        assert_eq!(t.cpu.vbr, 0x4000);
        t.code(&[0x4E7A, 0x1801]).step(); // MOVEC VBR,D1
        assert_eq!(t.cpu.d[1], 0x4000);
        t.cpu.d[2] = 0xFFFF_FFFF;
        t.code(&[0x4E7B, 0x2002]).step(); // MOVEC D2,CACR (68030)
        assert_eq!(t.cpu.cacr, 0x3F1F & !0x0C0C);
        t.code(&[0x4E7A, 0x3002]).step();
        assert_eq!(t.cpu.d[3], 0x3F1F & !0x0C0C);
        t.cpu.d[4] = 5;
        t.code(&[0x4E7B, 0x4000, 0x4E7B, 0x4001]).step(); // SFC, then DFC
        t.step();
        assert_eq!((t.cpu.sfc, t.cpu.dfc), (5, 5));
        t.cpu.a[2] = 0x9999;
        t.code(&[0x4E7B, 0xA802]).step(); // MOVEC A2,CAAR
        assert_eq!(t.cpu.caar, 0x9999);
        // MOVES: memory in the spaces 1 to 6 is the bus's; the flags stay.
        let mut t = T::new();
        t.bus.write16(0x3000, 0xBEEF);
        t.cpu.d[1] = 0x1111_1111;
        t.cpu.d[4] = 5;
        t.code(&[0x4E7B, 0x4000, 0x4E7B, 0x4001]).step(); // SFC, DFC = 5
        t.step();
        t.code(&[0x0E78, 0x1000, 0x3000]).step(); // MOVES.W $3000.W,D1
        assert_eq!(t.cpu.d[1], 0x1111_BEEF);
        t.code(&[0x0E78, 0xA000, 0x3000]).step(); // MOVES.W $3000.W,A2
        assert_eq!(
            t.cpu.a[2], 0xFFFF_BEEF,
            "sign-extended into an address register"
        );
        t.cpu.d[3] = 0x1234_5678;
        t.code(&[0x0EB8, 0x3800, 0x3004]).step(); // MOVES.L D3,$3004.W
        assert_eq!(t.bus.read32(0x3004), 0x1234_5678);
        // Space 7 is the processor's: the coprocessor interface answers
        // when a floating-point unit is fitted, and it is a bus error
        // without one (how a ROM looks for the unit).
        t.cpu.d[4] = 7;
        t.code(&[0x4E7B, 0x4000]).step(); // SFC = 7
        t.cpu.fpu = crate::fpu::Fpu::attached();
        t.cpu.d[1] = 0xFFFF_FFFF;
        let pc = t.cpu.pc;
        t.code(&[0x0E79, 0x1000, 0x0002, 0x2000]).step(); // MOVES.W $22000.L,D1
        assert_eq!((t.cpu.d[1], t.cpu.pc), (0xFFFF_0000, pc + 8));
        t.cpu.fpu = crate::fpu::Fpu::default();
        t.bus.write32(8, 0x0000_5000); // the bus error vector
        t.code(&[0x0E79, 0x1000, 0x0002, 0x2000]).step();
        assert_eq!(t.cpu.pc, 0x5000, "no unit: a bus error");
        // In user mode it is privileged.
        let mut t = T::new();
        t.bus.write32(0x20, 0x0000_6000); // the privilege violation vector
        let sr = t.cpu.sr() & !0x2000;
        t.cpu.set_sr(sr);
        t.code(&[0x0E78, 0x1000, 0x3000]).step();
        assert_eq!(t.cpu.pc, 0x6000);
        // An unknown control register is illegal.
        let mut t = T::new();
        t.bus.write32(4 * 4, 0x3000);
        t.code(&[0x4E7B, 0x0005]).step();
        assert_eq!(t.cpu.pc, 0x3000);
        // User mode: privilege violation.
        let mut t = T::new();
        t.bus.write32(8 * 4, 0x3100);
        t.cpu.set_usp(0xE000);
        t.cpu.set_sr(0);
        t.code(&[0x4E7A, 0x0801]).step();
        assert_eq!(t.cpu.pc, 0x3100);
        // A 68020's CACR has only the enable and freeze bits.
        let mut t = T::with(Variant::M68020);
        t.cpu.d[0] = 0xFFFF_FFFF;
        t.code(&[0x4E7B, 0x0002]).step();
        assert_eq!(t.cpu.cacr, 0x3);
    }

    #[test]
    fn stack_pointers_m_bit_and_interrupt_frames() {
        let mut t = T::new();
        t.cpu.set_isp(0xF000);
        t.cpu.set_msp(0xE000);
        t.cpu.set_usp(0xD000);
        t.cpu.set_sr(regs::S | regs::M);
        assert_eq!(t.cpu.a[7], 0xE000);
        t.cpu.set_sr(regs::S);
        assert_eq!(t.cpu.a[7], 0xF000);
        t.cpu.set_sr(0);
        assert_eq!(t.cpu.a[7], 0xD000);
        assert_eq!(
            (t.cpu.isp(), t.cpu.msp(), t.cpu.usp()),
            (0xF000, 0xE000, 0xD000)
        );
        // An interrupt taken on the master stack: frame on MSP, then a
        // throwaway format-1 frame on the ISP.
        let mut t = T::new();
        t.cpu.set_isp(0xF000);
        t.cpu.set_msp(0xE000);
        t.cpu.set_sr(regs::S | regs::M);
        t.bus.write32((24 + 3) * 4, 0x3000);
        t.code(&[0x4E71]);
        t.cpu.set_ipl(3);
        t.step();
        assert_eq!(t.cpu.pc, 0x3000);
        assert_eq!(t.cpu.sr() & regs::M, 0, "M cleared");
        assert_eq!(t.cpu.msp(), 0xE000 - 8);
        assert_eq!(t.cpu.isp(), 0xF000 - 8);
        assert_eq!(t.bus.read16(0xF000 - 8 + 6), 0x1000 | (27 * 4));
        assert_eq!(t.bus.read16(0xE000 - 8 + 6), 27 * 4);
        assert_eq!(t.bus.read32(0xE000 - 8 + 2), 0x1000);
        // RTE unwinds both frames and restores M.
        t.cpu.set_ipl(0);
        t.bus.write16(0x3000, 0x4E73);
        t.step();
        assert_eq!(t.cpu.pc, 0x1000);
        assert_ne!(t.cpu.sr() & regs::M, 0);
        assert_eq!((t.cpu.a[7], t.cpu.isp()), (0xE000, 0xF000));
        // VBR relocates the vector table.
        let mut t = T::new();
        t.cpu.vbr = 0x4000;
        t.bus.write32(0x4000 + 4 * 4, 0x3200);
        t.code(&[0x4AFC]).step();
        assert_eq!(t.cpu.pc, 0x3200);
    }

    #[test]
    fn rte_skips_format_2_and_longer_frames() {
        let mut t = T::new();
        // Format 2: SR, PC, 0x2000|vector, instruction address.
        t.cpu.a[7] = 0xE000 - 12;
        t.bus.write16(0xE000 - 12, 0x2000);
        t.bus.write32(0xE000 - 10, 0x2222);
        t.bus.write16(0xE000 - 6, 0x2014);
        t.bus.write32(0xE000 - 4, 0x1111);
        t.code(&[0x4E73]).step();
        assert_eq!((t.cpu.pc, t.cpu.a[7]), (0x2222, 0xE000));
        // A bus error frame (format A, 32 bytes).
        let mut t = T::new();
        t.cpu.a[7] = 0xE000 - 32;
        t.bus.write16(0xE000 - 32, 0x2000);
        t.bus.write32(0xE000 - 30, 0x4444);
        t.bus.write16(0xE000 - 26, 0xA008);
        t.code(&[0x4E73]).step();
        assert_eq!((t.cpu.pc, t.cpu.a[7]), (0x4444, 0xE000));
    }

    #[test]
    fn bit_fields_in_registers() {
        // BFEXTU D0{4:8},D1
        let mut t = T::new();
        t.cpu.d[0] = 0x0AB0_0000;
        t.code(&[0xE9C0, 0x1108]).step();
        assert_eq!(t.cpu.d[1], 0xAB);
        // BFEXTS sign-extends and sets N.
        let mut t = T::new();
        t.cpu.d[0] = 0x0F80_0000;
        t.code(&[0xEBC0, 0x1108]).step();
        assert_eq!(t.cpu.d[1], 0xFFFF_FFF8);
        assert!(t.flags().0);
        // BFTST, BFCHG, BFCLR, BFSET on D0{4:8} (bits 27..20).
        let mut t = T::new();
        t.cpu.d[0] = 0x00F0_0000;
        t.code(&[0xE8C0, 0x0108]).step();
        assert!(!t.flags().1, "field is 0x0F: not zero");
        t.code(&[0xEAC0, 0x0108]).step();
        assert_eq!(t.cpu.d[0], 0x0F00_0000);
        t.code(&[0xECC0, 0x0108]).step();
        assert_eq!(t.cpu.d[0] & 0x0FF0_0000, 0);
        t.code(&[0xEEC0, 0x0108]).step();
        assert_eq!(t.cpu.d[0] & 0x0FF0_0000, 0x0FF0_0000);
        // BFINS D1,D0{4:8}
        let mut t = T::new();
        t.cpu.d[0] = 0xFFFF_FFFF;
        t.cpu.d[1] = 0x1234_5678;
        t.code(&[0xEFC0, 0x1108]).step();
        assert_eq!(t.cpu.d[0], 0xF78F_FFFF);
        // BFFFO D0{0:16},D1: first set bit at offset 5.
        let mut t = T::new();
        t.cpu.d[0] = 0x0400_0000;
        t.code(&[0xEDC0, 0x1010]).step();
        assert_eq!(t.cpu.d[1], 5);
        // No bit set: offset + width.
        let mut t = T::new();
        t.code(&[0xEDC0, 0x1010]).step();
        assert_eq!(t.cpu.d[1], 16);
        assert!(t.flags().1);
        // Offset and width from registers; the field wraps in a register.
        let mut t = T::new();
        t.cpu.d[0] = 0xF000_000F;
        t.cpu.d[2] = 28; // offset
        t.cpu.d[3] = 8; // width
        t.code(&[0xE9C0, 0x1000 | 0x0800 | (2 << 6) | 0x20 | 3])
            .step();
        assert_eq!(t.cpu.d[1], 0xFF);
        // Width 0 means 32.
        let mut t = T::new();
        t.cpu.d[0] = 0x8000_0001;
        t.code(&[0xE9C0, 0x1000]).step();
        assert_eq!(t.cpu.d[1], 0x8000_0001);
    }

    #[test]
    fn bit_fields_in_memory_cross_bytes_and_use_register_offsets() {
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.0[0x2000..0x2005].copy_from_slice(&[0x00, 0x0F, 0xFF, 0xF0, 0x00]);
        // BFEXTU (A0){12:12},D1
        t.code(&[0xE9D0, 0x1000 | (12 << 6) | 12]).step();
        assert_eq!(t.cpu.d[1], 0xFFF);
        // A 32-bit field at bit offset 4 spans five bytes.
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.0[0x2000..0x2005].copy_from_slice(&[0x0A, 0xBC, 0xDE, 0xF1, 0x20]);
        t.code(&[0xE9D0, 0x1000 | (4 << 6)]).step();
        assert_eq!(t.cpu.d[1], 0xABCD_EF12);
        // BFINS into memory with a negative register offset.
        let mut t = T::new();
        t.cpu.a[0] = 0x2002;
        t.cpu.d[2] = (-8i32) as u32; // one byte before A0
        t.cpu.d[1] = 0xAB;
        t.code(&[0xEFD0, 0x1000 | 0x0800 | (2 << 6) | 8]).step();
        assert_eq!(t.bus.0[0x2001], 0xAB);
        assert_eq!(t.bus.0[0x2002], 0);
        // BFSET / BFCLR / BFCHG touch only the field.
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.0[0x2000..0x2003].copy_from_slice(&[0xAA, 0xAA, 0xAA]);
        t.code(&[0xEED0, (6 << 6) | 12]).step(); // BFSET {6:12}
        assert_eq!(&t.bus.0[0x2000..0x2003], &[0xAB, 0xFF, 0xEA]);
        t.code(&[0xECD0, (6 << 6) | 12]).step(); // BFCLR
        assert_eq!(&t.bus.0[0x2000..0x2003], &[0xA8, 0x00, 0x2A]);
        t.code(&[0xEAD0, (6 << 6) | 12]).step(); // BFCHG
        assert_eq!(&t.bus.0[0x2000..0x2003], &[0xAB, 0xFF, 0xEA]);
        // BFFFO in memory returns the absolute offset.
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.0[0x2000] = 0x00;
        t.bus.0[0x2001] = 0x08;
        t.code(&[0xEDD0, 0x1000 | (8 << 6) | 8]).step();
        assert_eq!(t.cpu.d[1], 8 + 4);
    }

    #[test]
    fn brief_index_with_scale() {
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.cpu.d[1] = 3;
        t.bus.write32(0x2000 + 8 + 3 * 4, 0xCAFE_F00D);
        t.code(&[0x2430, 0x1C08]).step(); // MOVE.L (8,A0,D1.L*4),D2
        assert_eq!(t.cpu.d[2], 0xCAFE_F00D);
        // A .W index is sign-extended: D1 = $FFFF is -1, scale 2.
        let mut t = T::new();
        t.cpu.a[0] = 0x2100;
        t.cpu.d[1] = 0xFFFF;
        t.bus.write32(0x2100 - 2, 0x1357_9BDF);
        t.code(&[0x2430, 0x1200]).step();
        assert_eq!(t.cpu.d[2], 0x1357_9BDF);
    }

    #[test]
    fn full_extension_words_and_memory_indirect() {
        // (bd.L,A0) with the index suppressed.
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.write32(0x2100, 0x1111_2222);
        t.code(&[0x2430, 0x0170]).long(0x100).step();
        assert_eq!(t.cpu.d[2], 0x1111_2222);
        // Base suppressed: absolute bd.
        let mut t = T::new();
        t.cpu.a[0] = 0x9999;
        t.bus.write32(0x2100, 0x3333_4444);
        t.code(&[0x2430, 0x01F0]).long(0x2100).step();
        assert_eq!(t.cpu.d[2], 0x3333_4444);
        // Pre-indexed: ([bd.W,A0,D1.L],od.W)
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.cpu.d[1] = 8;
        t.bus.write32(0x2000 + 0x10 + 8, 0x2400);
        t.bus.write32(0x2400 + 4, 0xAAAA_BBBB);
        t.code(&[0x2430, 0x1922, 0x0010, 0x0004]).step();
        assert_eq!(t.cpu.d[2], 0xAAAA_BBBB);
        // Post-indexed: ([bd.W,A0],D1.L,od.W)
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.cpu.d[1] = 8;
        t.bus.write32(0x2000 + 0x10, 0x2400);
        t.bus.write32(0x2400 + 8 + 4, 0xCCCC_DDDD);
        t.code(&[0x2430, 0x1926, 0x0010, 0x0004]).step();
        assert_eq!(t.cpu.d[2], 0xCCCC_DDDD);
        // Memory indirect with the index suppressed and no displacements.
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.write32(0x2000, 0x2600);
        t.bus.write32(0x2600, 0x5555_6666);
        t.code(&[0x2430, 0x0151]).step();
        assert_eq!(t.cpu.d[2], 0x5555_6666);
        // A reserved encoding is illegal.
        let mut t = T::new();
        t.bus.write32(4 * 4, 0x3000);
        t.code(&[0x2430, 0x0114]).step(); // null bd size is reserved (iis 4)
        assert_eq!(t.cpu.pc, 0x3000);
    }

    #[test]
    fn pc_relative_full_and_brief_format() {
        // MOVE.L (bd.W,PC),D0, index suppressed; the PC base is the
        // extension word's address.
        let mut t = T::new();
        t.bus.write32(0x1100, 0x7777_8888);
        t.code(&[0x203B, 0x0160, (0x1100u32 - 0x1002) as u16])
            .step();
        assert_eq!(t.cpu.d[0], 0x7777_8888);
        // Brief format with a scaled index.
        let mut t = T::new();
        t.cpu.d[1] = 2;
        t.bus.write32(0x1002 + 4 + 2 * 4, 0x9999_0000);
        t.code(&[0x203B, 0x1C04]).step();
        assert_eq!(t.cpu.d[0], 0x9999_0000);
    }

    #[test]
    fn jsr_through_a_memory_indirect_operand() {
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.write32(0x2000, 0x3000);
        t.code(&[0x4EB0, 0x0151]).step(); // JSR ([A0])
        assert_eq!(t.cpu.pc, 0x3000);
        assert_eq!(t.bus.read32(t.cpu.a[7]), 0x1004);
    }

    #[test]
    fn tst_accepts_an_address_register_from_the_68020_up_only() {
        // TST.L A0 / TST.W A0 (the byte form stays illegal).
        let mut t = T::new();
        t.cpu.a[0] = 0x8000_0000;
        t.code(&[0x4A88]).step();
        assert_eq!(t.flags(), (true, false, false, false));
        let mut t = T::new();
        t.cpu.a[0] = 0x1_0000;
        t.code(&[0x4A48]).step(); // TST.W A0 reads the low word: zero
        assert_eq!(t.flags(), (false, true, false, false));
        let mut t = T::with(Variant::M68000);
        t.bus.write32(4 * 4, 0x3000);
        t.code(&[0x4A88]).step();
        assert_eq!(
            t.cpu.pc, 0x3000,
            "a 68000 takes the illegal instruction exception"
        );
    }

    #[test]
    fn cmpi_takes_a_pc_relative_operand_from_the_68020_up_only() {
        // CMPI.W #$1234,(d16,PC): the base is the displacement's address.
        let mut t = T::new();
        t.bus.write16(0x1100, 0x1234);
        t.code(&[0x0C7A, 0x1234, (0x1100u32 - 0x1004) as u16])
            .step();
        assert_eq!(t.cpu.pc, 0x1006);
        assert_eq!(t.flags(), (false, true, false, false));
        // The other immediate operations still refuse it.
        let mut t = T::new();
        t.bus.write32(4 * 4, 0x3000);
        t.code(&[0x047A, 0x1234, 0x00FC]).step(); // SUBI.W #,(d16,PC)
        assert_eq!(t.cpu.pc, 0x3000);
        let mut t = T::with(Variant::M68000);
        t.bus.write32(4 * 4, 0x3000);
        t.code(&[0x0C7A, 0x1234, 0x00FC]).step();
        assert_eq!(t.cpu.pc, 0x3000, "illegal on a 68000");
    }

    #[test]
    fn a_reset_keeps_the_processor_family_and_the_fpu() {
        let mut t = T::new();
        t.cpu.fpu = crate::fpu::Fpu::attached();
        t.bus.write32(0, 0x8000);
        t.bus.write32(4, 0x1000);
        t.cpu.reset(&mut t.bus);
        assert_eq!(t.cpu.variant, Variant::M68030);
        assert!(t.cpu.fpu.present);
        assert_eq!((t.cpu.a[7], t.cpu.pc), (0x8000, 0x1000));
    }
}
