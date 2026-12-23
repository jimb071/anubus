//! Zilog 8530 SCC: the Macintosh's serial ports. Channel 0 = B (the printer
//! port when AppleTalk is off, LocalTalk when it is on), channel 1 = A.
//!
//! The model keeps the real register file (WR0-WR15, RR0-RR3, RR8-RR15),
//! the register-pointer protocol, transmit timing, a receive FIFO, and the
//! interrupt logic the Mac's drivers use: Tx-buffer-empty, receive character
//! (and the end-of-frame "special receive condition" in SDLC mode) and
//! external/status interrupts with the RR2 vector and the RR3 pending bits.
//! The interrupt line is [`Scc::irq`]; the machine wires it to IPL 2.
//!
//! Bytes the CPU writes in asynchronous mode are collected per channel
//! ([`Scc::take_tx_bytes`]: the ImageWriter's serial stream); SDLC frames
//! (LocalTalk's LLAP) are collected as whole frames when the driver resets
//! the Tx underrun/EOM latch ([`Scc::take_tx_frames`]). Frames and bytes can
//! be injected into the receiver ([`Scc::push_rx_frame`],
//! [`Scc::push_rx_bytes`]). Bytes from a host link wait on the line
//! ([`Scc::queue_rx_bytes`]) and reach the receive FIFO one a character
//! time at the channel's baud rate while the FIFO has room, so none is lost
//! to an overrun however fast the host sends.
//!
//! Not modelled: CRC (frames are exchanged without it), the DPLL, address
//! search, parity, break, the baud clocks beyond the timing they imply.

use std::collections::VecDeque;

/// CPU clock the `advance` cycle counts are in.
pub const CPU_HZ: u32 = 7_833_600;
/// The SCC's PCLK input (the Mac divides its 7.8336 MHz clock by two).
const PCLK: f64 = 3_916_800.0;
/// CPU cycles for one SDLC byte at 230.4 kbit/s.
const SDLC_BYTE_CYCLES: u32 = (CPU_HZ as u64 * 8 / 230_400) as u32;
/// Longest frame the receiver accepts.
const MAX_FRAME: usize = 700;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RxEntry {
    byte: u8,
    /// Last byte of an SDLC frame, with the end-of-frame condition pending.
    eof: bool,
    /// Last byte of an SDLC frame (stays set after an error reset).
    end: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Channel {
    wr: [u8; 16],
    ptr: u8,
    /// Transmit buffer empty (RR0 bit 2).
    tbe: bool,
    /// CPU cycles until the byte being sent has left.
    tx_timer: u32,
    tx_ip: bool,
    ext_ip: bool,
    rx: VecDeque<RxEntry>,
    /// "Enable Rx interrupt on next character" is armed.
    first_armed: bool,
    /// SDLC frame being assembled by the CPU.
    frame: Vec<u8>,
    /// RR0 bit 6, the Tx underrun/EOM latch.
    underrun: bool,
    /// Cycles until a frame just ended has left the wire.
    eom_timer: u32,
    cts: bool,
    dcd: bool,
    /// The external status bits last seen, to detect changes.
    ext_seen: u8,
    tx_bytes: Vec<u8>,
    frames_out: Vec<Vec<u8>>,
    /// Frame being received (so `hunt` is false while it is in the FIFO).
    rx_frames: u32,
    /// Asynchronous bytes from a host link still on the line.
    #[serde(default)]
    line: VecDeque<u8>,
    /// CPU cycles until the next byte on the line has arrived.
    #[serde(default)]
    line_timer: u32,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            wr: [0; 16],
            ptr: 0,
            tbe: true,
            tx_timer: 0,
            tx_ip: false,
            ext_ip: false,
            rx: VecDeque::new(),
            first_armed: false,
            frame: Vec::new(),
            underrun: true,
            eom_timer: 0,
            cts: false,
            dcd: false,
            ext_seen: 0,
            tx_bytes: Vec::new(),
            frames_out: Vec::new(),
            rx_frames: 0,
            line: VecDeque::new(),
            line_timer: 0,
        }
    }

    fn sdlc(&self) -> bool {
        // WR4: sync mode (bits 3:2 = 00) with SDLC selected (bits 5:4 = 10).
        self.wr[4] & 0x0C == 0 && self.wr[4] & 0x30 == 0x20
    }

    fn rx_mode(&self) -> u8 {
        (self.wr[1] >> 3) & 3
    }

    /// A character-available interrupt is pending.
    fn rx_int(&self) -> bool {
        match (self.rx_mode(), self.rx.front()) {
            (0, _) | (_, None) => false,
            (_, Some(e)) if e.eof => false,
            (1, Some(_)) => self.first_armed,
            _ => true,
        }
    }

    /// A special receive condition (end of frame) is pending.
    fn special_int(&self) -> bool {
        self.rx_mode() != 0 && self.rx.front().is_some_and(|e| e.eof)
    }

    /// The RR0 bits that raise external/status interrupts when they change.
    fn ext_bits(&self) -> u8 {
        let hunt = self.rx.is_empty();
        u8::from(self.dcd) << 3
            | u8::from(hunt) << 4
            | u8::from(self.cts) << 5
            | u8::from(self.underrun) << 6
    }

    fn rr0(&self) -> u8 {
        u8::from(!self.rx.is_empty()) | u8::from(self.tbe) << 2 | self.ext_bits()
    }

    fn check_ext(&mut self) {
        let cur = self.ext_bits();
        let mut changed = cur ^ self.ext_seen;
        if cur & 0x40 == 0 {
            changed &= !0x40; // the underrun/EOM latch interrupts when it sets
        }
        self.ext_seen = cur;
        // WR15 enables per bit; WR1 bit 0 is the master external enable.
        if changed & self.wr[15] & 0xF8 != 0 && self.wr[1] & 1 != 0 {
            self.ext_ip = true;
        }
    }

    /// Time per asynchronous character, in CPU cycles, from the baud rate
    /// generator settings (9600 baud when they are not set up).
    fn async_byte_cycles(&self) -> u32 {
        let tc = u32::from(self.wr[12]) | u32::from(self.wr[13]) << 8;
        let mode = match self.wr[4] >> 6 {
            0 => 1.0,
            1 => 16.0,
            2 => 32.0,
            _ => 64.0,
        };
        let baud = if self.wr[14] & 1 != 0 && tc < 0xFFFF {
            PCLK / (2.0 * (f64::from(tc) + 2.0) * mode)
        } else {
            9600.0
        };
        let baud = if baud.is_finite() && baud > 50.0 {
            baud
        } else {
            9600.0
        };
        ((f64::from(CPU_HZ) * 10.0 / baud) as u32).clamp(600, 200_000)
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Scc {
    ch: [Channel; 2],
    /// WR9 is shared by both channels (master interrupt control).
    wr9: u8,
    /// SDLC frames completed by the CPU (diagnostics, the NET counter).
    pub frames_sent: [u32; 2],
    /// Bytes written to the data ports.
    pub bytes_sent: [u64; 2],
    /// Frames delivered into the receivers.
    pub frames_received: [u32; 2],
    /// Bytes read from the data ports (the driver consuming received data).
    pub bytes_read: [u64; 2],
    /// Interrupt-status reads of RR2 (the dispatcher running), per channel.
    pub vector_reads: [u64; 2],
}

impl Default for Scc {
    fn default() -> Self {
        Scc::new()
    }
}

impl Scc {
    pub fn new() -> Scc {
        Scc {
            ch: [Channel::new(), Channel::new()],
            wr9: 0,
            frames_sent: [0; 2],
            bytes_sent: [0; 2],
            frames_received: [0; 2],
            bytes_read: [0; 2],
            vector_reads: [0; 2],
        }
    }

    // ---- bus interface ------------------------------------------------------

    pub fn read_ctrl(&mut self, ch: usize) -> u8 {
        let ch = ch & 1;
        let reg = std::mem::take(&mut self.ch[ch].ptr);
        match reg {
            0 => self.ch[ch].rr0(),
            1 => {
                let c = &self.ch[ch];
                let sent = c.tbe && c.eom_timer == 0;
                let eof = c.rx.front().is_some_and(|e| e.eof);
                u8::from(sent) | if eof { 0x80 } else { 0 }
            }
            2 => {
                self.vector_reads[ch] += 1;
                self.vector(ch)
            }
            3 => {
                if ch == 1 {
                    self.pending_bits()
                } else {
                    0
                }
            }
            10 => 0,
            12 => self.ch[ch].wr[12],
            13 => self.ch[ch].wr[13],
            15 => self.ch[ch].wr[15],
            _ => 0,
        }
    }

    pub fn write_ctrl(&mut self, ch: usize, val: u8) {
        let ch = ch & 1;
        let reg = self.ch[ch].ptr;
        self.ch[ch].ptr = 0;
        if reg == 0 {
            self.write_wr0(ch, val);
            return;
        }
        match reg {
            9 => self.write_wr9(val),
            2 => {
                // The interrupt vector is one register, whichever channel
                // it was written through.
                self.ch[0].wr[2] = val;
                self.ch[1].wr[2] = val;
            }
            r => {
                let old_mode = self.ch[ch].rx_mode();
                self.ch[ch].wr[usize::from(r)] = val;
                if r == 1 && self.ch[ch].rx_mode() == 1 && old_mode != 1 {
                    // Selecting "first character only" arms the first character.
                    self.ch[ch].first_armed = true;
                }
                if r == 1 || r == 15 {
                    self.ch[ch].check_ext();
                }
            }
        }
    }

    pub fn read_data(&mut self, ch: usize) -> u8 {
        self.bytes_read[ch & 1] += 1;
        let c = &mut self.ch[ch & 1];
        c.first_armed = false;
        match c.rx.pop_front() {
            Some(e) => {
                // The next frame's first character interrupts again.
                if e.end {
                    c.first_armed = true;
                }
                e.byte
            }
            None => 0,
        }
    }

    pub fn write_data(&mut self, ch: usize, val: u8) {
        let n = ch & 1;
        self.bytes_sent[n] += 1;
        let sdlc = self.ch[n].sdlc();
        let c = &mut self.ch[n];
        c.tx_ip = false;
        c.tbe = false;
        if sdlc {
            c.frame.push(val);
            c.tx_timer = SDLC_BYTE_CYCLES;
            c.underrun = false;
        } else {
            c.tx_bytes.push(val);
            c.tx_timer = c.async_byte_cycles();
        }
        c.check_ext();
    }

    fn write_wr0(&mut self, ch: usize, val: u8) {
        let c = &mut self.ch[ch];
        match (val >> 3) & 7 {
            1 => c.ptr = (val & 7) | 8, // point high
            _ => c.ptr = val & 7,
        }
        match (val >> 3) & 7 {
            2 => {
                // Reset external/status interrupts.
                c.ext_ip = false;
                c.ext_seen = c.ext_bits();
            }
            4 => c.first_armed = true,
            5 => c.tx_ip = false,
            // Error reset: the end-of-frame condition of the character at the
            // top of the FIFO goes; the character itself can still be read.
            6 => {
                if let Some(e) = c.rx.front_mut() {
                    e.eof = false;
                }
            }
            _ => {}
        }
        if val & 0xC0 == 0xC0 {
            self.reset_eom(ch);
        }
    }

    /// "Reset Tx underrun/EOM latch": in SDLC mode this ends the frame.
    fn reset_eom(&mut self, ch: usize) {
        let c = &mut self.ch[ch];
        if c.frame.is_empty() {
            c.underrun = true;
        } else {
            let frame = std::mem::take(&mut c.frame);
            // The frame is on the wire for its length, then the latch sets.
            c.eom_timer = (frame.len() as u32 + 3) * SDLC_BYTE_CYCLES;
            c.frames_out.push(frame);
            self.frames_sent[ch] += 1;
        }
        self.ch[ch].check_ext();
    }

    fn write_wr9(&mut self, val: u8) {
        // 01 resets channel B (index 0), 10 channel A (index 1). They were
        // swapped: the ROMs reset B, set it up, then reset A, which wiped
        // B's set-up (the 128K's mouse lost its vertical axis).
        match val >> 6 {
            1 => self.reset_channel(0),
            2 => self.reset_channel(1),
            3 => {
                self.reset_channel(0);
                self.reset_channel(1);
                self.wr9 = 0xC0;
                return;
            }
            _ => {}
        }
        self.wr9 = val & 0x3F;
    }

    fn reset_channel(&mut self, ch: usize) {
        let (cts, dcd) = (self.ch[ch].cts, self.ch[ch].dcd);
        self.ch[ch] = Channel::new();
        self.ch[ch].cts = cts;
        self.ch[ch].dcd = dcd;
        self.ch[ch].ext_seen = self.ch[ch].ext_bits();
    }

    // ---- interrupts -------------------------------------------------------------

    /// RR3: pending bits (channel A only).
    fn pending_bits(&self) -> u8 {
        let bits = |c: &Channel| {
            u8::from(c.ext_ip)
                | u8::from(c.tx_ip) << 1
                | u8::from(c.rx_int() || c.special_int()) << 2
        };
        bits(&self.ch[0]) | bits(&self.ch[1]) << 3
    }

    /// Master interrupt enable and something pending.
    pub fn irq(&self) -> bool {
        self.wr9 & 0x08 != 0 && self.pending_bits() != 0
    }

    /// RR2: the vector; read through channel B it carries the status of the
    /// highest-priority pending interrupt (the Mac's handler relies on this
    /// with WR9's "vector includes status" bit clear).
    fn vector(&self, ch: usize) -> u8 {
        let base = self.ch[1].wr[2];
        if ch == 1 {
            return base; // RR2 of channel A is the programmed vector as it is
        }
        // Priority: Rx A, Tx A, Ext A, Rx B, Tx B, Ext B.
        let p = self.pending_bits();
        let status: u8 = [
            (5u8, 0b110u8),
            // The Z8530's codes: A Tx 100, A Ext/Status 101 (the 128K's
            // ROM dispatches its mouse on 101; they were swapped here).
            (4, 0b100),
            (3, 0b101),
            (2, 0b010),
            (1, 0b000),
            (0, 0b001),
        ]
        .iter()
        .find(|(bit, _)| p >> bit & 1 != 0)
        .map_or(0b011, |&(bit, code)| {
            // Special receive conditions have their own codes.
            let special = match bit {
                5 => self.ch[1].special_int(),
                2 => self.ch[0].special_int(),
                _ => false,
            };
            if special {
                code | 0b001
            } else {
                code
            }
        });
        if self.wr9 & 0x10 != 0 {
            base & !0x70 | status << 4 // status high
        } else {
            base & !0x0E | status << 1 // status low
        }
    }

    // ---- time ---------------------------------------------------------------------

    /// Advance the transmitters by `cycles` CPU cycles.
    pub fn advance(&mut self, cycles: u32) {
        for c in &mut self.ch {
            if !c.tbe {
                if c.tx_timer > cycles {
                    c.tx_timer -= cycles;
                } else {
                    c.tx_timer = 0;
                    c.tbe = true;
                    if c.wr[1] & 2 != 0 {
                        c.tx_ip = true;
                    }
                }
            }
            // One character a character time from the line, held while the
            // FIFO is full or the receiver is off.
            let mut left = cycles;
            while !c.line.is_empty() {
                if c.line_timer > left {
                    c.line_timer -= left;
                    break;
                }
                left -= c.line_timer;
                c.line_timer = 0;
                if c.wr[3] & 1 == 0 || c.rx.len() >= 3 || c.sdlc() {
                    break;
                }
                let byte = c.line.pop_front().unwrap_or(0);
                c.rx.push_back(RxEntry {
                    byte,
                    eof: false,
                    end: false,
                });
                c.line_timer = c.async_byte_cycles();
                c.check_ext();
            }
            if c.eom_timer > 0 {
                if c.eom_timer > cycles {
                    c.eom_timer -= cycles;
                } else {
                    c.eom_timer = 0;
                    c.underrun = true;
                    c.check_ext();
                }
            }
        }
    }

    // ---- the outside world -------------------------------------------------------------

    /// Asynchronous bytes the CPU has sent on `ch` since the last call.
    pub fn take_tx_bytes(&mut self, ch: usize) -> Vec<u8> {
        std::mem::take(&mut self.ch[ch & 1].tx_bytes)
    }

    /// Complete SDLC frames the CPU has sent on `ch` since the last call.
    pub fn take_tx_frames(&mut self, ch: usize) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.ch[ch & 1].frames_out)
    }

    /// Deliver an SDLC frame to the receiver of `ch`. Dropped (false) when
    /// the receiver is not enabled or has too much queued.
    pub fn push_rx_frame(&mut self, ch: usize, frame: &[u8]) -> bool {
        let n = ch & 1;
        let c = &mut self.ch[n];
        if frame.is_empty() || frame.len() > MAX_FRAME || c.wr[3] & 1 == 0 || c.rx.len() > 1500 {
            return false;
        }
        // The chip delivers the two CRC bytes after the data and flags the
        // last one as the end of the frame; the driver drops them. Frames
        // travel without a CRC, so two filler bytes stand in.
        let last = frame.len() + 1;
        c.rx.extend(
            frame
                .iter()
                .copied()
                .chain([0, 0])
                .enumerate()
                .map(|(i, byte)| RxEntry {
                    byte,
                    eof: i == last,
                    end: i == last,
                }),
        );
        c.rx_frames += 1;
        self.frames_received[n] += 1;
        self.ch[n].check_ext();
        true
    }

    /// Deliver asynchronous bytes to the receiver of `ch` (the FIFO holds
    /// 3 on a real chip; overrun bytes are dropped).
    pub fn push_rx_bytes(&mut self, ch: usize, bytes: &[u8]) {
        let c = &mut self.ch[ch & 1];
        if c.wr[3] & 1 == 0 {
            return;
        }
        for &byte in bytes {
            if c.rx.len() < 3 {
                c.rx.push_back(RxEntry {
                    byte,
                    eof: false,
                    end: false,
                });
            }
        }
    }

    /// Bytes from a host link for the receiver of `ch`: they wait on the
    /// line and arrive at the channel's baud rate as time passes
    /// ([`Scc::advance`]), each when the FIFO has room.
    pub fn queue_rx_bytes(&mut self, ch: usize, bytes: &[u8]) {
        self.ch[ch & 1].line.extend(bytes);
    }

    /// Bytes from a host link still waiting on the line of `ch`.
    pub fn rx_line_len(&self, ch: usize) -> usize {
        self.ch[ch & 1].line.len()
    }

    /// Drive the CTS pin of `ch` (the printer's ready line).
    pub fn set_cts(&mut self, ch: usize, on: bool) {
        let c = &mut self.ch[ch & 1];
        c.cts = on;
        c.check_ext();
    }

    /// An external/status interrupt of `ch` waits to be reset (the mouse
    /// of the 128K and 512K sends its next count only after it is).
    pub fn ext_pending(&self, ch: usize) -> bool {
        self.ch[ch & 1].ext_ip
    }

    /// Drive the DCD pin of `ch`.
    pub fn set_dcd(&mut self, ch: usize, on: bool) {
        let c = &mut self.ch[ch & 1];
        c.dcd = on;
        c.check_ext();
    }

    /// One line describing both channels (diagnostics).
    pub fn debug(&self) -> String {
        let one = |c: &Channel| {
            format!(
                "wr1={:02X} wr3={:02X} wr4={:02X} wr15={:02X} tbe={} tx_ip={} ext_ip={} rx={} front_eof={:?} rx_int={} special={}",
                c.wr[1], c.wr[3], c.wr[4], c.wr[15], c.tbe, c.tx_ip, c.ext_ip, c.rx.len(),
                c.rx.front().map(|e| e.eof), c.rx_int(), c.special_int()
            )
        };
        format!(
            "wr9={:02X} pending={:02X} irq={}
  B: {}
  A: {}",
            self.wr9,
            self.pending_bits(),
            self.irq(),
            one(&self.ch[0]),
            one(&self.ch[1])
        )
    }

    /// Does `ch` have its receiver enabled (the driver is listening)?
    pub fn rx_enabled(&self, ch: usize) -> bool {
        self.ch[ch & 1].wr[3] & 1 != 0
    }

    /// Is `ch` set up for SDLC (LocalTalk)?
    pub fn is_sdlc(&self, ch: usize) -> bool {
        self.ch[ch & 1].sdlc()
    }

    /// Is the transmitter of `ch` sending anything (a byte or a frame)?
    pub fn tx_busy(&self, ch: usize) -> bool {
        let c = &self.ch[ch & 1];
        !c.tbe || c.eom_timer > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wr(s: &mut Scc, ch: usize, reg: u8, val: u8) {
        if reg == 0 {
            s.write_ctrl(ch, val);
        } else {
            s.write_ctrl(ch, reg);
            s.write_ctrl(ch, val);
        }
    }

    fn rr(s: &mut Scc, ch: usize, reg: u8) -> u8 {
        if reg != 0 {
            s.write_ctrl(ch, reg);
        }
        s.read_ctrl(ch)
    }

    #[test]
    fn idle_channels_look_like_the_old_stub() {
        let mut s = Scc::new();
        let r0 = rr(&mut s, 0, 0);
        assert_eq!(r0 & 0x04, 0x04, "Tx buffer empty");
        assert_eq!(r0 & 0x10, 0x10, "hunt");
        assert_eq!(r0 & 0x40, 0x40, "underrun/EOM latch set");
        assert_eq!(rr(&mut s, 0, 1) & 1, 1, "all sent");
        assert!(!s.irq());
    }

    #[test]
    fn async_bytes_are_collected_and_empty_the_buffer_after_a_character_time() {
        let mut s = Scc::new();
        wr(&mut s, 1, 4, 0x44); // x16 clock, 1 stop bit
        wr(&mut s, 1, 5, 0x68); // Tx enable, 8 bits
        s.write_data(1, b'H');
        assert_eq!(rr(&mut s, 1, 0) & 0x04, 0, "busy sending");
        s.advance(200_000);
        assert_eq!(rr(&mut s, 1, 0) & 0x04, 0x04, "sent");
        s.write_data(1, b'i');
        assert_eq!(s.take_tx_bytes(1), b"Hi");
        assert!(s.take_tx_bytes(1).is_empty());
        assert_eq!(s.bytes_sent[1], 2);
    }

    #[test]
    fn the_baud_rate_sets_the_character_time() {
        let mut s = Scc::new();
        wr(&mut s, 1, 4, 0x44);
        wr(&mut s, 1, 12, 10); // time constant 10
        wr(&mut s, 1, 13, 0);
        wr(&mut s, 1, 14, 0x01); // BRG on
                                 // 3.9168 MHz / (2 * 12 * 16) = 10200 baud: about 7700 CPU cycles.
        s.write_data(1, 0x55);
        s.advance(7000);
        assert!(s.tx_busy(1));
        s.advance(1000);
        assert!(!s.tx_busy(1));
    }

    #[test]
    fn tx_interrupt_vector_and_acknowledge() {
        let mut s = Scc::new();
        wr(&mut s, 1, 2, 0x40); // interrupt vector base
        wr(&mut s, 1, 9, 0x09); // MIE, vector includes status
        wr(&mut s, 1, 1, 0x02); // Tx interrupt enable, channel A
        assert!(!s.irq());
        s.write_data(1, 1);
        assert!(!s.irq(), "not before the character has gone");
        s.advance(200_000);
        assert!(s.irq());
        assert_eq!(rr(&mut s, 0, 3), 0, "RR3 is channel A only");
        assert_eq!(rr(&mut s, 1, 3), 0x10, "Tx IP for channel A");
        assert_eq!(
            rr(&mut s, 0, 2) & 0x0E,
            0b100 << 1,
            "A Tx status in the vector"
        );
        wr(&mut s, 1, 0, 0x28); // reset Tx interrupt pending
        assert!(!s.irq());
        wr(&mut s, 1, 9, 0x01); // MIE off: nothing pending now, vector status "none"
        assert_eq!(rr(&mut s, 0, 2) & 0x0E, 0b011 << 1);
    }

    #[test]
    fn master_interrupt_enable_gates_the_line() {
        let mut s = Scc::new();
        wr(&mut s, 0, 1, 0x02);
        s.write_data(0, 1);
        s.advance(200_000);
        assert!(!s.irq(), "WR9 MIE is off");
        wr(&mut s, 0, 9, 0x08);
        assert!(s.irq());
    }

    #[test]
    fn received_characters_raise_interrupts_by_mode() {
        let mut s = Scc::new();
        wr(&mut s, 1, 3, 0x01); // Rx enable
        wr(&mut s, 1, 9, 0x08);
        s.push_rx_bytes(1, b"ab");
        assert_eq!(rr(&mut s, 1, 0) & 1, 1, "character available");
        assert!(!s.irq(), "receive interrupts are off");
        wr(&mut s, 1, 1, 0x08); // interrupt on first character only: armed
        assert!(s.irq());
        assert_eq!(rr(&mut s, 1, 3), 0x20);
        assert_eq!(s.read_data(1), b'a');
        assert!(!s.irq(), "first character only");
        wr(&mut s, 1, 0, 0x20); // enable interrupt on next character
        assert!(s.irq());
        wr(&mut s, 1, 1, 0x10); // all characters
        assert!(s.irq());
        assert_eq!(s.read_data(1), b'b');
        assert!(!s.irq());
        // Receiver off: bytes are dropped.
        wr(&mut s, 1, 3, 0);
        s.push_rx_bytes(1, b"x");
        assert_eq!(rr(&mut s, 1, 0) & 1, 0);
    }

    #[test]
    fn bytes_from_a_host_link_arrive_at_the_baud_rate_and_wait_for_room() {
        let mut s = Scc::new();
        wr(&mut s, 1, 4, 0x44);
        wr(&mut s, 1, 12, 10); // about 10200 baud: some 7700 cycles a byte
        wr(&mut s, 1, 13, 0);
        wr(&mut s, 1, 14, 0x01);
        let text: Vec<u8> = (0..100u8).collect();
        // The receiver is off: the bytes wait on the line, none dropped.
        s.queue_rx_bytes(1, &text);
        s.advance(1_000_000);
        assert_eq!(rr(&mut s, 1, 0) & 1, 0);
        assert_eq!(s.rx_line_len(1), 100);
        wr(&mut s, 1, 3, 0x01); // Rx enable
        s.advance(1);
        assert_eq!(s.read_data(1), 0, "the first byte at once");
        s.advance(5_000);
        assert_eq!(rr(&mut s, 1, 0) & 1, 0, "the next not before its time");
        s.advance(3_000);
        assert_eq!(s.read_data(1), 1);
        // Unread, the FIFO fills to three and the rest wait.
        s.advance(1_000_000);
        assert_eq!(s.rx_line_len(1), 100 - 5);
        let mut got = vec![0, 1];
        while got.len() < 100 {
            if rr(&mut s, 1, 0) & 1 != 0 {
                got.push(s.read_data(1));
            } else {
                s.advance(8_000);
            }
        }
        assert_eq!(got, text, "every byte, in order");
        assert_eq!(s.rx_line_len(1), 0);
    }

    #[test]
    fn sdlc_frames_are_assembled_and_the_latch_follows_the_wire_time() {
        let mut s = Scc::new();
        wr(&mut s, 0, 4, 0x20); // SDLC
        assert!(s.is_sdlc(0));
        for b in [0xFF, 0x02, 0x01] {
            s.write_data(0, b);
            s.advance(SDLC_BYTE_CYCLES);
        }
        assert_eq!(rr(&mut s, 0, 0) & 0x40, 0, "latch clear while sending");
        wr(&mut s, 0, 0, 0xC0); // reset Tx underrun/EOM: end of frame
        assert_eq!(s.frames_sent[0], 1);
        assert_eq!(rr(&mut s, 0, 0) & 0x40, 0, "frame still on the wire");
        s.advance(10 * SDLC_BYTE_CYCLES);
        assert_eq!(rr(&mut s, 0, 0) & 0x40, 0x40, "latch set again");
        assert_eq!(s.take_tx_frames(0), vec![vec![0xFF, 0x02, 0x01]]);
    }

    #[test]
    fn the_underrun_latch_raises_an_external_status_interrupt_when_enabled() {
        let mut s = Scc::new();
        wr(&mut s, 0, 4, 0x20);
        wr(&mut s, 0, 9, 0x08);
        wr(&mut s, 0, 1, 0x01); // external interrupts
        wr(&mut s, 0, 15, 0x40); // on Tx underrun/EOM
        s.write_data(0, 0xAA);
        s.advance(SDLC_BYTE_CYCLES);
        assert!(
            !s.irq(),
            "latch cleared by the write is a change, but not reported yet"
        );
        wr(&mut s, 0, 0, 0x10); // reset ext/status
        wr(&mut s, 0, 0, 0xC0);
        s.advance(10 * SDLC_BYTE_CYCLES);
        assert!(s.irq(), "frame done");
        assert_eq!(rr(&mut s, 1, 3), 0x01, "B external status");
        wr(&mut s, 0, 0, 0x10);
        assert!(!s.irq());
    }

    #[test]
    fn received_frames_end_with_a_special_receive_condition() {
        let mut s = Scc::new();
        wr(&mut s, 0, 4, 0x20);
        wr(&mut s, 0, 3, 0xC1); // Rx enable
        wr(&mut s, 0, 9, 0x08);
        wr(&mut s, 0, 1, 0x10); // interrupt on all characters
        assert!(s.push_rx_frame(0, &[0x01, 0x02, 0x84]));
        assert_eq!(s.frames_received[0], 1);
        assert_eq!(
            rr(&mut s, 0, 0) & 0x10,
            0,
            "not hunting while a frame is held"
        );
        for want in [0x01, 0x02, 0x84] {
            assert_eq!(s.read_data(0), want);
        }
        assert_eq!(s.read_data(0), 0, "first CRC byte");
        // The last byte is the end of the frame: a special condition.
        assert_eq!(rr(&mut s, 0, 1) & 0x80, 0x80);
        assert_eq!(rr(&mut s, 1, 3), 0x04, "B receive/special pending");
        assert_eq!(s.read_data(0), 0, "second CRC byte");
        assert!(!s.irq());
        assert_eq!(rr(&mut s, 0, 0) & 0x10, 0x10, "hunting again");
        // A frame with the receiver disabled is dropped.
        wr(&mut s, 0, 3, 0xC0);
        assert!(!s.push_rx_frame(0, &[1]));
    }

    #[test]
    fn first_character_mode_rearms_at_each_frame_and_error_reset_clears_the_end_condition() {
        let mut s = Scc::new();
        wr(&mut s, 0, 4, 0x20);
        wr(&mut s, 0, 3, 0xC1);
        wr(&mut s, 0, 9, 0x08);
        wr(&mut s, 0, 1, 0x08); // first character of a frame only
        s.push_rx_frame(0, &[0x10, 0x20, 0x81]);
        s.push_rx_frame(0, &[0x30, 0x40, 0x81]);
        assert!(s.irq(), "first character of frame one");
        assert_eq!(s.read_data(0), 0x10);
        assert!(!s.irq(), "the driver polls the rest of the frame");
        for _ in 0..3 {
            s.read_data(0);
        }
        // Now the end of frame is at the top: special condition.
        assert!(s.irq());
        wr(&mut s, 0, 0, 0x30); // error reset
        assert_eq!(rr(&mut s, 0, 1) & 0x80, 0, "end-of-frame flag cleared");
        assert_eq!(s.read_data(0), 0, "the character can still be read");
        assert!(s.irq(), "re-armed: first character of frame two");
        assert_eq!(s.read_data(0), 0x30);
    }

    #[test]
    fn cts_follows_the_pin_and_hardware_reset_clears_the_channels() {
        let mut s = Scc::new();
        assert_eq!(rr(&mut s, 1, 0) & 0x20, 0);
        s.set_cts(1, true);
        assert_eq!(rr(&mut s, 1, 0) & 0x20, 0x20);
        wr(&mut s, 1, 3, 0x01);
        s.push_rx_bytes(1, b"z");
        wr(&mut s, 0, 9, 0xC0); // force hardware reset
        assert_eq!(rr(&mut s, 1, 0) & 1, 0, "FIFO flushed");
        assert_eq!(rr(&mut s, 1, 0) & 0x20, 0x20, "pins are not touched");
    }

    #[test]
    fn point_high_reaches_registers_8_to_15() {
        let mut s = Scc::new();
        // WR0 with "point high" and register 4 selects WR12.
        s.write_ctrl(1, 0x08 | 4);
        s.write_ctrl(1, 0x2A);
        s.write_ctrl(1, 0x08 | 4);
        assert_eq!(s.read_ctrl(1), 0x2A, "RR12 reads WR12 back");
    }
}
