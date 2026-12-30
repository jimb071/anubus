use crate::*;
use winit::keyboard::KeyCode;

/// F5 and F9 are the application's own keys like F6 to F8, F11 and
/// F12; letters and the other function keys are the Mac's.
#[test]
fn the_function_keys_the_application_keeps() {
    assert_eq!(host_key(KeyCode::F5), Some(HostKey::QuickSave));
    assert_eq!(host_key(KeyCode::F9), Some(HostKey::QuickLoad));
    assert_eq!(host_key(KeyCode::F12), Some(HostKey::Panel));
    assert_eq!(host_key(KeyCode::F8), Some(HostKey::Debug));
    assert_eq!(host_key(KeyCode::F6), Some(HostKey::CopyFromMac));
    assert_eq!(host_key(KeyCode::F7), Some(HostKey::PasteToMac));
    assert_eq!(host_key(KeyCode::F11), Some(HostKey::Fullscreen));
    for mac_key in [KeyCode::F1, KeyCode::F4, KeyCode::F10, KeyCode::KeyA] {
        assert_eq!(host_key(mac_key), None);
    }
}

/// F5 writes the quick state and F9 brings it back, whether or not the
/// Mac has the mouse and keyboard (it had to be free before, so the
/// keys did nothing in a game); a load leaves the capture as it was.
#[test]
fn f5_and_f9_save_and_load_the_quick_state_captured_or_not() {
    for captured in [false, true] {
        let mac = mac_classic::Mac68k::new_se(vec![0; 0x4_0000], 0x10_0000);
        let mut profile = config::model_profile(config::model_info("se").unwrap());
        profile.name = format!("test-host-keys-{}-{captured}", std::process::id());
        let mut a = App::new(
            Mac::Compact(Box::new(mac)),
            Media::default(),
            profile,
            None,
            false,
            "software".into(),
            None,
        );
        a.captured = captured;
        let path = a.quick_path();
        let _ = std::fs::remove_file(&path);
        fn byte(a: &mut App) -> &mut u8 {
            match &mut a.mac {
                Mac::Compact(m) => &mut m.bus.ram[0x1234],
                _ => unreachable!(),
            }
        }
        *byte(&mut a) = 0x11;
        a.host_key_pressed(HostKey::QuickSave);
        assert!(path.exists(), "F5 writes {}", path.display());
        *byte(&mut a) = 0x22;
        a.host_key_pressed(HostKey::QuickLoad);
        let _ = std::fs::remove_file(&path);
        assert_eq!(*byte(&mut a), 0x11, "F9 brings the state back");
        assert_eq!(a.captured, captured);
    }
}

/// The numeric keypad's keys have their own ADB codes, which the SE's and
/// Classic's keyboard reports as they are (`mac_devices::adb`) and the
/// Plus's M0110A sends behind its keypad prefix (`direct_input`): none is
/// dropped, and none is the top row's digit.
#[test]
fn the_numeric_keypad_has_its_own_codes() {
    use KeyCode::*;
    let keypad = [
        (Numpad0, 0x52),
        (Numpad1, 0x53),
        (Numpad2, 0x54),
        (Numpad3, 0x55),
        (Numpad4, 0x56),
        (Numpad5, 0x57),
        (Numpad6, 0x58),
        (Numpad7, 0x59),
        (Numpad8, 0x5B),
        (Numpad9, 0x5C),
        (NumpadDecimal, 0x41),
        (NumpadMultiply, 0x43),
        (NumpadAdd, 0x45),
        (NumLock, 0x47),
        (NumpadClear, 0x47),
        (NumpadDivide, 0x4B),
        (NumpadEnter, 0x4C),
        (NumpadSubtract, 0x4E),
        (NumpadEqual, 0x51),
    ];
    for (key, adb) in keypad {
        assert_eq!(adb_code(key, false), Some(adb), "{key:?}");
        assert_eq!(
            adb_code(key, true),
            Some(adb),
            "{key:?} with Alt as Command"
        );
    }
    let top_row = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    for (digit, (pad, pad_code)) in top_row.into_iter().zip(keypad) {
        assert_ne!(
            adb_code(digit, false),
            Some(pad_code),
            "{digit:?} and {pad:?}"
        );
    }
    assert_eq!(adb_code(Enter, false), Some(0x24), "Return is not Enter");
}
