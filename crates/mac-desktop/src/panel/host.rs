//! The Sound, Network & Input, Capture & States and Advanced pages.

use super::{cmd, note_rect};
use crate::config::{self, Profile};
use crate::ui::MenuModel;

/// The Capture & States page: screenshots, video, and the whole machine
/// saved to a file and brought back.
pub(super) fn capture_page(ui: &mut egui::Ui, m: &MenuModel, out: &mut Vec<String>) {
    ui.heading("Capture & States");
    ui.label(egui::RichText::new("Screenshot").strong());
    cmd(ui, out, "capture.screenshot", "Save Screenshot to File...");
    ui.label("The Mac's picture at its own size, as a PNG, without this window.");
    ui.separator();
    ui.label(egui::RichText::new("Video").strong());
    match &m.recording {
        Some(status) => {
            ui.horizontal(|ui| {
                cmd(ui, out, "capture.record", "Stop Recording");
                ui.colored_label(egui::Color32::from_rgb(230, 90, 80), status);
            });
        }
        None => {
            cmd(ui, out, "capture.record", "Record Video to File...");
        }
    }
    ui.label(m.record_note);
    ui.label(
        "An MP4 at 30 frames a second, timed by the Mac's own clock. Close this window \
         (F12) while recording; open it again to stop.",
    );
    cmd(ui, out, "capture.folder", "Open Captures Folder");
    ui.separator();
    ui.label(egui::RichText::new("Clipboard (text)").strong());
    ui.horizontal(|ui| {
        cmd(ui, out, "clip.copy", "Copy from the Mac (F6)");
        cmd(ui, out, "clip.paste", "Paste into the Mac (F7)");
    });
    ui.label(
        "F6 puts the text the Mac last copied on this computer's clipboard. F7 types this computer's clipboard text on the Mac's keyboard, where its insertion point is; F7 again stops it. Both keys work while the mouse is captured.",
    );
    ui.separator();
    ui.label(egui::RichText::new("Save states").strong());
    ui.horizontal(|ui| {
        cmd(ui, out, "file.savestate", "Save State...");
        cmd(ui, out, "file.loadstate", "Load State...");
    });
    ui.horizontal(|ui| {
        cmd(ui, out, "file.quicksave", "Quick Save (F5)");
        cmd(ui, out, "file.quickload", "Quick Load (F9)");
    });
    ui.label("The whole machine, with its memory and disks. F5 and F9 work in the Mac's window, also while it has the mouse.");
}

/// The Advanced page: the timing log (the instruction cache is on the CPU,
/// ROM & RAM page).
pub(super) fn advanced_page(ui: &mut egui::Ui, d: &mut Profile, out: &mut Vec<String>) {
    let note = egui::Color32::from_rgb(230, 190, 60);
    ui.heading("Advanced");
    let a = &mut d.advanced;
    ui.label(egui::RichText::new("Timing telemetry log").strong());
    if ui
        .checkbox(
            &mut a.timing_log,
            "Write the per-second timing log (MAC_TIMING) to a file",
        )
        .changed()
        && a.timing_log
        && a.timing_log_path.trim().is_empty()
    {
        a.timing_log_path = config::DEFAULT_TIMING_LOG.into();
    }
    ui.horizontal(|ui| {
        ui.label("File:");
        ui.add_enabled(
            a.timing_log,
            egui::TextEdit::singleline(&mut a.timing_log_path)
                .hint_text(config::DEFAULT_TIMING_LOG)
                .desired_width(260.0),
        );
        if ui
            .add_enabled(a.timing_log, egui::Button::new("Browse..."))
            .clicked()
        {
            out.push("panel.timing_log".into());
        }
    });
    ui.label(
        "A relative name is inside Anubus's folder, as the profile's other paths. The file is appended to; each run starts with a \"run started\" line. Applied at once, without restarting the Mac.",
    );
    match config::timing_target_env(a) {
        config::TimingTarget::Stderr => {
            ui.colored_label(
                note,
                "MAC_TIMING is set in the environment: the log goes to standard error and this setting is not used.",
            );
        }
        config::TimingTarget::File(p, true) => {
            ui.colored_label(
                note,
                format!(
                    "MAC_TIMING_LOG={} is set in the environment: the log goes there and this setting is not used.",
                    p.display()
                ),
            );
        }
        _ => {}
    }
}

/// The Sound, Network & Input page.
pub(super) fn sound_net_input_page(ui: &mut egui::Ui, d: &mut Profile, out: &mut Vec<String>) {
    ui.heading("Sound, Network & Input");
    ui.checkbox(&mut d.audio.enabled, "Sound output")
        .on_hover_text("Play the Mac's sound on this computer. Off: you hear nothing, though the Mac goes on playing (a video recording still has its sound). Taken at once.");
    ui.checkbox(&mut d.printer, "Virtual ImageWriter (printer capture)");
    ui.checkbox(&mut d.laserwriter, "Virtual LaserWriter");
    ui.horizontal(|ui| {
        cmd(ui, out, "machine.flushprint", "Finish Print Job Now");
        cmd(ui, out, "machine.prints", "Open Prints Folder");
    });
    ui.checkbox(&mut d.localtalk, "LocalTalk over UDP (127.0.0.1)");
    const LINK_HELP: &str = "Carry the port to the host: listen:PORT waits for a \
        TCP connection (on 127.0.0.1, or listen:ADDRESS:PORT), tcp:HOST:PORT \
        connects to one, file:PATH opens a serial device (COM3, /dev/ttyUSB0), a \
        named pipe another program serves (\\\\.\\pipe\\NAME) or a pseudo-terminal. \
        Empty: not connected. DCD and CTS are on while the other end is there.";
    for (label, link) in [
        ("Modem port link", &mut d.network.modem_link),
        ("Printer port link", &mut d.network.printer_link),
    ] {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.add(
                egui::TextEdit::singleline(link)
                    .hint_text("listen:5555, tcp:host:23, file:COM3")
                    .desired_width(260.0),
            )
            .on_hover_text(LINK_HELP);
        });
    }
    ui.checkbox(
        &mut d.network.ethernet,
        "Ethernet (Centris 610/650, Quadra 610/650/800, Power Mac G3/G4: built-in, NAT to the host's network)",
    )
    .on_hover_text(
        "The built-in Ethernet of the Wombat board's Macs (Centris 610 and 650, Quadra 610, \
         650 and 800: Sonic) and of the Power Macintosh G3 (BMAC) and G4 (GMAC), joined to \
         the host's network through a built-in NAT. Other models have none emulated.",
    );
    ui.separator();
    egui::ComboBox::from_label("Mouse sensitivity")
        .selected_text(format!("{}x", d.mouse_sensitivity))
        .show_ui(ui, |ui| {
            for f in config::SENSITIVITIES {
                ui.selectable_value(&mut d.mouse_sensitivity, f, format!("{f}x"));
            }
        });
    ui.checkbox(
        &mut d.pointer_follows_scale,
        "Pointer speed follows the picture's scale",
    )
    .on_hover_text(
        "The captured mouse's movement is divided by the picture's scale, so the \
         Mac's pointer keeps pace with your hand whether its screen is shown at 1x \
         or stretched over a wide monitor. Off: one count of the mouse is one Mac \
         pixel times the sensitivity, whatever the picture's size.",
    );
    ui.checkbox(
        &mut d.alt_command,
        "Alt = Command (Left Alt / Super = \u{2318}, Right Alt = Option)",
    );
    if d.has_fast_boot() {
        let r = ui.checkbox(&mut d.fast_boot, "Fast boot").on_hover_text(
            "Run the start-up flat out until the Mac first reads its start-up disk.",
        );
        note_rect(ui, "input.fast_boot", r.rect);
        ui.add_enabled(
            d.fast_boot,
            egui::Checkbox::new(&mut d.skip_chime, "Skip chime"),
        )
        .on_hover_text("Start the fast boot at once, without waiting for the start-up chime.")
        .on_disabled_hover_text("Only with Fast boot.");
    }
    if d.has_fast_floppy() {
        let r = ui
            .checkbox(&mut d.fast_floppy, "Fast floppies")
            .on_hover_text(
                "This Mac's drives read at their real speed, about a minute and a half for a \
                 whole 1.44 MB disk. On: the Mac runs flat out, silent, while a floppy is \
                 read or written. Off: the real drive's pace.",
            );
        note_rect(ui, "input.fast_floppy", r.rect);
    }
}
