//! The 68040's paged MMU: a fixed three-level table walk (128 root entries,
//! 128 pointer entries, 64 page entries for 4 KB pages or 32 for 8 KB
//! pages), the user and supervisor root pointers (URP, SRP), the translation
//! control register (TC: enable and page size), four transparent-translation
//! registers (ITT0/1 for instruction fetches, DTT0/1 for data) and the
//! MMUSR that PTEST fills in.
//!
//! The tables use long-word descriptors. A table descriptor has UDT in bits
//! 1-0 (0 and 1 invalid, 2 and 3 resident), write protect in bit 2 and used
//! in bit 3; a page descriptor has PDT in bits 1-0 (0 invalid, 1 and 3
//! resident, 2 indirect), W bit 2, U bit 3, M bit 4, CM bits 6-5, S (supervisor
//! only) bit 7, U0 bit 8, U1 bit 9, G (global) bit 10, UR bit 11 and the
//! physical page in the upper bits. The tables, the register layouts and
//! the MMUSR format are written from the 68040 User's Manual as remembered
//! and are checked here only against this module's own unit tests, not a
//! real chip or ROM.
//!
//! The address translation caches are modelled as one 32-entry
//! fully associative array (the chip has separate 64-entry instruction and
//! data ATCs); a hit skips the walk, and PFLUSH / PFLUSHA, a write to TC or a
//! root pointer drops entries. Cache modes and the user attribute bits are
//! carried into PTEST's result but have no other effect.

use crate::bus::Bus;
use crate::mmu::{Fault, Mmu, Walk, HOT};

/// Entries in the modelled ATC.
pub const ATC40_ENTRIES: usize = 32;

const TC_E: u32 = 1 << 15;
const TC_P: u32 = 1 << 14;
const TT_E: u32 = 1 << 15;
/// Writable bits of a transparent-translation register.
const TT_MASK: u32 = 0xFFFF_E664;
const ROOT_MASK: u32 = 0xFFFF_FE00;

/// One ATC entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Atc40 {
    valid: bool,
    sup: bool,
    program: bool,
    global: bool,
    /// The page's logical address (offset bits clear).
    log: u32,
    /// The page's physical address minus its logical one (wrapping).
    delta: u32,
    wp: bool,
    modified: bool,
}

/// A completed 68040 walk: the generic walk result and the final page
/// descriptor (for PTEST).
#[derive(Clone, Copy, Debug)]
pub struct Walk40 {
    pub walk: Walk,
    pub desc: u32,
    pub global: bool,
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
    /// Page size as a shift (12 or 13).
    fn page_shift40(&self) -> u32 {
        if self.tc & TC_P != 0 {
            13
        } else {
            12
        }
    }

    pub(crate) fn refresh040(&mut self) {
        self.active = self.tc & TC_E != 0
            || [self.itt0, self.itt1, self.dtt0, self.dtt1]
                .iter()
                .any(|t| t & TT_E != 0);
    }

    pub fn flush_all040(&mut self) {
        self.atc40 = [Atc40::default(); ATC40_ENTRIES];
    }

    /// PFLUSH family: entries for the page of `addr` (when given) with a
    /// matching supervisor/user function code, optionally skipping global ones.
    pub fn flush040(&mut self, fc: u8, addr: Option<u32>, keep_global: bool) {
        let sh = self.page_shift40();
        for e in &mut self.atc40 {
            if !e.valid || (keep_global && e.global) {
                continue;
            }
            if let Some(a) = addr {
                if e.sup != (fc & 4 != 0) || (a ^ e.log) >> sh != 0 {
                    continue;
                }
            }
            e.valid = false;
        }
    }

    /// MOVEC to a 68040 MMU register; `None` when `code` is not one.
    pub fn write_reg040(&mut self, code: u16, v: u32) -> Option<()> {
        match code {
            0x003 => {
                self.tc = v & (TC_E | TC_P);
                self.flush_all040();
            }
            0x004 => self.itt0 = v & TT_MASK,
            0x005 => self.itt1 = v & TT_MASK,
            0x006 => self.dtt0 = v & TT_MASK,
            0x007 => self.dtt1 = v & TT_MASK,
            0x805 => self.mmusr40 = v,
            0x806 => {
                self.urp = v & ROOT_MASK;
                self.flush_all040();
            }
            0x807 => {
                self.srp = u64::from(v & ROOT_MASK);
                self.flush_all040();
            }
            _ => return None,
        }
        self.refresh040();
        Some(())
    }

    /// MOVEC from a 68040 MMU register.
    pub fn read_reg040(&self, code: u16) -> Option<u32> {
        Some(match code {
            0x003 => self.tc,
            0x004 => self.itt0,
            0x005 => self.itt1,
            0x006 => self.dtt0,
            0x007 => self.dtt1,
            0x805 => self.mmusr40,
            0x806 => self.urp,
            0x807 => self.srp as u32,
            _ => return None,
        })
    }

    /// The transparent window of a TTR covers this access. `Err` when it does
    /// and the window is write protected and the access writes.
    fn tt_hit(tt: u32, addr: u32, fc: u8, write: bool) -> Option<Result<(), Fault>> {
        if tt & TT_E == 0 {
            return None;
        }
        let (base, mask) = (tt >> 24, (tt >> 16) & 0xFF);
        if ((addr >> 24) ^ base) & !mask & 0xFF != 0 {
            return None;
        }
        let sup = fc & 4 != 0;
        match (tt >> 13) & 3 {
            0 if sup => return None,
            1 if !sup => return None,
            _ => {}
        }
        Some(if write && tt & 4 != 0 {
            Err(Fault::WriteProtect)
        } else {
            Ok(())
        })
    }

    /// Transparent translation for a program (ITT) or data (DTT) access.
    fn transparent040(&self, addr: u32, fc: u8, write: bool) -> Option<Result<(), Fault>> {
        let program = fc & 3 == 2;
        let (a, b) = if program {
            (self.itt0, self.itt1)
        } else {
            (self.dtt0, self.dtt1)
        };
        Self::tt_hit(a, addr, fc, write).or_else(|| Self::tt_hit(b, addr, fc, write))
    }

    /// Walk the tables for `addr`; `update` sets the used and modified bits.
    pub fn walk040<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        fc: u8,
        write: bool,
        update: bool,
    ) -> Result<Walk40, Fault> {
        self.walks += 1;
        let sup = fc & 4 != 0;
        let sh = self.page_shift40();
        let root = if sup { self.srp as u32 } else { self.urp } & ROOT_MASK;
        let mut wp = false;
        let mut levels = 0u8;
        // Root and pointer tables: 128 entries each.
        let mut table = root;
        let mut next_index = [(addr >> 25) & 0x7F, (addr >> 18) & 0x7F];
        let mut last = 0;
        for (n, idx) in next_index.iter_mut().enumerate() {
            let at = table.wrapping_add(*idx << 2);
            let d = read32(bus, at)?;
            levels += 1;
            last = at;
            if d & 3 < 2 {
                return Err(Fault::Invalid);
            }
            wp |= d & 4 != 0;
            if update && d & 8 == 0 {
                write32(bus, at, d | 8)?;
            }
            table = if n == 0 {
                d & ROOT_MASK
            } else if sh == 12 {
                d & 0xFFFF_FF00
            } else {
                d & 0xFFFF_FF80
            };
        }
        let pidx = if sh == 12 {
            (addr >> 12) & 0x3F
        } else {
            (addr >> 13) & 0x1F
        };
        let mut at = table.wrapping_add(pidx << 2);
        let mut d = read32(bus, at)?;
        levels += 1;
        last = if d & 3 == 2 { last } else { at };
        if d & 3 == 2 {
            // Indirect: the descriptor holds the address of the real one.
            at = d & 0xFFFF_FFFC;
            d = read32(bus, at)?;
            levels += 1;
            last = at;
        }
        if d & 3 == 0 || d & 3 == 2 {
            return Err(Fault::Invalid);
        }
        if d & 0x80 != 0 && !sup {
            return Err(Fault::Supervisor);
        }
        wp |= d & 4 != 0;
        if write && wp {
            return Err(Fault::WriteProtect);
        }
        let mut desc = d;
        if update {
            let mut nd = d | 8;
            if write {
                nd |= 0x10;
            }
            if nd != d {
                write32(bus, at, nd)?;
                desc = nd;
            }
        }
        let mask = (1u32 << sh) - 1;
        let phys = (d & !mask).wrapping_add(addr & mask);
        Ok(Walk40 {
            walk: Walk {
                phys,
                shift: sh as u8,
                levels,
                last_desc: last,
                wp,
                modified: desc & 0x10 != 0,
                transparent: false,
            },
            desc,
            global: d & 0x400 != 0,
        })
    }

    /// Translate through the TTRs and the ATC, walking on a miss.
    pub(crate) fn translate040<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        fc: u8,
        write: bool,
    ) -> Result<u32, Fault> {
        if let Some(r) = self.transparent040(addr, fc, write) {
            return r.map(|()| addr);
        }
        if self.tc & TC_E == 0 {
            return Ok(addr);
        }
        let (sup, program) = (fc & 4 != 0, fc & 3 == 2);
        let sh = self.page_shift40();
        // The cache is kept most recently used first: an instruction touches
        // a handful of pages over and over, so the hit is among the first few
        // entries instead of half-way down a linear scan (which was most of
        // the cost of running a 68040 with its MMU on).
        if let Some(i) = self.atc40.iter().position(|e| {
            e.valid && e.sup == sup && e.program == program && (addr ^ e.log) >> sh == 0
        }) {
            let e = self.atc40[i];
            if write && e.wp {
                return Err(Fault::WriteProtect);
            }
            if !write || e.modified {
                // (the first few entries are the hot set and stay where they are)
                if i >= HOT {
                    self.atc40[..=i].rotate_right(1);
                }
                return Ok(addr.wrapping_add(e.delta));
            }
        }
        let w = self.walk040(bus, addr, fc, write, true)?;
        let mask = (1u32 << sh) - 1;
        let entry = Atc40 {
            valid: true,
            sup,
            program,
            global: w.global,
            log: addr & !mask,
            delta: w.walk.phys.wrapping_sub(addr),
            wp: w.walk.wp,
            modified: w.walk.modified,
        };
        let slot = self
            .atc40
            .iter()
            .position(|e| e.valid && e.sup == sup && e.program == program && e.log == entry.log)
            .unwrap_or_else(|| {
                let n = self.atc40_next;
                self.atc40_next = (n + 1) % ATC40_ENTRIES;
                n
            });
        self.atc40[slot] = entry;
        Ok(w.walk.phys)
    }

    /// PTEST: the MMUSR for an address (also left in `mmusr40`). The used and
    /// modified bits are not touched.
    pub(crate) fn test040<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        fc: u8,
        write: bool,
    ) -> (u16, Walk) {
        let none = Walk {
            phys: 0,
            shift: 0,
            levels: 0,
            last_desc: 0,
            wp: false,
            modified: false,
            transparent: false,
        };
        if self.transparent040(addr, fc, write).is_some() {
            self.mmusr40 = 0x2; // T
            return (0x2, none);
        }
        let mut found = none;
        let sr = match self.walk040(bus, addr, fc, false, false) {
            Ok(w) => {
                found = w.walk;
                let d = w.desc;
                // Physical page, G, U1, U0 (bits 10-8), S, CM, M and R.
                let mut sr = (w.walk.phys & 0xFFFF_F000) | (d & 0x0700) | (d & 0x00F0) | 1;
                if w.walk.wp {
                    sr |= 0x4;
                }
                sr
            }
            Err(Fault::Bus) => 0x800,
            // Invalid, supervisor-only and protection faults leave R clear;
            // a protection fault keeps W visible.
            Err(Fault::WriteProtect) => 0x4,
            Err(_) => 0,
        };
        self.mmusr40 = sr;
        (sr as u16, found)
    }
}
