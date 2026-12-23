//! Integer, branch, load/store and system instructions.

use crate::{msr, program, Access, Bus, Cpu, CpuModel, Exc};

const XER_SO: u32 = 0x8000_0000;
const XER_OV: u32 = 0x4000_0000;
const XER_CA: u32 = 0x2000_0000;

/// Mask of ones from bit `mb` to bit `me` (bit 0 is the most significant),
/// wrapping when `mb > me`.
pub(crate) fn rot_mask(mb: u32, me: u32) -> u32 {
    let a = 0xFFFF_FFFFu32 >> mb;
    let b = 0xFFFF_FFFFu32 << (31 - me);
    if mb <= me {
        a & b
    } else {
        a | b
    }
}

/// `a + b + cin` with the carry out and signed overflow.
pub(crate) fn add_c(a: u32, b: u32, cin: u32) -> (u32, bool, bool) {
    let wide = u64::from(a) + u64::from(b) + u64::from(cin);
    let r = wide as u32;
    (r, wide > 0xFFFF_FFFF, ((a ^ r) & (b ^ r)) >> 31 != 0)
}

impl Cpu {
    #[inline]
    pub(crate) fn rd(i: u32) -> usize {
        ((i >> 21) & 31) as usize
    }
    #[inline]
    pub(crate) fn ra(i: u32) -> usize {
        ((i >> 16) & 31) as usize
    }
    #[inline]
    pub(crate) fn rb(i: u32) -> usize {
        ((i >> 11) & 31) as usize
    }

    /// CR0 from a result (and XER[SO]).
    pub(crate) fn set_cr0(&mut self, v: u32) {
        let mut f = if (v as i32) < 0 {
            8
        } else if v == 0 {
            2
        } else {
            4
        };
        if self.xer & XER_SO != 0 {
            f |= 1;
        }
        self.set_cr_field(0, f);
    }

    pub(crate) fn set_cr_field(&mut self, n: u32, v: u32) {
        let sh = 28 - 4 * n;
        self.cr = (self.cr & !(0xF << sh)) | ((v & 0xF) << sh);
    }

    pub(crate) fn cr_field(&self, n: u32) -> u32 {
        (self.cr >> (28 - 4 * n)) & 0xF
    }

    pub(crate) fn cr_bit(&self, b: u32) -> bool {
        (self.cr >> (31 - b)) & 1 != 0
    }

    fn set_cr_bit(&mut self, b: u32, v: bool) {
        let m = 1u32 << (31 - b);
        if v {
            self.cr |= m;
        } else {
            self.cr &= !m;
        }
    }

    pub(crate) fn ca(&self) -> u32 {
        u32::from(self.xer & XER_CA != 0)
    }

    pub(crate) fn set_ca(&mut self, c: bool) {
        if c {
            self.xer |= XER_CA;
        } else {
            self.xer &= !XER_CA;
        }
    }

    pub(crate) fn set_ov(&mut self, ov: bool) {
        if ov {
            self.xer |= XER_OV | XER_SO;
        } else {
            self.xer &= !XER_OV;
        }
    }

    /// Store a result in rD and update CR0 when Rc is set.
    pub(crate) fn finish(&mut self, i: u32, d: usize, v: u32) {
        self.gpr[d] = v;
        if i & 1 != 0 {
            self.set_cr0(v);
        }
    }

    /// rA, or 0 for register 0 (without a branch: which register it is
    /// varies from one instruction to the next and predicts badly).
    #[inline(always)]
    pub(crate) fn base(&self, r: usize) -> u32 {
        self.gpr[r] & u32::from(r != 0).wrapping_neg()
    }

    fn require_super(&self) -> Result<(), Exc> {
        if self.msr & msr::PR != 0 {
            Err(Exc::Program(program::PRIVILEGED))
        } else {
            Ok(())
        }
    }

    pub(crate) fn compare(&mut self, crf: u32, a: i64, b: i64) {
        let mut f = if a < b {
            8
        } else if a > b {
            4
        } else {
            2
        };
        if self.xer & XER_SO != 0 {
            f |= 1;
        }
        self.set_cr_field(crf, f);
    }

    pub(crate) fn branch_cond(&mut self, bo: u32, bi: u32) -> bool {
        if bo & 4 == 0 {
            self.ctr = self.ctr.wrapping_sub(1);
        }
        let ctr_ok = bo & 4 != 0 || ((self.ctr != 0) == (bo & 2 == 0));
        let cond_ok = bo & 0x10 != 0 || self.cr_bit(bi) == (bo & 8 != 0);
        ctr_ok && cond_ok
    }

    pub(crate) fn execute<B: Bus>(&mut self, bus: &mut B, i: u32) -> Result<(), Exc> {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        let simm = i as i16 as i32 as u32;
        let uimm = i & 0xFFFF;
        match i >> 26 {
            3 => self.trap((i >> 21) & 31, self.gpr[a], simm)?,
            6 => {
                if !bus.emulator_call(self, i) {
                    return Err(Exc::Program(program::ILLEGAL));
                }
            }
            7 => self.gpr[d] = (self.gpr[a] as i32).wrapping_mul(simm as i32) as u32,
            8 => {
                let (r, c, _) = add_c(!self.gpr[a], simm, 1);
                self.set_ca(c);
                self.gpr[d] = r;
            }
            10 => self.compare((i >> 23) & 7, i64::from(self.gpr[a]), i64::from(uimm)),
            11 => self.compare(
                (i >> 23) & 7,
                i64::from(self.gpr[a] as i32),
                i64::from(simm as i32),
            ),
            12 | 13 => {
                let (r, c, _) = add_c(self.gpr[a], simm, 0);
                self.set_ca(c);
                self.gpr[d] = r;
                if i >> 26 == 13 {
                    self.set_cr0(r);
                }
            }
            14 => self.gpr[d] = self.base(a).wrapping_add(simm),
            15 => self.gpr[d] = self.base(a).wrapping_add(uimm << 16),
            16 => {
                let take = self.branch_cond(d as u32, a as u32);
                if i & 1 != 0 {
                    self.lr = self.pc.wrapping_add(4);
                }
                if take {
                    let disp = (i & 0xFFFC) as i16 as i32 as u32;
                    self.next_pc = if i & 2 != 0 {
                        disp
                    } else {
                        self.pc.wrapping_add(disp)
                    };
                }
            }
            17 => return Err(Exc::Syscall),
            18 => {
                let disp = (((i & 0x03FF_FFFC) << 6) as i32 >> 6) as u32;
                if i & 1 != 0 {
                    self.lr = self.pc.wrapping_add(4);
                }
                self.next_pc = if i & 2 != 0 {
                    disp
                } else {
                    self.pc.wrapping_add(disp)
                };
            }
            19 => self.group19(i)?,
            20 => {
                let m = rot_mask((i >> 6) & 31, (i >> 1) & 31);
                let r = self.gpr[d].rotate_left((i >> 11) & 31);
                let v = (r & m) | (self.gpr[a] & !m);
                self.finish(i, a, v);
            }
            21 => {
                let m = rot_mask((i >> 6) & 31, (i >> 1) & 31);
                let v = self.gpr[d].rotate_left((i >> 11) & 31) & m;
                self.finish(i, a, v);
            }
            23 => {
                let m = rot_mask((i >> 6) & 31, (i >> 1) & 31);
                let v = self.gpr[d].rotate_left(self.gpr[b] & 31) & m;
                self.finish(i, a, v);
            }
            24 => self.gpr[a] = self.gpr[d] | uimm,
            25 => self.gpr[a] = self.gpr[d] | (uimm << 16),
            26 => self.gpr[a] = self.gpr[d] ^ uimm,
            27 => self.gpr[a] = self.gpr[d] ^ (uimm << 16),
            28 => {
                let v = self.gpr[d] & uimm;
                self.gpr[a] = v;
                self.set_cr0(v);
            }
            29 => {
                let v = self.gpr[d] & (uimm << 16);
                self.gpr[a] = v;
                self.set_cr0(v);
            }
            4 if self.model.has_altivec() => self.altivec(i)?,
            9 | 22 if self.model == CpuModel::Ppc601 => self.power_primary(i),
            31 => self.group31(bus, i)?,
            32..=47 => self.load_store_imm(bus, i)?,
            48..=55 => {
                self.fp_check()?;
                self.fp_load_store_imm(bus, i)?;
            }
            59 => {
                self.fp_check()?;
                self.fp_group59(i)?;
            }
            63 => {
                self.fp_check()?;
                self.fp_group63(i)?;
            }
            _ => return Err(Exc::Program(program::ILLEGAL)),
        }
        Ok(())
    }

    pub(crate) fn trap(&mut self, to: u32, a: u32, b: u32) -> Result<(), Exc> {
        let (sa, sb) = (a as i32, b as i32);
        let hit = (to & 0x10 != 0 && sa < sb)
            || (to & 8 != 0 && sa > sb)
            || (to & 4 != 0 && a == b)
            || (to & 2 != 0 && a < b)
            || (to & 1 != 0 && a > b);
        if hit {
            Err(Exc::Program(program::TRAP))
        } else {
            Ok(())
        }
    }

    fn group19(&mut self, i: u32) -> Result<(), Exc> {
        let (d, a, b) = ((i >> 21) & 31, (i >> 16) & 31, (i >> 11) & 31);
        match (i >> 1) & 0x3FF {
            0 => {
                let v = self.cr_field(a >> 2);
                self.set_cr_field(d >> 2, v);
            }
            16 | 528 => {
                let target = if (i >> 1) & 0x3FF == 16 {
                    self.lr
                } else {
                    self.ctr
                } & !3;
                let take = if (i >> 1) & 0x3FF == 16 {
                    self.branch_cond(d, a)
                } else {
                    // bcctr never decrements CTR.
                    d & 0x10 != 0 || self.cr_bit(a) == (d & 8 != 0)
                };
                if i & 1 != 0 {
                    self.lr = self.pc.wrapping_add(4);
                }
                if take {
                    self.next_pc = target;
                }
            }
            50 => {
                self.require_super()?;
                // SRR1 bits 1-4 and 10-15 hold an exception's flags, not
                // MSR bits: `rfi` does not copy them, so POW and ILE (bits
                // 13 and 15) keep their values. A privileged-instruction
                // program exception's flag is POW's bit.
                let w = self.msr_writable() & !(msr::POW | msr::ILE);
                self.msr = (self.msr & !w) | (self.srr1 & w);
                self.next_pc = self.srr0 & !3;
            }
            150 => {} // isync
            xo @ (33 | 129 | 193 | 225 | 257 | 289 | 417 | 449) => {
                let (x, y) = (self.cr_bit(a), self.cr_bit(b));
                let r = match xo {
                    33 => !(x | y),
                    129 => x & !y,
                    193 => x ^ y,
                    225 => !(x & y),
                    257 => x & y,
                    289 => !(x ^ y),
                    417 => x | !y,
                    _ => x | y,
                };
                self.set_cr_bit(d, r);
            }
            _ => return Err(Exc::Program(program::ILLEGAL)),
        }
        Ok(())
    }

    /// Opcodes 32-47: D-form integer loads and stores.
    fn load_store_imm<B: Bus>(&mut self, bus: &mut B, i: u32) -> Result<(), Exc> {
        let (d, a) = (Self::rd(i), Self::ra(i));
        let op = i >> 26;
        let disp = i as i16 as i32 as u32;
        let update = matches!(op, 33 | 35 | 37 | 39 | 41 | 43 | 45);
        let ea = if update { self.gpr[a] } else { self.base(a) }.wrapping_add(disp);
        match op {
            32 | 33 => self.gpr[d] = self.load(bus, ea, 4)?,
            34 | 35 => self.gpr[d] = self.load(bus, ea, 1)?,
            40 | 41 => self.gpr[d] = self.load(bus, ea, 2)?,
            42 | 43 => self.gpr[d] = self.load(bus, ea, 2)? as u16 as i16 as i32 as u32,
            36 | 37 => self.store(bus, ea, 4, self.gpr[d])?,
            38 | 39 => self.store(bus, ea, 1, self.gpr[d])?,
            44 | 45 => self.store(bus, ea, 2, self.gpr[d])?,
            46 => {
                if ea & 3 != 0 {
                    return Err(Exc::Alignment { dar: ea, dsisr: 0 });
                }
                for r in d..32 {
                    self.gpr[r] = self.load(bus, ea.wrapping_add(4 * (r - d) as u32), 4)?;
                }
            }
            47 => {
                if ea & 3 != 0 {
                    return Err(Exc::Alignment { dar: ea, dsisr: 0 });
                }
                for r in d..32 {
                    self.store(bus, ea.wrapping_add(4 * (r - d) as u32), 4, self.gpr[r])?;
                }
            }
            _ => unreachable!(),
        }
        // A load into rA with update is invalid; the update wins here.
        if update {
            self.gpr[a] = ea;
        }
        Ok(())
    }

    /// X-form (opcode 31).
    fn group31<B: Bus>(&mut self, bus: &mut B, i: u32) -> Result<(), Exc> {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        let xo = (i >> 1) & 0x3FF;
        let ra_or0 = self.base(a);
        let rc = i & 1 != 0;
        match xo {
            0 | 32 => {
                let (x, y) = (self.gpr[a], self.gpr[b]);
                if xo == 0 {
                    self.compare((i >> 23) & 7, i64::from(x as i32), i64::from(y as i32));
                } else {
                    self.compare((i >> 23) & 7, i64::from(x), i64::from(y));
                }
            }
            4 => self.trap(d as u32, self.gpr[a], self.gpr[b])?,
            19 => self.gpr[d] = self.cr,
            83 => {
                self.require_super()?;
                self.gpr[d] = self.msr;
            }
            146 => {
                self.require_super()?;
                let w = self.msr_writable();
                self.msr = (self.msr & !w) | (self.gpr[d] & w);
            }
            144 => {
                let crm = (i >> 12) & 0xFF;
                let mut m = 0u32;
                for k in 0..8 {
                    if crm & (0x80 >> k) != 0 {
                        m |= 0xF << (28 - 4 * k);
                    }
                }
                self.cr = (self.cr & !m) | (self.gpr[d] & m);
            }
            512 => {
                self.set_cr_field((i >> 23) & 7, self.xer >> 28);
                self.xer &= 0x0FFF_FFFF;
            }
            339 | 467 => {
                let n = ((i >> 16) & 31) | ((i >> 6) & 0x3E0);
                if n & 0x10 != 0 {
                    self.require_super()?;
                }
                if xo == 339 {
                    self.gpr[d] = self.read_spr(n);
                } else {
                    self.write_spr(n, self.gpr[d]);
                }
            }
            371 => {
                let n = ((i >> 16) & 31) | ((i >> 6) & 0x3E0);
                self.gpr[d] = match n {
                    268 => self.tb as u32,
                    269 => (self.tb >> 32) as u32,
                    _ => return Err(Exc::Program(program::ILLEGAL)),
                };
            }
            210 | 595 | 242 | 659 => {
                self.require_super()?;
                match xo {
                    210 => {
                        let old = std::mem::replace(&mut self.sr[a & 15], self.gpr[d]);
                        self.mapping_written(old, self.gpr[d], crate::Mapping::Segment(a & 15));
                    }
                    595 => self.gpr[d] = self.sr[a & 15],
                    242 => {
                        let n = (self.gpr[b] >> 28) as usize;
                        let old = std::mem::replace(&mut self.sr[n], self.gpr[d]);
                        self.mapping_written(old, self.gpr[d], crate::Mapping::Segment(n));
                    }
                    _ => self.gpr[d] = self.sr[(self.gpr[b] >> 28) as usize],
                }
            }
            // Cache and ordering instructions: no cache is modelled, so
            // the hints (dcbtst, dcbt, dcba), sync and eieio do nothing.
            // dcba (allocate a line, its contents undefined) is optional
            // in the architecture and may do nothing; it never faults. The
            // 750 and 7400 have it, and Mac OS X 10.2's libSystem runs it
            // when it times its bcopy (a program exception there killed
            // init; docs/ppc-g4.md).
            246 | 278 | 598 | 758 | 854 => {}
            // dcbst, dcbf and icbi do nothing to a cache either. Their
            // address is translated as a load's is, which marks a mapped
            // page referenced; one that is not mapped is passed over
            // without the DSI the processor's manuals describe: with the
            // DSI, Mac OS 9.2.2 does not start properly (it runs `dcbf`
            // down ranges of pages that have no mapping; docs/ppc-core.md,
            // the 2026-12-10 audit).
            54 | 86 | 982 => {
                let ea = ra_or0.wrapping_add(self.gpr[b]);
                let _ = self.translate_fault(bus, ea, Access::Read);
            }
            // dcbi: supervisor only, and checked like a store.
            470 => {
                self.require_super()?;
                let ea = ra_or0.wrapping_add(self.gpr[b]);
                self.translate_fault(bus, ea, Access::Write)
                    .map_err(|f| Self::data_fault(ea, Access::Write, f))?;
            }
            // tlbsync: supervisor only; one processor, nothing to wait for.
            566 => self.require_super()?,
            // tlbie: the translations of the address's class of pages.
            306 => {
                self.require_super()?;
                self.jit_counts.0[crate::JitCounts::MAP_TLBIE] += 1;
                self.tlbie(self.gpr[b]);
            }
            // tlbia: the whole translation cache.
            370 => {
                self.require_super()?;
                self.jit_counts.0[crate::JitCounts::MAP_TLBIA] += 1;
                self.flush_tlb();
            }
            1014 => {
                let ea = ra_or0.wrapping_add(self.gpr[b]) & !31;
                // The line is checked like a store; a line that belongs to
                // a device gets no zeros (see `Bus::is_device`).
                let pa = self
                    .translate_fault(bus, ea, Access::Write)
                    .map_err(|f| Self::data_fault(ea, Access::Write, f))?;
                if !bus.is_device(pa) {
                    for k in 0..8 {
                        self.store(bus, ea + 4 * k, 4, 0)?;
                    }
                }
            }
            // Logical and shift group: result goes to rA.
            28 | 60 | 124 | 284 | 316 | 412 | 444 | 476 => {
                let (s, t) = (self.gpr[d], self.gpr[b]);
                let v = match xo {
                    28 => s & t,
                    60 => s & !t,
                    124 => !(s | t),
                    284 => !(s ^ t),
                    316 => s ^ t,
                    412 => s | !t,
                    444 => s | t,
                    _ => !(s & t),
                };
                self.finish(i, a, v);
            }
            24 | 536 => {
                let n = self.gpr[b] & 0x3F;
                let v = if n > 31 {
                    0
                } else if xo == 24 {
                    self.gpr[d] << n
                } else {
                    self.gpr[d] >> n
                };
                self.finish(i, a, v);
            }
            792 | 824 => {
                let n = if xo == 792 {
                    self.gpr[b] & 0x3F
                } else {
                    b as u32
                };
                let s = self.gpr[d] as i32;
                let (v, ca) = if n > 31 {
                    ((s >> 31) as u32, s < 0)
                } else {
                    (
                        (s >> n) as u32,
                        s < 0 && (s as u32) & ((1u32 << n) - 1) != 0,
                    )
                };
                self.set_ca(ca);
                self.finish(i, a, v);
            }
            26 => {
                let v = self.gpr[d].leading_zeros();
                self.finish(i, a, v);
            }
            922 => {
                let v = self.gpr[d] as u16 as i16 as i32 as u32;
                self.finish(i, a, v);
            }
            954 => {
                let v = self.gpr[d] as u8 as i8 as i32 as u32;
                self.finish(i, a, v);
            }
            // Loads and stores, indexed.
            20 => {
                let ea = ra_or0.wrapping_add(self.gpr[b]);
                if ea & 3 != 0 {
                    return Err(Exc::Alignment { dar: ea, dsisr: 0 });
                }
                self.gpr[d] = self.load(bus, ea, 4)?;
                self.reservation.set(ea);
            }
            150 => {
                let ea = ra_or0.wrapping_add(self.gpr[b]);
                if ea & 3 != 0 {
                    return Err(Exc::Alignment { dar: ea, dsisr: 0 });
                }
                let ok = self.reservation.take() == Some(ea);
                if ok {
                    self.store(bus, ea, 4, self.gpr[d])?;
                }
                let so = self.xer & XER_SO != 0;
                self.set_cr_field(0, if ok { 2 } else { 0 } | u32::from(so));
            }
            23 | 55 | 87 | 119 | 279 | 311 | 343 | 375 | 151 | 183 | 215 | 247 | 407 | 439
            | 534 | 790 | 662 | 918 => self.indexed(bus, i, xo)?,
            597 | 533 | 725 | 661 => self.string(bus, i, xo)?,
            // AltiVec loads, stores and data stream hints (7400).
            6 | 7 | 38 | 39 | 71 | 103 | 135 | 167 | 199 | 231 | 359 | 487 | 342 | 374 | 822
                if self.model.has_altivec() =>
            {
                self.vec_load_store(bus, i, xo)?
            }
            535 | 567 | 599 | 631 | 663 | 695 | 727 | 759 | 983 => {
                self.fp_check()?;
                self.fp_indexed(bus, i, xo)?;
            }
            _ => {
                if self.model == CpuModel::Ppc601 {
                    if let Some(r) = self.power31(bus, i, xo) {
                        return r;
                    }
                }
                if xo & 0x200 != 0 {
                    // The OE variants of the arithmetic group.
                    return self.arith(i, xo & 0x1FF, true);
                }
                return self.arith(i, xo, false);
            }
        }
        let _ = rc;
        Ok(())
    }

    fn indexed<B: Bus>(&mut self, bus: &mut B, i: u32, xo: u32) -> Result<(), Exc> {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        let update = matches!(xo, 55 | 119 | 311 | 375 | 183 | 247 | 439);
        let ea = if update { self.gpr[a] } else { self.base(a) }.wrapping_add(self.gpr[b]);
        match xo {
            23 | 55 => self.gpr[d] = self.load(bus, ea, 4)?,
            87 | 119 => self.gpr[d] = self.load(bus, ea, 1)?,
            279 | 311 => self.gpr[d] = self.load(bus, ea, 2)?,
            343 | 375 => self.gpr[d] = self.load(bus, ea, 2)? as u16 as i16 as i32 as u32,
            151 | 183 => self.store(bus, ea, 4, self.gpr[d])?,
            215 | 247 => self.store(bus, ea, 1, self.gpr[d])?,
            407 | 439 => self.store(bus, ea, 2, self.gpr[d])?,
            534 => self.gpr[d] = self.load(bus, ea, 4)?.swap_bytes(),
            790 => self.gpr[d] = u32::from((self.load(bus, ea, 2)? as u16).swap_bytes()),
            662 => self.store(bus, ea, 4, self.gpr[d].swap_bytes())?,
            _ => self.store(bus, ea, 2, u32::from((self.gpr[d] as u16).swap_bytes()))?,
        }
        if update {
            self.gpr[a] = ea;
        }
        Ok(())
    }

    /// lswi, lswx, stswi, stswx.
    fn string<B: Bus>(&mut self, bus: &mut B, i: u32, xo: u32) -> Result<(), Exc> {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        let (ea, n) = match xo {
            597 | 725 => {
                let nb = (i >> 11) & 31;
                (self.base(a), if nb == 0 { 32 } else { nb })
            }
            _ => (self.base(a).wrapping_add(self.gpr[b]), self.xer & 0x7F),
        };
        let mut reg = d;
        for k in 0..n {
            let sh = 24 - 8 * (k % 4);
            if xo == 597 || xo == 533 {
                if k % 4 == 0 {
                    self.gpr[reg] = 0;
                }
                let v = self.load(bus, ea.wrapping_add(k), 1)?;
                self.gpr[reg] |= v << sh;
            } else {
                let v = (self.gpr[reg] >> sh) & 0xFF;
                self.store(bus, ea.wrapping_add(k), 1, v)?;
            }
            if k % 4 == 3 {
                reg = (reg + 1) & 31;
            }
        }
        Ok(())
    }

    /// The XO-form arithmetic group; `oe` says the OE bit selected the
    /// variant (it is also bit 10 of the instruction).
    pub(crate) fn arith(&mut self, i: u32, xo: u32, oe: bool) -> Result<(), Exc> {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        let (x, y) = (self.gpr[a], self.gpr[b]);
        let ca = self.ca();
        let (r, carry, ov): (u32, Option<bool>, bool) = match xo {
            266 => {
                let (r, _, o) = add_c(x, y, 0);
                (r, None, o)
            }
            10 => {
                let (r, c, o) = add_c(x, y, 0);
                (r, Some(c), o)
            }
            138 => {
                let (r, c, o) = add_c(x, y, ca);
                (r, Some(c), o)
            }
            202 => {
                let (r, c, o) = add_c(x, 0, ca);
                (r, Some(c), o)
            }
            234 => {
                let (r, c, o) = add_c(x, 0xFFFF_FFFF, ca);
                (r, Some(c), o)
            }
            40 => {
                let (r, _, o) = add_c(!x, y, 1);
                (r, None, o)
            }
            8 => {
                let (r, c, o) = add_c(!x, y, 1);
                (r, Some(c), o)
            }
            136 => {
                let (r, c, o) = add_c(!x, y, ca);
                (r, Some(c), o)
            }
            200 => {
                let (r, c, o) = add_c(!x, 0, ca);
                (r, Some(c), o)
            }
            232 => {
                let (r, c, o) = add_c(!x, 0xFFFF_FFFF, ca);
                (r, Some(c), o)
            }
            104 => (x.wrapping_neg(), None, x == 0x8000_0000),
            235 => {
                let w = i64::from(x as i32) * i64::from(y as i32);
                (w as u32, None, w != i64::from(w as i32))
            }
            75 => (
                ((i64::from(x as i32) * i64::from(y as i32)) >> 32) as u32,
                None,
                false,
            ),
            11 => (((u64::from(x) * u64::from(y)) >> 32) as u32, None, false),
            491 => {
                if y == 0 || (x == 0x8000_0000 && y == 0xFFFF_FFFF) {
                    (0, None, true)
                } else {
                    ((x as i32 / y as i32) as u32, None, false)
                }
            }
            459 => (x.checked_div(y).unwrap_or(0), None, y == 0),
            _ => return Err(Exc::Program(program::ILLEGAL)),
        };
        if let Some(c) = carry {
            self.set_ca(c);
        }
        if oe {
            self.set_ov(ov);
        }
        self.finish(i, d, r);
        Ok(())
    }
}
