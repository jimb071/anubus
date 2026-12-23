use crate::click_may_capture;

#[test]
fn clicks_on_a_popup_or_with_the_f12_window_open_do_not_capture_the_mouse() {
    // (There is no menu bar: the whole window is the Mac's picture.)
    assert!(click_may_capture(false, false));
    // A popup (the pointer is over egui), or the open F12 window.
    assert!(!click_may_capture(false, true));
    assert!(!click_may_capture(true, false));
}
