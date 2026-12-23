//! AltiVec (the MPC7400's vector unit): 32 vector registers of 128 bits,
//! `VSCR`, `VRSAVE`, the vector loads and stores of opcode 31 and every
//! instruction of primary opcode 4.
//!
//! A register is a `u128` whose most significant byte is element 0 (the
//! architecture numbers elements from the left, big-endian), so byte `i`
//! of `to_be_bytes()` is byte element `i`, and so on for halfwords and
//! words.
//!
//! Floating point follows the AltiVec rules rather than the FPU's: round
//! to nearest only, no exceptions, a NaN operand gives that NaN quieted
//! (operands taken in the order the architecture lists), and with
//! `VSCR[NJ]` set (the power-on state) denormal inputs and results are
//! taken as zeros of the same sign. The estimate instructions (`vrefp`,
//! `vrsqrtefp`, `vexptefp`, `vlogefp`) return the exact value, which is
//! within every accuracy bound the architecture allows.

use crate::{Bus, Cpu, Exc};

/// `VSCR` bits.
pub mod vscr {
    /// Non-Java mode: denormals are flushed to zero.
    pub const NJ: u32 = 0x0001_0000;
    /// Saturation happened (sticky).
    pub const SAT: u32 = 0x0000_0001;
}

/// The processor model: what `PVR` reads and whether the vector unit is
/// there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CpuModel {
    /// PowerPC 750 (G3): no vector unit.
    #[default]
    Ppc750,
    /// PowerPC 7400 (G4): AltiVec.
    Ppc7400,
    /// PowerPC 604 (the PCI Power Macintoshes 7500, 8500 and 9500): no
    /// vector unit, no L2 cache control (`L2CR`) and no thermal assist
    /// unit; the same BATs, segment registers and hashed page table as
    /// the 750. After the 750 and 7400, so the saved states' variant
    /// numbers stay.
    Ppc604,
    /// PowerPC 601 (the NuBus Power Macintoshes 6100, 7100 and 8100): the
    /// POWER instructions and their MQ register (SPR 0), four unified BATs
    /// in the 601's own layout (`IBAT0U`-`IBAT3L`, SPRs 528-535, for
    /// fetches and data), and a real-time clock (RTCU and RTCL, SPRs 4 and
    /// 5 to read, 20 and 21 to write) in place of the time base. Last, as
    /// the 604.
    Ppc601,
}

impl CpuModel {
    /// The processor version register.
    pub fn pvr(self) -> u32 {
        match self {
            CpuModel::Ppc750 => 0x0008_0202,
            CpuModel::Ppc7400 => 0x000C_0209,
            // Version 4 (the 604; the 604e is 9), revision 1.3. Which
            // revision the 8500/120 shipped with was not checked: the ROM
            // and the Mac OS go by the version half.
            CpuModel::Ppc604 => 0x0004_0103,
            // Version 1 (the 601), revision 1 (as DingusPPC gives it; the
            // ROM goes by the version half).
            CpuModel::Ppc601 => 0x0001_0001,
        }
    }

    pub fn has_altivec(self) -> bool {
        self == CpuModel::Ppc7400
    }
}

// ---- element views --------------------------------------------------------

fn bytes(v: u128) -> [u8; 16] {
    v.to_be_bytes()
}
fn from_bytes(b: [u8; 16]) -> u128 {
    u128::from_be_bytes(b)
}
fn halves(v: u128) -> [u16; 8] {
    let b = v.to_be_bytes();
    core::array::from_fn(|i| u16::from_be_bytes([b[2 * i], b[2 * i + 1]]))
}
fn from_halves(h: [u16; 8]) -> u128 {
    let mut b = [0u8; 16];
    for (i, x) in h.iter().enumerate() {
        b[2 * i..2 * i + 2].copy_from_slice(&x.to_be_bytes());
    }
    u128::from_be_bytes(b)
}
fn words(v: u128) -> [u32; 4] {
    let b = v.to_be_bytes();
    core::array::from_fn(|i| {
        u32::from_be_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
    })
}
fn from_words(w: [u32; 4]) -> u128 {
    let mut b = [0u8; 16];
    for (i, x) in w.iter().enumerate() {
        b[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    u128::from_be_bytes(b)
}

fn map_b(a: u128, b: u128, mut f: impl FnMut(u8, u8) -> u8) -> u128 {
    let (x, y) = (bytes(a), bytes(b));
    from_bytes(core::array::from_fn(|i| f(x[i], y[i])))
}
fn map_h(a: u128, b: u128, mut f: impl FnMut(u16, u16) -> u16) -> u128 {
    let (x, y) = (halves(a), halves(b));
    from_halves(core::array::from_fn(|i| f(x[i], y[i])))
}
fn map_w(a: u128, b: u128, mut f: impl FnMut(u32, u32) -> u32) -> u128 {
    let (x, y) = (words(a), words(b));
    from_words(core::array::from_fn(|i| f(x[i], y[i])))
}

/// Saturating conversions: the value and whether it saturated.
fn sat(v: i64, lo: i64, hi: i64) -> (i64, bool) {
    if v < lo {
        (lo, true)
    } else if v > hi {
        (hi, true)
    } else {
        (v, false)
    }
}

// ---- vector floating point -------------------------------------------------

const QNAN_BIT: u32 = 0x0040_0000;
const DEFAULT_NAN: u32 = 0x7FC0_0000;

fn is_nan(x: u32) -> bool {
    x & 0x7F80_0000 == 0x7F80_0000 && x & 0x007F_FFFF != 0
}

impl Cpu {
    /// `VSCR[NJ]`: denormals are zeros.
    fn nj(&self) -> bool {
        self.vscr & vscr::NJ != 0
    }

    /// An input operand as the unit sees it.
    fn fin(&self, x: u32) -> f32 {
        if self.nj() && x & 0x7F80_0000 == 0 {
            f32::from_bits(x & 0x8000_0000)
        } else {
            f32::from_bits(x)
        }
    }

    /// A result as the unit stores it.
    fn fout(&self, r: f32) -> u32 {
        let x = r.to_bits();
        if is_nan(x) {
            // A NaN the operation made (not one passed through).
            return DEFAULT_NAN;
        }
        if self.nj() && x & 0x7F80_0000 == 0 {
            x & 0x8000_0000
        } else {
            x
        }
    }

    /// The first NaN operand, quieted.
    fn nan_of(ops: &[u32]) -> Option<u32> {
        ops.iter().find(|x| is_nan(**x)).map(|x| x | QNAN_BIT)
    }

    fn fp2(&self, a: u128, b: u128, f: impl Fn(f32, f32) -> f32) -> u128 {
        map_w(a, b, |x, y| {
            Self::nan_of(&[x, y]).unwrap_or_else(|| self.fout(f(self.fin(x), self.fin(y))))
        })
    }

    fn fp1(&self, b: u128, f: impl Fn(f32) -> f32) -> u128 {
        from_words(
            words(b).map(|x| Self::nan_of(&[x]).unwrap_or_else(|| self.fout(f(self.fin(x))))),
        )
    }

    fn set_sat(&mut self, s: bool) {
        if s {
            self.vscr |= vscr::SAT;
        }
    }

    /// The vector unit must be on (MSR[VEC]); otherwise the AltiVec
    /// unavailable exception.
    pub(crate) fn vec_check(&self) -> Result<(), Exc> {
        if self.msr & crate::msr::VEC == 0 {
            Err(Exc::VecUnavailable)
        } else {
            Ok(())
        }
    }

    // ---- loads and stores (opcode 31) ---------------------------------------

    /// `lvx`, `lvxl`, `lvebx`, `lvehx`, `lvewx`, `lvsl`, `lvsr` and the
    /// stores; the data stream instructions (`dst*`, `dss*`) do nothing and
    /// run whatever MSR[VEC] says.
    pub(crate) fn vec_load_store<B: Bus>(
        &mut self,
        bus: &mut B,
        i: u32,
        xo: u32,
    ) -> Result<(), Exc> {
        let (s, a, b) = (
            ((i >> 21) & 31) as usize,
            ((i >> 16) & 31) as usize,
            ((i >> 11) & 31) as usize,
        );
        if matches!(xo, 342 | 374 | 822) {
            return Ok(());
        }
        self.vec_check()?;
        let ea = if a == 0 { 0 } else { self.gpr[a] }.wrapping_add(self.gpr[b]);
        match xo {
            // lvsl, lvsr: the permute control for an unaligned address.
            6 | 38 => {
                let sh = (ea & 15) as u8;
                let base = if xo == 6 { sh } else { 16 - sh };
                self.vr[s] = from_bytes(core::array::from_fn(|k| base + k as u8));
            }
            // lvx, lvxl
            103 | 359 => {
                let at = ea & !15;
                let mut w = [0u32; 4];
                for (k, x) in w.iter_mut().enumerate() {
                    *x = self.load(bus, at + 4 * k as u32, 4)?;
                }
                self.vr[s] = from_words(w);
            }
            // lvebx, lvehx, lvewx: one element into its slot (the other
            // elements are undefined; they keep their value here).
            7 | 39 | 71 => {
                let n = match xo {
                    7 => 1,
                    39 => 2,
                    _ => 4,
                };
                let at = ea & !(n - 1);
                let v = self.load(bus, at, n)?;
                let mut bs = bytes(self.vr[s]);
                let o = (at & 15) as usize;
                bs[o..o + n as usize].copy_from_slice(&v.to_be_bytes()[4 - n as usize..]);
                self.vr[s] = from_bytes(bs);
            }
            // stvx, stvxl
            231 | 487 => {
                let at = ea & !15;
                let w = words(self.vr[s]);
                for (k, x) in w.iter().enumerate() {
                    self.store(bus, at + 4 * k as u32, 4, *x)?;
                }
            }
            // stvebx, stvehx, stvewx
            _ => {
                let n = match xo {
                    135 => 1,
                    167 => 2,
                    _ => 4,
                };
                let at = ea & !(n - 1);
                let bs = bytes(self.vr[s]);
                let o = (at & 15) as usize;
                let mut v = 0u32;
                for x in &bs[o..o + n as usize] {
                    v = v << 8 | u32::from(*x);
                }
                self.store(bus, at, n, v)?;
            }
        }
        Ok(())
    }

    // ---- opcode 4 -----------------------------------------------------------

    pub(crate) fn altivec(&mut self, i: u32) -> Result<(), Exc> {
        self.vec_check()?;
        let d = ((i >> 21) & 31) as usize;
        let (ra, rb, rc) = (
            ((i >> 16) & 31) as usize,
            ((i >> 11) & 31) as usize,
            ((i >> 6) & 31) as usize,
        );
        let (a, b, c) = (self.vr[ra], self.vr[rb], self.vr[rc]);
        // VA form: six-bit extended opcode.
        let va = i & 0x3F;
        if (32..=47).contains(&va) {
            self.vr[d] = self.va_form(va, a, b, c, i)?;
            return Ok(());
        }
        let xo = i & 0x7FF;
        // VC form: compares, Rc in bit 10.
        if let Some(r) = self.compare_form(xo & 0x3FF, a, b) {
            self.vr[d] = r;
            if xo & 0x400 != 0 {
                let w = words(r);
                let field = if xo & 0x3FF == 966 {
                    // vcmpbfp.: "all within bounds".
                    if w.iter().all(|x| *x == 0) {
                        2
                    } else {
                        0
                    }
                } else {
                    u32::from(w.iter().all(|x| *x == u32::MAX)) << 3
                        | u32::from(w.iter().all(|x| *x == 0)) << 1
                };
                self.set_cr_field(6, field);
            }
            return Ok(());
        }
        let uimm = (i >> 16) & 31;
        self.vr[d] = self.vx_form(xo, a, b, uimm, d)?;
        Ok(())
    }

    fn va_form(&mut self, xo: u32, a: u128, b: u128, c: u128, i: u32) -> Result<u128, Exc> {
        let (ha, hb, hc) = (halves(a), halves(b), halves(c));
        Ok(match xo {
            // vmhaddshs, vmhraddshs
            32 | 33 => {
                let mut s = false;
                let r = core::array::from_fn(|k| {
                    let p = i64::from(ha[k] as i16) * i64::from(hb[k] as i16);
                    let p = if xo == 33 { p + 0x4000 } else { p };
                    let (v, t) = sat((p >> 15) + i64::from(hc[k] as i16), -0x8000, 0x7FFF);
                    s |= t;
                    v as u16
                });
                self.set_sat(s);
                from_halves(r)
            }
            // vmladduhm
            34 => from_halves(core::array::from_fn(|k| {
                ha[k].wrapping_mul(hb[k]).wrapping_add(hc[k])
            })),
            // vmsumubm, vmsummbm
            36 | 37 => {
                let (ba, bb, wc) = (bytes(a), bytes(b), words(c));
                from_words(core::array::from_fn(|k| {
                    (0..4).fold(wc[k], |acc, j| {
                        let x = if xo == 36 {
                            i64::from(ba[4 * k + j])
                        } else {
                            i64::from(ba[4 * k + j] as i8)
                        };
                        acc.wrapping_add((x * i64::from(bb[4 * k + j])) as u32)
                    })
                }))
            }
            // vmsumuhm, vmsumuhs, vmsumshm, vmsumshs
            38..=41 => {
                let wc = words(c);
                let signed = xo >= 40;
                let saturate = xo == 39 || xo == 41;
                let mut s = false;
                let r = core::array::from_fn(|k| {
                    let prod = |j: usize| {
                        if signed {
                            i64::from(ha[2 * k + j] as i16) * i64::from(hb[2 * k + j] as i16)
                        } else {
                            i64::from(ha[2 * k + j]) * i64::from(hb[2 * k + j])
                        }
                    };
                    let cw = if signed {
                        i64::from(wc[k] as i32)
                    } else {
                        i64::from(wc[k])
                    };
                    let sum = prod(0) + prod(1) + cw;
                    if !saturate {
                        return sum as u32;
                    }
                    let (v, t) = if signed {
                        sat(sum, i64::from(i32::MIN), i64::from(i32::MAX))
                    } else {
                        sat(sum, 0, i64::from(u32::MAX))
                    };
                    s |= t;
                    v as u32
                });
                self.set_sat(s);
                from_words(r)
            }
            // vsel
            42 => (a & !c) | (b & c),
            // vperm
            43 => {
                let (ba, bb, bc) = (bytes(a), bytes(b), bytes(c));
                from_bytes(core::array::from_fn(|k| {
                    let x = (bc[k] & 0x1F) as usize;
                    if x < 16 {
                        ba[x]
                    } else {
                        bb[x - 16]
                    }
                }))
            }
            // vsldoi
            44 => {
                let sh = ((i >> 6) & 15) as usize;
                let (ba, bb) = (bytes(a), bytes(b));
                from_bytes(core::array::from_fn(|k| {
                    let x = k + sh;
                    if x < 16 {
                        ba[x]
                    } else {
                        bb[x - 16]
                    }
                }))
            }
            // vmaddfp (vA * vC + vB), vnmsubfp (-(vA * vC - vB)): fused.
            46 | 47 => {
                let (wa, wb, wc) = (words(a), words(b), words(c));
                from_words(core::array::from_fn(|k| {
                    if let Some(n) = Self::nan_of(&[wa[k], wb[k], wc[k]]) {
                        return n;
                    }
                    let (x, y, z) = (self.fin(wa[k]), self.fin(wb[k]), self.fin(wc[k]));
                    let r = if xo == 46 {
                        x.mul_add(z, y)
                    } else {
                        -x.mul_add(z, -y)
                    };
                    self.fout(r)
                }))
            }
            _ => return Err(Exc::Program(crate::program::ILLEGAL)),
        })
    }

    /// The compares (VC form without Rc): all ones where true.
    fn compare_form(&self, xo: u32, a: u128, b: u128) -> Option<u128> {
        let t8 = |f: fn(u8, u8) -> bool| map_b(a, b, |x, y| if f(x, y) { 0xFF } else { 0 });
        let t16 = |f: fn(u16, u16) -> bool| map_h(a, b, |x, y| if f(x, y) { 0xFFFF } else { 0 });
        let t32 = |f: fn(u32, u32) -> bool| map_w(a, b, |x, y| if f(x, y) { u32::MAX } else { 0 });
        let tf = |f: fn(f32, f32) -> bool| {
            map_w(a, b, |x, y| {
                if !is_nan(x) && !is_nan(y) && f(self.fin(x), self.fin(y)) {
                    u32::MAX
                } else {
                    0
                }
            })
        };
        Some(match xo {
            6 => t8(|x, y| x == y),
            70 => t16(|x, y| x == y),
            134 => t32(|x, y| x == y),
            198 => tf(|x, y| x == y),
            454 => tf(|x, y| x >= y),
            518 => t8(|x, y| x > y),
            582 => t16(|x, y| x > y),
            646 => t32(|x, y| x > y),
            710 => tf(|x, y| x > y),
            774 => t8(|x, y| (x as i8) > (y as i8)),
            838 => t16(|x, y| (x as i16) > (y as i16)),
            902 => t32(|x, y| (x as i32) > (y as i32)),
            // vcmpbfp: bit 0 = not (a <= b), bit 1 = not (a >= -b); a NaN
            // fails both.
            966 => map_w(a, b, |x, y| {
                if is_nan(x) || is_nan(y) {
                    return 0xC000_0000;
                }
                let (fa, fb) = (self.fin(x), self.fin(y));
                u32::from(fa > fb) << 31 | u32::from(fa < -fb) << 30
            }),
            _ => return None,
        })
    }

    fn vx_form(&mut self, xo: u32, a: u128, b: u128, uimm: u32, d: usize) -> Result<u128, Exc> {
        let simm = ((uimm as i32) << 27) >> 27;
        let mut s = false;
        let r = match xo {
            // ---- add and subtract
            0 => map_b(a, b, u8::wrapping_add),
            64 => map_h(a, b, u16::wrapping_add),
            128 => map_w(a, b, u32::wrapping_add),
            384 => map_w(a, b, |x, y| u32::from(x.checked_add(y).is_none())),
            512 => map_b(a, b, |x, y| {
                let (v, t) = sat(i64::from(x) + i64::from(y), 0, 0xFF);
                s |= t;
                v as u8
            }),
            576 => map_h(a, b, |x, y| {
                let (v, t) = sat(i64::from(x) + i64::from(y), 0, 0xFFFF);
                s |= t;
                v as u16
            }),
            640 => map_w(a, b, |x, y| {
                let (v, t) = sat(i64::from(x) + i64::from(y), 0, i64::from(u32::MAX));
                s |= t;
                v as u32
            }),
            768 => map_b(a, b, |x, y| {
                let (v, t) = sat(i64::from(x as i8) + i64::from(y as i8), -128, 127);
                s |= t;
                v as u8
            }),
            832 => map_h(a, b, |x, y| {
                let (v, t) = sat(i64::from(x as i16) + i64::from(y as i16), -0x8000, 0x7FFF);
                s |= t;
                v as u16
            }),
            896 => map_w(a, b, |x, y| {
                let (v, t) = sat(
                    i64::from(x as i32) + i64::from(y as i32),
                    i64::from(i32::MIN),
                    i64::from(i32::MAX),
                );
                s |= t;
                v as u32
            }),
            1024 => map_b(a, b, u8::wrapping_sub),
            1088 => map_h(a, b, u16::wrapping_sub),
            1152 => map_w(a, b, u32::wrapping_sub),
            1408 => map_w(a, b, |x, y| u32::from(x >= y)),
            1536 => map_b(a, b, |x, y| {
                let (v, t) = sat(i64::from(x) - i64::from(y), 0, 0xFF);
                s |= t;
                v as u8
            }),
            1600 => map_h(a, b, |x, y| {
                let (v, t) = sat(i64::from(x) - i64::from(y), 0, 0xFFFF);
                s |= t;
                v as u16
            }),
            1664 => map_w(a, b, |x, y| {
                let (v, t) = sat(i64::from(x) - i64::from(y), 0, i64::from(u32::MAX));
                s |= t;
                v as u32
            }),
            1792 => map_b(a, b, |x, y| {
                let (v, t) = sat(i64::from(x as i8) - i64::from(y as i8), -128, 127);
                s |= t;
                v as u8
            }),
            1856 => map_h(a, b, |x, y| {
                let (v, t) = sat(i64::from(x as i16) - i64::from(y as i16), -0x8000, 0x7FFF);
                s |= t;
                v as u16
            }),
            1920 => map_w(a, b, |x, y| {
                let (v, t) = sat(
                    i64::from(x as i32) - i64::from(y as i32),
                    i64::from(i32::MIN),
                    i64::from(i32::MAX),
                );
                s |= t;
                v as u32
            }),
            // ---- maximum, minimum, average
            2 => map_b(a, b, |x, y| x.max(y)),
            66 => map_h(a, b, |x, y| x.max(y)),
            130 => map_w(a, b, |x, y| x.max(y)),
            258 => map_b(a, b, |x, y| (x as i8).max(y as i8) as u8),
            322 => map_h(a, b, |x, y| (x as i16).max(y as i16) as u16),
            386 => map_w(a, b, |x, y| (x as i32).max(y as i32) as u32),
            514 => map_b(a, b, |x, y| x.min(y)),
            578 => map_h(a, b, |x, y| x.min(y)),
            642 => map_w(a, b, |x, y| x.min(y)),
            770 => map_b(a, b, |x, y| (x as i8).min(y as i8) as u8),
            834 => map_h(a, b, |x, y| (x as i16).min(y as i16) as u16),
            898 => map_w(a, b, |x, y| (x as i32).min(y as i32) as u32),
            1026 => map_b(a, b, |x, y| ((u16::from(x) + u16::from(y) + 1) >> 1) as u8),
            1090 => map_h(a, b, |x, y| ((u32::from(x) + u32::from(y) + 1) >> 1) as u16),
            1154 => map_w(a, b, |x, y| ((u64::from(x) + u64::from(y) + 1) >> 1) as u32),
            1282 => map_b(a, b, |x, y| {
                ((i16::from(x as i8) + i16::from(y as i8) + 1) >> 1) as u8
            }),
            1346 => map_h(a, b, |x, y| {
                ((i32::from(x as i16) + i32::from(y as i16) + 1) >> 1) as u16
            }),
            1410 => map_w(a, b, |x, y| {
                ((i64::from(x as i32) + i64::from(y as i32) + 1) >> 1) as u32
            }),
            // ---- rotates and shifts (by the low bits of each element of vB)
            4 => map_b(a, b, |x, y| x.rotate_left(u32::from(y & 7))),
            68 => map_h(a, b, |x, y| x.rotate_left(u32::from(y & 15))),
            132 => map_w(a, b, |x, y| x.rotate_left(y & 31)),
            260 => map_b(a, b, |x, y| x << (y & 7)),
            324 => map_h(a, b, |x, y| x << (y & 15)),
            388 => map_w(a, b, |x, y| x << (y & 31)),
            516 => map_b(a, b, |x, y| x >> (y & 7)),
            580 => map_h(a, b, |x, y| x >> (y & 15)),
            644 => map_w(a, b, |x, y| x >> (y & 31)),
            772 => map_b(a, b, |x, y| ((x as i8) >> (y & 7)) as u8),
            836 => map_h(a, b, |x, y| ((x as i16) >> (y & 15)) as u16),
            900 => map_w(a, b, |x, y| ((x as i32) >> (y & 31)) as u32),
            // vsl, vsr: the whole register by 0-7 bits (the count is in
            // every byte of vB; the last byte is used).
            452 => a << (b & 7),
            708 => a >> (b & 7),
            // vslo, vsro: by whole bytes, bits 121-124 of vB.
            1036 => {
                let n = ((b >> 3) & 15) as u32;
                a.checked_shl(8 * n).unwrap_or(0)
            }
            1100 => {
                let n = ((b >> 3) & 15) as u32;
                a.checked_shr(8 * n).unwrap_or(0)
            }
            // ---- logical
            1028 => a & b,
            1092 => a & !b,
            1156 => a | b,
            1220 => a ^ b,
            1284 => !(a | b),
            // ---- VSCR
            1540 => u128::from(self.vscr),
            1604 => {
                self.vscr = (b as u32) & (vscr::NJ | vscr::SAT);
                return Ok(self.vr[d]);
            }
            // ---- multiplies: even elements are 0, 2, 4...
            8 | 264 | 520 | 776 => {
                let (x, y) = (bytes(a), bytes(b));
                let odd = usize::from(xo == 8 || xo == 264);
                let signed = xo == 264 || xo == 776;
                from_halves(core::array::from_fn(|k| {
                    let (p, q) = (x[2 * k + odd], y[2 * k + odd]);
                    if signed {
                        (i16::from(p as i8) * i16::from(q as i8)) as u16
                    } else {
                        u16::from(p) * u16::from(q)
                    }
                }))
            }
            72 | 328 | 584 | 840 => {
                let (x, y) = (halves(a), halves(b));
                let odd = usize::from(xo == 72 || xo == 328);
                let signed = xo == 328 || xo == 840;
                from_words(core::array::from_fn(|k| {
                    let (p, q) = (x[2 * k + odd], y[2 * k + odd]);
                    if signed {
                        (i32::from(p as i16) * i32::from(q as i16)) as u32
                    } else {
                        u32::from(p) * u32::from(q)
                    }
                }))
            }
            // ---- sums across
            1544 | 1800 => {
                let (x, y) = (bytes(a), words(b));
                from_words(core::array::from_fn(|k| {
                    let mut sum = if xo == 1544 {
                        i64::from(y[k])
                    } else {
                        i64::from(y[k] as i32)
                    };
                    for j in 0..4 {
                        sum += if xo == 1544 {
                            i64::from(x[4 * k + j])
                        } else {
                            i64::from(x[4 * k + j] as i8)
                        };
                    }
                    let (v, t) = if xo == 1544 {
                        sat(sum, 0, i64::from(u32::MAX))
                    } else {
                        sat(sum, i64::from(i32::MIN), i64::from(i32::MAX))
                    };
                    s |= t;
                    v as u32
                }))
            }
            1608 => {
                let (x, y) = (halves(a), words(b));
                from_words(core::array::from_fn(|k| {
                    let sum = i64::from(y[k] as i32)
                        + i64::from(x[2 * k] as i16)
                        + i64::from(x[2 * k + 1] as i16);
                    let (v, t) = sat(sum, i64::from(i32::MIN), i64::from(i32::MAX));
                    s |= t;
                    v as u32
                }))
            }
            1672 => {
                let (x, y) = (words(a), words(b));
                let half = |k: usize, s: &mut bool| {
                    let sum = i64::from(x[k] as i32)
                        + i64::from(x[k + 1] as i32)
                        + i64::from(y[k + 1] as i32);
                    let (v, t) = sat(sum, i64::from(i32::MIN), i64::from(i32::MAX));
                    *s |= t;
                    v as u32
                };
                let (w1, w3) = (half(0, &mut s), half(2, &mut s));
                from_words([0, w1, 0, w3])
            }
            1928 => {
                let (x, y) = (words(a), words(b));
                let sum =
                    x.iter().map(|v| i64::from(*v as i32)).sum::<i64>() + i64::from(y[3] as i32);
                let (v, t) = sat(sum, i64::from(i32::MIN), i64::from(i32::MAX));
                s |= t;
                from_words([0, 0, 0, v as u32])
            }
            // ---- merges
            12 | 268 => {
                let (x, y) = (bytes(a), bytes(b));
                let o = if xo == 12 { 0 } else { 8 };
                from_bytes(core::array::from_fn(|k| {
                    if k % 2 == 0 {
                        x[o + k / 2]
                    } else {
                        y[o + k / 2]
                    }
                }))
            }
            76 | 332 => {
                let (x, y) = (halves(a), halves(b));
                let o = if xo == 76 { 0 } else { 4 };
                from_halves(core::array::from_fn(|k| {
                    if k % 2 == 0 {
                        x[o + k / 2]
                    } else {
                        y[o + k / 2]
                    }
                }))
            }
            140 | 396 => {
                let (x, y) = (words(a), words(b));
                let o = if xo == 140 { 0 } else { 2 };
                from_words(core::array::from_fn(|k| {
                    if k % 2 == 0 {
                        x[o + k / 2]
                    } else {
                        y[o + k / 2]
                    }
                }))
            }
            // ---- splats
            524 => from_bytes([bytes(b)[(uimm & 15) as usize]; 16]),
            588 => from_halves([halves(b)[(uimm & 7) as usize]; 8]),
            652 => from_words([words(b)[(uimm & 3) as usize]; 4]),
            780 => from_bytes([simm as u8; 16]),
            844 => from_halves([simm as u16; 8]),
            908 => from_words([simm as u32; 4]),
            // ---- packs: vA's elements, then vB's
            14 | 142 | 270 | 398 => {
                let (x, y) = (halves(a), halves(b));
                from_bytes(core::array::from_fn(|k| {
                    let h = if k < 8 { x[k] } else { y[k - 8] };
                    match xo {
                        14 => h as u8,
                        142 => {
                            let (v, t) = sat(i64::from(h), 0, 0xFF);
                            s |= t;
                            v as u8
                        }
                        270 => {
                            let (v, t) = sat(i64::from(h as i16), 0, 0xFF);
                            s |= t;
                            v as u8
                        }
                        _ => {
                            let (v, t) = sat(i64::from(h as i16), -128, 127);
                            s |= t;
                            v as u8
                        }
                    }
                }))
            }
            78 | 206 | 334 | 462 => {
                let (x, y) = (words(a), words(b));
                from_halves(core::array::from_fn(|k| {
                    let w = if k < 4 { x[k] } else { y[k - 4] };
                    match xo {
                        78 => w as u16,
                        206 => {
                            let (v, t) = sat(i64::from(w), 0, 0xFFFF);
                            s |= t;
                            v as u16
                        }
                        334 => {
                            let (v, t) = sat(i64::from(w as i32), 0, 0xFFFF);
                            s |= t;
                            v as u16
                        }
                        _ => {
                            let (v, t) = sat(i64::from(w as i32), -0x8000, 0x7FFF);
                            s |= t;
                            v as u16
                        }
                    }
                }))
            }
            // vpkpx: 32-bit pixels to 1-5-5-5.
            782 => {
                let (x, y) = (words(a), words(b));
                from_halves(core::array::from_fn(|k| {
                    let w = if k < 4 { x[k] } else { y[k - 4] };
                    (((w >> 24) & 1) << 15
                        | ((w >> 19) & 0x1F) << 10
                        | ((w >> 11) & 0x1F) << 5
                        | ((w >> 3) & 0x1F)) as u16
                }))
            }
            // ---- unpacks (from vB)
            526 | 654 => {
                let x = bytes(b);
                let o = if xo == 526 { 0 } else { 8 };
                from_halves(core::array::from_fn(|k| i16::from(x[o + k] as i8) as u16))
            }
            590 | 718 => {
                let x = halves(b);
                let o = if xo == 590 { 0 } else { 4 };
                from_words(core::array::from_fn(|k| i32::from(x[o + k] as i16) as u32))
            }
            846 | 974 => {
                let x = halves(b);
                let o = if xo == 846 { 0 } else { 4 };
                from_words(core::array::from_fn(|k| {
                    let p = u32::from(x[o + k]);
                    let top = if p & 0x8000 != 0 { 0xFF00_0000 } else { 0 };
                    top | ((p >> 10) & 0x1F) << 16 | ((p >> 5) & 0x1F) << 8 | (p & 0x1F)
                }))
            }
            // ---- floating point
            10 => self.fp2(a, b, |x, y| x + y),
            74 => self.fp2(a, b, |x, y| x - y),
            1034 => map_w(a, b, |x, y| {
                Self::nan_of(&[x, y]).unwrap_or_else(|| {
                    let (p, q) = (self.fin(x), self.fin(y));
                    // max(+0, -0) is +0.
                    if p == q {
                        self.fout(f32::from_bits(p.to_bits() & q.to_bits()))
                    } else {
                        self.fout(p.max(q))
                    }
                })
            }),
            1098 => map_w(a, b, |x, y| {
                Self::nan_of(&[x, y]).unwrap_or_else(|| {
                    let (p, q) = (self.fin(x), self.fin(y));
                    // min(+0, -0) is -0.
                    if p == q {
                        self.fout(f32::from_bits(p.to_bits() | q.to_bits()))
                    } else {
                        self.fout(p.min(q))
                    }
                })
            }),
            266 => self.fp1(b, |x| 1.0 / x),
            330 => self.fp1(b, |x| 1.0 / x.sqrt()),
            394 => self.fp1(b, f32::exp2),
            458 => self.fp1(b, f32::log2),
            522 => self.fp1(b, f32::round_ties_even),
            586 => self.fp1(b, f32::trunc),
            650 => self.fp1(b, f32::ceil),
            714 => self.fp1(b, f32::floor),
            // vcfux, vcfsx: integer / 2^UIMM.
            778 | 842 => {
                let scale = 2f64.powi(-(uimm as i32));
                from_words(words(b).map(|w| {
                    let v = if xo == 778 {
                        f64::from(w)
                    } else {
                        f64::from(w as i32)
                    };
                    self.fout((v * scale) as f32)
                }))
            }
            // vctuxs, vctsxs: float * 2^UIMM toward zero, saturating; a
            // NaN gives 0.
            906 | 970 => {
                let scale = 2f64.powi(uimm as i32);
                let r = words(b).map(|w| {
                    if is_nan(w) {
                        s = true;
                        return 0;
                    }
                    let v = (f64::from(self.fin(w)) * scale).trunc();
                    let (lo, hi) = if xo == 906 {
                        (0.0, f64::from(u32::MAX))
                    } else {
                        (f64::from(i32::MIN), f64::from(i32::MAX))
                    };
                    if v < lo || v > hi {
                        s = true;
                    }
                    let v = v.clamp(lo, hi);
                    if xo == 906 {
                        v as u32
                    } else {
                        v as i32 as u32
                    }
                });
                from_words(r)
            }
            _ => return Err(Exc::Program(crate::program::ILLEGAL)),
        };
        self.set_sat(s);
        Ok(r)
    }
}
