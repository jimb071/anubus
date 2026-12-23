//! The Beige G3's sound: Heathrow's DAVBus cell at `+0x14000` with the
//! Screamer codec (an AWACS successor, Mac OS sound hardware type `'awgc'`)
//! behind it, fed by two DBDMA channels (output `+0x8800`, input `+0x8900`).
//! The Power Macintosh 8500's Grand Central has the same cell with the
//! AWACS itself ([`Screamer::awacs`]: revision 2 in `CODEC_STATUS`), at the
//! same offsets and with its channels at the same places.
//!
//! Registers (little-endian 32-bit words, 16 bytes apart):
//!
//! | Offset | Register |
//! |---|---|
//! | `0x00` | `SOUND_CONTROL`: input subframe select (bits 3-0), output subframe select (7-4), sample rate (10-8), control error (11) and port change (12) flags (written as ones to clear), their interrupt enables (13, 14), status subframe select (16-15) |
//! | `0x10` | `CODEC_CONTROL`: data (bits 11-0), register address (21-12), subframe (23-22), busy (24: set by the write, clear when the codec has taken it; here at once) |
//! | `0x20` | `CODEC_STATUS`: input sense (bits 3-0), manufacturer (11-8), revision (15-12), error code (19-16), overflow right/left (20, 21), valid (22), extended (23) |
//! | `0x30` | `CLIP_COUNT` |
//! | `0x40` | `BYTE_SWAP`: bit 0 set = the DMA stream is little-endian |
//! | `0x50` | `FRAME_COUNT`: sample frames played (24 bits) |
//!
//! The Mac OS's GCAwacs plug-in reads `CODEC_STATUS` before anything else
//! and gives up unless the revision is 2 (AWACS) or 3 (Screamer); the valid
//! bit must be set as well.
//!
//! Codec registers (written through `CODEC_CONTROL`, 12 data bits each):
//! 0 input select and gain, 1 mutes and loop-through (bit 7 = speaker mute,
//! bit 9 = headphone mute), 2 headphone attenuation (left in bits 9-6, right
//! in 3-0; 1.5 dB a step), 4 speaker attenuation (same layout), 5-7 the
//! Screamer's own.
//!
//! The DMA stream is 16-bit stereo frames (left, right). The codec takes
//! them at its sample rate in device time ([`Screamer::advance`] hands out
//! the credit), applies the attenuation and resamples to 44,100 Hz stereo
//! for the host ([`Screamer::drain`]). While the output channel is stopped
//! the host stream goes on as silence, so it is one continuous stream in
//! device time: 735 frames in every sixtieth of a second.

use crate::dbdma::DmaDevice;

/// Where a DBDMA program's LOAD_QUAD/STORE_QUAD commands address the cell's
/// registers: the sound cell (`+0x14000`) of Heathrow at `0xF300_0000`.
pub const HEATHROW_SOUND: u32 = 0xF301_4000;

/// Register offsets within the cell.
pub mod reg {
    pub const SOUND_CONTROL: u32 = 0x00;
    pub const CODEC_CONTROL: u32 = 0x10;
    pub const CODEC_STATUS: u32 = 0x20;
    pub const CLIP_COUNT: u32 = 0x30;
    pub const BYTE_SWAP: u32 = 0x40;
    pub const FRAME_COUNT: u32 = 0x50;
}

/// `SOUND_CONTROL` bits.
pub mod control {
    pub const RATE_SHIFT: u32 = 8;
    pub const RATE_MASK: u32 = 7 << RATE_SHIFT;
    pub const CONTROL_ERROR: u32 = 0x0800;
    pub const PORT_CHANGE: u32 = 0x1000;
}

/// `CODEC_CONTROL` bits.
pub mod codec {
    pub const DATA: u32 = 0x0000_0FFF;
    pub const ADDR_SHIFT: u32 = 12;
    pub const BUSY: u32 = 0x0100_0000;
    /// Register 1.
    pub const SPEAKER_MUTE: u16 = 0x080;
    pub const HEADPHONE_MUTE: u16 = 0x200;
}

/// `CODEC_STATUS` bits.
pub mod status {
    pub const VALID: u32 = 0x0040_0000;
    /// Crystal Semiconductor.
    pub const MANUFACTURER: u32 = 1 << 8;
    /// Revision 3 is the Screamer (2 is the plain AWACS).
    pub const REVISION_SCREAMER: u32 = 3 << 12;
    pub const REVISION_AWACS: u32 = 2 << 12;
}

/// The sample rates `SOUND_CONTROL` bits 10-8 select.
pub const RATES: [u32; 8] = [44_100, 29_400, 22_050, 17_640, 14_700, 11_025, 8_820, 7_350];

/// The rate of the stream [`Screamer::drain`] returns.
pub const HOST_RATE: u32 = 44_100;

/// Device cycles in a second (the 7.8336 MHz the bus counts in).
const CYCLES_PER_SECOND: u64 = 7_833_600;

/// At most this many bytes of credit build up (a stalled channel does not
/// play a burst afterwards): 1024 frames.
const MAX_CREDIT: u32 = 4096;

/// Host frames kept when nothing drains them (two seconds).
const MAX_HOST_FRAMES: usize = 2 * HOST_RATE as usize;

/// The DAVBus cell and the codec.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Screamer {
    control: u32,
    codec_control: u32,
    /// The codec's registers by address.
    pub regs: [u16; 8],
    clip_count: u32,
    byte_swap: u32,
    frame_count: u32,
    /// Input sense lines (`CODEC_STATUS` bits 3-0).
    pub sense: u8,
    /// Bytes the output channel may deliver now, and the fraction of a
    /// frame's time left over.
    out_credit: u32,
    out_accum: u64,
    /// The same for the input channel (it records silence).
    in_credit: u32,
    in_accum: u64,
    /// The fraction of a host frame's time left over while the output
    /// channel is stopped (the host stream is silence then).
    idle_accum: u64,
    /// Bytes of a frame the channel has delivered only in part.
    partial: Vec<u8>,
    /// The frame before the current one and the position of the next host
    /// frame between the two, in 1/44,100 of an input frame.
    prev: [i16; 2],
    phase: u32,
    /// What the host has not collected yet: 44,100 Hz, left and right.
    #[serde(skip)]
    pcm: Vec<i16>,
    /// Frames the output channel delivered, and writes to `CODEC_CONTROL`
    /// (diagnostics).
    pub frames_played: u64,
    pub codec_writes: u64,
    /// Where DBDMA quad commands reach the cell: `None` is Heathrow's
    /// [`HEATHROW_SOUND`]; the Sawtooth G4 sets KeyLargo's (`0x8001_4000`
    /// once Open Firmware has placed KeyLargo).
    #[serde(default)]
    pub quad_base: Option<u32>,
    /// The codec is a Burgundy (the Blue and White G3's), whose registers
    /// are up to four bytes wide and are read back through `CODEC_STATUS`
    /// ([`burgundy`]).
    #[serde(default)]
    pub burgundy: bool,
    /// The Burgundy's registers: four bytes each, by address.
    #[serde(default)]
    burgundy_regs: Vec<u8>,
    /// The byte the last Burgundy read command fetched, and how far its
    /// answer has got: 2 after the command (the next status read shows
    /// [`burgundy::EXTEND`]), 1 after that read (the following one shows
    /// it clear, with the byte).
    #[serde(default)]
    burgundy_byte: u8,
    #[serde(default)]
    burgundy_phase: std::cell::Cell<u8>,
    /// The codec is the AWACS (the Power Macintosh 8500's), Screamer's
    /// predecessor: the same registers as far as the Mac OS uses them,
    /// revision 2 in `CODEC_STATUS`.
    #[serde(default)]
    pub awacs: bool,
}

/// The Burgundy codec's `CODEC_CONTROL` commands and its answer in
/// `CODEC_STATUS`. A command names a register (bits 19-12) and one of its
/// four bytes (bits 9-8); a write carries the byte in bits 7-0. After a
/// read command `CODEC_STATUS` shows `EXTEND` set and then clear, and then
/// holds the byte in bits 11-4. This is how the Blue and White G3's boot
/// ROM (`FFF854AC`) and Linux's `burgundy.c` read it.
pub mod burgundy {
    pub const WRITE: u32 = 0x0020_0000;
    pub const READ: u32 = 0x0010_0000;
    pub const REG_SHIFT: u32 = 12;
    pub const BYTE_SHIFT: u32 = 8;
    pub const EXTEND: u32 = 0x0080_0000;
    pub const DATA_SHIFT: u32 = 4;

    /// The master volume: the left channel's in bytes 0 and 2, the
    /// right's in 1 and 3; 0 is silent. Mac OS 9.2.2 writes `$FE` to all
    /// four, `$FF` with its volume slider at the top, and 0 when muted or
    /// with the slider at the bottom.
    pub const MASTER_VOLUME: u8 = 0x30;
    /// The outputs' attenuators (the speaker, line out, the headphones,
    /// the mono output), one byte each: the left channel's attenuation in
    /// the low four bits, the right's in the high four, 1.5 dB a step.
    /// Mac OS 9.2.2 sets all four from its volume slider: 0 at the top,
    /// `$AA` in the middle, `$FF` at the bottom.
    pub const ATTENUATORS: [u8; 4] = [0x62, 0x63, 0x64, 0x65];
}

impl Screamer {
    pub fn new() -> Screamer {
        Screamer::default()
    }

    /// The cell with an AWACS codec (Grand Central's).
    pub fn awacs() -> Screamer {
        Screamer {
            awacs: true,
            ..Screamer::default()
        }
    }

    /// The cell with a Burgundy codec.
    pub fn burgundy() -> Screamer {
        // The master volume starts full (an assumption about the chip:
        // nothing here has shown its reset value; Open Firmware plays the
        // start-up chime without having written it).
        let mut regs = vec![0; 0x400];
        let at = usize::from(burgundy::MASTER_VOLUME) * 4;
        regs[at..at + 4].fill(0xFF);
        Screamer {
            burgundy: true,
            burgundy_regs: regs,
            ..Screamer::default()
        }
    }

    /// One byte of a Burgundy register.
    pub fn burgundy_reg(&self, reg: u8, byte: u8) -> u8 {
        let at = usize::from(reg) * 4 + usize::from(byte & 3);
        self.burgundy_regs.get(at).copied().unwrap_or(0)
    }

    /// The sample rate `SOUND_CONTROL` selects.
    pub fn rate(&self) -> u32 {
        RATES[((self.control & control::RATE_MASK) >> control::RATE_SHIFT) as usize]
    }

    /// True when the DMA stream is little-endian.
    pub fn little_endian(&self) -> bool {
        self.byte_swap & 1 != 0
    }

    /// The output gain for the left and right channel, 0 (silent) to 32768
    /// (unattenuated): the louder of the speaker and the headphone output,
    /// leaving out a muted one. On a Burgundy, the master volume (taken as
    /// linear) times the least attenuated of the four outputs.
    pub fn gain(&self) -> [u32; 2] {
        // 1.5 dB a step: 32768 * 10^(-1.5 n / 20).
        const STEPS: [u32; 16] = [
            32768, 27571, 23198, 19519, 16423, 13818, 11627, 9783, 8231, 6926, 5827, 4903, 4125,
            3471, 2920, 2457,
        ];
        if self.burgundy {
            let channel = |c: u8| {
                let master = u32::from(self.burgundy_reg(burgundy::MASTER_VOLUME, c));
                let step = burgundy::ATTENUATORS
                    .iter()
                    .map(|&r| self.burgundy_reg(r, 0) >> (4 * c) & 15)
                    .min()
                    .unwrap_or(0);
                // 255 is full volume.
                STEPS[usize::from(step)] * (master + u32::from(master > 0)) / 256
            };
            return [channel(0), channel(1)];
        }
        let one = |atten: u16, muted: bool| {
            if muted {
                [0, 0]
            } else {
                [
                    STEPS[usize::from((atten >> 6) & 15)],
                    STEPS[usize::from(atten & 15)],
                ]
            }
        };
        let head = one(self.regs[2], self.regs[1] & codec::HEADPHONE_MUTE != 0);
        let speaker = one(self.regs[4], self.regs[1] & codec::SPEAKER_MUTE != 0);
        [head[0].max(speaker[0]), head[1].max(speaker[1])]
    }

    /// Read a register (its value; the bus byte-swaps it).
    pub fn read(&self, off: u32) -> u32 {
        match off & 0xFF0 {
            reg::SOUND_CONTROL => self.control,
            // The codec takes a command at once: never busy.
            reg::CODEC_CONTROL => self.codec_control & !codec::BUSY,
            reg::CODEC_STATUS if self.burgundy => {
                let sense = u32::from(self.sense & 15);
                match self.burgundy_phase.get() {
                    2 => {
                        self.burgundy_phase.set(1);
                        burgundy::EXTEND | sense
                    }
                    _ => {
                        self.burgundy_phase.set(0);
                        u32::from(self.burgundy_byte) << burgundy::DATA_SHIFT | sense
                    }
                }
            }
            reg::CODEC_STATUS => {
                let revision = if self.awacs {
                    status::REVISION_AWACS
                } else {
                    status::REVISION_SCREAMER
                };
                status::VALID | revision | status::MANUFACTURER | u32::from(self.sense & 15)
            }
            reg::CLIP_COUNT => self.clip_count,
            reg::BYTE_SWAP => self.byte_swap,
            reg::FRAME_COUNT => self.frame_count & 0x00FF_FFFF,
            _ => 0,
        }
    }

    /// Write a register.
    pub fn write(&mut self, off: u32, v: u32) {
        match off & 0xFF0 {
            reg::SOUND_CONTROL => {
                // The two flags are cleared by writing ones; nothing here
                // raises them.
                let v = v & !(control::CONTROL_ERROR | control::PORT_CHANGE);
                if (v ^ self.control) & control::RATE_MASK != 0 {
                    // Another rate: the time owed at the old one is dropped.
                    self.out_accum = 0;
                    self.in_accum = 0;
                }
                self.control = v;
            }
            reg::CODEC_CONTROL if self.burgundy => {
                self.codec_control = v;
                self.codec_writes += 1;
                let at = ((v >> burgundy::REG_SHIFT) & 0xFF) as usize * 4
                    + ((v >> burgundy::BYTE_SHIFT) & 3) as usize;
                if v & burgundy::WRITE != 0 {
                    if let Some(b) = self.burgundy_regs.get_mut(at) {
                        *b = v as u8;
                    }
                } else if v & burgundy::READ != 0 {
                    self.burgundy_byte = self.burgundy_regs.get(at).copied().unwrap_or(0);
                    self.burgundy_phase.set(2);
                }
            }
            reg::CODEC_CONTROL => {
                self.codec_control = v;
                self.codec_writes += 1;
                let addr = (v >> codec::ADDR_SHIFT) & 0x3FF;
                if let Some(r) = self.regs.get_mut(addr as usize) {
                    *r = (v & codec::DATA) as u16;
                }
            }
            reg::CLIP_COUNT => self.clip_count = v,
            reg::BYTE_SWAP => self.byte_swap = v,
            reg::FRAME_COUNT => self.frame_count = v,
            _ => {}
        }
    }

    /// Time passes: `cycles` device cycles. A running channel earns the
    /// bytes its rate allows; a stopped one keeps nothing. Returns true
    /// when a channel has a frame's worth of credit (the bus then runs it).
    pub fn advance(&mut self, cycles: u32, out_running: bool, in_running: bool) -> bool {
        let rate = u64::from(self.rate());
        let earn = |running: bool, accum: &mut u64, credit: &mut u32| {
            if !running {
                *accum = 0;
                *credit = 0;
                return false;
            }
            *accum += u64::from(cycles) * rate;
            let frames = (*accum / CYCLES_PER_SECOND) as u32;
            *accum %= CYCLES_PER_SECOND;
            *credit = (*credit + frames * 4).min(MAX_CREDIT);
            *credit >= 4
        };
        let out = earn(out_running, &mut self.out_accum, &mut self.out_credit);
        let inp = earn(in_running, &mut self.in_accum, &mut self.in_credit);
        if out_running {
            self.idle_accum = 0;
        } else {
            // Nothing plays: the host hears silence, frame for frame.
            self.partial.clear();
            self.prev = [0; 2];
            self.phase = 0;
            self.idle_accum += u64::from(cycles) * u64::from(HOST_RATE);
            let frames = (self.idle_accum / CYCLES_PER_SECOND) as usize;
            self.idle_accum %= CYCLES_PER_SECOND;
            self.pcm.resize(self.pcm.len() + 2 * frames, 0);
            self.trim_pcm();
        }
        out | inp
    }

    /// One frame from the DMA stream: attenuate, resample to the host rate.
    fn play(&mut self, frame: [u8; 4]) {
        let sample = |b: [u8; 2]| {
            if self.little_endian() {
                i16::from_le_bytes(b)
            } else {
                i16::from_be_bytes(b)
            }
        };
        let gain = self.gain();
        let scale = |s: i16, g: u32| ((i32::from(s) * g as i32) >> 15) as i16;
        let cur = [
            scale(sample([frame[0], frame[1]]), gain[0]),
            scale(sample([frame[2], frame[3]]), gain[1]),
        ];
        let rate = self.rate();
        while self.phase < HOST_RATE {
            for (a, b) in self.prev.iter().zip(&cur) {
                let (a, b) = (i64::from(*a), i64::from(*b));
                let v = a + (b - a) * i64::from(self.phase) / i64::from(HOST_RATE);
                self.pcm.push(v as i16);
            }
            self.phase += rate;
        }
        self.phase -= HOST_RATE;
        self.prev = cur;
        self.frames_played += 1;
        self.frame_count = self.frame_count.wrapping_add(1);
        self.trim_pcm();
    }

    /// Nobody is listening: keep the newest two seconds. The buffer is cut
    /// back only once it holds twice that, so the samples are moved once
    /// per two seconds of sound instead of at every update (that move was
    /// a sixth of the machine's time when nothing drained the sound).
    fn trim_pcm(&mut self) {
        if self.pcm.len() > 4 * MAX_HOST_FRAMES {
            let drop = self.pcm.len() - 2 * MAX_HOST_FRAMES;
            self.pcm.drain(..drop);
        }
    }

    /// The cell's register at a bus address, for a DBDMA quad command (the
    /// Mac OS sound program stamps its buffers with `FRAME_COUNT`).
    fn register_at(&self, address: u32, len: usize) -> Option<u32> {
        let off = address.checked_sub(self.quad_base.unwrap_or(HEATHROW_SOUND))?;
        (off < 0x1000 && len == 4).then_some(off)
    }

    fn quad_read(&mut self, address: u32, len: usize) -> Option<u32> {
        self.register_at(address, len).map(|off| self.read(off))
    }

    fn quad_write(&mut self, address: u32, len: usize, value: u32) -> bool {
        match self.register_at(address, len) {
            Some(off) => {
                self.write(off, value);
                true
            }
            None => false,
        }
    }

    /// Move what was played since the last call to `out`: 44,100 Hz, 16-bit,
    /// interleaved left and right.
    pub fn drain(&mut self, out: &mut Vec<i16>) {
        // At most the newest two seconds (the buffer may hold up to four
        // between trims).
        let keep = self.pcm.len().min(2 * MAX_HOST_FRAMES);
        out.extend_from_slice(&self.pcm[self.pcm.len() - keep..]);
        self.pcm.clear();
    }

    /// Host frames waiting to be drained (at most two seconds' worth).
    pub fn pending_frames(&self) -> usize {
        self.pcm.len().min(2 * MAX_HOST_FRAMES) / 2
    }

    /// The device end of the output DBDMA channel.
    pub fn output(&mut self) -> Output<'_> {
        Output(self)
    }

    /// The device end of the input DBDMA channel.
    pub fn input(&mut self) -> Input<'_> {
        Input(self)
    }
}

/// The codec taking the output channel's bytes at its sample rate.
pub struct Output<'a>(&'a mut Screamer);

impl DmaDevice for Output<'_> {
    fn dma_read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }

    fn dma_write(&mut self, buf: &[u8]) -> usize {
        let s = &mut *self.0;
        let n = buf.len().min(s.out_credit as usize);
        s.out_credit -= n as u32;
        for &b in &buf[..n] {
            s.partial.push(b);
            if s.partial.len() == 4 {
                let f = [s.partial[0], s.partial[1], s.partial[2], s.partial[3]];
                s.partial.clear();
                s.play(f);
            }
        }
        n
    }

    /// A stream has no end: a descriptor waits for the codec.
    fn dma_done(&self) -> bool {
        false
    }

    fn dma_start(&mut self) {
        self.0.partial.clear();
    }

    fn quad_read(&mut self, address: u32, len: usize) -> Option<u32> {
        self.0.quad_read(address, len)
    }

    fn quad_write(&mut self, address: u32, len: usize, value: u32) -> bool {
        self.0.quad_write(address, len, value)
    }
}

/// The codec giving the input channel silence at its sample rate.
pub struct Input<'a>(&'a mut Screamer);

impl DmaDevice for Input<'_> {
    fn dma_read(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.0.in_credit as usize);
        self.0.in_credit -= n as u32;
        buf[..n].fill(0);
        n
    }

    fn dma_write(&mut self, _buf: &[u8]) -> usize {
        0
    }

    fn dma_done(&self) -> bool {
        false
    }

    fn quad_read(&mut self, address: u32, len: usize) -> Option<u32> {
        self.0.quad_read(address, len)
    }

    fn quad_write(&mut self, address: u32, len: usize, value: u32) -> bool {
        self.0.quad_write(address, len, value)
    }
}

/// A channel's device for a register read (the cell has no status bits).
pub struct NoStatus;

impl DmaDevice for NoStatus {
    fn dma_read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }

    fn dma_write(&mut self, _buf: &[u8]) -> usize {
        0
    }

    fn dma_done(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Give the codec a second's worth of time in small steps and return
    /// how many bytes of credit it handed out (taking them as they come).
    fn bytes_in_a_second(s: &mut Screamer) -> u32 {
        let mut total = 0;
        let mut left = CYCLES_PER_SECOND;
        while left > 0 {
            let step = left.min(15) as u32;
            s.advance(step, true, false);
            total += std::mem::take(&mut s.out_credit);
            left -= u64::from(step);
        }
        total
    }

    #[test]
    fn an_awacs_reports_revision_2_and_otherwise_works_the_same() {
        let mut s = Screamer::awacs();
        let st = s.read(reg::CODEC_STATUS);
        assert_eq!((st >> 12) & 15, 2, "revision 2: AWACS");
        assert_eq!((st >> 8) & 15, 1, "manufacturer");
        assert_ne!(st & status::VALID, 0);
        s.write(reg::CODEC_CONTROL, codec::BUSY | 0x4000 | 0x38E);
        assert_eq!(s.regs[4], 0x38E);
        assert_eq!(s.read(reg::CODEC_CONTROL) & codec::BUSY, 0);
        // The flag survives a save (the state is serde).
        let back: Screamer = postcard::from_bytes(&postcard::to_stdvec(&s).unwrap()).unwrap();
        assert!(back.awacs);
        assert_eq!((back.read(reg::CODEC_STATUS) >> 12) & 15, 2);
    }

    #[test]
    fn the_status_register_identifies_a_screamer_and_commands_are_never_busy() {
        let mut s = Screamer::new();
        let st = s.read(reg::CODEC_STATUS);
        assert_eq!(
            (st >> 12) & 15,
            3,
            "revision 3: what the Mac OS takes for 'awgc'"
        );
        assert_eq!((st >> 8) & 15, 1, "manufacturer");
        assert_ne!(st & status::VALID, 0);
        assert_eq!(st & 15, 0, "nothing plugged in");
        s.sense = 8;
        assert_eq!(s.read(reg::CODEC_STATUS) & 15, 8);
        // A command is written with the busy bit; it reads back clear.
        s.write(reg::CODEC_CONTROL, codec::BUSY | 0x4000 | 0x145);
        assert_eq!(s.read(reg::CODEC_CONTROL) & codec::BUSY, 0);
        assert_eq!(s.read(reg::CODEC_CONTROL) & 0xFFFF, 0x4145);
        assert_eq!(s.regs[4], 0x145);
        assert_eq!(s.codec_writes, 1);
        // An address past the eight registers is ignored.
        s.write(reg::CODEC_CONTROL, codec::BUSY | 0x9000 | 0x7FF);
        assert_eq!(s.regs, [0, 0, 0, 0, 0x145, 0, 0, 0]);
        // The other registers hold what is written.
        s.write(reg::CLIP_COUNT, 7);
        s.write(reg::BYTE_SWAP, 1);
        s.write(reg::FRAME_COUNT, 0x0123_4567);
        assert_eq!(s.read(reg::CLIP_COUNT), 7);
        assert_eq!(s.read(reg::BYTE_SWAP), 1);
        assert_eq!(s.read(reg::FRAME_COUNT), 0x23_4567, "24 bits");
        assert_eq!(s.read(0x60), 0);
    }

    #[test]
    fn sound_control_selects_the_rate_and_clears_its_flags() {
        let mut s = Screamer::new();
        assert_eq!(s.rate(), 44_100);
        for (code, hz) in RATES.iter().enumerate() {
            s.write(reg::SOUND_CONTROL, (code as u32) << 8 | 0x11);
            assert_eq!(s.rate(), *hz);
            assert_eq!(s.read(reg::SOUND_CONTROL) & 0xFF, 0x11, "subframes kept");
        }
        // Writing ones to the error and port-change flags clears them.
        s.write(reg::SOUND_CONTROL, 0x1800 | 0x6000 | 2 << 8);
        assert_eq!(s.read(reg::SOUND_CONTROL), 0x6000 | 2 << 8);
        assert_eq!(s.rate(), 22_050);
    }

    #[test]
    fn the_codec_takes_its_rate_in_bytes_per_second() {
        for (code, hz) in [(0u32, 44_100u32), (2, 22_050), (5, 11_025)] {
            let mut s = Screamer::new();
            s.write(reg::SOUND_CONTROL, code << 8);
            let bytes = bytes_in_a_second(&mut s);
            assert_eq!(bytes, hz * 4, "{hz} Hz stereo 16-bit");
        }
        // A stopped channel earns nothing, and credit is capped.
        let mut s = Screamer::new();
        assert!(!s.advance(1_000_000, false, false));
        assert_eq!(s.out_credit, 0);
        s.pcm.clear();
        assert!(s.advance(7_833_600, true, true));
        assert_eq!(s.out_credit, MAX_CREDIT);
        assert_eq!(s.in_credit, MAX_CREDIT);
        s.advance(10, false, true);
        assert_eq!(s.out_credit, 0, "stopping drops the credit");
    }

    #[test]
    fn attenuation_and_mutes_decode_from_the_codec_registers() {
        let mut s = Screamer::new();
        assert_eq!(s.gain(), [32768, 32768]);
        let cmd = |s: &mut Screamer, addr: u32, data: u32| {
            s.write(reg::CODEC_CONTROL, codec::BUSY | addr << 12 | data);
        };
        // Speaker: left 4 steps (-6 dB), right 15 steps; headphones muted.
        cmd(&mut s, 4, 4 << 6 | 15);
        cmd(&mut s, 1, u32::from(codec::HEADPHONE_MUTE));
        assert_eq!(s.gain(), [16423, 2457]);
        // Headphones on at 1 step: the louder output is heard.
        cmd(&mut s, 1, 0);
        cmd(&mut s, 2, 1 << 6 | 1);
        assert_eq!(s.gain(), [27571, 27571]);
        // Both muted: silence.
        cmd(
            &mut s,
            1,
            u32::from(codec::HEADPHONE_MUTE | codec::SPEAKER_MUTE),
        );
        assert_eq!(s.gain(), [0, 0]);
    }

    #[test]
    fn byte_swap_chooses_the_sample_byte_order() {
        // 0x1234 left, 0xFF00 (-256) right, big-endian.
        let be = [0x12, 0x34, 0xFF, 0x00];
        let play = |swap: u32, frame: [u8; 4]| {
            let mut s = Screamer::new();
            s.write(reg::BYTE_SWAP, swap);
            s.out_credit = 8;
            assert_eq!(s.output().dma_write(&frame), 4);
            assert_eq!(s.output().dma_write(&frame), 4);
            let mut out = Vec::new();
            s.drain(&mut out);
            // The first host frame is the silence before; then the sample.
            (out[2], out[3])
        };
        assert_eq!(play(0, be), (0x1234, -256));
        assert_eq!(play(1, [0x34, 0x12, 0x00, 0xFF]), (0x1234, -256));
        assert_eq!(play(1, be), (0x3412, 0x00FF), "the same bytes, swapped");
    }

    #[test]
    fn lower_rates_are_resampled_to_the_host_rate() {
        // 22,050 Hz: two host frames for each codec frame, interpolated.
        let mut s = Screamer::new();
        s.write(reg::SOUND_CONTROL, 2 << 8);
        s.out_credit = 12;
        let frames: Vec<u8> = [1000i16, -1000, 2000, -2000, 3000, -3000]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        assert_eq!(s.output().dma_write(&frames), 12);
        assert_eq!(s.frames_played, 3);
        assert_eq!(s.read(reg::FRAME_COUNT), 3);
        let mut out = Vec::new();
        s.drain(&mut out);
        assert_eq!(
            out,
            [0, 0, 500, -500, 1000, -1000, 1500, -1500, 2000, -2000, 2500, -2500]
        );
        assert_eq!(s.pending_frames(), 0);
        // 11,025 Hz: four for each.
        let mut s = Screamer::new();
        s.write(reg::SOUND_CONTROL, 5 << 8);
        s.out_credit = 8;
        s.output().dma_write(&[0x10, 0, 0x10, 0, 0x10, 0, 0x10, 0]);
        assert_eq!(s.pending_frames(), 8);
        // A second of 44,100 Hz frames gives a second of host frames.
        let mut s = Screamer::new();
        let mut n = 0;
        for _ in 0..44_100 {
            s.out_credit = 4;
            n += s.output().dma_write(&[0, 1, 0, 1]);
        }
        assert_eq!(n, 44_100 * 4);
        assert_eq!(s.pending_frames(), 44_100);
    }

    #[test]
    fn a_stopped_channel_gives_the_host_silence_at_its_rate() {
        // A sixtieth of a second (a video frame, 130,560 device cycles) in
        // the bus's small steps: 735 host frames, whatever the codec rate.
        let mut s = Screamer::new();
        s.write(reg::SOUND_CONTROL, 5 << 8);
        for _ in 0..130_560 / 15 {
            s.advance(15, false, false);
        }
        assert_eq!(s.pending_frames(), 735);
        let mut out = vec![7i16];
        s.drain(&mut out);
        assert_eq!(out.len(), 1 + 2 * 735);
        assert!(out[1..].iter().all(|v| *v == 0));
        // While the channel runs the stream is what it plays, no padding.
        for _ in 0..1000 {
            s.advance(15, true, false);
        }
        assert_eq!(s.pending_frames(), 0);
    }

    #[test]
    fn a_frame_split_across_transfers_is_put_together_and_credit_limits_them() {
        let mut s = Screamer::new();
        s.out_credit = 6;
        assert_eq!(s.output().dma_write(&[0x01, 0x02, 0x03]), 3);
        assert_eq!(s.frames_played, 0);
        // Three more bytes of credit: the frame completes, two bytes wait.
        assert_eq!(s.output().dma_write(&[0x04, 0x05, 0x06, 0x07, 0x08]), 3);
        assert_eq!(s.frames_played, 1);
        assert_eq!(s.output().dma_write(&[0x07]), 0, "no credit left");
        assert!(!s.output().dma_done());
        // The input side records silence, as much as its credit allows.
        s.in_credit = 4;
        let mut buf = [0xEEu8; 8];
        assert_eq!(s.input().dma_read(&mut buf), 4);
        assert_eq!(buf, [0, 0, 0, 0, 0xEE, 0xEE, 0xEE, 0xEE]);
        // Unheard sound does not pile up for ever.
        let mut s = Screamer::new();
        for _ in 0..3 * HOST_RATE {
            s.out_credit = 4;
            s.output().dma_write(&[0, 0, 0, 0]);
        }
        assert_eq!(s.pending_frames(), MAX_HOST_FRAMES);
    }

    #[test]
    fn the_burgundys_volume_is_its_master_volume_and_its_attenuators() {
        let mut s = Screamer::burgundy();
        let set = |s: &mut Screamer, reg: u8, bytes: &[u8]| {
            for (k, b) in bytes.iter().enumerate() {
                s.write(
                    reg::CODEC_CONTROL,
                    burgundy::WRITE
                        | u32::from(reg) << burgundy::REG_SHIFT
                        | (k as u32) << burgundy::BYTE_SHIFT
                        | u32::from(*b),
                );
            }
        };
        // As the chip starts: full volume (the firmware's chime).
        assert_eq!(s.gain(), [32768, 32768]);
        // What Mac OS 9.2.2 writes with its slider in the middle: 15 dB
        // down on both channels.
        set(&mut s, burgundy::MASTER_VOLUME, &[0xFE; 4]);
        for r in burgundy::ATTENUATORS {
            set(&mut s, r, &[0xAA]);
        }
        let middle = s.gain();
        assert_eq!(middle[0], middle[1]);
        assert!((5700..5900).contains(&middle[0]), "{middle:?}");
        // The slider at the top.
        set(&mut s, burgundy::MASTER_VOLUME, &[0xFF; 4]);
        for r in burgundy::ATTENUATORS {
            set(&mut s, r, &[0]);
        }
        assert_eq!(s.gain(), [32768, 32768]);
        // One output less attenuated than the others is the one heard;
        // the low four bits are the left channel.
        set(&mut s, burgundy::ATTENUATORS[0], &[0xF4]);
        set(&mut s, burgundy::ATTENUATORS[1], &[0xFF]);
        set(&mut s, burgundy::ATTENUATORS[2], &[0xFF]);
        set(&mut s, burgundy::ATTENUATORS[3], &[0xFF]);
        assert_eq!(s.gain(), [16423, 2457]);
        // Muted: the master volume at zero (the right channel alone here).
        set(&mut s, burgundy::MASTER_VOLUME, &[0xFF, 0, 0xFF, 0]);
        assert_eq!(s.gain(), [16423, 0]);
    }

    #[test]
    fn a_burgundy_register_is_read_back_through_the_status_register() {
        let mut s = Screamer::burgundy();
        s.write(
            reg::CODEC_CONTROL,
            burgundy::WRITE | 0x18 << 12 | 1 << 8 | 0xA5,
        );
        assert_eq!(s.burgundy_reg(0x18, 1), 0xA5);
        assert_eq!(s.read(reg::CODEC_CONTROL) & codec::BUSY, 0);
        s.write(reg::CODEC_CONTROL, burgundy::READ | 0x18 << 12 | 1 << 8);
        assert_ne!(s.read(reg::CODEC_STATUS) & burgundy::EXTEND, 0);
        assert_eq!(s.read(reg::CODEC_STATUS) & burgundy::EXTEND, 0);
        assert_eq!(
            (s.read(reg::CODEC_STATUS) >> burgundy::DATA_SHIFT) & 0xFF,
            0xA5
        );
        // Another byte of the register is separate.
        s.write(reg::CODEC_CONTROL, burgundy::READ | 0x18 << 12);
        s.read(reg::CODEC_STATUS);
        assert_eq!(
            (s.read(reg::CODEC_STATUS) >> burgundy::DATA_SHIFT) & 0xFF,
            0
        );
    }
}
