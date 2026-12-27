//! The Drives page: the hard disks, the buses they are on and the start-up
//! disk.

use super::{act, cmd, group, media::shared_folder, note_rect};
use crate::config::{self, Profile};

/// A hard disk's Create menu at SCSI or ATA `id`.
fn disk_create(ui: &mut egui::Ui, out: &mut Vec<String>, id: u8, ppc: bool) {
    ui.menu_button("Create", |ui| {
        ui.label("Blank, partitioned and formatted:");
        for mb in [20, 40, 80, 250] {
            act(
                ui,
                out,
                &format!("hd.{id}.blank.{mb}"),
                &format!("{mb} MB..."),
            );
        }
        ui.separator();
        ui.label("Sparse (the file grows as it is written):");
        for mb in [512, 1024, 2047, 4000] {
            act(
                ui,
                out,
                &format!("hd.{id}.sparse.{mb}"),
                &format!("{mb} MB..."),
            );
        }
        if ppc && id < 2 {
            ui.separator();
            ui.label("Large and blank (initialize it with Drive Setup):");
            for gb in [8, 32, 128] {
                act(
                    ui,
                    out,
                    &format!("hd.{id}.big.{gb}"),
                    &format!("{gb} GB..."),
                );
            }
        }
        ui.separator();
        ui.label("Unformatted (the Mac offers to initialize it):");
        for mb in [20, 40] {
            act(
                ui,
                out,
                &format!("hd.{id}.raw.{mb}"),
                &format!("{mb} MB..."),
            );
        }
        ui.separator();
        ui.label("From a host folder:");
        act(
            ui,
            out,
            &format!("hd.{id}.pack"),
            "Pack Folder to a Disk Image...",
        );
        act(
            ui,
            out,
            &format!("hd.{id}.folder"),
            "Mount Folder (two-way)...",
        );
    });
}

/// A disk image's path box, `width` wide whatever it holds.
fn path_field(ui: &mut egui::Ui, path: &mut String, width: f32) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(path)
            .desired_width(width)
            .min_size(egui::vec2(width, 0.0)),
    )
}

/// The rest of the row of an ID that cannot take a hard disk: why, greyed,
/// and no buttons.
fn taken_row(ui: &mut egui::Ui, why: &str) {
    ui.add_enabled_ui(false, |ui| ui.label(why));
    ui.label("");
    ui.end_row();
}

/// The Drives page: the start-up disk (Power Macs), the floppy drives, the
/// hard disks, the CD-ROM drives, a shared host folder and the disk tools.
pub(super) fn drives_page(ui: &mut egui::Ui, d: &mut Profile, out: &mut Vec<String>, cold: bool) {
    ui.heading("Drives");
    ui.label(
        egui::RichText::new(
            "Hard disks and the shared folder: a change here comes in at the Mac's next cold \
             reboot. Floppy disks and CDs are on the Removable Media page.",
        )
        .weak(),
    );
    // A path box takes what its row's label and buttons leave.
    let field = (ui.available_width() - 290.0).clamp(110.0, 340.0);
    let ppc = d.is_g3() || d.is_g4();
    if ppc {
        group(ui, "Start-up Disk", |ui| startup_disk(ui, d));
        ui.add_space(6.0);
    } else {
        group(ui, "Start-up Disk", |ui| startup_scsi_id(ui, d));
        ui.add_space(6.0);
    }
    let shared = d.shared_folder().map(|(id, f)| (id, f.clone()));
    // The Power Macs have two ATA hard disks and one ATAPI CD-ROM drive
    // (disks on a PCI SCSI card are on the Expansion Slots page); the Beige
    // G3 also has its SCSI bus, IDs 2 to 6 here; the 68k Macs, seven SCSI
    // IDs for disks or CD-ROMs.
    let mesh = d.is_g3_beige();
    let title = match (ppc, mesh, cold) {
        (true, true, false) => "Hard Disks (ATA and SCSI)",
        (true, true, true) => "Hard Disks (ATA and SCSI) *",
        (true, false, false) => "Hard Disks (ATA)",
        (true, false, true) => "Hard Disks (ATA) *",
        (false, _, false) => "Hard Disks (SCSI)",
        (false, _, true) => "Hard Disks (SCSI) *",
    };
    group(ui, title, |ui| {
        egui::Grid::new("hard-disks")
            .num_columns(3)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                let ids = if ppc && !mesh { 0u8..2 } else { 0u8..7 };
                for id in ids {
                    let name = match (ppc, id) {
                        (true, 0) => "Hard disk:".to_string(),
                        (true, 1) => "Hard disk 2:".to_string(),
                        _ => format!("SCSI {id}:"),
                    };
                    ui.label(&name);
                    if shared.as_ref().is_some_and(|s| s.0 == id) {
                        taken_row(ui, "(the shared host folder)");
                        continue;
                    }
                    if d.scsi_cd.contains_key(&id.to_string()) {
                        taken_row(
                            ui,
                            if ppc {
                                // (The profile keeps the ATAPI drive's disc
                                // under a SCSI ID, which a disk cannot share.)
                                "(the CD-ROM drive's disc is kept under this ID)"
                            } else {
                                "(a CD-ROM drive: see Removable Media)"
                            },
                        );
                        continue;
                    }
                    let cur = d
                        .scsi_disks()
                        .into_iter()
                        .find(|(i, _)| *i == id)
                        .map(|(_, p)| p);
                    let mut s = cur.clone().unwrap_or_default();
                    if path_field(ui, &mut s, field).changed() {
                        d.set_scsi_disk(id, (!s.is_empty()).then_some(s.clone()));
                    }
                    ui.horizontal(|ui| {
                        cmd(ui, out, &format!("hd.{id}.mount"), "Mount...");
                        disk_create(ui, out, id, ppc);
                        cmd(ui, out, &format!("hd.{id}.eject"), "Eject");
                        if d.is_pm8500() || d.model == "pm8100" {
                            let mut ext = d.scsi_external.contains(&id);
                            let tip = if d.is_pm8500() {
                                "On the external bus (the 53C94) instead of the internal one (MESH); at the next start"
                            } else {
                                "On the external bus (Curio's 53C94) instead of the internal one; at the next start"
                            };
                            if ui
                                .checkbox(&mut ext, "External")
                                .on_hover_text(tip)
                                .changed()
                            {
                                if ext {
                                    d.scsi_external.insert(id);
                                } else {
                                    d.scsi_external.remove(&id);
                                }
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        // Large flat images are read whole into memory at every start; a
        // sparse copy is used in place.
        let large: Vec<(String, u64)> = d
            .scsi_disks()
            .into_iter()
            .filter_map(|(_, p)| {
                let len = crate::builder::large_flat_disk(&config::resolve(&p))?;
                Some((p, len))
            })
            .collect();
        for (p, len) in large {
            ui.label(
                egui::RichText::new(format!(
                    "{p} is a flat image of {} MB: Anubus reads it whole into memory at each start and writes it back when it changed. The Disk Manager's Convert to Sparse... makes a copy that is used in place; point this drive at the copy.",
                    len >> 20
                ))
                .weak(),
            );
        }
    });
    if d.is_lc580() {
        ui.add_space(6.0);
        let title = if cold {
            "Internal Hard Disk (ATA) *"
        } else {
            "Internal Hard Disk (ATA)"
        };
        group(ui, title, |ui| lc580_ata_disk(ui, d, out, field));
    }
    ui.add_space(6.0);
    group(ui, "Shared Folder", |ui| shared_folder(ui, d, out));
    ui.add_space(6.0);
    group(ui, "Disk Tools", |ui| {
        ui.horizontal(|ui| {
            cmd(ui, out, "file.explorer", "Disk Explorer...");
            cmd(ui, out, "file.duplicate", "Duplicate a Disk Image...");
        });
    });
}

/// The LC 580's internal ATA disk (Drives page): its image, Mount, Create
/// (blank, for Internal HD Format) and Eject.
fn lc580_ata_disk(ui: &mut egui::Ui, d: &mut Profile, out: &mut Vec<String>, field: f32) {
    ui.horizontal(|ui| {
        ui.label("ATA disk:");
        let mut s = d.ata_hd.clone().unwrap_or_default();
        if path_field(ui, &mut s, field).changed() {
            d.ata_hd = (!s.is_empty()).then_some(s);
        }
        cmd(ui, out, "ata.mount", "Mount...");
        ui.menu_button("Create", |ui| {
            ui.label("Blank (initialize it with Internal HD Format):");
            for mb in [250, 500, 1024, 2047] {
                act(ui, out, &format!("ata.blank.{mb}"), &format!("{mb} MB..."));
            }
        });
        cmd(ui, out, "ata.eject", "Eject");
    });
    ui.label(
        egui::RichText::new(
            "The master on the internal ATA bus; the ROM's own ATA driver starts from it. \
             Initialize a blank disk with the Performa CD's Internal HD Format (then Restore \
             All Software), or with Drive Setup (the Mac OS 8 CD's Utilities).",
        )
        .weak(),
    );
}

/// The start-up disk by SCSI ID of the Macs that start from SCSI, the 68k
/// Macs and the Power Macintosh 6100 to 8500 (`Profile::startup_scsi_id`):
/// each ID with a hard disk or a CD-ROM drive.
fn startup_scsi_id(ui: &mut egui::Ui, d: &mut Profile) {
    let cds: Vec<u8> = d.scsi_cds().into_iter().map(|(id, _)| id).collect();
    let label = |id: Option<u8>| match id {
        None => "The Mac's own choice".to_string(),
        Some(id) if cds.contains(&id) => format!("SCSI ID {id} (CD-ROM)"),
        Some(id) => format!("SCSI ID {id}"),
    };
    let mut chosen = d.startup_scsi_id;
    ui.horizontal(|ui| {
        ui.label("Start-up disk");
        let r = egui::ComboBox::from_id_salt("startup-scsi-id")
            .selected_text(label(d.startup_scsi_id))
            .width(200.0)
            .show_ui(ui, |ui| {
                let ids = (0..=6u8).filter(|id| {
                    d.scsi_disk(*id).is_some() || cds.contains(id) || d.startup_scsi_id == Some(*id)
                });
                for (i, c) in std::iter::once(None).chain(ids.map(Some)).enumerate() {
                    let r = ui.selectable_label(c == d.startup_scsi_id, label(c));
                    if r.clicked() {
                        chosen = c;
                    }
                    note_rect(ui, &format!("startup-scsi-id.{i}"), r.rect);
                }
            });
        note_rect(ui, "startup-scsi-id", r.response.rect);
    });
    d.startup_scsi_id = chosen;
    let note = match d.startup_scsi_id {
        Some(id) => format!("Put into the PRAM at each power-on, as the Startup Disk control panel would choose SCSI ID {id}; a choice made in the Mac lasts until the next power-on."),
        // (Seen with a System at 0 and 1 on a PRAM the ROM has just set up.)
        None if d.is_pm8500() || d.is_pdm() => "The PRAM's choice (the Startup Disk control panel's); with none, the ROM starts from the disk at SCSI ID 0, or without one there from another that has a System.".to_string(),
        None => "The PRAM's choice (the Startup Disk control panel's); with none, the ROM starts from the disk with the highest SCSI ID that has a System.".to_string(),
    };
    ui.label(egui::RichText::new(note).weak());
}

/// The Power Macs' start-up disk on the Drives page (`Profile::boot_device`):
/// Automatic, the internal disk, the CD, a disk on the Beige G3's SCSI bus,
/// one on a PCI SCSI card (the Beige G3 and the G4), or an Open Firmware
/// path, with what it does on this model.
fn startup_disk(ui: &mut egui::Ui, d: &mut Profile) {
    use crate::config::BootChoice;
    let cur = BootChoice::parse(&d.boot_device);
    let mut choices = vec![
        BootChoice::Automatic,
        BootChoice::HardDisk,
        BootChoice::CdRom,
    ];
    let beige = d.is_g3_beige();
    if beige {
        let ids = (2..=6u8).filter(|id| d.scsi_disk(*id).is_some());
        choices.extend(ids.map(BootChoice::Scsi));
    }
    for (slot, disks) in &d.slots.pci_scsi {
        if (beige || d.is_g4()) && d.slots.pci.get(slot).map(String::as_str) == Some("scsi-53c875")
        {
            for id in disks.keys().filter_map(|k| k.parse().ok()) {
                choices.push(BootChoice::PciScsi {
                    slot: slot.clone(),
                    id,
                });
            }
        }
    }
    if matches!(cur, BootChoice::Scsi(_) | BootChoice::PciScsi { .. }) && !choices.contains(&cur) {
        choices.push(cur.clone());
    }
    choices.push(match &cur {
        BootChoice::Path(p) => BootChoice::Path(p.clone()),
        _ => BootChoice::Path(String::new()),
    });
    let mut chosen = cur.clone();
    ui.horizontal(|ui| {
        ui.label("Start-up disk");
        let r = egui::ComboBox::from_id_salt("boot-device")
            .selected_text(cur.label())
            .width(260.0)
            .show_ui(ui, |ui| {
                for (i, c) in choices.iter().enumerate() {
                    let on = match (c, &cur) {
                        (BootChoice::Path(_), BootChoice::Path(_)) => true,
                        _ => *c == cur,
                    };
                    let r = ui.selectable_label(on, c.label());
                    if r.clicked() {
                        chosen = c.clone();
                    }
                    note_rect(ui, &format!("boot-device.{i}"), r.rect);
                }
            });
        note_rect(ui, "boot-device", r.response.rect);
    });
    if chosen != cur {
        d.boot_device = match &chosen {
            // An empty path would read as Automatic: start from the default.
            BootChoice::Path(p) if p.is_empty() && beige => ppc_g3::nvram::BOOT_ROM.to_string(),
            BootChoice::Path(p) if p.is_empty() => ppc_g4::BOOT_HD.to_string(),
            c => c.setting(),
        };
    }
    if let BootChoice::Path(_) = BootChoice::parse(&d.boot_device) {
        ui.horizontal(|ui| {
            ui.label("Open Firmware path");
            ui.add(egui::TextEdit::singleline(&mut d.boot_device).desired_width(320.0));
        });
    }
    let path = crate::config::boot_device_path(d);
    let note = if let Some(path) = path {
        format!("Written into Open Firmware's boot-device at the start: {path}")
    } else if !beige {
        "Open Firmware's boot-device stays as the NVRAM has it (the Startup Disk control panel sets it).".to_string()
    } else if crate::config::startup_record(d).is_some() {
        "Put into the PRAM at each power-on, as the Startup Disk control panel would; a choice made in the Mac lasts until the next power-on.".to_string()
    } else {
        "The PRAM's choice (the Startup Disk control panel's); with none, the ROM starts from the SCSI disk with the highest ID that has a System, then from one on a PCI SCSI card, then from the internal hard disk.".to_string()
    };
    ui.label(egui::RichText::new(note).weak());
}
