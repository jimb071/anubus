//! The Power Manager (PMU99) behind KeyLargo's VIA: real-time clock,
//! parameter RAM, power and reset, on desktop Core99 machines in place of
//! Cuda.
//!
//! The handshake (as Linux's `via-pmu.c` drives it): port B bit 4 is TREQ
//! (the Mac's request, an output, active low) and bit 3 is TACK (the PMU's
//! acknowledge, an input, active low). To send a byte the Mac sets the
//! shift register to shift out under the external clock (ACR `0x1C`),
//! writes it to SR and pulls TREQ low; the PMU takes the byte, pulls TACK
//! low and the shift register interrupt is raised; the Mac lets TREQ go
//! high and the PMU releases TACK. Receiving is the same with ACR `0x0C`,
//! the PMU putting the byte in SR. A packet is the command, a length byte
//! if the command's send length is variable, and the data; the reply is a
//! length byte if its length is variable, then the data
//! ([`LENGTHS`]).

use mac_devices::via6522::{Via6522, IRQ_SR};
use std::collections::VecDeque;

/// Port B lines.
pub const TACK: u8 = 0x08;
pub const TREQ: u8 = 0x10;

/// Environment bits (`0xDC`).
pub const ENV_CASE_CLOSED: u8 = 0x02;
pub const ENV_AC_POWER: u8 = 0x04;

/// Device cycles between the Mac's TREQ and the PMU's TACK.
const BYTE_DELAY: u32 = 16;

pub mod cmd {
    pub const POWER_CTRL0: u8 = 0x10;
    pub const POWER_CTRL: u8 = 0x11;
    pub const ADB_CMD: u8 = 0x20;
    pub const ADB_POLL_OFF: u8 = 0x21;
    pub const SET_RTC: u8 = 0x30;
    pub const WRITE_XPRAM: u8 = 0x32;
    pub const READ_RTC: u8 = 0x38;
    pub const READ_XPRAM: u8 = 0x3A;
    pub const SET_INTR_MASK: u8 = 0x70;
    pub const INT_ACK: u8 = 0x78;
    pub const SHUTDOWN: u8 = 0x7E;
    pub const RESET: u8 = 0xD0;
    pub const GET_COVER: u8 = 0xDC;
    pub const GET_VERSION: u8 = 0xEA;
}

/// (send length, reply length) per command: a length of -1 means a
/// length byte comes first (the table of Linux's `via-pmu.c`).
#[rustfmt::skip]
pub const LENGTHS: [[i8; 2]; 256] = {
    const A: [i8; 2] = [-1, 0];
    const B: [i8; 2] = [-1, -1];
    const C: [i8; 2] = [0, -1];
    [
        // 0x00
        A, A, A, A, A, A, A, A, B, B, B, B, B, B, B, B,
        // 0x10
        [1, 0], [1, 0], A, A, A, A, A, A, C, C, C, C, C, C, C, C,
        // 0x20
        A, [0, 0], [2, 0], [1, 0], [1, 0], A, A, A, C, C, A, C, C, A, A, A,
        // 0x30
        [4, 0], [20, 0], A, [3, 0], A, A, A, A, [0, 4], [0, 20], [2, -1], [2, 1], [3, -1], B, B, [4, 0],
        // 0x40
        [1, 0], [1, 0], A, A, A, A, A, A, [0, 1], [0, 1], B, [1, 0], [1, 0], B, B, B,
        // 0x50
        [1, 0], [0, 0], [2, -1], [2, -1], A, B, B, B, [0, 1], [0, 1], B, [1, 0], [1, 0], B, B, B,
        // 0x60
        [2, 0], A, [2, 0], [0, 1], B, B, B, B, C, C, C, C, C, C, C, C,
        // 0x70
        // (0x7E shut down and 0x7F sleep carry 'MATT', four bytes with no
        // length byte; the Mac OS reads one byte back, taken as a length
        // byte of 0. 0x7A-0x7D take a length byte each way.)
        [1, 0], [1, 0], [1, 0], [1, 0], A, A, A, A, C, C, B, B, B, B, [4, -1], [4, -1],
        // 0x80 (0x8F, power events, and its neighbours take a length byte
        // each way. As C, the Mac OS 9.2.2's 0x8F at the Finder put the
        // length byte where the next command belongs: every packet after it
        // was misread, the Shut Down's 0x7E 'MATT' among them, and the
        // machine never powered off.)
        // 0x82 carries nothing: the Mac OS sends it after 0x80 and its four
        // bytes and goes straight on to the next command (as A it took that
        // command, 0xDC, for a length of 220 and swallowed the rest). Its
        // reply was not seen: none is given.
        [4, 0], A, [0, 0], A, A, A, A, A, [0, 5], B, B, B, B, B, B, B,
        // 0x90
        [1, 0], [0, 0], A, A, A, A, A, A, [0, 1], [0, 1], B, B, B, B, B, B,
        // 0xA0
        [2, 0], [2, 0], [2, 0], [4, 0], A, [0, 0], A, A, [0, 1], [0, 1], B, B, B, B, B, B,
        // 0xB0
        A, A, A, A, A, A, A, A, B, B, B, B, B, B, B, B,
        // 0xC0
        A, A, A, A, A, A, A, A, B, B, B, B, B, B, B, B,
        // 0xD0
        [0, 0], A, A, A, A, A, A, A, [1, 1], [1, 1], B, B, [0, 1], [0, -1], B, B,
        // 0xE0
        A, [4, 0], [0, 1], A, A, [4, 0], A, A, [3, -1], B, [0, 1], B, [0, -1], B, B, [0, 0],
        // 0xF0
        A, A, A, A, A, A, A, A, B, B, B, B, B, B, B, B,
    ]
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Phase {
    /// Waiting for the Mac's TREQ.
    Idle,
    /// A byte was moved; TACK is low until TREQ rises.
    Acked,
}

/// The PMU.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Pmu {
    /// Extended parameter RAM (256 bytes).
    #[serde(with = "crate::state::array")]
    pub pram: [u8; 256],
    /// Seconds since 1 January 1904 (local time).
    pub clock: u32,
    clock_cycles: u32,
    pub intr_mask: u8,
    /// The environment byte (`0xDC`, Linux's PMU_GET_COVER). Open
    /// Firmware's power-management package tests bit 1 for `(case-closed?)`
    /// and bit 2 for `ac-power?`; without AC power it prints "The battery
    /// capacity is: n percent" in its banner. A desktop is always on AC.
    pub environment: u8,
    phase: Phase,
    delay: u32,
    /// The packet coming in from the Mac.
    rx: Vec<u8>,
    /// Bytes the packet still needs (`None`: the length byte is next).
    need: Option<usize>,
    /// Reply bytes still to go out.
    tx: VecDeque<u8>,
    /// Shutdown or reset requested.
    pub shutdown: bool,
    pub reset_requested: bool,
    /// Every packet received and its reply (for diagnostics).
    pub history: Vec<(Vec<u8>, Vec<u8>)>,
    /// The last 256 bytes received, as they came (diagnostics: shows a
    /// packet whose length was misjudged).
    pub raw: VecDeque<u8>,
}

/// Device cycles (7,833,600 a second, as on the G3) per second.
pub const SECOND_CYCLES: u32 = 7_833_600;

impl Pmu {
    pub fn new() -> Pmu {
        Pmu {
            pram: [0; 256],
            clock: 0,
            clock_cycles: 0,
            intr_mask: 0,
            environment: ENV_AC_POWER,
            phase: Phase::Idle,
            delay: 0,
            rx: Vec::new(),
            need: None,
            tx: VecDeque::new(),
            shutdown: false,
            reset_requested: false,
            history: Vec::new(),
            raw: VecDeque::new(),
        }
    }

    /// Run the handshake and the clock for `cycles` device cycles.
    pub fn advance(&mut self, cycles: u32, via: &mut Via6522) {
        self.clock_cycles += cycles;
        while self.clock_cycles >= SECOND_CYCLES {
            self.clock_cycles -= SECOND_CYCLES;
            self.clock = self.clock.wrapping_add(1);
        }
        let treq = via.pb_pins() & TREQ == 0;
        match self.phase {
            Phase::Idle => {
                if !treq {
                    self.delay = 0;
                    return;
                }
                self.delay += cycles;
                if self.delay < BYTE_DELAY {
                    return;
                }
                if via.acr & 0x10 != 0 {
                    // Shift out: the Mac's byte.
                    let b = via.sr;
                    self.take(b);
                } else {
                    // Shift in: the next reply byte (0 when there is none).
                    via.sr = self.tx.pop_front().unwrap_or(0);
                }
                via.pb_in &= !TACK;
                via.raise(IRQ_SR);
                self.phase = Phase::Acked;
            }
            Phase::Acked => {
                if !treq {
                    via.pb_in |= TACK;
                    self.phase = Phase::Idle;
                    self.delay = 0;
                }
            }
        }
    }

    /// True while a byte is moving between the Mac and the PMU (the Mac
    /// holds TREQ, or TACK has not been released): the handshake's delays
    /// are counted in the device cycles given to [`Pmu::advance`], so the
    /// machine brings its devices up to date in short steps meanwhile.
    pub fn busy(&self, via: &Via6522) -> bool {
        self.phase != Phase::Idle || via.pb_pins() & TREQ == 0
    }

    /// The idle line levels: TACK high.
    pub fn connect(&self, via: &mut Via6522) {
        via.pb_in |= TACK;
    }

    fn take(&mut self, b: u8) {
        if self.raw.len() >= 256 {
            self.raw.pop_front();
        }
        self.raw.push_back(b);
        if self.rx.is_empty() {
            self.tx.clear();
            self.rx.push(b);
            let send = LENGTHS[usize::from(b)][0];
            self.need = if send < 0 { None } else { Some(send as usize) };
        } else if self.need.is_none() {
            self.need = Some(usize::from(b));
        } else {
            self.rx.push(b);
        }
        if self.need.is_some_and(|n| self.rx.len() > n) {
            let packet = std::mem::take(&mut self.rx);
            self.need = None;
            let data = self.execute(packet[0], &packet[1..]);
            let reply_len = LENGTHS[usize::from(packet[0])][1];
            let mut out: Vec<u8> = Vec::new();
            if reply_len < 0 {
                out.push(data.len() as u8);
                out.extend_from_slice(&data);
            } else {
                let n = reply_len as usize;
                out.extend(data.iter().copied().chain(std::iter::repeat(0)).take(n));
            }
            if self.history.len() < 4096 {
                self.history.push((packet, out.clone()));
            }
            self.tx = out.into();
        }
    }

    /// Carry out a command; the reply's data bytes.
    fn execute(&mut self, c: u8, d: &[u8]) -> Vec<u8> {
        match c {
            cmd::READ_RTC => self.clock.to_be_bytes().to_vec(),
            cmd::SET_RTC if d.len() >= 4 => {
                self.clock = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
                Vec::new()
            }
            cmd::READ_XPRAM if d.len() >= 2 => {
                let (a, n) = (usize::from(d[0]), usize::from(d[1]));
                (0..n).map(|k| self.pram[(a + k) & 0xFF]).collect()
            }
            cmd::WRITE_XPRAM if d.len() >= 2 => {
                let a = usize::from(d[0]);
                let n = usize::from(d[1]).min(d.len() - 2);
                for k in 0..n {
                    self.pram[(a + k) & 0xFF] = d[2 + k];
                }
                Vec::new()
            }
            cmd::SET_INTR_MASK => {
                self.intr_mask = d.first().copied().unwrap_or(0);
                Vec::new()
            }
            cmd::INT_ACK => vec![0],
            cmd::GET_COVER => vec![self.environment],
            cmd::GET_VERSION => vec![0x0C],
            // The PMU powers off only for the signature.
            cmd::SHUTDOWN => {
                self.shutdown |= d == b"MATT";
                Vec::new()
            }
            cmd::RESET => {
                self.reset_requested = true;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

impl Default for Pmu {
    fn default() -> Self {
        Pmu::new()
    }
}
