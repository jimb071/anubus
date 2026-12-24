//! The Display page: each model's video and monitors, the window, the scale
//! and the filters.

use super::{note_rect, PanelCtx};
use crate::config::Profile;

/// The monitors the LC II's video senses (`mac_classic::mac2::v8_monitor`).
const LC_II_MONITORS: [((u32, u32), u8, &str); 2] = [
    ((512, 384), 8, "12-inch RGB, 512x384"),
    ((640, 480), 8, "13-inch RGB, 640x480"),
];

/// The monitors the LC III's video senses: size, depth to start the
/// profile at, name.
const LC_III_MONITORS: [((u32, u32), u8, &str); 4] = [
    ((512, 384), 8, "12-inch RGB, 512x384"),
    ((640, 480), 8, "13-inch RGB, 640x480"),
    ((640, 870), 1, "15-inch Portrait, 640x870 (black and white)"),
    ((832, 624), 8, "16-inch RGB, 832x624"),
];

/// The Power Macintosh 8500's monitors (`pm8500::monitor_for`): the sizes
/// the Mac OS picks for each, in millions of colours.
const PM8500_MONITORS: [((u32, u32), &str); 3] = [
    ((512, 384), "12-inch RGB, 512x384"),
    ((640, 480), "13-inch RGB, 640x480"),
    ((832, 624), "17-inch multiple-scan, 832x624"),
];

/// The Monitor list of a built-in video that knows its monitor by the
/// sense lines: choosing one sets the profile's size and the depth to
/// start at.
fn sensed_monitor(ui: &mut egui::Ui, d: &mut Profile, monitors: &[((u32, u32), u8, &str)]) {
    let size = (d.video.width, d.video.height);
    let current = monitors
        .iter()
        .find(|m| m.0 == size)
        .map_or_else(|| format!("{}x{}", size.0, size.1), |m| m.2.to_string());
    egui::ComboBox::from_label("Monitor")
        .selected_text(current)
        .show_ui(ui, |ui| {
            for &((w, h), depth, name) in monitors {
                if ui.selectable_label(size == (w, h), name).clicked() {
                    d.video.width = w;
                    d.video.height = h;
                    d.video.depth = depth;
                }
            }
        });
}

/// The Display page of the Power Macintosh 8500: Control video, the
/// monitor on its sense lines and the video RAM. The Mac OS picks the
/// monitor's mode (in millions of colours) at the next start.
fn pm8500_display(ui: &mut egui::Ui, d: &mut Profile) {
    ui.label("The 8500's Control video drives the monitor chosen here, which it recognises by its sense lines at the next start: the 12-inch RGB (512x384), the 13-inch RGB (640x480) or a 17-inch multiple-scan display, which the Mac OS starts at 832x624. It starts in millions of colours; the depth is chosen in the Monitors control panel.");
    let size = (d.video.width, d.video.height);
    let current = PM8500_MONITORS
        .iter()
        .find(|m| m.0 == size)
        .map_or_else(|| format!("{}x{}", size.0, size.1), |m| m.1.to_string());
    egui::ComboBox::from_label("Monitor")
        .selected_text(current)
        .show_ui(ui, |ui| {
            for ((w, h), name) in PM8500_MONITORS {
                if ui.selectable_label(size == (w, h), name).clicked() {
                    d.video.width = w;
                    d.video.height = h;
                }
            }
        });
    let vram = crate::builder::pm8500_vram_mb(d).unwrap_or(2);
    egui::ComboBox::from_label("Video RAM")
        .selected_text(format!("{vram} MB"))
        .show_ui(ui, |ui| {
            for mb in [2usize, 4] {
                if ui
                    .selectable_label(vram == mb, format!("{mb} MB"))
                    .clicked()
                {
                    d.video.vram_kb = if mb == 2 { 0 } else { 4096 };
                }
            }
        });
}

/// The Display page of the Beige G3: the ATI Rage II+ on the board, whose
/// modes come from the monitor (DDC/EDID or the sense lines) and the video
/// RAM. The guest picks the mode; the resolution here is the one expected.
fn g3_display(ui: &mut egui::Ui, d: &mut Profile) {
    ui.label(
        "The G3's on-board ATI Rage II+ shows what the monitor reports. With the DDC monitor (EDID) the Mac OS offers 640x480 to 1600x1200, including 1152x870 and 1280x1024 (Mac OS 9.2.2 switches to 1600x1200 the first time it sees it); without DDC, a multiple-scan display up to 1024x768. The mode and depth are chosen in the guest (Monitors control panel or Control Strip); 1920x1080 is not offered by its driver.",
    );
    let mut ddc = !d.video.no_ddc;
    if ui
        .checkbox(&mut ddc, "DDC monitor (EDID: modes up to 1600x1200)")
        .changed()
    {
        d.video.no_ddc = !ddc;
    }
    let modes = crate::validate::g3_modes(d.video.no_ddc);
    egui::ComboBox::from_label("Resolution")
        .selected_text(format!("{}x{}", d.video.width, d.video.height))
        .show_ui(ui, |ui| {
            for &(w, h) in modes {
                if ui
                    .selectable_label(
                        (d.video.width, d.video.height) == (w, h),
                        format!("{w}x{h}"),
                    )
                    .clicked()
                {
                    d.video.width = w;
                    d.video.height = h;
                }
            }
        });
    egui::ComboBox::from_label("Colour depth")
        .selected_text(format!("{}-bit", d.video.depth))
        .show_ui(ui, |ui| {
            for (b, name) in [(8u8, "256 colours"), (16, "Thousands"), (24, "Millions")] {
                ui.selectable_value(&mut d.video.depth, b, format!("{b}-bit ({name})"));
            }
        });
    let vram = crate::validate::g3_vram_mb(d.video.vram_kb);
    egui::ComboBox::from_label("Video RAM")
        .selected_text(format!("{vram} MB"))
        .show_ui(ui, |ui| {
            for mb in [2u32, 4, 6] {
                if ui
                    .selectable_label(vram == mb, format!("{mb} MB"))
                    .clicked()
                {
                    d.video.vram_kb = if mb == 2 { 0 } else { mb * 1024 };
                }
            }
        });
}

/// The Display page: what the model's video shows, the monitor where it
/// can be chosen, then the window, the scale and the filters.
pub(super) fn display_page(
    ui: &mut egui::Ui,
    d: &mut Profile,
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
) {
    ui.heading("Display");
    if d.model == "quadra700" {
        ui.label("The Quadra 700 on-board DAFB display is 640x480 with 2 MB of video RAM: 1, 2, 4, 8 (palette), 16 and 24-bit (direct) colour. The guest picks the depth in the Monitors control panel; only the 1-bit start-up mode has been seen.");
    } else if matches!(d.model.as_str(), "centris610" | "quadra610") {
        ui.label("The on-board DAFB II display is 640x480 with 1 MB of video RAM: 1, 2, 4, 8 (palette) and 16-bit (direct) colour, set in the Monitors control panel. The one slot takes a NuBus adapter card ($E).");
    } else if d.wombat().is_some() {
        ui.label("The on-board DAFB II display is 640x480 with 1 MB of video RAM: 1, 2, 4, 8 (palette) and 16-bit (direct) colour, set in the Monitors control panel. The three NuBus slots are $C to $E.");
    } else if matches!(d.model.as_str(), "quadra900" | "quadra950") {
        ui.label("The Quadra 900 and 950 on-board DAFB display is 640x480: 1, 2, 4, 8 (palette), 16 and 24-bit (direct) colour, set in the Monitors control panel. The five NuBus slots are $A to $E.");
    } else if d.model == "iici" {
        ui.label("The IIci's on-board display is 640x480; the depth is set by the Monitors control panel in the guest.");
    } else if d.model == "iisi" {
        ui.label("The IIsi's on-board display is 640x480; the depth is set by the Monitors control panel in the guest.");
    } else if d.model == "lciii" {
        ui.label("The LC III's built-in video (1 MB of video RAM) drives the monitor chosen here, which it recognises by its sense lines at the next start: the 12-inch RGB (512x384), the 13-inch RGB (640x480), the 15-inch Portrait (640x870, black and white) or the 16-inch RGB (832x624). The Mac OS picks the depth in the Monitors control panel: up to 256 colours at every size, thousands at 640x480 only. 640x480 and 832x624 have been tried.");
        sensed_monitor(ui, d, &LC_III_MONITORS);
    } else if d.model == "lcii" {
        ui.label("The LC II's built-in video (512 KB of video RAM) drives the monitor chosen here, which it recognises by its sense lines at the next start: the 12-inch RGB (512x384) or the 13-inch RGB (640x480). The Mac OS picks the depth in the Monitors control panel: up to 256 colours at 640x480, thousands at 512x384.");
        sensed_monitor(ui, d, &LC_II_MONITORS);
    } else if d.is_pm8500() {
        pm8500_display(ui, d);
    } else if d.is_pdm() {
        ui.label("The on-board video of the 6100, 7100 and 8100 keeps its frame buffer in main memory and drives the 13-inch RGB display here (640x480); the depth is set in the Monitors control panel (256 colours is what has been seen). The HPV video card and NuBus cards are not emulated.");
    } else if d.model == "lc580" {
        ui.label("The LC 580's built-in 14-inch display is 640x480, driven by the Valkyrie video chip with 1 MB of video RAM: up to thousands of colours, set in the Monitors control panel. It has no slot for a video card here.");
    } else if d.model == "classicii" {
        ui.label(
            "The Classic II's built-in screen is 512x342, 1 bit; it has no slot for a video card.",
        );
    } else if d.model == "se30" {
        ui.label("The SE/30's built-in screen is 512x342, 1 bit (its video is slot $E); a program can show the alternate screen buffer.");
    } else if matches!(d.model.as_str(), "iix" | "iicx") {
        ui.label("The IIx and IIcx have no built-in video: the screen is the Anubus Virtual Display in a NuBus slot (Slots), up to 640x480 at 8 bits.");
    } else if d.model == "g3beige" {
        g3_display(ui, d);
    } else if d.is_g3bw() {
        ui.label("The Blue and White G3 has no video on its board (nor has the Power Mac G4 (PCI Graphics), which is that board): its screen is the display card in a PCI slot (Slots; the machine's own is the Rage 128 in J12). The Mac OS's Monitors control panel offers the modes of the attached monitor.");
    } else if d.model == "g4sawtooth" {
        ui.label("The G4's Rage 128 starts at 800x600; the Mac OS's Monitors control panel offers 640x480 to 1280x1024 in 256, thousands and millions of colours, and games may switch modes as they run. The Desktop (CRT) scale works like a monitor: the window keeps one size (the CRT size, or the desktop's resolution) and every mode the Mac sets fills it. A CRT size is also the monitor plugged into the G3's and G4's video: it reports that resolution as its own (72 dpi), offers nothing larger, and the Mac OS starts at it the first time it sees it (after the next restart).");
    } else {
        ui.label("Compact Macs have a fixed 512x342 1-bit screen.");
    }
    if !matches!(
        d.model.as_str(),
        "g3beige" | "g3bw" | "g4yikes" | "g4sawtooth" | "lcii" | "lciii" | "lc580" | "pm8500"
    ) {
        ui.label("With a colour video card in a NuBus slot, the resolution below is the size of the card's monitor (any size up to 5120x1440; it applies at the next start). The guest picks the depth in the Monitors control panel: millions of colours up to 3440 pixels wide, thousands up to 4096, 256 colours beyond (System 7 does not start in direct colour on wider screens).");
        let modes = mac_core::colorfb::SCREEN_SIZES;
        egui::ComboBox::from_label("Resolution (colour models)")
            .selected_text(format!("{}x{}", d.video.width, d.video.height))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut (d.video.width, d.video.height), (512, 342), "512x342");
                for (w, h) in modes {
                    if ui
                        .selectable_label(
                            (d.video.width, d.video.height) == (w, h),
                            format!("{w}x{h}"),
                        )
                        .clicked()
                    {
                        d.video.width = w;
                        d.video.height = h;
                    }
                }
            });
        egui::ComboBox::from_label("Colour depth")
            .selected_text(format!("{}-bit", d.video.depth))
            .show_ui(ui, |ui| {
                for b in [1u8, 2, 4, 8, 16, 24] {
                    ui.selectable_value(&mut d.video.depth, b, format!("{b}-bit"));
                }
            });
    }
    // The Quadras' board (700, 900, 950, the 610 to 800) is the
    // only one that uses it, with a NuBus video card.
    if d.is_quadra() {
        let mut accel = !d.video.no_accel;
        let r = ui
            .checkbox(&mut accel, "2D acceleration on the video card")
            .on_hover_text("The NuBus video card's blitter draws QuickDraw rectangle fills (PaintRect, EraseRect, FillRect, InvertRect) and copies that go straight to its screen. Off: every call runs in the Mac's own QuickDraw. Only with a video card in a NuBus slot.");
        note_rect(ui, "display.accel", r.rect);
        if r.changed() {
            d.video.no_accel = !accel;
        }
    }
    ui.horizontal(|ui| {
        ui.label("Window");
        for (id, label) in [
            ("window.windowed", "Windowed"),
            ("window.borderless", "Borderless Fullscreen"),
            ("window.fullscreen", "Exclusive Fullscreen"),
        ] {
            if ui.button(label).clicked() {
                out.push(id.into());
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Scale");
        for (name, label, tip) in [
            (
                "fit",
                "Fit (Keep Aspect Ratio)",
                "The window keeps the size you give it; every mode is scaled into it as large as fits, with bars at the sides or above and below.",
            ),
            (
                "integer",
                "Integer Scale",
                "The window keeps its size; the picture is the largest whole multiple of the Mac's mode that fits (1x, 2x, 3x...), centred, every pixel exact.",
            ),
            (
                "stretch",
                "Stretch to Fill",
                "The window keeps its size; the picture fills all of it, whatever that does to its proportions.",
            ),
            (
                "1x",
                "1:1 Native (Resize Window)",
                "The Mac's pixels as they are; the window is sized for each mode the Mac switches to.",
            ),
            (
                "2x",
                "2x (Resize Window)",
                "Doubled when that fits the monitor; the window is sized for each mode the Mac switches to.",
            ),
            (
                "desktop",
                "Desktop (CRT)",
                "Like a monitor: the window takes the Mac OS desktop's resolution, and other modes (a game's) are stretched to fill it.",
            ),
        ] {
            let b = ui
                .selectable_label(d.scale == name, label)
                .on_hover_text(tip);
            note_rect(ui, &format!("scale.{name}"), b.rect);
            if b.clicked() {
                out.push(format!("scale.{name}"));
            }
        }
    });
    if d.scale == "desktop" {
        // The monitor: fixed, or the Mac OS desktop's mode as seen.
        let auto = "The Mac OS desktop (detected)";
        let shown = d
            .crt_size()
            .map_or(auto.to_string(), |(w, h)| format!("{w}x{h}"));
        egui::ComboBox::from_label("CRT size")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui.selectable_label(d.crt_size().is_none(), auto).clicked() {
                    out.push("crt.auto".into());
                }
                for (w, h) in crate::config::CRT_SIZES {
                    let on = d.crt_size() == Some((w, h));
                    if ui.selectable_label(on, format!("{w}x{h}")).clicked() {
                        out.push(format!("crt.{w}x{h}"));
                    }
                }
            })
            .response
            .on_hover_text(
                "The window is sized for this resolution and keeps it; every mode the \
                 Mac uses is stretched to fill it, like a CRT.",
            );
    }
    let sharp = ui
        .checkbox(&mut d.sharp, "Sharp: crisp pixels at any size")
        .on_hover_text(
            "When the picture is enlarged by a fraction (Fit, Desktop), each Mac pixel \
             stays a flat block and only the window pixel on its edge is blended, \
             by the share of it each covers, instead of the whole picture being \
             smoothed. The picture still fills the window. Whole-number sizes are exact either way; a picture \
             shrunk to fit is averaged either way.",
        );
    note_rect(ui, "view.sharp", sharp.rect);
    if sharp.changed() {
        out.push(format!("view.sharp.{}", if d.sharp { "on" } else { "off" }));
    }
    let nearest = ui
        .checkbox(&mut d.nearest, "Nearest: no smoothing at any size")
        .on_hover_text(
            "A picture scaled by a fraction is not filtered: each Mac pixel is a \
             block of window pixels, some a pixel wider than others. Off: bilinear \
             (or Sharp, above). Whole-number sizes are exact either way.",
        );
    note_rect(ui, "view.nearest", nearest.rect);
    if nearest.changed() {
        out.push(format!(
            "view.nearest.{}",
            if d.nearest { "on" } else { "off" }
        ));
    }
    if let Some(v) = &pc.view {
        ui.weak(v.text());
    }
    if ui.checkbox(&mut d.status_bar, "Show status bar").changed() {
        out.push("view.statusbar".into());
    }
}
