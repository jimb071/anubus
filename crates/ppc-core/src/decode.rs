//! Pre-decoding: the operation an instruction word performs as one small
//! number, so the common instructions are dispatched by a single jump
//! instead of the primary opcode's `match` followed by the extended
//! opcode's (and, for the arithmetic group, a third).
//!
//! The instruction cache keeps the number next to the word (see `ICache`),
//! so it is worked out once per cached word rather than per execution.
//! Anything not listed is [`GENERIC`] and goes through `Cpu::execute`,
//! which handles every instruction. A handler here must do exactly what
//! `execute` does for the words [`decode`] gives it; the test
//! `predecoded_instructions_match_execute` runs random words of every
//! operation through both and compares the whole processor and memory.
//! The decoding depends on the word alone (not the processor model or its
//! state), which is what lets it be cached.

use crate::exec::{add_c, rot_mask};
use crate::{Bus, Cpu, Exc};

/// Not pre-decoded: `Cpu::execute`.
pub(crate) const GENERIC: u8 = 0;
pub(crate) const MULLI: u8 = 1;
pub(crate) const SUBFIC: u8 = 2;
pub(crate) const CMPLI: u8 = 3;
pub(crate) const CMPI: u8 = 4;
pub(crate) const ADDIC: u8 = 5;
pub(crate) const ADDIC_RC: u8 = 6;
pub(crate) const ADDI: u8 = 7;
pub(crate) const ADDIS: u8 = 8;
pub(crate) const BC: u8 = 9;
pub(crate) const B: u8 = 10;
pub(crate) const BCLR: u8 = 11;
pub(crate) const BCCTR: u8 = 12;
pub(crate) const RLWIMI: u8 = 13;
pub(crate) const RLWINM: u8 = 14;
pub(crate) const RLWNM: u8 = 15;
pub(crate) const ORI: u8 = 16;
pub(crate) const ORIS: u8 = 17;
pub(crate) const XORI: u8 = 18;
pub(crate) const XORIS: u8 = 19;
pub(crate) const ANDI: u8 = 20;
pub(crate) const ANDIS: u8 = 21;
pub(crate) const CMP: u8 = 22;
pub(crate) const CMPL: u8 = 23;
pub(crate) const ADD: u8 = 24;
pub(crate) const ADDC: u8 = 25;
pub(crate) const ADDE: u8 = 26;
pub(crate) const SUBF: u8 = 27;
pub(crate) const SUBFC: u8 = 28;
pub(crate) const SUBFE: u8 = 29;
pub(crate) const NEG: u8 = 30;
pub(crate) const MULLW: u8 = 31;
pub(crate) const AND: u8 = 32;
pub(crate) const ANDC: u8 = 33;
pub(crate) const NOR: u8 = 34;
pub(crate) const XOR: u8 = 35;
pub(crate) const OR: u8 = 36;
pub(crate) const SLW: u8 = 37;
pub(crate) const SRW: u8 = 38;
pub(crate) const SRAWI: u8 = 39;
pub(crate) const CNTLZW: u8 = 40;
pub(crate) const EXTSH: u8 = 41;
pub(crate) const EXTSB: u8 = 42;
pub(crate) const LWZX: u8 = 43;
pub(crate) const STWX: u8 = 44;
pub(crate) const LBZX: u8 = 45;
pub(crate) const LHZX: u8 = 46;
pub(crate) const MTCRF: u8 = 47;
pub(crate) const MFCR: u8 = 48;
pub(crate) const MTXER: u8 = 49;
pub(crate) const MTLR: u8 = 50;
pub(crate) const MTCTR: u8 = 51;
pub(crate) const MFXER: u8 = 52;
pub(crate) const MFLR: u8 = 53;
pub(crate) const MFCTR: u8 = 54;
pub(crate) const MFTBL: u8 = 55;
pub(crate) const MFTBU: u8 = 56;
pub(crate) const LWZ: u8 = 57;
pub(crate) const LWZU: u8 = 58;
pub(crate) const LBZ: u8 = 59;
pub(crate) const LBZU: u8 = 60;
pub(crate) const STW: u8 = 61;
pub(crate) const STWU: u8 = 62;
pub(crate) const STB: u8 = 63;
pub(crate) const STBU: u8 = 64;
pub(crate) const LHZ: u8 = 65;
pub(crate) const LHZU: u8 = 66;
pub(crate) const LHA: u8 = 67;
pub(crate) const LHAU: u8 = 68;
pub(crate) const STH: u8 = 69;
pub(crate) const STHU: u8 = 70;
/// One past the last operation (for tests).
#[cfg(test)]
pub(crate) const OPS: u8 = 71;

/// The operation instruction word `i` performs.
pub(crate) fn decode(i: u32) -> u8 {
    let xo = (i >> 1) & 0x3FF;
    let spr = ((i >> 16) & 31) | ((i >> 6) & 0x3E0);
    match i >> 26 {
        7 => MULLI,
        8 => SUBFIC,
        10 => CMPLI,
        11 => CMPI,
        12 => ADDIC,
        13 => ADDIC_RC,
        14 => ADDI,
        15 => ADDIS,
        16 => BC,
        18 => B,
        19 => match xo {
            16 => BCLR,
            528 => BCCTR,
            _ => GENERIC,
        },
        20 => RLWIMI,
        21 => RLWINM,
        23 => RLWNM,
        24 => ORI,
        25 => ORIS,
        26 => XORI,
        27 => XORIS,
        28 => ANDI,
        29 => ANDIS,
        31 => match xo {
            0 => CMP,
            32 => CMPL,
            // The arithmetic group, with and without OE (bit 0x200 of the
            // extended opcode); none of these collides with another
            // instruction's extended opcode.
            266 | 778 => ADD,
            10 | 522 => ADDC,
            138 | 650 => ADDE,
            40 | 552 => SUBF,
            8 | 520 => SUBFC,
            136 | 648 => SUBFE,
            104 | 616 => NEG,
            235 | 747 => MULLW,
            28 => AND,
            60 => ANDC,
            124 => NOR,
            316 => XOR,
            444 => OR,
            24 => SLW,
            536 => SRW,
            824 => SRAWI,
            26 => CNTLZW,
            922 => EXTSH,
            954 => EXTSB,
            23 => LWZX,
            151 => STWX,
            87 => LBZX,
            279 => LHZX,
            144 => MTCRF,
            19 => MFCR,
            // mtspr/mfspr of the user registers (no privilege check).
            467 => match spr {
                1 => MTXER,
                8 => MTLR,
                9 => MTCTR,
                _ => GENERIC,
            },
            339 => match spr {
                1 => MFXER,
                8 => MFLR,
                9 => MFCTR,
                _ => GENERIC,
            },
            371 => match spr {
                268 => MFTBL,
                269 => MFTBU,
                _ => GENERIC,
            },
            _ => GENERIC,
        },
        32 => LWZ,
        33 => LWZU,
        34 => LBZ,
        35 => LBZU,
        36 => STW,
        37 => STWU,
        38 => STB,
        39 => STBU,
        40 => LHZ,
        41 => LHZU,
        42 => LHA,
        43 => LHAU,
        44 => STH,
        45 => STHU,
        _ => GENERIC,
    }
}

/// The instruction cache's entry for word `i`: the operation in the high
/// half, the word in the low. 0 (the word 0, which is no instruction) is
/// never cached, so an entry of 0 means "not cached".
#[inline]
pub(crate) fn entry(i: u32) -> u64 {
    u64::from(decode(i)) << 32 | u64::from(i)
}

impl Cpu {
    /// Execute word `i`, whose operation is `op` (from [`decode`]).
    #[inline(always)]
    pub(crate) fn execute_op<B: Bus>(&mut self, bus: &mut B, op: u8, i: u32) -> Result<(), Exc> {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        let simm = i as i16 as i32 as u32;
        let uimm = i & 0xFFFF;
        match op {
            LWZ => self.gpr[d] = self.load(bus, self.base(a).wrapping_add(simm), 4)?,
            STW => self.store(bus, self.base(a).wrapping_add(simm), 4, self.gpr[d])?,
            LHAU => {
                let ea = self.gpr[a].wrapping_add(simm);
                self.gpr[d] = self.load(bus, ea, 2)? as u16 as i16 as i32 as u32;
                self.gpr[a] = ea;
            }
            BC => {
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
            B => {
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
            BCLR => {
                let target = self.lr & !3;
                let take = self.branch_cond(d as u32, a as u32);
                if i & 1 != 0 {
                    self.lr = self.pc.wrapping_add(4);
                }
                if take {
                    self.next_pc = target;
                }
            }
            BCCTR => {
                let target = self.ctr & !3;
                // bcctr never decrements CTR.
                let take = d & 0x10 != 0 || self.cr_bit(a as u32) == (d & 8 != 0);
                if i & 1 != 0 {
                    self.lr = self.pc.wrapping_add(4);
                }
                if take {
                    self.next_pc = target;
                }
            }
            MTXER => self.xer = self.gpr[d],
            MTLR => self.lr = self.gpr[d],
            MTCTR => self.ctr = self.gpr[d],
            MFXER => self.gpr[d] = self.xer,
            MFLR => self.gpr[d] = self.lr,
            MFCTR => self.gpr[d] = self.ctr,
            MFTBL => self.gpr[d] = self.tb as u32,
            MFTBU => self.gpr[d] = (self.tb >> 32) as u32,
            ADDI => self.gpr[d] = self.base(a).wrapping_add(simm),
            ADDIS => self.gpr[d] = self.base(a).wrapping_add(uimm << 16),
            MULLI => self.gpr[d] = (self.gpr[a] as i32).wrapping_mul(simm as i32) as u32,
            SUBFIC => {
                let (r, c, _) = add_c(!self.gpr[a], simm, 1);
                self.set_ca(c);
                self.gpr[d] = r;
            }
            CMPLI => self.compare((i >> 23) & 7, i64::from(self.gpr[a]), i64::from(uimm)),
            CMPI => self.compare(
                (i >> 23) & 7,
                i64::from(self.gpr[a] as i32),
                i64::from(simm as i32),
            ),
            ADDIC | ADDIC_RC => {
                let (r, c, _) = add_c(self.gpr[a], simm, 0);
                self.set_ca(c);
                self.gpr[d] = r;
                if op == ADDIC_RC {
                    self.set_cr0(r);
                }
            }
            RLWIMI => {
                let m = rot_mask((i >> 6) & 31, (i >> 1) & 31);
                let r = self.gpr[d].rotate_left((i >> 11) & 31);
                let v = (r & m) | (self.gpr[a] & !m);
                self.finish(i, a, v);
            }
            RLWINM => {
                let m = rot_mask((i >> 6) & 31, (i >> 1) & 31);
                let v = self.gpr[d].rotate_left((i >> 11) & 31) & m;
                self.finish(i, a, v);
            }
            RLWNM => {
                let m = rot_mask((i >> 6) & 31, (i >> 1) & 31);
                let v = self.gpr[d].rotate_left(self.gpr[b] & 31) & m;
                self.finish(i, a, v);
            }
            ORI => self.gpr[a] = self.gpr[d] | uimm,
            ORIS => self.gpr[a] = self.gpr[d] | (uimm << 16),
            XORI => self.gpr[a] = self.gpr[d] ^ uimm,
            XORIS => self.gpr[a] = self.gpr[d] ^ (uimm << 16),
            ANDI => {
                let v = self.gpr[d] & uimm;
                self.gpr[a] = v;
                self.set_cr0(v);
            }
            ANDIS => {
                let v = self.gpr[d] & (uimm << 16);
                self.gpr[a] = v;
                self.set_cr0(v);
            }
            CMP => self.compare(
                (i >> 23) & 7,
                i64::from(self.gpr[a] as i32),
                i64::from(self.gpr[b] as i32),
            ),
            CMPL => self.compare(
                (i >> 23) & 7,
                i64::from(self.gpr[a]),
                i64::from(self.gpr[b]),
            ),
            ADD | ADDC | ADDE | SUBF | SUBFC | SUBFE | NEG | MULLW => {
                let (x, y) = (self.gpr[a], self.gpr[b]);
                let (r, carry, ov) = match op {
                    ADD => {
                        let (r, _, o) = add_c(x, y, 0);
                        (r, None, o)
                    }
                    ADDC => {
                        let (r, c, o) = add_c(x, y, 0);
                        (r, Some(c), o)
                    }
                    ADDE => {
                        let (r, c, o) = add_c(x, y, self.ca());
                        (r, Some(c), o)
                    }
                    SUBF => {
                        let (r, _, o) = add_c(!x, y, 1);
                        (r, None, o)
                    }
                    SUBFC => {
                        let (r, c, o) = add_c(!x, y, 1);
                        (r, Some(c), o)
                    }
                    SUBFE => {
                        let (r, c, o) = add_c(!x, y, self.ca());
                        (r, Some(c), o)
                    }
                    NEG => (x.wrapping_neg(), None, x == 0x8000_0000),
                    _ => {
                        let w = i64::from(x as i32) * i64::from(y as i32);
                        (w as u32, None, w != i64::from(w as i32))
                    }
                };
                if let Some(c) = carry {
                    self.set_ca(c);
                }
                // OE: bit 0x200 of the extended opcode.
                if i & 0x400 != 0 {
                    self.set_ov(ov);
                }
                self.finish(i, d, r);
            }
            AND => self.finish(i, a, self.gpr[d] & self.gpr[b]),
            ANDC => self.finish(i, a, self.gpr[d] & !self.gpr[b]),
            NOR => self.finish(i, a, !(self.gpr[d] | self.gpr[b])),
            XOR => self.finish(i, a, self.gpr[d] ^ self.gpr[b]),
            OR => self.finish(i, a, self.gpr[d] | self.gpr[b]),
            SLW | SRW => {
                let n = self.gpr[b] & 0x3F;
                let v = if n > 31 {
                    0
                } else if op == SLW {
                    self.gpr[d] << n
                } else {
                    self.gpr[d] >> n
                };
                self.finish(i, a, v);
            }
            SRAWI => {
                let n = b as u32;
                let s = self.gpr[d] as i32;
                let ca = s < 0 && (s as u32) & ((1u32 << n) - 1) != 0;
                self.set_ca(ca);
                self.finish(i, a, (s >> n) as u32);
            }
            CNTLZW => self.finish(i, a, self.gpr[d].leading_zeros()),
            EXTSH => self.finish(i, a, self.gpr[d] as u16 as i16 as i32 as u32),
            EXTSB => self.finish(i, a, self.gpr[d] as u8 as i8 as i32 as u32),
            LWZX => self.gpr[d] = self.load(bus, self.base(a).wrapping_add(self.gpr[b]), 4)?,
            STWX => self.store(bus, self.base(a).wrapping_add(self.gpr[b]), 4, self.gpr[d])?,
            LBZX => self.gpr[d] = self.load(bus, self.base(a).wrapping_add(self.gpr[b]), 1)?,
            LHZX => self.gpr[d] = self.load(bus, self.base(a).wrapping_add(self.gpr[b]), 2)?,
            MTCRF => {
                let crm = (i >> 12) & 0xFF;
                let mut m = 0u32;
                for k in 0..8 {
                    if crm & (0x80 >> k) != 0 {
                        m |= 0xF << (28 - 4 * k);
                    }
                }
                self.cr = (self.cr & !m) | (self.gpr[d] & m);
            }
            MFCR => self.gpr[d] = self.cr,
            LWZU | LBZU | LHZU => {
                let ea = self.gpr[a].wrapping_add(simm);
                let n = match op {
                    LWZU => 4,
                    LBZU => 1,
                    _ => 2,
                };
                self.gpr[d] = self.load(bus, ea, n)?;
                self.gpr[a] = ea;
            }
            LBZ => self.gpr[d] = self.load(bus, self.base(a).wrapping_add(simm), 1)?,
            LHZ => self.gpr[d] = self.load(bus, self.base(a).wrapping_add(simm), 2)?,
            LHA => {
                let ea = self.base(a).wrapping_add(simm);
                self.gpr[d] = self.load(bus, ea, 2)? as u16 as i16 as i32 as u32;
            }
            STB => self.store(bus, self.base(a).wrapping_add(simm), 1, self.gpr[d])?,
            STH => self.store(bus, self.base(a).wrapping_add(simm), 2, self.gpr[d])?,
            STWU | STBU | STHU => {
                let ea = self.gpr[a].wrapping_add(simm);
                let n = match op {
                    STWU => 4,
                    STBU => 1,
                    _ => 2,
                };
                self.store(bus, ea, n, self.gpr[d])?;
                self.gpr[a] = ea;
            }
            _ => return self.execute(bus, i),
        }
        Ok(())
    }
}
