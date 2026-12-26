//! Address translation: real mode, BAT block translation and the 32-bit
//! hashed page table with segment registers.

use crate::{msr, Bus, Cpu, Exc};

/// What an access does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Fetch,
}

/// Why a translation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// No matching PTE.
    NoPte,
    /// Protection violation.
    Protection,
    /// Direct-store segment or no-execute.
    Special,
}

const DSISR_NOPTE: u32 = 0x4000_0000;
const DSISR_PROT: u32 = 0x0800_0000;
const DSISR_DIRECT: u32 = 0x0400_0000;
const DSISR_STORE: u32 = 0x0200_0000;

/// Whether a page's (or a 601 BAT's) protection bits `pp` allow an access
/// of `kind` with key `key`.
fn pp_allows(key: bool, pp: u32, kind: Access) -> bool {
    match (key, pp) {
        (false, 3) => kind != Access::Write,
        (false, _) => true,
        (true, 0) => false,
        (true, 2) => true,
        (true, _) => kind != Access::Write,
    }
}

impl Cpu {
    fn translating(&self, kind: Access) -> bool {
        match kind {
            Access::Fetch => self.msr & msr::IR != 0,
            _ => self.msr & msr::DR != 0,
        }
    }

    /// Block address translation: `Some(Ok(pa))` on a hit, `Some(Err)` when
    /// the matching BAT denies the access, `None` when no BAT matches.
    fn bat_lookup(&self, ea: u32, kind: Access) -> Option<Result<u32, Fault>> {
        if self.model == crate::CpuModel::Ppc601 {
            return self.bat_lookup_601(ea, kind);
        }
        let bats = if kind == Access::Fetch {
            &self.ibat
        } else {
            &self.dbat
        };
        let user = self.msr & msr::PR != 0;
        for [u, l] in bats {
            let valid = if user { u & 1 != 0 } else { u & 2 != 0 };
            if !valid {
                continue;
            }
            let bl = (u >> 2) & 0x7FF;
            let mask = !(bl << 17);
            if (ea & mask & 0xFFFE_0000) != (u & mask & 0xFFFE_0000) {
                continue;
            }
            let pp = l & 3;
            let allowed = match kind {
                Access::Write => pp == 2,
                _ => pp != 0,
            };
            if !allowed {
                return Some(Err(Fault::Protection));
            }
            let pa = (l & mask & 0xFFFE_0000) | (ea & !(mask & 0xFFFE_0000));
            return Some(Ok(pa));
        }
        None
    }

    /// True when data accesses to `ea` go through one of the 601's
    /// memory-forced I/O segments now: to the bus, past the cache.
    pub fn memory_forced(&self, ea: u32) -> bool {
        let sr = self.sr[(ea >> 28) as usize];
        self.model == crate::CpuModel::Ppc601
            && self.msr & msr::DR != 0
            && sr & 0x8000_0000 != 0
            && (sr >> 20) & 0x1FF == 0x7F
    }

    /// The 601's block translation: four BATs for fetches and data alike.
    /// Upper word: BEPI (bits 0-14), WIM (25-27), Ks (28), Ku (29), PP
    /// (30-31); lower word: BRPN (0-14), V (25), the block size mask
    /// (26-31: 128 KB to 8 MB). The key (Ks in supervisor mode, Ku in user
    /// mode) and PP give the access as for a page.
    ///
    /// A segment with T set comes first: the BATs are not looked at. With
    /// the bus unit ID `0x7F` it is the 601's memory-forced I/O segment,
    /// where the address goes to the bus untranslated (the segment's low
    /// four bits replacing the top four); any other T segment is a
    /// direct-store segment, which nothing here models (a DSI or ISI).
    fn bat_lookup_601(&self, ea: u32, kind: Access) -> Option<Result<u32, Fault>> {
        let sr = self.sr[(ea >> 28) as usize];
        if sr & 0x8000_0000 != 0 {
            if (sr >> 20) & 0x1FF == 0x7F {
                return Some(Ok((ea & 0x0FFF_FFFF) | sr << 28));
            }
            return Some(Err(Fault::Special));
        }
        let user = self.msr & msr::PR != 0;
        for [u, l] in &self.ibat {
            if l & 0x40 == 0 {
                continue;
            }
            let mask = !((l & 0x3F) << 17) & 0xFFFE_0000;
            if ea & mask != u & mask {
                continue;
            }
            let key = if user { u & 4 != 0 } else { u & 8 != 0 };
            if !pp_allows(key, u & 3, kind) {
                return Some(Err(Fault::Protection));
            }
            return Some(Ok((l & mask) | (ea & !mask)));
        }
        None
    }

    /// Hashed page table lookup for `ea`, setting the entry's referenced
    /// and changed bits as the processor does.
    fn page_lookup<B: Bus>(&mut self, bus: &mut B, ea: u32, kind: Access) -> Result<u32, Fault> {
        let (pa, a, w1) = self.pte_search(ea, kind, &mut |x| bus.read32(x))?;
        let mut new1 = w1 | 0x100;
        if kind == Access::Write {
            new1 |= 0x80;
        }
        if new1 != w1 {
            bus.write32(a + 4, new1);
        }
        Ok(pa)
    }

    /// The page table entry that translates `ea`, read with `read32` and
    /// changing nothing: the physical address, the entry's address and its
    /// second word.
    fn pte_search(
        &self,
        ea: u32,
        kind: Access,
        read32: &mut impl FnMut(u32) -> u32,
    ) -> Result<(u32, u32, u32), Fault> {
        let sr = self.sr[(ea >> 28) as usize];
        if sr & 0x8000_0000 != 0 {
            return Err(Fault::Special);
        }
        if kind == Access::Fetch && sr & 0x1000_0000 != 0 {
            return Err(Fault::Special);
        }
        let vsid = sr & 0x00FF_FFFF;
        let page = (ea >> 12) & 0xFFFF;
        let api = (ea >> 22) & 0x3F;
        let primary = (vsid & 0x7_FFFF) ^ page;
        let htabmask = self.sdr1 & 0x1FF;
        let size_mask = (htabmask << 16) | 0xFFFF;
        for secondary in [false, true] {
            let hash = if secondary {
                !primary & 0x7_FFFF
            } else {
                primary
            };
            let pteg = (self.sdr1 & 0xFFFF_0000 & !size_mask) | ((hash << 6) & size_mask);
            for e in 0..8 {
                let a = pteg.wrapping_add(e * 8);
                let w0 = read32(a);
                if w0 & 0x8000_0000 == 0 {
                    continue;
                }
                let want = 0x8000_0000 | vsid << 7 | u32::from(secondary) << 6 | api;
                if w0 != want {
                    continue;
                }
                let w1 = read32(a + 4);
                let user = self.msr & msr::PR != 0;
                let key = if user {
                    sr & 0x2000_0000 != 0
                } else {
                    sr & 0x4000_0000 != 0
                };
                if !pp_allows(key, w1 & 3, kind) {
                    return Err(Fault::Protection);
                }
                return Ok(((w1 & 0xFFFF_F000) | (ea & 0xFFF), a, w1));
            }
        }
        Err(Fault::NoPte)
    }

    /// Translate `ea` for an access of `kind` the way the processor would
    /// now, but without changing anything: no translation cache entry, no
    /// referenced or changed bit in the page table, no statistics. `read32`
    /// reads physical memory (the page table) and must have no side effects
    /// itself. For a debugger's view of logical memory.
    pub fn translate_peek(
        &self,
        ea: u32,
        kind: Access,
        mut read32: impl FnMut(u32) -> u32,
    ) -> Option<u32> {
        if !self.translating(kind) {
            return Some(ea);
        }
        match self.bat_lookup(ea, kind) {
            Some(r) => r.ok(),
            None => self.pte_search(ea, kind, &mut read32).ok().map(|t| t.0),
        }
    }

    /// [`Cpu::translate_peek`] as if translation were on for `kind`,
    /// whatever the MSR says now: the mapping a program running with it on
    /// sees, read while the processor may be in an exception handler with
    /// translation off.
    pub fn translate_peek_mapped(
        &self,
        ea: u32,
        kind: Access,
        mut read32: impl FnMut(u32) -> u32,
    ) -> Option<u32> {
        match self.bat_lookup(ea, kind) {
            Some(r) => r.ok(),
            None => self.pte_search(ea, kind, &mut read32).ok().map(|t| t.0),
        }
    }

    /// Where in `ram` (physical memory from address 0) the byte at logical
    /// `ea` is for an access of `kind`, by [`Cpu::translate_peek`]: `None`
    /// when the address does not translate or is not RAM. For a device
    /// model that a guest driver hands a pointer to.
    pub fn ram_index(&self, ram: &[u8], ea: u32, kind: Access) -> Option<usize> {
        let be = |pa: u32| {
            let i = pa as usize;
            ram.get(i..i + 4)
                .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        };
        let pa = self.translate_peek(ea, kind, be)? as usize;
        (pa < ram.len()).then_some(pa)
    }

    /// Translate `ea` for an access of `kind`.
    pub fn translate<B: Bus>(&mut self, bus: &mut B, ea: u32, kind: Access) -> Option<u32> {
        self.translate_fault(bus, ea, kind).ok()
    }

    /// The translation cache's tag for effective address `ea` in the
    /// current mode: the page, the MSR's IR, DR and PR, and bit 0 (0 is an
    /// empty entry).
    #[inline]
    pub(crate) fn tlb_tag(&self, ea: u32) -> u32 {
        let mode = ((self.msr >> 4) & 3) << 2 | ((self.msr >> 14) & 1) << 1 | 1;
        (ea & 0xFFFF_F000) | mode
    }

    #[inline]
    pub(crate) fn translate_fault<B: Bus>(
        &mut self,
        bus: &mut B,
        ea: u32,
        kind: Access,
    ) -> Result<u32, Fault> {
        if !self.translating(kind) {
            return Ok(ea);
        }
        // The translation cache: tagged with the page and the mode bits
        // that decide the translation (IR/DR select it, PR the protection).
        let tag = self.tlb_tag(ea);
        let slot = crate::tlb_slot(ea);
        let entry = self.tlb[kind as usize][slot];
        if entry[0] == tag {
            return Ok(entry[1] | (ea & 0xFFF));
        }
        self.tlb_misses += 1;
        let c = crate::JitCounts::TLB_MISS;
        self.jit_counts.0[c + usize::from(entry[0] != 0)] += 1;
        let pa = match self.bat_lookup(ea, kind) {
            Some(r) => {
                self.jit_counts.0[c + 2] += 1;
                r
            }
            None => {
                self.jit_counts.0[c + 3] += 1;
                self.page_lookup(bus, ea, kind)
            }
        }?;
        self.tlb[kind as usize][slot] = [tag, pa & 0xFFFF_F000];
        let fills = &mut self.tlb_fills[(ea >> 28) as usize];
        match fills {
            Some(list) if list.len() < crate::TLB_FILLS => {
                list.push((kind as u16) << 12 | slot as u16);
            }
            _ => *fills = None,
        }
        Ok(pa)
    }

    /// Fetch the instruction at `pc` as an instruction cache entry (the
    /// word, and its pre-decoded operation above it), from the cache when
    /// it has it. In the page being executed that is one compare and one
    /// load; a jump to a page executed lately adds one table lookup.
    #[inline]
    pub(crate) fn fetch<B: Bus>(&mut self, bus: &mut B, pc: u32) -> Result<u64, Exc> {
        // The page with the mode bits that decide its translation.
        let tag = (pc & 0xFFFF_F000) | ((self.msr >> 4) & 3) << 2 | ((self.msr >> 14) & 1) << 1 | 1;
        if tag != self.fetch_tag {
            let known = self.code_tlb[(pc >> 12) as usize & (crate::CODE_TLB - 1)];
            if known[0] != tag {
                return self.fetch_slow(bus, pc, tag);
            }
            self.fetch_tag = tag;
            self.fetch_base = known[1] as usize;
        }
        let at = self.fetch_base + ((pc >> 2) & 0x3FF) as usize;
        if let Some(&insn) = self.icache.words.get(at) {
            if insn != 0 {
                self.icache.hits += 1;
                return Ok(insn);
            }
        }
        self.fetch_slow(bus, pc, tag)
    }

    /// A fetch the remembered pages could not answer: a page not executed
    /// lately (or in another translation mode), or a word that is not cached
    /// (yet, or any more).
    #[inline(never)]
    fn fetch_slow<B: Bus>(&mut self, bus: &mut B, pc: u32, tag: u32) -> Result<u64, Exc> {
        let pa = match self.translate_fault(bus, pc, Access::Fetch) {
            Ok(pa) => pa,
            Err(f) => {
                return Err(Exc::Isi {
                    srr1: match f {
                        Fault::NoPte => 0x4000_0000,
                        Fault::Protection => 0x0800_0000,
                        Fault::Special => 0x1000_0000,
                    },
                })
            }
        };
        let Some((base, reused)) = self.icache.page_base(pa) else {
            // Not declared memory (or none declared): nothing is cached.
            self.fetch_tag = 0;
            self.icache.misses += 1;
            return Ok(crate::decode::entry(bus.fetch32(pa)));
        };
        if reused {
            // A cache page changed hands: no remembered place can be trusted.
            self.jit_counts.0[crate::JitCounts::MAP_EVICTED] += 1;
            self.forget_code_pages();
        }
        self.fetch_tag = tag;
        self.fetch_base = base;
        let k = (pc >> 12) as usize & (crate::CODE_TLB - 1);
        self.code_tlb[k] = [tag, base as u32];
        let fills = &mut self.code_fills[(pc >> 28) as usize];
        match fills {
            Some(list) if list.len() < crate::CODE_FILLS => list.push(k as u16),
            _ => *fills = None,
        }
        let at = base + ((pc >> 2) & 0x3FF) as usize;
        let cached = self.icache.words[at];
        if cached != 0 {
            self.icache.hits += 1;
            return Ok(cached);
        }
        let entry = crate::decode::entry(bus.fetch32(pa));
        self.icache.misses += 1;
        self.icache.words[at] = entry;
        Ok(entry)
    }

    pub(crate) fn data_fault(ea: u32, kind: Access, f: Fault) -> Exc {
        let mut dsisr = match f {
            Fault::NoPte => DSISR_NOPTE,
            Fault::Protection => DSISR_PROT,
            Fault::Special => DSISR_DIRECT,
        };
        if kind == Access::Write {
            dsisr |= DSISR_STORE;
        }
        Exc::Dsi { dar: ea, dsisr }
    }

    /// Load `n` (1, 2, 4) bytes, big-endian, through the MMU.
    #[inline]
    pub(crate) fn load<B: Bus>(&mut self, bus: &mut B, ea: u32, n: u32) -> Result<u32, Exc> {
        if (ea & 0xFFF) + n <= 0x1000 {
            let pa = self
                .translate_fault(bus, ea, Access::Read)
                .map_err(|f| Self::data_fault(ea, Access::Read, f))?;
            return Ok(match n {
                1 => u32::from(bus.read8(pa)),
                2 => u32::from(bus.read16(pa)),
                _ => bus.read32(pa),
            });
        }
        // Crossing a page: byte by byte, each translated on its own.
        let mut v = 0u32;
        for i in 0..n {
            let a = ea.wrapping_add(i);
            let pa = self
                .translate_fault(bus, a, Access::Read)
                .map_err(|f| Self::data_fault(if i == 0 { ea } else { a }, Access::Read, f))?;
            v = v << 8 | u32::from(bus.read8(pa));
        }
        Ok(v)
    }

    /// Store the low `n` bytes of `v`, big-endian, through the MMU.
    #[inline]
    pub(crate) fn store<B: Bus>(
        &mut self,
        bus: &mut B,
        ea: u32,
        n: u32,
        v: u32,
    ) -> Result<(), Exc> {
        if (ea & 0xFFF) + n <= 0x1000 {
            let pa = self
                .translate_fault(bus, ea, Access::Write)
                .map_err(|f| Self::data_fault(ea, Access::Write, f))?;
            self.icache.stored(pa, n);
            match n {
                1 => bus.write8(pa, v as u8),
                2 => bus.write16(pa, v as u16),
                _ => bus.write32(pa, v),
            }
            return Ok(());
        }
        for i in 0..n {
            let a = ea.wrapping_add(i);
            let pa = self
                .translate_fault(bus, a, Access::Write)
                .map_err(|f| Self::data_fault(if i == 0 { ea } else { a }, Access::Write, f))?;
            self.icache.stored(pa, 1);
            bus.write8(pa, (v >> (8 * (n - 1 - i))) as u8);
        }
        Ok(())
    }
}
