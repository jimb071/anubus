//! The host's keyboard and mouse: which events the app's own windows
//! take, the keys the app keeps, and the ADB key codes of the others.

use super::*;

/// LLAP node probes and their answers (ENQ and ACK).
/// Whether a left click at height `y` (physical pixels) may capture the
/// mouse: not while the panel is open
/// and not when egui says the pointer is over one of its areas.
pub(crate) fn click_may_capture(panel_open: bool, pointer_over_ui: bool) -> bool {
    !panel_open && !pointer_over_ui
}

/// Events the UI takes over from the Mac while it wants them.
pub(crate) fn ui_owns(e: &WindowEvent) -> bool {
    matches!(
        e,
        WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
    )
}

/// Keys that belong to a focused egui text box rather than the Mac: every
/// key press and IME event except F8, which still closes the debug drawer.
/// Releases go on to the Mac, so a key held down when the box took the
/// focus is not left stuck down there.
pub(crate) fn typed_into_ui(e: &WindowEvent) -> bool {
    match e {
        WindowEvent::KeyboardInput { event, .. } => {
            event.state.is_pressed() && event.physical_key != PhysicalKey::Code(KeyCode::F8)
        }
        WindowEvent::Ime(_) => true,
        _ => false,
    }
}

/// A key the application keeps for itself in the Mac's window, whether or
/// not the Mac has the mouse and keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostKey {
    /// F12: the settings window.
    Panel,
    /// F8: the debug drawer.
    Debug,
    /// F6: the Mac's clipboard text to the host's.
    CopyFromMac,
    /// F7: the host's clipboard text typed into the Mac.
    PasteToMac,
    /// F11: between the window and fullscreen.
    Fullscreen,
    /// F5: save the quick state.
    QuickSave,
    /// F9: load the quick state.
    QuickLoad,
}

/// The application's own key on `code`, if it is one.
pub(crate) fn host_key(code: KeyCode) -> Option<HostKey> {
    Some(match code {
        KeyCode::F12 => HostKey::Panel,
        KeyCode::F8 => HostKey::Debug,
        KeyCode::F6 => HostKey::CopyFromMac,
        KeyCode::F7 => HostKey::PasteToMac,
        KeyCode::F11 => HostKey::Fullscreen,
        KeyCode::F5 => HostKey::QuickSave,
        KeyCode::F9 => HostKey::QuickLoad,
        _ => return None,
    })
}

/// Host physical key -> ADB raw key code (US ANSI layout).
pub(crate) fn adb_code(key: KeyCode, alt_command: bool) -> Option<u8> {
    use KeyCode::*;
    Some(match key {
        KeyA => 0x00,
        KeyS => 0x01,
        KeyD => 0x02,
        KeyF => 0x03,
        KeyH => 0x04,
        KeyG => 0x05,
        KeyZ => 0x06,
        KeyX => 0x07,
        KeyC => 0x08,
        KeyV => 0x09,
        KeyB => 0x0B,
        KeyQ => 0x0C,
        KeyW => 0x0D,
        KeyE => 0x0E,
        KeyR => 0x0F,
        KeyY => 0x10,
        KeyT => 0x11,
        Digit1 => 0x12,
        Digit2 => 0x13,
        Digit3 => 0x14,
        Digit4 => 0x15,
        Digit6 => 0x16,
        Digit5 => 0x17,
        Equal => 0x18,
        Digit9 => 0x19,
        Digit7 => 0x1A,
        Minus => 0x1B,
        Digit8 => 0x1C,
        Digit0 => 0x1D,
        BracketRight => 0x1E,
        KeyO => 0x1F,
        KeyU => 0x20,
        BracketLeft => 0x21,
        KeyI => 0x22,
        KeyP => 0x23,
        Enter => 0x24,
        KeyL => 0x25,
        KeyJ => 0x26,
        Quote => 0x27,
        KeyK => 0x28,
        Semicolon => 0x29,
        Backslash => 0x2A,
        Comma => 0x2B,
        Slash => 0x2C,
        KeyN => 0x2D,
        KeyM => 0x2E,
        Period => 0x2F,
        Tab => 0x30,
        Space => 0x31,
        Backquote => 0x32,
        Backspace => 0x33,
        Escape => 0x35,
        SuperLeft | SuperRight => 0x37, // Command
        ShiftLeft | ShiftRight => 0x38,
        CapsLock => 0x39,
        AltLeft if alt_command => 0x37, // Command
        AltLeft | AltRight => 0x3A,     // Option
        ControlLeft | ControlRight => 0x36,
        ArrowLeft => 0x3B,
        ArrowRight => 0x3C,
        ArrowDown => 0x3D,
        ArrowUp => 0x3E,
        // The numeric keypad: its own codes, not the top row's digits.
        NumpadDecimal | NumpadComma => 0x41,
        NumpadMultiply => 0x43,
        NumpadAdd => 0x45,
        NumLock | NumpadClear => 0x47, // Clear
        NumpadDivide => 0x4B,
        NumpadEnter => 0x4C,
        NumpadSubtract => 0x4E,
        NumpadEqual => 0x51,
        Numpad0 => 0x52,
        Numpad1 => 0x53,
        Numpad2 => 0x54,
        Numpad3 => 0x55,
        Numpad4 => 0x56,
        Numpad5 => 0x57,
        Numpad6 => 0x58,
        Numpad7 => 0x59,
        Numpad8 => 0x5B,
        Numpad9 => 0x5C,
        _ => return None,
    })
}
