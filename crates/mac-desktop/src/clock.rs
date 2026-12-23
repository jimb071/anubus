//! The guest's clock against the host's.
//!
//! The Mac's clock chip (the PRAM chip, Egret, Cuda, the PMU) holds local
//! time and counts seconds of emulated time, and so does the guest's own
//! count (`Time` at `0x20C`, kept by the one-second interrupt on the 68k
//! Macs and from the time base under Mac OS 9). Above 1x both run ahead of
//! the host, below it (a slow host, a pause) they fall behind. `ClockSync`
//! pulls them back to the host's time about once a second, keeping any
//! offset the user set in the Mac.
//!
//! Mac OS X keeps its own time from the time base and reads the chip only
//! at start-up; it converts the chip's local time to UTC with the time zone
//! in PRAM (`set_time_zone`).

use crate::machine::Mac;

/// Seconds from 1904-01-01 (the Mac's epoch) to 1970-01-01.
pub const MAC_EPOCH_OFFSET: i64 = 2_082_844_800;

/// The chip is set again when it is this many seconds off the host.
const SLACK: i64 = 2;

/// A move of the chip this far from what the frames run explain was made
/// by the guest (Date & Time, the Map control panel, a network time
/// server): kept as the user's offset rather than undone.
const SET_BY_GUEST: f64 = 3.0;

/// The host's local time in Mac seconds.
pub fn host_now_mac(local_unix: u64) -> i64 {
    local_unix as i64 + MAC_EPOCH_OFFSET
}

/// Keeps the guest's clock with the host's.
#[derive(Debug, Default)]
pub struct ClockSync {
    /// What the user set the Mac's clock to, against the host's.
    offset: i64,
    /// The chip's seconds and the machine's frame count at the last check.
    last: Option<(u32, u64)>,
}

impl ClockSync {
    /// Check the clock against `host` (local time, Mac seconds): returns
    /// the seconds it was moved by, if it was.
    pub fn check(&mut self, mac: &mut Mac, host: i64) -> Option<i64> {
        let chip = mac.clock();
        let frames = mac.frames();
        if let Some((was, at)) = self.last {
            // The chip counts emulated seconds; a frame is about 1/60 s on
            // every model.
            let ran = frames.saturating_sub(at) as f64 / 60.0;
            let moved = f64::from(chip.wrapping_sub(was) as i32);
            if (moved - ran).abs() > SET_BY_GUEST + ran * 0.01 {
                self.offset = i64::from(chip) - host;
            }
        }
        let target = host + self.offset;
        let delta = target - i64::from(chip);
        let moved = delta.abs() >= SLACK;
        let chip = if moved {
            // `Time` follows only while it counts with the chip: the Mac OS
            // keeps it there. Under Mac OS X, or before the system has
            // started, the word is something else and stays as it is.
            if let Some(time) = mac.low_time() {
                if (i64::from(time) - i64::from(chip)).abs() <= SLACK {
                    mac.set_low_time((i64::from(time) + delta) as u32);
                }
            }
            mac.set_clock(target as u32);
            target as u32
        } else {
            chip
        };
        self.last = Some((chip, frames));
        moved.then_some(delta)
    }
}

/// The host's offset from UTC now, in seconds, and whether that includes
/// daylight saving time (the offset is larger than in one of January and
/// July).
pub fn host_zone() -> (i32, bool) {
    use chrono::{Datelike, Local, Offset, TimeZone};
    let now = Local::now();
    let offset = now.offset().fix().local_minus_utc();
    let at = |month| {
        Local
            .with_ymd_and_hms(now.year(), month, 1, 12, 0, 0)
            .single()
            .map(|t| t.offset().fix().local_minus_utc())
    };
    let standard = at(1).into_iter().chain(at(7)).min().unwrap_or(offset);
    (offset, offset > standard)
}

/// Write the time zone into PRAM's machine location (XPRAM `0xE4`-`0xEF`:
/// latitude, longitude, then `gmtDelta`): the low 24 bits are the offset
/// from UTC in seconds, signed; the top byte's high bit says daylight
/// saving time is in effect. Mac OS X subtracts it from the clock chip's
/// local time to get UTC; the Map and Date & Time control panels show it.
/// Latitude and longitude are left as they are.
pub fn set_time_zone(pram: &mut [u8; 256], offset: i32, dst: bool) {
    let delta = (offset as u32 & 0x00FF_FFFF) | if dst { 0x8000_0000 } else { 0 };
    pram[0xEC..0xF0].copy_from_slice(&delta.to_be_bytes());
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The host's local wall-clock time, counted like Unix seconds (seconds
/// since 1970-01-01 00:00 *local*). The Macintosh clock (PRAM chip, Egret,
/// Cuda) holds local time and the Mac OS shows it as it is, so this is what
/// the guest's clock is seeded with; `set_clock_unix` adds the 1904 offset.
pub(crate) fn local_unix_now() -> u64 {
    local_from_utc(unix_now(), chrono::Local::now().offset().local_minus_utc())
}

/// `utc` shifted by the time-zone offset in seconds (east of UTC positive).
pub(crate) fn local_from_utc(utc: u64, offset: i32) -> u64 {
    utc.saturating_add_signed(i64::from(offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_zone_goes_in_the_machine_location() {
        let mut pram = [0xAA; 256];
        set_time_zone(&mut pram, -6 * 3600, false);
        assert_eq!(pram[0xEC..0xF0], [0x00, 0xFF, 0xAB, 0xA0]);
        assert_eq!(pram[0xE4..0xEC], [0xAA; 8], "latitude, longitude kept");
        set_time_zone(&mut pram, 5 * 3600 + 1800, true);
        assert_eq!(pram[0xEC..0xF0], [0x80, 0x00, 0x4D, 0x58]);
        let (offset, _) = host_zone();
        assert!(offset.abs() <= 14 * 3600);
    }
}
