//! The PowerPC 601's POWER instructions: the ones of IBM's POWER
//! architecture the 601 kept for compatibility (`abs`, `doz`, `mul`, `div`,
//! the shifts with MQ, `rlmi`, `lscbx`...), which the 750 and later do not
//! have (there they are illegal, as `Cpu::execute` leaves them). Several use
//! MQ, the multiply-quotient register (SPR 0).
//!
//! Their encodings are slots of the primary opcode 31 that PowerPC leaves
//! empty, and the primary opcodes 9 (`dozi`) and 22 (`rlmi`). The
//! definitions are IBM's (POWER) and Motorola's (the 601 user's manual);
//! the edge cases (division by zero and overflow, which results CR0
//! describes) follow DingusPPC's model of the 601, read for the facts.

use crate::exec::rot_mask;
use crate::{Bus, Cpu, Exc};

const XER_SO: u32 = 0x8000_0000;
const XER_OV: u32 = 0x4000_0000;

/// SPR 0, the multiply-quotient register.
pub const MQ: usize = 0;

impl Cpu {
    pub fn mq(&self) -> u32 {
        self.spr_misc[MQ]
    }

    pub fn set_mq(&mut self, v: u32) {
        self.spr_misc[MQ] = v;
    }

    /// Overflow from an `o` form: OV set with SO, or OV cleared.
    fn power_ov(&mut self, oe: bool, ov: bool) {
        if oe {
            if ov {
                self.xer |= XER_SO | XER_OV;
            } else {
                self.xer &= !XER_OV;
            }
        }
    }

    fn rc(&mut self, i: u32, v: u32) {
        if i & 1 != 0 {
            self.set_cr0(v);
        }
    }

    /// `dozi` (9) and `rlmi` (22).
    pub(crate) fn power_primary(&mut self, i: u32) {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        if i >> 26 == 9 {
            let simm = i as i16 as i32;
            let x = self.gpr[a] as i32;
            self.gpr[d] = if x > simm {
                0
            } else {
                (simm as u32).wrapping_sub(x as u32)
            };
        } else {
            let m = rot_mask((i >> 6) & 31, (i >> 1) & 31);
            let r = self.gpr[d].rotate_left(self.gpr[b] & 31);
            let v = (r & m) | (self.gpr[a] & !m);
            self.gpr[a] = v;
            self.rc(i, v);
        }
    }

    /// A POWER instruction of primary opcode 31 (extended opcode `xo`, the
    /// ten bits): `None` when `xo` is not one.
    pub(crate) fn power31<B: Bus>(
        &mut self,
        bus: &mut B,
        i: u32,
        xo: u32,
    ) -> Option<Result<(), Exc>> {
        let (s, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        // The XO forms (`abs` to `divs`), with OE in bit 10.
        let oe = xo & 0x200 != 0;
        match xo & 0x1FF {
            360 => {
                let x = self.gpr[a];
                let v = (x as i32).unsigned_abs();
                self.power_ov(oe, x == 0x8000_0000);
                self.gpr[s] = v;
                self.rc(i, v);
                return Some(Ok(()));
            }
            488 => {
                let x = self.gpr[a] as i32;
                let v = if x < 0 {
                    x as u32
                } else {
                    x.wrapping_neg() as u32
                };
                self.power_ov(oe, false);
                self.gpr[s] = v;
                self.rc(i, v);
                return Some(Ok(()));
            }
            264 => {
                let (x, y) = (self.gpr[a], self.gpr[b]);
                let v = if (x as i32) < (y as i32) {
                    y.wrapping_sub(x)
                } else {
                    0
                };
                self.power_ov(oe, (v as i32) < 0);
                self.gpr[s] = v;
                self.rc(i, v);
                return Some(Ok(()));
            }
            107 => {
                let p = i64::from(self.gpr[a] as i32) * i64::from(self.gpr[b] as i32);
                self.gpr[s] = (p >> 32) as u32;
                self.set_mq(p as u32);
                self.power_ov(oe, p != i64::from(p as i32));
                // CR0 describes the low word (MQ).
                self.rc(i, p as u32);
                return Some(Ok(()));
            }
            331 => {
                // (rA || MQ) / rB: the quotient to rD, the remainder to MQ.
                let dividend = (u64::from(self.gpr[a]) << 32 | u64::from(self.mq())) as i64;
                let divisor = i64::from(self.gpr[b] as i32);
                let (q, r, ov) = if divisor == 0 || (dividend == i64::MIN && divisor == -1) {
                    (0x8000_0000, 0, true)
                } else {
                    let q = dividend / divisor;
                    (
                        q as u32,
                        (dividend % divisor) as u32,
                        q != i64::from(q as i32),
                    )
                };
                self.gpr[s] = q;
                self.set_mq(r);
                self.power_ov(oe, ov);
                // CR0 describes the remainder.
                self.rc(i, r);
                return Some(Ok(()));
            }
            363 => {
                let (x, y) = (self.gpr[a] as i32, self.gpr[b] as i32);
                let (q, r, ov) = if y == 0 {
                    (u32::MAX, x as u32, true)
                } else if x == i32::MIN && y == -1 {
                    (0x8000_0000, 0, true)
                } else {
                    ((x / y) as u32, (x % y) as u32, false)
                };
                self.gpr[s] = q;
                self.set_mq(r);
                self.power_ov(oe, ov);
                self.rc(i, r);
                return Some(Ok(()));
            }
            _ => {}
        }
        let rs = self.gpr[s];
        let n = self.gpr[b] & 31;
        let wide = self.gpr[b] & 0x20 != 0;
        let sh = b as u32;
        let mq = self.mq();
        // Results that go to rA, and the new MQ when it changes.
        let (v, new_mq): (u32, Option<u32>) = match xo {
            // clcs: the cache line sizes (rA names which), 601 values.
            531 => {
                self.gpr[s] = match a & 15 {
                    0..=3 | 0xC..=0xF => 64,
                    4..=6 => 32,
                    7 => 1,
                    8 | 9 => 8,
                    _ => 0x8000,
                };
                return Some(Ok(()));
            }
            277 => return Some(self.lscbx(bus, i)),
            // maskg: ones from bit rS to bit rB, wrapping.
            29 => (rot_mask(rs & 31, self.gpr[b] & 31), None),
            // maskir: rS inserted into rA under the mask rB.
            541 => ((self.gpr[a] & !self.gpr[b]) | (rs & self.gpr[b]), None),
            // rrib: bit 0 of rS to bit rB of rA.
            537 => {
                let bit = 0x8000_0000u32 >> n;
                let v = if rs & 0x8000_0000 != 0 {
                    self.gpr[a] | bit
                } else {
                    self.gpr[a] & !bit
                };
                (v, None)
            }
            // sle, sliq: shift left, MQ the rotation.
            153 => (rs << n, Some(rs.rotate_left(n))),
            184 => (rs << sh, Some(rs.rotate_left(sh))),
            // sleq, slliq: the rotation under the mask, MQ outside it.
            217 | 248 => {
                let k = if xo == 217 { n } else { sh };
                let r = rs.rotate_left(k);
                let m = rot_mask(0, 31 - k);
                ((r & m) | (mq & !m), Some(r))
            }
            // sllq: as sleq without changing MQ; with rB bit 26, MQ alone.
            216 => {
                let m = rot_mask(0, 31 - n);
                let v = if wide {
                    mq & m
                } else {
                    (rs.rotate_left(n) & m) | (mq & !m)
                };
                (v, None)
            }
            // slq: shift left (zero with rB bit 26), MQ the rotation.
            152 => (if wide { 0 } else { rs << n }, Some(rs.rotate_left(n))),
            // sre, sriq: shift right, MQ the rotation.
            665 => (rs >> n, Some(rs.rotate_right(n))),
            696 => (rs >> sh, Some(rs.rotate_right(sh))),
            // sreq, srliq: the rotation under the mask, MQ outside it.
            729 | 760 => {
                let k = if xo == 729 { n } else { sh };
                let r = rs.rotate_right(k);
                let m = rot_mask(k, 31);
                ((r & m) | (mq & !m), Some(r))
            }
            // srlq: as sreq without changing MQ; with rB bit 26, MQ alone.
            728 => {
                let m = rot_mask(n, 31);
                let v = if wide {
                    mq & m
                } else {
                    (rs.rotate_right(n) & m) | (mq & !m)
                };
                (v, None)
            }
            // srq: shift right (zero with rB bit 26), MQ the rotation.
            664 => (if wide { 0 } else { rs >> n }, Some(rs.rotate_right(n))),
            // srea, sraiq, sraq: algebraic shifts, CA when a negative
            // number lost one bits; MQ the rotation.
            921 | 952 | 920 => {
                let k = if xo == 952 { sh } else { n };
                let (v, lost) = if xo == 920 && wide {
                    (((rs as i32) >> 31) as u32, rs)
                } else {
                    (((rs as i32) >> k) as u32, rs & (1u32 << k).wrapping_sub(1))
                };
                self.set_ca(rs & 0x8000_0000 != 0 && lost != 0);
                (v, Some(rs.rotate_right(k)))
            }
            _ => return None,
        };
        self.gpr[a] = v;
        if let Some(m) = new_mq {
            self.set_mq(m);
        }
        self.rc(i, v);
        Some(Ok(()))
    }

    /// `lscbx`: load bytes into rD and on until XER's byte count or a byte
    /// equal to XER's comparison byte (bits 16-23); XER's count becomes the
    /// bytes loaded. rA and rB are not written. With Rc, CR0[EQ] says
    /// whether the byte was found.
    fn lscbx<B: Bus>(&mut self, bus: &mut B, i: u32) -> Result<(), Exc> {
        let (d, a, b) = (Self::rd(i), Self::ra(i), Self::rb(i));
        let ea = self.base(a).wrapping_add(self.gpr[b]);
        let count = self.xer & 0x7F;
        let want = (self.xer >> 8) & 0xFF;
        let mut reg = d;
        let mut word = 0u32;
        let mut loaded = 0;
        let mut found = false;
        while loaded < count {
            let v = self.load(bus, ea.wrapping_add(loaded), 1)?;
            let sh = 24 - 8 * (loaded % 4);
            word |= v << sh;
            loaded += 1;
            if loaded % 4 == 0 {
                if reg != a && reg != b {
                    self.gpr[reg] = word;
                }
                reg = (reg + 1) & 31;
                word = 0;
            }
            if v == want {
                found = true;
                break;
            }
        }
        if loaded % 4 != 0 && reg != a && reg != b {
            self.gpr[reg] = word;
        }
        self.xer = (self.xer & !0x7F) | loaded;
        if i & 1 != 0 {
            let so = u32::from(self.xer & XER_SO != 0);
            self.set_cr_field(0, if found { 2 } else { 0 } | so);
        }
        Ok(())
    }
}
