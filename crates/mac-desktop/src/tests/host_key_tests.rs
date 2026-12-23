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
