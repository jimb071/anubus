//! Cycle-timestamped event queue. Time is in CPU clock cycles.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Debug, Default)]
pub struct Scheduler {
    now: u64,
    seq: u64,
    queue: BinaryHeap<Reverse<(u64, u64, u32)>>,
}

impl Scheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub const fn now(&self) -> u64 {
        self.now
    }

    /// Schedule `event` to fire `delay` cycles from now. Equal timestamps
    /// fire in scheduling order.
    pub fn schedule(&mut self, delay: u64, event: u32) {
        self.seq += 1;
        self.queue
            .push(Reverse((self.now + delay, self.seq, event)));
    }

    /// Cycles until the next event, if any.
    pub fn next_in(&self) -> Option<u64> {
        self.queue
            .peek()
            .map(|Reverse((t, _, _))| t.saturating_sub(self.now))
    }

    /// Advance time by `cycles`; returns the next event that is now due.
    /// Call repeatedly until it returns `None`.
    pub fn advance(&mut self, cycles: u64) {
        self.now += cycles;
    }

    pub fn pop_due(&mut self) -> Option<u32> {
        match self.queue.peek() {
            Some(Reverse((t, _, _))) if *t <= self.now => {
                self.queue.pop().map(|Reverse((_, _, e))| e)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_in_order() {
        let mut s = Scheduler::new();
        s.schedule(10, 2);
        s.schedule(5, 1);
        s.schedule(10, 3);
        assert_eq!(s.next_in(), Some(5));
        s.advance(4);
        assert_eq!(s.pop_due(), None);
        s.advance(6);
        assert_eq!(s.pop_due(), Some(1));
        assert_eq!(s.pop_due(), Some(2));
        assert_eq!(s.pop_due(), Some(3));
        assert_eq!(s.pop_due(), None);
    }
}
