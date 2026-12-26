//! The Anubus Disk Manager: a two-pane file manager for Mac disk images
//! (floppies, hard disks with any of their partitions, CDs) and host
//! folders, built on `mac-files` (volumes, saving, transfers) and `mac-ui`
//! (the software-drawn egui window the emulator uses too).
//!
//! - [`browser`]: the file list (also the emulator's Disk Explorer);
//! - [`pane`]: one side, with its undo history;
//! - [`manager`]: both sides, dialogs and commands, without a window;
//! - [`view`]: drawing it;
//! - [`romtool`]: `extract-rom`, the boot ROM in an Open Firmware updater.
//!
//! The binary (`main.rs`) is the window, drag and drop, and file dialogs.

pub mod browser;
pub mod inspect;
pub mod manager;
pub mod marktool;
pub mod pane;
pub mod romtool;
pub mod view;

pub use manager::{Cmd, Host, Manager};

#[cfg(test)]
mod tests;

/// A name safe for a host file.
pub(crate) fn browser_safe(s: &str) -> String {
    mac_files::transfer::host_name(s)
}

/// A button whose place tests can find; whether it was clicked.
pub(crate) fn view_button(ui: &mut egui::Ui, label: &str, key: &str) -> bool {
    let b = ui.button(label);
    note(ui, key, b.rect);
    b.clicked()
}

/// Does a file look like an archive `mac_core::archive` can expand (by its
/// name or type; whether it is one is found out then)?
pub fn looks_like_archive(name: &str, file_type: &[u8; 4], data_len: u64) -> bool {
    let n = name.to_ascii_lowercase();
    data_len > 0
        && ([".sit", ".hqx", ".sea", ".bin"]
            .iter()
            .any(|e| n.ends_with(e))
            || matches!(file_type, b"SIT!" | b"SITD" | b"SIT5"))
}

#[cfg(test)]
thread_local! {
    static RECTS: std::cell::RefCell<std::collections::HashMap<String, egui::Rect>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Remember where widget `key` was drawn (tests click there).
#[cfg(test)]
pub fn note(ui: &egui::Ui, key: &str, rect: egui::Rect) {
    let visible = ui.clip_rect().intersect(rect);
    if visible.is_positive() {
        RECTS.with(|r| r.borrow_mut().insert(key.to_string(), visible));
    }
}

#[cfg(not(test))]
#[inline]
pub fn note(_ui: &egui::Ui, _key: &str, _rect: egui::Rect) {}

/// Where widget `key` was last drawn, and forget all of them.
#[cfg(test)]
pub fn widget_at(key: &str) -> Option<egui::Rect> {
    RECTS.with(|r| r.borrow().get(key).copied())
}

#[cfg(test)]
pub fn clear_rects() {
    RECTS.with(|r| r.borrow_mut().clear());
}
