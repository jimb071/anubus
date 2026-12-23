use crate::*;

/// A disc the Mac ejects by itself (Put Away, dragged to the Trash: the
/// drive is emptied by the Mac's eject command) leaves the
/// configuration, on a Power Mac's ATAPI drive and on any of a 68k
/// Mac's SCSI CD-ROM drives; the other discs stay.
#[test]
fn discs_the_mac_ejects_leave_the_configuration() {
    // The G4: its one ATAPI drive holds the lowest-numbered disc.
    let preset = ppc_g4::presets::preset("g4-sawtooth-500-max").unwrap();
    let mut g4 = crate::g4::G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], preset).unwrap();
    assert!(g4.attach_cdrom(Some(vec![0; 2048 * 40])));
    let mut p = config::model_profile(config::model_info("g4sawtooth").unwrap());
    p.scsi_cd.insert("3".into(), "disks/one.iso".into());
    let mut a = App::new(
        Mac::G4(Box::new(g4)),
        Media::default(),
        p,
        None,
        false,
        "software".into(),
        None,
    );
    a.notice_guest_cd_ejects();
    assert!(a.profile.scsi_cd.contains_key("3"), "the disc is in");
    let Mac::G4(m) = &mut a.mac else {
        unreachable!()
    };
    assert!(m.change_cd(None), "the Mac's ATAPI eject");
    a.notice_guest_cd_ejects();
    assert!(a.profile.scsi_cd.is_empty(), "{:?}", a.profile.scsi_cd);
    assert!(a.dirty);

    // A IIci with two SCSI CD-ROM drives.
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing IIci ROM");
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("cdeject");
    let tmp = tmp_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    for (id, name) in [(3, "a.iso"), (4, "b.iso")] {
        let path = tmp.join(name);
        std::fs::write(&path, vec![0; 2048 * 40]).unwrap();
        p.scsi_cd
            .insert(id.to_string(), path.to_string_lossy().into_owned());
    }
    let (mac, media, _) = build_machine(&p).expect("builds");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    a.notice_guest_cd_ejects();
    assert!(a.mac.cd_present(3) && a.mac.cd_present(4));
    assert!(
        a.mac.scsi_mut().eject_cdrom(4),
        "the Mac's START/STOP eject"
    );
    a.notice_guest_cd_ejects();
    assert!(a.profile.scsi_cd.contains_key("3"));
    assert!(!a.profile.scsi_cd.contains_key("4"));
    let _ = std::fs::remove_dir_all(&tmp);
}
