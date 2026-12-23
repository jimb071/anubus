//! The floating-point unit: FPR loads and stores and the double and single
//! precision arithmetic of opcodes 59 and 63.
//!
//! Arithmetic runs on the host's IEEE doubles (singles are rounded through
//! `f32`). FPSCR keeps the rounding mode, FPRF/FPCC, and the sticky FX bit;
//! the individual exception flags and enables are stored but not raised.

use crate::{msr, program, Bus, Cpu, Exc};

impl Cpu {
    pub(crate) fn fp_check(&self) -> Result<(), Exc> {
        if self.msr & msr::FP == 0 {
            Err(Exc::FpUnavailable)
        } else {
            Ok(())
        }
    }

    pub fn fpr_f64(&self, n: usize) -> f64 {
        f64::from_bits(self.fpr[n])
    }

    fn set_f(&mut self, n: usize, v: f64) {
        self.fpr[n] = v.to_bits();
    }

    /// Set FPRF (class and condition code) from a result.
    fn set_fprf(&mut self, v: f64) {
        use std::num::FpCategory::*;
        let neg = v.is_sign_negative();
        let prf: u32 = match (v.classify(), neg) {
            (Nan, _) => 0x11,
            (Infinite, false) => 0x05,
            (Infinite, true) => 0x09,
            (Normal, false) => 0x04,
            (Normal, true) => 0x08,
            (Subnormal, false) => 0x14,
            (Subnormal, true) => 0x18,
            (Zero, false) => 0x02,
            (Zero, true) => 0x12,
        };
        self.fpscr = (self.fpscr & !0x1F000) | (prf << 12);
    }

    fn fp_result(&mut self, i: u32, d: usize, v: f64) {
        self.set_f(d, v);
        self.set_fprf(v);
        if i & 1 != 0 {
            let f = (self.fpscr >> 28) & 0xF;
            self.set_cr_field(1, f);
        }
    }

    fn fp_ea(&self, i: u32, indexed: bool, update: bool) -> u32 {
        let a = ((i >> 16) & 31) as usize;
        let base = if update || a != 0 { self.gpr[a] } else { 0 };
        let off = if indexed {
            self.gpr[((i >> 11) & 31) as usize]
        } else {
            i as i16 as i32 as u32
        };
        base.wrapping_add(off)
    }

    /// lfs, lfsu, lfd, lfdu, stfs, stfsu, stfd, stfdu.
    pub(crate) fn fp_load_store_imm<B: Bus>(&mut self, bus: &mut B, i: u32) -> Result<(), Exc> {
        let d = ((i >> 21) & 31) as usize;
        let a = ((i >> 16) & 31) as usize;
        let op = i >> 26;
        let update = op & 1 != 0;
        let ea = self.fp_ea(i, false, update);
        self.fp_access(bus, op & !1, d, ea)?;
        if update {
            self.gpr[a] = ea;
        }
        Ok(())
    }

    /// `kind` is the even opcode: 48 lfs, 50 lfd, 52 stfs, 54 stfd.
    fn fp_access<B: Bus>(&mut self, bus: &mut B, kind: u32, d: usize, ea: u32) -> Result<(), Exc> {
        match kind {
            48 => {
                let w = self.load(bus, ea, 4)?;
                self.set_f(d, f64::from(f32::from_bits(w)));
            }
            50 => {
                let hi = self.load(bus, ea, 4)?;
                let lo = self.load(bus, ea.wrapping_add(4), 4)?;
                self.fpr[d] = u64::from(hi) << 32 | u64::from(lo);
            }
            52 => {
                let w = (self.fpr_f64(d) as f32).to_bits();
                self.store(bus, ea, 4, w)?;
            }
            _ => {
                let v = self.fpr[d];
                self.store(bus, ea, 4, (v >> 32) as u32)?;
                self.store(bus, ea.wrapping_add(4), 4, v as u32)?;
            }
        }
        Ok(())
    }

    /// lfsx, lfsux, lfdx, lfdux, stfsx, stfsux, stfdx, stfdux, stfiwx.
    pub(crate) fn fp_indexed<B: Bus>(&mut self, bus: &mut B, i: u32, xo: u32) -> Result<(), Exc> {
        let d = ((i >> 21) & 31) as usize;
        let a = ((i >> 16) & 31) as usize;
        let update = matches!(xo, 567 | 631 | 695 | 759);
        let ea = self.fp_ea(i, true, update);
        match xo {
            535 | 567 => self.fp_access(bus, 48, d, ea)?,
            599 | 631 => self.fp_access(bus, 50, d, ea)?,
            663 | 695 => self.fp_access(bus, 52, d, ea)?,
            727 | 759 => self.fp_access(bus, 54, d, ea)?,
            _ => self.store(bus, ea, 4, self.fpr[d] as u32)?,
        }
        if update {
            self.gpr[a] = ea;
        }
        Ok(())
    }

    fn round_to_i32(&self, v: f64, mode: u32) -> u32 {
        if v.is_nan() {
            return 0x8000_0000;
        }
        let r = match mode & 3 {
            0 => {
                let f = v.floor();
                let diff = v - f;
                if diff > 0.5 || (diff == 0.5 && f % 2.0 != 0.0) {
                    f + 1.0
                } else {
                    f
                }
            }
            1 => v.trunc(),
            2 => v.ceil(),
            _ => v.floor(),
        };
        if r >= 2_147_483_648.0 {
            0x7FFF_FFFF
        } else if r < -2_147_483_648.0 {
            0x8000_0000
        } else {
            r as i32 as u32
        }
    }

    pub(crate) fn fp_group59(&mut self, i: u32) -> Result<(), Exc> {
        self.fp_a_form(i, true)
    }

    pub(crate) fn fp_group63(&mut self, i: u32) -> Result<(), Exc> {
        let d = ((i >> 21) & 31) as usize;
        let b = ((i >> 11) & 31) as usize;
        let a = ((i >> 16) & 31) as usize;
        match (i >> 1) & 0x1F {
            18 | 20 | 21 | 23 | 25 | 26 | 28 | 29 | 30 | 31 => return self.fp_a_form(i, false),
            _ => {}
        }
        let vb = self.fpr_f64(b);
        match (i >> 1) & 0x3FF {
            0 | 32 => {
                let (x, y) = (self.fpr_f64(a), vb);
                let f = if x.is_nan() || y.is_nan() {
                    1
                } else if x < y {
                    8
                } else if x > y {
                    4
                } else {
                    2
                };
                self.fpscr = (self.fpscr & !0xF000) | f << 12;
                self.set_cr_field((i >> 23) & 7, f);
            }
            12 => {
                let v = f64::from(vb as f32);
                self.fp_result(i, d, v);
            }
            14 | 15 => {
                let mode = if (i >> 1) & 0x3FF == 15 {
                    1
                } else {
                    self.fpscr & 3
                };
                let r = self.round_to_i32(vb, mode);
                self.fpr[d] = 0xFFF8_0000_0000_0000 | u64::from(r);
                if i & 1 != 0 {
                    let f = (self.fpscr >> 28) & 0xF;
                    self.set_cr_field(1, f);
                }
            }
            40 => self.fp_result(i, d, -vb),
            72 => self.fp_result(i, d, vb),
            136 => self.fp_result(i, d, -vb.abs()),
            264 => self.fp_result(i, d, vb.abs()),
            583 => {
                self.fpr[d] = 0xFFF8_0000_0000_0000 | u64::from(self.fpscr);
                if i & 1 != 0 {
                    let f = (self.fpscr >> 28) & 0xF;
                    self.set_cr_field(1, f);
                }
            }
            711 => {
                let fm = (i >> 17) & 0xFF;
                let mut m = 0u32;
                for k in 0..8 {
                    if fm & (0x80 >> k) != 0 {
                        m |= 0xF << (28 - 4 * k);
                    }
                }
                self.fpscr = (self.fpscr & !m) | (self.fpr[b] as u32 & m);
            }
            134 => {
                let crf = (i >> 23) & 7;
                let sh = 28 - 4 * crf;
                self.fpscr = (self.fpscr & !(0xF << sh)) | (((i >> 12) & 0xF) << sh);
            }
            38 | 70 => {
                let bit = 0x8000_0000u32 >> d;
                if (i >> 1) & 0x3FF == 38 {
                    self.fpscr |= bit;
                } else {
                    self.fpscr &= !bit;
                }
            }
            64 => {
                let src = (i >> 18) & 7;
                let v = (self.fpscr >> (28 - 4 * src)) & 0xF;
                self.set_cr_field((i >> 23) & 7, v);
                self.fpscr &= !(0xF << (28 - 4 * src));
            }
            _ => return Err(Exc::Program(program::ILLEGAL)),
        }
        Ok(())
    }

    /// The A-form arithmetic of opcodes 59 (single) and 63 (double).
    fn fp_a_form(&mut self, i: u32, single: bool) -> Result<(), Exc> {
        let d = ((i >> 21) & 31) as usize;
        let (a, b, c) = (
            self.fpr_f64(((i >> 16) & 31) as usize),
            self.fpr_f64(((i >> 11) & 31) as usize),
            self.fpr_f64(((i >> 6) & 31) as usize),
        );
        let r = match (i >> 1) & 0x1F {
            18 => a / b,
            20 => a - b,
            21 => a + b,
            23 if !single => {
                if a >= 0.0 {
                    c
                } else {
                    b
                }
            }
            24 if single => f64::from((1.0 / b) as f32),
            25 => a * c,
            26 if !single => 1.0 / b.sqrt(),
            28 => a.mul_add(c, -b),
            29 => a.mul_add(c, b),
            30 => -a.mul_add(c, -b),
            31 => -a.mul_add(c, b),
            _ => return Err(Exc::Program(program::ILLEGAL)),
        };
        let r = if single { f64::from(r as f32) } else { r };
        self.fp_result(i, d, r);
        Ok(())
    }
}
