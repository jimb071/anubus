//! The Apple Sound Chip (ASC, 344S0053): two 1 KB sample FIFOs and a
//! four-voice wavetable synthesizer, producing 8-bit unsigned stereo at
//! 22.2545 kHz. (On the Macintosh IIci it sits at `$50F1_4000`.)
//!
//! Register map (offsets from the chip's base):
//!
//! | offset | register |
//! |---|---|
//! | `$000-$3FF` | FIFO A (write: push a sample; wavetable mode: voices 0 and 1) |
//! | `$400-$7FF` | FIFO B (wavetable mode: voices 2 and 3) |
//! | `$800` | version (read; `$B0` for the ASC) |
//! | `$801` | mode: 0 off, 1 FIFO, 2 wavetable |
//! | `$802` | control: bit 0 analog (0) / PWM (1), bit 1 stereo |
//! | `$803` | FIFO control: bit 7 clears both FIFOs |
//! | `$804` | FIFO status (read, clears): bit 0 A half-empty, 1 A full-empty, 2 B half-empty, 3 B full-empty |
//! | `$805` | wavetable control |
//! | `$806` | volume (bits 7-5) |
//! | `$807` | clock rate |
//! | `$810 + 8n` | voice n phase (32 bit), `$814 + 8n` increment (32 bit) |
//!
//! Variants ([`AscKind`]): the Quadras' Enhanced ASC (`Asc::new_easc`,
//! version `$B0`); the LC III's Sonora (`Asc::new_sonora`, version `$BC`:
//! FIFOs only, level status, the interrupt switched per channel at `$F09`
//! and `$F29`); the V8 family's, in the Classic II's Eagle (`Asc::new_v8`,
//! version `$E8`: FIFO A only, mono, level status, no interrupt enables).
//!
//! The model follows the behaviour programmers see (sample timing, the FIFO
//! half-empty interrupt at 512 bytes, wavetable phase arithmetic) rather
//! than the chip's pins; it has not been compared with a real chip.

use std::collections::VecDeque;

/// Samples per second the ASC plays (15.6672 MHz / 704).
pub const SAMPLE_RATE: u32 = 22_254;
/// CPU cycles per ASC sample at the 7.8336 MHz CPU clock (the SE-family
/// figure; machines pass their own clock to [`Asc::new`]).
const FIFO_SIZE: usize = 1024;
const HALF: usize = 512;

pub const VERSION: u8 = 0xB0;
/// The version register of the LC III's Sonora.
pub const SONORA_VERSION: u8 = 0xBC;
/// The version register of the V8 family's sound (the Classic II's Eagle).
pub const V8_VERSION: u8 = 0xE8;

/// Which chip: the register behaviour differs (see each `Asc::new_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AscKind {
    /// The original ASC (version `$00`): FIFOs and the wavetable, status
    /// flags cleared by reading them.
    #[default]
    Original,
    /// The Quadras' Enhanced ASC (version `$B0`).
    Enhanced,
    /// The LC III's Sonora (version `$BC`).
    Sonora,
    /// The V8 family's (version `$E8`), the Classic II's Eagle among them.
    V8,
}

const MODE_OFF: u8 = 0;
const MODE_FIFO: u8 = 1;
const MODE_WAVE: u8 = 2;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Asc {
    mode: u8,
    control: u8,
    wave_control: u8,
    volume: u8,
    clock_rate: u8,
    fifo: [VecDeque<u8>; 2],
    /// Last sample played from each FIFO (repeated on underrun).
    last: [u8; 2],
    /// Half-empty / empty flags raised since the status register was read.
    status: u8,
    /// Wavetable RAM: four 512-byte tables.
    table: Vec<u8>,
    phase: [u32; 4],
    incr: [u32; 4],
    /// CPU cycles per output sample.
    cycles_per_sample: u32,
    accum: u32,
    out: Vec<(i16, i16)>,
    /// Samples produced in total (diagnostics).
    pub samples: u64,
    /// Samples played while a FIFO was empty (the last sample repeats).
    #[serde(default)]
    pub underruns: u64,
    /// The enhanced chip's per-channel format registers ($F08 and $F28): bit 7
    /// enables, the low bits select a compressed sample format ($81, $82; the
    /// ROM chime uses $82). 0 or $80 is plain 8-bit samples.
    #[serde(default)]
    format: [u8; 2],
    /// A recording that stands in for the hardware-compressed start-up chime
    /// (mono, at [`SAMPLE_RATE`]); it plays once when a channel switches to a
    /// compressed format.
    #[serde(skip)]
    chime: Option<Vec<i16>>,
    /// Position in the chime while it plays.
    #[serde(skip)]
    chime_pos: Option<usize>,
    #[serde(skip)]
    chime_played: bool,
    /// Bytes written to the FIFOs in total (diagnostics).
    #[serde(default)]
    pub fifo_writes: u64,
    /// Which chip. The Enhanced ASC of the Quadras: the FIFO status register
    /// shows the FIFOs' current fill (half-empty and empty are levels),
    /// which is what the ROM's chime code polls before it feeds the next
    /// sample. The Sonora: version `$BC`, always playing its two FIFOs (A
    /// left, B right; the mode register reads 1 and ignores writes), status
    /// bits that are levels and survive a read, and an interrupt raised
    /// while a FIFO is under half full, unless its channel's interrupt is
    /// off (`$F09` for A, `$F29` for B, bit 0 set; see `irq_off`). Reading
    /// the status drops the line only while the FIFOs are at least half
    /// full; the System acknowledges by setting and clearing `$F09` and
    /// `$F29` (MAME's `sonora_device`). The V8: version `$E8`, FIFO A only
    /// (writes to B are dropped), played on both sides; mode, control and
    /// FIFO control read 1 and ignore writes; the status bits are levels a
    /// read leaves; the interrupt is raised at every sample while A is under
    /// half full, with no enables (`$F09`, `$F29` read 1), and a status read
    /// drops it only while A is at least half full (MAME's `asc_v8_device`).
    #[serde(default)]
    kind: AscKind,
    /// The wavetable output's DC blocker (last input, last output): the
    /// output stage is AC-coupled, and the IIci's chime decays by scaling its
    /// waves towards 0, which takes the raw sum far below the $80 centre.
    #[serde(default)]
    dc_block: (i32, i32),
    /// The Sonora's per-channel interrupt disables (`$F09`, `$F29` bit 0).
    #[serde(default)]
    irq_off: [bool; 2],
    /// The Sonora's and the V8's interrupt line.
    #[serde(default)]
    line: bool,
    /// The original chip's status bits that a write set ("full"): they
    /// are read like the others but do not raise the interrupt.
    #[serde(default)]
    quiet: u8,
}

impl Asc {
    /// `cpu_hz` is the CPU clock the machine passes to [`Asc::tick`].
    pub fn new(cpu_hz: u32) -> Asc {
        Asc {
            mode: MODE_OFF,
            control: 0,
            wave_control: 0,
            volume: 0,
            clock_rate: 0,
            fifo: [VecDeque::new(), VecDeque::new()],
            last: [0x80; 2],
            status: 0,
            table: vec![0x80; 2048],
            phase: [0; 4],
            incr: [0; 4],
            cycles_per_sample: cpu_hz / SAMPLE_RATE,
            accum: 0,
            out: Vec::new(),
            samples: 0,
            underruns: 0,
            format: [0; 2],
            chime: None,
            chime_pos: None,
            chime_played: false,
            fifo_writes: 0,
            kind: AscKind::Original,
            dc_block: (0, 0),
            irq_off: [false; 2],
            line: false,
            quiet: 0,
        }
    }

    /// An Enhanced ASC (see the `kind` field).
    pub fn new_easc(cpu_hz: u32) -> Asc {
        Asc {
            kind: AscKind::Enhanced,
            ..Asc::new(cpu_hz)
        }
    }

    /// The Sonora's sound (see the `kind` field).
    pub fn new_sonora(cpu_hz: u32) -> Asc {
        Asc {
            kind: AscKind::Sonora,
            mode: MODE_FIFO,
            ..Asc::new(cpu_hz)
        }
    }

    /// The V8 family's sound, the Classic II's (see the `kind` field). FIFO
    /// A starts empty.
    pub fn new_v8(cpu_hz: u32) -> Asc {
        Asc {
            kind: AscKind::V8,
            mode: MODE_FIFO,
            status: 2,
            ..Asc::new(cpu_hz)
        }
    }

    /// The reset line (the machine's power-on or Egret's restart): the
    /// registers, FIFOs, status and interrupt go back to how the chip
    /// starts, so nothing a sound left (a full FIFO, a raised line) carries
    /// into the next start. The chip, its clock, the stand-in chime and
    /// the counters stay.
    pub fn reset(&mut self) {
        let fresh = match self.kind {
            AscKind::Original => Asc::new(1),
            AscKind::Enhanced => Asc::new_easc(1),
            AscKind::Sonora => Asc::new_sonora(1),
            AscKind::V8 => Asc::new_v8(1),
        };
        *self = Asc {
            cycles_per_sample: self.cycles_per_sample,
            samples: self.samples,
            underruns: self.underruns,
            fifo_writes: self.fifo_writes,
            chime: self.chime.take(),
            out: std::mem::take(&mut self.out),
            ..fresh
        };
    }

    /// Which chip this is.
    pub fn kind(&self) -> AscKind {
        self.kind
    }

    fn sonora(&self) -> bool {
        self.kind == AscKind::Sonora
    }

    fn v8(&self) -> bool {
        self.kind == AscKind::V8
    }

    fn easc(&self) -> bool {
        self.kind == AscKind::Enhanced
    }

    /// FIFOs only, whatever the mode register is told (the Sonora, the V8).
    fn fifo_only(&self) -> bool {
        self.sonora() || self.v8()
    }

    /// The interrupt line: a FIFO went half-empty or empty and the status
    /// register has not been read yet.
    pub fn irq(&self) -> bool {
        if self.fifo_only() {
            return self.line;
        }
        !self.easc() && self.status & !self.quiet != 0
    }

    pub fn read(&mut self, off: u32) -> u8 {
        match off {
            0x000..=0x7FF => {
                if self.mode != MODE_FIFO {
                    self.table[off as usize]
                } else {
                    0
                }
            }
            0x800 => match self.kind {
                AscKind::Original => 0,
                AscKind::Enhanced => VERSION,
                AscKind::Sonora => SONORA_VERSION,
                AscKind::V8 => V8_VERSION,
            },
            0x801 if self.fifo_only() => 1,
            0x802 | 0x803 if self.v8() => 1,
            0x805 | 0x807 if self.v8() => 0,
            0x804 if self.v8() => {
                if self.status & 1 == 0 {
                    self.line = false;
                }
                self.status
            }
            0xF09 | 0xF29 if self.v8() => 1,
            0x801 => self.mode,
            0x802 => self.control,
            0x803 => 0,
            // The enhanced chip's status flags are not cleared by reading them.
            0x804 if self.sonora() => {
                if self.status & 4 == 0 {
                    self.line = false;
                }
                self.status
            }
            0xF09 if self.sonora() => u8::from(self.irq_off[0]),
            0xF29 if self.sonora() => u8::from(self.irq_off[1]),
            0x804 if self.easc() => self.status,
            0x804 => {
                self.quiet = 0;
                std::mem::take(&mut self.status)
            }
            0x805 => self.wave_control,
            0x806 => self.volume,
            0x807 => self.clock_rate,
            0x810..=0x82F => {
                let n = ((off - 0x810) / 8) as usize;
                let (word, byte) = (
                    if off & 4 == 0 {
                        self.phase[n]
                    } else {
                        self.incr[n]
                    },
                    off & 3,
                );
                (word >> (24 - 8 * byte)) as u8
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u8) {
        match off {
            // The V8 has FIFO A only, and fixed mode, control, wavetable
            // control and clock.
            0x400..=0x7FF | 0x801 | 0x802 | 0x805 | 0x807 if self.v8() => {}
            0x000..=0x7FF => {
                // Outside FIFO mode the two banks are the wavetable RAM,
                // also while the chip is off: the IIci ROM fills the chime's
                // waves before it selects wavetable mode.
                if self.mode != MODE_FIFO {
                    self.table[off as usize] = v;
                } else {
                    let f = usize::from(off >= 0x400);
                    if self.fifo[f].len() < FIFO_SIZE {
                        self.fifo_writes += 1;
                        self.fifo[f].push_back(v);
                        if self.kind == AscKind::Original && self.fifo[f].len() >= FIFO_SIZE - 1 {
                            // "Full": System 7.5's Sound Manager fills a
                            // FIFO until it reads this, with no count of its
                            // own (without it the IIci's loop never ended).
                            let flag = 2u8 << (2 * f);
                            if self.status & flag == 0 {
                                self.quiet |= flag;
                            }
                            self.status |= flag;
                        }
                        if self.v8() {
                            // Empty-or-full is a level: a byte in A ends
                            // "empty", and the ROM's chime fills A until
                            // "full" brings it back up.
                            if self.fifo[0].len() >= FIFO_SIZE - 1 {
                                self.status |= 2;
                            } else {
                                self.status &= !2;
                            }
                        }
                        if self.easc() {
                            // Filling clears half-empty at 512 bytes and sets
                            // "full" at 1023; any content clears "empty".
                            let n = self.fifo[f].len();
                            if n >= HALF {
                                self.status &= !(1 << (2 * f));
                            }
                            if n >= FIFO_SIZE - 1 {
                                self.status |= 2 << (2 * f);
                            } else if n > 0 {
                                self.status &= !(2 << (2 * f));
                            }
                        }
                    }
                }
            }
            0x801 if self.sonora() => {}
            0xF09 | 0xF29 if self.sonora() => {
                let disable = v & 1 != 0;
                self.irq_off[usize::from(off == 0xF29)] = disable;
                if disable {
                    self.line = false;
                }
            }
            0x801 => {
                if self.easc() {
                    self.status |= 0x8; // playback FIFO empty
                }
                self.mode = v & 3;
                if self.mode == MODE_WAVE {
                    self.phase = [0; 4];
                }
            }
            0x802 => self.control = v & 3,
            0x803 => {
                if v & 0x80 != 0 {
                    self.fifo[0].clear();
                    self.fifo[1].clear();
                    if self.easc() || self.sonora() {
                        self.status |= 0xA;
                    } else if self.v8() {
                        self.status |= 2;
                    } else {
                        self.status = 0;
                    }
                }
            }
            0x805 => self.wave_control = v,
            0x806 => self.volume = v,
            0x807 => self.clock_rate = v,
            0xF08 | 0xF28 => {
                // Changing the format starts a new sound: drop what the old one left.
                let f = usize::from(off == 0xF28);
                self.format[f] = v;
                self.fifo[f].clear();
                self.last[f] = 0x80;
                if v & 0x7F != 0 && !self.chime_played && self.chime.is_some() {
                    self.chime_pos = Some(0);
                    self.chime_played = true;
                }
            }
            0x810..=0x82F => {
                let n = ((off - 0x810) / 8) as usize;
                let byte = off & 3;
                let shift = 24 - 8 * byte;
                let w = if off & 4 == 0 {
                    &mut self.phase[n]
                } else {
                    &mut self.incr[n]
                };
                *w = (*w & !(0xFF << shift)) | (u32::from(v) << shift);
            }
            _ => {}
        }
    }

    /// Give the chip a recording of the start-up chime (mono PCM at `rate` Hz);
    /// it replaces the compressed chime data the ROM feeds the FIFOs, which the
    /// model cannot decode.
    pub fn set_startup_chime(&mut self, pcm: &[i16], rate: u32) {
        let n = (pcm.len() as u64 * u64::from(SAMPLE_RATE) / u64::from(rate.max(1))) as usize;
        let at = |i: usize| -> i16 {
            let pos = i as f64 * f64::from(rate) / f64::from(SAMPLE_RATE);
            let k = pos as usize;
            let frac = pos - k as f64;
            let a = f64::from(pcm.get(k).copied().unwrap_or(0));
            let b = f64::from(pcm.get(k + 1).copied().unwrap_or(0));
            (a + (b - a) * frac) as i16
        };
        self.chime = Some((0..n).map(at).collect());
        self.chime_played = false;
    }

    /// Mode, control, volume and clock rate registers (diagnostics).
    pub fn registers(&self) -> (u8, u8, u8, u8) {
        (self.mode, self.control, self.volume, self.clock_rate)
    }

    /// The status register as `$804` reads it, without the read's effects.
    pub fn status_bits(&self) -> u8 {
        self.status
    }

    /// Bytes waiting in FIFO A or B.
    pub fn fifo_len(&self, which: usize) -> usize {
        self.fifo[which & 1].len()
    }

    /// Advance by CPU cycles; every `cycles_per_sample` makes one stereo
    /// sample (collected with [`Asc::take_samples`]).
    pub fn tick(&mut self, cycles: u32) {
        if self.mode == MODE_OFF {
            self.accum = 0;
            return;
        }
        self.accum += cycles;
        while self.accum >= self.cycles_per_sample {
            self.accum -= self.cycles_per_sample;
            let s = self.next_sample();
            self.out.push(s);
            self.samples += 1;
        }
    }

    fn scale(&self, centred: i32) -> i16 {
        // Volume bits 7-5 (0 = silent... 7 = full); a driver that never sets
        // the register still hears sound at a reasonable level.
        let vol = if self.volume == 0 {
            7
        } else {
            i32::from(self.volume >> 5)
        };
        (centred * 256 * vol / 7).clamp(-32768, 32767) as i16
    }

    fn next_sample(&mut self) -> (i16, i16) {
        if let (Some(pos), Some(chime)) = (self.chime_pos, self.chime.as_ref()) {
            match chime.get(pos) {
                Some(&v) => {
                    self.chime_pos = Some(pos + 1);
                    // The FIFOs keep draining so the ROM's refill loop goes on.
                    for f in 0..2 {
                        if self.fifo[f].pop_front().is_none() {
                            self.underruns += 1;
                        }
                    }
                    return (v, v);
                }
                None => self.chime_pos = None,
            }
        }
        match self.mode {
            MODE_FIFO => {
                let mut v = [0i32; 2];
                for (f, slot) in v.iter_mut().enumerate() {
                    let before = self.fifo[f].len();
                    let popped = self.fifo[f].pop_front();
                    if popped.is_none() {
                        self.underruns += 1;
                    }
                    // An empty FIFO repeats its last sample; the Sonora's
                    // and the V8's go to the centre, so a sound that stops
                    // being fed (the Mac halted, interrupts masked) ends in
                    // silence.
                    let s = match popped {
                        Some(s) => s,
                        None if self.fifo_only() => 0x80,
                        None => self.last[f],
                    };
                    self.last[f] = s;
                    // A compressed format (the chime of the Quadras) is not decoded:
                    // its bytes would play as static, so that channel stays silent.
                    *slot = if self.format[f] & 0x7F != 0 {
                        0
                    } else {
                        i32::from(s) - 128
                    };
                    let after = self.fifo[f].len();
                    if self.v8() {
                        // FIFO A's levels (B is never written): under half
                        // full, and empty or full (the ROM's chime fills A
                        // until this one comes up).
                        if f == 0 {
                            let ends = after == 0 || after >= FIFO_SIZE - 1;
                            self.status =
                                (self.status & !3) | u8::from(after < HALF) | (u8::from(ends) << 1);
                        }
                        continue;
                    }
                    if self.sonora() {
                        // Empty-or-full as a level; half-full below.
                        let flag = 2u8 << (2 * f);
                        if after == 0 || after >= FIFO_SIZE - 1 {
                            self.status |= flag;
                        } else {
                            self.status &= !flag;
                        }
                        continue;
                    }
                    if self.easc() {
                        // Level flags: half-empty while at or below 511 bytes,
                        // empty on an underflow.
                        let (half, empty) = (1u8 << (2 * f), 2u8 << (2 * f));
                        if before < HALF {
                            self.status |= half;
                        } else {
                            self.status &= !half;
                        }
                        if before == 0 {
                            self.status |= empty;
                        } else {
                            self.status &= !empty;
                        }
                        continue;
                    }
                    if before >= HALF && after < HALF {
                        self.status |= 1 << (2 * f);
                    }
                    if before == 1 && after == 0 {
                        self.status |= 2 << (2 * f);
                        self.quiet &= !(2 << (2 * f));
                    }
                }
                if self.v8() {
                    // Under half full: the interrupt, at every sample.
                    if self.status & 1 != 0 {
                        self.line = true;
                    }
                    let m = self.scale(v[0]);
                    return (m, m);
                }
                if self.sonora() {
                    // Under half full in either FIFO: the interrupt, unless
                    // channel B's is off (MAME raises the Sonora's on B).
                    if self.fifo[0].len() < HALF || self.fifo[1].len() < HALF {
                        self.status |= 4;
                        if !self.irq_off[1] {
                            self.line = true;
                        }
                    } else {
                        self.status &= !4;
                    }
                    return (self.scale(v[0]), self.scale(v[1]));
                }
                let stereo = self.control & 2 != 0;
                if stereo {
                    (self.scale(v[0]), self.scale(v[1]))
                } else {
                    let m = self.scale(v[0]);
                    (m, m)
                }
            }
            _ => {
                // Wavetable: the four voices' unsigned bytes add into one
                // 8-bit sample centred on $80, the same on both sides. The
                // IIci's ROM writes its chime's waves at about a quarter
                // scale ($01 to $35) so that their sum stays in range; a mix
                // that centred each voice on $80 left a large DC offset. The
                // output stage is AC-coupled (see `dc_block`).
                let mut sum = 0i32;
                let mut playing = false;
                for n in 0..4 {
                    if self.incr[n] == 0 {
                        continue;
                    }
                    // A 24-bit phase accumulator whose top 9 bits index the
                    // voice's 512-byte wave (an index from bit 23 of a 32-bit
                    // phase made the IIci's chime, increments near $20000,
                    // play at half a hertz: silence).
                    self.phase[n] = self.phase[n].wrapping_add(self.incr[n]) & 0x00FF_FFFF;
                    let idx = (self.phase[n] >> 15) as usize & 0x1FF;
                    sum += i32::from(self.table[n * 512 + idx]);
                    playing = true;
                }
                if !playing {
                    self.dc_block = (0, 0);
                    return (0, 0);
                }
                let x = i32::from(self.scale((sum - 128).clamp(-128, 127)));
                // y = x - x' + 0.995 y': a high pass at about 18 Hz.
                let (px, py) = self.dc_block;
                let y = x - px + py * 32604 / 32768;
                self.dc_block = (x, y);
                let m = y.clamp(-32768, 32767) as i16;
                (m, m)
            }
        }
    }

    /// Stereo samples produced since the last call.
    pub fn take_samples(&mut self) -> Vec<(i16, i16)> {
        std::mem::take(&mut self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: u32 = 7_833_600;

    fn per_sample() -> u32 {
        HZ / SAMPLE_RATE
    }

    #[test]
    fn a_recorded_chime_plays_once_when_a_channel_goes_compressed() {
        let mut a = Asc::new_easc(HZ);
        a.set_startup_chime(&[1234i16; 100], SAMPLE_RATE);
        a.write(0x801, 1);
        a.write(0xF08, 0x82);
        for _ in 0..200 {
            a.write(0x000, 0x90);
        }
        a.tick(per_sample() * 150);
        let s = a.take_samples();
        assert!(s[..100].iter().all(|&(l, r)| l == 1234 && r == 1234));
        assert!(s[100..].iter().all(|&(l, _)| l == 0), "then silence again");
        a.write(0xF08, 0x82);
        a.tick(per_sample() * 10);
        assert!(a.take_samples().iter().all(|&(l, _)| l == 0), "only once");
    }

    #[test]
    fn a_compressed_format_channel_is_silent_and_a_plain_one_plays() {
        let mut a = Asc::new_easc(HZ);
        a.write(0x801, 1);
        a.write(0x806, 0xE0);
        a.write(0xF08, 0x82); // compressed (the chime): not decoded
        for _ in 0..40 {
            a.write(0x000, 0xF0);
        }
        a.tick(per_sample() * 20);
        assert!(a.take_samples().iter().all(|&(l, _)| l == 0));
        a.write(0xF08, 0x80); // plain 8-bit samples (the old bytes are dropped)
        for _ in 0..40 {
            a.write(0x000, 0xF0);
        }
        a.tick(per_sample() * 5);
        assert!(a.take_samples().iter().any(|&(l, _)| l != 0));
    }

    #[test]
    fn the_enhanced_asc_reports_fifo_levels_and_keeps_its_flags_when_read() {
        let mut a = Asc::new_easc(HZ);
        a.write(0x801, 1);
        assert_eq!(a.read(0x804) & 0xF, 0x8, "the mode write marks B empty");
        a.write(0x803, 0x80);
        assert_eq!(a.read(0x804) & 0xA, 0xA, "a FIFO clear marks both empty");
        assert_eq!(a.read(0x804) & 0xA, 0xA, "reading does not clear");
        for i in 0..1030 {
            a.write(0x000, i as u8);
            if i == 600 {
                assert_eq!(
                    a.read(0x804) & 3,
                    0,
                    "more than half full, not full, not empty"
                );
            }
        }
        assert_eq!(a.read(0x804) & 2, 2, "full");
        // Playing drains it; once below half the half-empty flag comes back.
        a.write(0x801, 1);
        let mut plain = Asc::new(HZ);
        plain.write(0x801, 1);
        assert_eq!(
            plain.read(0x804),
            0,
            "the plain ASC only reports transitions"
        );
    }

    #[test]
    fn it_identifies_itself_and_switches_modes() {
        // The original ASC (the IIci's) reads version 0, which sends its
        // ROM to the wavetable chime; the Enhanced ASC reads $B0.
        assert_eq!(Asc::new_easc(HZ).read(0x800), VERSION);
        let mut a = Asc::new(HZ);
        assert_eq!(a.read(0x800), 0);
        a.write(0x801, 1);
        assert_eq!(a.read(0x801), 1);
        // Writes to the FIFOs only count in FIFO mode.
        a.write(0x000, 5);
        assert_eq!(a.fifo_len(0), 1);
        a.write(0x801, 0);
        a.write(0x000, 5);
        assert_eq!(a.fifo_len(0), 1, "ignored while off");
        a.write(0x806, 0xE0);
        assert_eq!(a.read(0x806), 0xE0);
    }

    #[test]
    fn the_fifo_plays_at_22khz_and_raises_the_half_empty_interrupt() {
        let mut a = Asc::new(HZ);
        a.write(0x801, 1);
        a.write(0x802, 2); // stereo
        for i in 0..600u32 {
            a.write(0x000, (128 + (i % 50)) as u8); // left
            a.write(0x400, 128); // right: silence
        }
        assert_eq!((a.fifo_len(0), a.fifo_len(1)), (600, 600));
        assert!(!a.irq());
        // One second of CPU time is about 22,254 samples; run 100 of them.
        for _ in 0..100 {
            a.tick(per_sample());
        }
        let s = a.take_samples();
        assert_eq!(s.len(), 100);
        assert_eq!(s[0].0, 0, "128 is the centre");
        assert!(
            s[10].0 > 0 && s[10].1 == 0,
            "left carries the ramp, right is silent"
        );
        assert_eq!(a.fifo_len(0), 500);
        // 600 -> below 512 raised the half-empty flag for both FIFOs.
        assert!(a.irq());
        assert_eq!(a.read(0x804) & 0b0101, 0b0101);
        assert!(!a.irq(), "reading the status register clears it");
        // Drain the rest: the FIFO runs empty, raising the empty flag, and the
        // last sample repeats instead of clicking.
        for _ in 0..600 {
            a.tick(per_sample());
        }
        assert_ne!(a.read(0x804) & 0b1010, 0);
        let s = a.take_samples();
        assert_eq!(s.last().map(|x| x.1), Some(0));
        assert_eq!(a.fifo_len(0), 0);
    }

    /// The original chip says "full" at 1,023 bytes (System 7.5's Sound
    /// Manager fills a FIFO until it reads that, with no count of its own),
    /// without raising the interrupt; the same bit says "empty" when the
    /// FIFO has played out, and that does interrupt.
    #[test]
    fn the_original_chip_says_full_without_interrupting() {
        let mut a = Asc::new(HZ);
        a.write(0x801, 1);
        a.write(0x802, 2);
        for _ in 0..1022 {
            a.write(0x000, 0x80);
            a.write(0x400, 0x80);
        }
        assert_eq!(a.read(0x804), 0, "not full yet");
        a.write(0x000, 0x80);
        assert!(!a.irq(), "full is not an interrupt");
        assert_eq!(a.read(0x804), 0b0010, "A is full, B is not");
        a.write(0x400, 0x80);
        assert_eq!(a.read(0x804), 0b1000, "B is full; A's flag was read");
        assert_eq!(a.read(0x804), 0, "read once");
        // Played out: half-empty, then empty, both with the interrupt.
        for _ in 0..600 {
            a.tick(per_sample());
        }
        assert!(a.irq());
        assert_eq!(a.read(0x804), 0b0101);
        for _ in 0..600 {
            a.tick(per_sample());
        }
        assert!(a.irq());
        assert_eq!(a.read(0x804), 0b1010);
        // The V8 and the Sonora keep their own flags.
        let mut v8 = Asc::new_v8(HZ);
        for _ in 0..1023 {
            v8.write(0x000, 0x80);
        }
        assert_eq!(v8.read(0x804) & 2, 2);
    }

    #[test]
    fn mono_mode_plays_fifo_a_on_both_channels_and_volume_scales() {
        let mut a = Asc::new(HZ);
        a.write(0x801, 1);
        a.write(0x806, 0xE0);
        for _ in 0..4 {
            a.write(0x000, 0xC0);
        }
        a.tick(per_sample());
        let full = a.take_samples()[0];
        assert_eq!(full.0, full.1);
        assert_eq!(i32::from(full.0), 64 * 256);
        a.write(0x806, 0x40); // 2/7
        a.tick(per_sample());
        let low = a.take_samples()[0];
        assert!(low.0 > 0 && low.0 < full.0 / 2, "{low:?}");
    }

    #[test]
    fn clearing_the_fifos_and_the_off_mode_produce_nothing() {
        let mut a = Asc::new(HZ);
        a.write(0x801, 1);
        for _ in 0..10 {
            a.write(0x000, 200);
        }
        a.write(0x803, 0x80);
        assert_eq!(a.fifo_len(0), 0);
        a.write(0x801, 0);
        a.tick(per_sample() * 50);
        assert!(a.take_samples().is_empty());
    }

    #[test]
    fn the_wavetable_makes_a_tone_of_the_programmed_frequency() {
        let mut a = Asc::new(HZ);
        a.write(0x801, 2);
        // Voice 0: a 512-entry square wave.
        for i in 0..512u32 {
            a.write(i, if i < 256 { 0xC0 } else { 0x40 });
        }
        assert_eq!(a.read(0), 0xC0, "table RAM reads back in wavetable mode");
        // Increment for 440 Hz: the phase is 24 bits (9.15 fixed point),
        // the table index its top 9 bits, so one pass is 2^24 / incr samples.
        let incr = ((440.0f64 / f64::from(SAMPLE_RATE)) * 16_777_216.0) as u32;
        for (i, b) in incr.to_be_bytes().iter().enumerate() {
            a.write(0x814 + i as u32, *b);
        }
        assert_eq!(a.read(0x814), (incr >> 24) as u8);
        for _ in 0..SAMPLE_RATE {
            a.tick(per_sample());
        }
        let s = a.take_samples();
        assert_eq!(s.len(), SAMPLE_RATE as usize);
        // Count rising edges of the left channel: about one per cycle.
        let edges = s.windows(2).filter(|w| w[0].0 <= 0 && w[1].0 > 0).count();
        assert!((435..=445).contains(&edges), "{edges} cycles in one second");
        // The voices mix to mono.
        assert!(s.iter().all(|x| x.0 == x.1));
    }

    #[test]
    fn the_wave_ram_is_written_while_off_and_the_iici_chime_mix_is_centred() {
        // The IIci's ROM fills the waves with the chip off, then selects
        // wavetable mode: the writes must land in the table, not a FIFO.
        let mut a = Asc::new(HZ);
        for v in 0..4u32 {
            for i in 0..512u32 {
                a.write(v * 512 + i, if i < 256 { 0x01 } else { 0x3F });
            }
        }
        assert_eq!((a.fifo_len(0), a.fifo_len(1)), (0, 0));
        a.write(0x801, 2);
        assert_eq!((a.read(0), a.read(0x7FF)), (0x01, 0x3F));
        for v in 0..4u32 {
            a.write(0x814 + 8 * v + 1, 2); // $20000: 174 Hz
        }
        for _ in 0..SAMPLE_RATE / 10 {
            a.tick(per_sample());
        }
        let s = a.take_samples();
        // Four quarter-scale voices swing either side of zero: a tone with
        // no DC offset.
        let mean = s.iter().map(|x| i64::from(x.0)).sum::<i64>() / s.len() as i64;
        let (lo, hi) = s.iter().fold((0, 0), |(l, h), x| (x.0.min(l), x.0.max(h)));
        assert!(
            mean.abs() < 2000 && lo < -20_000 && hi > 20_000,
            "mean {mean}, {lo}..{hi}"
        );
    }

    #[test]
    fn voices_mix_to_mono_and_phase_registers_round_trip() {
        let mut a = Asc::new(HZ);
        a.write(0x801, 2);
        for v in 0..4usize {
            for i in 0..512usize {
                a.write((v * 512 + i) as u32, 0xA0);
            }
            a.write(0x814 + 8 * v as u32 + 3, 1); // tiny increment: runs
        }
        a.tick(per_sample());
        let s = a.take_samples()[0];
        // Four voices of $A0 add to well over $80 + 127: full scale, mono.
        assert_eq!(s.0, s.1);
        assert!(s.0 > 0);
        a.write(0x810, 0x12);
        a.write(0x811, 0x34);
        assert_eq!(a.read(0x810), 0x12);
        assert_eq!(a.read(0x811), 0x34);
    }

    /// The LC III's Sonora: its version, FIFO playback whatever the mode
    /// register is told, the half-full interrupt that a status read does not
    /// drop while the FIFOs are low, the System's acknowledgement (setting
    /// and clearing `$F09` and `$F29`), and silence once the FIFOs run dry.
    #[test]
    fn the_sonora_identifies_itself_and_its_interrupt_is_acknowledged_by_f09_and_f29() {
        let mut a = Asc::new_sonora(HZ);
        assert_eq!(a.read(0x800), SONORA_VERSION);
        a.write(0x801, 2); // ignored: the Sonora has no wavetable
        assert_eq!(a.read(0x801), 1);
        assert!(!a.irq());
        for i in 0..600u32 {
            a.write(0x000, (128 + (i % 50)) as u8);
            a.write(0x400, (128 + (i % 50)) as u8);
        }
        assert_eq!((a.fifo_len(0), a.fifo_len(1)), (600, 600));
        for _ in 0..50 {
            a.tick(per_sample());
        }
        assert!(!a.irq(), "above half full");
        assert_eq!(a.read(0x804) & 4, 0);
        for _ in 0..50 {
            a.tick(per_sample());
        }
        // 500 left: under half full, the interrupt.
        assert!(a.irq());
        assert_eq!(a.read(0x804) & 4, 4);
        assert!(a.irq(), "a status read leaves it while the FIFOs are low");
        assert_eq!(
            a.read(0x804) & 4,
            4,
            "the flag is a level, not cleared by reading"
        );
        // The System's acknowledgement: both channels' interrupts off, then on.
        for r in [0xF09, 0xF29] {
            a.write(r, 1);
            assert_eq!(a.read(r), 1);
        }
        assert!(!a.irq());
        for r in [0xF09, 0xF29] {
            a.write(r, 0);
        }
        assert!(!a.irq(), "on again, but no sample has played yet");
        a.tick(per_sample());
        assert!(a.irq(), "the next sample under half full raises it again");
        // Refilled above half: a status read drops the line.
        for _ in 0..200 {
            a.write(0x000, 0x90);
            a.write(0x400, 0x90);
        }
        a.tick(per_sample());
        assert!(a.irq(), "still raised until read");
        assert_eq!(a.read(0x804) & 4, 0);
        assert!(!a.irq());
        // The driver stops feeding and turns channel B's interrupt off: the
        // FIFOs drain, the line stays low and the output ends at silence.
        a.write(0xF29, 1);
        for _ in 0..800 {
            a.tick(per_sample());
        }
        assert!(!a.irq());
        assert_eq!((a.fifo_len(0), a.fifo_len(1)), (0, 0));
        assert_eq!(a.read(0x804) & 0b1010, 0b1010, "both FIFOs empty");
        let s = a.take_samples();
        assert_eq!(s.last(), Some(&(0, 0)), "an empty FIFO is silent");
        // Clearing the FIFOs.
        a.write(0x000, 0x90);
        a.write(0x803, 0x80);
        assert_eq!(a.fifo_len(0), 0);
    }

    #[test]
    fn the_v8_identifies_itself_and_plays_fifo_a_on_both_sides() {
        let mut a = Asc::new_v8(HZ);
        assert_eq!(a.kind(), AscKind::V8);
        assert_eq!(a.read(0x800), V8_VERSION);
        // Mode, control and FIFO control read 1; wavetable control and
        // clock read 0; there are no interrupt enables.
        for (r, v) in [(0x801, 1), (0x802, 1), (0x803, 1), (0x805, 0), (0x807, 0)] {
            assert_eq!(a.read(r), v, "register {r:03X}");
        }
        for r in [0x801, 0x802, 0x805, 0x807] {
            a.write(r, 2); // ignored: no wavetable, no other modes
        }
        assert_eq!(a.read(0x801), 1);
        assert_eq!(a.read(0x805), 0);
        assert_eq!((a.read(0xF09), a.read(0xF29)), (1, 1));
        a.write(0xF09, 1);
        assert_eq!(a.read(0xF09), 1);
        assert_eq!(a.read(0x804), 2, "FIFO A empty at reset");
        assert!(!a.irq());
        // FIFO B does not exist: its writes go nowhere.
        a.write(0x400, 0x10);
        assert_eq!((a.fifo_len(0), a.fifo_len(1), a.fifo_writes), (0, 0, 0));
        a.write(0x806, 0xE0);
        a.write(0x000, 0xC0);
        assert_eq!(a.fifo_len(0), 1, "still FIFO mode after the ignored writes");
        a.tick(per_sample());
        let s = a.take_samples();
        assert_eq!(s.len(), 1);
        assert!(s[0].0 > 0 && s[0].0 == s[0].1, "mono: {:?}", s[0]);
    }

    #[test]
    fn the_v8_status_bits_are_levels_and_its_interrupt_follows_fifo_a() {
        let mut a = Asc::new_v8(HZ);
        for _ in 0..600 {
            a.write(0x000, 0xA0);
        }
        for _ in 0..50 {
            a.tick(per_sample());
        }
        assert_eq!(a.read(0x804) & 3, 0, "550 bytes: neither low nor empty");
        assert!(!a.irq());
        for _ in 0..50 {
            a.tick(per_sample());
        }
        // 500 left: under half full, the interrupt (always enabled).
        assert!(a.irq());
        assert_eq!(a.read(0x804) & 3, 1);
        assert!(a.irq(), "a read leaves the line while A is low");
        assert_eq!(a.read(0x804) & 3, 1, "the flag is a level");
        // Refilled above half: still raised until the status is read.
        for _ in 0..300 {
            a.write(0x000, 0xA0);
        }
        a.tick(per_sample());
        assert!(a.irq());
        assert_eq!(a.read(0x804) & 3, 0);
        assert!(!a.irq());
        // Filled to the top: empty-or-full comes up at once.
        while a.fifo_len(0) < FIFO_SIZE {
            a.write(0x000, 0xA0);
        }
        assert_eq!(a.read(0x804) & 2, 2, "full");
        a.write(0x000, 0xA0);
        assert_eq!(
            a.fifo_writes,
            (600 + 300 + FIFO_SIZE - 799) as u64,
            "nothing past full"
        );
        // Not fed any more: A drains, the output ends at silence.
        for _ in 0..FIFO_SIZE + 10 {
            a.tick(per_sample());
        }
        assert_eq!(a.fifo_len(0), 0);
        assert_eq!(a.read(0x804) & 3, 3, "empty and low");
        let s = a.take_samples();
        assert_eq!(&s[s.len() - 10..], &[(0, 0); 10], "an empty FIFO is silent");
        // Clearing the FIFO.
        a.write(0x000, 0x90);
        a.write(0x803, 0x80);
        assert_eq!(a.fifo_len(0), 0);
        assert_eq!(a.read(0x804) & 2, 2);
    }

    /// The two ways the Classic II plays: the ROM's start-up chime, written
    /// with interrupts masked until the status says FIFO A is full, and the
    /// Sound Manager's beep, fed at each interrupt; both end in silence once
    /// the feeding stops, and a reset clears what a cut-off sound left.
    #[test]
    fn the_v8_plays_a_polled_chime_and_an_interrupt_fed_beep_and_falls_silent() {
        let mut a = Asc::new_v8(HZ);
        let wave = |i: usize| {
            if (i / 25).is_multiple_of(2) {
                0xE0
            } else {
                0x20
            }
        };
        // The chime: write A (and B, which the V8 drops) until `$804` bit 1.
        let mut i = 0;
        let mut out = Vec::new();
        for _ in 0..4 {
            loop {
                a.write(0x000, wave(i));
                a.write(0x400, wave(i));
                i += 1;
                if a.read(0x804) & 2 != 0 {
                    break;
                }
                assert!(i < 10 * FIFO_SIZE, "the chime loop never ends");
            }
            for _ in 0..200 {
                a.tick(per_sample());
            }
            out.extend(a.take_samples());
        }
        assert!(out.iter().any(|s| s.0 > 8000) && out.iter().any(|s| s.0 < -8000));
        for _ in 0..FIFO_SIZE {
            a.tick(per_sample());
        }
        let s = a.take_samples();
        assert_eq!(s.last(), Some(&(0, 0)), "the chime ends in silence");
        // The beep: at each interrupt the driver tops A up by 512 bytes.
        let w0 = a.fifo_writes;
        let mut fed = 0;
        let mut loud = 0;
        for _ in 0..8000 {
            // The handler reads the status (which drops the line once A
            // is back above half) and tops up only while A is low.
            if a.irq() && a.read(0x804) & 1 != 0 && fed < 4096 {
                for _ in 0..512 {
                    a.write(0x000, wave(fed));
                    fed += 1;
                }
            }
            a.tick(per_sample());
            loud += a.take_samples().iter().filter(|s| s.0.abs() > 8000).count();
        }
        assert_eq!((fed, a.fifo_writes - w0), (4096, 4096), "no byte lost");
        assert!(loud > 4000, "the beep played ({loud} loud samples)");
        assert_eq!(a.fifo_len(0), 0);
        for _ in 0..100 {
            a.tick(per_sample());
        }
        assert!(
            a.take_samples().iter().all(|&s| s == (0, 0)),
            "then silence"
        );
        assert!(
            a.irq(),
            "the line stays up while A is empty: the driver masks it"
        );
        // A beep cut off by a restart: the reset line empties the chip.
        for _ in 0..800 {
            a.write(0x000, 0xE0);
        }
        a.reset();
        assert_eq!((a.kind(), a.read(0x800)), (AscKind::V8, V8_VERSION));
        assert_eq!((a.fifo_len(0), a.read(0x804), a.read(0x801)), (0, 2, 1));
        assert!(!a.irq());
        a.tick(per_sample());
        assert_eq!(a.take_samples(), vec![(0, 0)]);
    }

    #[test]
    fn the_original_asc_still_reads_version_0_and_clears_its_status_on_read() {
        let mut a = Asc::new(HZ);
        assert_eq!(a.read(0x800), 0);
        a.write(0x801, 2);
        assert_eq!(a.read(0x801), 2);
        assert_eq!(a.read(0xF09), 0);
    }
}
