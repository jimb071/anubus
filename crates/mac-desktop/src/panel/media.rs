//! The Removable Media page: floppy drives, CD-ROMs and the shared host
//! folder.

use super::{act, cmd, ellipsize, group, image_label, note_rect};
use crate::config::Profile;

/// The floppy sizes the machine's drives take, for its Create menu.
fn floppy_sizes(d: &Profile) -> &'static [(usize, &'static str)] {
    match d.model.as_str() {
        "mac128k" | "mac512k" => &[(400, "400K")],
        "macplus" | "se" => &[(800, "800K")],
        _ if d.is_g3_beige() => &[(1440, "1.44 MB")],
        _ => &[(800, "800K"), (1440, "1.44 MB")],
    }
}

/// A floppy drive's Create menu: blank and unformatted images.
fn floppy_create(ui: &mut egui::Ui, d: &Profile, out: &mut Vec<String>, n: usize) {
    let sizes = floppy_sizes(d);
    let r = ui.menu_button("Create", |ui| {
        for (kb, size) in sizes {
            act(
                ui,
                out,
                &format!("fd.{n}.blank.{kb}"),
                &format!("Blank {size}..."),
            );
        }
        ui.separator();
        ui.label("Unformatted (the Mac offers to initialize it):");
        for (kb, size) in sizes {
            act(
                ui,
                out,
                &format!("fd.{n}.raw.{kb}"),
                &format!("Unformatted {size}..."),
            );
        }
    });
    note_rect(ui, &format!("fd.{n}.create"), r.response.rect);
}

/// The Removable Media page: the floppy drives and the CD-ROM drives.
/// Insert and Eject act on the running Mac at once (no Apply, nothing
/// asked); a disc for a CD-ROM drive the running Mac does not watch waits
/// for a cold reboot (marked * like the other pages).
pub(super) fn media_page(ui: &mut egui::Ui, d: &mut Profile, out: &mut Vec<String>) {
    ui.heading("Removable Media");
    ui.label(
        egui::RichText::new(
            "Insert and Eject act on the running Mac at once; a disk the Mac ejects (dragged to \
             the Trash) leaves its drive here too.",
        )
        .weak(),
    );
    let ppc = d.is_g3() || d.is_g4();
    let shared = d.shared_folder().map(|(id, f)| (id, f.clone()));
    if d.model == "lc580" {
        ui.label(
            egui::RichText::new(
                "The LC 580's floppy drive is not emulated (its SWIM2): software comes on \
                 CD-ROM or a hard disk.",
            )
            .weak(),
        );
    }
    if d.is_pm8500() || d.is_pdm() {
        let which = if d.is_pdm() {
            "6100's, 7100's and 8100's"
        } else {
            "8500's"
        };
        ui.label(
            egui::RichText::new(format!(
                "The {which} floppy drive is not emulated (its SWIM3): software comes on \
                 CD-ROM or a hard disk."
            ))
            .weak(),
        );
    }
    if d.is_pdm() {
        let text = if d.model == "pm8100" {
            "The SCSI IDs are on the 8100's internal bus (its second 53C94); tick External \
             to put one on the external bus behind Curio's 53C94."
        } else {
            "Every SCSI ID is on the bus behind Curio's 53C94 (the 6100 and 7100 have one bus)."
        };
        ui.label(egui::RichText::new(text).weak());
    }
    if d.has_floppy() {
        group(ui, "Floppy Drives", |ui| {
            egui::Grid::new("floppies")
                .num_columns(3)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    for (label, slot) in [("Floppy 1:", 0usize), ("Floppy 2:", 1)] {
                        let n = slot + 1;
                        let image = if slot == 0 { &d.floppy1 } else { &d.floppy2 };
                        ui.label(label);
                        image_label(ui, image.as_deref(), 34);
                        ui.horizontal(|ui| {
                            cmd(ui, out, &format!("fd.{n}.insert"), "Insert...");
                            floppy_create(ui, d, out, n);
                            cmd(ui, out, &format!("fd.{n}.eject"), "Eject");
                        });
                        ui.end_row();
                    }
                });
            let note = if d.model == "quadra700" {
                Some("The Quadra 700 drive reads 400K, 800K and 1.44 MB disks.")
            } else if matches!(d.model.as_str(), "quadra900" | "quadra950") {
                Some("The Quadra 900 and 950 drives read 400K, 800K and 1.44 MB disks through the SWIM IOP.")
            } else if d.model == "iici" {
                Some("The IIci SuperDrive reads 400K, 800K and 1.44 MB disks.")
            } else if d.model == "iisi" {
                Some("The IIsi SuperDrive reads 400K, 800K and 1.44 MB disks.")
            } else if d.wombat().is_some()
                || matches!(
                    d.model.as_str(),
                    "se30" | "iix" | "iicx" | "classicii" | "lcii" | "lciii"
                )
            {
                Some("The SuperDrive reads 400K, 800K and 1.44 MB disks.")
            } else {
                None
            };
            if let Some(note) = note {
                ui.label(egui::RichText::new(note).weak());
            }
        });
        ui.add_space(6.0);
    }
    group(ui, "CD-ROM", |ui| {
        if ppc {
            power_mac_cd_and_card_disks(ui, d, out);
            return;
        }
        ui.label(
            egui::RichText::new(format!(
                "A CD-ROM drive is at SCSI {} unless a hard disk is there; a disc can go in at any free ID.",
                crate::builder::CD_DRIVE_ID
            ))
            .weak(),
        );
        egui::Grid::new("cd-drives")
            .num_columns(3)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                for id in 0u8..7 {
                    let disc = d.scsi_cd.get(&id.to_string()).cloned();
                    // Only the IDs a disc can use: not one with a hard disk
                    // or the shared folder.
                    let taken =
                        d.scsi_disk(id).is_some() || shared.as_ref().is_some_and(|s| s.0 == id);
                    if disc.is_none() && (taken || id != crate::builder::CD_DRIVE_ID) {
                        continue;
                    }
                    ui.label(format!("SCSI {id}:"));
                    image_label(ui, disc.as_deref(), 34);
                    ui.horizontal(|ui| {
                        cmd(ui, out, &format!("cd.{id}.mount"), "Mount...");
                        if disc.is_some() {
                            cmd(ui, out, &format!("cd.{id}.eject"), "Eject");
                        }
                    });
                    ui.end_row();
                }
            });
        ui.menu_button("Mount a disc at another ID", |ui| {
            for id in 0u8..7 {
                let free = d.scsi_disk(id).is_none()
                    && !d.scsi_cd.contains_key(&id.to_string())
                    && shared.as_ref().is_none_or(|s| s.0 != id);
                if free && id != crate::builder::CD_DRIVE_ID {
                    act(ui, out, &format!("cd.{id}.mount"), &format!("SCSI {id}..."));
                }
            }
        });
    });
    ui.add_space(6.0);
}

/// A host folder shared with the Mac as a disk (Drives page).
pub(super) fn shared_folder(ui: &mut egui::Ui, d: &Profile, out: &mut Vec<String>) {
    let ppc = d.is_g3() || d.is_g4();
    let shared = d.shared_folder().map(|(id, f)| (id, f.clone()));
    let slot = d.shared_folder_slot();
    ui.horizontal(|ui| {
        let mut on = shared.is_some();
        let can = on || slot.is_some();
        let boxed = egui::Checkbox::new(&mut on, "Share a host folder with the Mac");
        if ui.add_enabled(can, boxed).changed() {
            out.push(if on { "share.choose" } else { "share.off" }.into());
        }
        if let Some((_, folder)) = &shared {
            ui.label(ellipsize(folder, 40)).on_hover_text(folder);
            if ui.button("Choose...").clicked() {
                out.push("share.choose".into());
            }
        }
    });
    let note = match (&shared, slot) {
        (Some(_), _) if ppc => Some(
            "Mounted as the second hard disk. Packed from the folder at each start; what the Mac changes is copied back on eject, restart and quit.".to_string(),
        ),
        (Some((id, _)), _) => Some(format!(
            "Mounted as a disk at SCSI {id}. Packed from the folder at each start; what the Mac changes is copied back on eject, restart and quit."
        )),
        (None, Some(_)) if ppc => {
            Some("Takes the second hard disk slot (ID 1), replacing a disk there.".to_string())
        }
        (None, None) => Some("No free SCSI ID: eject a disk or a CD-ROM first.".to_string()),
        _ => None,
    };
    if let Some(n) = note {
        ui.label(egui::RichText::new(n).weak());
    }
}

/// The Power Macs' CD-ROM drive (one, ATAPI: the disc and its Mount and
/// Eject) and, for reference, the disks on their PCI SCSI cards (set on
/// the Expansion Slots page).
fn power_mac_cd_and_card_disks(ui: &mut egui::Ui, d: &Profile, out: &mut Vec<String>) {
    let id = d.power_mac_cd_id();
    let disc = d.g3_cd();
    ui.horizontal(|ui| {
        ui.label("CD-ROM drive");
        if ui.button("Mount CD-ROM...").clicked() {
            out.push(format!("cd.{id}.mount"));
        }
        if ui
            .add_enabled(disc.is_some(), egui::Button::new("Eject"))
            .clicked()
        {
            out.push(format!("cd.{id}.eject"));
        }
        match &disc {
            Some(cd) => {
                ui.label(ellipsize(cd, 40)).on_hover_text(cd);
            }
            None => {
                ui.label("(no disc)");
            }
        }
    });
    let card_disks: Vec<(&String, &String, &String)> = d
        .slots
        .pci_scsi
        .iter()
        .flat_map(|(slot, disks)| disks.iter().map(move |(id, path)| (slot, id, path)))
        .collect();
    if !card_disks.is_empty() {
        ui.label("Disks on PCI SCSI cards (changed on the Expansion Slots page):");
        for (slot, scsi_id, path) in card_disks {
            ui.label(format!(
                "   Slot {slot}, SCSI {scsi_id}: {}",
                ellipsize(path, 44)
            ))
            .on_hover_text(path);
        }
    }
}
