//! The F12 window as a window of its own, as WinUAE's Properties: the
//! hardware panel (`panel.rs`) in a [`mac_ui::EguiWindow`], drawn with the
//! same software rasteriser as the main window. Its size has nothing to do
//! with the emulated Mac's screen: it opens at a comfortable size, can be
//! moved and sized, and the Mac's window shows the Mac alone. Closing it is
//! Cancel (the draft is dropped).

use std::time::Duration;

use winit::event_loop::ActiveEventLoop;

/// The window's first size (logical pixels).
pub const SIZE: (f64, f64) = (860.0, 720.0);

pub type PropsWindow = mac_ui::EguiWindow;

pub fn open(event_loop: &ActiveEventLoop, title: &str) -> Result<PropsWindow, String> {
    mac_ui::EguiWindow::open(
        event_loop,
        mac_ui::Options {
            icon: crate::ICON,
            title,
            size: SIZE,
            min_size: (560.0, 360.0),
            // egui's dark panel colour.
            background: 0x001B_1B1B,
            // Drawn again for what changes under it (the recording time, a
            // Voodoo2's rasteriser, the ROM scan).
            refresh: Duration::from_millis(250),
        },
    )
}
