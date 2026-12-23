use crate::clock::local_from_utc;
use crate::*;

#[test]
fn the_guest_clock_starts_at_the_hosts_local_time() {
    // Six hours west of UTC: 12:00 UTC is 06:00 local.
    assert_eq!(local_from_utc(43_200, -6 * 3600), 21_600);
    assert_eq!(local_from_utc(0, 2 * 3600), 7_200);
    assert_eq!(local_from_utc(100, -3600), 0, "never below the epoch");
    // The host's own offset is a whole number of minutes within a day.
    let now = local_unix_now() as i64 - unix_now() as i64;
    assert!(now.abs() <= 14 * 3600 + 60, "{now}");
}
