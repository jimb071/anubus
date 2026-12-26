//! The Expansion Slots page: NuBus and PCI slots, their cards and each
//! card's settings.

use super::{cmd, group, image_label, issue_style, note_rect, slot_issue, PanelCtx};
use crate::config::{self, Profile};

/// The Expansion Slots page: the slots' cards (NuBus or PCI), each card's
/// settings, and a Status box with what the cards need or cannot do.
pub(super) fn slots_page(
    ui: &mut egui::Ui,
    d: &mut Profile,
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
) {
    ui.heading("Expansion Slots");
    let limits = crate::validate::limits(&d.model);
    if limits.pci_slots.is_empty() {
        nubus_slots(ui, d, limits.nubus);
    } else {
        pci_slots(ui, d, limits.pci_slots, pc, out);
    }
    // Under the slots, as WinUAE's information boxes: what the cards need
    // or cannot do (the footer only points here).
    let notes: Vec<crate::validate::Issue> = crate::validate::check(d)
        .into_iter()
        .filter(slot_issue)
        .collect();
    if !notes.is_empty() {
        ui.add_space(6.0);
        group(ui, "Status", |ui| {
            for i in &notes {
                let (color, mark) = issue_style(i);
                ui.colored_label(color, format!("{mark} {}", i.text));
            }
        });
    }
}

/// The 68k Macs' NuBus slots and their cards.
fn nubus_slots(ui: &mut egui::Ui, d: &mut Profile, slots: &[&str]) {
    group(ui, "NuBus Slots", |ui| {
        if slots.is_empty() {
            ui.label("This model has no NuBus slots.");
            return;
        }
        ui.label(
            egui::RichText::new(format!(
                "Slots {} (the on-board video takes slot $B). anubus-gfx is the Anubus Virtual Display's NuBus card: it becomes the Mac's only screen, in the main window (its size on the Display page; the Mac's Monitors control panel changes colours and size).",
                slots.join(", ")
            ))
            .weak(),
        );
        egui::Grid::new("nubus")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                for slot in slots {
                    let mut name = d.slots.nubus.get(*slot).cloned().unwrap_or_default();
                    let mut changed = false;
                    ui.label(format!("Slot ${slot}:"));
                    egui::ComboBox::from_id_salt(format!("slot{slot}"))
                        .selected_text(if name.is_empty() { "(empty)" } else { &name })
                        .show_ui(ui, |ui| {
                            // A profile made before the card was renamed
                            // keeps its name until another is chosen.
                            let old = (name == "color-video").then_some("color-video");
                            for card in ["", "anubus-gfx", "ethernet"].into_iter().chain(old) {
                                let text = if card.is_empty() { "(empty)" } else { card };
                                if ui.selectable_label(name == card, text).clicked() {
                                    name = card.to_string();
                                    changed = true;
                                }
                            }
                        });
                    ui.end_row();
                    if changed {
                        if name.is_empty() {
                            d.slots.nubus.remove(*slot);
                        } else {
                            d.slots.nubus.insert((*slot).to_string(), name);
                        }
                    }
                }
            });
    });
    if slots.is_empty() {
        return;
    }
    ui.add_space(6.0);
    group(ui, "On-board Graphics", |ui| {
        let has_card = crate::config::nubus_video_card(d);
        let mut on = crate::config::nubus_onboard_video(d);
        let r = ui
            .checkbox(&mut on, "On-board video (the built-in display)")
            .on_hover_text(
                "With a display card in a slot the on-board video's monitor is unplugged, and the card is the Mac's only screen, in the main window. On: both are screens, the on-board one in the main window and the card's in a second window. Taken at the next start.",
            );
        note_rect(ui, "onboard.video", r.rect);
        if r.changed() {
            d.slots.onboard_video = match (has_card, on) {
                (true, true) => Some(true),
                (false, false) => Some(false),
                _ => None,
            };
        }
        let (text, colour) = match (has_card, on) {
            (true, false) => (
                "The display card is the only screen, in the main window.",
                ui.visuals().weak_text_color(),
            ),
            (true, true) => (
                "Two screens: the on-board video in the main window, the card in a second window.",
                ui.visuals().weak_text_color(),
            ),
            (false, false) => (
                "No display card is in a slot: the Mac would have no screen.",
                egui::Color32::from_rgb(0xE0, 0x50, 0x40),
            ),
            (false, true) => return,
        };
        ui.label(egui::RichText::new(text).color(colour));
    });
}

/// The ATI cards' 3D backend on the Expansion Slots page (the Radeon
/// 7500, the Rage 128 on AGP or in a PCI slot): the profile's choice
/// (`[slots] radeon_3d`), what draws the running card's 3D and, when that
/// is not what was asked for, why.
fn radeon_3d(ui: &mut egui::Ui, d: &mut Profile, pc: &PanelCtx<'_>) {
    use mac_devices::radeon_raster::Radeon3dBackend;
    let amber = egui::Color32::from_rgb(0xD0, 0x90, 0x20);
    let cur = config::radeon_3d(d);
    ui.horizontal(|ui| {
        ui.label("3D drawing");
        for b in Radeon3dBackend::ALL {
            let r = ui.radio(cur == b, b.label());
            if r.clicked() {
                d.slots.radeon_3d = config::radeon_3d_setting(b);
            }
            note_rect(ui, &format!("radeon3d.{}", b.name()), r.rect);
        }
    });
    ui.label(
        egui::RichText::new(
            "What draws the ATI card's 3D (a Radeon's Quartz Extreme compositing and OpenGL games, a Rage 128's QuickDraw 3D RAVE). Host GPU: the card's video memory is mirrored on the host's GPU, which draws the triangles; a few pixels a frame differ from the CPU's by a level or two, and the processor is left for the Mac. CPU: the reference rasteriser, exact and slower. Applied while the Mac runs: a Radeon switches at once, a Rage 128 at its next 3D draw (it takes the GPU only once it draws 3D).",
        )
        .weak(),
    );
    if let Some((_, text)) = Radeon3dBackend::from_env() {
        ui.colored_label(
            amber,
            format!(
                "RADEON_3D={text} is set in the environment: it is used and this setting is not."
            ),
        );
    }
    if let Some((now, note)) = &pc.radeon_3d {
        let what = match now {
            Radeon3dBackend::Gpu => "the host GPU",
            Radeon3dBackend::Cpu => "the CPU (reference)",
        };
        ui.label(format!("Drawing now: {what}."));
        if let Some(note) = note {
            ui.colored_label(amber, format!("The GPU is not used: {note}."));
        }
    }
}

/// A 3dfx card's rasteriser on the Expansion Slots page: the profile's
/// choice (`[slots] voodoo2_raster`, one for every Voodoo2, Voodoo4 and
/// Voodoo5), what draws the running card in `slot` and, when that is not
/// what was asked for, why.
fn voodoo2_raster(ui: &mut egui::Ui, d: &mut Profile, slot: &str, pc: &PanelCtx<'_>) {
    use mac_devices::voodoo2::raster::RasterBackend;
    let amber = egui::Color32::from_rgb(0xD0, 0x90, 0x20);
    let cur = config::voodoo2_raster(d);
    ui.horizontal(|ui| {
        ui.label("Rasteriser");
        for b in RasterBackend::ALL {
            let r = ui.radio(cur == b, b.label());
            if r.clicked() {
                d.slots.voodoo2_raster = config::voodoo2_raster_setting(b);
            }
            note_rect(ui, &format!("raster.{slot}.{:?}", b), r.rect);
        }
    });
    ui.label(
        egui::RichText::new(
            "What draws the 3D engine's pixels (every 3dfx engine in this Mac: Voodoo2, Voodoo4, Voodoo5, the Anubus Virtual Display's own). CPU: the reference, exact, and the only one that keeps the card's pixel counters. GPU compute: the card's own arithmetic in a compute shader on the host's GPU, many times faster, a few pixels a frame a little off. GPU render: the GPU's own rasteriser and blender, as fast, blended surfaces a few levels off (no dither). Applied while the Mac runs, the card switches at once.",
        )
        .weak(),
    );
    if !RasterBackend::GPU_BUILT {
        ui.colored_label(
            amber,
            "This build has no GPU rasteriser (the mac-devices feature gpu): the card draws on the CPU.",
        );
    }
    if let Some((_, text)) = RasterBackend::from_env() {
        ui.colored_label(
            amber,
            format!("VOODOO2_RASTER={text} is set in the environment: it is used and this setting is not."),
        );
    }
    let running = pc
        .raster
        .iter()
        .find(|r| r.slot == slot)
        .filter(|_| !pc.idle);
    match running {
        Some(r) => {
            let now = match r.backend {
                RasterBackend::Cpu => "the CPU (reference)".to_string(),
                _ => r.description.clone(),
            };
            ui.label(format!("Drawing now: {now}."));
            if let Some(note) = &r.note {
                ui.colored_label(
                    amber,
                    format!("The GPU rasteriser could not be used: {note}."),
                );
            } else if r.backend != cur && RasterBackend::from_env().is_none() {
                ui.label(egui::RichText::new("Apply to switch.").weak());
            }
        }
        None => {
            ui.label(
                egui::RichText::new(
                    "The card is not running: it takes this setting when it starts.",
                )
                .weak(),
            );
        }
    }
}

/// The Power Macs' PCI slots on the Expansion Slots page: a card per slot
/// (`[slots.pci]`), the expansion ROM it uses with its state, and a SCSI
/// card's disks; all put in at the next start. File choices go out as
/// `pci.<slot>.rom` and `pci.<slot>.disk.<id>`.
fn pci_slots(
    ui: &mut egui::Ui,
    d: &mut Profile,
    slots: &[&str],
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
) {
    let g4 = d.model == "g4sawtooth";
    group(ui, "PCI Slots", |ui| {
        ui.label(format!(
            "Slots {}. A card goes in at the next start. Cards that need their expansion ROM take the file chosen here, or else the first one for them in roms/{}.{}",
            slots.join(", "),
            mac_core::pci_rom::EXPANSION_DIR,
            if g4 {
                " Open Firmware probes the G4's slots through a line Anubus adds to its nvramrc while a card is in (and takes out again)."
            } else {
                ""
            }
        ));
        egui::CollapsingHeader::new("The cards")
            .id_salt("pci-cards")
            .show(ui, |ui| {
                for card in mac_devices::pci::CARDS {
                    ui.label(format!("{}: {}", card.name, card.description));
                }
            });
    });
    if g4 {
        ui.add_space(6.0);
        group(ui, "AGP Graphics", |ui| {
            let r = ui.checkbox(
                &mut d.slots.agp_video,
                "AGP display card (the built-in display)",
            );
            note_rect(ui, "agp.video", r.rect);
            r.on_hover_text(
                    "Off: the G4 has no display of its own, and a display card in a PCI slot (anubus-gfx, rage128-pci, voodoo4 or voodoo5) is its only screen, in the main window. A game drawing on that card then asks no \"Please select a display\" question. Taken at the next start.",
                );
            if d.slots.agp_video {
                let cur = config::g4_agp_device(d).ok();
                ui.horizontal(|ui| {
                    ui.label("Card");
                    for (name, device, label) in [
                        (
                            "",
                            ppc_g4::presets::VIDEO_DEVICE,
                            "ATI Rage 128 (as Apple shipped it)",
                        ),
                        (
                            "radeon7500",
                            ppc_g4::presets::RADEON_DEVICE,
                            "ATI Radeon 7500",
                        ),
                    ] {
                        let r = ui.radio(cur == Some(device), label);
                        if r.clicked() {
                            d.slots.gpu = name.into();
                        }
                        note_rect(ui, &format!("agp.gpu.{device:04x}"), r.rect);
                    }
                });
                if cur == Some(ppc_g4::presets::RADEON_DEVICE) {
                    ui.label(
                    egui::RichText::new(
                        "The Radeon 7500 (RV200, 64 MB, AGP 2x with sideband addressing) carries an Open Firmware ROM Anubus builds, so Open Firmware draws its screen and ATI's drivers take it, with 8, 16 and 32 bits a pixel. Its command processor and 2D and 3D engines are modelled: Mac OS X 10.2 composites its desktop with Quartz Extreme (window shadows, the genie effect, resolution and depth changes checked), and Mac OS 9.2.2 draws the Finder with ATI's 2D acceleration, changes resolution and depth, draws QuickDraw 3D through ATI's RAVE engine, runs Quake III Arena through ATI's OpenGL and plays QuickTime movies through ATI's video driver (checked headless: a level drawn, the sample movie played). Other games and longer play are untested. Taken at the next start.",
                    )
                    .weak(),
                );
                }
                radeon_3d(ui, d, pc);
            }
        });
    }
    if d.model == "g3beige" {
        ui.add_space(6.0);
        group(ui, "On-board Graphics", |ui| {
            let mut on = crate::config::g3_onboard_video(d);
            let r = ui
                .checkbox(&mut on, "On-board ATI video (the built-in display)")
                .on_hover_text(
                    "Off: the G3 has no display of its own, and a display card in a PCI slot (anubus-gfx, rage128-pci, voodoo4 or voodoo5) is its only screen, in the main window, with no second window. A game drawing on that card then asks no \"Please select a display\" question. Open Firmware shows nothing without it. Taken at the next start.",
                );
            note_rect(ui, "onboard.video", r.rect);
            let changed = r.changed();
            if changed {
                d.slots.onboard_video = if on { None } else { Some(false) };
            }
            if !on {
                let has_card = d
                    .slots
                    .pci
                    .values()
                    .any(|c| crate::validate::is_display_card(c));
                let (text, colour) = if has_card {
                    (
                        "The display card in the lowest slot is the only screen, in the main window.",
                        ui.visuals().weak_text_color(),
                    )
                } else {
                    (
                        "No display card is in a slot: the G3 would have no screen.",
                        egui::Color32::from_rgb(0xE0, 0x50, 0x40),
                    )
                };
                ui.colored_label(colour, text);
            }
        });
    }
    for slot in slots {
        ui.add_space(6.0);
        group(ui, &format!("Slot {slot}"), |ui| {
            pci_slot(ui, d, slot, g4, pc, out);
        });
    }
}

/// The Anubus Virtual Display's start-up size (`[slots] anubus_size`): one
/// of the card's sizes or any other typed as WIDTHxHEIGHT.
fn anubus_size(ui: &mut egui::Ui, d: &mut Profile) {
    let shown = if d.slots.anubus_size.trim().is_empty() {
        "640x480 (default)".to_string()
    } else {
        d.slots.anubus_size.clone()
    };
    ui.horizontal(|ui| {
        ui.label("Size:");
        egui::ComboBox::from_id_salt("anubus-size")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(d.slots.anubus_size.trim().is_empty(), "640x480 (default)")
                    .clicked()
                {
                    d.slots.anubus_size.clear();
                }
                for (w, h) in mac_devices::anubus_gfx::MODES.iter().skip(1) {
                    let text = format!("{w}x{h}");
                    if ui
                        .selectable_label(d.slots.anubus_size == text, &text)
                        .clicked()
                    {
                        d.slots.anubus_size = text;
                    }
                }
            });
        ui.label("or:");
        ui.add(
            egui::TextEdit::singleline(&mut d.slots.anubus_size)
                .desired_width(90.0)
                .hint_text("2560x1080"),
        )
        .on_hover_text(
            "Any size as WIDTHxHEIGHT: an even width from 320 to 5120, a height from 200 to 2880. A size of your own is added to the list Monitors shows.",
        );
    });
    match config::anubus_size(d) {
        Some(Err(e)) => {
            ui.colored_label(egui::Color32::from_rgb(0xE0, 0x50, 0x40), format!("{e}."));
        }
        _ => {
            ui.label(
                egui::RichText::new(
                    "The size the display has when the Mac OS first sees it, taken at the next start. After a change in Monitors the Mac OS keeps its own setting.",
                )
                .weak(),
            );
        }
    }
}

/// One PCI slot: its card, the card's expansion ROM, and what the card
/// has of its own (the Voodoo2's rasteriser, the SCSI card's disks).
fn pci_slot(
    ui: &mut egui::Ui,
    d: &mut Profile,
    slot: &str,
    g4: bool,
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
) {
    let mut name = d.slots.pci.get(slot).cloned().unwrap_or_default();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Card:");
        egui::ComboBox::from_id_salt(format!("pci{slot}"))
            .selected_text(if name.is_empty() { "(empty)" } else { &name })
            .show_ui(ui, |ui| {
                let cards = mac_devices::pci::CARDS.iter().map(|c| c.name);
                for card in std::iter::once("").chain(cards) {
                    let text = if card.is_empty() { "(empty)" } else { card };
                    if ui.selectable_label(name == card, text).clicked() {
                        name = card.to_string();
                        changed = true;
                    }
                }
            });
    });
    if changed {
        if name.is_empty() {
            d.slots.pci.remove(slot);
            d.slots.pci_rom.remove(slot);
            d.slots.pci_scsi.remove(slot);
        } else {
            d.slots.pci.insert(slot.to_string(), name.clone());
        }
    }
    if name.is_empty() {
        return;
    }
    // The 3D backend, under the first Rage 128 (under the AGP card on a
    // G4 that has one: the setting is one for all of them).
    let first_rage = d.slots.pci.iter().find(|(_, c)| *c == "rage128-pci");
    if name == "rage128-pci"
        && first_rage.is_some_and(|(s, _)| s == slot)
        && !(g4 && d.slots.agp_video)
    {
        ui.add_space(4.0);
        group(ui, "3D", |ui| radeon_3d(ui, d, pc));
    }
    if name == "anubus-gfx" {
        // Its ROM is made by the card: nothing to choose.
        ui.label(egui::RichText::new("ROM and Mac OS driver: built in.").weak());
        ui.add_space(4.0);
        group(ui, "Start-up Size", |ui| anubus_size(ui, d));
        ui.add_space(4.0);
        group(ui, "3D", |ui| {
            let r = ui.checkbox(
                &mut d.slots.anubus_3d,
                "Built-in 3D (a Voodoo2's engine on this card)",
            );
            note_rect(ui, &format!("anubus3d.{slot}"), r.rect);
            let note = if config::anubus_3d(d) {
                "On: the card is also a Voodoo2 to the Mac (its second PCI function), so no 3dfx card is needed. A guest uses it through 3dfx's Voodoo2 extensions (Glide, the 3dfx OpenGL renderer, 3dfx RAVE); games draw through it full screen (3dfx's drivers go up to 800x600, or 1024x768 with the pair below), shown in this Mac's main window at the scale chosen. Takes effect when the Mac is next started."
            } else if d.slots.anubus_3d {
                "Left out: a 3dfx card (Voodoo2, Voodoo4 or Voodoo5) is in a slot and does the 3D."
            } else {
                "Off: the card is a display only, and 3D in the guest is drawn in software unless a 3dfx card is in a slot."
            };
            ui.label(egui::RichText::new(note).weak());
            if config::anubus_3d(d) {
                let now = config::anubus_3d_texture_mb(d);
                let r =
                    egui::ComboBox::from_label("Texture memory (each of the two texture units)")
                        .selected_text(format!("{now} MB"))
                        .show_ui(ui, |ui| {
                            for mb in config::ANUBUS_3D_TEXTURE_MB {
                                if ui.selectable_label(now == mb, format!("{mb} MB")).clicked() {
                                    // 16 is what a profile without the key has.
                                    d.slots.anubus_3d_texture_mb =
                                        if mb == mac_devices::anubus_gfx::ENGINE_TEX_MB {
                                            0
                                        } else {
                                            mb
                                        };
                                }
                            }
                        });
                note_rect(ui, &format!("anubus3d.texture.{slot}"), r.response.rect);
                ui.label(egui::RichText::new("A Voodoo2 card has 4 MB, and 3dfx's own drivers use no more than that whatever is fitted; software written for this card reaches the rest.").weak());
                let r = ui.checkbox(
                    &mut d.slots.anubus_3d_pair,
                    "A pair of boards (scan-line interleave), for 1024x768",
                );
                note_rect(ui, &format!("anubus3d.pair.{slot}"), r.rect);
                ui.label(egui::RichText::new("3dfx's drivers offer 1024x768 only when they find two Voodoo2 boards joined as a pair. On: the card shows them a second board (its third PCI function); the engine still draws every line itself. Takes effect when the Mac is next started.").weak());
            }
        });
        if config::anubus_3d(d) {
            ui.add_space(4.0);
            group(ui, "3D Rasteriser", |ui| voodoo2_raster(ui, d, slot, pc));
        }
        return;
    }
    // The ROM: which file, and whether it can be used.
    let status = match config::pci_card_rom(d, slot) {
        Ok(None) => egui::RichText::new("No expansion ROM (none needed).").weak(),
        Ok(Some((path, bytes))) => {
            let rom = mac_core::pci_rom::OptionRom::parse(&bytes).ok();
            let summary = rom.as_ref().map_or(String::new(), |r| r.summary());
            let problems = rom.map(|r| r.problems()).unwrap_or_default();
            let file = path
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned());
            if problems.is_empty() {
                egui::RichText::new(format!("ROM: {file} ({summary})"))
            } else {
                egui::RichText::new(format!("ROM: {file} ({summary}); {}", problems.join("; ")))
                    .color(egui::Color32::from_rgb(0xD0, 0x90, 0x20))
            }
        }
        Err(e) => egui::RichText::new(format!("Cannot start: {e}."))
            .color(egui::Color32::from_rgb(0xE0, 0x50, 0x40)),
    };
    ui.label(status);
    ui.horizontal(|ui| {
        cmd(ui, out, &format!("pci.{slot}.rom"), "Choose ROM...");
        if d.slots.pci_rom.contains_key(slot) && ui.button("Automatic").clicked() {
            d.slots.pci_rom.remove(slot);
        }
    });
    if matches!(name.as_str(), "voodoo2" | "voodoo4" | "voodoo5") {
        ui.add_space(4.0);
        let title = if name == "voodoo2" {
            "Voodoo2 Rasteriser"
        } else {
            "3D Rasteriser"
        };
        group(ui, title, |ui| voodoo2_raster(ui, d, slot, pc));
    }
    if name == "scsi-53c875" {
        ui.add_space(4.0);
        group(ui, "Disks on the Card", |ui| {
            card_disks(ui, d, slot, g4, out)
        });
    }
}

/// The SCSI card's disks in `slot` (sparse images, used in place).
fn card_disks(ui: &mut egui::Ui, d: &mut Profile, slot: &str, g4: bool, out: &mut Vec<String>) {
    ui.label(egui::RichText::new("Sparse images, used in place. A new disk is blank: initialize it in the Mac with Drive Setup (from the Mac OS 8 or 9 CD), which puts the SCSI driver on it that a disk on this card needs.").weak());
    // The size for Create..., kept per slot while the panel lives.
    let size_id = egui::Id::new(("pci-disk-mb", slot));
    let mut mb: u64 = ui.data_mut(|m| *m.get_temp_mut_or(size_id, 2048u64));
    ui.horizontal(|ui| {
        ui.label("New disk size:");
        let field = ui.add(
            egui::DragValue::new(&mut mb)
                .range(20..=mac_core::sparse::MAX_SIZE >> 20)
                .speed(64)
                .suffix(" MB"),
        );
        note_rect(ui, &format!("pci.{slot}.disk-size"), field.rect);
        ui.label(format!(
            "({})",
            crate::actions::size_name(mb)
                .replace("GB", " GB")
                .replace("MB", " MB")
        ));
    });
    ui.data_mut(|m| m.insert_temp(size_id, mb));
    egui::Grid::new(("card-disks", slot))
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            for id in 0..7u8 {
                let key = id.to_string();
                let cur = d
                    .slots
                    .pci_scsi
                    .get(slot)
                    .and_then(|m| m.get(&key))
                    .cloned();
                // The file's name (shortened in the middle), the path on
                // hover: the row's buttons stay inside the panel.
                ui.horizontal(|ui| {
                    ui.label(format!("ID {id}:"));
                    image_label(ui, cur.as_deref(), 22);
                });
                ui.horizontal(|ui| {
                    cmd(ui, out, &format!("pci.{slot}.disk.{id}"), "Choose...");
                    cmd(
                        ui,
                        out,
                        &format!("pci.{slot}.create.{id}.{mb}"),
                        "Create...",
                    );
                    let boot = crate::config::BootChoice::PciScsi {
                        slot: slot.to_string(),
                        id,
                    }
                    .setting();
                    if cur.is_some() && (g4 || d.is_g3_beige()) {
                        if d.boot_device == boot {
                            ui.label(egui::RichText::new("start-up disk").weak());
                        } else {
                            let b = ui
                                .button("Start from it")
                                .on_hover_text("Make this disk the start-up disk (Drives page).");
                            note_rect(ui, &format!("pci.{slot}.start-from.{id}"), b.rect);
                            if b.clicked() {
                                d.boot_device = boot;
                            }
                        }
                    }
                    if cur.is_some() && ui.button("Remove").clicked() {
                        if let Some(m) = d.slots.pci_scsi.get_mut(slot) {
                            m.remove(&key);
                            if m.is_empty() {
                                d.slots.pci_scsi.remove(slot);
                            }
                        }
                    }
                });
                ui.end_row();
            }
        });
}
