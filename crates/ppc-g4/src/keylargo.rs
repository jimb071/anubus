//! KeyLargo, the Core99 I/O controller (PCI `106B:0022`), offsets from its
//! base address register:
//!
//! - `0x00-0xFF`: feature control registers (`0x34-0x48`, little-endian
//!   words) and GPIOs (`0x50`/`0x54` levels, external-interrupt GPIOs
//!   `0x58-0x69`, plain GPIOs `0x6A-0x7F`; bit 1 is the input level, bit 0
//!   the output, bit 2 the output enable);
//! - `0x8000-0x8FFF`: DBDMA channels (`0x8800`/`0x8900` sound);
//! - `0x12000`/`0x13000`: the Z8530 SCC (as on Heathrow);
//! - `0x14000`: the Screamer sound cell (davbus);
//! - `0x18000`: an I2C cell ([`crate::i2c`]);
//! - `0x16000`: the VIA, register n at `0x200 * n`, with the PMU behind it;
//! - `0x40000`: the OpenPIC interrupt controller ([`crate::mpic`]).
//!
//! Word registers are little-endian (the processor uses `lwbrx`); the
//! values handed in and out here are as the processor's load sees them.

use crate::ata::{self, AtaCell};
use crate::i2c::Keywest;
use crate::mpic::Mpic;
use crate::pmu::Pmu;
use mac_devices::dbdma::{self, Channel};
use mac_devices::screamer::{self, Screamer};
use mac_devices::{Scc, Via6522};

pub const SIZE: usize = 0x8_0000;
pub const SOUND_BASE: u32 = 0x14000;
/// The serial ports' four DBDMA channels (0x100 apart), as on Heathrow.
pub const SCC_DMA_BASE: u32 = 0x8400;
pub const MPIC_BASE: u32 = 0x40000;

/// KeyLargo's timer (`timer@15000`, `keylargo-timer`): a free-running
/// 64-bit counter at `clock-frequency` 18.432 MHz, low word at `+0x38`,
/// high word at `+0x3C` (little-endian, writable). The Mac OS ROM's
/// trampoline zeroes it, lets the decrementer run down from `0xFFFFF` and
/// reads it back to learn the time-base frequency (code at RAM
/// `0x20FF2C`); a counter that stays at zero leaves the Time Manager at a
/// default of 2^30 Hz, so its 60.15 Hz heartbeat task (`Ticks`) runs 43
/// times too slowly.
pub const TIMER_HZ: u64 = 18_432_000;
pub const TIMER_LO: u32 = 0x15038;
pub const TIMER_HI: u32 = 0x1503C;
/// Device cycles per second.
const DEVICE_HZ: u64 = 7_833_600;

/// Device cycles the console line must be quiet before the next typed
/// byte is fed (Open Firmware echoes each one; as on the G3).
const SERIAL_QUIET_CYCLES: u32 = 6_000;

/// Device cycles a DBDMA interrupt pulse lasts (as on the G3).
pub const DMA_PULSE_CYCLES: u32 = 1024;

/// OpenPIC source numbers of KeyLargo's devices, from the `interrupts`
/// properties Open Firmware 4.2.8f1 gives the nodes (`escc/ch-a` 0x16,
/// its DMA 0x05/0x06; `via-pmu` 0x19; `davbus` 0x18, DMA 0x09/0x0A). The
/// firmware itself polls.
pub mod irq {
    pub const SCC_A: u32 = 0x16;
    pub const VIA: u32 = 0x19;
    // From the `davbus` node: codec 0x18, output DMA 0x09, input DMA 0x0A.
    pub const SOUND_OUT_DMA: u32 = 0x09;
    pub const SOUND_IN_DMA: u32 = 0x0A;
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct KeyLargo {
    /// Registers without a device model (FCRs, GPIOs, ...), raw bytes.
    pub regs: Vec<u8>,
    pub scc: Scc,
    pub via: Via6522,
    pub pmu: Pmu,
    pub screamer: Screamer,
    pub sound_dma: [Channel; 2],
    sound_dma_line: [u32; 2],
    /// The serial ports' four DBDMA channels at `SCC_DMA_BASE` (A
    /// transmit, A receive, B transmit, B receive), with no data behind
    /// them: LocalTalk on the serial port talks to no one. The Mac OS's
    /// LocalTalk driver flushes the receive channel when AppleTalk moves to
    /// Ethernet and waits for the flushed descriptor's status (with these
    /// as plain storage it waited for ever).
    pub scc_dma: [Channel; 4],
    pub mpic: Mpic,
    /// KeyLargo's I2C cell at `+0x18000`.
    pub i2c: Keywest,
    /// The ATA cells: `ata-4` (the hard disk, `hd`), `ata-3@20000` (`cd`,
    /// `zip`), `ata-3@21000` ([`crate::ata`]).
    pub ata: [AtaCell; 3],
    /// Bytes written to SCC channel A (Open Firmware's `ttya`).
    pub console: Vec<u8>,
    /// Bytes written to SCC channel B.
    pub console_b: Vec<u8>,
    /// Bytes still to type on channel A, fed one at a time once the guest
    /// has read the previous one and the line has been quiet.
    pub serial_in: std::collections::VecDeque<u8>,
    serial_outstanding: Option<u8>,
    serial_quiet: u32,
    /// The timer's count, and the device-cycle remainder (in units of
    /// 1/`DEVICE_HZ` timer ticks).
    pub timer: u64,
    timer_frac: u64,
    /// What drives each GPIO input from outside (`0x58`-`0x7F`): the
    /// external-interrupt GPIOs idle high (the programmer's button at
    /// `0x61` released), the plain ones low.
    #[serde(with = "crate::state::array")]
    pub gpio_input: [bool; GPIO_END - GPIO_FIRST],
}

/// The GPIO registers (one byte each).
const GPIO_FIRST: usize = 0x58;
const GPIO_END: usize = 0x80;
/// The programmer's button (external-interrupt GPIO 9): low while held.
pub const GPIO_PROGRAMMER_BUTTON: usize = 0x61;

impl KeyLargo {
    pub fn new() -> KeyLargo {
        let mut regs = vec![0; SIZE];
        // External-interrupt GPIOs: inputs idle high, so the programmer's
        // button (0x61) reads released.
        for r in &mut regs[0x58..0x6A] {
            *r = 0x02;
        }
        let mut gpio_input = [false; GPIO_END - GPIO_FIRST];
        gpio_input[..0x6A - GPIO_FIRST].fill(true);
        let mut via = Via6522::new();
        let pmu = Pmu::new();
        pmu.connect(&mut via);
        KeyLargo {
            regs,
            gpio_input,
            scc: Scc::new(),
            via,
            pmu,
            screamer: Screamer::new(),
            sound_dma: [Channel::new(), Channel::new()],
            sound_dma_line: [0; 2],
            scc_dma: Default::default(),
            mpic: Mpic::new(),
            i2c: Keywest::new(),
            ata: [AtaCell::new(), AtaCell::new(), AtaCell::new()],
            console: Vec::new(),
            console_b: Vec::new(),
            serial_in: std::collections::VecDeque::new(),
            serial_outstanding: None,
            serial_quiet: 0,
            timer: 0,
            timer_frac: 0,
        }
    }

    fn scc_reg(off: u32) -> (usize, bool) {
        if off < 0x13000 {
            (usize::from(off & 2 != 0), off & 4 != 0)
        } else {
            (usize::from(off & 0x20 != 0), off & 0x10 != 0)
        }
    }

    /// The serial DBDMA channel a KeyLargo offset belongs to.
    fn scc_channel(off: u32) -> Option<(usize, u32)> {
        (SCC_DMA_BASE..SCC_DMA_BASE + 0x400)
            .contains(&off)
            .then(|| (((off - SCC_DMA_BASE) >> 8) as usize, off & 0xFF))
    }

    fn sound_channel(off: u32) -> Option<(usize, u32)> {
        match off {
            0x8800..=0x88FF => Some((0, off - 0x8800)),
            0x8900..=0x89FF => Some((1, off - 0x8900)),
            _ => None,
        }
    }

    /// Whether `off` belongs to a device model (false: plain storage).
    /// The ATA cell a KeyLargo offset belongs to: (cell, offset in it).
    fn ata_cell(off: u32) -> Option<(usize, u32)> {
        ata::CELL_BASE
            .iter()
            .position(|&b| (b..b + 0x1000).contains(&off))
            .map(|c| (c, off - ata::CELL_BASE[c]))
    }

    /// The ATA DBDMA channel a KeyLargo offset belongs to.
    fn ata_dma(off: u32) -> Option<(usize, u32)> {
        ata::DMA_BASE
            .iter()
            .position(|&b| (b..b + 0x100).contains(&off))
            .map(|c| (c, off - ata::DMA_BASE[c]))
    }

    fn byte_device(off: u32) -> bool {
        matches!(off, 0x12000..=0x13FFF | 0x16000..=0x17FFF | 0x18000..=0x180FF)
    }

    /// A read of `size` bytes at `off`; the value as a big-endian load sees
    /// it.
    pub fn read(&mut self, off: u32, size: u8, ram: &mut [u8]) -> u32 {
        if let Some((cell, o)) = Self::ata_cell(off) {
            return self.ata[cell].read(o, size, ram);
        }
        if let Some((cell, o)) = Self::ata_dma(off) {
            return self.ata[cell].dma_read(o);
        }
        if Self::byte_device(off) {
            // Byte registers: a wider access sees the register in its first
            // byte.
            let v = self.read8(off);
            return u32::from(v) << (8 * (u32::from(size) - 1));
        }
        if size == 4 {
            match off {
                TIMER_LO => return (self.timer as u32).swap_bytes(),
                TIMER_HI => return ((self.timer >> 32) as u32).swap_bytes(),
                _ => {}
            }
            if let Some((ch, o)) = Self::sound_channel(off) {
                return self.sound_dma[ch].read(o, &screamer::NoStatus).swap_bytes();
            }
            if let Some((ch, o)) = Self::scc_channel(off) {
                return self.scc_dma[ch].read(o, &screamer::NoStatus).swap_bytes();
            }
            match off {
                0x14000..=0x14FFF => return self.screamer.read(off - SOUND_BASE).swap_bytes(),
                0x40000..=0x7FFFF => return self.mpic.read(off - MPIC_BASE).swap_bytes(),
                _ => {}
            }
        }
        let o = off as usize;
        (0..usize::from(size)).fold(0, |v, k| v << 8 | u32::from(self.regs[o + k]))
    }

    fn read8(&mut self, off: u32) -> u8 {
        match off {
            0x12000..=0x13FFF => {
                let (ch, data) = Self::scc_reg(off);
                if data {
                    if ch == 1 {
                        self.serial_outstanding = None;
                        self.serial_quiet = 0;
                    }
                    self.scc.read_data(ch)
                } else {
                    self.scc.read_ctrl(ch)
                }
            }
            0x16000..=0x17FFF => self.via.read(((off - 0x16000) >> 9) as u8 & 15),
            0x18000..=0x180FF => self.i2c.read(Keywest::reg_of(off - 0x18000)),
            _ => self.regs[off as usize],
        }
    }

    /// A write of `size` bytes at `off` (`v` as a big-endian store holds
    /// it). `ram` and `rom` are what DBDMA channels reach.
    pub fn write(&mut self, off: u32, v: u32, size: u8, ram: &mut [u8], rom: dbdma::Rom<'_>) {
        if let Some((cell, o)) = Self::ata_cell(off) {
            self.ata[cell].write(o, v, size, ram);
            return;
        }
        if let Some((cell, o)) = Self::ata_dma(off) {
            if size == 4 {
                self.ata[cell].dma_write(o, v, ram);
            }
            return;
        }
        if Self::byte_device(off) {
            let b = (v >> (8 * (u32::from(size) - 1))) as u8;
            self.write8(off, b);
            return;
        }
        if size == 4 {
            let le = v.swap_bytes();
            match off {
                TIMER_LO => {
                    self.timer = (self.timer & !0xFFFF_FFFF) | u64::from(le);
                    self.timer_frac = 0;
                    return;
                }
                TIMER_HI => {
                    self.timer = (self.timer & 0xFFFF_FFFF) | u64::from(le) << 32;
                    return;
                }
                _ => {}
            }
            if let Some((ch, o)) = Self::sound_channel(off) {
                if o == 0 && le & 0x8000_0000 != 0 && le & 0x8000 == 0 {
                    self.sound_dma_line[ch] = 0;
                }
                if ch == 0 {
                    let dev = &mut self.screamer.output();
                    self.sound_dma[0].write_rom(o, le, ram, rom, dev);
                } else {
                    self.sound_dma[1].write(o, le, ram, &mut self.screamer.input());
                }
                self.pump_sound(ram, rom);
                return;
            }
            if let Some((ch, o)) = Self::scc_channel(off) {
                self.scc_dma[ch].write(o, le, ram, &mut screamer::NoStatus);
                return;
            }
            match off {
                0x14000..=0x14FFF => {
                    self.screamer.write(off - SOUND_BASE, le);
                    return;
                }
                0x40000..=0x7FFFF => {
                    self.mpic.write(off - MPIC_BASE, le);
                    return;
                }
                _ => {}
            }
        }
        let o = off as usize;
        for k in 0..usize::from(size) {
            let b = (v >> (8 * (usize::from(size) - 1 - k))) as u8;
            self.regs[o + k] = b;
            if (GPIO_FIRST..GPIO_END).contains(&(o + k)) {
                self.gpio_level(o + k);
            }
        }
    }

    /// Recompute a GPIO's read-only level bit (1): the pin's own output
    /// (bit 0) while its output enable (bit 2) is set, otherwise what drives
    /// it from outside ([`KeyLargo::gpio_input`]). Software writing the
    /// register cannot change the level: Open Firmware writes `0x00`/`0x04`
    /// to the programmer's button (`0x61`) and then reads it, and a stored
    /// 0 there read as the button held, which made Open Firmware reset its
    /// settings (`auto-boot?` false) and stop at its prompt on every start.
    fn gpio_level(&mut self, o: usize) {
        let b = self.regs[o];
        let level = if b & 4 != 0 {
            b & 1 != 0
        } else {
            self.gpio_input[o - GPIO_FIRST]
        };
        self.regs[o] = (b & !2) | u8::from(level) << 1;
    }

    /// Drive a GPIO input from outside (`reg` is its register offset,
    /// `0x58`-`0x7F`; `high` is the line level).
    pub fn set_gpio_input(&mut self, reg: usize, high: bool) {
        self.gpio_input[reg - GPIO_FIRST] = high;
        self.gpio_level(reg);
    }

    fn write8(&mut self, off: u32, v: u8) {
        match off {
            0x12000..=0x13FFF => {
                let (ch, data) = Self::scc_reg(off);
                if data {
                    self.scc.write_data(ch, v);
                    if ch == 1 {
                        self.console.push(v);
                        self.serial_quiet = 0;
                    } else {
                        self.console_b.push(v);
                    }
                } else {
                    self.scc.write_ctrl(ch, v);
                    // A channel reset empties the receiver: the byte in
                    // flight is typed again once it is enabled.
                    if !self.scc.rx_enabled(1) {
                        if let Some(b) = self.serial_outstanding.take() {
                            self.serial_in.push_front(b);
                        }
                    }
                }
            }
            0x16000..=0x17FFF => self.via.write(((off - 0x16000) >> 9) as u8 & 15, v),
            0x18000..=0x180FF => self.i2c.write(Keywest::reg_of(off - 0x18000), v),
            _ => self.regs[off as usize] = v,
        }
    }

    /// Run the sound channels as far as the codec takes bytes.
    fn pump_sound(&mut self, ram: &mut [u8], rom: dbdma::Rom<'_>) {
        self.sound_dma[0].run_rom(ram, rom, &mut self.screamer.output());
        self.sound_dma[1].run(ram, &mut self.screamer.input());
        for ch in 0..2 {
            if std::mem::take(&mut self.sound_dma[ch].irq) {
                self.sound_dma_line[ch] = DMA_PULSE_CYCLES;
                // An edge, also while the last pulse is still up.
                self.mpic.edge([irq::SOUND_OUT_DMA, irq::SOUND_IN_DMA][ch]);
            }
        }
    }

    /// Advance the devices by `cycles` device cycles (7.8336 MHz).
    pub fn advance(&mut self, cycles: u32, ram: &mut [u8], rom: dbdma::Rom<'_>) {
        self.timer_frac += u64::from(cycles) * TIMER_HZ;
        self.timer += self.timer_frac / DEVICE_HZ;
        self.timer_frac %= DEVICE_HZ;
        self.scc.advance(cycles);
        self.via.advance(cycles);
        self.pmu.advance(cycles, &mut self.via);
        for line in &mut self.sound_dma_line {
            *line = line.saturating_sub(cycles);
        }
        let (out, inp) = (self.sound_dma[0].running(), self.sound_dma[1].running());
        if self.screamer.advance(cycles, out, inp) {
            self.pump_sound(ram, rom);
        }
        self.serial_quiet = self.serial_quiet.saturating_add(cycles);
        if self.serial_outstanding.is_none()
            && self.serial_quiet >= SERIAL_QUIET_CYCLES
            && self.scc.rx_enabled(1)
        {
            if let Some(b) = self.serial_in.pop_front() {
                self.scc.push_rx_bytes(1, &[b]);
                self.serial_outstanding = Some(b);
            }
        }
        self.mpic.set_source(irq::SCC_A, self.scc.irq());
        self.mpic.set_source(irq::VIA, self.via.irq());
        // A sound channel's interrupt (see `pump_sound`): while the
        // source is edge-sensitive (Mac OS X 10.2), the latched edge alone,
        // delivered once. A line held high through the pulse would be
        // delivered again after each end of interrupt (`Mpic::asserted`),
        // and Mac OS X's audio driver, which counts a pass through its ring
        // at every interrupt (`takeTimeStamp`), counted about 80 a pass:
        // its clock of the stream ran ahead, and what programs played was
        // written where the hardware was not, mostly silence. While the
        // source is level-sensitive the line goes high for the pulse.
        for (ch, n) in [irq::SOUND_OUT_DMA, irq::SOUND_IN_DMA]
            .into_iter()
            .enumerate()
        {
            let held = self.sound_dma_line[ch] > 0 && self.mpic.is_level_sensitive(n);
            self.mpic.set_source(n, held);
        }
        for (c, cell) in self.ata.iter_mut().enumerate() {
            cell.advance(cycles, ram);
            let (drive, dma) = cell.lines();
            self.mpic.set_source(ata::IRQ_DRIVE[c], drive);
            if std::mem::take(&mut cell.dma_edges) > 0 {
                self.mpic.edge(ata::IRQ_DMA[c]);
            }
            self.mpic.set_source(ata::IRQ_DMA[c], dma);
        }
        self.mpic.advance(cycles);
    }
}

impl Default for KeyLargo {
    fn default() -> Self {
        KeyLargo::new()
    }
}
