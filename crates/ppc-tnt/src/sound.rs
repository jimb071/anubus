//! The 8500's sound: Grand Central's sound cell at `+0x14000` with the AWACS
//! codec behind it (`mac_devices::screamer::Screamer::awacs`, the model the
//! Beige G3's Screamer uses), fed by DBDMA channel 8 (output, `+0x8800`) and
//! channel 9 (input, `+0x8900`). The codec's interrupt is Grand Central
//! input 17 (nothing raises it), the channels' 8 and 9. See
//! docs/power-mac-8500.md, "Sound".

use mac_devices::dbdma::Channel;
use mac_devices::screamer::{NoStatus, Screamer};

use crate::{irq, TntBus, ROM_BASE};

/// The sound cell's registers.
pub const AWACS: u32 = 0x14000;
/// The output and input DBDMA channels.
pub const OUT_DMA: u32 = 0x8800;
pub const IN_DMA: u32 = 0x8900;

/// Device cycles a DMA channel's interrupt stays raised at most (a pulse,
/// about 130 us); the driver's acknowledgement ends it sooner
/// ([`TntBus::ack_sound`]).
const DMA_PULSE_CYCLES: u32 = 1024;

/// The codec and its two channels.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Sound {
    pub awacs: Screamer,
    pub out_dma: Channel,
    pub in_dma: Channel,
    /// Cycles left of each channel's interrupt pulse (output, input).
    out_line: u32,
    in_line: u32,
}

impl Sound {
    pub fn new() -> Sound {
        Sound {
            awacs: Screamer::awacs(),
            ..Sound::default()
        }
    }
}

impl TntBus {
    /// A register of the sound cell or of its channels (the value as the
    /// register holds it), if `off` is one.
    pub(crate) fn sound_read32(&mut self, off: u32) -> Option<u32> {
        let s = &self.sound;
        Some(match off {
            AWACS..=0x14FFF => s.awacs.read(off - AWACS),
            OUT_DMA..=0x88FF => s.out_dma.read(off & 0xFF, &NoStatus),
            IN_DMA..=0x89FF => s.in_dma.read(off & 0xFF, &NoStatus),
            _ => return None,
        })
    }

    pub(crate) fn sound_write32(&mut self, off: u32, v: u32) -> bool {
        let o = off & 0xFF;
        // RUN cleared: the channel's interrupt pulse goes away.
        let stop = o == 0 && v & 0x8000_0000 != 0 && v & 0x8000 == 0;
        let s = &mut self.sound;
        match off {
            AWACS..=0x14FFF => s.awacs.write(off - AWACS, v),
            OUT_DMA..=0x88FF => {
                if stop {
                    s.out_line = 0;
                }
                // The output channel reads the ROM too: the start-up
                // chime's descriptors and samples are there.
                let rom = Some((ROM_BASE, &self.rom[..]));
                s.out_dma
                    .write_rom(o, v, &mut self.ram, rom, &mut s.awacs.output());
            }
            IN_DMA..=0x89FF => {
                if stop {
                    s.in_line = 0;
                }
                s.in_dma.write(o, v, &mut self.ram, &mut s.awacs.input());
            }
            _ => return false,
        }
        self.pump_sound();
        true
    }

    /// Run both channels as far as the codec takes (or gives) bytes, and
    /// bring their interrupt lines up to date.
    pub(crate) fn pump_sound(&mut self) {
        let s = &mut self.sound;
        let rom = Some((ROM_BASE, &self.rom[..]));
        s.out_dma.run_rom(&mut self.ram, rom, &mut s.awacs.output());
        s.in_dma.run(&mut self.ram, &mut s.awacs.input());
        if std::mem::take(&mut s.out_dma.irq) {
            s.out_line = DMA_PULSE_CYCLES;
        }
        if std::mem::take(&mut s.in_dma.irq) {
            s.in_line = DMA_PULSE_CYCLES;
        }
        let (out, inp) = (s.out_line > 0, s.in_line > 0);
        self.set_irq(irq::SOUND_OUT_DMA, out);
        self.set_irq(irq::SOUND_IN_DMA, inp);
    }

    /// Grand Central's clear register was written with `bits` (without the
    /// clear-all bit 31): a channel's interrupt level stays up until its own
    /// bit is written there. In 68k interrupt mode System 7.5.3's
    /// nanokernel clears every event (bit 31) and then works out the 68k
    /// level from the level register, so the level has to outlast that; the
    /// sound driver then writes its channel's bit and the dispatcher reads
    /// the levels again, calling the driver once more while its level is
    /// up. Each call hands the codec a fresh half-buffer, so a level held
    /// past the driver's acknowledgement ran a beep out within a few
    /// milliseconds.
    pub(crate) fn ack_sound(&mut self, bits: u32) {
        let s = &mut self.sound;
        if bits & 1 << irq::SOUND_OUT_DMA != 0 {
            s.out_line = 0;
            self.set_irq(irq::SOUND_OUT_DMA, false);
        }
        let s = &mut self.sound;
        if bits & 1 << irq::SOUND_IN_DMA != 0 {
            s.in_line = 0;
            self.set_irq(irq::SOUND_IN_DMA, false);
        }
    }

    /// Time for the codec: it takes the output channel's frames (and fills
    /// the input channel's) at its sample rate.
    pub(crate) fn advance_sound(&mut self, cycles: u32) {
        let s = &mut self.sound;
        s.out_line = s.out_line.saturating_sub(cycles);
        s.in_line = s.in_line.saturating_sub(cycles);
        let (out, inp) = (s.out_dma.running(), s.in_dma.running());
        s.awacs.advance(cycles, out, inp);
        self.pump_sound();
    }

    /// RAM the input channel wrote since the last call (for the processor's
    /// instruction cache).
    pub(crate) fn take_sound_writes(&mut self) -> Vec<(u32, u32)> {
        let s = &mut self.sound;
        let mut out = std::mem::take(&mut s.out_dma.wrote);
        out.append(&mut s.in_dma.wrote);
        out
    }
}
