use crate::machine::Mac;

/// The G4's ATA disks count as HD and its ATAPI drive as CD.
#[test]
fn a_power_macs_disks_and_cd_are_counted_apart() {
    let p = ppc_g4::presets::preset("g4-sawtooth-500-max").unwrap();
    let mut m = crate::g4::G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], p).unwrap();
    assert!(m.attach_disk(0, vec![0; 512 * 16]));
    assert!(m.attach_disk(1, vec![0; 512 * 16]));
    assert!(m.attach_cdrom(None));
    let (cell, unit) = p.cd_slot().unwrap();
    for c in &mut m.g4.bus.keylargo.ata {
        for d in c.ata.drives.iter_mut().flatten() {
            (d.blocks_read, d.blocks_written) = (3, 1);
        }
    }
    m.g4.bus.keylargo.ata[cell].ata.drives[unit]
        .as_mut()
        .unwrap()
        .blocks_read = 40;
    let mac = Mac::G4(Box::new(m));
    assert_eq!(mac.disk_io(), ((6, 2), Some((40, 1))));
}
