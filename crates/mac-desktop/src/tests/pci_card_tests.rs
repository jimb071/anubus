use crate::*;

/// A G3 profile with a 53C875 SCSI card in C1, its ROM chosen in
/// `[slots.pci_rom]` (made up for the test) and a sparse disk at ID 3:
/// the card goes in with both. Without a ROM the profile is blocked.
#[test]
fn a_scsi_card_goes_into_the_g3_with_its_rom_and_disk() {
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id.starts_with("g3"))
        .expect("a G3 preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing Beige G3 ROM");
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g3-pci-scsi");
    let rom = dir.join("scsi.rom");
    let image = mac_core::pci_rom::build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0], 0x800);
    std::fs::write(&rom, &image).unwrap();
    let disk = dir.join("disk.hda");
    drop(mac_core::sparse::SparseImage::create(&disk, 8 << 20).unwrap());
    p.slots.pci.insert("C1".into(), "scsi-53c875".into());
    let expansion = config::repo_root()
        .join("roms")
        .join(mac_core::pci_rom::EXPANSION_DIR);
    if mac_devices::pci::Card::info("scsi-53c875")
        .unwrap()
        .find_rom(&expansion)
        .is_none()
    {
        assert!(validate::blocked(&p), "no ROM for the card");
    }
    p.slots
        .pci_rom
        .insert("C1".into(), rom.to_string_lossy().into_owned());
    let mut disks = std::collections::BTreeMap::new();
    disks.insert("3".to_string(), disk.to_string_lossy().into_owned());
    p.slots.pci_scsi.insert("C1".into(), disks);
    assert!(!validate::blocked(&p), "{:?}", validate::check(&p));
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::G3(g3) = &mut mac else {
        panic!("not the G3");
    };
    let slot = g3
        .g3
        .bus
        .slots
        .cards
        .iter_mut()
        .find(|c| c.dev == 0x0F)
        .unwrap();
    assert_eq!(slot.rom.as_deref(), Some(&image[..]));
    let scsi = slot.card.scsi().unwrap();
    assert!(scsi.targets.has_target(3));
    drop(mac);
}
