use crate::*;

#[test]
fn apply_changes_floppies_and_watched_cd_drives_without_a_restart() {
    let mut cur = config::model_profile(config::model_info("quadra700").unwrap());
    cur.scsi_hd = Some("boot.hda".into());
    cur.floppy1 = Some("a.dsk".into());
    cur.set_scsi_cd(3, Some("old.iso".into()));
    let hot = |id: u8| id == 3;
    // Nothing edited: nothing to do, and no restart.
    assert_eq!(live_edits(&cur, &cur, hot), Some(LiveEdits::default()));
    // A floppy out, another in, and a new disc in the watched drive.
    let mut new = cur.clone();
    new.floppy1 = None;
    new.floppy2 = Some("b.dsk".into());
    new.set_scsi_cd(3, Some("new.iso".into()));
    assert_eq!(
        live_edits(&cur, &new, hot),
        Some(LiveEdits {
            floppies: vec![(0, None), (1, Some("b.dsk".into()))],
            cds: vec![(3, Some("new.iso".into()))],
            timing: None,
            raster: None,
            radeon_3d: None,
            label: None,
            host: None,
        })
    );
    // A serial port carried to the host is the application's setting.
    let mut new = cur.clone();
    new.network.modem_link = "listen:5555".into();
    let edits = live_edits(&cur, &new, hot).expect("no restart");
    assert_eq!(
        edits.host.map(|h| h.modem_link).as_deref(),
        Some("listen:5555")
    );
    // The name and description are taken without a restart.
    let mut new = cur.clone();
    new.name = "Renamed".into();
    new.description = "For games".into();
    let edits = live_edits(&cur, &new, hot).unwrap();
    assert_eq!(
        edits.label,
        Some(("Renamed".to_string(), "For games".to_string()))
    );
    // The Voodoo2's rasteriser is switched in the running card.
    let mut new = cur.clone();
    new.slots.voodoo2_raster = "compute".into();
    let edits = live_edits(&cur, &new, hot).unwrap();
    assert_eq!(edits.raster.as_deref(), Some("compute"));
    // So is the Radeon's 3D backend.
    let mut gpu = cur.clone();
    gpu.slots.radeon_3d = "cpu".into();
    let edits = live_edits(&cur, &gpu, hot).unwrap();
    assert_eq!(edits.radeon_3d.as_deref(), Some("cpu"));
    new.ram_kb *= 2;
    assert_eq!(live_edits(&cur, &new, hot), None, "with a restart besides");
    // The disc ejected.
    let mut new = cur.clone();
    new.set_scsi_cd(3, None);
    let edits = live_edits(&cur, &new, hot).unwrap();
    assert_eq!(edits.cds, [(3, None)]);
    // A drive nobody watches, a hard disk, or more memory: a restart.
    assert_eq!(live_edits(&cur, &new, |_| false), None);
    let mut new = cur.clone();
    new.set_scsi_cd(4, Some("x.iso".into()));
    assert_eq!(live_edits(&cur, &new, hot), None);
    let mut new = cur.clone();
    new.floppy1 = None;
    new.set_scsi_disk(1, Some("data.hda".into()));
    assert_eq!(live_edits(&cur, &new, hot), None);
    let mut new = cur.clone();
    new.ram_kb *= 2;
    assert_eq!(live_edits(&cur, &new, hot), None);
    // A hard disk put where the disc was is not a disc change.
    let mut new = cur.clone();
    new.set_scsi_disk(3, Some("data.hda".into()));
    assert_eq!(live_edits(&cur, &new, hot), None);
}

#[test]
fn dropped_files_go_to_the_drive_that_fits_them() {
    let mut p = config::model_profile(config::model_info("quadra700").unwrap());
    p.scsi_hd = Some("boot.hda".into());
    let t =
        |p: &Profile, name: &str, dir: bool, len: u64| drop_target(p, Path::new(name), dir, len);
    assert_eq!(t(&p, "Shared", true, 0), DropTarget::Folder(1));
    // A disc goes in the built-in CD-ROM drive (ID 3), unless a hard
    // disk sits there.
    assert_eq!(t(&p, "game.toast", false, 600 << 20), DropTarget::Cd(3));
    let mut q = p.clone();
    q.set_scsi_disk(3, Some("data.hda".into()));
    assert_eq!(t(&q, "game.toast", false, 600 << 20), DropTarget::Cd(1));
    assert_eq!(
        t(&p, "Disk Tools.dsk", false, 800 * 1024),
        DropTarget::Floppy
    );
    assert_eq!(
        t(&p, "dc42.image", false, 1440 * 1024 + 84),
        DropTarget::Floppy
    );
    assert_eq!(t(&p, "big.img", false, 20 << 20), DropTarget::Disk(1));
    assert_eq!(t(&p, "apps.hda", false, 2048), DropTarget::Disk(1));
    // A CD drive in use takes the next disc.
    p.set_scsi_cd(4, Some("old.iso".into()));
    assert_eq!(t(&p, "new.iso", false, 1 << 20), DropTarget::Cd(4));
    // The G4: IDs 0 and 1, the ATAPI drive at 3, no floppy drive.
    let mut g4 = config::model_profile(config::model_info("g4sawtooth").unwrap());
    assert_eq!(t(&g4, "x.toast", false, 1 << 20), DropTarget::Cd(3));
    assert_eq!(t(&g4, "tiny.img", false, 1024), DropTarget::Disk(0));
    g4.scsi_hd = Some("a.hda".into());
    g4.scsi_hd2 = Some("b.hda".into());
    assert_eq!(t(&g4, "Folder", true, 0), DropTarget::NoRoom);
}

/// A StuffIt or BinHex archive dropped on the window is recognised as one
/// (`App::dropped` expands it before placing it; it used to go on a free
/// SCSI ID as a "hard disk"), and the floppy image its files make goes in
/// floppy drive 1, as an image of that size dropped would.
#[test]
fn a_dropped_archive_is_expanded_and_its_image_placed() {
    use mac_core::sit_write::{self, Entry, Method};
    let dir = mac_core::fixtures::ScratchDir::new("drop-archive");
    let mut doc = mac_core::macfile::MacFile::new(b"Read Me", *b"TEXT", *b"ttxt");
    doc.data = b"Hello from the host".to_vec();
    let sit = sit_write::write(&[Entry::File(doc)], Method::Lzw).unwrap();
    let hqx = mac_core::binhex::encode(&sit_write::as_file(sit.clone(), b"Docs.sit"));
    let sit_path = dir.path().join("Docs.sit");
    let hqx_path = dir.path().join("Docs.sit.hqx");
    std::fs::write(&sit_path, &sit).unwrap();
    std::fs::write(&hqx_path, &hqx).unwrap();
    for path in [&sit_path, &hqx_path] {
        let (name, data) = archive_file(path).expect("an archive");
        let made = mac_core::archive::to_image(&name, &data, 0).unwrap();
        assert!(made.is_floppy(), "{}", path.display());
        let p = config::model_profile(config::model_info("quadra700").unwrap());
        let image = dir.path().join(format!("{}.dsk", made.volume));
        assert_eq!(
            drop_target(&p, &image, false, made.bytes.len() as u64),
            DropTarget::Floppy
        );
    }
    // A disk image is not an archive: it is placed as it is.
    let dsk = dir.path().join("Plain.dsk");
    std::fs::write(&dsk, vec![0u8; 800 * 1024]).unwrap();
    assert!(archive_file(&dsk).is_none());
}
