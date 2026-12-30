//! How fast the emulation runs: the rate it paces the processor at
//! (`Pace`) and the frame timing it keeps (`Timing`).

use super::*;

/// The G3's and G4's instruction rate, moved with the host time it leaves.
/// A frame is a sixtieth of a guest second whatever the rate (the time base
/// follows it, see `set_mips`), so a higher rate is a faster processor, not
/// a faster clock. The rate starts at the machine's `DESKTOP_MIPS`, goes up
/// a step while the frames leave room for one more, and comes down when
/// frames run over, at most [`PACE_DROP`] at a time (a burst of compiling
/// makes a few long frames whatever the rate; only an overrun that lasts
/// takes the rate far down); it never exceeds the processor's clock.
/// A step up is taken when the frames would fit at the next rate. Their
/// cost there is the cost seen at two rates carried on (the frames scaled
/// in proportion until a second rate has been seen; a step is tried once,
/// while the frames take under the target, to see one): a guest whose host
/// cost grows slower than its rate (3D drawn on the host GPU, which works
/// by the guest's frames, not its instructions) climbs to where the frames
/// fill the target. `MAC_MIPS=n` holds it at `n` instead.
pub(crate) struct Pace {
    pub(crate) fixed: Option<u32>,
    /// Emulation time and frames since the rate last changed.
    pub(crate) busy: Duration,
    pub(crate) frames: u32,
    /// The last frames in a row that took longer than [`PACE_OVER`].
    pub(crate) over: u32,
    pub(crate) over_busy: Duration,
    /// The share of a frame the last window took (with its rate), and the
    /// last window at another rate before it: the cost of a step, measured.
    pub(crate) seen: Option<(u32, f64)>,
    pub(crate) before: Option<(u32, f64)>,
}

/// The rate moves in steps of the time base's rate (the divider stays whole).
pub(crate) const PACE_STEP: u32 = 50;
/// Frames averaged before the rate goes up.
pub(crate) const PACE_WINDOW: u32 = 30;
/// The share of a frame emulation may take: it goes up while the next step
/// would stay under this (the rest presents the picture and handles input).
pub(crate) const PACE_TARGET: f64 = 0.80;
/// It comes down when the average is over this...
pub(crate) const PACE_HIGH: f64 = 0.90;
/// ...or after a few frames in a row over this.
pub(crate) const PACE_OVER: f64 = 0.95;
pub(crate) const PACE_OVER_FRAMES: u32 = 3;
/// The most the rate comes down for one such run of frames.
pub(crate) const PACE_DROP: u32 = 2 * PACE_STEP;

impl Pace {
    pub(crate) fn new(fixed: Option<u32>) -> Pace {
        Pace {
            fixed,
            busy: Duration::ZERO,
            frames: 0,
            over: 0,
            over_busy: Duration::ZERO,
            seen: None,
            before: None,
        }
    }

    pub(crate) fn restart(&mut self) {
        self.busy = Duration::ZERO;
        self.frames = 0;
        self.over = 0;
        self.over_busy = Duration::ZERO;
    }

    /// One frame emulated in `took`.
    pub(crate) fn frame(&mut self, mac: &mut Mac, took: Duration) {
        let Some((mips, max)) = mac.mips() else {
            return;
        };
        if let Some(n) = self.fixed {
            if n != mips {
                mac.set_mips(n);
            }
            return;
        }
        let low = match mac {
            Mac::G3(_) => g3::DESKTOP_MIPS,
            _ => g4::DESKTOP_MIPS,
        };
        if let Some(n) = self.next(mips, low, max, took) {
            mac.set_mips(n);
        }
    }

    /// The rate after a frame at `mips` (between `low` and `max`) that took
    /// `took`, when it changes.
    pub(crate) fn next(&mut self, mips: u32, low: u32, max: u32, took: Duration) -> Option<u32> {
        let frame = FRAME_TIME.as_secs_f64();
        let share = |d: Duration, n: u32| d.as_secs_f64() / f64::from(n.max(1)) / frame;
        // Overrun: down towards the rate that would have fitted, but no
        // more than `PACE_DROP` for these frames.
        if took.as_secs_f64() > PACE_OVER * frame {
            self.over += 1;
            self.over_busy += took;
        } else {
            self.over = 0;
            self.over_busy = Duration::ZERO;
        }
        let step = |m: u32| m / PACE_STEP * PACE_STEP;
        if self.over >= PACE_OVER_FRAMES {
            let fit = f64::from(mips) * PACE_TARGET / share(self.over_busy, self.over);
            self.restart();
            let top = mips.saturating_sub(PACE_STEP).max(low);
            let bottom = mips.saturating_sub(PACE_DROP).max(low).min(top);
            return (mips > low).then(|| step((fit as u32).clamp(bottom, top)));
        }
        self.busy += took;
        self.frames += 1;
        if self.frames < PACE_WINDOW {
            return None;
        }
        let avg = share(self.busy, self.frames);
        self.restart();
        if let Some(seen) = self.seen.filter(|s| s.0 != mips) {
            self.before = Some(seen);
        }
        self.seen = Some((mips, avg));
        let up = mips + PACE_STEP;
        // The cost of a MIPS: in proportion to the frames now, or as
        // measured between two rates (kept between a quarter and twice
        // the proportional cost, so that a change of scene between the two
        // windows does not throw it far out).
        let even = avg / f64::from(mips);
        let fits = match self.before {
            Some((m, a)) => {
                let slope =
                    ((avg - a) / (f64::from(mips) - f64::from(m))).clamp(even / 4.0, even * 2.0);
                // (A step that would land on the target to within its
                // rounding is not taken.)
                avg + slope * f64::from(PACE_STEP) < PACE_TARGET - 1e-6
            }
            // Nothing measured yet: in proportion, or one step to see.
            None => even * f64::from(up) < PACE_TARGET || avg < PACE_TARGET,
        };
        if avg > PACE_HIGH && mips > low {
            Some(step((mips - PACE_STEP).max(low)))
        } else if up <= max && fits {
            Some(step(up))
        } else {
            None
        }
    }
}

/// Where each second of wall-clock time went (`MAC_TIMING`).
pub(crate) struct Timing {
    pub(crate) start: Instant,
    pub(crate) last: Instant,
    pub(crate) loops: u32,
    pub(crate) frames: u32,
    pub(crate) emu: Duration,
    pub(crate) emu_max: Duration,
    pub(crate) draws: u32,
    pub(crate) draw: Duration,
    pub(crate) draw_max: Duration,
    pub(crate) gap_max: Duration,
    pub(crate) jit: Option<([u64; 7], (u64, u64))>,
    pub(crate) jit_before: Option<([u64; 7], (u64, u64))>,
    /// The JIT's counters by group and name, now and a second ago.
    pub(crate) counts: Vec<(&'static str, &'static str, u64)>,
    pub(crate) counts_before: Vec<(&'static str, &'static str, u64)>,
    pub(crate) mips: u32,
    /// `MAC_TIMING_LOG`: the file the lines go to instead of standard error.
    pub(crate) log: Option<std::fs::File>,
}

impl Timing {
    /// The log `target` asks for (`config::timing_target`): a file is
    /// appended to (one the environment named is relative to the directory
    /// the app started in, one from the profile to the repository, as the
    /// profile's other paths); standard error when it cannot be opened.
    pub(crate) fn start(target: &config::TimingTarget) -> Option<Timing> {
        let file = match target {
            config::TimingTarget::Off => return None,
            config::TimingTarget::Stderr => None,
            config::TimingTarget::File(p, true) => Some(p.clone()),
            config::TimingTarget::File(p, false) => Some(config::resolve(&p.to_string_lossy())),
        };
        let mut timing = Timing::new();
        if let Some(path) = file {
            match Timing::open(&path) {
                Ok(f) => {
                    eprintln!("timing: logging to {}", path.display());
                    timing.log = Some(f);
                }
                Err(e) => eprintln!(
                    "timing: cannot write {} ({e}); logging to standard error",
                    path.display()
                ),
            }
        }
        Some(timing)
    }

    /// Open the log to append, and mark where this run starts in it.
    pub(crate) fn open(path: &Path) -> std::io::Result<std::fs::File> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        writeln!(f, "timing: run started, unix time {unix}")?;
        Ok(f)
    }

    /// Write one second's lines: to the log (each second in one write, so
    /// the file is whole up to the last second if the app dies), or to
    /// standard error. A log that stops accepting writes is dropped.
    pub(crate) fn write(&mut self, text: &str) {
        use std::io::Write;
        if let Some(f) = &mut self.log {
            match f.write_all(text.as_bytes()) {
                Ok(()) => return,
                Err(e) => {
                    eprintln!("timing: log write failed ({e}); logging to standard error");
                    self.log = None;
                }
            }
        }
        eprint!("{text}");
    }

    pub(crate) fn new() -> Timing {
        let now = Instant::now();
        Timing {
            start: now,
            last: now,
            loops: 0,
            frames: 0,
            emu: Duration::ZERO,
            emu_max: Duration::ZERO,
            draws: 0,
            draw: Duration::ZERO,
            draw_max: Duration::ZERO,
            gap_max: Duration::ZERO,
            jit: None,
            jit_before: None,
            counts: Vec::new(),
            counts_before: Vec::new(),
            mips: 0,
            log: None,
        }
    }

    pub(crate) fn emu(&mut self, d: Duration, frames: u32) {
        self.emu += d;
        self.emu_max = self.emu_max.max(d);
        self.frames += frames;
    }

    pub(crate) fn draw(&mut self, d: Duration) {
        self.draw += d;
        self.draw_max = self.draw_max.max(d);
        self.draws += 1;
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        self.loops += 1;
        self.gap_max = self.gap_max.max(now - self.last);
        self.last = now;
        let secs = (now - self.start).as_secs_f64();
        if secs >= 1.0 {
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            let mut text = format!(
                "timing: {:.1}s frames {} emu {:.0}ms (max {:.1}) draws {} draw {:.0}ms (max {:.1}) loops {} max gap {:.1}ms mips {}\n",
                secs,
                self.frames,
                ms(self.emu),
                ms(self.emu_max),
                self.draws,
                ms(self.draw),
                ms(self.draw_max),
                self.loops,
                ms(self.gap_max),
                self.mips
            );
            if let (Some((j, ic)), Some((b, bic))) = (self.jit, self.jit_before) {
                text += &format!(
                    "  jit: compiled {} entered {} in_blocks {} stepped {} linked {} cold {} protects {} evictions {} code stores {}\n",
                    j[0].saturating_sub(b[0]),
                    j[1].saturating_sub(b[1]),
                    j[2].saturating_sub(b[2]),
                    j[3].saturating_sub(b[3]),
                    j[4].saturating_sub(b[4]),
                    j[5].saturating_sub(b[5]),
                    j[6].saturating_sub(b[6]),
                    ic.0.saturating_sub(bic.0),
                    ic.1.saturating_sub(bic.1)
                );
            }
            // One line a group, the counters that moved (a restart of the
            // Mac starts them again from zero).
            let mut line = String::new();
            for (k, &(group, name, n)) in self.counts.iter().enumerate() {
                if k == 0 || self.counts[k - 1].0 != group {
                    if !line.is_empty() {
                        text += &line;
                        text.push('\n');
                    }
                    line = format!("  {group}:");
                }
                let d = n.saturating_sub(self.counts_before.get(k).map_or(0, |b| b.2));
                if d > 0 {
                    line += &format!(" {name} {d}");
                }
            }
            if !line.is_empty() {
                text += &line;
                text.push('\n');
            }
            self.write(&text);
            let log = self.log.take();
            let jit = self.jit;
            let counts = std::mem::take(&mut self.counts);
            *self = Timing::new();
            self.jit_before = jit;
            self.jit = jit;
            self.counts_before.clone_from(&counts);
            self.counts = counts;
            self.log = log;
        }
    }
}

/// The Mac's frames without a floppy sector before the floppy counts as
/// quiet (a seek, or the program working on what it read, is shorter).
pub(crate) const FLOPPY_QUIET: u64 = 30;

/// Whether a floppy drive modelled at its real speed is at work: `fast_floppy`
/// runs the Mac flat out meanwhile.
#[derive(Default)]
pub(crate) struct FloppyRush {
    blocks: u64,
    /// The frame a sector last moved in.
    last: Option<u64>,
}

impl FloppyRush {
    /// The Mac's sector counts (`fd_io`) at frame `frame`.
    pub(crate) fn update(&mut self, io: [[u64; 2]; 2], frame: u64) {
        let n = io.iter().flatten().sum();
        if n != self.blocks {
            self.blocks = n;
            self.last = Some(frame);
        }
    }

    /// (`abs_diff`: a loaded state can take the frame count back.)
    pub(crate) fn busy(&self, frame: u64) -> bool {
        self.last.is_some_and(|l| frame.abs_diff(l) <= FLOPPY_QUIET)
    }
}

#[cfg(test)]
mod floppy_rush_tests {
    use super::*;

    #[test]
    fn a_floppy_is_at_work_until_no_sector_moved_for_half_a_second() {
        let mut r = FloppyRush::default();
        r.update([[0; 2]; 2], 0);
        assert!(!r.busy(0), "nothing read yet");
        r.update([[1, 0], [0; 2]], 100);
        assert!(r.busy(100) && r.busy(100 + FLOPPY_QUIET));
        r.update([[1, 0], [0; 2]], 101 + FLOPPY_QUIET);
        assert!(!r.busy(101 + FLOPPY_QUIET), "quiet again");
        r.update([[1, 0], [0, 1]], 500);
        assert!(r.busy(500), "a write to the second drive");
        assert!(!r.busy(10), "a state loaded from long before");
    }
}
