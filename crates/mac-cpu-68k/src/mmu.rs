//! The 68030's on-chip paged MMU: translation registers (TC, CRP, SRP, TT0,
//! TT1, MMUSR), a table walker for 4-byte (short) and 8-byte (long)
//! descriptors with early termination, a 32-entry software ATC, and the
//! PMOVE / PTEST / PFLUSH / PFLUSHA / PLOAD instructions.
//!
//! Descriptor bit layout (from the 68030 User's Manual as remembered, and
//! cross-checked against well-known emulator constants): DT bits 1-0
//! (0 invalid, 1 page, 2 valid 4-byte table, 3 valid 8-byte table), WP bit 2,
//! U (used) bit 3, M (modified) bit 4, CI bit 6, S (supervisor only, long
//! format) bit 8 of the first long, L/U and limit in bits 31 and 30-16 of the
//! first long of a long descriptor. It has not been checked against a real
//! chip or ROM.
//!
//! Not modelled: function-code-dependent walks beyond the simple FCL level,
//! the 22-entry replacement policy (the ATC is direct-mapped), PBcc / PScc /
//! PDBcc / PTRAPcc, and the PMMU applying to exception-frame stacking and
//! vector fetches (those use physical addresses).

use crate::bus::Bus;
use crate::cpu::{Cpu, Exception};
use crate::regs::Size;

/// Entries in the address translation cache (the 68030 has 22, fully associative).
const ATC_ENTRIES: usize = 22;
const DT_MASK: u32 = 3;
const WP: u32 = 0x04;
const USED: u32 = 0x08;
const MODIFIED: u32 = 0x10;
const SUP_ONLY: u32 = 0x100;

/// Why a translation failed (and what PTEST reports).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Invalid,
    Limit,
    Supervisor,
    WriteProtect,
    /// A bus error while reading a descriptor.
    Bus,
}

/// A completed walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    pub phys: u32,
    /// Offset bits of the page (log2 of its size, larger for early termination).
    pub shift: u8,
    pub levels: u8,
    /// Physical address of the last descriptor read.
    pub last_desc: u32,
    pub wp: bool,
    pub modified: bool,
    pub transparent: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Atc {
    valid: bool,
    sup: bool,
    shift: u8,
    log: u32,
    phys: u32,
    wp: bool,
    modified: bool,
}

/// Entries at the front of a translation cache that are not reordered on a
/// hit: an entry found further down is moved to the front.
pub(crate) const HOT: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Mmu {
    pub tc: u32,
    pub crp: u64,
    pub srp: u64,
    pub tt0: u32,
    pub tt1: u32,
    pub mmusr: u16,
    /// Translation or a transparent window is enabled.
    pub active: bool,
    atc: [Atc; ATC_ENTRIES],
    /// A 68040 MMU: `translate` and `test` use the three-level walker of
    /// `mmu040.rs` and the registers below instead of the 68030's.
    pub m040: bool,
    /// 68040 user root pointer (the supervisor one is in `srp`), the
    /// instruction and data transparent-translation registers and the MMUSR.
    pub urp: u32,
    pub itt0: u32,
    pub itt1: u32,
    pub dtt0: u32,
    pub dtt1: u32,
    pub mmusr40: u32,
    pub(crate) atc40: [crate::mmu040::Atc40; crate::mmu040::ATC40_ENTRIES],
    pub(crate) atc40_next: usize,
    /// Next entry to replace (round robin).
    atc_next: usize,
    /// Table walks done (diagnostics, tests).
    pub walks: u64,
}

const TC_E: u32 = 1 << 31;
const TC_SRE: u32 = 1 << 25;
const TC_FCL: u32 = 1 << 24;

impl Mmu {
    /// A 68040 MMU (translation, TTRs and registers: see `mmu040.rs`).
    pub fn for_040() -> Mmu {
        Mmu {
            m040: true,
            ..Mmu::default()
        }
    }

    fn refresh(&mut self) {
        self.active = self.tc & TC_E != 0 || self.tt0 & 0x8000 != 0 || self.tt1 & 0x8000 != 0;
    }

    /// Drop every ATC entry.
    pub fn flush_all(&mut self) {
        self.atc = [Atc::default(); ATC_ENTRIES];
    }

    /// Drop entries whose function code matches `fc` under `mask`
    /// (and, when given, whose page contains `addr`).
    pub fn flush(&mut self, fc: u8, mask: u8, addr: Option<u32>) {
        for e in &mut self.atc {
            let efc_sup = u8::from(e.sup) << 2;
            let hit_fc = (efc_sup ^ fc) & mask & 4 == 0;
            let hit_addr = addr.is_none_or(|a| (a ^ e.log) >> e.shift == 0);
            if e.valid && hit_fc && hit_addr {
                e.valid = false;
            }
        }
    }

    fn tt_match(tt: u32, addr: u32, fc: u8, write: bool) -> bool {
        if tt & 0x8000 == 0 {
            return false;
        }
        let (base, mask) = (tt >> 24, (tt >> 16) & 0xFF);
        if ((addr >> 24) ^ base) & !mask & 0xFF != 0 {
            return false;
        }
        let (fcb, fcm) = (((tt >> 4) & 7) as u8, (tt & 7) as u8);
        if (fc ^ fcb) & !fcm & 7 != 0 {
            return false;
        }
        let rwm = tt & 0x100 != 0;
        let read_only = tt & 0x200 != 0;
        rwm || read_only != write
    }

    /// A transparent-translation window covers this access.
    pub fn transparent(&self, addr: u32, fc: u8, write: bool) -> bool {
        Self::tt_match(self.tt0, addr, fc, write) || Self::tt_match(self.tt1, addr, fc, write)
    }
}

fn read32<B: Bus>(bus: &mut B, addr: u32) -> Result<u32, Fault> {
    let v = bus.read32(addr);
    if bus.take_bus_error() {
        Err(Fault::Bus)
    } else {
        Ok(v)
    }
}

fn write32<B: Bus>(bus: &mut B, addr: u32, v: u32) -> Result<(), Fault> {
    bus.write32(addr, v);
    if bus.take_bus_error() {
        Err(Fault::Bus)
    } else {
        Ok(())
    }
}

impl Mmu {
    /// Walk the tables for `addr`. `update` sets the used/modified bits in
    /// memory (normal accesses and PLOAD; PTEST leaves them alone).
    pub fn walk<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        fc: u8,
        write: bool,
        update: bool,
    ) -> Result<Walk, Fault> {
        if self.transparent(addr, fc, write) {
            return Ok(Walk {
                phys: addr,
                shift: 32,
                levels: 0,
                last_desc: 0,
                wp: false,
                modified: true,
                transparent: true,
            });
        }
        self.walks += 1;
        let supervisor = fc & 4 != 0;
        let root = if self.tc & TC_SRE != 0 && supervisor {
            self.srp
        } else {
            self.crp
        };
        let (rhi, rlo) = ((root >> 32) as u32, root as u32);
        let mut dt = rhi & DT_MASK;
        let mut table = rlo & 0xFFFF_FFF0;
        let (is, levels_bits) = (
            (self.tc >> 16) & 0xF,
            [
                (self.tc >> 12) & 0xF,
                (self.tc >> 8) & 0xF,
                (self.tc >> 4) & 0xF,
                self.tc & 0xF,
            ],
        );
        // The root's limit applies to the first index; later long-format
        // tables carry their own.
        let mut limit: Option<(bool, u32)> =
            (dt >= 2).then_some((rhi & 0x8000_0000 != 0, (rhi >> 16) & 0x7FFF));
        let mut consumed = is;
        let mut levels = 0u8;
        let mut wp = false;
        let mut last_desc;
        if dt == 0 {
            return Err(Fault::Invalid);
        }
        if dt == 1 {
            // The root pointer itself is a page descriptor.
            let phys = table.wrapping_add(addr << is >> is);
            return Ok(Walk {
                phys,
                shift: (32 - is) as u8,
                levels: 0,
                last_desc: 0,
                wp: false,
                modified: true,
                transparent: false,
            });
        }
        let mut pending: Option<u32> = (self.tc & TC_FCL != 0).then_some(u32::from(fc & 7));
        let mut level = 0;
        loop {
            // Index: the function code (FCL level) or the next field of bits.
            let (index, bits) = if let Some(f) = pending.take() {
                (f, 0)
            } else if level < 4 {
                let n = levels_bits[level];
                level += 1;
                if n == 0 {
                    continue;
                }
                // A translation control whose fields add up to more than
                // the address has no table to index.
                if consumed + n > 32 {
                    return Err(Fault::Invalid);
                }
                let idx = (addr << consumed) >> (32 - n);
                (idx, n)
            } else {
                return Err(Fault::Invalid);
            };
            if let Some((lower, lim)) = limit {
                if if lower { index < lim } else { index > lim } {
                    return Err(Fault::Limit);
                }
            }
            consumed += bits;
            let size = if dt == 3 { 8 } else { 4 };
            let at = table.wrapping_add(index.wrapping_mul(size));
            levels += 1;
            last_desc = at;
            let w0 = read32(bus, at)?;
            let (d, addr_word, long_desc) = if dt == 3 {
                (w0, read32(bus, at.wrapping_add(4))?, true)
            } else {
                (w0, w0, false)
            };
            let ddt = d & DT_MASK;
            if ddt == 0 {
                return Err(Fault::Invalid);
            }
            if long_desc && d & SUP_ONLY != 0 && !supervisor {
                return Err(Fault::Supervisor);
            }
            wp |= d & WP != 0;
            if update && d & USED == 0 {
                write32(bus, at, d | USED)?;
            }
            if ddt == 1 {
                // A page descriptor: early termination or the last level.
                let mut modified = d & MODIFIED != 0;
                if write {
                    if wp {
                        return Err(Fault::WriteProtect);
                    }
                    if update && !modified {
                        write32(bus, at, d | USED | MODIFIED)?;
                        modified = true;
                    }
                }
                let shift = 32 - consumed;
                let base = if long_desc { addr_word } else { d } & 0xFFFF_FF00;
                let offset = if shift >= 32 {
                    addr
                } else {
                    addr & ((1u32 << shift) - 1)
                };
                return Ok(Walk {
                    phys: base.wrapping_add(offset),
                    shift: shift as u8,
                    levels,
                    last_desc,
                    wp,
                    modified,
                    transparent: false,
                });
            }
            dt = ddt;
            table = addr_word & 0xFFFF_FFF0;
            limit = long_desc.then_some((d & 0x8000_0000 != 0, (d >> 16) & 0x7FFF));
        }
    }

    /// Translate through the ATC, walking on a miss.
    pub fn translate<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        fc: u8,
        write: bool,
    ) -> Result<u32, Fault> {
        if self.m040 {
            return self.translate040(bus, addr, fc, write);
        }
        if self.transparent(addr, fc, write) || self.tc & TC_E == 0 {
            return Ok(addr);
        }
        let sup = fc & 4 != 0;
        // Most recently used first (see `translate040`).
        if let Some(i) = self.atc.iter().position(|e| {
            e.valid
                && e.sup == sup
                && (addr ^ e.log) >> e.shift == 0
                && (!write || (!e.wp && e.modified))
        }) {
            let e = self.atc[i];
            // (the first few entries are the hot set and stay where they are)
            if i >= HOT {
                self.atc[..=i].rotate_right(1);
            }
            let off = addr & ((1u64 << e.shift) - 1) as u32;
            return Ok(e.phys.wrapping_add(off));
        }
        let w = self.walk(bus, addr, fc, write, true)?;
        if w.shift < 32 {
            let mask = (1u32 << w.shift) - 1;
            let entry = Atc {
                valid: true,
                sup,
                shift: w.shift,
                log: addr & !mask,
                phys: w.phys.wrapping_sub(addr & mask),
                wp: w.wp,
                modified: w.modified,
            };
            // Replace an entry for the same page (e.g. a write after a read
            // that had to set the modified bit), else the next one in turn.
            let slot = self
                .atc
                .iter()
                .position(|e| e.valid && e.sup == sup && e.log == entry.log)
                .unwrap_or_else(|| {
                    let n = self.atc_next;
                    self.atc_next = (n + 1) % ATC_ENTRIES;
                    n
                });
            self.atc[slot] = entry;
        }
        Ok(w.phys)
    }

    /// PTEST's MMUSR for an address.
    pub fn test<B: Bus>(&mut self, bus: &mut B, addr: u32, fc: u8, write: bool) -> (u16, Walk) {
        if self.m040 {
            return self.test040(bus, addr, fc, write);
        }
        let none = Walk {
            phys: 0,
            shift: 0,
            levels: 0,
            last_desc: 0,
            wp: false,
            modified: false,
            transparent: false,
        };
        if self.transparent(addr, fc, write) {
            return (0x0040, none);
        }
        // PTEST reports without touching the used/modified bits.
        let probe_write = false;
        match self.walk(bus, addr, fc, probe_write, false) {
            Ok(w) => {
                let mut sr = u16::from(w.levels);
                if w.wp {
                    // W is bit 11 (bit 12 is reserved and reads 0); the
                    // conditions of PBcc and its relatives test it there.
                    sr |= 0x0800;
                }
                if w.modified {
                    sr |= 0x0200;
                }
                (sr, w)
            }
            Err(f) => {
                let bits = match f {
                    Fault::Invalid => 0x0400,
                    Fault::Limit => 0x4000,
                    Fault::Supervisor => 0x2000,
                    Fault::WriteProtect => 0x0800,
                    Fault::Bus => 0x8000,
                };
                (bits, none)
            }
        }
    }
}

type R = Result<u32, Exception>;

impl Cpu {
    /// Function code of the current access.
    fn access_fc(&self, program: bool) -> u8 {
        (if self.supervisor() { 4 } else { 0 }) | if program { 2 } else { 1 }
    }

    /// Logical to physical for a data or program access; a failed
    /// translation is a bus error at the logical address.
    pub(crate) fn translate_access<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        write: bool,
        program: bool,
    ) -> Result<u32, Exception> {
        let fc = self.access_fc(program);
        self.mmu
            .translate(bus, addr, fc, write)
            .map_err(|_| Exception::BusError {
                addr,
                write,
                program,
            })
    }

    /// Function code from a PMMU instruction's 5-bit field.
    fn pmmu_fc(&self, spec: u16) -> u8 {
        match spec {
            0 => self.sfc,
            1 => self.dfc,
            s if s & 0x18 == 0x10 => (s & 7) as u8,
            s if s & 0x18 == 8 => (self.d[usize::from(s & 7)] & 7) as u8,
            _ => 0,
        }
    }

    /// PBcc / PScc / PDBcc / PTRAPcc condition on the MMUSR (cond 0-15 in
    /// pairs: B, L, S, W, I, G, C set / clear). The 68030 has no G or C
    /// bits, so those conditions read as "clear".
    fn pmmu_condition(&self, cond: u16) -> bool {
        let bit = match (cond >> 1) & 7 {
            0 => 15, // B
            1 => 14, // L
            2 => 13, // S
            3 => 11, // W
            4 => 10, // I
            _ => 99, // G, C: absent
        };
        let set = bit < 16 && self.mmu.mmusr & (1 << bit) != 0;
        set == (cond & 1 == 0)
    }

    /// PBcc: branch when the MMUSR condition holds.
    fn pmmu_bcc<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let base = self.pc;
        let disp = if ir & 0x40 != 0 {
            self.fetch32(bus)?
        } else {
            self.fetch16(bus)? as i16 as i32 as u32
        };
        if self.pmmu_condition(ir & 0x0F) {
            self.jump(bus, base.wrapping_add(disp), self.start_pc.wrapping_add(2))?;
            Ok(14)
        } else {
            Ok(8)
        }
    }

    /// PScc, PDBcc and PTRAPcc.
    fn pmmu_scc<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let ext = self.fetch16(bus)?;
        let cond = self.pmmu_condition(ext & 0x0F);
        match mode {
            1 => {
                let disp = self.fetch16(bus)? as i16 as i32 as u32;
                if cond {
                    return Ok(14);
                }
                let r = usize::from(reg);
                let cnt = (self.d[r] as u16).wrapping_sub(1);
                self.d[r] = (self.d[r] & 0xFFFF_0000) | u32::from(cnt);
                if cnt != 0xFFFF {
                    let target = self.pc.wrapping_sub(2).wrapping_add(disp);
                    self.jump(bus, target, self.start_pc.wrapping_add(4))?;
                }
                Ok(14)
            }
            7 if matches!(reg, 2..=4) => {
                match reg {
                    2 => {
                        self.fetch16(bus)?;
                    }
                    3 => {
                        self.fetch32(bus)?;
                    }
                    _ => {}
                }
                if cond {
                    Err(Exception::TrapV)
                } else {
                    Ok(8)
                }
            }
            _ => {
                crate::exec::check(mode, reg, crate::exec::DATA_ALT)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Byte)?;
                self.write_ea(bus, ea, Size::Byte, if cond { 0xFF } else { 0 })?;
                Ok(16)
            }
        }
    }

    pub(crate) fn pmmu_exec<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        match (ir >> 6) & 7 {
            1 => return self.pmmu_scc(bus, ir),
            2 | 3 => return self.pmmu_bcc(bus, ir),
            _ => {}
        }
        self.privileged()?;
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let ext = self.fetch16(bus)?;
        let class = ext >> 13;
        let rw_read = ext & 0x200 != 0;
        // FD: write the register without flushing the ATC (PMOVEFD).
        let fd = ext & 0x100 != 0;
        match class {
            // PMOVE of TT0 / TT1. Only writes to TC, SRP and CRP flush the
            // ATC: the Classic II's ROM loads an entry with PLOAD, then
            // writes TT0 and TT1, then CRP (PMOVEFD), then reads TC's new
            // value through that entry.
            0 if matches!((ext >> 10) & 7, 2 | 3) => {
                let which = (ext >> 10) & 7;
                self.pmove(bus, mode, reg, rw_read, true, |m| {
                    if which == 2 {
                        &mut m.tt0
                    } else {
                        &mut m.tt1
                    }
                })
            }
            // PMOVE of TC, SRP, CRP.
            2 => match (ext >> 10) & 7 {
                0 => self.pmove(bus, mode, reg, rw_read, fd, |m| &mut m.tc),
                2 | 3 => self.pmove64(bus, mode, reg, rw_read, (ext >> 10) & 7 == 3, fd),
                _ => Err(Exception::IllegalInstruction),
            },
            // PMOVE of MMUSR.
            3 if (ext >> 10) & 7 == 0 => self.pmove_mmusr(bus, mode, reg, rw_read),
            // PLOAD, PFLUSH, PFLUSHA.
            1 => {
                let mode_bits = (ext >> 10) & 7;
                let fc = self.pmmu_fc(ext & 0x1F);
                let mask = ((ext >> 5) & 7) as u8;
                match mode_bits {
                    0 => {
                        // PLOAD: walk and fill the ATC.
                        let addr = self.pmmu_address(bus, mode, reg)?;
                        let write = !rw_read;
                        self.mmu.translate(bus, addr, fc, write).ok();
                        Ok(20)
                    }
                    1 => {
                        self.mmu.flush_all();
                        Ok(20)
                    }
                    4 => {
                        self.mmu.flush(fc, mask, None);
                        Ok(20)
                    }
                    6 => {
                        let addr = self.pmmu_address(bus, mode, reg)?;
                        self.mmu.flush(fc, mask, Some(addr));
                        Ok(20)
                    }
                    _ => Err(Exception::IllegalInstruction),
                }
            }
            // PTEST.
            4 => {
                let level = ((ext >> 10) & 7) as u8;
                let fc = self.pmmu_fc(ext & 0x1F);
                let addr = self.pmmu_address(bus, mode, reg)?;
                let write = ext & 0x200 == 0;
                let (mut sr, walk) = self.mmu.test(bus, addr, fc, write);
                if level != 0 && walk.levels > level && sr & 7 != 0 {
                    sr = (sr & !7) | u16::from(level);
                }
                self.mmu.mmusr = sr;
                if ext & 0x100 != 0 {
                    self.a[usize::from((ext >> 5) & 7)] = walk.last_desc;
                }
                Ok(30)
            }
            _ => Err(Exception::IllegalInstruction),
        }
    }

    /// The address an operand names (control addressing, no access).
    fn pmmu_address<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8) -> Result<u32, Exception> {
        match self.decode_ea(bus, mode, reg, Size::Long)? {
            crate::ea::Ea::Mem(a) => Ok(a),
            _ => Err(Exception::IllegalInstruction),
        }
    }

    fn pmove<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: u8,
        reg: u8,
        from_mmu: bool,
        no_flush: bool,
        select: impl Fn(&mut Mmu) -> &mut u32,
    ) -> R {
        let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
        if from_mmu {
            let v = *select(&mut self.mmu);
            self.write_ea(bus, ea, Size::Long, v)?;
        } else {
            let v = self.read_ea(bus, ea, Size::Long)?;
            self.latch_prefetch(bus);
            *select(&mut self.mmu) = v;
            if !no_flush {
                self.mmu.flush_all();
            }
            self.mmu.refresh();
        }
        Ok(24)
    }

    /// Before a PMOVE changes the translation: where the two words after it,
    /// which the 68030's pipeline holds already, were under the old
    /// translation (see `Cpu::prefetch`). A word the old translation does
    /// not map is left to the ordinary fetch, which faults as it would.
    fn latch_prefetch<B: Bus>(&mut self, bus: &mut B) {
        self.prefetch = [None; 2];
        for k in 0..2 {
            let la = self.pc.wrapping_add(2 * k);
            let pa = if self.mmu.active {
                match self.translate_access(bus, la, false, true) {
                    Ok(pa) => pa,
                    Err(_) => return,
                }
            } else {
                la
            };
            self.prefetch[k as usize] = Some((la, pa));
        }
    }

    fn pmove64<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: u8,
        reg: u8,
        from_mmu: bool,
        crp: bool,
        no_flush: bool,
    ) -> R {
        let ea = self.decode_ea(bus, mode, reg, Size::Long)?;
        let crate::ea::Ea::Mem(addr) = ea else {
            return Err(Exception::IllegalInstruction);
        };
        let cur = if crp { self.mmu.crp } else { self.mmu.srp };
        if from_mmu {
            self.write_mem(bus, addr, Size::Long, (cur >> 32) as u32)?;
            self.write_mem(bus, addr.wrapping_add(4), Size::Long, cur as u32)?;
        } else {
            let hi = self.read_mem(bus, addr, Size::Long)?;
            let lo = self.read_mem(bus, addr.wrapping_add(4), Size::Long)?;
            let v = (u64::from(hi) << 32) | u64::from(lo);
            self.latch_prefetch(bus);
            if crp {
                self.mmu.crp = v;
            } else {
                self.mmu.srp = v;
            }
            if !no_flush {
                self.mmu.flush_all();
            }
        }
        Ok(28)
    }

    fn pmove_mmusr<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8, from_mmu: bool) -> R {
        let ea = self.decode_ea(bus, mode, reg, Size::Word)?;
        if from_mmu {
            let v = u32::from(self.mmu.mmusr);
            self.write_ea(bus, ea, Size::Word, v)?;
        } else {
            self.mmu.mmusr = self.read_ea(bus, ea, Size::Word)? as u16;
        }
        Ok(16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{regs, Variant};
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

    /// TC for a two-level 4 KB-page space: E, PS=12, TIA=10, TIB=10.
    const TC_2LEVEL: u32 = TC_E | (12 << 20) | (10 << 12) | (10 << 8);
    /// A root pointer limit that allows every index (upper limit $7FFF).
    const NO_LIMIT: u64 = 0x7FFF << 48;

    impl T {
        fn new() -> T {
            let mut cpu = Cpu::with_variant(Variant::M68030);
            cpu.pc = 0x1000;
            cpu.a[7] = 0xF000;
            cpu.set_sr(regs::S);
            T {
                cpu,
                bus: Ram(std::vec![0; 0x80_0000]),
                at: 0x1000,
            }
        }

        fn code(&mut self, w: &[u16]) -> &mut T {
            for x in w {
                self.bus.write16(self.at, *x);
                self.at += 2;
            }
            self
        }

        fn step(&mut self) -> &mut T {
            self.cpu.step(&mut self.bus);
            self
        }

        /// Level-2 entry `i` of the 4 KB-page space: a page descriptor.
        fn map(&mut self, i: u32, phys: u32, flags: u32) {
            self.bus.write32(0x5000 + 4 * i, phys | flags | 1);
        }

        /// Root at 0x4000 (entry 0 -> the level-2 table at 0x5000), with the
        /// code page (0x1000) and the handler page (0x3000) mapped to
        /// themselves, then switch translation on.
        fn enable(&mut self) {
            self.bus.write32(0x4000, 0x5000 | 2);
            self.map(1, 0x1000, 0);
            self.map(3, 0x3000, 0);
            // The stack (exception frames are pushed physically, RTE pops
            // through the MMU).
            self.map(0xE, 0xE000, 0);
            self.map(0xF, 0xF000, 0);
            self.cpu.mmu.tc = TC_2LEVEL;
            self.cpu.mmu.crp = NO_LIMIT | (2u64 << 32) | 0x4000;
            self.cpu.mmu.refresh();
        }
    }

    #[test]
    fn pmove_round_trips_every_register() {
        let mut t = T::new();
        t.cpu.a[0] = 0x2000;
        t.bus.write32(0x2000, 12 << 20);
        t.cpu.a[1] = 0x2100;
        t.code(&[0xF010, 0x4000, 0xF011, 0x4200]).step(); // PMOVE (A0),TC ; PMOVE TC,(A1)
        assert_eq!(t.cpu.mmu.tc, 12 << 20);
        assert!(!t.cpu.mmu.active, "E clear");
        t.step();
        assert_eq!(t.bus.read32(0x2100), 12 << 20);
        // CRP and SRP are 64 bits.
        t.bus.write32(0x2200, 0x8001_0002);
        t.bus.write32(0x2204, 0x0000_4000);
        t.cpu.a[2] = 0x2200;
        t.code(&[0xF012, 0x4C00, 0xF012, 0x4800]).step();
        assert_eq!(t.cpu.mmu.crp, 0x8001_0002_0000_4000);
        t.step();
        assert_eq!(t.cpu.mmu.srp, 0x8001_0002_0000_4000);
        t.cpu.a[3] = 0x2300;
        t.code(&[0xF013, 0x4E00]).step(); // PMOVE CRP,(A3)
        assert_eq!(t.bus.read32(0x2300), 0x8001_0002);
        assert_eq!(t.bus.read32(0x2304), 0x4000);
        // TT0 / TT1 (E clear, so translation stays off) and MMUSR.
        t.bus.write32(0x2400, 0x00FF_0107);
        t.cpu.a[4] = 0x2400;
        t.code(&[0xF014, 0x0800, 0xF014, 0x0C00]).step();
        t.step();
        assert_eq!((t.cpu.mmu.tt0, t.cpu.mmu.tt1), (0x00FF_0107, 0x00FF_0107));
        t.bus.write16(0x2500, 0x0204);
        t.cpu.a[5] = 0x2500;
        t.code(&[0xF015, 0x6000, 0xF015, 0x6200]).step();
        assert_eq!(t.cpu.mmu.mmusr, 0x0204);
        t.bus.write16(0x2500, 0);
        t.step();
        assert_eq!(t.bus.read16(0x2500), 0x0204);
        // Writing TC with E set turns translation on.
        t.bus.write32(0x2600, TC_2LEVEL);
        t.cpu.a[6] = 0x2600;
        t.code(&[0xF016, 0x4000]).step();
        assert!(t.cpu.mmu.active);
    }

    #[test]
    fn the_pmmu_is_privileged_and_absent_on_a_68020() {
        let mut t = T::new();
        t.bus.write32(8 * 4, 0x3000);
        t.cpu.set_usp(0xE000);
        t.cpu.set_sr(0);
        t.cpu.a[0] = 0x2000;
        t.code(&[0xF010, 0x4000]).step();
        assert_eq!(t.cpu.pc, 0x3000);
        let mut t = T::new();
        t.cpu = Cpu::with_variant(Variant::M68020);
        t.cpu.pc = 0x1000;
        t.cpu.a[7] = 0xF000;
        t.bus.write32(11 * 4, 0x3100);
        t.code(&[0xF010, 0x4000]).step();
        assert_eq!(t.cpu.pc, 0x3100, "F-line on a bare 68020");
    }

    #[test]
    fn a_two_level_walk_translates_and_sets_used_and_modified() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, 0);
        t.bus.write32(0x8004, 0xCAFE_F00D);
        t.cpu.a[0] = 0x5004;
        t.cpu.a[1] = 0x5008;
        t.code(&[0x2010, 0x2281]); // MOVE.L (A0),D0 ; MOVE.L D1,(A1)
        t.cpu.d[1] = 0x1357_9BDF;
        t.step();
        assert_eq!(t.cpu.d[0], 0xCAFE_F00D);
        assert_ne!(t.bus.read32(0x4000) & USED, 0, "root entry used");
        assert_ne!(t.bus.read32(0x5000 + 20) & USED, 0);
        assert_eq!(
            t.bus.read32(0x5000 + 20) & MODIFIED,
            0,
            "a read leaves M clear"
        );
        t.step();
        assert_eq!(t.bus.read32(0x8008), 0x1357_9BDF);
        assert_ne!(t.bus.read32(0x5000 + 20) & MODIFIED, 0);
    }

    #[test]
    fn accesses_straddling_two_pages_use_both_translations() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, 0);
        t.map(6, 0xA000, 0);
        t.bus.write16(0x8FFE, 0x1122);
        t.bus.write16(0xA000, 0x3344);
        t.cpu.a[0] = 0x5FFE;
        t.code(&[0x2010]).step();
        assert_eq!(t.cpu.d[0], 0x1122_3344);
    }

    #[test]
    fn the_atc_caches_until_flushed() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, 0);
        t.bus.write32(0x8000, 0x1111_1111);
        t.bus.write32(0x9000, 0x2222_2222);
        t.cpu.a[0] = 0x5000;
        // NOP (warms the code page), MOVE, MOVE, PFLUSHA, MOVE
        t.code(&[0x4E71, 0x2010, 0x2010, 0xF000, 0x2400, 0x2010]);
        t.step();
        let base = t.cpu.mmu.walks;
        t.step();
        assert_eq!((t.cpu.d[0], t.cpu.mmu.walks - base), (0x1111_1111, 1));
        // Remap behind the ATC's back: still the old page.
        t.map(5, 0x9000, 0);
        t.step();
        assert_eq!(
            (t.cpu.d[0], t.cpu.mmu.walks - base),
            (0x1111_1111, 1),
            "ATC hit"
        );
        t.step(); // PFLUSHA
        t.step();
        assert_eq!((t.cpu.d[0], t.cpu.mmu.walks - base), (0x2222_2222, 3)); // the data page and the code page walk again
    }

    #[test]
    fn pflush_by_function_code_and_address_and_pload() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, 0);
        t.map(6, 0xA000, 0);
        t.cpu.a[0] = 0x5000;
        t.cpu.a[1] = 0x6000;
        t.code(&[0x4E71, 0xF010, 0x2200 | 0x15, 0xF011, 0x2200 | 0x15]);
        t.step();
        let base = t.cpu.mmu.walks;
        // PLOADR #5,(A0) and (A1) walk and fill the ATC.
        t.step();
        assert_eq!(t.cpu.mmu.walks - base, 1);
        t.step();
        assert_eq!(t.cpu.mmu.walks - base, 2);
        // Supervisor data accesses (FC 5) now hit.
        t.code(&[0x2010, 0x2211]);
        t.step();
        t.step();
        assert_eq!(t.cpu.mmu.walks - base, 2);
        // Remap both pages in memory; PFLUSH FC=5, mask 7, with the address
        // of the first page drops only that entry.
        t.map(5, 0xC000, 0);
        t.map(6, 0xD000, 0);
        t.bus.write32(0xC000, 0x1111_1111);
        t.bus.write32(0xD000, 0x2222_2222);
        t.code(&[0xF010, 0x3800 | (7 << 5) | 0x15, 0x2010, 0x2211]);
        t.step();
        t.step();
        assert_eq!(
            t.cpu.d[0], 0x1111_1111,
            "the flushed page sees the new mapping"
        );
        t.step();
        assert_ne!(t.cpu.d[1], 0x2222_2222, "the other page is still cached");
        // PFLUSH by function code only: supervisor entries go.
        t.code(&[0xF000, 0x3000 | (7 << 5) | 0x15, 0x2211]);
        t.step();
        t.step();
        assert_eq!(t.cpu.d[1], 0x2222_2222);
    }

    #[test]
    fn early_termination_and_transparent_windows() {
        let mut t = T::new();
        t.enable();
        // Root entry 3 (the 4 MB block at 0x00C0_0000) is a page descriptor
        // mapping to physical 0x10_0000.
        t.bus.write32(0x4000 + 12, 0x40_0000 | 1);
        let w = t
            .cpu
            .mmu
            .walk(&mut t.bus, 0x00C0_1234, 5, false, true)
            .unwrap();
        assert_eq!((w.phys, w.shift, w.levels), (0x40_1234, 22, 1));
        t.bus.write32(0x40_1234, 0x5555_AAAA);
        t.cpu.a[0] = 0x00C0_1234;
        t.code(&[0x2010]).step();
        assert_eq!(t.cpu.d[0], 0x5555_AAAA);
        // TT0: top byte 0 maps to itself for every access and both RW.
        t.cpu.mmu.tt0 = 0x8000 | 0x0100 | 7;
        t.cpu.mmu.refresh();
        assert!(t.cpu.mmu.transparent(0x0000_1000, 5, false));
        assert!(
            !t.cpu.mmu.transparent(0x0100_0000, 5, false),
            "outside base/mask"
        );
        // With the tables wiped, code and data below 16 MB still work.
        t.bus.write32(0x4000, 0);
        t.cpu.mmu.flush_all();
        t.bus.write32(0x2000, 0x0BAD_F00D);
        t.cpu.a[0] = 0x2000;
        t.code(&[0x2010]).step();
        assert_eq!(t.cpu.d[0], 0x0BAD_F00D);
        // A write-only window (RW = 0, RWM = 0).
        t.cpu.mmu.tt0 = 0x8000 | 7;
        assert!(t.cpu.mmu.transparent(0x1000, 5, true));
        assert!(!t.cpu.mmu.transparent(0x1000, 5, false));
        // A user-only window (FC 1) does not cover supervisor data.
        t.cpu.mmu.tt0 = 0x8000 | 0x100 | (1 << 4);
        assert!(t.cpu.mmu.transparent(0x1000, 1, false));
        assert!(!t.cpu.mmu.transparent(0x1000, 5, false));
        // Address mask bits make a window span several top bytes.
        t.cpu.mmu.tt0 = 0x8000 | 0x100 | 7 | (0xF0 << 16) | (0x40 << 24);
        // (a 1 in the mask means "ignore this bit": only the low nibble is compared)
        assert!(t.cpu.mmu.transparent(0xA000_0000, 5, false));
        assert!(!t.cpu.mmu.transparent(0x4F00_0000, 5, false));
    }

    #[test]
    fn three_level_walk_with_an_initial_shift() {
        let mut t = T::new();
        // IS=4 (the top nibble is ignored), TIA=4, TIB=8, TIC=4, PS=12.
        t.cpu.mmu.tc = TC_E | (12 << 20) | (4 << 16) | (4 << 12) | (8 << 8) | (4 << 4);
        t.cpu.mmu.crp = NO_LIMIT | (2u64 << 32) | 0x4000;
        t.cpu.mmu.refresh();
        // Logical F-1-23-4-567: ignored nibble F, A=1, B=0x23, C=4, offset 0x567.
        let la = 0xF123_4567u32;
        t.bus.write32(0x4000 + 4, 0x5000 | 2); // A index 1
        t.bus.write32(0x5000 + 4 * 0x23, 0x6000 | 2); // B index 0x23
        t.bus.write32(0x6000 + 4 * 4, 0x9000 | 1); // C index 4 -> page
        let w = t.cpu.mmu.walk(&mut t.bus, la, 5, false, true).unwrap();
        assert_eq!((w.phys, w.levels, w.shift), (0x9567, 3, 12));
    }

    #[test]
    fn long_format_descriptors_limits_and_supervisor_pages() {
        let mut t = T::new();
        t.cpu.mmu.tc = TC_2LEVEL;
        // Long-format root with an upper limit of 0 (only index 0 is valid).
        t.cpu.mmu.crp = (3u64 << 32) | 0x4000;
        t.cpu.mmu.refresh();
        // Root entry 0: long table descriptor, next table has short entries.
        t.bus.write32(0x4000, 0x7FFF_0002);
        t.bus.write32(0x4004, 0x5000);
        t.bus.write32(0x5000 + 4 * 5, 0x8000 | 1);
        let w = t.cpu.mmu.walk(&mut t.bus, 0x5000, 5, false, true).unwrap();
        assert_eq!(w.phys, 0x8000);
        // Index 1 in the root exceeds the limit of 0.
        let la = 1u32 << 22;
        assert_eq!(
            t.cpu.mmu.walk(&mut t.bus, la, 5, false, true),
            Err(Fault::Limit)
        );
        // A lower limit (L/U set) rejects indexes below it.
        t.cpu.mmu.crp = 0x8001_0000_0000_0000 | (3u64 << 32) | 0x4000;
        assert_eq!(
            t.cpu.mmu.walk(&mut t.bus, 0x5000, 5, false, true),
            Err(Fault::Limit)
        );
        // A long page descriptor with the supervisor-only bit.
        t.cpu.mmu.crp = NO_LIMIT | (3u64 << 32) | 0x4000;
        t.bus.write32(0x4000 + 8, 0x7FFF_0003);
        t.bus.write32(0x4004 + 8, 0x6000);
        t.bus.write32(0x6000, 0x100 | 1);
        t.bus.write32(0x6004, 0xA000);
        assert_eq!(
            t.cpu.mmu.walk(&mut t.bus, la, 1, false, true),
            Err(Fault::Supervisor)
        );
        let w = t.cpu.mmu.walk(&mut t.bus, la, 5, false, true).unwrap();
        assert_eq!(w.phys, 0xA000);
    }

    #[test]
    fn ptest_reports_levels_and_fault_kinds() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, 0);
        t.map(6, 0x9000, WP);
        t.cpu.a[0] = 0x5123;
        // PTESTR #5,(A0),#7,A1: read, FC 5, level 7, address register A1.
        t.code(&[0xF010, 0x8000 | (7 << 10) | 0x200 | 0x100 | (1 << 5) | 0x15])
            .step();
        assert_eq!(t.cpu.mmu.mmusr & 7, 2, "two levels");
        assert_eq!(t.cpu.mmu.mmusr & 0x0400, 0);
        assert_eq!(t.cpu.a[1], 0x5000 + 20, "address of the page descriptor");
        // Invalid page.
        t.cpu.a[0] = 0x7000;
        t.code(&[0xF010, 0x8000 | (7 << 10) | 0x200 | 0x15]).step();
        assert_ne!(t.cpu.mmu.mmusr & 0x0400, 0, "I bit");
        // Write-protected page.
        t.cpu.a[0] = 0x6000;
        t.code(&[0xF010, 0x8000 | (7 << 10) | 0x15]).step();
        assert_ne!(t.cpu.mmu.mmusr & 0x0800, 0, "W bit");
        assert_eq!(t.cpu.mmu.mmusr & 0x1000, 0, "bit 12 is reserved");
        // PTEST leaves the used bit of unrelated entries alone.
        assert_eq!(t.bus.read32(0x5000 + 20) & USED, 0);
        // Transparent window: only the T bit.
        t.cpu.mmu.tt1 = 0x8000 | 0x0100 | 7 | (0xFF << 16);
        t.cpu.a[0] = 0x1234;
        t.code(&[0xF010, 0x8000 | (7 << 10) | 0x200 | 0x15]).step();
        assert_eq!(t.cpu.mmu.mmusr, 0x0040);
    }

    #[test]
    fn a_page_fault_makes_a_restartable_format_b_frame() {
        let mut t = T::new();
        t.enable();
        t.bus.write32(2 * 4, 0x3000); // bus error vector -> handler
        t.bus.write16(0x3000, 0x4E73); // handler: RTE
        t.bus.write32(0x8000, 0x7777_7777);
        // MOVE.L (A0)+,D0 from logical 0x5000 (level-2 index 5: invalid).
        t.cpu.a[0] = 0x5000;
        t.code(&[0x2018]).step();
        assert_eq!(t.cpu.pc, 0x3000, "bus error taken");
        assert_eq!(t.cpu.a[0], 0x5000, "post-increment rolled back");
        let sp = t.cpu.a[7];
        assert_eq!(sp, 0xF000 - 92, "format B frame");
        assert_eq!(t.bus.read16(sp + 6) >> 12, 0xB);
        assert_eq!(t.bus.read16(sp + 6) & 0xFFF, 2 * 4);
        assert_eq!(t.bus.read32(sp + 0x10), 0x5000, "fault address");
        let ssw = t.bus.read16(sp + 0x0A);
        assert_ne!(ssw & 0x100, 0, "data fault");
        assert_ne!(ssw & 0x40, 0, "read");
        assert_eq!(ssw & 7, 5, "supervisor data");
        assert_eq!(t.bus.read32(sp + 2), 0x1000, "restart at the instruction");
        // The "OS" maps the page; RTE re-executes the instruction.
        t.map(5, 0x8000, 0);
        t.step();
        assert_eq!((t.cpu.pc, t.cpu.a[7]), (0x1000, 0xF000));
        t.step();
        assert_eq!(t.cpu.d[0], 0x7777_7777);
        assert_eq!(t.cpu.a[0], 0x5004, "incremented exactly once");
        assert_eq!(t.cpu.pc, 0x1002);
    }

    #[test]
    fn a_fault_in_the_middle_of_movem_restarts_the_whole_instruction() {
        let mut t = T::new();
        t.enable();
        t.bus.write32(2 * 4, 0x3000);
        t.bus.write16(0x3000, 0x4E73);
        t.map(5, 0x8000, 0);
        // MOVEM.L D0-D3,-(A0): the destination runs off the end of page 5
        // downwards into the (invalid) page 4.
        t.cpu.a[0] = 0x5008;
        t.cpu.d = [1, 2, 3, 4, 0, 0, 0, 0];
        t.code(&[0x48E0, 0xF000]).step();
        assert_eq!(t.cpu.pc, 0x3000);
        assert_eq!(t.cpu.a[0], 0x5008, "address register restored");
        t.map(4, 0x7000, 0);
        t.step(); // RTE
        t.step(); // the whole MOVEM again
        assert_eq!(t.cpu.a[0], 0x5008 - 16);
        assert_eq!((t.bus.read32(0x7FF8), t.bus.read32(0x7FFC)), (1, 2));
        assert_eq!((t.bus.read32(0x8000), t.bus.read32(0x8004)), (3, 4));
    }

    #[test]
    fn a_write_protected_page_faults_a_write_and_still_reads() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, WP);
        t.bus.write32(2 * 4, 0x3000);
        t.cpu.a[0] = 0x5000;
        t.cpu.d[0] = 0xAA55;
        t.code(&[0x2080]).step(); // MOVE.L D0,(A0)
        assert_eq!(t.cpu.pc, 0x3000);
        assert_eq!(t.bus.read32(0x8000), 0, "nothing written");
        let sp = t.cpu.a[7];
        assert_eq!(t.bus.read16(sp + 0x0A) & 0x40, 0, "a write fault");
        // Reads still work.
        t.cpu.pc = 0x1002;
        t.cpu.a[7] = 0xF000;
        t.code(&[0x2210]).step(); // MOVE.L (A0),D1
        assert_eq!(t.cpu.pc, 0x1004);
    }

    #[test]
    fn user_mode_uses_the_crp_and_supervisor_the_srp() {
        let mut t = T::new();
        t.cpu.mmu.tc = TC_2LEVEL | TC_SRE;
        t.cpu.mmu.crp = NO_LIMIT | (2u64 << 32) | 0x4000;
        t.cpu.mmu.srp = NO_LIMIT | (2u64 << 32) | 0x4400;
        t.cpu.mmu.refresh();
        t.bus.write32(0x4000, 0x5000 | 2);
        t.bus.write32(0x5000 + 20, 0x8000 | 1);
        t.bus.write32(0x4400, 0x5400 | 2);
        t.bus.write32(0x5400 + 20, 0xC000 | 1);
        let user = t.cpu.mmu.translate(&mut t.bus, 0x5000, 1, false).unwrap();
        let sup = t.cpu.mmu.translate(&mut t.bus, 0x5000, 5, false).unwrap();
        assert_eq!((user, sup), (0x8000, 0xC000));
    }

    #[test]
    fn instruction_fetches_go_through_the_mmu() {
        let mut t = T::new();
        t.enable();
        // Code lives at physical 0x1000 but also runs at logical 0x7000.
        t.map(7, 0x1000, 0);
        t.cpu.pc = 0x7000;
        t.code(&[0x7005]); // MOVEQ #5,D0 at physical 0x1000
        t.step();
        assert_eq!((t.cpu.d[0], t.cpu.pc), (5, 0x7002));
    }

    #[test]
    fn pmovefd_keeps_the_atc_and_plain_pmove_flushes_it() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, 0);
        t.bus.write32(0x8000, 0x1111_1111);
        t.bus.write32(0x9000, 0x2222_2222);
        t.cpu.a[0] = 0x5000;
        // The new TC image (same as now) lives at 0x2000, in no mapped page
        // (read through the identity-mapped low page via its physical bus).
        t.map(2, 0x2000, 0);
        t.bus.write32(0x2000, TC_2LEVEL);
        t.cpu.a[1] = 0x2000;
        // MOVE (warm the data page), remap, PMOVEFD (A1),TC, MOVE, PMOVE (A1),TC, MOVE
        t.code(&[0x2010, 0xF011, 0x4100, 0x2010, 0xF011, 0x4000, 0x2010]);
        t.step();
        assert_eq!(t.cpu.d[0], 0x1111_1111);
        t.map(5, 0x9000, 0); // behind the ATC's back
        t.step(); // PMOVEFD: no flush
        t.step();
        assert_eq!(t.cpu.d[0], 0x1111_1111, "the ATC entry survived PMOVEFD");
        t.step(); // plain PMOVE flushes
        t.step();
        assert_eq!(t.cpu.d[0], 0x2222_2222);
    }

    #[test]
    fn pmove_to_a_transparent_register_keeps_the_atc() {
        let mut t = T::new();
        t.enable();
        t.map(5, 0x8000, 0);
        t.bus.write32(0x8000, 0x1111_1111);
        t.bus.write32(0x9000, 0x2222_2222);
        t.bus.write32(0x2000, 0); // TT0 off, as it was
        t.map(2, 0x2000, 0);
        t.cpu.a[0] = 0x5000;
        t.cpu.a[1] = 0x2000;
        // MOVE (warm the data page), remap, PMOVE (A1),TT0 (no FD), MOVE
        t.code(&[0x2010, 0xF011, 0x0800, 0x2010]);
        t.step();
        t.map(5, 0x9000, 0);
        t.step().step();
        assert_eq!(t.cpu.d[0], 0x1111_1111, "the ATC entry survived");
    }

    #[test]
    fn the_instruction_after_a_pmove_to_tc_was_fetched_already() {
        // Translation off; the code runs at 0x1000, which the new tables do
        // not map. The JMP after PMOVE (A0),TC still runs (it is in the
        // pipeline) and goes to 0x3000, which they do map to itself.
        let mut t = T::new();
        t.bus.write32(0x4000, 0x5000 | 2);
        t.map(3, 0x3000, 0);
        t.map(0xE, 0xE000, 0);
        t.map(0xF, 0xF000, 0);
        t.cpu.mmu.crp = NO_LIMIT | (2u64 << 32) | 0x4000;
        t.bus.write32(0x2000, TC_2LEVEL);
        t.cpu.a[0] = 0x2000;
        t.cpu.a[1] = 0x3000;
        t.bus.write16(0x3000, 0x7005); // MOVEQ #5,D0
        t.code(&[0xF010, 0x4000, 0x4ED1]); // PMOVE (A0),TC ; JMP (A1)
        t.step().step().step();
        assert_eq!((t.cpu.pc, t.cpu.d[0]), (0x3002, 5));
    }

    #[test]
    fn the_atc_is_fully_associative() {
        let mut t = T::new();
        t.enable();
        // Touch 20 pages (a 32-entry direct-mapped cache would have evicted
        // some by index collisions; the 22-entry associative one keeps them).
        for i in 0..20u32 {
            t.map(0x20 + i, 0x20_000 + i * 0x1000, 0);
            t.bus.write32(0x20_000 + i * 0x1000, 0x100 + i);
        }
        t.cpu.a[0] = 0x20_000;
        t.code(&[0x4E71]).step();
        let base = t.cpu.mmu.walks;
        for i in 0..20u32 {
            t.cpu.a[0] = 0x20_000 + i * 0x1000;
            let at = t.cpu.pc;
            t.bus.write16(at, 0x2010);
            t.step();
            assert_eq!(t.cpu.d[0], 0x100 + i);
        }
        let first = t.cpu.mmu.walks - base;
        // Read them all again: no new walks for the data pages.
        for i in 0..20u32 {
            t.cpu.a[0] = 0x20_000 + i * 0x1000;
            t.cpu.pc = 0x1002;
            t.step();
        }
        // The code page may be walked at most once more; the data pages not at all.
        assert!(
            t.cpu.mmu.walks - base - first <= 1,
            "{} walks",
            t.cpu.mmu.walks - base - first
        );
    }

    #[test]
    fn pbcc_pscc_pdbcc_and_ptrapcc_follow_the_mmusr() {
        let mut t = T::new();
        // PBS.W +6 with B set: taken (cond 0 = BS).
        t.cpu.mmu.mmusr = 0x8000;
        t.code(&[0xF080, 0x0006]).step();
        assert_eq!(t.cpu.pc, 0x1002 + 6);
        // PBC.W (cond 1): not taken with B set.
        t.cpu.pc = 0x1100;
        t.bus.write16(0x1100, 0xF081);
        t.bus.write16(0x1102, 0x0006);
        t.step();
        assert_eq!(t.cpu.pc, 0x1104);
        // PScc: PSB D1 sets $FF when B is set; PSL (L clear) sets 0.
        t.cpu.pc = 0x1200;
        t.bus.write16(0x1200, 0xF041);
        t.bus.write16(0x1202, 0x0000); // cond BS
        t.bus.write16(0x1204, 0xF041);
        t.bus.write16(0x1206, 0x0002); // cond LS
        t.cpu.d[1] = 0;
        t.step();
        assert_eq!(t.cpu.d[1] & 0xFF, 0xFF);
        t.step();
        assert_eq!(t.cpu.d[1] & 0xFF, 0);
        // PDBcc: condition false, counter decrements and loops back.
        t.cpu.pc = 0x1300;
        t.bus.write16(0x1300, 0xF048);
        t.bus.write16(0x1302, 0x0002); // cond LS (false)
        t.bus.write16(0x1304, 0xFFFC); // disp -4
        t.cpu.d[0] = 2;
        t.step();
        assert_eq!((t.cpu.d[0] & 0xFFFF, t.cpu.pc), (1, 0x1304 - 4));
        // PTRAPcc with no operand and a true condition: the TRAPcc exception (vector 7).
        t.cpu.pc = 0x1400;
        t.bus.write32(0x2000 + 7 * 4, 0x3000);
        t.cpu.vbr = 0x2000;
        t.bus.write16(0x1400, 0xF07C);
        t.bus.write16(0x1402, 0x0000); // cond BS (true)
        t.step();
        assert_eq!(t.cpu.pc, 0x3000);
    }

    #[test]
    fn exception_frames_and_vectors_go_through_the_mmu() {
        let mut t = T::new();
        t.enable();
        // Logical page 0x40 (0x40000) maps to physical 0x60000, where the
        // vector table and the handler live; the stack page 0xF is identity.
        t.map(0x40, 0x6_0000, 0);
        t.cpu.vbr = 0x4_0000;
        // Vector 4 (illegal instruction) -> handler at logical 0x3000.
        t.bus.write32(0x6_0000 + 4 * 4, 0x3000);
        t.bus.write16(0x3000, 0x4E71);
        t.code(&[0x4AFC]); // ILLEGAL
        t.step();
        assert_eq!(t.cpu.pc, 0x3000, "the vector was fetched through the MMU");
        // The frame landed at the stack's physical page (identity mapped).
        assert_eq!(t.bus.read16(t.cpu.a[7] + 6), 4 << 2);
    }
}
