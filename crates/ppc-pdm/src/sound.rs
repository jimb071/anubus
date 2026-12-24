//! The PDM's sound: AMIC's sound cell at `+0x14000` with an AWACS codec
//! behind it (`mac_devices::screamer::Screamer::awacs`, the model the 8500
//! uses). The codec's registers are written three bytes at a time
//! (`+0x14000-2`: the address in the first two, twelve data bits in the
//! last two; the word goes to the codec when the first byte is written
//! again with bit 7 set, after the other two)
//! and its status read at `+0x14004-6`. Output plays from two buffers in
//! RAM, at AMIC's DMA base plus `0x10000` and `0x12000`, each as many
//! 16-bit stereo frames as the size register (`+0x14008-9`) says: AMIC
//! plays one, flags it drained in the output DMA register (`+0x14018`;
//! `IF0` `0x40` and `IF1` `0x80`, with their enables `0x04` and `0x08`)
//! and goes on with the other. The output control (`+0x14010`) starts
//! it (bit 0) and picks the rate (bits 1-2: 22,050, 29,400 or 44,100 Hz);
//! cleared, playback stops after buffer 1. The phase register
//! (`+0x1400C-E`) gives the offset reached in the buffer, shifted left by
//! six. A flag with its enable raises AMIC's DMA interrupt (bit 1 of
//! `DMA_IFR_1`). See docs/power-mac-pdm.md, "Sound".

use mac_devices::screamer::{control, reg, status, Screamer};

use crate::PdmBus;

/// The sound cell's registers, from AMIC's base.
pub const SND_CTRL: u32 = 0x1_4000;
pub const SND_STAT: u32 = 0x1_4004;
pub const BUF_SIZE: u32 = 0x1_4008;
pub const PHASE: u32 = 0x1_400C;
pub const OUT_CTRL: u32 = 0x1_4010;
pub const IN_CTRL: u32 = 0x1_4011;
pub const IN_DMA: u32 = 0x1_4014;
pub const OUT_DMA: u32 = 0x1_4018;

/// The two output buffers, from AMIC's DMA base.
pub const BUF0: u32 = 0x1_0000;
pub const BUF1: u32 = 0x1_2000;

/// The output DMA register's flags (buffer 1 and 0 drained).
pub const IF1: u8 = 0x80;
pub const IF0: u8 = 0x40;

/// The rates bits 1-2 of the output control select.
pub const RATES: [u32; 3] = [22_050, 29_400, 44_100];

/// The codec and AMIC's output channel.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Sound {
    pub awacs: Screamer,
    /// The codec word being written.
    ctrl: [u8; 3],
    /// Frames in each buffer.
    pub buf_frames: u16,
    pub out_ctrl: u8,
    pub in_ctrl: u8,
    /// The output DMA register: flags (bits 4-7) and enables (1-3).
    pub dma_ctrl: u8,
    pub in_dma: u8,
    /// Playing: which buffer, how far into it (bytes).
    pub playing: bool,
    pub buf: u8,
    pub pos: u32,
    /// Buffers played (diagnostics).
    pub buffers: u64,
}

impl Sound {
    pub fn new() -> Sound {
        Sound {
            awacs: Screamer::awacs(),
            ..Sound::default()
        }
    }

    /// The output interrupt: a flag with its enable.
    pub fn irq(&self) -> bool {
        (self.dma_ctrl >> 4) & self.dma_ctrl & 0x0E != 0
    }

    /// The rate the output control selects.
    pub fn rate(&self) -> u32 {
        RATES[usize::from((self.out_ctrl >> 1) & 3).min(2)]
    }
}

impl PdmBus {
    pub(crate) fn sound_read8(&mut self, off: u32) -> Option<u8> {
        let s = &self.sound;
        Some(match off {
            SND_CTRL..=0x1_4002 => s.ctrl[(off & 3) as usize],
            SND_STAT..=0x1_4006 => {
                let v = s.awacs.read(reg::CODEC_STATUS) & !status::VALID;
                (v >> (8 * (2 - (off & 3)))) as u8
            }
            0x1_4008 => (s.buf_frames >> 8) as u8,
            0x1_4009 => s.buf_frames as u8,
            PHASE..=0x1_400E => ((s.pos << 6) >> (8 * (2 - (off & 3)))) as u8,
            OUT_CTRL => s.out_ctrl,
            IN_CTRL => s.in_ctrl,
            IN_DMA => s.in_dma,
            OUT_DMA => s.dma_ctrl,
            _ => return None,
        })
    }

    pub(crate) fn sound_write8(&mut self, off: u32, v: u8) -> bool {
        let s = &mut self.sound;
        match off {
            SND_CTRL..=0x1_4002 => {
                s.ctrl[(off & 3) as usize] = v;
                // The word goes to the codec when the first byte is written
                // with bit 7 set, after the other two (the ROM writes
                // `0x40`, the data, `0xC0`, then `0x40` again).
                if off == SND_CTRL && v & 0x80 != 0 {
                    let addr = u32::from(v & 0x3F) << 4 | u32::from(s.ctrl[1] >> 4);
                    let data = u32::from(s.ctrl[1] & 0xF) << 8 | u32::from(s.ctrl[2]);
                    s.awacs.write(reg::CODEC_CONTROL, addr << 12 | data);
                }
            }
            0x1_4008 => s.buf_frames = (s.buf_frames & 0xFF) | u16::from(v) << 8,
            0x1_4009 => s.buf_frames = (s.buf_frames & 0xFF00) | u16::from(v),
            OUT_CTRL => {
                if v & 1 != 0 && s.out_ctrl & 1 == 0 {
                    s.playing = true;
                    s.buf = 0;
                    s.pos = 0;
                }
                s.out_ctrl = v;
                // The codec's rate field: 44,100, 29,400, 22,050 Hz are 0-2.
                let code = match s.rate() {
                    44_100 => 0,
                    29_400 => 1,
                    _ => 2,
                };
                s.awacs
                    .write(reg::SOUND_CONTROL, code << control::RATE_SHIFT);
            }
            IN_CTRL => s.in_ctrl = v,
            IN_DMA => s.in_dma = v,
            OUT_DMA => {
                s.dma_ctrl &= !(v & 0xF0);
                s.dma_ctrl = (s.dma_ctrl & 0xF1) | (v & 0x0E);
                self.update_dma_irq();
            }
            _ => return false,
        }
        true
    }

    /// AMIC's DMA interrupt from the sound output's.
    pub(crate) fn update_dma_irq(&mut self) {
        let level = self.sound.irq();
        if level {
            self.dma_ifr1 |= 0x02;
        } else {
            self.dma_ifr1 &= !0x02;
        }
        let any = self.dma_ifr0 | self.dma_ifr1 != 0;
        self.set_cpu_int(crate::cpu_int::DMA, any);
    }

    /// Time for the codec: it takes what its rate allows from the buffer
    /// playing.
    pub(crate) fn advance_sound(&mut self, cycles: u32) {
        let playing = self.sound.playing;
        if !self.sound.awacs.advance(cycles, playing, false) || !playing {
            return;
        }
        let len = u32::from(self.sound.buf_frames) * 4;
        if len == 0 {
            return;
        }
        let mut chunk = [0u8; 256];
        loop {
            let s = &mut self.sound;
            if s.pos >= len {
                s.dma_ctrl |= if s.buf == 0 { IF0 } else { IF1 };
                s.buffers += 1;
                let stop = s.buf == 1 && s.out_ctrl & 1 == 0;
                s.pos = 0;
                s.buf ^= 1;
                if stop {
                    s.playing = false;
                }
                self.update_dma_irq();
                if !self.sound.playing {
                    return;
                }
                continue;
            }
            let layout = self.model.sockets();
            let s = &mut self.sound;
            let base = (self.dma_base & 0xFFFC_0000) + if s.buf == 0 { BUF0 } else { BUF1 };
            let n = ((len - s.pos) as usize).min(chunk.len());
            let at = base + s.pos;
            for (k, b) in chunk[..n].iter_mut().enumerate() {
                *b = layout
                    .ram_index(&self.sockets, at + k as u32)
                    .and_then(|i| self.ram.get(i).copied())
                    .unwrap_or(0);
            }
            let took = mac_devices::dbdma::DmaDevice::dma_write(&mut s.awacs.output(), &chunk[..n]);
            s.pos += took as u32;
            if took < n {
                return;
            }
        }
    }
}
