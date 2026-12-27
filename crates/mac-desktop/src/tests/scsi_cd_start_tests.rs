//! The Drives page's start-up choice on the Macs that start from SCSI, on
//! a blank PRAM (which the ROM sets to its defaults first): the CD-ROM
//! drive's ID starts the Mac from the disc though a hard disk with a
//! System is there, and of two hard disks the one chosen starts it, also
//! on the second bus of the 8100 and 8500.

use super::g3_tests::volume_queue;
use crate::*;

const SYSTEM_7: &str = "disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv";
const CD_7: &str = "disks/Macintosh/System Software/Apple Mac OS 7.5.3/System753.iso";

/// A byte of the Mac's own memory.
fn guest_byte(mac: &mut Mac, a: u32) -> u8 {
    use crate::debug::{Peek, Space};
    use mac_classic::Guest68k;
    match mac {
        Mac::Compact(m) => m.g8(a),
        Mac::Iici(m) => m.g8(a),
        Mac::Quadra(m) => m.g8(a),
        m => m.peek8(a, Space::Virtual).unwrap_or(0),
    }
}

/// The mounted volumes, the start-up disk's first.
fn volumes(mac: &mut Mac) -> Vec<String> {
    let mac = std::cell::RefCell::new(mac);
    volume_queue(|a| guest_byte(&mut mac.borrow_mut(), a))
}

/// The SCSI ID of the start-up volume's disk, by its driver's reference
/// number (`$FFDF` for ID 0).
fn start_up_id(mac: &mut Mac) -> u32 {
    let mut word = |a: u32| (0..2).fold(0, |v, k| v << 8 | u32::from(guest_byte(mac, a + k)));
    let vcb = word(0x358) << 16 | word(0x35A);
    0xFFDF - word(vcb + 0x4A)
}

/// `model` with its ROM, the driver and room for its disks in `dir`;
/// `None` (said so) without a file.
fn profile(model: &str) -> Option<Profile> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let mut p = config::model_profile(config::model_info(model).expect("a model"));
    let driver = config::resolve("disks/apple_scsi_driver.bin");
    let files = [
        p.rom_path(),
        driver.clone(),
        config::resolve(SYSTEM_7),
        config::resolve(CD_7),
    ];
    if !files.iter().all(mac_core::fixtures::exists) {
        return None;
    }
    p.rom = found(&p.rom_path());
    p.scsi_driver = found(&driver);
    Some(p)
}

fn found(f: &Path) -> Option<String> {
    let f = mac_core::fixtures::locate(f);
    Some(f.to_string_lossy().into_owned())
}

/// A fresh copy of the System 7.5.3 volume at `id`.
fn system_disk(p: &mut Profile, dir: &mac_core::fixtures::ScratchDir, id: u8) {
    let copy = dir.join(&format!("disk-{id}.hda"));
    mac_core::fixtures::copy(config::resolve(SYSTEM_7), &copy).expect("copy the disk");
    p.set_scsi_disk(id, Some(copy.to_string_lossy().into_owned()));
}

/// Start from `id`, to the Finder and ten seconds on.
fn start(p: &mut Profile, id: u8) -> Mac {
    p.startup_scsi_id = Some(id);
    let (mut mac, _, warn) = build_machine(p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut frames = 0;
    while !mac.finder_running() {
        mac.step_frame();
        frames += 1;
        assert!(frames < 12_000, "{}, ID {id}: no Finder", p.model);
    }
    for _ in 0..600 {
        mac.step_frame();
    }
    mac
}

fn starts_from_the_chosen_drive(model: &str) {
    let Some(mut p) = profile(model) else { return };
    let dir = mac_core::fixtures::ScratchDir::new(&format!("cd-start-{model}"));
    p.set_scsi_cd(3, found(&config::resolve(CD_7)));
    let mut seen = Vec::new();
    for id in [3, 0] {
        system_disk(&mut p, &dir, 0);
        seen.push(volumes(&mut start(&mut p, id)));
    }
    let [cd, disk] = &seen[..] else {
        unreachable!()
    };
    assert_eq!((cd.len(), disk.len()), (2, 2), "{model}: {seen:?}");
    assert_ne!(cd[0], disk[0], "{model}: the same disk each time");
    assert_eq!(cd[0], disk[1], "{model}: {seen:?}");
}

/// Two System disks, at 0 and 1 (`external`: the one on the second bus),
/// each chosen in turn.
fn starts_from_the_chosen_disk(model: &str, external: Option<u8>) {
    let Some(mut p) = profile(model) else { return };
    let dir = mac_core::fixtures::ScratchDir::new(&format!("two-disks-{model}-{external:?}"));
    p.scsi_external.extend(external);
    for id in [0, 1] {
        for at in [0, 1] {
            system_disk(&mut p, &dir, at);
        }
        let mut mac = start(&mut p, id);
        assert_eq!(start_up_id(&mut mac), u32::from(id), "{model} {external:?}");
    }
}

#[test]
fn the_6100_starts_from_the_disk_chosen() {
    starts_from_the_chosen_disk("pm6100", None);
}

#[test]
fn the_8100_starts_from_the_disk_chosen_on_either_bus() {
    starts_from_the_chosen_disk("pm8100", Some(1));
}

#[test]
fn the_8500_starts_from_the_disk_chosen_on_either_bus() {
    starts_from_the_chosen_disk("pm8500", Some(1));
}

#[test]
fn the_lc_580_starts_from_the_disk_chosen() {
    starts_from_the_chosen_disk("lc580", None);
}

#[test]
fn the_lc_580_starts_from_the_cd_when_its_id_is_chosen() {
    starts_from_the_chosen_drive("lc580");
}

#[test]
fn the_6100_starts_from_the_cd_when_its_id_is_chosen() {
    starts_from_the_chosen_drive("pm6100");
}

#[test]
fn the_iici_starts_from_the_cd_when_its_id_is_chosen() {
    starts_from_the_chosen_drive("iici");
}

#[test]
fn the_quadra_700_starts_from_the_cd_when_its_id_is_chosen() {
    starts_from_the_chosen_drive("quadra700");
}

#[test]
fn the_7100_starts_from_the_cd_when_its_id_is_chosen() {
    starts_from_the_chosen_drive("pm7100");
}

#[test]
fn the_8100_starts_from_the_cd_when_its_id_is_chosen() {
    starts_from_the_chosen_drive("pm8100");
}

#[test]
fn the_8500_starts_from_the_cd_when_its_id_is_chosen() {
    starts_from_the_chosen_drive("pm8500");
}
