//! When a system dialog may open.
//!
//! Windows shows a new message box or file dialog only once its thread has
//! no messages left, and a repaint asked for counts as one. winit puts a
//! repaint that comes while a dialog is open back in the queue (0.30,
//! `WM_PAINT` while `should_buffer`), so a dialog opened with one waiting is
//! never shown: its owner is disabled, a click on it only beeps, and the
//! application cannot be used or closed. So a dialog waits until the event
//! loop has gone round without painting any window.

use std::time::{Duration, Instant};

/// Open the dialog after this long whatever is painted: a window that asks
/// for a repaint each time it is painted must not stop the application.
const LONGEST: Duration = Duration::from_secs(1);

/// Tells when no repaint waits. Give it every repaint
/// ([`DialogGate::painted`]); with a dialog to open, ask
/// [`DialogGate::ready`] in `about_to_wait`, and while it says no return at
/// once with `ControlFlow::Poll`, asking for no repaint.
#[derive(Debug, Default)]
pub struct DialogGate {
    painted: bool,
    since: Option<Instant>,
}

impl DialogGate {
    /// A window was painted (`WindowEvent::RedrawRequested`).
    pub fn painted(&mut self) {
        self.painted = true;
    }

    /// Whether a dialog can open now: a whole round since the first call
    /// painted nothing. (winit ends a round after each repaint, so one with
    /// a repaint in it may have left another window's waiting.)
    pub fn ready(&mut self, now: Instant) -> bool {
        let painted = std::mem::take(&mut self.painted);
        match self.since {
            None => {
                self.since = Some(now);
                false
            }
            Some(since) if painted && now.duration_since(since) < LONGEST => false,
            Some(_) => {
                self.since = None;
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_waits_for_a_round_that_paints_nothing() {
        let t = Instant::now();
        let mut g = DialogGate::default();
        // The first call may follow a request made in the same round.
        assert!(!g.ready(t));
        // Two windows had a repaint waiting: one is painted in each round.
        g.painted();
        assert!(!g.ready(t));
        g.painted();
        assert!(!g.ready(t));
        assert!(g.ready(t));
        // The next dialog waits again.
        assert!(!g.ready(t));
        assert!(g.ready(t));
    }

    #[test]
    fn a_window_that_never_stops_painting_does_not_hold_it_for_ever() {
        let t = Instant::now();
        let mut g = DialogGate::default();
        assert!(!g.ready(t));
        g.painted();
        assert!(!g.ready(t + LONGEST / 2));
        g.painted();
        assert!(g.ready(t + LONGEST));
    }
}
