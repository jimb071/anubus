//! KeyLargo's OpenPIC (MPIC) interrupt controller, one processor.
//!
//! Registers (offsets from the controller, little-endian words):
//! `0x1000` feature reporting (sources - 1 in bits 26-16, processors - 1
//! in 12-8, version in 7-0), `0x1020` global configuration (bit 31 resets),
//! `0x1080` vendor, `0x1090` processor init, `0x10E0` spurious vector;
//! per source at `0x10000 + 0x20 * n`: vector/priority (bit 31 mask, bit
//! 30 activity, bits 19-16 priority, bits 7-0 vector) and at `+0x10` the
//! destination; per processor at `0x20000`: `+0x80` current task
//! priority, `+0xA0` interrupt acknowledge, `+0xB0` end of interrupt.
//! The same three also answer at `0x80`, `0xA0` and `0xB0`, where OpenPIC
//! gives each processor its own registers without its number. The
//! vector/priority words of the four interprocessor interrupts
//! (`0x10A0`-`0x10D0`) and the four timers (`0x1120 + 0x40 * n`) are
//! stored and, like the sources', masked after a reset; neither is
//! delivered (one processor; the timers do not count).
//!
//! Bit 22 of a source's vector/priority word is its sense: set, the source
//! is level-sensitive and is pending while the device holds it high;
//! clear, it is edge-sensitive and a rising edge is latched until the
//! source is acknowledged, masked or not (OpenPIC's pending bit). Mac OS X
//! 10.2 makes KeyLargo's DBDMA sources edge-sensitive (`0x0B`, `0x0C`:
//! the ATA cells' channels, whose interrupt is a short pulse) and the
//! drives level-sensitive. Without the latch a pulse that ended while the
//! processor had interrupts off was lost, and the ATA driver waited for
//! ever for the end of a transfer (the Installer stuck at "Writing
//! files"). The level of an edge-sensitive source's line does not matter
//! otherwise: one rising edge is one interrupt, however long the line
//! stays high (see `asserted`).

pub const SOURCES: usize = 64;

const MASK: u32 = 0x8000_0000;
const ACTIVITY: u32 = 0x4000_0000;
/// The sense bit: level-sensitive when set, edge when clear.
const SENSE_LEVEL: u32 = 0x0040_0000;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Mpic {
    #[serde(with = "crate::state::array")]
    vpr: [u32; SOURCES],
    #[serde(with = "crate::state::array")]
    dest: [u32; SOURCES],
    /// Source levels as the devices drive them.
    level: u64,
    /// Rising edges of edge-sensitive sources, not acknowledged yet.
    pending: u64,
    /// Sources acknowledged and not yet ended, innermost last.
    in_service: Vec<usize>,
    pub task_priority: u32,
    pub spurious: u32,
    pub global: u32,
    /// Other registers, stored (timers, IPIs, ...).
    other: std::collections::BTreeMap<u32, u32>,
}

impl Mpic {
    pub fn new() -> Mpic {
        let mut m = Mpic {
            vpr: [MASK; SOURCES],
            dest: [1; SOURCES],
            level: 0,
            pending: 0,
            in_service: Vec::new(),
            task_priority: 0xF,
            spurious: 0xFF,
            global: 0,
            other: std::collections::BTreeMap::new(),
        };
        m.reset();
        m
    }

    fn reset(&mut self) {
        self.vpr = [MASK; SOURCES];
        self.dest = [1; SOURCES];
        self.in_service.clear();
        self.pending = 0;
        self.task_priority = 0xF;
        self.spurious = 0xFF;
        self.other.clear();
    }

    /// An interprocessor interrupt's or a timer's vector/priority word.
    fn is_vector_word(off: u32) -> bool {
        matches!(
            off,
            0x10A0 | 0x10B0 | 0x10C0 | 0x10D0 | 0x1120 | 0x1160 | 0x11A0 | 0x11E0
        )
    }

    /// The level a device drives on source `n` (diagnostics and tests).
    pub fn source_level(&self, n: u32) -> bool {
        self.level & 1u64 << (n as usize % SOURCES) != 0
    }

    /// Drive source `n`'s level.
    pub fn set_source(&mut self, n: u32, on: bool) {
        let bit = 1u64 << (n as usize % SOURCES);
        if on && self.level & bit == 0 && !self.level_sensitive(n as usize % SOURCES) {
            self.pending |= bit;
        }
        if on {
            self.level |= bit;
        } else {
            self.level &= !bit;
        }
    }

    /// A new event on source `n` while its line may already be high (a
    /// DBDMA interrupt that comes while the last one's pulse lasts): an
    /// edge for an edge-sensitive source; nothing for a level one, whose
    /// line says it.
    pub fn edge(&mut self, n: u32) {
        let n = n as usize % SOURCES;
        if !self.level_sensitive(n) {
            self.pending |= 1u64 << n;
        }
    }

    fn level_sensitive(&self, n: usize) -> bool {
        self.vpr[n] & SENSE_LEVEL != 0
    }

    /// Whether the software has made source `n` level-sensitive (bit 22
    /// of its vector/priority word); edge-sensitive otherwise.
    pub fn is_level_sensitive(&self, n: u32) -> bool {
        self.level_sensitive(n as usize % SOURCES)
    }

    /// Source `n` asks for service: its line is high (level-sensitive),
    /// or an edge is latched (edge-sensitive). An edge source whose line
    /// is still high after the end of interrupt is not delivered again.
    /// It once was, for Mac OS 9.2.2's CD driver (which makes source
    /// `0x0C` edge-sensitive): a test had found no volumes without the
    /// second delivery. That was the test reading the volume queue while
    /// the processor was in the nanokernel with translation off; the
    /// Mac OS had mounted them. With the rule, each CD transfer's
    /// interrupt was delivered about five times, for as long as the
    /// DBDMA pulse lasted, ahead of the drive's own.
    fn asserted(&self, n: usize) -> bool {
        let bit = 1u64 << n;
        if self.level_sensitive(n) {
            self.level & bit != 0
        } else {
            self.pending & bit != 0
        }
    }

    fn priority(&self, n: usize) -> u32 {
        (self.vpr[n] >> 16) & 0xF
    }

    /// The highest-priority unmasked pending source routed to processor 0.
    /// Ties go to the lowest source number. Only the asserted sources are
    /// looked at (this runs at every device update).
    fn best(&self) -> Option<usize> {
        let mut best: Option<(usize, u32)> = None;
        let mut bits = self.level | self.pending;
        while bits != 0 {
            let n = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if n >= SOURCES
                || !self.asserted(n)
                || self.vpr[n] & MASK != 0
                || self.dest[n] & 1 == 0
                || self.in_service.contains(&n)
            {
                continue;
            }
            let p = self.priority(n);
            if best.is_none_or(|(_, bp)| p > bp) {
                best = Some((n, p));
            }
        }
        best.map(|(n, _)| n)
    }

    fn threshold(&self) -> u32 {
        let serving = self.in_service.last().map_or(0, |&n| self.priority(n));
        self.task_priority.max(serving)
    }

    /// The processor's interrupt input.
    pub fn irq(&self) -> bool {
        self.best()
            .is_some_and(|n| self.priority(n) > self.threshold())
    }

    pub fn advance(&mut self, _cycles: u32) {}

    /// The controller's state for diagnostics: unmasked sources (number,
    /// vector/priority word, level), the task priority and the sources in
    /// service.
    pub fn describe(&self) -> String {
        let mut s = format!(
            "task priority {} in service {:?} level {:016X} pending edges {:016X} irq {}
",
            self.task_priority,
            self.in_service,
            self.level,
            self.pending,
            self.irq()
        );
        for n in 0..SOURCES {
            if self.vpr[n] & MASK == 0 || self.level & (1 << n) != 0 {
                s += &format!(
                    "  source {n:#04x} vpr {:08X} dest {:X} level {}
",
                    self.vpr[n],
                    self.dest[n],
                    self.level & (1 << n) != 0
                );
            }
        }
        s
    }

    pub fn read(&mut self, off: u32) -> u32 {
        match off {
            0x1000 => ((SOURCES as u32 - 1) << 16) | 0x02,
            0x1020 => self.global,
            0x1080 => 0x0000_0001,
            0x10E0 => self.spurious,
            0x10000..=0x17FFF => {
                let n = ((off - 0x10000) / 0x20) as usize;
                if n >= SOURCES {
                    return 0;
                }
                if off & 0x10 == 0 {
                    let act = if self.asserted(n) || self.in_service.contains(&n) {
                        ACTIVITY
                    } else {
                        0
                    };
                    (self.vpr[n] & !ACTIVITY) | act
                } else {
                    self.dest[n]
                }
            }
            0x80 | 0x20080 => self.task_priority,
            0xA0 | 0x200A0 => self.acknowledge(),
            _ => self
                .other
                .get(&off)
                .copied()
                .unwrap_or(if Self::is_vector_word(off) { MASK } else { 0 }),
        }
    }

    fn acknowledge(&mut self) -> u32 {
        match self.best() {
            Some(n) if self.priority(n) > self.threshold() => {
                self.pending &= !(1u64 << n);
                self.in_service.push(n);
                self.vpr[n] & 0xFF
            }
            _ => self.spurious & 0xFF,
        }
    }

    pub fn write(&mut self, off: u32, v: u32) {
        match off {
            0x1020 => {
                if v & 0x8000_0000 != 0 {
                    self.reset();
                }
                self.global = v & !0x8000_0000;
            }
            0x10E0 => self.spurious = v,
            0x10000..=0x17FFF => {
                let n = ((off - 0x10000) / 0x20) as usize;
                if n >= SOURCES {
                    return;
                }
                if off & 0x10 == 0 {
                    self.vpr[n] = v & !ACTIVITY;
                } else {
                    self.dest[n] = v;
                }
            }
            0x80 | 0x20080 => self.task_priority = v & 0xF,
            0xB0 | 0x200B0 => {
                self.in_service.pop();
            }
            _ => {
                self.other.insert(off, v);
            }
        }
    }
}

impl Default for Mpic {
    fn default() -> Self {
        Mpic::new()
    }
}
