//! The basic-block JIT (x86-64, feature `jit`): see docs/ppc-core.md, "The
//! JIT", for the design. In short:
//!
//! - A block is a run of up to [`MAX_BLOCK`] instructions in one page,
//!   compiled to native code (dynasmrt). It ends after a branch, at the
//!   page's end, or before an instruction that reads or writes the
//!   decrementer or writes the time base ([`step_only`]); those, and a
//!   block of none, are left to `Cpu::step`.
//! - All guest state stays in `Cpu`, in memory: compiled code reads and
//!   writes the fields there and keeps nothing in host registers from one
//!   instruction to the next. So the interpreter can take over at any
//!   instruction, and an instruction the JIT does not emit inline is run by
//!   the interpreter in the middle of the block (`Cpu::jit_interp_one`).
//!   When that instruction leaves the straight line (a branch taken, an
//!   exception), changes the MSR or the translation, or changes compiled
//!   code, the block stops right after it.
//! - Blocks are found by the instruction cache's index of their first word
//!   (physical page and word), and checked against the effective address,
//!   the MSR's translation bits and their page's generation, which moves
//!   when the cache page is reused or emptied (`page_base`, `flush`). A
//!   store over a compiled word (`ICache::stored`) is noted in
//!   `ICache::killed`, and before compiled code is entered again
//!   `Cpu::apply_kills` drops the blocks that hold that word, and only
//!   those: other blocks of the page stay valid and linked.
//! - Blocks chain: a block's direct successors (the next word, a `b` or
//!   `bc` target) are reached through a link that first returns to Rust,
//!   which finds or compiles the successor and puts its address in the
//!   link's entry of the link table (`Jit::links`); from then on the link
//!   jumps through that entry. Code is written once, when its block is
//!   compiled, and never patched. Every block starts by checking that the
//!   run's instruction budget covers it, that Rust found it at its address
//!   since the translation last changed (its stamp against the epoch), and
//!   that its own instruction cache page still has the generation it was
//!   compiled at (`ICache::gens`, read through `Ctx::gens`); otherwise it
//!   returns to Rust, which validates it (or compiles anew). So a link to
//!   a block that went stale costs a return, never a wrong instruction,
//!   and a store into compiled code makes only the blocks it overlaps
//!   return (their stamp is zeroed, which no epoch is).
//! - Timing is exact: a run reports how many instructions it completed, and
//!   the time base and decrementer move by that many at once. `mftb` in a
//!   block adds the instructions the run has completed so far to the time
//!   base it reads; nothing else in a block reads them, and the budget stops a run before
//!   the instruction at which the decrementer interrupt falls due, so the
//!   interrupt is taken before the same instruction as with `step`.
//!   External interrupts change only between calls to `Cpu::run`.

use crate::{msr, Bus, Cpu, JitCounts, COMPILED, PAGE_WORDS};
use dynasmrt::mmap::MutableBuffer;
use dynasmrt::ExecutableBuffer;

mod emit;
#[allow(unsafe_code)] // entering compiled code and its calls back; see native.rs
mod native;
#[cfg(test)]
mod tests;

/// The most instructions in a block.
pub(crate) const MAX_BLOCK: usize = 48;

/// Code that is rewritten while it runs would be compiled again after
/// every store, at far more than interpreting it costs (about 12
/// microseconds a block). So each block start keeps a count of its churn:
/// a block killed by a store within `SETTLED` instructions of being
/// compiled adds one to the count of where it started, and one that lived
/// longer clears it. A start with a count over `CHURN_FREE` has to be
/// wanted twice as often before it is compiled, for each kill beyond that
/// (up to `CHURN_MAX_SHIFT` doublings), and is interpreted meanwhile. Only
/// that start waits: the rest of its page is compiled and runs as before.
/// (An earlier version made the whole page cold for millions of
/// instructions; see docs/ppc-core.md, "Stores into code kill only the
/// blocks they overlap".)
const SETTLED: u64 = 1 << 24;
const CHURN_FREE: u8 = 2;
const CHURN_MAX_SHIFT: u8 = 12;

/// A page also keeps a count of its blocks that died young (within
/// `YOUNG` instructions of being compiled), halved for every `YOUNG`
/// instructions since: a page where compiled code keeps dying (a buffer new
/// code is written into again and again) is one where compiling pays only
/// for what runs often. A start on such a page has to be wanted twice as
/// often for every doubling of that count past `PAGE_FREE` (up to
/// `PAGE_MAX_SHIFT` doublings); blocks already compiled there are not
/// touched.
const YOUNG: u64 = 1 << 26;
const PAGE_FREE: u32 = 4;
const PAGE_MAX_SHIFT: u8 = 5;

/// How often a block start with warm-up `warm` (`Cpu::jit_warm`), churn
/// count `churn`, on a page with `heat` young deaths, has to be wanted
/// before it is compiled.
fn warm_needed(warm: u8, churn: u8, heat: u32) -> u16 {
    let page = ((heat / PAGE_FREE + 1).ilog2() as u8).min(PAGE_MAX_SHIFT);
    let shift = churn
        .saturating_sub(CHURN_FREE)
        .min(CHURN_MAX_SHIFT)
        .max(page);
    if shift == 0 {
        u16::from(warm)
    } else {
        u16::from(warm.max(1)) << shift
    }
}

/// The live blocks of a cache page, for the generation it had when they
/// were compiled (another generation: the page changed hands, and what the
/// JIT kept for it is dropped).
#[derive(Clone, Default)]
struct PageBlocks {
    gen: u32,
    blocks: Vec<u32>,
    /// Blocks that died young here, as of instruction count `at` (see
    /// `YOUNG`).
    heat: u32,
    at: u64,
}

impl PageBlocks {
    /// The young deaths as of `now`, halved for every `YOUNG` instructions
    /// since they were last counted.
    fn heat(&mut self, now: u64) -> u32 {
        let halvings = now.wrapping_sub(self.at) / YOUNG;
        if halvings > 0 {
            self.heat = self.heat.checked_shr(halvings as u32).unwrap_or(0);
            self.at = now;
        }
        self.heat
    }
}

/// The code cache is emptied when it would grow past this (raised from
/// 64 MB with `DEFAULT_CODE_PAGES`; chunks are taken as they are needed).
const CODE_LIMIT: usize = 256 << 20;

/// The code cache is also emptied when the link table would grow past this
/// many entries (a link reaches its entry with a 32-bit displacement; at 8
/// bytes each this is 128 MB of displacement, and far more links than
/// `CODE_LIMIT` of code holds).
const LINK_LIMIT: usize = 1 << 24;

/// Executable memory comes in chunks of this size. Adding a block changes
/// the protection of one chunk only (writable, then executable again: no
/// memory is both), nothing else writes to code, and code never moves, so
/// a block's address is fixed until the cache is emptied.
const CHUNK: usize = 256 << 10;

/// The MSR bits a block is compiled for (translation and privilege).
pub(crate) const MODE: u32 = msr::IR | msr::DR | msr::PR;

/// What compiled code is given and gives back. The layout is what the
/// emitted code reads (see `emit`).
#[repr(C)]
pub(crate) struct Ctx {
    pub(crate) cpu: *mut Cpu,
    pub(crate) bus: *mut u8,
    pub(crate) ram: *mut u8,
    pub(crate) ram_len: u64,
    /// The instruction cache's table of memory pages (non-zero: cached),
    /// and how many of its entries are RAM's.
    pub(crate) slot: *const u16,
    pub(crate) slot_pages: u64,
    /// The instruction cache's words (`ICache::words`): a store compiled
    /// inline checks that the words it touches are not cached.
    pub(crate) words: *const u64,
    /// Instructions this run may complete.
    pub(crate) budget: u64,
    /// Each block's stamp (compared with its address's epoch in
    /// `Cpu::code_epoch`).
    pub(crate) stamps: *const u32,
    /// Out: the link the run left through, if it did (its number in the
    /// link table plus one).
    pub(crate) link: u64,
    /// The link table (`Jit::links`).
    pub(crate) links: *const u64,
    /// Each instruction cache page's generation (`ICache::gens`).
    pub(crate) gens: *const u32,
    /// Out: why the run left compiled code, when not through an unlinked
    /// link (`emit`'s `WHY_*`).
    pub(crate) why: u64,
    /// The indirect branch table (`Jit::targets`).
    pub(crate) targets: *const [u64; 2],
    /// The bus's read-only memory (`Bus::rom`): its bytes, how many, and
    /// its physical address. No bytes: every load outside RAM is the bus's.
    pub(crate) rom: *const u8,
    pub(crate) rom_len: u64,
    pub(crate) rom_base: u32,
}

/// Entries of the indirect branch table: `bclr` and `bcctr` look their
/// target up here (by address and MSR mode) to jump to its block without
/// returning to Rust; Rust fills an entry whenever it enters a block.
pub(crate) const TARGETS: usize = 1 << 16;

/// The indirect branch table's key for a block at `pc` in `mode`.
fn target_key(pc: u32, mode: u32) -> u64 {
    u64::from(mode) << 32 | u64::from(pc)
}

/// Compiled code: fixed chunks of executable memory, filled in order.
#[derive(Default)]
pub(crate) struct CodeCache {
    chunks: Vec<ExecutableBuffer>,
    /// Changes of a chunk's protection (writable or executable) so far,
    /// kept when the cache is emptied (diagnostics).
    pub(crate) protects: u64,
}

impl CodeCache {
    /// Copy `code` (position-independent) in; its address, or `None` when
    /// the cache is full or memory cannot be had.
    fn add(&mut self, code: &[u8]) -> Option<usize> {
        if code.len() > CHUNK {
            return None;
        }
        if self
            .chunks
            .last()
            .is_none_or(|c| c.len() + code.len() > CHUNK)
        {
            if (self.chunks.len() + 1) * CHUNK > CODE_LIMIT {
                return None;
            }
            self.chunks
                .push(MutableBuffer::new(CHUNK).ok()?.make_exec().ok()?);
            self.protects += 1;
        }
        let i = self.chunks.len() - 1;
        let mut buf = std::mem::take(&mut self.chunks[i]).make_mut().ok()?;
        let at = buf.len();
        buf.set_len(at + code.len());
        buf[at..].copy_from_slice(code);
        self.chunks[i] = buf.make_exec().ok()?;
        self.protects += 2;
        Some(self.chunks[i].as_ptr() as usize + at)
    }
}

/// A compiled block.
struct Block {
    /// Its first instruction's effective address and the MSR mode bits it
    /// was compiled for.
    pc: u32,
    mode: u32,
    /// Its cache page and that page's generation when it was compiled.
    page: u32,
    gen: u32,
    /// The instruction cache entry of its first word, and the instruction
    /// count when it was compiled.
    idx: u32,
    at: u64,
    /// A store changed one of its words: never entered again.
    dead: bool,
    /// The links Rust pointed at it (their numbers in the link table):
    /// emptied again if it dies, so its callers come back to Rust once
    /// and are linked to what replaces it.
    from: Vec<u32>,
    /// Instructions (0: none could be compiled; `step` runs the first).
    len: u32,
    /// Where its code is.
    addr: usize,
}

/// The compiled code and the table of blocks.
pub(crate) struct Jit {
    pub(crate) code: CodeCache,
    /// The shared entry (a System V function of the context and a block's
    /// address) and exit.
    entry: usize,
    exit: usize,
    /// For each instruction cache entry, the block starting there + 1.
    table: Vec<u32>,
    blocks: Vec<Block>,
    /// Each block's stamp: its address's epoch (`Cpu::code_epoch`, see
    /// `epochs`) when Rust last found it there in its mode; 0 before.
    /// While the two are equal, the translation of its address is what it
    /// was then. Changed code does not
    /// move the epoch: each block checks its own page's generation.
    stamps: Vec<u32>,
    /// The link table: for each link in compiled code, its successor's
    /// address once Rust has entered that successor from it, else zero.
    /// Compiled code only reads it, through `Ctx::links`.
    links: Vec<u64>,
    /// The indirect branch table: `[key, block address]` (see `TARGETS`).
    targets: Vec<[u64; 2]>,
    /// Blocks Rust entered lately, by address: `[pc, mode, block]`. An
    /// entry is used only while its block's stamp is the epoch (found
    /// there since the translation last changed) and its page's generation
    /// is the block's, which saves the page lookup and the table.
    recent: Vec<[u32; 3]>,
    /// The processor's `CodeEpochs::era` the stamps belong to.
    era: u32,
    /// Blocks compiled, runs entered, instructions run in blocks,
    /// instructions left to `step`, links made (diagnostics).
    pub(crate) compiled: u64,
    pub(crate) entered: u64,
    pub(crate) in_blocks: u64,
    pub(crate) stepped: u64,
    pub(crate) linked: u64,
    /// Each cache page's live blocks.
    pages: Vec<PageBlocks>,
    /// For each instruction cache entry, the times a block was wanted there
    /// and the start interpreted instead (see `Cpu::jit_warm`), and its
    /// churn count (see `SETTLED`).
    warm: Vec<u16>,
    churn: Vec<u8>,
    /// Instructions interpreted while their start warmed up or because
    /// their code kept changing.
    pub(crate) cold: u64,
}

impl Jit {
    fn new() -> Option<Jit> {
        let mut j = Jit {
            code: CodeCache::default(),
            entry: 0,
            exit: 0,
            table: Vec::new(),
            blocks: Vec::new(),
            stamps: Vec::new(),
            links: Vec::new(),
            targets: vec![[u64::MAX, 0]; TARGETS],
            recent: vec![[u32::MAX; 3]; TARGETS],
            era: 0,
            compiled: 0,
            entered: 0,
            in_blocks: 0,
            stepped: 0,
            linked: 0,
            pages: Vec::new(),
            warm: Vec::new(),
            churn: Vec::new(),
            cold: 0,
        };
        j.trampoline().then_some(j)
    }

    /// Put the entry and exit in the (empty) code cache.
    fn trampoline(&mut self) -> bool {
        let (code, exit_at) = emit::trampoline();
        match self.code.add(&code) {
            Some(a) => {
                self.entry = a;
                self.exit = a + exit_at;
                true
            }
            None => false,
        }
    }

    /// Size the tables kept per instruction cache entry for a cache of
    /// `words` entries (it was declared again with another size), and
    /// forget every block.
    fn resize(&mut self, words: usize) -> bool {
        self.table = vec![0; words];
        self.warm = vec![0; words];
        self.churn = vec![0; words];
        self.pages = vec![PageBlocks::default(); words / PAGE_WORDS];
        self.reset()
    }

    /// Cache page `page` has generation `gen` now: if that is not the one
    /// its blocks were listed for, it changed hands, and its list, warm-up
    /// and churn counts belong to other code.
    fn sync_page(&mut self, page: usize, gen: u32) {
        let p = &mut self.pages[page];
        if p.gen != gen {
            p.gen = gen;
            p.blocks.clear();
            p.heat = 0;
            let words = page * PAGE_WORDS..(page + 1) * PAGE_WORDS;
            self.warm[words.clone()].fill(0);
            self.churn[words].fill(0);
        }
    }

    /// The blocks, for `Cpu::jit_blocks`.
    pub(crate) fn block_list(&self) -> Vec<(u32, u32, u32, usize, bool)> {
        self.blocks
            .iter()
            .map(|b| (b.pc, b.mode, b.len, b.addr, b.dead))
            .collect()
    }

    /// Forget every block (the code cache is full).
    fn reset(&mut self) -> bool {
        self.code = CodeCache {
            protects: self.code.protects,
            ..CodeCache::default()
        };
        self.table.fill(0);
        for p in &mut self.pages {
            p.blocks.clear();
        }
        self.blocks.clear();
        self.stamps.clear();
        self.links.clear();
        self.targets.fill([u64::MAX, 0]);
        self.recent.fill([u32::MAX; 3]);
        self.trampoline()
    }
}

/// Instructions `step` must run itself: they read or write the decrementer
/// or write the time base, which a run moves only when it ends. (`mftb` is
/// compiled: it works the time base out from the instructions the run has
/// completed, see `emit`.)
fn step_only(word: u32) -> bool {
    let spr = ((word >> 16) & 31) | ((word >> 6) & 0x3E0);
    match (word >> 26, (word >> 1) & 0x3FF) {
        // mfspr / mtspr of the decrementer and the time base.
        (31, 339) => matches!(spr, 22 | 268 | 269),
        (31, 467) => matches!(spr, 22 | 284 | 285),
        _ => false,
    }
}

/// The kind of an instruction the interpreter runs inside a block, for the
/// counters: an index into `JitCounts`' `interp` names. `op` is its
/// pre-decoded operation; those are all compiled inline, so one that gets
/// here is a load or store whose inline path could not do it (a translation
/// cache miss, a page crossing, memory that is not RAM, a store to a page
/// that holds code).
fn kind(op: u8, word: u32) -> usize {
    if op != crate::decode::GENERIC {
        return 0;
    }
    let xo = (word >> 1) & 0x3FF;
    match word >> 26 {
        59 | 63 => 1,
        48..=55 => 2,
        4 => 3,
        46 | 47 => 4,
        17 | 3 => 10,
        19 => match xo {
            50 => 10,
            150 => 9,
            _ => 8,
        },
        31 => match xo {
            535 | 567 | 599 | 631 | 663 | 695 | 727 | 759 | 983 => 2,
            6 | 38 | 7 | 39 | 71 | 103 | 135 | 167 | 199 | 231 | 359 | 487 | 342 | 374 | 822 => 3,
            533 | 597 | 661 | 725 => 4,
            55 | 119 | 183 | 215 | 247 | 311 | 343 | 375 | 407 | 439 | 87 | 279 | 151 | 23
            | 534 | 662 | 790 | 918 => 5,
            339 | 467 | 371 => 6,
            83 | 146 => 12,
            595 | 659 | 210 | 242 | 306 | 370 | 566 => 13,
            // (The low nine bits: with and without OE.)
            _ if matches!(xo & 0x1FF, 491 | 459 | 75 | 11 | 200 | 202 | 232 | 234) => 7,
            792 | 824 | 536 | 24 | 26 | 922 | 954 => 7,
            0 | 32 | 512 | 19 | 144 | 476 | 412 | 284 | 444 | 28 | 60 | 124 | 316 => 8,
            1014 => 14,
            20 | 150 => 15,
            86 | 54 | 278 | 246 | 758 | 982 | 598 | 854 => 9,
            4 => 10,
            _ => 11,
        },
        _ => 11,
    }
}

/// Instructions that end a block (after them): branches and what changes the
/// flow or the context; the interpreter's checks in `jit_interp_one` stop a
/// block for the rest of what can.
fn ends_block(word: u32) -> bool {
    match word >> 26 {
        16..=18 => true,
        // bclr, bcctr, rfi, isync (the condition register operations go on).
        19 => matches!((word >> 1) & 0x3FF, 16 | 528 | 50 | 150),
        _ => false,
    }
}

impl Cpu {
    /// The instruction cache index of `pc`'s word, through the page the
    /// processor executes from (filling it like a fetch would); `None`
    /// when `pc` is not in cached memory or does not translate (`step`
    /// then fetches it and takes the exception).
    fn code_index<B: Bus>(&mut self, bus: &mut B, pc: u32) -> Option<usize> {
        let tag = (pc & 0xFFFF_F000) | ((self.msr >> 4) & 3) << 2 | ((self.msr >> 14) & 1) << 1 | 1;
        if tag != self.fetch_tag {
            let known = self.code_tlb[(pc >> 12) as usize & (crate::CODE_TLB - 1)];
            if known[0] == tag {
                self.fetch_tag = tag;
                self.fetch_base = known[1] as usize;
            } else {
                self.fetch(bus, pc).ok()?;
                if self.fetch_tag != tag {
                    return None;
                }
            }
        }
        Some(self.fetch_base + ((pc >> 2) & 0x3FF) as usize)
    }

    /// Instructions until the one whose time base tick takes the decrementer
    /// past zero: `step` takes the interrupt in place of that instruction,
    /// so a run must end before it.
    fn until_decrementer(&self) -> u64 {
        let div = u64::from(self.tb_div.max(1));
        let ticks = u64::from(self.dec / self.dec_step());
        let units = div.saturating_sub(u64::from(self.tb_phase)) + ticks * div;
        units.div_ceil(u64::from(self.tb_step.max(1)))
    }

    /// Account for `n` instructions run by compiled code: the count, the
    /// time base and the decrementer, as `n` calls of `tick_time` would.
    fn account(&mut self, n: u64) {
        self.instructions += n;
        self.stall(n * u64::from(self.tb_step));
    }

    /// Execute one instruction for a block, as `step` does after its
    /// fetch (no time accounting: the run does that). True when the block
    /// must stop after it: it did not go on to the next word, changed the
    /// MSR or the translation, or changed compiled code.
    pub(crate) fn jit_interp_one<B: Bus>(&mut self, bus: &mut B, pc: u32, entry: u64) -> bool {
        let (msr, tag, gen) = (self.msr, self.fetch_tag, self.icache.code_gen);
        self.pc = pc;
        self.next_pc = pc.wrapping_add(4);
        let kind = kind((entry >> 32) as u8, entry as u32);
        self.jit_counts.0[JitCounts::INTERP + kind] += 1;
        if kind == 0 || kind == 5 {
            let why = self.slow_reason((entry >> 32) as u8, entry as u32);
            self.jit_counts.0[JitCounts::SLOW + why] += 1;
        }
        let raised = match self.execute_op(bus, (entry >> 32) as u8, entry as u32) {
            Ok(()) => {
                self.pc = self.next_pc;
                false
            }
            Err(e) => {
                self.raise(e, pc);
                true
            }
        };
        // (Any compiled code changed: the rest of this block may be among
        // it. The block's own page would do; this is the simple test.)
        let why = if raised {
            0
        } else if self.icache.code_gen != gen {
            1
        } else if self.msr != msr || self.fetch_tag != tag {
            2
        } else if self.pc != pc.wrapping_add(4) {
            3
        } else {
            return false;
        };
        self.jit_counts.0[JitCounts::STOP + why] += 1;
        true
    }

    /// Why the integer load or store `word` (pre-decoded as `op`, or an
    /// indexed form that is not), which compiled code handed to the
    /// interpreter, could not be done inline: an index into `JitCounts`'
    /// `slow` names. For the counters only; it looks the address up as
    /// the inline code does and changes nothing.
    fn slow_reason(&self, op: u8, word: u32) -> usize {
        use crate::decode as d;
        let (ra, rb) = (Cpu::ra(word), Cpu::rb(word));
        let xo = (word >> 1) & 0x3FF;
        let indexed = word >> 26 == 31;
        let update = match op {
            d::LWZU | d::LBZU | d::LHZU | d::LHAU | d::STWU | d::STBU | d::STHU => true,
            d::GENERIC => matches!(xo, 55 | 119 | 311 | 375 | 183 | 247 | 439),
            _ => false,
        };
        let base = if update || ra != 0 { self.gpr[ra] } else { 0 };
        let ea = base.wrapping_add(if indexed {
            self.gpr[rb]
        } else {
            word as i16 as i32 as u32
        });
        let (size, store) = match op {
            d::LWZ | d::LWZU | d::LWZX => (4, false),
            d::LBZ | d::LBZU | d::LBZX => (1, false),
            d::LHZ | d::LHZU | d::LHZX | d::LHA | d::LHAU => (2, false),
            d::STW | d::STWU | d::STWX => (4, true),
            d::STB | d::STBU => (1, true),
            d::STH | d::STHU => (2, true),
            _ => (
                match xo {
                    55 | 183 | 534 | 662 => 4,
                    119 | 215 | 247 => 1,
                    _ => 2,
                },
                matches!(xo, 183 | 215 | 247 | 407 | 439 | 662 | 918),
            ),
        };
        if (ea & 0xFFF) + size > 0x1000 {
            return 0;
        }
        let pa = if self.msr & msr::DR != 0 {
            let e = self.tlb[usize::from(store)][crate::tlb_slot(ea)];
            if e[0] != self.tlb_tag(ea) {
                return 1;
            }
            e[1] | (ea & 0xFFF)
        } else {
            ea
        };
        if u64::from(pa) + u64::from(size) > u64::from(self.icache.ram_top) {
            // Read-only memory, or a device (the frame buffer among them).
            let rom = self.icache.rom;
            return if pa.wrapping_sub(rom.0) < rom.1 { 5 } else { 2 };
        }
        if store {
            let place = self.icache.slot[(pa >> 12) as usize];
            if place != 0 {
                let base = (usize::from(place) - 1) * PAGE_WORDS;
                let words =
                    ((pa & 0xFFF) >> 2) as usize..=(((pa & 0xFFF) + size - 1) >> 2) as usize;
                if words.into_iter().any(|w| self.icache.words[base + w] != 0) {
                    return 3;
                }
            }
        }
        4
    }

    /// A store compiled code makes outside RAM: `size` bytes (1, 2, 4, or
    /// the 8 of `stfd` and the 16 of `stvx` as words in turn) at physical
    /// `pa`, the value's last bytes in `lo` and, for 16, its first eight
    /// in `hi`. Compiled code has done what `Cpu::store` does before the
    /// bus (the access is within one page, whose translation for a store
    /// is in the translation cache) and found that it does not end in the
    /// bus's `ram`; this is the rest, with the interpreter's decoding left
    /// out. False, with nothing done, when the store starts in memory the
    /// instruction cache was told of (across the end of RAM, or a bus
    /// whose `ram` is shorter than that memory): the interpreter then runs
    /// the instruction, as it did before, and looks after cached code.
    pub(crate) fn jit_device_store<B: Bus>(
        &mut self,
        bus: &mut B,
        pa: u32,
        size: u32,
        hi: u64,
        lo: u64,
    ) -> bool {
        if pa < self.icache.ram_top {
            return false;
        }
        match size {
            1 => bus.write8(pa, lo as u8),
            2 => bus.write16(pa, lo as u16),
            4 => bus.write32(pa, lo as u32),
            8 => {
                bus.write32(pa, (lo >> 32) as u32);
                bus.write32(pa.wrapping_add(4), lo as u32);
            }
            _ => {
                bus.write32(pa, (hi >> 32) as u32);
                bus.write32(pa.wrapping_add(4), hi as u32);
                bus.write32(pa.wrapping_add(8), (lo >> 32) as u32);
                bus.write32(pa.wrapping_add(12), lo as u32);
            }
        }
        self.jit_counts.0[JitCounts::DEVICE_STORES] += 1;
        true
    }

    /// A load compiled code makes that is not all in the bus's `ram` (nor,
    /// for up to four bytes, all in its `rom`, which is read inline):
    /// `size` bytes (1, 2, 4, or the 8 of `lfd` and the 16 of `lvx` as
    /// words in turn) at physical `pa`, as `Cpu::load` reads them after
    /// its translation (compiled code has found the access within one
    /// page whose translation for a load is in the translation cache). The
    /// value's last eight bytes, and for 16 its first eight. A load
    /// changes nothing the processor keeps, so none is declined.
    pub(crate) fn jit_device_load<B: Bus>(
        &mut self,
        bus: &mut B,
        pa: u32,
        size: u32,
    ) -> (u64, u64) {
        self.jit_counts.0[JitCounts::DEVICE_LOADS] += 1;
        let mut pair = |at: u32| {
            let hi = bus.read32(at);
            u64::from(hi) << 32 | u64::from(bus.read32(at.wrapping_add(4)))
        };
        match size {
            1 => (u64::from(bus.read8(pa)), 0),
            2 => (u64::from(bus.read16(pa)), 0),
            4 => (u64::from(bus.read32(pa)), 0),
            8 => (pair(pa), 0),
            _ => {
                let hi = pair(pa);
                (pair(pa.wrapping_add(8)), hi)
            }
        }
    }

    /// Run `n` instructions through the JIT (see the module's notes).
    pub(crate) fn run_jit<B: Bus>(&mut self, bus: &mut B, n: u64) {
        let mut jit = match self.jit.0.take() {
            Some(j) => j,
            None => match Jit::new() {
                Some(j) => Box::new(j),
                None => {
                    // No executable memory: interpret from now on.
                    self.use_jit = false;
                    return self.run(bus, n);
                }
            },
        };
        if self.icache.words.is_empty() {
            // No instruction cache (no memory declared): nothing to key
            // blocks by.
            self.jit.0 = Some(jit);
            for _ in 0..n {
                self.step(bus);
            }
            return;
        }
        if jit.table.len() != self.icache.words.len() && !jit.resize(self.icache.words.len()) {
            // No executable memory any more: interpret from now on.
            self.use_jit = false;
            return self.run(bus, n);
        }
        let (ram, ram_len) = match bus.ram() {
            Some(r) => (r.as_mut_ptr(), r.len() as u64),
            None => (std::ptr::null_mut(), 0),
        };
        let (rom_base, rom, rom_len) = match bus.rom() {
            Some((at, r)) => (at, r.as_ptr(), r.len() as u64),
            None => (0, std::ptr::null(), 0),
        };
        let mut ctx = Ctx {
            cpu: self,
            bus: (bus as *mut B).cast::<u8>(),
            ram,
            ram_len,
            slot: self.icache.slot.as_ptr(),
            slot_pages: u64::from(self.icache.ram_top >> 12),
            words: self.icache.words.as_ptr(),
            budget: 0,
            stamps: std::ptr::null(),
            link: 0,
            links: std::ptr::null(),
            gens: self.icache.gens.as_ptr(),
            why: 0,
            targets: std::ptr::null(),
            rom,
            rom_len,
            rom_base,
        };
        if jit.era != self.code_epoch.era {
            // The epochs started again: no stamp means anything.
            jit.era = self.code_epoch.era;
            jit.stamps.fill(0);
        }
        // A link the last run left through (its number), and the address
        // it leads to.
        let mut pending: Option<(usize, u32)> = None;
        let mut left = n;
        while left > 0 {
            if !self.icache.killed.is_empty() {
                // Compiled words were stored to (by the last run, a step,
                // or a device between runs): their blocks go before any
                // compiled code is entered.
                self.apply_kills(&mut jit);
            }
            if !self.use_jit {
                // No executable memory any more: interpret the rest.
                for _ in 0..left {
                    self.step(bus);
                }
                break;
            }
            // Single-step and branch trace: `step` raises the trace
            // exception after each instruction.
            if self.msr & (msr::SE | msr::BE) != 0 {
                self.step(bus);
                jit.stepped += 1;
                pending = None;
                left -= 1;
                continue;
            }
            // Interrupts as `step` takes them (it does so before any fetch).
            if (self.ext_irq | self.dec_pending) && self.msr & msr::EE != 0 {
                self.step(bus);
                self.jit_counts.0[JitCounts::STEP_INTERRUPT] += 1;
                pending = None;
                left -= 1;
                continue;
            }
            let pc = self.pc;
            let mode = self.msr & MODE;
            let epoch = self.code_epoch.cur[crate::epochs::CodeEpochs::index(pc)];
            let slot = (pc >> 2) as usize & (TARGETS - 1);
            let [rpc, rmode, rb] = jit.recent[slot];
            let recent = (rpc == pc
                && rmode == mode
                && jit.stamps.get(rb as usize) == Some(&epoch)
                && jit.blocks[rb as usize].gen
                    == self.icache.gens[jit.blocks[rb as usize].page as usize])
                .then_some(rb as usize);
            let b = if let Some(b) = recent {
                b
            } else {
                let Some(idx) = self.code_index(bus, pc) else {
                    self.step(bus);
                    self.jit_counts.0[JitCounts::STEP_NOT_CACHED] += 1;
                    jit.stepped += 1;
                    pending = None;
                    left -= 1;
                    continue;
                };
                let found = jit.table[idx]
                    .checked_sub(1)
                    .map(|b| b as usize)
                    .filter(|&b| {
                        let k = &jit.blocks[b];
                        k.pc == pc
                            && k.mode == mode
                            && !k.dead
                            && k.gen == self.icache.gens[k.page as usize]
                    });
                let b = match found {
                    Some(b) => b,
                    None => {
                        pending = None;
                        let page = idx / PAGE_WORDS;
                        jit.sync_page(page, self.icache.gens[page]);
                        let heat = jit.pages[page].heat(self.instructions);
                        let need = warm_needed(self.jit_warm, jit.churn[idx], heat);
                        let cold = need > u16::from(self.jit_warm);
                        if jit.warm[idx] < need {
                            // It has not run often enough yet (more often
                            // when its code keeps changing): interpret it.
                            jit.warm[idx] += 1;
                            let done = self.step_line(bus, left);
                            let why = if cold {
                                JitCounts::STEP_COLD
                            } else {
                                JitCounts::STEP_WARM
                            };
                            self.jit_counts.0[why] += done;
                            jit.cold += done;
                            left -= done;
                            continue;
                        }
                        jit.warm[idx] = 0;
                        match self.compile(&mut jit, bus, idx, pc, mode) {
                            Some(b) => b,
                            None => {
                                // The cache started over: nothing to link.
                                continue;
                            }
                        }
                    }
                };
                jit.recent[slot] = [pc, mode, b as u32];
                b
            };
            let len = u64::from(jit.blocks[b].len);
            let budget = left.min(self.until_decrementer().saturating_sub(1));
            if len == 0 {
                self.step(bus);
                self.jit_counts.0[JitCounts::STEP_UNCOMPILABLE] += 1;
                jit.stepped += 1;
                pending = None;
                left -= 1;
                continue;
            }
            if budget == 0 {
                // The decrementer is due now: `step` takes its interrupt
                // in place of the instruction. (A budget that ends inside
                // the block is the block's own affair: its counted copy
                // stops before the instruction the budget does not
                // cover.)
                self.step(bus);
                self.jit_counts.0[JitCounts::STEP_SHORT_BUDGET] += 1;
                jit.stepped += 1;
                pending = None;
                left -= 1;
                continue;
            }
            jit.stamps[b] = epoch;
            let addr = jit.blocks[b].addr;
            jit.targets[(pc >> 2) as usize & (TARGETS - 1)] = [target_key(pc, mode), addr as u64];
            if let Some((link, target)) = pending.take() {
                // (The table was emptied if the cache started over since.)
                if let (true, Some(l)) = (target == pc, jit.links.get_mut(link)) {
                    *l = addr as u64;
                    jit.linked += 1;
                    jit.blocks[b].from.push(link as u32);
                }
            }
            ctx.cpu = self;
            ctx.budget = budget;
            ctx.stamps = jit.stamps.as_ptr();
            ctx.link = 0;
            ctx.why = 0;
            ctx.links = jit.links.as_ptr();
            ctx.gens = self.icache.gens.as_ptr();
            ctx.targets = jit.targets.as_ptr();
            let done = native::enter(jit.entry, addr, &mut ctx);
            jit.entered += 1;
            jit.in_blocks += done;
            self.account(done);
            left -= done;
            let why = if ctx.link != 0 {
                pending = Some((ctx.link as usize - 1, self.pc));
                JitCounts::EXIT_UNLINKED
            } else {
                match ctx.why {
                    // Out of budget: the caller's slice, or the decrementer.
                    0 | 1 if budget == left + done => JitCounts::EXIT_SLICE,
                    0 | 1 => JitCounts::EXIT_DECREMENTER,
                    w => {
                        // A block killed by a store leaves by its stamp,
                        // like one whose translation changed: tell them
                        // apart for the counters (by the block Rust last
                        // entered at this address, when it remembers).
                        let [rpc, rmode, rb] = jit.recent[(self.pc >> 2) as usize & (TARGETS - 1)];
                        let killed = w as usize - 1 == JitCounts::EXIT_TRANSLATION
                            && rpc == self.pc
                            && rmode == self.msr & MODE
                            && jit.blocks.get(rb as usize).is_some_and(|k| k.dead);
                        if killed {
                            JitCounts::EXIT_CODE_CHANGED
                        } else {
                            w as usize - 1
                        }
                    }
                }
            };
            self.jit_counts.0[why] += 1;
        }
        self.jit.0 = Some(jit);
    }

    /// Drop the blocks that hold a compiled word stored to since the last
    /// time (`ICache::killed`), and only those: a dead block's stamp is
    /// zeroed, so whatever jumps to it (a link, the indirect branch table)
    /// comes back to Rust, which no longer finds it. Blocks elsewhere on
    /// the page keep their code, their stamps and their links.
    fn apply_kills(&mut self, jit: &mut Jit) {
        let mut killed = std::mem::take(&mut self.icache.killed);
        let now = self.instructions;
        for &w in &killed {
            let w = w as usize;
            let page = w / PAGE_WORDS;
            if page >= jit.pages.len() {
                continue;
            }
            jit.sync_page(page, self.icache.gens[page]);
            let mut list = std::mem::take(&mut jit.pages[page].blocks);
            let before = list.len();
            let mut young = 0;
            // The words the dead blocks held.
            let (mut lo, mut hi) = (usize::MAX, 0);
            list.retain(|&b| {
                let k = &mut jit.blocks[b as usize];
                let start = k.idx as usize;
                let end = start + (k.len as usize).max(1);
                if !(start..end).contains(&w) {
                    return true;
                }
                k.dead = true;
                for l in k.from.drain(..) {
                    if jit.links[l as usize] == k.addr as u64 {
                        jit.links[l as usize] = 0;
                    }
                }
                jit.stamps[b as usize] = 0;
                if jit.table[start] == b + 1 {
                    jit.table[start] = 0;
                }
                jit.churn[start] = if now.wrapping_sub(k.at) < SETTLED {
                    (jit.churn[start] + 1).min(CHURN_FREE + CHURN_MAX_SHIFT)
                } else {
                    0
                };
                jit.warm[start] = 0;
                young += u32::from(now.wrapping_sub(k.at) < YOUNG);
                lo = lo.min(start);
                hi = hi.max(end);
                false
            });
            if lo < hi {
                // Their words are plain words again, except where a live
                // block holds them too.
                for e in &mut self.icache.words[lo..hi] {
                    *e &= !COMPILED;
                }
                for &b in &list {
                    let k = &jit.blocks[b as usize];
                    let start = k.idx as usize;
                    let end = start + (k.len as usize).max(1);
                    if start < hi && end > lo {
                        for e in &mut self.icache.words[start..end] {
                            if *e != 0 {
                                *e |= COMPILED;
                            }
                        }
                    }
                }
                self.jit_counts.0[JitCounts::CODE_KILLED] += (before - list.len()) as u64;
                self.jit_counts.0[JitCounts::CODE_SPARED] += list.len() as u64;
            } else {
                self.jit_counts.0[JitCounts::CODE_NO_BLOCK] += 1;
            }
            let p = &mut jit.pages[page];
            p.blocks = list;
            if young > 0 {
                p.heat = p.heat(now).saturating_add(young);
            }
        }
        killed.clear();
        self.icache.killed = killed;
    }

    /// Interpret from `pc` along the straight line, as a block there would
    /// run (at most [`MAX_BLOCK`] and `left` instructions, until the flow
    /// leaves the next word); the instructions run.
    fn step_line<B: Bus>(&mut self, bus: &mut B, left: u64) -> u64 {
        let mut done = 0;
        while done < left.min(MAX_BLOCK as u64) {
            let pc = self.pc;
            self.step(bus);
            done += 1;
            if self.pc != pc.wrapping_add(4) || self.pc & 0xFFF == 0 {
                break;
            }
        }
        done
    }

    /// Compile the block at `pc` (cache index `idx`) for MSR mode `mode`,
    /// put it in the table, and return its number (`None` when the code
    /// cache had to start over and the block is not in it).
    fn compile<B: Bus>(
        &mut self,
        jit: &mut Jit,
        bus: &mut B,
        idx: usize,
        pc: u32,
        mode: u32,
    ) -> Option<usize> {
        let mut words: Vec<(u32, u64)> = Vec::new();
        for k in 0..MAX_BLOCK {
            let a = pc.wrapping_add(4 * k as u32);
            if k > 0 && a & 0xFFF == 0 {
                break;
            }
            let mut e = self.icache.words[idx + k];
            if e == 0 {
                // Not cached yet: a fetch puts it there (or stops the block
                // where the next word cannot be fetched).
                match self.fetch(bus, a) {
                    Ok(x) => e = x,
                    Err(_) => break,
                }
                if self.icache.words[idx + k] == 0 {
                    break;
                }
            }
            let word = e as u32;
            if step_only(word) {
                break;
            }
            words.push((a, e & !COMPILED));
            if ends_block(word) {
                break;
            }
        }
        let id = jit.blocks.len() as u32;
        let first_link = jit.links.len() as u32;
        let page = (idx / PAGE_WORDS) as u32;
        let gen = self.icache.gens[page as usize];
        let (bytes, links) = emit::block::<B>(
            &words,
            mode,
            id,
            jit.exit as i64,
            first_link,
            (page, gen),
            self.msr_writable(),
        );
        let room = jit.links.len() + links as usize <= LINK_LIMIT;
        let addr = match room.then(|| jit.code.add(&bytes)).flatten() {
            Some(a) => a,
            None => {
                // Full: start over (every block is compiled again as it is
                // reached).
                if !jit.reset() {
                    self.use_jit = false;
                }
                return None;
            }
        };
        // (A block of none still stands for its first word: `step` runs
        // it, until a store changes it.)
        for k in 0..words.len().max(1) {
            let e = &mut self.icache.words[idx + k];
            if *e != 0 {
                *e |= COMPILED;
            }
        }
        jit.blocks.push(Block {
            pc,
            mode,
            page,
            gen,
            idx: idx as u32,
            at: self.instructions,
            dead: false,
            from: Vec::new(),
            len: words.len() as u32,
            addr,
        });
        jit.pages[page as usize].blocks.push(id);
        // (Not found yet: no epoch is 0.)
        jit.stamps.push(0);
        jit.links.resize(jit.links.len() + links as usize, 0);
        jit.compiled += 1;
        jit.table[idx] = id + 1;
        Some(id as usize)
    }
}
