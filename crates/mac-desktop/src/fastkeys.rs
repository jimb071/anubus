//! Key presses while the Mac runs faster than real time (2x to 8x,
//! Unthrottled, the boot fast-forward).
//!
//! The Mac times a held key in its own time and repeats it after its
//! delay (Mac OS X's is a few hundred milliseconds). At 4x a 120 ms press
//! is 480 ms of the Mac's time, past that delay: a typed letter came out
//! twice ("google.coom"). So while fast, an ordinary key is let go after
//! [`HOLD_FRAMES`] of the Mac's frames, and the host's own release later
//! is dropped. The modifiers stay down as long as the host holds them, so
//! Command-Q and capitals still work. At 1x nothing changes: the Mac sees
//! the host's press and release and repeats a held key itself.

use std::collections::HashSet;

/// How long an ordinary key stays down while fast: 3 frames, 50 ms of
/// the Mac's time (longer than a keyboard poll, shorter than any repeat
/// delay).
pub const HOLD_FRAMES: u32 = 3;

/// ADB codes held as long as the host holds them: Control, Command, Shift,
/// Caps Lock, Option and the right-hand Shift, Option and Control. These
/// are ADB's raw codes, as the host's key table sends them: Control is
/// `$36`. (`$3B`, Control's virtual code, is the left arrow here; it stood in
/// this list, so above 1x Control was let go after three frames.)
const MODIFIERS: [u8; 8] = [0x36, 0x37, 0x38, 0x39, 0x3A, 0x7B, 0x7C, 0x7D];

#[derive(Default)]
pub struct FastKeys {
    /// Keys down in the Mac that will be let go: (ADB code, frames left).
    held: Vec<(u8, u32)>,
    /// Keys let go early whose host release has not come yet.
    released: HashSet<u8>,
}

impl FastKeys {
    /// A key event from the host; `fast` when the Mac runs above 1x.
    /// True when the Mac should be sent it now.
    pub fn key(&mut self, code: u8, down: bool, fast: bool) -> bool {
        if down {
            self.released.remove(&code);
            self.held.retain(|&(c, _)| c != code);
            if fast && !MODIFIERS.contains(&code) {
                self.held.push((code, HOLD_FRAMES));
            }
            true
        } else {
            self.held.retain(|&(c, _)| c != code);
            // Already let go: the Mac has had its release.
            !self.released.remove(&code)
        }
    }

    /// Once a Mac frame, before it runs: lets go of the keys whose time
    /// is up through `send(code, down)`.
    pub fn tick(&mut self, send: &mut dyn FnMut(u8, bool)) {
        let mut k = 0;
        while k < self.held.len() {
            self.held[k].1 = self.held[k].1.saturating_sub(1);
            if self.held[k].1 == 0 {
                let (code, _) = self.held.remove(k);
                self.released.insert(code);
                send(code, false);
            } else {
                k += 1;
            }
        }
    }

    /// Forget everything (a new or loaded machine starts with no key down).
    pub fn clear(&mut self) {
        *self = FastKeys::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_let_go_after_three_frames_while_fast_and_its_late_release_dropped() {
        let mut k = FastKeys::default();
        let mut sent = Vec::new();
        // 'm' (ADB 0x2E) pressed at 4x.
        assert!(k.key(0x2E, true, true));
        for _ in 0..HOLD_FRAMES - 1 {
            k.tick(&mut |c, d| sent.push((c, d)));
        }
        assert!(sent.is_empty(), "still down for {} frames", HOLD_FRAMES - 1);
        k.tick(&mut |c, d| sent.push((c, d)));
        assert_eq!(sent, [(0x2E, false)], "let go on the third frame");
        k.tick(&mut |c, d| sent.push((c, d)));
        assert_eq!(sent.len(), 1, "once");
        // The host's release, later: the Mac already had it.
        assert!(!k.key(0x2E, false, true));
        // Released by the host before its time: sent, and nothing later.
        assert!(k.key(0x2E, true, true));
        assert!(k.key(0x2E, false, true));
        for _ in 0..HOLD_FRAMES {
            k.tick(&mut |c, d| sent.push((c, d)));
        }
        assert_eq!(sent.len(), 1, "no second release");
    }

    #[test]
    fn modifiers_stay_down_while_fast_and_nothing_changes_at_1x() {
        let mut k = FastKeys::default();
        let mut sent = Vec::new();
        // Command held at 4x while Q is pressed: Command stays down.
        assert!(k.key(0x37, true, true));
        assert!(k.key(0x0C, true, true));
        for _ in 0..10 {
            k.tick(&mut |c, d| sent.push((c, d)));
        }
        assert_eq!(sent, [(0x0C, false)], "Q let go, Command held");
        // Control (`$36`, as the host's key table sends it) is a modifier;
        // the left arrow (`$3B`) is an ordinary key.
        sent.clear();
        assert!(k.key(0x36, true, true));
        assert!(k.key(0x3B, true, true));
        for _ in 0..10 {
            k.tick(&mut |c, d| sent.push((c, d)));
        }
        assert_eq!(sent, [(0x3B, false)], "the arrow let go, Control held");
        assert!(k.key(0x36, false, true));
        assert!(!k.key(0x3B, false, true));
        sent.clear();
        assert!(k.key(0x37, false, true), "Command's release goes through");
        // At 1x a held key stays down until the host lets go (the Mac
        // repeats it).
        sent.clear();
        assert!(k.key(0x2E, true, false));
        for _ in 0..60 {
            k.tick(&mut |c, d| sent.push((c, d)));
        }
        assert!(sent.is_empty());
        assert!(k.key(0x2E, false, false));
        // Clear forgets a key let go early: its release is sent again
        // (harmless; a new machine starts with no key down).
        assert!(k.key(0x2E, true, true));
        for _ in 0..HOLD_FRAMES {
            k.tick(&mut |_, _| {});
        }
        k.clear();
        assert!(k.key(0x2E, false, true));
    }
}
