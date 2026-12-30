//! Windows: keep the host from reacting to Alt while the Mac has the keyboard.
//!
//! Tapping Alt (our Command key) makes Windows enter its menu-bar loop
//! (`WM_SYSCOMMAND` / `SC_KEYMENU`; the Windows key likewise opens the Start
//! menu via `SC_TASKLIST`), which freezes the emulator, steals the
//! focus from the guest and can drop the mouse capture; Alt+letter also
//! beeps or opens a menu through `WM_SYSCHAR`. winit forwards `WM_SYSKEYUP` to
//! `DefWindowProc` when a window has a menu bar, so the messages are
//! swallowed one step later with a window subclass, only while captured.
//! The keys themselves still reach winit, and so the Mac.
//!
//! The Windows keys are taken earlier, by a low-level keyboard hook on a
//! thread of its own (`install_hook`), and handed to the app as Command.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static CAPTURED: AtomicBool = AtomicBool::new(false);

/// Tell the subclass whether the Mac currently owns the keyboard.
pub fn set_captured(on: bool) {
    CAPTURED.store(on, Ordering::Relaxed);
}

/// Windows key events the hook has taken from the system: (right key, down).
static WIN_EVENTS: Mutex<VecDeque<(bool, bool)>> = Mutex::new(VecDeque::new());

const LLKHF_INJECTED: u32 = 0x10;
const LLKHF_UP: u32 = 0x80;

/// Is a low-level key event one of the Windows keys? Returns (right, down).
/// Events synthesised by other programs are left alone.
fn classify(vk: u32, flags: u32) -> Option<(bool, bool)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_RWIN};
    if flags & LLKHF_INJECTED != 0 {
        return None;
    }
    let right = match vk {
        v if v == u32::from(VK_LWIN) => false,
        v if v == u32::from(VK_RWIN) => true,
        _ => return None,
    };
    Some((right, flags & LLKHF_UP == 0))
}

/// The Windows key presses and releases swallowed since the last call.
pub fn take_win_events() -> Vec<(bool, bool)> {
    WIN_EVENTS
        .lock()
        .map_or_else(|_| Vec::new(), |mut q| q.drain(..).collect())
}

#[allow(unsafe_code)] // Win32 hook callback: required `extern "system"` signature
unsafe extern "system" fn hook_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, KBDLLHOOKSTRUCT};
    if code == 0 && CAPTURED.load(Ordering::Relaxed) && lparam != 0 {
        // SAFETY: for WH_KEYBOARD_LL with code HC_ACTION (0), `lparam` points
        // to a KBDLLHOOKSTRUCT that is valid for the duration of the call.
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if let Some(ev) = classify(k.vkCode, k.flags) {
            if let Ok(mut q) = WIN_EVENTS.lock() {
                if q.len() < 64 {
                    q.push_back(ev);
                }
            }
            return 1; // the system never sees it: no Start menu
        }
    }
    // SAFETY: forwards the unchanged arguments of this callback.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Start swallowing the Windows keys (the app turns them into Command).
/// Call while the window is focused and the mouse is captured.
///
/// The hook lives on a thread of its own, started at the first call and
/// kept for the life of the program; it takes the keys only while
/// `set_captured(true)` holds. A low-level hook is called on the thread
/// that installed it, through that thread's message loop, and Windows
/// passes a key on (and in time drops the hook, telling nobody) when the
/// answer takes longer than its timeout. On the window's thread, which
/// also runs the emulator, a slow frame was enough to open the Start menu.
pub fn install_hook() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        // Without the thread the keys simply stay Windows's.
        let _ = std::thread::Builder::new()
            .name("windows-keys".into())
            .spawn(hook_thread);
    });
}

/// The hook's thread: install it, then do nothing but answer.
#[allow(unsafe_code)] // SetWindowsHookExW and the message loop it needs
fn hook_thread() {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, SetWindowsHookExW, MSG, WH_KEYBOARD_LL,
    };
    // SAFETY: a null module name asks for this executable's handle; the hook
    // procedure is a plain function that lives as long as the process, and
    // is called on this thread, inside `GetMessageW` below.
    let hook = unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(hook_proc),
            GetModuleHandleW(std::ptr::null()),
            0,
        )
    };
    if hook.is_null() {
        return;
    }
    let mut msg = MSG {
        hwnd: std::ptr::null_mut(),
        message: 0,
        wParam: 0,
        lParam: 0,
        time: 0,
        pt: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
    };
    // SAFETY: `msg` is a valid MSG for the call to fill. The thread has no
    // window and is posted nothing, so this waits, running the hook for each
    // key, until the process ends.
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {}
}

/// Stop swallowing the Windows keys (on release or focus loss; the caller
/// has cleared `set_captured`): forget the ones not yet handed over.
pub fn remove_hook() {
    if let Ok(mut q) = WIN_EVENTS.lock() {
        q.clear();
    }
}

/// Should the window message `(msg, wparam)` be swallowed?
fn swallow(msg: u32, wparam: usize, captured: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SC_KEYMENU, SC_TASKLIST, WM_SYSCHAR, WM_SYSCOMMAND,
    };
    captured
        && match msg {
            // Alt+key mnemonics and the Alt-tap menu activation.
            WM_SYSCHAR => true,
            // The low four bits of a system command's wparam are flags.
            // SC_TASKLIST is what a tap of the Windows key sends to open the
            // Start menu.
            WM_SYSCOMMAND => matches!((wparam & 0xFFF0) as u32, SC_KEYMENU | SC_TASKLIST),
            _ => false,
        }
}

#[allow(unsafe_code)] // Win32 subclass callback: required `extern "system"` signature
unsafe extern "system" fn subclass_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _id: usize,
    _data: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    if swallow(msg, wparam, CAPTURED.load(Ordering::Relaxed)) {
        return 0;
    }
    // SAFETY: forwards the unchanged arguments of this very callback.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Install the subclass on the window (once).
#[allow(unsafe_code)] // SetWindowSubclass takes a raw HWND
pub fn install(window: &winit::window::Window) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = window.window_handle() {
        if let RawWindowHandle::Win32(h) = handle.as_raw() {
            // SAFETY: `h.hwnd` is the live window's handle and the callback
            // is a plain function that outlives it. The call must happen on
            // the window's own thread, which is where `resumed` runs.
            unsafe {
                SetWindowSubclass(h.hwnd.get() as _, Some(subclass_proc), 0x6D61_6331, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SC_KEYMENU, SC_MAXIMIZE, SC_TASKLIST, WM_KEYDOWN, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYUP,
    };

    #[test]
    fn alt_menu_activation_is_swallowed_only_while_captured() {
        let keymenu = SC_KEYMENU as usize | 0x3; // flag bits are ignored
        assert!(swallow(WM_SYSCOMMAND, keymenu, true));
        assert!(swallow(WM_SYSCHAR, usize::from(b'f'), true));
        assert!(swallow(WM_SYSCOMMAND, SC_TASKLIST as usize, true));
        assert!(!swallow(WM_SYSCOMMAND, keymenu, false));
        assert!(!swallow(WM_SYSCHAR, usize::from(b'f'), false));
    }

    #[test]
    fn only_real_windows_key_events_are_taken() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_RWIN};
        assert_eq!(classify(u32::from(VK_LWIN), 0), Some((false, true)));
        assert_eq!(classify(u32::from(VK_LWIN), LLKHF_UP), Some((false, false)));
        assert_eq!(classify(u32::from(VK_RWIN), 0), Some((true, true)));
        assert_eq!(classify(u32::from(VK_RWIN), LLKHF_UP), Some((true, false)));
        assert_eq!(classify(0x41, 0), None, "A passes through");
        assert_eq!(
            classify(u32::from(VK_LWIN), LLKHF_INJECTED),
            None,
            "synthetic"
        );
    }

    #[test]
    fn other_system_messages_pass_through() {
        assert!(!swallow(WM_SYSCOMMAND, SC_MAXIMIZE as usize, true));
        assert!(!swallow(WM_SYSKEYUP, 0x12, true), "winit must see Alt up");
        assert!(!swallow(WM_KEYDOWN, 0x41, true));
    }
}
