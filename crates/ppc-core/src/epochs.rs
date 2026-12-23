//! The epochs the JIT's blocks are checked against: what the processor
//! knows about where pages of code are, kept in a form that survives the
//! Mac OS's address-space switches.
//!
//! A block is stamped with an epoch when Rust finds it at its effective
//! address (the translation of that address, and the instruction cache
//! page it leads to), and runs only while its stamp is still the current
//! epoch of its address. There is one epoch for each segment (the top four
//! bits of the address) and, within it, each of the 64 classes of pages a
//! `tlbie` invalidates together (bits 12-17 of the address: the set of the
//! processor's TLB the page falls in). An epoch is a number never used
//! before, so a stamp can only ever equal the epoch it was given.
//!
//! What changes a translation, and what it does here:
//!
//! - A segment register or an instruction BAT written with a new value:
//!   the segment's (or the BAT's segment's) *context* changes. A context
//!   is the segment register and the instruction BATs that cover the
//!   segment. The segment's 64 epochs are put away under the context they
//!   belong to, and the epochs that were put away for the new context come
//!   back, if there are any (new ones otherwise). So when the Mac OS
//!   switches to another address space and back, thousands of times a
//!   second, the blocks stamped before the switch are current again
//!   without Rust looking each of them up: the translation is exactly what
//!   it was, as a processor's TLB entries, tagged with the segment's VSID,
//!   are good again.
//! - `tlbie`: a page table entry changed. The class's epoch is replaced in
//!   every segment, and forgotten in everything put away.
//! - Anything else (SDR1, `tlbia`, an instruction cache page given to other
//!   memory, registers written from outside): every epoch is replaced and
//!   nothing put away is kept.

use crate::bat_segments;

/// Classes of pages (see the module's notes) in a segment.
pub(crate) const CLASSES: usize = 64;

/// Contexts whose epochs are kept, for each segment.
const KEPT: usize = 8;

/// What the translation of a segment's instruction addresses depends on,
/// apart from the page table: its segment register, and the instruction
/// BATs that map addresses in it (the others zero).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Context {
    sr: u32,
    ibat: [[u32; 2]; 4],
}

impl Context {
    fn of(segment: usize, sr: &[u32; 16], ibat: &[[u32; 2]; 4]) -> Context {
        let mut c = Context {
            sr: sr[segment],
            ibat: [[0; 2]; 4],
        };
        for (k, bat) in ibat.iter().enumerate() {
            if bat_segments(bat[0]) >> segment & 1 != 0 {
                c.ibat[k] = *bat;
            }
        }
        c
    }
}

/// A segment's epochs put away under their context.
#[derive(Clone, Debug)]
struct Kept {
    context: Context,
    /// When it was last current (0: an empty place).
    used: u32,
    /// An epoch of 0 was invalidated since (a `tlbie` of its class).
    epochs: [u32; CLASSES],
}

#[derive(Clone, Debug)]
pub(crate) struct CodeEpochs {
    /// The current epoch of each segment's classes (`segment * CLASSES +
    /// class`); never 0, which is a block's stamp before it is found.
    pub(crate) cur: [u32; 16 * CLASSES],
    /// The last epoch handed out.
    next: u32,
    /// Moves when the epochs start again from 1 (after four thousand
    /// million): stamps from before mean nothing then.
    pub(crate) era: u32,
    /// The context each segment's current epochs belong to.
    context: [Context; 16],
    /// `KEPT` places a segment.
    kept: Vec<Kept>,
    tick: u32,
}

impl Default for CodeEpochs {
    fn default() -> Self {
        let mut e = CodeEpochs {
            cur: [0; 16 * CLASSES],
            next: 0,
            era: 0,
            context: [Context::default(); 16],
            kept: vec![
                Kept {
                    context: Context::default(),
                    used: 0,
                    epochs: [0; CLASSES],
                };
                16 * KEPT
            ],
            tick: 0,
        };
        e.renew_all(&[0; 16], &[[0; 2]; 4]);
        e
    }
}

impl CodeEpochs {
    /// Where the epoch of effective address `ea` is in `cur`.
    // (Compiled blocks look their epoch up with it; without the JIT only
    // the tests do.)
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) fn index(ea: u32) -> usize {
        (ea >> 28) as usize * CLASSES + (ea >> 12) as usize % CLASSES
    }

    /// An epoch never used before.
    fn fresh(&mut self) -> u32 {
        if self.next == u32::MAX {
            // Start again: nothing from before may be taken for current.
            self.next = 0;
            self.era = self.era.wrapping_add(1);
            for k in &mut self.kept {
                k.used = 0;
            }
            for i in 0..self.cur.len() {
                self.next += 1;
                self.cur[i] = self.next;
            }
        }
        self.next += 1;
        self.next
    }

    /// Replace every epoch and keep nothing: all that was known about
    /// where code is has gone. The registers are the processor's now.
    pub(crate) fn renew_all(&mut self, sr: &[u32; 16], ibat: &[[u32; 2]; 4]) {
        for i in 0..self.cur.len() {
            self.cur[i] = self.fresh();
        }
        for k in &mut self.kept {
            k.used = 0;
        }
        for (n, c) in self.context.iter_mut().enumerate() {
            *c = Context::of(n, sr, ibat);
        }
    }

    /// The segment registers or instruction BATs of the segments in `mask`
    /// were written: for each whose context is another now, put its epochs
    /// away and bring back those of the new context (see the module's
    /// notes).
    pub(crate) fn context_changed(&mut self, mask: u16, sr: &[u32; 16], ibat: &[[u32; 2]; 4]) {
        for n in 0..16 {
            if mask >> n & 1 == 0 {
                continue;
            }
            let new = Context::of(n, sr, ibat);
            let old = self.context[n];
            if new == old {
                continue;
            }
            self.context[n] = new;
            self.tick = self.tick.wrapping_add(1).max(1);
            let row = n * CLASSES..(n + 1) * CLASSES;
            let places = n * KEPT..(n + 1) * KEPT;
            // Put the current epochs away: over what was kept for the same
            // context, else in the place used longest ago.
            let at = places
                .clone()
                .find(|&k| self.kept[k].used != 0 && self.kept[k].context == old)
                .or_else(|| places.clone().min_by_key(|&k| self.kept[k].used))
                .expect("places");
            self.kept[at].context = old;
            self.kept[at].used = self.tick;
            self.kept[at].epochs.copy_from_slice(&self.cur[row.clone()]);
            // Bring back the new context's, with new ones for what was
            // invalidated meanwhile; or all new.
            let back = places
                .clone()
                .find(|&k| self.kept[k].used != 0 && self.kept[k].context == new);
            let era = self.era;
            for class in 0..CLASSES {
                // (Nothing kept counts once the epochs have started again.)
                let had = back
                    .filter(|_| self.era == era)
                    .map_or(0, |k| self.kept[k].epochs[class]);
                self.cur[row.start + class] = if had != 0 { had } else { self.fresh() };
            }
        }
    }

    /// A `tlbie` of a page in `class`: translations of that class's pages
    /// may have changed, in every segment and every context.
    pub(crate) fn page_invalidated(&mut self, class: usize) {
        let class = class % CLASSES;
        for n in 0..16 {
            self.cur[n * CLASSES + class] = self.fresh();
        }
        for k in &mut self.kept {
            k.epochs[class] = 0;
        }
    }
}
