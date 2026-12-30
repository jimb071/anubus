//! ADB transceiver as seen from the Macintosh SE's VIA: the shift register
//! carries bytes, VIA PB5:PB4 ("ST1:ST0") carry the handshake state and
//! PB3 is the transceiver's INT line.
//!
//! Protocol as the SE ROM's ADB driver uses it (derived from its SR
//! interrupt handler):
//! * The Mac writes a command byte into the SR (shift-out mode) and sets
//!   ST=00; the transceiver "clocks" it and raises the SR interrupt.
//! * INT low as the command byte completes (ST=00) means that the command
//!   collided with a transfer of the transceiver's own and must be sent
//!   again. This model never collides, so INT stays high there.
//! * For a Talk, the Mac then switches the SR to shift-in and cycles ST
//!   through 01/10; each cycle delivers one reply byte (SR interrupt). INT
//!   low with the first (ST=01) means that nobody answered; with the second
//!   (ST=10), that another device wants service (SRQ), and the Mac polls
//!   the next address; with a later one, that the data has ended.
//! * For a Listen, the Mac shifts data bytes out (ST 01/10) and returns to
//!   ST=11 to finish.
//! * Autopoll: with the bus idle (ST=11), when a device has data the
//!   transceiver itself delivers the Talk command byte (an SR interrupt in
//!   idle), then the data bytes follow as for a normal Talk.
//!
//! Devices: keyboard (default address 2, handler 2) and mouse (address 3,
//! handler 1).

use std::collections::VecDeque;

/// ACR shift-register modes (bits 4:2) used by the ROM's ADB driver.
pub const ACR_SR_MASK: u8 = 0x1C;
pub const ACR_SR_IN_EXT: u8 = 0x0C;
pub const ACR_SR_OUT_EXT: u8 = 0x1C;

/// CPU cycles for one byte to be clocked across (8 bits at ~100 kHz).
const BYTE_CYCLES: i32 = 640;
/// Idle time before the transceiver starts an autopoll transfer.
const POLL_DELAY: i32 = 20_000;

/// What the machine should do when a scheduled transfer completes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShiftDone {
    /// Value to place in the VIA SR (when shifting in); `None` for shift out.
    pub value: Option<u8>,
}

/// Input consumed by an autopoll transfer that has not reached the Mac yet.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
enum Undo {
    Mouse { dx: i32, dy: i32, dirty: bool },
    Keys(Vec<(u8, bool)>),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Device {
    pub address: u8,
    pub handler: u8,
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct AdbTransceiver {
    state: u8,
    out_pending: bool,
    /// INT line driven low (no more data / timeout).
    pub int_low: bool,
    countdown: i32,
    pending: Option<ShiftDone>,
    /// Commands received from the Mac (diagnostics).
    pub commands: Vec<u8>,
    last_out: u8,
    /// Event log for debugging (capped).
    pub log: Vec<String>,

    pub keyboard: Option<Device>,
    pub mouse: Option<Device>,
    /// Pending key events as (ADB key code, released).
    keys: VecDeque<(u8, bool)>,
    mouse_dx: i32,
    mouse_dy: i32,
    button_down: bool,
    button_dirty: bool,
    /// Reply bytes still to deliver for the current Talk.
    reply: VecDeque<u8>,
    /// Listen in progress: (device address, register, data so far).
    listen: Option<(u8, u8, Vec<u8>)>,
    idle_cycles: i32,
    /// Address of the last Talk register 0 command (the device the
    /// transceiver autopolls; the ROM attributes unsolicited data to it).
    last_poll: u8,
    /// CPU address of the instruction that last loaded the shift register
    /// (diagnostics; set by the bus).
    pub sr_pc: u32,
    /// Input to give back if the autopoll in flight is abandoned.
    undo: Option<Undo>,
    /// Log lines leading up to the first odd command after start-up (diagnostics).
    pub anomaly: Option<Vec<String>>,
    /// Autopolls abandoned because the Mac started a transaction first.
    pub raced: u32,
    /// How many times in a row the Mac has sent the same command byte.
    pub repeats: u32,
}

impl AdbTransceiver {
    pub fn new() -> Self {
        AdbTransceiver {
            state: 3,
            keyboard: Some(Device {
                address: 2,
                handler: 2,
            }),
            mouse: Some(Device {
                address: 3,
                handler: 1,
            }),
            last_poll: 3,
            ..Default::default()
        }
    }

    // ----- host input ------------------------------------------------------

    /// A key went down or up (raw ADB key code, 0..=0x7F).
    pub fn key_event(&mut self, code: u8, down: bool) {
        self.keys.push_back((code & 0x7F, !down));
    }

    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        self.mouse_dx += dx;
        self.mouse_dy += dy;
    }

    /// Re-arm the mouse after the host regains or releases it: forget queued
    /// motion and make sure the Mac sees the button up.
    pub fn mouse_rearm(&mut self) {
        self.mouse_dx = 0;
        self.mouse_dy = 0;
        if self.button_down {
            self.button_down = false;
            self.button_dirty = true;
        }
        self.repeats = 0;
    }

    pub fn mouse_button(&mut self, down: bool) {
        if down != self.button_down {
            self.button_down = down;
            self.button_dirty = true;
        }
    }

    fn keyboard_has_data(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Address of a device with input waiting (mouse first), if any.
    pub fn pending_input_address(&self) -> Option<u8> {
        let mo = self.mouse.as_ref()?.address;
        let kb = self.keyboard.as_ref()?.address;
        if self.mouse_has_data() {
            Some(mo)
        } else if self.keyboard_has_data() {
            Some(kb)
        } else {
            None
        }
    }

    /// One-line summary of the queues (diagnostics).
    pub fn debug_state(&self) -> String {
        format!(
            "keys={:?} dx={} dy={} btn={} dirty={} state={} last_poll={:02X} reply={:?} int_low={} pending={:?} out_pending={} idle={}",
            self.keys, self.mouse_dx, self.mouse_dy, self.button_down, self.button_dirty, self.state,
            self.last_poll, self.reply, self.int_low, self.pending, self.out_pending, self.idle_cycles
        )
    }

    fn mouse_has_data(&self) -> bool {
        self.mouse_dx != 0 || self.mouse_dy != 0 || self.button_dirty
    }

    fn device_has_data(&self, addr: u8) -> bool {
        (self.keyboard.as_ref().is_some_and(|d| d.address == addr) && self.keyboard_has_data())
            || (self.mouse.as_ref().is_some_and(|d| d.address == addr) && self.mouse_has_data())
    }

    /// Does any device other than `except` have data waiting (an SRQ)?
    fn srq_pending(&self, except: Option<u8>) -> bool {
        let kb = self.keyboard.as_ref().map(|d| d.address);
        let mo = self.mouse.as_ref().map(|d| d.address);
        (kb.is_some() && kb != except && self.keyboard_has_data())
            || (mo.is_some() && mo != except && self.mouse_has_data())
    }

    /// Talk register 0 data for the keyboard: two key events (0xFF = none).
    fn keyboard_r0(&mut self) -> Vec<u8> {
        let enc = |(code, up): (u8, bool)| code | if up { 0x80 } else { 0 };
        let first = self.keys.pop_front().map(enc).unwrap_or(0xFF);
        let second = self.keys.pop_front().map(enc).unwrap_or(0xFF);
        vec![first, second]
    }

    /// Talk register 0 data for the mouse: [button|Y, 1|X], 7-bit deltas.
    fn mouse_r0(&mut self) -> Vec<u8> {
        let dy = self.mouse_dy.clamp(-63, 63);
        let dx = self.mouse_dx.clamp(-63, 63);
        self.mouse_dy -= dy;
        self.mouse_dx -= dx;
        self.button_dirty = false;
        let b1 = u8::from(!self.button_down) << 7 | (dy as u8 & 0x7F);
        let b2 = 0x80 | (dx as u8 & 0x7F);
        vec![b1, b2]
    }

    // ----- bus interface -----------------------------------------------------

    /// Level of the INT line as read on VIA PB3.
    pub fn int_level(&self) -> bool {
        !self.int_low
    }

    fn note(&mut self, msg: String) {
        if self.log.len() >= 4000 {
            self.log.drain(..2000);
        }
        self.log.push(msg);
    }

    /// The Mac loaded the shift register in shift-out mode.
    pub fn sr_written(&mut self, value: u8, acr: u8) {
        self.note(format!("SR<-{value:02X} acr={acr:02X}"));
        if acr & ACR_SR_MASK == ACR_SR_OUT_EXT {
            self.out_pending = true;
            self.last_out = value;
            // The ROM sometimes sets the state first and loads the byte
            // afterwards; the transfer starts as soon as both are true.
            if self.state != 3 && self.pending.is_none() {
                self.schedule(ShiftDone { value: None });
            }
        }
    }

    /// The Mac changed the ST1:ST0 state lines.
    pub fn set_state(&mut self, st: u8, acr: u8) {
        let st = st & 3;
        if st == self.state {
            return;
        }
        self.note(format!(
            "ST {}->{} acr={:02X} out_pending={}",
            self.state, st, acr, self.out_pending
        ));
        let raced = self.state == 3
            && st != 3
            && self.countdown > 0
            && self.pending.is_some_and(|p| p.value.is_some());
        self.state = st;
        self.idle_cycles = 0;
        if raced {
            // The Mac started its own transaction before the autopoll's
            // first byte reached it. Delivering that byte later would make
            // the ROM read data as a command (and lose the input), so drop
            // the transfer and hand the consumed input back.
            self.raced += 1;
            self.pending = None;
            self.reply.clear();
            self.restore_input();
        }
        let mode = acr & ACR_SR_MASK;
        if st == 0 {
            // A new command clears any pending reply/timeout indication;
            // input in a reply the Mac never read goes back to its queue.
            self.int_low = false;
            self.drop_reply();
        }
        match st {
            0 if self.out_pending => self.schedule(ShiftDone { value: None }),
            1 | 2 if mode == ACR_SR_OUT_EXT && self.out_pending => {
                self.schedule(ShiftDone { value: None });
            }
            1 | 2 if mode == ACR_SR_IN_EXT => {
                let byte = self.reply.pop_front().inspect(|_| self.undo = None);
                // INT with the second byte is the service request, whether
                // or not there was data; otherwise low means no (more) data.
                self.int_low = if st == 2 {
                    self.srq_pending(Some(self.last_out >> 4))
                } else {
                    byte.is_none()
                };
                self.schedule(ShiftDone {
                    value: Some(byte.unwrap_or(0)),
                });
            }
            3 => {
                self.int_low = false;
                self.drop_reply();
                self.finish_listen();
            }
            _ => {}
        }
    }

    /// Forget the reply in progress. When the Mac read none of it, the
    /// input it carried is given back (a key-up lost here leaves the key
    /// down in the Mac).
    fn drop_reply(&mut self) {
        if !self.reply.is_empty() {
            self.restore_input();
        }
        self.reply.clear();
        self.undo = None;
    }

    /// Give back input consumed by an abandoned autopoll or Talk.
    fn restore_input(&mut self) {
        match self.undo.take() {
            Some(Undo::Mouse { dx, dy, dirty }) => {
                self.mouse_dx += dx;
                self.mouse_dy += dy;
                self.button_dirty |= dirty;
            }
            Some(Undo::Keys(keys)) => {
                for k in keys.into_iter().rev() {
                    self.keys.push_front(k);
                }
            }
            None => {}
        }
    }

    fn schedule(&mut self, done: ShiftDone) {
        self.pending = Some(done);
        self.countdown = BYTE_CYCLES;
    }

    fn device_mut(&mut self, addr: u8) -> Option<&mut Device> {
        if self.keyboard.as_ref().is_some_and(|d| d.address == addr) {
            self.keyboard.as_mut()
        } else if self.mouse.as_ref().is_some_and(|d| d.address == addr) {
            self.mouse.as_mut()
        } else {
            None
        }
    }

    fn is_keyboard(&self, addr: u8) -> bool {
        self.keyboard.as_ref().is_some_and(|d| d.address == addr)
    }

    /// The command byte of an accepted transfer.
    fn command(&mut self, c: u8) {
        if self.commands.last() == Some(&c) {
            self.repeats += 1;
        } else {
            self.repeats = 0;
        }
        self.commands.push(c);
        if self.anomaly.is_none() && self.commands.len() > 236 && c == 0x4C {
            let from = self.log.len().saturating_sub(60);
            self.anomaly = Some(self.log[from..].to_vec());
        }
        let (addr, op, reg) = (c >> 4, (c >> 2) & 3, c & 3);
        // A Listen whose data was sent is complete when the next command
        // starts, whether or not the bus went idle (ST=11) in between: the
        // IIci ROM goes straight on to the Talk that checks the move, and a
        // move dropped here made the ROM find the keyboard and mouse again
        // at every address it tried (a device table of 16 phantom devices,
        // whose empty addresses it later polled forever).
        self.finish_listen();
        // A reply still unread belongs to the transaction this command ends.
        self.drop_reply();
        if c == 0 {
            // SendReset: all devices return to their default addresses.
            if let Some(k) = self.keyboard.as_mut() {
                *k = Device {
                    address: 2,
                    handler: 2,
                };
            }
            if let Some(m) = self.mouse.as_mut() {
                *m = Device {
                    address: 3,
                    handler: 1,
                };
            }
            return;
        }
        match op {
            2 => self.listen = Some((addr, reg, Vec::new())),
            3 => {
                // The ROM attributes unsolicited data to the last address it
                // polled, empty addresses included (it scans them while an
                // SRQ is pending).
                if reg == 0 {
                    self.last_poll = addr;
                }
                self.talk(addr, reg);
            }
            _ => {} // Flush and reserved commands: nothing to do
        }
    }

    fn talk(&mut self, addr: u8, reg: u8) {
        let kb = self.is_keyboard(addr);
        let known = self.device_mut(addr).map(|d| (d.address, d.handler));
        let Some((a, h)) = known else {
            return; // absent device: empty reply -> timeout
        };
        let bytes: Vec<u8> = match reg {
            3 => vec![0x60 | a, h],
            0 if kb => {
                if self.keyboard_has_data() {
                    let before: Vec<(u8, bool)> = self.keys.iter().take(2).copied().collect();
                    self.undo = Some(Undo::Keys(before));
                    self.keyboard_r0()
                } else {
                    Vec::new()
                }
            }
            0 => {
                if self.mouse_has_data() {
                    let (dx0, dy0, dirty) = (self.mouse_dx, self.mouse_dy, self.button_dirty);
                    let r = self.mouse_r0();
                    self.undo = Some(Undo::Mouse {
                        dx: dx0 - self.mouse_dx,
                        dy: dy0 - self.mouse_dy,
                        dirty,
                    });
                    r
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        self.reply = bytes.into();
    }

    fn finish_listen(&mut self) {
        if let Some((addr, reg, data)) = self.listen.take() {
            if reg == 3 && data.len() >= 2 {
                let new_addr = data[0] & 0x0F;
                let handler = data[1];
                if let Some(d) = self.device_mut(addr) {
                    if !matches!(handler, 0xFD..=0xFF) {
                        d.handler = handler;
                    }
                    d.address = new_addr;
                }
            }
        }
    }

    /// An ADB command from Egret: Talk returns the device register (`None` when
    /// the device is absent or has nothing), Listen takes `data`, Reset and
    /// Flush succeed with no data.
    pub fn egret_command(&mut self, cmd: u8, data: &[u8]) -> Option<Vec<u8>> {
        self.command(cmd);
        let op = (cmd >> 2) & 3;
        if op == 2 {
            if let Some((_, _, d)) = self.listen.as_mut() {
                d.extend_from_slice(data);
            }
            self.finish_listen();
            return Some(Vec::new());
        }
        if op == 3 {
            let r: Vec<u8> = self.reply.drain(..).collect();
            return (!r.is_empty()).then_some(r);
        }
        Some(Vec::new())
    }

    /// Data an autopolling Egret would send: the Talk register 0 command and
    /// the device bytes.
    pub fn egret_autopoll(&mut self) -> Option<(u8, Vec<u8>)> {
        for addr in [2u8, 3] {
            let cmd = addr << 4 | 0x0C;
            if let Some(d) = self.egret_command(cmd, &[]) {
                return Some((cmd, d));
            }
        }
        None
    }

    /// Advance time; returns a completed transfer, if any.
    pub fn advance(&mut self, cycles: u32) -> Option<ShiftDone> {
        if self.pending.is_none() {
            return self.autopoll(cycles);
        }
        self.countdown -= cycles as i32;
        if self.countdown > 0 {
            return None;
        }
        let done = self.pending.take()?;
        self.note(format!("DONE {done:?} int_low={}", self.int_low));
        if done.value.is_none() {
            self.out_pending = false;
            if self.state == 0 {
                let c = self.last_out;
                self.command(c);
                // INT low here would say that the command collided and must
                // be sent again. (A service request shown here made System
                // 6.0.8 send one keyboard flush for ever, with the pointer
                // frozen, when the mouse had moved as it was sent.)
                self.int_low = false;
            } else if let Some((_, _, data)) = self.listen.as_mut() {
                data.push(self.last_out);
            }
        }
        Some(done)
    }

    /// With the bus idle, start an unsolicited transfer for a device that
    /// has data: first the Talk R0 command byte, then (via ST cycling) the
    /// data bytes.
    fn autopoll(&mut self, cycles: u32) -> Option<ShiftDone> {
        if self.state != 3 || self.out_pending {
            return None;
        }
        self.idle_cycles += cycles as i32;
        if self.idle_cycles < POLL_DELAY {
            return None;
        }
        let poll = self.last_poll;
        let data = if self.device_has_data(poll) {
            if self.is_keyboard(poll) {
                let before: Vec<(u8, bool)> = self.keys.iter().take(2).copied().collect();
                self.undo = Some(Undo::Keys(before));
                self.keyboard_r0()
            } else {
                let (dx0, dy0, dirty) = (self.mouse_dx, self.mouse_dy, self.button_dirty);
                let r = self.mouse_r0();
                self.undo = Some(Undo::Mouse {
                    dx: dx0 - self.mouse_dx,
                    dy: dy0 - self.mouse_dy,
                    dirty,
                });
                r
            }
        } else if self.srq_pending(Some(poll)) {
            // The polled device is quiet (or, in a scan, the address empty)
            // but another wants service: an empty reply, whose second byte
            // carries the SRQ; the ROM then polls the next address.
            Vec::new()
        } else {
            return None;
        };
        let addr = poll;
        self.idle_cycles = 0;
        self.reply = data.into();
        let cmd = addr << 4 | 0x0C;
        self.last_out = cmd;
        self.note(format!("AUTOPOLL cmd={cmd:02X} reply={:02X?}", self.reply));
        Some(ShiftDone { value: Some(cmd) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send_command(a: &mut AdbTransceiver, cmd: u8) {
        a.sr_written(cmd, ACR_SR_OUT_EXT);
        a.set_state(0, ACR_SR_OUT_EXT);
        assert_eq!(a.advance(1000), Some(ShiftDone { value: None }));
    }

    fn read_reply(a: &mut AdbTransceiver) -> Vec<u8> {
        let mut out = Vec::new();
        let mut st = 1;
        loop {
            a.set_state(st, ACR_SR_IN_EXT);
            let done = a.advance(1000).expect("transfer completes");
            // INT low ends the data, except with the second byte (ST=10),
            // where it is the service request.
            if st == 1 && !a.int_level() {
                break;
            }
            out.push(done.value.unwrap());
            st = if st == 1 { 2 } else { 1 };
        }
        a.set_state(3, ACR_SR_IN_EXT);
        out
    }

    #[test]
    fn command_is_accepted_after_state_zero() {
        let mut a = AdbTransceiver::new();
        a.sr_written(0x1F, ACR_SR_OUT_EXT);
        assert_eq!(a.advance(10_000), None); // nothing until ST=00
        a.set_state(0, ACR_SR_OUT_EXT);
        assert_eq!(a.advance(1000), Some(ShiftDone { value: None }));
        assert_eq!(a.commands, vec![0x1F]);
    }

    #[test]
    fn absent_device_times_out() {
        let mut a = AdbTransceiver::new();
        send_command(&mut a, 0x0F); // Talk R3 at address 0: nobody there
        assert!(read_reply(&mut a).is_empty());
    }

    #[test]
    fn talk_register3_reports_address_and_handler() {
        let mut a = AdbTransceiver::new();
        send_command(&mut a, 0x3F);
        assert_eq!(read_reply(&mut a), vec![0x63, 1]); // mouse
        send_command(&mut a, 0x2F);
        assert_eq!(read_reply(&mut a), vec![0x62, 2]); // keyboard
    }

    #[test]
    fn mouse_talk_r0_returns_deltas_and_button() {
        let mut a = AdbTransceiver::new();
        a.mouse_move(5, -3);
        a.mouse_button(true);
        send_command(&mut a, 0x3C);
        // Button down clears bit 7 of byte 1; Y = -3, X = +5.
        assert_eq!(read_reply(&mut a), vec![0x7D, 0x85]);
        send_command(&mut a, 0x3C);
        assert!(read_reply(&mut a).is_empty(), "no data left");
    }

    #[test]
    fn large_motion_is_split_into_clamped_packets_without_losing_any() {
        let mut a = AdbTransceiver::new();
        a.mouse_move(200, -150);
        let (mut sx, mut sy) = (0i32, 0i32);
        for _ in 0..10 {
            if !a.mouse_has_data() {
                break;
            }
            let r = a.mouse_r0();
            let dy = i32::from((r[0] & 0x7F) as i8) - if r[0] & 0x40 != 0 { 128 } else { 0 };
            let dx = i32::from((r[1] & 0x7F) as i8) - if r[1] & 0x40 != 0 { 128 } else { 0 };
            assert!(
                (-63..=63).contains(&dx) && (-63..=63).contains(&dy),
                "{r:02X?}"
            );
            sx += dx;
            sy += dy;
        }
        assert_eq!((sx, sy), (200, -150));
        assert!(!a.mouse_has_data());
    }

    #[test]
    fn rearm_drops_stale_motion_and_releases_the_button() {
        let mut a = AdbTransceiver::new();
        a.mouse_move(500, 500);
        a.mouse_button(true);
        let _ = a.mouse_r0();
        a.mouse_rearm();
        assert!(a.mouse_has_data(), "button-up still has to be reported");
        let r = a.mouse_r0();
        assert_eq!(r[0] & 0x80, 0x80, "button up");
        assert_eq!((r[0] & 0x7F, r[1] & 0x7F), (0, 0));
        assert!(!a.mouse_has_data());
    }

    #[test]
    fn keyboard_events_are_queued_in_pairs() {
        let mut a = AdbTransceiver::new();
        a.key_event(0x00, true); // 'A' down
        a.key_event(0x00, false); // 'A' up
        a.key_event(0x01, true);
        send_command(&mut a, 0x2C);
        assert_eq!(read_reply(&mut a), vec![0x00, 0x80]);
        send_command(&mut a, 0x2C);
        assert_eq!(read_reply(&mut a), vec![0x01, 0xFF]);
    }

    /// The ADB keyboard (the SE's, the Classic's) reports each key of the
    /// numeric keypad with its own code, down and up.
    #[test]
    fn the_keyboard_reports_the_numeric_keypad_s_own_codes() {
        let mut a = AdbTransceiver::new();
        let keypad = [
            0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5B, 0x5C, // 0 to 9
            0x41, 0x43, 0x45, 0x47, 0x4B, 0x4C, 0x4E, 0x51, // . * + Clear / Enter - =
        ];
        for code in keypad {
            a.key_event(code, true);
            a.key_event(code, false);
            send_command(&mut a, 0x2C);
            assert_eq!(read_reply(&mut a), vec![code, code | 0x80], "{code:02X}");
        }
    }

    #[test]
    fn listen_register3_changes_address() {
        let mut a = AdbTransceiver::new();
        send_command(&mut a, 0x3B); // Listen R3 at address 3
        a.sr_written(0x64, ACR_SR_OUT_EXT);
        a.set_state(1, ACR_SR_OUT_EXT);
        a.advance(1000);
        a.sr_written(0x01, ACR_SR_OUT_EXT);
        a.set_state(2, ACR_SR_OUT_EXT);
        a.advance(1000);
        a.set_state(3, ACR_SR_OUT_EXT);
        assert_eq!(a.mouse.as_ref().unwrap().address, 4);
        send_command(&mut a, 0x4F);
        assert_eq!(read_reply(&mut a), vec![0x64, 1]);
    }

    /// The IIci ROM checks a move with a Talk straight after the Listen's
    /// data, without the bus going idle (ST=11) in between: the move must
    /// have happened. (Dropped, the ROM found the keyboard and mouse at
    /// every address it tried and polled those empty addresses for ever.)
    #[test]
    fn a_listen_completes_when_the_next_command_starts() {
        let mut a = AdbTransceiver::new();
        send_command(&mut a, 0x2B); // Listen R3 at address 2: move to F
        a.sr_written(0x6F, ACR_SR_OUT_EXT);
        a.set_state(1, ACR_SR_OUT_EXT);
        a.advance(1000);
        a.sr_written(0xFE, ACR_SR_OUT_EXT);
        a.set_state(2, ACR_SR_OUT_EXT);
        a.advance(1000);
        send_command(&mut a, 0x2F); // Talk R3 at 2: nobody there now
        assert!(read_reply(&mut a).is_empty());
        assert_eq!(a.keyboard.as_ref().unwrap().address, 0xF);
        send_command(&mut a, 0xFF);
        assert_eq!(
            read_reply(&mut a),
            vec![0x6F, 2],
            "the keyboard answers at F"
        );
    }

    /// Input in a Talk reply the Mac abandons before reading it goes back to
    /// its queue: a key-up lost there leaves the key down in the Mac.
    #[test]
    fn an_unread_reply_gives_its_input_back() {
        let mut a = AdbTransceiver::new();
        a.key_event(0x38, true);
        a.key_event(0x38, false);
        send_command(&mut a, 0x2C); // Talk R0 at the keyboard
        assert!(!a.keyboard_has_data(), "taken for the reply");
        send_command(&mut a, 0x3C); // the Mac moves on without reading it
        assert!(a.keyboard_has_data(), "given back");
        send_command(&mut a, 0x2C);
        assert_eq!(read_reply(&mut a), vec![0x38, 0xB8]);
        // A reply read in full is not given back.
        a.mouse_move(5, 0);
        send_command(&mut a, 0x3C);
        assert_eq!(read_reply(&mut a).len(), 2);
        send_command(&mut a, 0x2C);
        assert!(!a.mouse_has_data());
    }

    #[test]
    fn idle_bus_autopolls_devices_with_data() {
        let mut a = AdbTransceiver::new();
        assert_eq!(a.advance(100_000), None);
        a.mouse_move(1, 1);
        let done = a.advance(100_000).expect("autopoll starts");
        assert_eq!(done.value, Some(0x3C));
        a.set_state(1, ACR_SR_IN_EXT);
        assert_eq!(a.advance(1000).unwrap().value, Some(0x81)); // button up, Y = 1
    }

    #[test]
    fn talk_r0_serves_only_the_addressed_device() {
        let mut a = AdbTransceiver::new();
        a.mouse_move(3, 4);
        a.key_event(0x00, true);
        // The keyboard command returns key data and leaves the motion alone.
        send_command(&mut a, 0x2C);
        assert_eq!(read_reply(&mut a), vec![0x00, 0xFF]);
        assert!(a.mouse_has_data(), "mouse input untouched");
        // The mouse command returns motion and leaves the keyboard alone.
        a.key_event(0x01, true);
        send_command(&mut a, 0x3C);
        assert_eq!(read_reply(&mut a).len(), 2);
        assert!(a.keyboard_has_data(), "keyboard input untouched");
        // An address nobody has answers nothing and takes nothing.
        send_command(&mut a, 0x5C);
        assert!(read_reply(&mut a).is_empty());
        assert!(a.keyboard_has_data());
    }

    /// INT with the second byte of a reply, as the Mac samples it.
    fn srq_after(a: &mut AdbTransceiver, cmd: u8) -> bool {
        send_command(a, cmd);
        assert!(a.int_level(), "{cmd:02X} is accepted, not sent back");
        a.set_state(1, ACR_SR_IN_EXT);
        a.advance(1000).expect("first byte");
        a.set_state(2, ACR_SR_IN_EXT);
        a.advance(1000).expect("second byte");
        let srq = !a.int_level();
        a.set_state(1, ACR_SR_IN_EXT);
        a.advance(1000).expect("the end");
        assert!(!a.int_level(), "end of data");
        a.set_state(3, ACR_SR_IN_EXT);
        srq
    }

    #[test]
    fn srq_is_raised_only_for_a_different_address_with_input() {
        let mut a = AdbTransceiver::new();
        a.key_event(0x00, true);
        assert!(srq_after(&mut a, 0x3C), "the keyboard waits");
        assert!(srq_after(&mut a, 0x5C), "seen from an empty address too");
        assert!(!srq_after(&mut a, 0x2C), "not for the device being served");
        assert!(!srq_after(&mut a, 0x3C), "nothing pending anywhere");
    }

    /// INT low as a command completes tells the ROM to send it again. With
    /// the mouse moved as System 6.0.8 flushed the keyboard, the service
    /// request was shown there: the flush was sent for ever and the pointer
    /// stayed frozen.
    #[test]
    fn a_flush_is_accepted_while_the_mouse_has_moved() {
        let mut a = AdbTransceiver::new();
        a.mouse_move(5, 5);
        assert!(srq_after(&mut a, 0x21), "the mouse asks for service");
        assert!(a.mouse_has_data(), "the flush takes nothing from it");
    }

    /// The last address polled is empty: the autopoll still carries the
    /// service request, so that the ROM's scan goes on.
    #[test]
    fn an_autopoll_of_an_empty_address_asks_for_service() {
        let mut a = AdbTransceiver::new();
        send_command(&mut a, 0x4C);
        a.set_state(3, ACR_SR_IN_EXT);
        a.mouse_move(1, 1);
        assert_eq!(a.advance(100_000).unwrap().value, Some(0x4C));
        a.set_state(1, ACR_SR_IN_EXT);
        a.advance(1000).unwrap();
        assert!(!a.int_level(), "nobody answers at 4");
        a.set_state(2, ACR_SR_IN_EXT);
        a.advance(1000).unwrap();
        assert!(!a.int_level(), "but another device wants service");
        assert!(a.mouse_has_data());
    }
}
