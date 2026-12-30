//! The Macintosh 128K and 512K's keyboard and mouse, before ADB.
//!
//! **Keyboard** (the M0110 protocol): the Mac talks to the keyboard through
//! the VIA's shift register, clocked by the keyboard on CB1. It sends a
//! command byte (shift register out under external clock, ACR bits 4:2 =
//! 111), the shift-complete interrupt says it has gone, then the Mac turns
//! the register round (shift in under external clock, 011) and the
//! keyboard clocks back its reply, which raises the interrupt again.
//! Commands: Inquiry `$10` (answered with the next key transition, or with
//! "null" `$7B` after a quarter of a second without one), Instant `$14`
//! (the same at once), Model Number `$16`, Test `$36` (ACK `$7D`). A key
//! transition is `code << 1 | 1`, with bit 7 set for a release. The main
//! block's key codes are the ones ADB kept, so the ADB codes the desktop
//! sends are used as they are; the M0110 has no keypad, arrows or Control.
//!
//! The Macintosh Plus's **M0110A** has arrow keys and a numeric keypad.
//! Their transitions go as two bytes: the keypad prefix `$79`, which the
//! Mac answers with Instant, then the transition of the key's code less
//! `$40` (the Plus's ROM, `$40262E`, adds `$40` back and translates it
//! through the keypad's own table). The keypad keys have the codes ADB
//! kept (`$52` is 0); the arrows have the Plus's own codes (left `$46`,
//! right `$42`, up `$4D`, down `$48`), which ADB moved to `$7B`-`$7E`.
//! The keypad's `=`, `/`, `*` and `+` share the arrows' codes (down, up,
//! right, left) and the keyboard sends them as Shift going down, the
//! arrow, and Shift going up again on release; with Shift already held it
//! sends the arrow alone. The arrows arrive here with either of ADB's
//! numberings: the raw `$3B`-`$3E` the desktop sends, or `$7B`-`$7E`.
//!
//! **Mouse**: each axis is a quadrature pair. X1 and Y1 drive the SCC's
//! DCD inputs (channel A and channel B), whose changes raise the SCC's
//! external/status interrupt; X2 and Y2 are VIA PB4 and PB5, which the
//! interrupt handler reads to tell the direction. The button is PB3 (low
//! when pressed). One edge of X1 or Y1 is one count; the next edge waits
//! until the Mac has taken the interrupt for the last one.
//!
//! The counts of one move are spread over most of a frame, as a hand's
//! are, and the two axes take turns. Sent together they would arrive while
//! the cursor task of the vertical blanking interrupt runs, and the task
//! loses them: it reads the interrupt handlers' position (`MTemp`), and
//! the SCC interrupt, a level above it, can update the position before the
//! task writes back the value it read (the Plus's ROM, `$401E98` to
//! `$401EDC`).

use std::collections::VecDeque;

/// CPU cycles of one byte on the keyboard's clock (about 330 µs).
const BYTE_CYCLES: u32 = 2_600;
/// The keyboard holds an Inquiry this long (a quarter of a second at
/// 7.8336 MHz) before answering "null".
const INQUIRY_CYCLES: u32 = 1_958_400;
/// "Null": no key transition.
pub const NULL: u8 = 0x7B;
/// The answer to Test.
pub const ACK: u8 = 0x7D;
/// The M0110's answer to Model Number (bit 0 set, model 1 in bits 3:1).
pub const MODEL: u8 = 0x03;
/// The M0110A's answer to Model Number (model 5).
pub const MODEL_M0110A: u8 = 0x0B;
/// The M0110A's prefix before an arrow or keypad key's transition.
pub const KEYPAD: u8 = 0x79;
/// The Shift key's code.
const SHIFT: u8 = 0x38;

/// ACR bits 4:2: shift out under external clock.
const SHIFT_OUT_EXT: u8 = 0x1C;
/// ACR bits 4:2: shift in under external clock.
const SHIFT_IN_EXT: u8 = 0x0C;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum KbState {
    #[default]
    Idle,
    /// A command byte is being clocked out of the Mac.
    Receiving { cmd: u8, left: u32 },
    /// The command went; the reply waits for the Mac to listen.
    Replying { cmd: u8, waited: u32 },
}

/// What the keyboard did to the VIA in a stretch of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KbEvent {
    /// The command byte has been shifted out: raise the shift interrupt.
    Sent,
    /// A reply byte has been shifted in: put it in SR and raise the interrupt.
    Reply(u8),
}

/// The M0110 keyboard (see the module documentation).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Keyboard {
    state: KbState,
    /// Key transitions not yet sent.
    queue: VecDeque<u8>,
    /// Commands received (diagnostics, the last few).
    #[serde(skip)]
    pub commands: Vec<u8>,
    /// The M0110A (the Plus's): arrows and keypad, behind the prefix `$79`.
    #[serde(default)]
    pub m0110a: bool,
    /// Shift is held, so a keypad `+`, `*`, `/` or `=` brings none of its own.
    #[serde(default)]
    shift: bool,
    /// The keypad keys held that brought their own Shift (a bit each).
    #[serde(default)]
    own_shift: u8,
}

impl Keyboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// The Macintosh Plus's keyboard, with arrows and a keypad.
    pub fn new_m0110a() -> Self {
        Self {
            m0110a: true,
            ..Self::default()
        }
    }

    /// The code an ADB key has on the M0110A's keypad block, if it has one
    /// there: the arrows (ADB's raw `$3B`-`$3E`, or `$7B`-`$7E`) and the
    /// keypad's digits, point, minus, Enter and Clear.
    fn keypad_code(code: u8) -> Option<u8> {
        match code {
            0x3B | 0x7B => Some(0x46), // left
            0x3C | 0x7C => Some(0x42), // right
            0x3D | 0x7D => Some(0x48), // down
            0x3E | 0x7E => Some(0x4D), // up
            0x41 | 0x47 | 0x4C | 0x4E | 0x52..=0x59 | 0x5B | 0x5C => Some(code),
            _ => None,
        }
    }

    /// The arrow's code a keypad `+`, `*`, `/` or `=` is sent as under
    /// Shift, and the key's bit in `own_shift`.
    fn shifted_keypad_code(code: u8) -> Option<(u8, u8)> {
        match code {
            0x45 => Some((0x46, 1)), // +
            0x43 => Some((0x42, 2)), // *
            0x4B => Some((0x4D, 4)), // /
            0x51 => Some((0x48, 8)), // =
            _ => None,
        }
    }

    /// The Mac wrote the shift register with `acr` as it is: a command when
    /// the register shifts out under the keyboard's clock.
    pub fn sr_written(&mut self, val: u8, acr: u8) {
        if acr & 0x1C != SHIFT_OUT_EXT {
            return;
        }
        if self.commands.len() >= 64 {
            self.commands.remove(0);
        }
        self.commands.push(val);
        self.state = KbState::Receiving {
            cmd: val,
            left: BYTE_CYCLES,
        };
    }

    /// A key went down or up. `code` is the key's code (ADB's numbering,
    /// which the M0110 shares); keys the M0110 does not have are dropped.
    pub fn key_event(&mut self, code: u8, down: bool) {
        let up = if down { 0 } else { 0x80 };
        if code == SHIFT {
            self.shift = down;
        }
        if self.m0110a {
            if let Some((k, bit)) = Self::shifted_keypad_code(code) {
                if self.queue.len() > 28 {
                    return;
                }
                let key = (k - 0x40) << 1 | 1 | up;
                if down {
                    if !self.shift && self.own_shift == 0 {
                        self.queue.push_back(SHIFT << 1 | 1);
                    }
                    if !self.shift {
                        self.own_shift |= bit;
                    }
                    self.queue.extend([KEYPAD, key]);
                } else {
                    self.queue.extend([KEYPAD, key]);
                    let had = self.own_shift;
                    self.own_shift &= !bit;
                    if had != 0 && self.own_shift == 0 && !self.shift {
                        self.queue.push_back(SHIFT << 1 | 1 | 0x80);
                    }
                }
                return;
            }
            if let Some(k) = Self::keypad_code(code) {
                if self.queue.len() < 31 {
                    self.queue.push_back(KEYPAD);
                    self.queue.push_back((k - 0x40) << 1 | 1 | up);
                }
                return;
            }
        }
        if code > 0x3A || code == 0x36 {
            return; // keypad, arrows, function keys, Control
        }
        if self.queue.len() < 32 {
            self.queue.push_back(code << 1 | 1 | up);
        }
    }

    /// Key transitions waiting.
    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Advance by `cycles`, with the VIA's ACR as it is now.
    pub fn advance(&mut self, cycles: u32, acr: u8) -> Option<KbEvent> {
        match self.state {
            KbState::Idle => None,
            KbState::Receiving { cmd, left } => {
                if left > cycles {
                    self.state = KbState::Receiving {
                        cmd,
                        left: left - cycles,
                    };
                    None
                } else {
                    self.state = KbState::Replying { cmd, waited: 0 };
                    Some(KbEvent::Sent)
                }
            }
            KbState::Replying { cmd, waited } => {
                let waited = waited.saturating_add(cycles);
                // The reply goes only once the Mac is listening, and takes
                // a byte's time on the wire.
                if acr & 0x1C != SHIFT_IN_EXT || waited < BYTE_CYCLES {
                    self.state = KbState::Replying { cmd, waited };
                    return None;
                }
                let reply = match cmd {
                    0x10 => match self.queue.pop_front() {
                        Some(k) => k,
                        None if waited >= INQUIRY_CYCLES => NULL,
                        None => {
                            self.state = KbState::Replying { cmd, waited };
                            return None;
                        }
                    },
                    0x14 => self.queue.pop_front().unwrap_or(NULL),
                    0x16 if self.m0110a => MODEL_M0110A,
                    0x16 => MODEL,
                    0x36 => ACK,
                    _ => NULL,
                };
                self.state = KbState::Idle;
                Some(KbEvent::Reply(reply))
            }
        }
    }
}

/// CPU cycles between two counts of the mouse at least.
const COUNT_CYCLES: u32 = 800;

/// The counts of one move go out over this many CPU cycles (three quarters
/// of a compact Mac's frame of 130,240), the first after one interval.
const SPREAD_CYCLES: u32 = 100_000;

/// The quadrature mouse (see the module documentation).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct QuadMouse {
    /// Counts still to send (right and down are positive).
    pub dx: i32,
    pub dy: i32,
    /// X1 (SCC DCD A), X2 (VIA PB4), Y1 (SCC DCD B), Y2 (VIA PB5).
    pub x1: bool,
    pub x2: bool,
    pub y1: bool,
    pub y2: bool,
    pub button: bool,
    timer: u32,
    /// Cycles between counts of the move being sent (0 in old save states:
    /// `COUNT_CYCLES`).
    #[serde(default)]
    interval: u32,
    /// Y has the next count when both axes have one (they take turns).
    #[serde(default)]
    y_turn: bool,
}

/// One count of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseEdge {
    /// X1 changed (to the value given): SCC channel A's DCD.
    X(bool),
    /// Y1 changed: SCC channel B's DCD.
    Y(bool),
}

impl QuadMouse {
    pub fn new() -> Self {
        Self::default()
    }

    /// Movement to send, in counts (one count is one pixel: the 64K ROM
    /// does not accelerate).
    pub fn moved(&mut self, dx: i32, dy: i32) {
        if self.dx == 0 && self.dy == 0 {
            // A new move: its first count waits one interval.
            self.timer = 0;
        }
        self.dx = (self.dx + dx).clamp(-4096, 4096);
        self.dy = (self.dy + dy).clamp(-4096, 4096);
        let counts = self.dx.unsigned_abs() + self.dy.unsigned_abs();
        self.interval = (SPREAD_CYCLES / counts.max(1)).max(COUNT_CYCLES);
    }

    /// VIA port B's mouse bits: PB3 (button, low when down), PB4 (X2), PB5 (Y2).
    pub fn pb_bits(&self) -> u8 {
        u8::from(!self.button) << 3 | u8::from(self.x2) << 4 | u8::from(self.y2) << 5
    }

    /// Advance by `cycles`; `x_busy` and `y_busy` say the Mac has not yet
    /// taken the interrupt of that axis's last count. Returns a count when
    /// one is due. The direction is in X2 (Y2) as the edge arrives: X1
    /// equal to X2 after the edge is a move left, Y1 equal to Y2 a move
    /// down (the two pairs are wired in opposite phase; checked against
    /// the 64K ROM's handler, which moves the pointer that way).
    pub fn advance(&mut self, cycles: u32, x_busy: bool, y_busy: bool) -> Option<MouseEdge> {
        self.timer = self.timer.saturating_add(cycles);
        if self.timer < self.interval.max(COUNT_CYCLES) {
            return None;
        }
        let x_ready = self.dx != 0 && !x_busy;
        let y_ready = self.dy != 0 && !y_busy;
        if x_ready && !(y_ready && self.y_turn) {
            self.y_turn = true;
            self.timer = 0;
            let right = self.dx > 0;
            self.dx -= if right { 1 } else { -1 };
            self.x1 = !self.x1;
            self.x2 = if right { !self.x1 } else { self.x1 };
            return Some(MouseEdge::X(self.x1));
        }
        if y_ready {
            self.y_turn = false;
            self.timer = 0;
            let down = self.dy > 0;
            self.dy -= if down { 1 } else { -1 };
            self.y1 = !self.y1;
            self.y2 = if down { self.y1 } else { !self.y1 };
            return Some(MouseEdge::Y(self.y1));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(k: &mut Keyboard, acr: u8, cycles: u32) -> Option<KbEvent> {
        let mut t = 0;
        while t < cycles {
            if let Some(e) = k.advance(100, acr) {
                return Some(e);
            }
            t += 100;
        }
        None
    }

    #[test]
    fn the_keyboard_answers_its_commands_when_the_mac_listens() {
        let mut k = Keyboard::new();
        k.sr_written(0x16, SHIFT_IN_EXT);
        assert_eq!(
            run(&mut k, SHIFT_IN_EXT, 10_000),
            None,
            "not a command: shifting in"
        );
        k.sr_written(0x16, SHIFT_OUT_EXT);
        assert_eq!(run(&mut k, SHIFT_OUT_EXT, 10_000), Some(KbEvent::Sent));
        assert_eq!(
            run(&mut k, SHIFT_OUT_EXT, 10_000),
            None,
            "waits for the Mac to listen"
        );
        assert_eq!(
            run(&mut k, SHIFT_IN_EXT, 10_000),
            Some(KbEvent::Reply(MODEL))
        );
        k.sr_written(0x36, SHIFT_OUT_EXT);
        run(&mut k, SHIFT_OUT_EXT, 10_000);
        assert_eq!(run(&mut k, SHIFT_IN_EXT, 10_000), Some(KbEvent::Reply(ACK)));
    }

    #[test]
    fn an_inquiry_waits_for_a_key_or_a_quarter_second() {
        let mut k = Keyboard::new();
        k.sr_written(0x10, SHIFT_OUT_EXT);
        run(&mut k, SHIFT_OUT_EXT, 10_000);
        assert_eq!(
            run(&mut k, SHIFT_IN_EXT, 100_000),
            None,
            "held while no key moves"
        );
        k.key_event(0x00, true); // A down
        assert_eq!(
            run(&mut k, SHIFT_IN_EXT, 10_000),
            Some(KbEvent::Reply(0x01))
        );
        k.key_event(0x31, false); // space up
        k.sr_written(0x14, SHIFT_OUT_EXT);
        run(&mut k, SHIFT_OUT_EXT, 10_000);
        assert_eq!(
            run(&mut k, SHIFT_IN_EXT, 10_000),
            Some(KbEvent::Reply(0xE3))
        );
        k.sr_written(0x10, SHIFT_OUT_EXT);
        run(&mut k, SHIFT_OUT_EXT, 10_000);
        assert_eq!(
            run(&mut k, SHIFT_IN_EXT, INQUIRY_CYCLES + 10_000),
            Some(KbEvent::Reply(NULL))
        );
        k.key_event(0x7B, true); // an arrow: the M0110 has none
        k.key_event(0x36, true); // Control
        assert_eq!(k.pending(), 0);
    }

    /// The Plus's M0110A: model $0B, and an arrow or keypad key as the
    /// keypad prefix, which the Mac answers with Instant, then the
    /// transition of its code less $40 (the ROM adds $40 back).
    #[test]
    fn the_m0110a_sends_arrows_and_the_keypad_after_its_prefix() {
        let mut k = Keyboard::new_m0110a();
        let ask = |k: &mut Keyboard, cmd: u8| {
            k.sr_written(cmd, SHIFT_OUT_EXT);
            run(k, SHIFT_OUT_EXT, 10_000);
            match run(k, SHIFT_IN_EXT, INQUIRY_CYCLES + 10_000) {
                Some(KbEvent::Reply(v)) => v,
                e => panic!("no reply to {cmd:02X}: {e:?}"),
            }
        };
        assert_eq!(ask(&mut k, 0x16), MODEL_M0110A);
        k.key_event(0x7B, true); // left arrow (the Plus's $46)
        k.key_event(0x7B, false);
        k.key_event(0x52, true); // keypad 0
        k.key_event(0x00, true); // A, no prefix
        assert_eq!(ask(&mut k, 0x10), KEYPAD);
        assert_eq!(ask(&mut k, 0x14), 0x0D, "$46 - $40, down");
        assert_eq!(ask(&mut k, 0x10), KEYPAD);
        assert_eq!(ask(&mut k, 0x14), 0x8D, "and up");
        assert_eq!(ask(&mut k, 0x10), KEYPAD);
        assert_eq!(ask(&mut k, 0x14), 0x25, "$52 - $40");
        assert_eq!(ask(&mut k, 0x10), 0x01, "A");
        for (adb, plus) in [(0x7C, 0x42), (0x7D, 0x48), (0x7E, 0x4D), (0x4C, 0x4C)] {
            k.key_event(adb, true);
            assert_eq!(ask(&mut k, 0x10), KEYPAD);
            assert_eq!(ask(&mut k, 0x14), (plus - 0x40) << 1 | 1, "{adb:02X}");
        }
        k.key_event(0x36, true); // Control: not on the M0110A
        assert_eq!(k.pending(), 0);
    }

    /// What the M0110A queues for a key going down and up.
    fn sent(k: &mut Keyboard, code: u8) -> Vec<u8> {
        k.key_event(code, true);
        k.key_event(code, false);
        k.queue.drain(..).collect()
    }

    /// Every key of the numeric keypad, by the code the desktop sends (ADB's),
    /// goes out behind the keypad prefix as its own code less $40, so the
    /// Plus sees the keypad's digits and not the top row's.
    #[test]
    fn the_m0110a_sends_every_keypad_key_and_the_desktop_s_arrows() {
        let mut k = Keyboard::new_m0110a();
        let digits = [0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5B, 0x5C];
        let others = [0x41, 0x47, 0x4C, 0x4E]; // point, Clear, Enter, minus
        for code in digits.into_iter().chain(others) {
            let t = (code - 0x40) << 1 | 1;
            assert_eq!(
                sent(&mut k, code),
                [KEYPAD, t, KEYPAD, t | 0x80],
                "{code:02X}"
            );
        }
        // The top row's 6 is another key: no prefix.
        assert_eq!(sent(&mut k, 0x16), [0x2D, 0xAD]);
        // The arrows as the desktop numbers them (ADB's raw codes).
        for (adb, plus) in [(0x3B, 0x46), (0x3C, 0x42), (0x3D, 0x48), (0x3E, 0x4D)] {
            let t = (plus - 0x40) << 1 | 1;
            assert_eq!(
                sent(&mut k, adb),
                [KEYPAD, t, KEYPAD, t | 0x80],
                "{adb:02X}"
            );
        }
        // + * / = are the arrows under a Shift of the keyboard's own.
        for (adb, plus) in [(0x45, 0x46), (0x43, 0x42), (0x4B, 0x4D), (0x51, 0x48)] {
            let t = (plus - 0x40) << 1 | 1;
            assert_eq!(
                sent(&mut k, adb),
                [0x71, KEYPAD, t, KEYPAD, t | 0x80, 0xF1],
                "{adb:02X}"
            );
        }
        // With Shift held the keyboard adds none, and lets none go.
        k.key_event(SHIFT, true);
        k.queue.clear();
        assert_eq!(sent(&mut k, 0x45), [KEYPAD, 0x0D, KEYPAD, 0x8D]);
        k.key_event(SHIFT, false);
        k.queue.clear();
        // The M0110 has no keypad.
        let mut plain = Keyboard::new();
        assert_eq!(sent(&mut plain, 0x58), []);
        assert_eq!(sent(&mut plain, 0x45), []);
    }

    #[test]
    fn the_mouse_counts_one_edge_per_interrupt_with_its_direction_in_x2() {
        let mut m = QuadMouse::new();
        m.moved(2, -1);
        let mut edges = Vec::new();
        for _ in 0..200 {
            if let Some(e) = m.advance(COUNT_CYCLES, false, false) {
                let left_or_down = match e {
                    MouseEdge::X(x1) => x1 == m.x2,
                    MouseEdge::Y(y1) => y1 == m.y2,
                };
                edges.push((e, left_or_down));
            }
        }
        assert_eq!(
            edges,
            [
                (MouseEdge::X(true), false),
                (MouseEdge::Y(true), false),
                (MouseEdge::X(false), false)
            ],
            "the axes take turns"
        );
        m.moved(1, 0);
        assert_eq!(
            m.advance(SPREAD_CYCLES, true, false),
            None,
            "waits for the Mac"
        );
        assert!(m.advance(SPREAD_CYCLES, false, false).is_some());
        m.button = true;
        assert_eq!(m.pb_bits() & 0x08, 0, "PB3 low with the button down");
    }

    #[test]
    fn a_moves_counts_are_spread_over_most_of_a_frame() {
        let mut m = QuadMouse::new();
        m.advance(1_000_000, false, false); // idle for a long time
        m.moved(3, 2);
        let mut at = Vec::new();
        for t in (0..130_000).step_by(100) {
            if m.advance(100, false, false).is_some() {
                at.push(t + 100);
            }
        }
        assert_eq!(at.len(), 5, "every count sent within the frame: {at:?}");
        assert!(
            at[0] >= 20_000,
            "the first count waits one interval: {at:?}"
        );
        assert!(*at.last().unwrap() <= SPREAD_CYCLES, "{at:?}");
        // A move of many counts goes as fast as the Mac takes them.
        m.moved(1000, 0);
        let mut sent = 0;
        for _ in 0..1000 {
            sent += usize::from(m.advance(COUNT_CYCLES, false, false).is_some());
        }
        assert_eq!(sent, 1000);
    }

    #[test]
    fn the_mouse_without_its_pacing_in_an_old_state_still_counts() {
        let mut m = QuadMouse::new();
        m.dx = 1; // as an old save state would leave it, no interval
        assert!(m.advance(COUNT_CYCLES, false, false).is_some());
        m.button = true;
        assert_eq!(m.pb_bits() & 0x08, 0, "PB3 low with the button down");
    }
}
