//! The Cuda microcontroller on the VIA: ADB, real-time clock, PRAM and the
//! I2C bus that carries the DIMM serial-presence-detect EEPROMs.
//!
//! Port B lines: PB3 = TREQ (Cuda to Mac, low while Cuda has data), PB4 =
//! TACK, PB5 = TIP (both Mac to Cuda, TIP low while a transaction runs, TACK
//! toggles once per byte). Idle is TIP = TACK = 1, TREQ = 1. The handshake
//! follows Linux `via-cuda.c`: a packet is sent by loading the shift register
//! (ACR: shift out, external clock), dropping TIP, and toggling TACK for each
//! further byte; raising TIP and TACK ends it. Cuda then asserts TREQ and
//! shifts in the first reply byte; the Mac reads it, drops TIP and toggles
//! TACK for each next byte until TREQ goes high with the last one.
//!
//! Packets are `type, command, data...` (type 1 = pseudo, 0 = ADB); replies
//! are `type, flags, command, data...`.

use crate::via6522::IRQ_SR;
use crate::{AdbTransceiver, Via6522};

/// The flag byte of an ADB reply when no device answered (bit 1, the
/// time-out bit). Darwin's `AppleCuda` goes by it alone: with another
/// value every address from 1 to 15 counts as taken when `IOADBController`
/// probes the bus, and it stops with "ADB: Cannot find a free ADB slot for
/// reassignment!". The Mac OS accepts either (it goes by the data).
pub const ADB_NO_ANSWER: u8 = 0x02;

const TREQ: u8 = 0x08;
const TACK: u8 = 0x10;
const TIP: u8 = 0x20;
/// Cycles one byte takes to shift (the SR flag appears this much later).
const BYTE_CYCLES: i32 = 40;
/// Cycles from the end of the Mac's packet to TREQ for Cuda's answer (50
/// microseconds; the real chip also takes its time, to run the command).
/// See [`Cuda::answer`].
const ANSWER_CYCLES: u32 = 392;
/// How long a packet of Cuda's own waits for the Mac to take the last
/// shift-register interrupt before it starts regardless: 10 ms.
const SR_WAIT_CYCLES: u32 = 78_336;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum State {
    Idle,
    /// TACK dropped with TIP high: the start-up synchronisation.
    Sync,
    /// The Mac is sending a packet.
    FromMac,
    /// Cuda is delivering a reply.
    ToMac,
}

/// Device cycles in a second of guest time (the machine's device clock,
/// 7.8336 MHz: ten times the VIA's 783.36 kHz; `FRAME_CYCLES` is a 60th).
pub const SECOND_CYCLES: u32 = 7_833_600;

/// Where the PRAM's 256 bytes are in the controller's memory, as
/// `READ_MCU_MEM` and `WRITE_MCU_MEM` address it.
const CUDA_PRAM: usize = 0x100;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Cuda {
    state: State,
    rx: Vec<u8>,
    reply: Vec<u8>,
    pos: usize,
    treq: bool,
    pb: u8,
    sr_out: Option<u8>,
    /// The Mac started a packet while Cuda's own was waiting: Cuda wins and
    /// presents its packet again when the Mac lets go of TIP.
    collided: bool,
    /// A byte transfer in flight: cycles left and the byte to shift in (None
    /// for a byte shifted out by the Mac).
    pending: Option<(i32, Option<u8>)>,
    /// The answer to the Mac's packet is not announced yet (`ToMac` with
    /// TREQ still high): TREQ goes low, and the dummy byte is shifted, in
    /// this many cycles. The Blue and White G3's boot ROM raises TIP and
    /// TACK after its last byte and waits for TREQ to be high before it
    /// waits for the interrupt (`FFF84D94`): with TREQ low at once, as
    /// this model had it, it waited for ever.
    #[serde(default)]
    answer: Option<u32>,
    /// Seconds since 1904 for the clock commands.
    pub seconds: u32,
    pub pram: Vec<u8>,
    /// The start-up disk chosen from outside: the four bytes put at PRAM
    /// `$78` when the Mac first reads them with the extended PRAM signed
    /// (`NuMc`). On a blank PRAM the ROM first signs it and sets its
    /// defaults, which would wipe a record already there.
    #[serde(skip)]
    pub startup_record: Option<[u8; 4]>,
    /// SPD EEPROM images of the DIMM slots, by I2C address `0xA0 + 2 * n`.
    pub dimms: Vec<Option<Vec<u8>>>,
    /// An I2C request to an address nothing answers at gets an error
    /// packet (`[2, 5, 1, command]`: error, "I2C error", the packet type,
    /// the command) and not an empty answer. The Blue and White G3's boot
    /// ROM reads its first answer byte as the packet type and takes 2 as
    /// "nobody there"; after an empty answer it waited for data for ever.
    /// Off for the Beige G3, whose ROM was brought up on empty answers.
    #[serde(default)]
    pub i2c_errors: bool,
    /// (request, reply) of the packets seen, the first 512.
    #[serde(skip)]
    pub packets: Vec<(Vec<u8>, Vec<u8>)>,
    /// The ADB bus: keyboard at address 2, mouse at 3.
    pub adb: AdbTransceiver,
    /// ADB autopoll (pseudo command 1): unsolicited packets for input.
    pub autopoll: bool,
    /// Key packets handed to the Mac (unsolicited or in answer to a poll).
    pub key_packets: u64,
    /// Port B changes with the state they arrived in (diagnostics, capped).
    #[serde(skip)]
    pub trace: Vec<String>,
    /// The Mac asked for a system reset (pseudo command `$11`) or to be
    /// switched off (`$0A`); the machine takes these.
    pub reset_requested: bool,
    pub power_off: bool,
    /// The settings commands only store: autopoll rate (`$14`/`$16`), ADB
    /// device list (`$19`/`$1A`), one-second mode (`$1B`), power-up time
    /// (`$0B`), file-server flag (`$13`).
    pub auto_rate: u8,
    pub device_list: u16,
    pub one_second_mode: u8,
    pub power_up_time: u32,
    pub file_server: bool,
    /// The PRAM was written (for whoever keeps it between sessions).
    pub pram_dirty: bool,
    /// Device cycles towards the next clock second.
    second_accum: u32,
    /// A second has passed with one-second mode on: the one-second packet
    /// goes out when the bus is next idle.
    #[serde(skip)]
    tick_due: bool,
    /// Cycles a packet of Cuda's own has waited for the Mac to take the
    /// last shift-register interrupt ([`Cuda::autopoll_check`]).
    #[serde(skip)]
    sr_wait: u32,
    /// One-second packets handed to the Mac.
    pub tick_packets: u64,
    /// The keys that are down now (ADB key codes). The keyboard reports
    /// them again after a bus reset or a flush, as a real keyboard's
    /// rescanned key matrix does: a key held since power-on (Shift for
    /// "extensions off") is otherwise only ever seen by the first reader
    /// of the keyboard, Open Firmware.
    held: Vec<u8>,
}

impl Default for Cuda {
    fn default() -> Self {
        Cuda::new()
    }
}

impl Cuda {
    pub fn new() -> Cuda {
        Cuda {
            state: State::Idle,
            rx: Vec::new(),
            reply: Vec::new(),
            pos: 0,
            treq: false,
            pb: TIP | TACK | TREQ,
            sr_out: None,
            collided: false,
            pending: None,
            answer: None,
            seconds: 0xB000_0000,
            pram: vec![0; 256],
            startup_record: None,
            dimms: vec![None; 8],
            i2c_errors: false,
            packets: Vec::new(),
            adb: AdbTransceiver::new(),
            autopoll: false,
            key_packets: 0,
            trace: Vec::new(),
            reset_requested: false,
            power_off: false,
            auto_rate: 11,
            device_list: 0xFFFF,
            one_second_mode: 0,
            power_up_time: 0,
            file_server: false,
            pram_dirty: false,
            second_accum: 0,
            tick_due: false,
            sr_wait: 0,
            tick_packets: 0,
            held: Vec::new(),
        }
    }

    /// PRAM from `at` to its end, as a read command streams it.
    fn pram_from(&mut self, at: usize) -> &[u8] {
        const RECORD: usize = crate::rtc::STARTUP_RECORD as usize;
        // (The LC 580's ROM reads the whole PRAM once it is signed.)
        if matches!(at, 0 | RECORD) && self.pram[crate::rtc::XPRAM_SIG] == *b"NuMc" {
            if let Some(r) = self.startup_record.take() {
                self.pram[RECORD..RECORD + 4].copy_from_slice(&r);
                self.pram_dirty = true;
            }
        }
        self.pram.get(at..).unwrap_or(&[])
    }

    /// The Mac's processor was reset (Cuda's own reset line, the reset
    /// button, the emulator's Reset): a packet half sent or an answer not
    /// collected is dropped, and autopoll and the one-second packets stop
    /// until the ROM asks for them again. The clock, the PRAM and the ADB
    /// devices stay. The LC 580's ROM sends its first packet without
    /// looking at TREQ (`$408B3B12`): an answer left from before the reset
    /// (Cuda's to the restart command itself, or to a clock read) took its
    /// bytes as a collision and it waited for ever on a black screen.
    pub fn host_reset(&mut self, via: &mut Via6522) {
        self.state = State::Idle;
        self.rx.clear();
        self.reply.clear();
        self.pos = 0;
        self.treq = false;
        self.sr_out = None;
        self.collided = false;
        self.pending = None;
        self.answer = None;
        self.autopoll = false;
        self.one_second_mode = 0;
        self.tick_due = false;
        self.sr_wait = 0;
        self.reset_requested = false;
        via.pb_in |= TREQ;
        self.pb_changed(via);
    }

    /// A key of the ADB keyboard went down or up (ADB key code).
    pub fn key_event(&mut self, code: u8, down: bool) {
        let code = code & 0x7F;
        self.held.retain(|c| *c != code);
        if down {
            self.held.push(code);
        }
        self.adb.key_event(code, down);
    }

    /// Advance the real-time clock by `cycles` device cycles (the
    /// machine's 7.8336 MHz device clock: [`SECOND_CYCLES`] a second).
    pub fn tick_clock(&mut self, cycles: u32) {
        const HZ: u32 = SECOND_CYCLES;
        self.second_accum += cycles;
        while self.second_accum >= HZ {
            self.second_accum -= HZ;
            self.seconds = self.seconds.wrapping_add(1);
            self.tick_due = self.one_second_mode != 0;
        }
    }

    /// The Mac wrote the shift register.
    pub fn sr_written(&mut self, value: u8) {
        if self.trace.len() >= 600 {
            self.trace.drain(..300);
        }
        self.trace.push(format!("SR<-{value:02x}"));
        self.sr_out = Some(value);
    }

    /// Port B changed: run the handshake. Updates the TREQ input and shifts
    /// bytes into the VIA's shift register as needed.
    pub fn pb_changed(&mut self, via: &mut Via6522) {
        let pb = via.pb_pins();
        let old = self.pb;
        self.pb = pb;
        if pb != old {
            if self.trace.len() >= 600 {
                self.trace.drain(..300);
            }
            self.trace.push(format!(
                "{old:02x}->{pb:02x} {:?} acr={:02x}",
                self.state, via.acr
            ));
        }
        let rose = |bit: u8| pb & bit != 0 && old & bit == 0;
        let fell = |bit: u8| pb & bit == 0 && old & bit != 0;
        if fell(TACK) && pb & TIP != 0 && self.state != State::Sync {
            // Synchronise (TACK dropped with TIP high), whatever Cuda was
            // doing: a reply nobody collected is thrown away. The Mac OS ROM
            // starts this way while the answer to Open Firmware's last
            // request is still waiting. TREQ is asserted and a byte clocked.
            self.state = State::Sync;
            self.reply.clear();
            self.rx.clear();
            self.pos = 0;
            self.collided = false;
            self.sr_out = None;
            self.pending = None;
            self.answer = None;
            self.treq = true;
            via.sr = 0;
            via.raise(IRQ_SR);
            via.pb_in &= !TREQ;
            return;
        }
        match self.state {
            State::Idle => {
                if fell(TIP) && pb & TACK != 0 {
                    self.state = State::FromMac;
                    self.rx.clear();
                    self.take_byte();
                }
            }
            State::Sync => {
                if rose(TACK) {
                    // TREQ goes away at once; the interrupt that ends the
                    // synchronisation comes after the Mac has had time to
                    // read the shift register for the first one. The Mac OS
                    // ROM's start-up code does that read a few instructions
                    // after raising TACK, then waits for this interrupt in a
                    // counted loop and stops for good if it never comes.
                    self.state = State::Idle;
                    self.treq = false;
                    self.pending = Some((ANSWER_CYCLES as i32, Some(0)));
                }
            }
            State::FromMac => {
                if (pb ^ old) & TACK != 0 {
                    self.take_byte();
                }
                if rose(TIP) {
                    let packet = std::mem::take(&mut self.rx);
                    let answer = self.process(&packet);
                    if self.packets.len() < 512 {
                        self.packets.push((packet, answer.clone()));
                    }
                    if answer.is_empty() {
                        self.state = State::Idle;
                        via.pb_in |= TREQ;
                        return;
                    }
                    self.reply = answer;
                    // The answer is announced a little later (`advance`):
                    // TREQ low and a dummy byte shifted in. The reply
                    // follows when the Mac drops TIP and toggles TACK.
                    self.pos = 0;
                    self.sr_out = None;
                    self.state = State::ToMac;
                    self.treq = false;
                    self.answer = Some(ANSWER_CYCLES);
                }
            }
            State::ToMac => {
                if fell(TIP) && self.pos == 0 && self.sr_out.is_some() && via.acr & 0x10 != 0 {
                    // A collision: the Mac shifted out the first byte of a
                    // packet of its own. Cuda ignores it and keeps TREQ low;
                    // the Mac sees that, raises TIP and reads Cuda's packet.
                    // (The byte is kept for a Mac that does not look.)
                    self.rx.clear();
                    self.rx.extend(self.sr_out.take());
                    self.collided = true;
                    self.schedule(None);
                } else if self.collided && pb & TIP == 0 && (pb ^ old) & TACK != 0 {
                    // The Mac did not look at TREQ and sends on: its packet
                    // is taken, and Cuda's own dropped. The PDM Power
                    // Macs' ROM does so with the first packet of a start
                    // (`$408065CE`), and when the System has restarted by
                    // a jump into the ROM (Mac OS 8 and 9 do, to turn
                    // 32-bit addressing on), the one-second packet of the
                    // run before is waiting: with no interrupt for the
                    // second byte the ROM waited for ever.
                    self.collided = false;
                    self.reply.clear();
                    self.treq = false;
                    self.state = State::FromMac;
                    self.take_byte();
                } else if self.collided {
                    if rose(TIP) {
                        self.collided = false;
                        self.rx.clear();
                        self.schedule(Some(0));
                    }
                    via.pb_in &= !TREQ;
                    return;
                } else if self.answer.is_some() {
                    // Not announced yet: nothing to read.
                } else if fell(TIP) || ((pb ^ old) & TACK != 0 && pb & TIP == 0) {
                    // Next byte requested; TREQ goes away with the last one.
                    let b = self.reply.get(self.pos).copied().unwrap_or(0xFF);
                    self.pos += 1;
                    if self.pos >= self.reply.len() {
                        self.treq = false;
                    }
                    self.schedule(Some(b));
                }
                if rose(TIP) && !self.collided && self.answer.is_none() {
                    // The end of the packet is acknowledged with one more
                    // shift-register interrupt (Linux's `read_done` state).
                    self.state = State::Idle;
                    self.treq = false;
                    self.reply.clear();
                    self.schedule(Some(0));
                }
            }
        }
        via.pb_in = (via.pb_in & !TREQ) | if self.treq { 0 } else { TREQ };
    }

    fn take_byte(&mut self) {
        if let Some(b) = self.sr_out.take() {
            self.rx.push(b);
            self.schedule(None);
        }
    }

    /// With autopoll on and the bus idle, hand over input from an ADB
    /// device as an unsolicited packet: TREQ goes low with a dummy byte, the
    /// Mac then reads `0, 0x40, command, data...` the usual way.
    ///
    /// Not while the shift register's interrupt flag is still up from the
    /// byte before: the interrupt that closes a packet comes 5 microseconds
    /// before the bus is idle again, and a new packet's attention byte on
    /// top of it is one interrupt to the Mac, which reads the register
    /// once, takes the packet as closed and never collects the new one
    /// (TREQ stays low and the keyboard and mouse are dead from then on;
    /// seen on the Blue and White G3 under Mac OS 9.2.2 with two key
    /// packets in a row). After [`SR_WAIT_CYCLES`] it goes ahead anyway (a
    /// Mac that polls TREQ without reading the register).
    fn autopoll_check(&mut self, cycles: u32, via: &mut Via6522) {
        if via.ifr & IRQ_SR != 0 && self.sr_wait < SR_WAIT_CYCLES {
            self.sr_wait += cycles;
            return;
        }
        self.sr_wait = 0;
        if self.tick_due && self.state == State::Idle {
            self.tick_due = false;
            self.tick_packets += 1;
            // The Mac OS's Cuda manager (68k ROM $AF2A, handler $B0AA)
            // takes an unsolicited pseudo packet with command 3 (the shape
            // of a GET_TIME reply) as the one-second interrupt and sets
            // `Time` from its four data bytes; a timer packet (type 3) only
            // ticks. Mode 3, the one the Mac OS chooses, carries the time.
            self.reply = if self.one_second_mode == 3 {
                [vec![1, 0, 3], self.seconds.to_be_bytes().to_vec()].concat()
            } else {
                vec![3, 0, 0]
            };
            if self.packets.len() < 512 {
                self.packets.push((vec![0xFF], self.reply.clone()));
            }
            self.pos = 0;
            // (A byte the Mac has just written stays: if it drops TIP now
            // for a packet of its own, that is a collision.)
            self.state = State::ToMac;
            self.treq = true;
            via.pb_in &= !TREQ;
            self.schedule(Some(0));
            return;
        }
        if !self.autopoll || self.state != State::Idle || self.adb.pending_input_address().is_none()
        {
            return;
        }
        let Some((cmd, data)) = self.adb.egret_autopoll() else {
            return;
        };
        self.key_packets += 1;
        self.reply = [vec![0, 0x40, cmd], data].concat();
        self.packets.push((vec![0xFF], self.reply.clone()));
        self.pos = 0;
        self.state = State::ToMac;
        self.treq = true;
        via.pb_in &= !TREQ;
        self.schedule(Some(0));
    }

    /// The state in one line (diagnostics).
    pub fn debug(&self) -> String {
        format!(
            "state={:?} treq={} pos={} reply={:02x?} pb={:02x} autopoll={} adb_pending={:?}",
            self.state,
            self.treq,
            self.pos,
            self.reply,
            self.pb,
            self.autopoll,
            self.adb.pending_input_address()
        )
    }

    /// Hold keys down (ADB key codes: 0x37 Command, 0x3A Option, 0x1F O,
    /// 0x03 F...): their key-down events queue for the keyboard.
    pub fn hold_keys(&mut self, codes: &[u8]) {
        for c in codes {
            self.key_event(*c, true);
        }
    }

    /// Type text on the ADB keyboard: every character becomes a key-down and
    /// a key-up, with Shift held where a US keyboard needs it (see
    /// [`adb_key`]; characters without a key are skipped).
    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            if let Some((code, shift)) = adb_key(ch) {
                if shift {
                    self.adb.key_event(0x38, true);
                }
                self.adb.key_event(code, true);
                self.adb.key_event(code, false);
                if shift {
                    self.adb.key_event(0x38, false);
                }
            }
        }
    }

    /// Release keys.
    pub fn release_keys(&mut self, codes: &[u8]) {
        for c in codes {
            self.key_event(*c, false);
        }
    }

    /// True while a packet is moving in either direction, or one of Cuda's
    /// own waits to be read: the machine then steps its devices finely
    /// (see `BeigeG3::slice`).
    pub fn busy(&self) -> bool {
        self.state != State::Idle || self.pending.is_some() || self.treq
    }

    fn schedule(&mut self, value: Option<u8>) {
        self.pending = Some((BYTE_CYCLES, value));
    }

    /// Advance time by `cycles` (68k bus cycles); completes a byte transfer.
    pub fn advance(&mut self, cycles: u32, via: &mut Via6522) {
        let Some((left, value)) = self.pending else {
            match self.answer {
                Some(n) if n > cycles => self.answer = Some(n - cycles),
                Some(_) => {
                    // The answer is ready: TREQ and the dummy byte.
                    self.answer = None;
                    self.treq = true;
                    via.pb_in &= !TREQ;
                    self.schedule(Some(0));
                }
                None => self.autopoll_check(cycles, via),
            }
            return;
        };
        let left = left - cycles as i32;
        if left > 0 {
            self.pending = Some((left, value));
            return;
        }
        self.pending = None;
        if let Some(v) = value {
            via.sr = v;
        }
        via.raise(IRQ_SR);
    }

    /// Execute one packet and build the reply (what the shift-register
    /// transfer carries; public so a board's tests can ask its Cuda directly).
    pub fn process(&mut self, p: &[u8]) -> Vec<u8> {
        let kind = p.first().copied().unwrap_or(0);
        let cmd = p.get(1).copied().unwrap_or(0);
        if p.len() < 2 {
            // Not a packet (an aborted transfer): nothing to answer.
            return Vec::new();
        }
        if kind == 0 {
            // ADB: [0, command, listen data...].
            let keyboard = self.adb.keyboard.as_ref().map_or(2, |k| k.address);
            if cmd == 0 || cmd == keyboard << 4 | 1 {
                // A bus reset, or a flush of the keyboard: the keys that
                // are down are reported (again) afterwards.
                for c in self.held.clone() {
                    self.adb.key_event(c, true);
                }
            }
            return match self.adb.egret_command(cmd, p.get(2..).unwrap_or(&[])) {
                Some(data) => [vec![0, 0, cmd], data].concat(),
                // No device answered: the time-out flag.
                None => vec![0, ADB_NO_ANSWER, cmd],
            };
        }
        if kind != 1 {
            return vec![kind, 2, cmd];
        }
        let mut r = vec![1, 0, cmd];
        let arg = |i: usize| p.get(i).copied().unwrap_or(0);
        match cmd {
            // WARM_START and the commands that need no state here.
            0x00 | 0x0D | 0x0E | 0x12 => {}
            // AUTOPOLL on/off.
            0x01 => self.autopoll = arg(2) != 0,
            // GET_TIME / SET_TIME: seconds since 1904.
            0x03 => r.extend_from_slice(&self.seconds.to_be_bytes()),
            0x09 => {
                if p.len() >= 6 {
                    self.seconds = u32::from_be_bytes([p[2], p[3], p[4], p[5]]);
                }
            }
            // GET_PRAM: from the address to the end (the Mac stops clocking
            // when it has enough). SET_PRAM: address, then the bytes.
            0x07 => {
                let a = usize::from(arg(2)) << 8 | usize::from(arg(3));
                r.extend_from_slice(self.pram_from(a));
            }
            0x0C => {
                let a = usize::from(arg(2)) << 8 | usize::from(arg(3));
                for (i, b) in p.iter().skip(4).enumerate() {
                    if let Some(slot) = self.pram.get_mut(a + i) {
                        *slot = *b;
                        self.pram_dirty = true;
                    }
                }
            }
            // READ_MCU_MEM / WRITE_MCU_MEM: the controller's own memory,
            // where PRAM is `$100`-`$1FF` (the PDM Power Macs' ROM reaches
            // the PRAM this way); elsewhere reads give nothing and writes
            // are dropped. A read streams to the end of PRAM; a write
            // wraps within it.
            0x02 => {
                let a = usize::from(arg(2)) << 8 | usize::from(arg(3));
                if (CUDA_PRAM..CUDA_PRAM + 0x100).contains(&a) {
                    r.extend_from_slice(self.pram_from(a - CUDA_PRAM));
                }
            }
            0x08 => {
                let a = usize::from(arg(2)) << 8 | usize::from(arg(3));
                if (CUDA_PRAM..CUDA_PRAM + 0x100).contains(&a) {
                    for (i, b) in p.iter().skip(4).enumerate() {
                        let at = (a - CUDA_PRAM + i) & 0xFF;
                        if let Some(slot) = self.pram.get_mut(at) {
                            *slot = *b;
                            self.pram_dirty = true;
                        }
                    }
                }
            }
            // POWERDOWN and RESET_SYSTEM: the machine acts on the flags.
            0x0A => self.power_off = true,
            0x11 => self.reset_requested = true,
            // Settings that are stored and read back.
            0x0B => {
                if p.len() >= 6 {
                    self.power_up_time = u32::from_be_bytes([p[2], p[3], p[4], p[5]]);
                }
            }
            0x13 => self.file_server = arg(2) != 0,
            0x14 => self.auto_rate = arg(2),
            0x16 => r.push(self.auto_rate),
            0x19 => self.device_list = u16::from(arg(2)) << 8 | u16::from(arg(3)),
            0x1A => r.extend_from_slice(&self.device_list.to_be_bytes()),
            0x1B => self.one_second_mode = arg(2),
            0x22 | 0x21 | 0x25 => match self.i2c(p) {
                Some(data) => r.extend(data),
                None if self.i2c_errors => return vec![2, 5, 1, cmd],
                None => {}
            },
            // Anything else is acknowledged (the firmware sends a few more
            // settings that need no state here).
            _ => {}
        }
        r
    }

    /// I2C: `[1, 0x25, addr_w, sub, addr_r]` (combined read) or `[1, 0x22/0x21,
    /// addr, sub, ...]`. A read returns the EEPROM bytes from the
    /// sub-address on (the Mac stops clocking when it has enough); `None`
    /// when nothing is at the address.
    fn i2c(&mut self, p: &[u8]) -> Option<Vec<u8>> {
        let addr = p.get(2).copied().unwrap_or(0) & 0xFE;
        let slot = usize::from(addr.wrapping_sub(0xA0) / 2);
        let spd = self.dimms.get(slot)?.as_ref()?;
        let sub = usize::from(p.get(3).copied().unwrap_or(0));
        Some(spd.iter().skip(sub).copied().collect())
    }
}

/// The unshifted characters of the US ADB keyboard by key code (the same
/// layout as the key map in Open Firmware's keyboard package); `0` marks a
/// code without a character.
const ADB_PLAIN: &[u8; 0x33] = b"asdfhgzxcv\0bqweryt123465=97-80]ou[ip\rlj'k;\\,/nm.\t `";
/// The same keys with Shift.
const ADB_SHIFT: &[u8; 0x33] = b"ASDFHGZXCV\0BQWERYT!@#$^%+(&_*)}OU{IP\rLJ\"K:|<?NM>\t ~";

/// The ADB key code of a character on a US keyboard and whether it needs
/// Shift: letters, digits, punctuation, space, tab and return (`\n` too).
pub fn adb_key(ch: char) -> Option<(u8, bool)> {
    let b = match ch {
        '\n' => b'\r',
        c if c.is_ascii() && c != '\0' => c as u8,
        _ => return None,
    };
    if let Some(i) = ADB_PLAIN.iter().position(|k| *k == b) {
        return Some((i as u8, false));
    }
    ADB_SHIFT
        .iter()
        .position(|k| *k == b)
        .map(|i| (i as u8, true))
}

/// The ADB key code of a character, ignoring Shift (see [`adb_key`]).
pub fn adb_key_code(ch: char) -> Option<u8> {
    adb_key(ch).map(|(code, _)| code)
}

/// The SPD EEPROM of a PC66 SDRAM DIMM of `mb` megabytes (32, 64, 128, 256):
/// 64-bit wide, one module bank, four internal banks.
pub fn spd_for_mb(mb: u32) -> Vec<u8> {
    let (rows, cols) = match mb {
        0..=32 => (11, 9),
        33..=64 => (12, 9),
        65..=128 => (12, 10),
        _ => (13, 10),
    };
    let mut spd = vec![0u8; 128];
    spd[..22].copy_from_slice(&[
        128, 8, 4, rows, cols, 1, 0x40, 0, 1, 0x0A, 0x0A, 0, 0x82, 8, 8, 1, 0x8F, 4, 6, 1, 1, 0x0E,
    ]);
    spd[63] = spd[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    spd
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive port B the way the firmware does and let the byte timers run.
    struct Rig {
        via: Via6522,
        cuda: Cuda,
    }

    impl Rig {
        fn new() -> Rig {
            let mut via = Via6522::new();
            via.write(2, TIP | TACK); // DDRB: TIP and TACK are outputs
            via.write(0, TIP | TACK);
            let mut cuda = Cuda::new();
            cuda.pb_changed(&mut via);
            Rig { via, cuda }
        }
        fn orb(&mut self, v: u8) {
            self.via.write(0, v);
            self.cuda.pb_changed(&mut self.via);
        }
        fn pb(&self) -> u8 {
            self.via.pb_pins()
        }
        fn tick(&mut self) {
            self.cuda.advance(100, &mut self.via);
        }
        fn send(&mut self, byte: u8) {
            self.via.write(10, byte);
            self.via.sr_written = false;
            self.cuda.sr_written(byte);
        }
        /// After the Mac's last byte and TIP high: TREQ is still high;
        /// Cuda announces its answer a little later (TREQ low; the dummy
        /// byte's interrupt is still to come).
        fn answered(&mut self) {
            assert_eq!(self.pb() & TREQ, TREQ, "TREQ high at the end of the packet");
            // The Mac has read the shift register after its last byte.
            self.via.read(10);
            for _ in 0..10 {
                if self.pb() & TREQ == 0 {
                    break;
                }
                assert!(self.via.ifr & IRQ_SR == 0, "no interrupt before TREQ");
                self.tick();
            }
            assert_eq!(self.pb() & TREQ, 0, "the answer is announced");
            assert!(self.via.ifr & IRQ_SR == 0, "its dummy byte comes later");
        }
    }

    #[test]
    fn the_start_up_sync_asserts_and_releases_treq() {
        let mut r = Rig::new();
        assert_eq!(r.pb() & TREQ, TREQ, "idle: TREQ high");
        r.orb(TIP); // drop TACK with TIP high
        assert_eq!(r.pb() & TREQ, 0, "TREQ asserted");
        r.tick();
        assert!(r.via.ifr & IRQ_SR != 0);
        r.via.read(10);
        r.orb(TIP | TACK);
        assert_eq!(r.pb() & TREQ, TREQ, "TREQ released");
        // The Mac OS ROM reads the shift register for the first interrupt
        // only now, a few instructions after raising TACK: the second
        // interrupt must not be there yet, or that read takes both and the
        // ROM's counted wait for the second one runs out.
        r.tick();
        assert!(r.via.ifr & IRQ_SR == 0, "not within 100 cycles");
        r.via.read(10);
        for _ in 0..3 {
            r.tick();
        }
        assert!(r.via.ifr & IRQ_SR != 0, "the second byte interrupts later");
    }

    #[test]
    fn a_packet_goes_out_and_the_reply_comes_back_byte_by_byte() {
        let mut r = Rig::new();
        r.cuda.dimms[0] = Some(spd_for_mb(64));
        let packet = [1u8, 0x25, 0xA0, 0x02, 0xA1];
        r.send(packet[0]);
        r.orb(TACK); // TIP low starts the packet
        r.tick();
        for b in &packet[1..] {
            r.send(*b);
            let t = r.pb() ^ TACK;
            r.orb(t & (TIP | TACK));
            r.tick();
        }
        r.orb(TIP | TACK); // end of packet
        assert_eq!(r.cuda.packets[0].0, packet);
        r.answered();
        r.tick();
        assert!(r.via.ifr & IRQ_SR != 0, "the dummy byte interrupts");
        r.via.read(10);
        // Drop TIP: the reply bytes follow, one per TACK toggle, until TREQ rises.
        r.orb(TACK);
        r.tick();
        let mut got = vec![r.via.sr];
        r.via.read(10);
        while r.pb() & TREQ == 0 && got.len() < 200 {
            let t = r.pb() ^ TACK;
            r.orb(t & TACK);
            r.tick();
            got.push(r.via.sr);
            r.via.read(10);
        }
        r.orb(TIP | TACK);
        assert_eq!(
            &got[..7],
            &[1, 0, 0x25, 4, 0x0C, 9, 1],
            "type, flags, command, SPD bytes 2-5"
        );
        assert_eq!(r.pb() & TREQ, TREQ);
    }

    /// Send a packet the way the firmware does (SR first, then TIP low, then
    /// one TACK toggle per byte) and read the whole reply.
    fn exchange(r: &mut Rig, packet: &[u8]) -> Vec<u8> {
        r.send(packet[0]);
        r.orb(TACK);
        r.tick();
        for b in &packet[1..] {
            r.send(*b);
            let t = r.pb() ^ TACK;
            r.orb(t & (TIP | TACK));
            r.tick();
        }
        r.orb(TIP | TACK);
        r.answered();
        r.tick();
        r.via.read(10);
        r.orb(TACK);
        r.tick();
        let mut got = vec![r.via.sr];
        r.via.read(10);
        while r.pb() & TREQ == 0 && got.len() < 64 {
            let t = r.pb() ^ TACK;
            r.orb(t & TACK);
            r.tick();
            got.push(r.via.sr);
            r.via.read(10);
        }
        r.orb(TIP | TACK);
        got
    }

    /// The Mac's processor is reset while Cuda's answer waits: the answer
    /// is dropped and the first packet after the reset, sent without a
    /// synchronisation (the LC 580's ROM), is taken and answered.
    #[test]
    fn a_reset_of_the_mac_drops_a_waiting_reply() {
        let mut r = Rig::new();
        r.cuda.autopoll = true;
        let packet = [1u8, 3];
        r.send(packet[0]);
        r.orb(TACK);
        r.tick();
        r.send(packet[1]);
        r.orb(0);
        r.tick();
        r.orb(TIP | TACK);
        r.answered();
        assert_eq!(r.pb() & TREQ, 0, "the reply is waiting");
        r.cuda.host_reset(&mut r.via);
        assert_eq!(r.pb() & TREQ, TREQ, "nothing waits after the reset");
        assert!(!r.cuda.autopoll, "autopoll waits for the ROM");
        for _ in 0..10 {
            r.tick();
        }
        r.via.read(10);
        r.cuda.pram[0x10] = 0xA8;
        let got = exchange(&mut r, &[1, 7, 0, 0x10]);
        assert_eq!(&got[..4], &[1, 0, 7, 0xA8], "GET_PRAM answered");
    }

    /// The Mac OS ROM starts by synchronising while the answer to Open
    /// Firmware's last request is still waiting: the reply is dropped, the
    /// handshake runs, and the next packet is answered normally.
    #[test]
    fn a_sync_while_a_reply_waits_drops_the_reply() {
        let mut r = Rig::new();
        // GET_TIME, sent but never read.
        let packet = [1u8, 3];
        r.send(packet[0]);
        r.orb(TACK);
        r.tick();
        r.send(packet[1]);
        r.orb(0);
        r.tick();
        r.orb(TIP | TACK);
        r.answered();
        r.tick();
        assert_eq!(r.pb() & TREQ, 0, "the reply is waiting");
        r.via.read(10);
        // TACK down with TIP up: the sync. TREQ stays asserted and a byte
        // is clocked; TACK up releases TREQ.
        r.orb(TIP);
        assert_eq!(r.pb() & TREQ, 0);
        assert!(r.via.ifr & IRQ_SR != 0);
        r.via.read(10);
        r.orb(TIP | TACK);
        assert_eq!(r.pb() & TREQ, TREQ, "TREQ released");
        r.tick();
        r.via.read(10);
        // The bus is usable again.
        r.cuda.seconds = 0x1234_5678;
        let got = exchange(&mut r, &[1, 3]);
        assert_eq!(&got[..7], &[1, 0, 3, 0x12, 0x34, 0x56, 0x78]);
    }

    #[test]
    fn the_adb_keyboard_answers_talk_register_3_and_queues_held_keys() {
        let mut r = Rig::new();
        // Talk R3 of address 2: the keyboard's address and handler id.
        assert_eq!(exchange(&mut r, &[0, 0x2F]), vec![0, 0, 0x2F, 0x62, 0x02]);
        // No device at address 5: the timeout flag.
        assert_eq!(exchange(&mut r, &[0, 0x5F]), vec![0, ADB_NO_ANSWER, 0x5F]);
        // Keys held at power-on come back from Talk R0, two at a time.
        r.cuda.hold_keys(&[0x37, 0x3A, 0x1F, 0x03]);
        assert_eq!(exchange(&mut r, &[0, 0x2C]), vec![0, 0, 0x2C, 0x37, 0x3A]);
        assert_eq!(exchange(&mut r, &[0, 0x2C]), vec![0, 0, 0x2C, 0x1F, 0x03]);
        assert_eq!(
            exchange(&mut r, &[0, 0x2C]),
            vec![0, ADB_NO_ANSWER, 0x2C],
            "nothing left"
        );
    }

    #[test]
    fn autopoll_delivers_key_events_unsolicited() {
        let mut r = Rig::new();
        r.cuda.hold_keys(&[0x37, 0x3A]);
        // Nothing arrives until autopoll is enabled.
        r.tick();
        assert_eq!(r.pb() & TREQ, TREQ);
        assert_eq!(exchange(&mut r, &[1, 1, 0xFF]), vec![1, 0, 1]);
        r.tick(); // the end-of-packet interrupt
        r.via.read(10);
        r.tick();
        assert_eq!(r.pb() & TREQ, 0, "Cuda asserts TREQ for the key packet");
        r.tick();
        r.via.read(10); // the dummy byte
        r.orb(TACK);
        r.tick();
        let mut got = vec![r.via.sr];
        while r.pb() & TREQ == 0 && got.len() < 16 {
            let t = r.pb() ^ TACK;
            r.orb(t & TACK);
            r.tick();
            got.push(r.via.sr);
        }
        r.orb(TIP | TACK);
        assert_eq!(
            got,
            vec![0, 0x40, 0x2C, 0x37, 0x3A],
            "ADB packet with the autopoll flag"
        );
        assert_eq!(r.pb() & TREQ, TREQ, "idle again");
    }

    /// Read one unsolicited packet the way the Mac does (TREQ low: the
    /// dummy byte, then a byte per TACK toggle until TREQ rises).
    fn read_unsolicited(r: &mut Rig) -> Vec<u8> {
        r.tick();
        assert_eq!(r.pb() & TREQ, 0, "Cuda asserts TREQ");
        r.tick();
        r.via.read(10); // the dummy byte
        r.orb(TACK);
        r.tick();
        let mut got = vec![r.via.sr];
        while r.pb() & TREQ == 0 && got.len() < 16 {
            let t = r.pb() ^ TACK;
            r.orb(t & TACK);
            r.tick();
            got.push(r.via.sr);
        }
        r.orb(TIP | TACK);
        // The interrupt that follows the end of the packet.
        r.tick();
        r.via.read(10);
        got
    }

    /// One-second mode 3 (what the Mac OS sets): every second Cuda sends
    /// the time as an unsolicited GET_TIME-shaped packet, which the Mac
    /// OS's Cuda manager stores into `Time`; mode 1 sends a timer packet.
    #[test]
    fn one_second_mode_sends_the_time_every_second() {
        let mut r = Rig::new();
        r.cuda.seconds = 0xB000_0000;
        r.cuda.tick_clock(SECOND_CYCLES);
        r.tick();
        assert_eq!(r.pb() & TREQ, TREQ, "mode 0: nothing is sent");
        assert_eq!(exchange(&mut r, &[1, 0x1B, 3]), vec![1, 0, 0x1B]);
        r.tick();
        r.via.read(10);
        r.cuda.tick_clock(SECOND_CYCLES);
        assert_eq!(
            read_unsolicited(&mut r),
            vec![1, 0, 3, 0xB0, 0, 0, 2],
            "the time, as a GET_TIME reply"
        );
        assert_eq!(r.pb() & TREQ, TREQ, "idle again");
        r.cuda.tick_clock(SECOND_CYCLES);
        assert_eq!(read_unsolicited(&mut r), vec![1, 0, 3, 0xB0, 0, 0, 3]);
        assert_eq!(r.cuda.tick_packets, 2);
        assert_eq!(exchange(&mut r, &[1, 0x1B, 1]), vec![1, 0, 0x1B]);
        r.tick();
        r.via.read(10);
        r.cuda.tick_clock(SECOND_CYCLES);
        assert_eq!(read_unsolicited(&mut r), vec![3, 0, 0], "a timer packet");
    }

    /// Open Firmware's via-cuda `write` when Cuda already has a packet
    /// waiting: the Mac shifts out its first byte and drops TIP, sees TREQ
    /// still low (a collision), reads the shift register, raises TIP, reads
    /// Cuda's packet and only then sends its own again. The waiting packet
    /// must survive and the aborted byte must not be taken for a request.
    /// Two key packets in a row: the second is not announced while the
    /// interrupt that closed the first is still pending (the Mac would see
    /// one interrupt for the two and never read the second packet).
    #[test]
    fn a_second_key_packet_waits_for_the_first_ones_last_interrupt() {
        let mut r = Rig::new();
        assert_eq!(exchange(&mut r, &[1, 1, 0xFF]), vec![1, 0, 1]);
        r.tick();
        r.via.read(10);
        // A key goes down and up, and another: two packets' worth.
        r.cuda.key_event(0x1F, true);
        r.cuda.key_event(0x1F, false);
        r.cuda.key_event(0x20, true);
        r.cuda.key_event(0x20, false);
        let read_packet = |r: &mut Rig| {
            assert_eq!(r.pb() & TREQ, 0, "a packet is announced");
            r.tick();
            assert!(r.via.ifr & IRQ_SR != 0, "the attention byte");
            r.via.read(10);
            r.orb(TACK);
            r.tick();
            let mut got = vec![r.via.sr];
            r.via.read(10);
            while r.pb() & TREQ == 0 && got.len() < 16 {
                let t = r.pb() ^ TACK;
                r.orb(t & TACK);
                r.tick();
                got.push(r.via.sr);
                r.via.read(10);
            }
            r.orb(TIP | TACK);
            got
        };
        r.tick();
        assert_eq!(read_packet(&mut r), vec![0, 0x40, 0x2C, 0x1F, 0x9F]);
        // The closing interrupt, which the Mac is slow to take: the second
        // packet holds off.
        r.tick();
        assert!(r.via.ifr & IRQ_SR != 0, "the closing interrupt");
        for _ in 0..20 {
            r.tick();
            assert_eq!(r.pb() & TREQ, TREQ, "no packet on top of the interrupt");
        }
        // The Mac reads the shift register: now it comes.
        r.via.read(10);
        r.tick();
        assert_eq!(read_packet(&mut r), vec![0, 0x40, 0x2C, 0x20, 0xA0]);
        // A Mac that never reads the register gets the next one after 10 ms.
        r.tick();
        assert!(r.via.ifr & IRQ_SR != 0);
        r.cuda.key_event(0x02, true);
        for _ in 0..SR_WAIT_CYCLES / 100 {
            r.tick();
        }
        assert_eq!(r.pb() & TREQ, TREQ, "still waiting");
        r.tick();
        r.tick();
        assert_eq!(r.pb() & TREQ, 0, "announced after the wait");
    }

    #[test]
    fn a_collision_keeps_cudas_packet_and_the_mac_retries_its_own() {
        let mut r = Rig::new();
        r.cuda.hold_keys(&[0x37, 0x3A]);
        assert_eq!(exchange(&mut r, &[1, 1, 0xFF]), vec![1, 0, 1]);
        r.tick();
        r.via.read(10);
        r.tick();
        assert_eq!(r.pb() & TREQ, 0, "the key packet is waiting");
        let seen = r.cuda.packets.len();
        // The Mac starts Talk R3 of the keyboard: shift out, first byte, TIP low.
        r.via.write(11, 0x1C);
        r.send(0x00);
        r.orb(TACK);
        r.tick();
        assert!(r.via.ifr & IRQ_SR != 0, "the byte shifted out");
        assert_eq!(r.pb() & TREQ, 0, "TREQ stays low: a collision");
        r.via.read(10);
        r.orb(TIP | TACK); // abort
        assert_eq!(r.cuda.packets.len(), seen, "no request was executed");
        assert_eq!(r.pb() & TREQ, 0);
        // Cuda presents its packet again: attention byte, then the data.
        r.via.write(11, 0x0C);
        r.tick();
        assert!(r.via.ifr & IRQ_SR != 0);
        r.via.read(10);
        r.orb(TACK);
        r.tick();
        let mut got = vec![r.via.sr];
        r.via.read(10);
        while r.pb() & TREQ == 0 && got.len() < 16 {
            let t = r.pb() ^ TACK;
            r.orb(t & TACK);
            r.tick();
            got.push(r.via.sr);
            r.via.read(10);
        }
        r.orb(TIP | TACK);
        assert_eq!(got, vec![0, 0x40, 0x2C, 0x37, 0x3A], "the key packet");
        // The end of the packet is acknowledged with one more interrupt.
        r.tick();
        assert!(r.via.ifr & IRQ_SR != 0);
        r.via.read(10);
        // Now the Mac's own packet goes through.
        r.via.write(11, 0x1C);
        assert_eq!(exchange(&mut r, &[0, 0x2F]), vec![0, 0, 0x2F, 0x62, 0x02]);
    }

    /// The PDM Power Macs' ROM sends the first packets of a start without
    /// looking at TREQ. One of Cuda's own that is waiting (the one-second
    /// packet of the system before a restart), or that comes between the
    /// Mac's first byte and TIP, gives way: the Mac's packet is taken
    /// whole and answered.
    #[test]
    fn a_mac_that_ignores_a_collision_sends_its_packet_all_the_same() {
        for waiting in [true, false] {
            let mut r = Rig::new();
            r.cuda.hold_keys(&[0x37]);
            assert_eq!(exchange(&mut r, &[1, 1, 0xFF]), vec![1, 0, 1]);
            r.tick();
            r.via.read(10);
            if waiting {
                r.tick();
                assert_eq!(r.pb() & TREQ, 0, "the key packet is waiting");
            }
            r.via.write(11, 0x1C);
            r.send(0x01);
            if !waiting {
                r.tick();
                assert_eq!(r.pb() & TREQ, 0, "the key packet came just now");
            }
            r.orb(TACK); // TIP low, whatever TREQ says
            r.tick();
            assert!(r.via.ifr & IRQ_SR != 0, "the first byte");
            r.send(0x01);
            r.orb(0);
            r.tick();
            assert!(r.via.ifr & IRQ_SR != 0, "the second byte ({waiting})");
            r.send(0x00);
            r.orb(TACK);
            r.tick();
            assert!(r.via.ifr & IRQ_SR != 0, "the third byte");
            r.orb(TIP | TACK);
            r.tick();
            let (sent, _) = r.cuda.packets.last().expect("a packet");
            assert_eq!(sent, &[1, 1, 0], "the Mac's packet ({waiting})");
        }
    }

    /// Shift held from power-on: Open Firmware reads the key-down first;
    /// the Mac OS ROM then resets the ADB bus and has to see the key again
    /// (it starts without extensions when Shift is down).
    #[test]
    fn a_held_key_is_reported_again_after_a_bus_reset_or_a_flush() {
        let mut r = Rig::new();
        r.cuda.key_event(0x38, true);
        // The first reader takes the key-down (Talk register 0 of device 2).
        assert_eq!(exchange(&mut r, &[0, 0x2C]), [0, 0, 0x2C, 0x38, 0xFF]);
        assert_eq!(
            exchange(&mut r, &[0, 0x2C])[..2],
            [0, ADB_NO_ANSWER],
            "nothing more"
        );
        // SendReset: the key is still down and is reported once more.
        exchange(&mut r, &[0, 0x00]);
        assert_eq!(exchange(&mut r, &[0, 0x2C]), [0, 0, 0x2C, 0x38, 0xFF]);
        // A flush of the keyboard does the same.
        exchange(&mut r, &[0, 0x21]);
        assert_eq!(exchange(&mut r, &[0, 0x2C]), [0, 0, 0x2C, 0x38, 0xFF]);
        // Once released (the key-up is read), a reset reports nothing.
        r.cuda.key_event(0x38, false);
        assert_eq!(exchange(&mut r, &[0, 0x2C]), [0, 0, 0x2C, 0xB8, 0xFF]);
        exchange(&mut r, &[0, 0x00]);
        assert_eq!(exchange(&mut r, &[0, 0x2C])[..2], [0, ADB_NO_ANSWER]);
    }

    #[test]
    fn characters_map_to_adb_keys_with_shift_where_needed() {
        assert_eq!(adb_key('a'), Some((0x00, false)));
        assert_eq!(adb_key('A'), Some((0x00, true)));
        assert_eq!(adb_key('o'), Some((0x1F, false)));
        assert_eq!(adb_key('f'), Some((0x03, false)));
        assert_eq!(adb_key('1'), Some((0x12, false)));
        assert_eq!(adb_key('.'), Some((0x2F, false)));
        assert_eq!(adb_key('+'), Some((0x18, true)));
        assert_eq!(adb_key('?'), Some((0x2C, true)));
        assert_eq!(adb_key('/'), Some((0x2C, false)));
        assert_eq!(adb_key('-'), Some((0x1B, false)));
        assert_eq!(adb_key(' '), Some((0x31, false)));
        assert_eq!(adb_key('\r'), Some((0x24, false)));
        assert_eq!(adb_key('\n'), Some((0x24, false)));
        assert_eq!(adb_key('\u{e9}'), None);
        assert_eq!(adb_key_code('X'), Some(0x07));
        // Typing a shifted character presses Shift around the key.
        let mut c = Cuda::new();
        c.type_text("+");
        assert_eq!(c.adb.pending_input_address(), Some(2));
    }

    #[test]
    fn an_aborted_one_byte_transfer_is_not_a_request() {
        let mut c = Cuda::new();
        assert!(c.process(&[0]).is_empty());
        assert!(c.process(&[]).is_empty());
    }

    #[test]
    fn a_missing_dimm_gives_an_empty_i2c_answer() {
        let mut c = Cuda::new();
        assert_eq!(c.process(&[1, 0x25, 0xA2, 2, 0xA3]), vec![1, 0, 0x25]);
        // The Blue and White G3's Cuda says so with an error packet.
        c.i2c_errors = true;
        assert_eq!(c.process(&[1, 0x25, 0xA2, 2, 0xA3]), vec![2, 5, 1, 0x25]);
        c.i2c_errors = false;
        c.dimms[1] = Some(spd_for_mb(32));
        assert_eq!(c.process(&[1, 0x25, 0xA2, 2, 0xA3])[3..6], [4, 11, 9]);
    }

    #[test]
    fn spd_checksums_and_sizes() {
        for (mb, rows, cols) in [(32, 11, 9), (64, 12, 9), (128, 12, 10), (256, 13, 10)] {
            let s = spd_for_mb(mb);
            assert_eq!((s[3], s[4]), (rows, cols));
            let bytes = (1u64 << rows) * (1 << cols) * u64::from(s[17]) * 8;
            assert_eq!(bytes, u64::from(mb) << 20, "{mb} MB");
            assert_eq!(s[63], s[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        }
    }

    /// The clock, PRAM and settings pseudo commands, and the two that the
    /// machine acts on (reset, power down).
    #[test]
    fn pseudo_commands_set_and_read_the_clock_pram_and_settings() {
        let mut r = Rig::new();
        // SET_TIME then GET_TIME.
        assert_eq!(
            exchange(&mut r, &[1, 0x09, 0xB7, 0x01, 0x02, 0x03]),
            vec![1, 0, 0x09]
        );
        assert_eq!(
            exchange(&mut r, &[1, 0x03]),
            vec![1, 0, 0x03, 0xB7, 0x01, 0x02, 0x03]
        );
        // The clock runs: one second per 7,833,600 device cycles.
        r.cuda.tick_clock(SECOND_CYCLES * 3 + 100);
        assert_eq!(r.cuda.seconds, 0xB701_0206);
        // SET_PRAM at $10, then GET_PRAM from $0F (it streams to the end).
        assert!(!r.cuda.pram_dirty);
        assert_eq!(
            exchange(&mut r, &[1, 0x0C, 0x00, 0x10, 0xA8, 0x5A, 0xC3]),
            vec![1, 0, 0x0C]
        );
        assert!(r.cuda.pram_dirty);
        assert_eq!(&r.cuda.pram[0x10..0x13], &[0xA8, 0x5A, 0xC3]);
        let got = exchange(&mut r, &[1, 0x07, 0x00, 0x0F]);
        assert_eq!(&got[..7], &[1, 0, 0x07, 0x00, 0xA8, 0x5A, 0xC3]);
        // The start-up disk chosen from outside is there at the first read
        // of its record after the ROM has signed a blank PRAM and set its
        // defaults, and only then.
        r.cuda.startup_record = Some([0x18, 1, 0, 0]);
        let got = exchange(&mut r, &[1, 0x07, 0x00, 0x78]);
        assert_eq!(&got[3..7], &[0; 4], "not signed");
        exchange(&mut r, &[1, 0x0C, 0x00, 0x0C, b'N', b'u', b'M', b'c']);
        exchange(&mut r, &[1, 0x0C, 0x00, 0x78, 0, 0, 0, 0]);
        let got = exchange(&mut r, &[1, 0x02, 0x01, 0x78]);
        assert_eq!(&got[3..7], &[0x18, 1, 0, 0]);
        exchange(&mut r, &[1, 0x0C, 0x00, 0x78, 8]);
        let got = exchange(&mut r, &[1, 0x07, 0x00, 0x78]);
        assert_eq!(&got[3..7], &[8, 1, 0, 0], "the Mac's own choice stays");
        // A write past the end of PRAM is dropped.
        exchange(&mut r, &[1, 0x0C, 0x01, 0x00, 0xFF]);
        assert_eq!(r.cuda.pram.len(), 256);
        // The controller's memory: PRAM is $100-$1FF there. WRITE_MCU_MEM
        // at $102 lands in PRAM byte 2 (the PDM's SCSI IDs) and wraps at the
        // end; READ_MCU_MEM streams from it; elsewhere nothing is read or
        // written.
        exchange(&mut r, &[1, 0x08, 0x01, 0x02, 0x4F, 0x48]);
        assert_eq!(&r.cuda.pram[2..4], &[0x4F, 0x48]);
        exchange(&mut r, &[1, 0x08, 0x01, 0xFF, 0x11, 0x22]);
        assert_eq!((r.cuda.pram[0xFF], r.cuda.pram[0]), (0x11, 0x22));
        let got = exchange(&mut r, &[1, 0x02, 0x01, 0x02]);
        assert_eq!(&got[..5], &[1, 0, 0x02, 0x4F, 0x48]);
        assert_eq!(exchange(&mut r, &[1, 0x02, 0x00, 0x40]), vec![1, 0, 0x02]);
        exchange(&mut r, &[1, 0x08, 0x00, 0x02, 0x99]);
        assert_eq!(r.cuda.pram[2], 0x4F);
        // Autopoll rate and device list are stored and read back.
        exchange(&mut r, &[1, 0x14, 7]);
        assert_eq!(exchange(&mut r, &[1, 0x16]), vec![1, 0, 0x16, 7]);
        exchange(&mut r, &[1, 0x19, 0x00, 0x0C]);
        assert_eq!(exchange(&mut r, &[1, 0x1A]), vec![1, 0, 0x1A, 0x00, 0x0C]);
        exchange(&mut r, &[1, 0x1B, 3]);
        assert_eq!(r.cuda.one_second_mode, 3);
        // AUTOPOLL off and on.
        exchange(&mut r, &[1, 0x01, 0]);
        assert!(!r.cuda.autopoll);
        exchange(&mut r, &[1, 0x01, 1]);
        assert!(r.cuda.autopoll);
        // RESET_SYSTEM and POWERDOWN raise their flags and are acknowledged.
        assert!(!r.cuda.reset_requested && !r.cuda.power_off);
        assert_eq!(exchange(&mut r, &[1, 0x11]), vec![1, 0, 0x11]);
        assert!(r.cuda.reset_requested);
        assert_eq!(exchange(&mut r, &[1, 0x0A]), vec![1, 0, 0x0A]);
        assert!(r.cuda.power_off);
        // A command with no state here is acknowledged too.
        assert_eq!(exchange(&mut r, &[1, 0x1C, 0]), vec![1, 0, 0x1C]);
    }

    /// The ADB mouse at address 3: Talk R3 identifies it, Talk R0 returns
    /// the button and the motion since the last poll, Flush and Listen are
    /// accepted.
    #[test]
    fn the_adb_mouse_answers_talk_and_reports_motion() {
        let mut r = Rig::new();
        // Talk R3 of address 3: address 3, handler 1.
        assert_eq!(exchange(&mut r, &[0, 0x3F]), vec![0, 0, 0x3F, 0x63, 0x01]);
        // Nothing moved: no data (the timeout flag).
        assert_eq!(exchange(&mut r, &[0, 0x3C]), vec![0, ADB_NO_ANSWER, 0x3C]);
        // Motion and the button: two 7-bit deltas, bit 7 clear = button down.
        r.cuda.adb.mouse_move(5, -3);
        r.cuda.adb.mouse_button(true);
        let got = exchange(&mut r, &[0, 0x3C]);
        assert_eq!(&got[..3], &[0, 0, 0x3C]);
        assert_eq!(got.len(), 5);
        assert_eq!(got[3] & 0x80, 0, "button down");
        assert_eq!(got[3] & 0x7F, 0x7D, "dy = -3");
        assert_eq!(got[4] & 0x7F, 5, "dx = 5");
        // Flush (address 3) and a keyboard Listen R2 (LEDs) are taken.
        assert_eq!(exchange(&mut r, &[0, 0x31])[..2], [0, 0]);
        assert_eq!(exchange(&mut r, &[0, 0x2A, 0xFF, 0xFE])[..2], [0, 0]);
        // SendReset.
        assert_eq!(exchange(&mut r, &[0, 0x00])[0], 0);
    }
}
