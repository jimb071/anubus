//! The Egret / Caboose microcontroller (68HC05) of the Quadra 900 family: it
//! owns the parameter RAM and the clock, and bridges the Apple Desktop Bus.
//! The Mac talks to it through VIA1's shift register (external clock, driven
//! by Egret) and three Port B lines, as the ROM's polled driver at `$4B256`
//! shows:
//!
//! | line | direction | meaning |
//! |---|---|---|
//! | PB3 | Egret to Mac | TREQ: low while Egret has data for the Mac |
//! | PB4 | Mac to Egret | BYTEACK: a rising edge starts the shift of a byte the Mac wrote, a falling edge asks for the next byte Egret sends |
//! | PB5 | Mac to Egret | TIP: high while a session runs; falling ends the Mac packet (Egret then answers) or a reply session |
//!
//! A Mac to Egret packet is `type, command, data...` (type 0 = ADB with the
//! ADB command byte next, type 1 = pseudo command). The answer arrives as a
//! dummy byte (shifted in when TIP falls) followed by `type, flags, command,
//! data...`; TREQ stays low until the last byte has been handed over.
//!
//! Pseudo commands: 01 autopoll, 03 read the time, 07 read PRAM (address word,
//! the bytes from there to the end of PRAM stream back for as long as the Mac
//! acknowledges them), 08 / 0C write PRAM (address word, data bytes), 09 set the time,
//! 0A power down, 0B power-up time, 0D ADB bus reset, 0E DFAC (sound
//! converter) write, 0F DFAC read, 11 reset, 15 version, 1B set one-second
//! mode, 21 (accepted and ignored); anything else is answered with an error
//! packet (`02, 02, command`).
//!
//! One-second mode 3, the one the ROM chooses (`01 1B 03`), makes Egret send
//! the time every second unasked: a packet shaped like the answer to command
//! 03 (`01, 00, 03` and the four time bytes), which the ROM's Egret manager
//! stores into `Time`. Without it the Mac OS clock stands still, and the
//! System 7 Finder, which waits for `Time` to change before it looks at a
//! newly mounted volume, never shows a disk put in after start-up. Power down
//! (`0A`) and restart (`11`) are passed on to the machine
//! ([`Egret::take_power_request`]).

use crate::adb::{AdbTransceiver, ShiftDone};
use crate::rtc::Rtc;

/// Time a byte takes to shift, in device cycles.
const BYTE_CYCLES: i32 = 640;
/// Quiet lines (in device cycles, about 1 ms) before Egret starts a packet
/// of its own.
const QUIET_CYCLES: u32 = 8000;
/// Device cycles between Egret's polls of the Apple Desktop Bus (about
/// 11 ms).
const POLL_CYCLES: u32 = 8600;
/// The flag of a packet Egret sends unasked with a device's data.
const FLAG_AUTOPOLL: u8 = 0x40;
/// The version Egret reports: major, minor, revision.
const VERSION: [u8; 3] = [0x01, 0x01, 0x00];

const ACR_MASK: u8 = 0x1C;
const ACR_OUT_EXT: u8 = 0x1C;
const ACR_IN_EXT: u8 = 0x0C;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum Phase {
    #[default]
    Idle,
    /// The Mac is sending a packet.
    FromMac,
    /// Egret is handing over its answer.
    ToMac,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Egret {
    phase: Phase,
    rx: Vec<u8>,
    reply: Vec<u8>,
    pos: usize,
    /// TREQ is asserted (low on the wire) while Egret has data for the Mac.
    treq: bool,
    sr_out: Option<u8>,
    pending: Option<ShiftDone>,
    countdown: i32,
    pb: u8,
    /// ADB autopoll enabled by pseudo command 1.
    pub autopoll: bool,
    /// The last packets (Mac to Egret, answer), diagnostics.
    #[serde(skip)]
    pub packets: Vec<(Vec<u8>, Vec<u8>)>,
    /// The last wire events (diagnostics).
    #[serde(skip)]
    pub trace: Vec<String>,
    /// Every packet seen, with the answer length (diagnostics, capped).
    #[serde(skip)]
    pub history: Vec<(Vec<u8>, usize)>,
    /// One-second mode (pseudo command `$1B`): 0 off; otherwise a packet
    /// every second, with the time in mode 3.
    pub one_second_mode: u8,
    /// A second passed with one-second mode on: the packet goes out when
    /// the bus is next idle.
    tick_due: bool,
    /// One-second packets sent.
    pub tick_packets: u64,
    /// Device cycles the lines have been quiet (TIP low, no session).
    #[serde(default)]
    quiet: u32,
    /// The Mac asked to be switched off (`$0A`) or restarted (`$11`).
    power_request: Option<PowerRequest>,
    /// Device cycles since the last poll of the Apple Desktop Bus.
    #[serde(default)]
    poll: u32,
    /// A packet of device data the Mac cut short with a packet of its own:
    /// it is sent again.
    #[serde(default)]
    resend: Option<Vec<u8>>,
}

/// What the Mac asked Egret to do with the power.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PowerRequest {
    Off,
    Restart,
}

impl Egret {
    pub fn new() -> Egret {
        Egret::default()
    }

    /// The state in one line (diagnostics).
    pub fn debug_state(&self) -> String {
        format!(
            "phase={:?} pos={} reply_len={} treq_asserted={} pending={:?} pb={:02X} rx={:02X?}",
            self.phase,
            self.pos,
            self.reply.len(),
            self.treq,
            self.pending,
            self.pb,
            self.rx
        )
    }

    /// A second of the clock passed (the machine counts them).
    pub fn second(&mut self) {
        if self.one_second_mode != 0 {
            self.tick_due = true;
        }
    }

    /// The Mac restarted (the RESET instruction): any session ends and the
    /// one-second packets stop until the start-up code asks for them again.
    pub fn reset_session(&mut self) {
        self.phase = Phase::Idle;
        self.treq = false;
        self.reply.clear();
        self.rx.clear();
        self.pos = 0;
        self.pending = None;
        self.sr_out = None;
        self.tick_due = false;
        self.one_second_mode = 0;
        self.resend = None;
    }

    /// Poll the Apple Desktop Bus as Egret does where the bus is its own
    /// (the IIsi; the Quadra 900's is the SWIM IOP's): with autopoll on
    /// (pseudo command 1) and the lines quiet, a device's register 0 goes
    /// to the Mac unasked, as `00, $40, command, data`. Call it before
    /// [`Egret::advance`].
    pub fn poll_adb(&mut self, cycles: u32, adb: &mut AdbTransceiver) {
        self.poll = self.poll.saturating_add(cycles);
        if !self.autopoll
            || self.poll < POLL_CYCLES
            || self.tick_due
            || self.phase != Phase::Idle
            || self.pending.is_some()
            || self.pb & 0x20 != 0
            || self.quiet < QUIET_CYCLES
        {
            return;
        }
        self.poll = 0;
        let packet = match self.resend.take() {
            Some(p) => p,
            None => match adb.egret_autopoll() {
                Some((cmd, data)) => [vec![0, FLAG_AUTOPOLL, cmd], data].concat(),
                None => return,
            },
        };
        self.reply = std::iter::once(0).chain(packet).collect();
        self.pos = 0;
        self.phase = Phase::ToMac;
        self.treq = true;
        self.deliver_next();
    }

    /// A power-down or restart request from the Mac, once.
    pub fn take_power_request(&mut self) -> Option<PowerRequest> {
        self.power_request.take()
    }

    /// With the bus idle and a second due, start the one-second packet:
    /// TREQ goes low and the attention byte shifts in (the shift-register
    /// interrupt); the Mac then raises TIP and reads the packet like an
    /// answer.
    fn start_tick(&mut self, rtc: &Rtc) {
        self.tick_due = false;
        self.tick_packets += 1;
        let packet = if self.one_second_mode == 3 {
            [vec![1, 0, 3], rtc.seconds.to_be_bytes().to_vec()].concat()
        } else {
            vec![3, 0, 0]
        };
        self.reply = std::iter::once(0).chain(packet).collect();
        self.pos = 0;
        self.phase = Phase::ToMac;
        self.treq = true;
        self.deliver_next();
    }

    /// Level of PB3 (TREQ): high when Egret has nothing to send.
    pub fn treq_high(&self) -> bool {
        !self.treq
    }

    /// The Mac wrote the shift register.
    pub fn sr_written(&mut self, value: u8, acr: u8) {
        self.trace.push(format!("SR<-{value:02X} acr={acr:02X}"));
        if acr & ACR_MASK == ACR_OUT_EXT {
            self.sr_out = Some(value);
        }
    }

    /// Port B changed (`pb` = the pin levels). Handles the TIP and BYTEACK edges.
    pub fn pb_changed(&mut self, pb: u8, acr: u8, rtc: &mut Rtc, adb: &mut AdbTransceiver) {
        let old = self.pb;
        if pb != old {
            if self.trace.len() >= 200 {
                self.trace.drain(..100);
            }
            self.trace.push(format!(
                "pb {old:02X}->{pb:02X} acr={acr:02X} {:?}",
                self.phase
            ));
        }
        self.pb = pb;
        if pb != old {
            self.quiet = 0;
        }
        let rose = |bit: u8| pb & bit != 0 && old & bit == 0;
        let fell = |bit: u8| pb & bit == 0 && old & bit != 0;
        // The Mac starts a packet of its own while a one-second packet waits
        // (only its attention byte has gone): the Mac's packet goes first and
        // the second's packet is sent again later.
        if rose(0x20)
            && self.phase == Phase::ToMac
            && self.pos <= 1
            && acr & ACR_MASK == ACR_OUT_EXT
        {
            if self.reply.get(1..4) == Some(&[1, 0, 3][..]) {
                self.phase = Phase::Idle;
                self.treq = false;
                self.pending = None;
                self.tick_due = true;
                self.tick_packets -= 1;
            } else if self.reply.get(1..3) == Some(&[0, FLAG_AUTOPOLL][..]) {
                // The same for a packet of device data.
                self.phase = Phase::Idle;
                self.treq = false;
                self.pending = None;
                self.resend = Some(self.reply.split_off(1));
            }
        }
        if rose(0x20) && self.phase == Phase::Idle {
            self.phase = Phase::FromMac;
            self.rx.clear();
            self.sr_out = None;
        }
        if rose(0x10) && self.phase == Phase::FromMac && acr & ACR_MASK == ACR_OUT_EXT {
            if let Some(b) = self.sr_out.take() {
                self.rx.push(b);
                self.schedule(ShiftDone { value: None });
            }
        }
        // TIP rising once the dummy byte was read acknowledges it: the first real
        // byte follows (the ROM then raises BYTEACK to read it).
        if rose(0x20) && self.phase == Phase::ToMac && self.pos == 1 {
            self.deliver_next();
        }
        if fell(0x10) && self.phase == Phase::ToMac && acr & ACR_MASK == ACR_IN_EXT {
            self.deliver_next();
        }
        if fell(0x20) {
            match self.phase {
                Phase::FromMac if !self.rx.is_empty() => {
                    let packet = std::mem::take(&mut self.rx);
                    let answer = self.process(&packet, rtc, adb);
                    if self.packets.len() >= 64 {
                        self.packets.remove(0);
                    }
                    if self.history.len() < 4000 {
                        self.history.push((packet.clone(), answer.len()));
                    }
                    self.packets.push((packet, answer.clone()));
                    if answer.is_empty() {
                        self.phase = Phase::Idle;
                    } else {
                        // The dummy first byte, then the packet.
                        self.reply = std::iter::once(0).chain(answer).collect();
                        self.pos = 0;
                        self.phase = Phase::ToMac;
                        self.treq = true;
                        self.deliver_next();
                    }
                }
                _ => {
                    self.phase = Phase::Idle;
                    self.treq = false;
                    // A byte Egret had started to clock out is not sent
                    // once the session is over: the IIsi's ROM takes it
                    // for a packet of its own, one byte long.
                    self.pending = None;
                    self.reply.clear();
                    self.pos = 0;
                    self.rx.clear();
                }
            }
        }
    }

    fn deliver_next(&mut self) {
        // Past the end of the answer Egret keeps clocking filler out (a PRAM read
        // streams on for as long as the Mac acknowledges bytes).
        let b = self.reply.get(self.pos).copied().unwrap_or(0xFF);
        self.pos += 1;
        if self.pos >= self.reply.len() {
            // The last real byte: TREQ goes away with it (the ROM drains until it does).
            self.treq = false;
        }
        self.schedule(ShiftDone { value: Some(b) });
    }

    fn schedule(&mut self, done: ShiftDone) {
        self.pending = Some(done);
        self.countdown = BYTE_CYCLES;
    }

    /// Advance time; returns a finished byte transfer.
    pub fn advance(&mut self, cycles: u32, rtc: &Rtc) -> Option<ShiftDone> {
        // Only between sessions: TIP low, nothing in flight, and the lines
        // quiet for a while (the ROM's polled driver tidies BYTEACK after it
        // ends a session; a packet started then takes that for a read).
        if self.phase == Phase::Idle && self.pending.is_none() && self.pb & 0x20 == 0 {
            self.quiet = self.quiet.saturating_add(cycles);
            if self.tick_due && self.quiet >= QUIET_CYCLES {
                self.start_tick(rtc);
            }
        }
        self.pending?;
        self.countdown -= cycles as i32;
        if self.countdown > 0 {
            return None;
        }
        self.pending.take()
    }

    fn process(&mut self, p: &[u8], rtc: &mut Rtc, adb: &mut AdbTransceiver) -> Vec<u8> {
        let Some(&kind) = p.first() else {
            return Vec::new();
        };
        match kind {
            0 => {
                let cmd = p.get(1).copied().unwrap_or(0);
                match adb.egret_command(cmd, p.get(2..).unwrap_or(&[])) {
                    Some(data) => [vec![0, 0, cmd], data].concat(),
                    // No device answered: the timeout flag.
                    None => vec![0, 0x80, cmd],
                }
            }
            1 => self.pseudo(p, rtc, adb),
            _ => vec![2, 1, kind],
        }
    }

    fn pseudo(&mut self, p: &[u8], rtc: &mut Rtc, adb: &mut AdbTransceiver) -> Vec<u8> {
        let cmd = p.get(1).copied().unwrap_or(0);
        let ok = vec![1, 0, cmd];
        let byte = |i: usize| usize::from(p.get(i).copied().unwrap_or(0));
        let addr = byte(2) << 8 | byte(3);
        match cmd {
            0x01 => {
                self.autopoll = byte(2) != 0;
                ok
            }
            0x03 => [ok, rtc.seconds.to_be_bytes().to_vec()].concat(),
            // Read PRAM streams the bytes from the address to the end.
            0x07 => [ok, rtc.pram.get(addr..).unwrap_or(&[]).to_vec()].concat(),
            0x08 | 0x0C => {
                for (i, &b) in p.iter().skip(4).enumerate() {
                    if let Some(slot) = rtc.pram.get_mut(addr + i) {
                        *slot = b;
                    }
                }
                ok
            }
            0x09 => {
                if p.len() >= 6 {
                    rtc.seconds = u32::from_be_bytes([p[2], p[3], p[4], p[5]]);
                }
                ok
            }
            0x0A => {
                self.power_request = Some(PowerRequest::Off);
                ok
            }
            0x11 => {
                self.power_request = Some(PowerRequest::Restart);
                ok
            }
            0x1B => {
                self.one_second_mode = p.get(2).copied().unwrap_or(0);
                ok
            }
            0x0B | 0x0E | 0x21 => ok,
            0x0D => {
                adb.egret_command(0, &[]);
                ok
            }
            0x0F => [ok, vec![0]].concat(),
            0x15 => [ok, VERSION.to_vec()].concat(),
            _ => vec![2, 2, cmd],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read a packet Egret started on its own: the attention byte, then
    /// TIP up and BYTEACK toggled until TREQ goes away.
    fn read_unasked(e: &mut Egret, rtc: &mut Rtc, adb: &mut AdbTransceiver) -> Vec<u8> {
        assert_eq!(e.advance(10_000, rtc).and_then(|d| d.value), Some(0));
        let mut got = Vec::new();
        e.pb_changed(0x20, 0x0C, rtc, adb);
        got.push(e.advance(10_000, rtc).and_then(|d| d.value).expect("byte"));
        while !e.treq_high() {
            e.pb_changed(0x30, 0x0C, rtc, adb);
            e.pb_changed(0x20, 0x0C, rtc, adb);
            got.push(e.advance(10_000, rtc).and_then(|d| d.value).expect("byte"));
        }
        got
    }

    #[test]
    fn autopoll_sends_a_devices_data_unasked_and_nothing_after_the_session() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        let mut adb = AdbTransceiver::new();
        adb.mouse_move(3, 2);
        // Not before the Mac asks for it.
        e.poll_adb(100_000, &mut adb);
        assert!(e.advance(100_000, &rtc).is_none() && e.treq_high());
        e.autopoll = true;
        e.advance(100_000, &rtc); // the lines have been quiet
        e.poll_adb(100_000, &mut adb);
        assert!(!e.treq_high(), "Egret has a packet");
        let got = read_unasked(&mut e, &mut rtc, &mut adb);
        assert_eq!(
            got[..3],
            [0, FLAG_AUTOPOLL, 0x3C],
            "Talk register 0 of the mouse"
        );
        assert_eq!(got.len(), 5);
        // The ROM ends the session with BYTEACK up, BYTEACK down, TIP down:
        // the falling BYTEACK asks for no further byte once TIP is down.
        e.pb_changed(0x30, 0x0C, &mut rtc, &mut adb);
        e.pb_changed(0x20, 0x0C, &mut rtc, &mut adb);
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb);
        assert!(e.advance(10_000, &rtc).is_none(), "no stray byte");
        // Nothing moved since: no packet.
        e.advance(100_000, &rtc);
        e.poll_adb(100_000, &mut adb);
        assert!(e.treq_high());
    }

    #[test]
    fn a_packet_of_device_data_the_mac_cuts_short_is_sent_again() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        let mut adb = AdbTransceiver::new();
        e.autopoll = true;
        adb.key_event(0x00, true);
        e.advance(100_000, &rtc);
        e.poll_adb(100_000, &mut adb);
        assert!(!e.treq_high());
        // The Mac starts a packet of its own instead (shift out, TIP up).
        e.pb_changed(0x20, 0x1C, &mut rtc, &mut adb);
        assert!(e.treq_high(), "Egret gives way");
        e.sr_written(0x01, 0x1C);
        e.pb_changed(0x30, 0x1C, &mut rtc, &mut adb);
        assert!(e.advance(10_000, &rtc).is_some());
        e.pb_changed(0x20, 0x1C, &mut rtc, &mut adb);
        e.sr_written(0x15, 0x1C);
        e.pb_changed(0x30, 0x1C, &mut rtc, &mut adb);
        assert!(e.advance(10_000, &rtc).is_some());
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb);
        let got = read_unasked(&mut e, &mut rtc, &mut adb);
        assert_eq!(got[..3], [1, 0, 0x15], "the version");
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb);
        // The key's packet follows.
        e.advance(100_000, &rtc);
        e.poll_adb(100_000, &mut adb);
        let got = read_unasked(&mut e, &mut rtc, &mut adb);
        assert_eq!(
            got[..3],
            [0, FLAG_AUTOPOLL, 0x2C],
            "Talk register 0 of the keyboard"
        );
        assert_eq!(got[3], 0x00, "the key, down");
    }

    #[test]
    fn read_pram_answers_with_a_dummy_byte_then_type_flags_command_and_data() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        rtc.pram[0xF8] = 0x5A;
        let mut adb = AdbTransceiver::new();
        // The polled sequence of the ROM, written out.
        e.pb_changed(0x20, 0x1C, &mut rtc, &mut adb);
        for b in [0x01u8, 0x07, 0x00, 0xF8] {
            e.sr_written(b, 0x1C);
            e.pb_changed(0x30, 0x1C, &mut rtc, &mut adb);
            assert!(e.advance(10_000, &rtc).is_some());
            e.pb_changed(0x20, 0x1C, &mut rtc, &mut adb);
        }
        assert!(e.treq_high(), "TREQ stays idle while the Mac sends");
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb); // TIP down
        assert!(!e.treq_high(), "Egret has an answer");
        assert_eq!(
            e.advance(10_000, &rtc).and_then(|d| d.value),
            Some(0),
            "dummy byte"
        );
        let mut got = Vec::new();
        // TIP up acknowledges the dummy byte; the first real byte follows.
        e.pb_changed(0x20, 0x0C, &mut rtc, &mut adb);
        got.push(e.advance(10_000, &rtc).and_then(|d| d.value).expect("byte"));
        e.pb_changed(0x30, 0x0C, &mut rtc, &mut adb); // BYTEACK high
        for i in 0..3 {
            e.pb_changed(0x20, 0x0C, &mut rtc, &mut adb); // BYTEACK low: next byte
            got.push(e.advance(10_000, &rtc).and_then(|d| d.value).expect("byte"));
            if i < 2 {
                e.pb_changed(0x30, 0x0C, &mut rtc, &mut adb);
            }
        }
        assert_eq!(got, [1, 0, 7, 0x5A]);
        assert!(!e.treq_high(), "more PRAM bytes follow");
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb);
        assert!(e.treq_high(), "TIP falling ends the session");
    }

    #[test]
    fn time_pram_write_and_unknown_commands() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        rtc.seconds = 0x0102_0304;
        let mut adb = AdbTransceiver::new();
        assert_eq!(
            e.process(&[1, 3], &mut rtc, &mut adb),
            [1, 0, 3, 1, 2, 3, 4]
        );
        assert_eq!(
            e.process(&[1, 8, 0, 0x10, 9, 8], &mut rtc, &mut adb),
            [1, 0, 8]
        );
        assert_eq!((rtc.pram[0x10], rtc.pram[0x11]), (9, 8));
        assert_eq!(
            e.process(&[1, 9, 0, 0, 0, 5], &mut rtc, &mut adb),
            [1, 0, 9]
        );
        assert_eq!(rtc.seconds, 5);
        assert_eq!(e.process(&[1, 0x77], &mut rtc, &mut adb), [2, 2, 0x77]);
        assert_eq!(e.process(&[1, 1, 1], &mut rtc, &mut adb), [1, 0, 1]);
        assert!(e.autopoll);
    }

    /// Read a packet Egret started on its own (its attention byte already
    /// shifted in): TIP up acknowledges it, then one byte per BYTEACK falling
    /// edge until TREQ goes away; TIP down ends the session.
    fn read_unsolicited(e: &mut Egret, rtc: &mut Rtc, adb: &mut AdbTransceiver) -> Vec<u8> {
        assert!(!e.treq_high(), "Egret wants attention");
        let mut got = Vec::new();
        e.pb_changed(0x20, 0x0C, rtc, adb);
        got.push(e.advance(10_000, rtc).and_then(|d| d.value).expect("byte"));
        while !e.treq_high() {
            e.pb_changed(0x30, 0x0C, rtc, adb);
            e.pb_changed(0x20, 0x0C, rtc, adb);
            got.push(e.advance(10_000, rtc).and_then(|d| d.value).expect("byte"));
        }
        e.pb_changed(0x00, 0x0C, rtc, adb);
        got
    }

    /// One-second mode 3, which the ROM sets: every second Egret sends the
    /// time unasked, shaped like the answer to command 03 (the ROM's Egret
    /// manager stores it into `Time`); only once the lines have been quiet.
    #[test]
    fn one_second_mode_sends_the_time_every_second_once_the_lines_are_quiet() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        let mut adb = AdbTransceiver::new();
        rtc.seconds = 0xA000_0001;
        e.second();
        assert!(
            e.advance(QUIET_CYCLES * 2, &rtc).is_none(),
            "mode 0: nothing"
        );
        assert!(e.treq_high());
        assert_eq!(e.process(&[1, 0x1B, 3], &mut rtc, &mut adb), [1, 0, 0x1B]);
        assert_eq!(e.one_second_mode, 3);
        e.second();
        // The Mac just touched the lines: Egret waits for them to settle.
        e.pb_changed(0x10, 0x0C, &mut rtc, &mut adb);
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb);
        assert!(e.advance(100, &rtc).is_none());
        assert!(e.treq_high(), "not yet");
        let attention = e.advance(QUIET_CYCLES, &rtc).and_then(|d| d.value);
        assert_eq!(attention, Some(0), "the attention byte");
        assert_eq!(
            read_unsolicited(&mut e, &mut rtc, &mut adb),
            [1, 0, 3, 0xA0, 0, 0, 1]
        );
        assert!(e.treq_high(), "idle again");
        assert_eq!(e.tick_packets, 1);
        // Mode 1: a bare timer packet.
        e.process(&[1, 0x1B, 1], &mut rtc, &mut adb);
        e.second();
        assert!(e.advance(QUIET_CYCLES, &rtc).is_some());
        assert_eq!(read_unsolicited(&mut e, &mut rtc, &mut adb), [3, 0, 0]);
    }

    /// The Mac starts a packet of its own while the one-second packet's
    /// attention byte is out: the Mac's goes first, the time follows later.
    #[test]
    fn the_macs_own_packet_goes_before_a_waiting_one_second_packet() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        let mut adb = AdbTransceiver::new();
        e.process(&[1, 0x1B, 3], &mut rtc, &mut adb);
        e.second();
        assert!(
            e.advance(QUIET_CYCLES, &rtc).is_some(),
            "the attention byte"
        );
        assert!(!e.treq_high());
        // TIP up with the shift register set to send: the Mac's packet.
        e.pb_changed(0x20, 0x1C, &mut rtc, &mut adb);
        assert!(e.treq_high(), "the time waits");
        for b in [0x01u8, 0x15] {
            e.sr_written(b, 0x1C);
            e.pb_changed(0x30, 0x1C, &mut rtc, &mut adb);
            assert!(e.advance(10_000, &rtc).is_some());
            e.pb_changed(0x20, 0x1C, &mut rtc, &mut adb);
        }
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb);
        assert_eq!(e.advance(10_000, &rtc).and_then(|d| d.value), Some(0));
        e.pb_changed(0x20, 0x0C, &mut rtc, &mut adb);
        let mut got = vec![e.advance(10_000, &rtc).and_then(|d| d.value).expect("byte")];
        while !e.treq_high() {
            e.pb_changed(0x30, 0x0C, &mut rtc, &mut adb);
            e.pb_changed(0x20, 0x0C, &mut rtc, &mut adb);
            got.push(e.advance(10_000, &rtc).and_then(|d| d.value).expect("byte"));
        }
        e.pb_changed(0x00, 0x0C, &mut rtc, &mut adb);
        assert_eq!(got, [1, 0, 0x15, 1, 1, 0], "the version");
        assert!(e.advance(QUIET_CYCLES, &rtc).is_some());
        assert_eq!(read_unsolicited(&mut e, &mut rtc, &mut adb)[..3], [1, 0, 3]);
        assert_eq!(e.tick_packets, 1);
    }

    /// Power down ($0A) and restart ($11) go to the machine; a restart of
    /// the Mac ends Egret's session and its one-second packets.
    #[test]
    fn power_requests_go_to_the_machine_and_a_restart_ends_the_session() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        let mut adb = AdbTransceiver::new();
        assert_eq!(e.take_power_request(), None);
        assert_eq!(e.process(&[1, 0x0A], &mut rtc, &mut adb), [1, 0, 0x0A]);
        assert_eq!(e.take_power_request(), Some(PowerRequest::Off));
        assert_eq!(e.take_power_request(), None, "once");
        assert_eq!(e.process(&[1, 0x11], &mut rtc, &mut adb), [1, 0, 0x11]);
        assert_eq!(e.take_power_request(), Some(PowerRequest::Restart));
        e.process(&[1, 0x1B, 3], &mut rtc, &mut adb);
        e.second();
        e.advance(QUIET_CYCLES, &rtc);
        assert!(!e.treq_high());
        e.reset_session();
        assert!(e.treq_high() && e.one_second_mode == 0);
        e.second();
        assert!(e.advance(QUIET_CYCLES * 2, &rtc).is_none());
        assert!(e.treq_high());
    }

    #[test]
    fn adb_packets_reach_the_keyboard_and_a_missing_device_times_out() {
        let mut e = Egret::new();
        let mut rtc = Rtc::with_default_pram();
        let mut adb = AdbTransceiver::new();
        // Talk register 3 of the keyboard (address 2): $2F.
        let r = e.process(&[0, 0x2F], &mut rtc, &mut adb);
        assert_eq!(&r[..3], &[0, 0, 0x2F]);
        assert_eq!(&r[3..], &[0x62, 2], "address 2, handler 2");
        // Address 9 has no device.
        assert_eq!(e.process(&[0, 0x9C], &mut rtc, &mut adb), [0, 0x80, 0x9C]);
    }
}
