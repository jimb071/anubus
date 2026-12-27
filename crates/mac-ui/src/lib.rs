//! The user-interface layer the emulator (`mac-desktop`) and the disk
//! manager (`mac-disk-manager`) share, so both look and behave alike on
//! Windows, macOS and Linux (X11 and Wayland):
//!
//! - [`soft`]: egui painted by a software rasteriser into softbuffer pixels;
//! - [`window`]: a desktop window showing egui that way;
//! - [`dialog_gate`]: when a system dialog may open.

pub mod dialog_gate;
pub mod soft;
pub mod window;

pub use dialog_gate::DialogGate;
pub use window::{EguiWindow, Options};
