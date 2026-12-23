use crate::builder::{drop_target, DropTarget};
use crate::*;
use mac_classic::Guest68k;
use mac_files::blank::{create, FloppyFormat, Kind, Spec};

fn volumes(mac: &mut Mac) -> Vec<String> {
    let Mac::Iici(m) = mac else {
        panic!("not the IIci");
    };
    m.mounted_volumes().into_iter().map(|(n, _)| n).collect()
}

/// Run until `name` is mounted (at most `frames`).
fn wait_for(mac: &mut Mac, name: &str, frames: u32) -> bool {
    for _ in 0..frames / 60 {
        for _ in 0..60 {
            mac.step_frame();
        }
        if volumes(mac).iter().any(|v| v == name) {
            return true;
        }
    }
    false
}

/// Blank floppies made as the disk manager's New Image... makes them
/// (`mac_files::blank::create`), used as a person would on a IIci
/// starting System 7.0.1 from its hard disk: the 1.44 MB `.dsk` in FD1
/// of the profile at power-on, an 800K Disk Copy `.image` in FD2, then
/// 800K and 400K `.dsk` files and a 1.44 MB `.image` put in with Insert
/// Floppy. Each one is a floppy to the window's drop check and each
/// mounts as a volume. (Such a disk has no boot blocks: in the drive at
/// power-on the ROM would eject it, so the desktop puts it in once the
/// Finder runs.)
#[test]
fn blank_floppies_from_new_image_mount_in_the_mac() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    let boot = config::resolve("disks/System_7.0.1.hda");
    if !p.rom_path().is_file() || !boot.is_file() {
        mac_core::fixtures::skip("missing IIci ROM or disks/System_7.0.1.hda");
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("blankfloppy");
    let tmp = tmp_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let make = |name: &str, kind: Kind, floppy: FloppyFormat| {
        let spec = Spec {
            name: name.into(),
            kind,
            floppy,
            driver: None,
        };
        let path = tmp.join(format!("{name}.{}", spec.extension()));
        create(&path, &spec, 1_700_000_000).unwrap();
        let len = std::fs::metadata(&path).unwrap().len();
        assert_eq!(
            drop_target(&p, &path, false, len),
            DropTarget::Floppy,
            "{name}"
        );
        let bytes = std::fs::read(&path).unwrap();
        let disk = mac_core::DiskImage::from_bytes(&bytes).unwrap();
        assert!(!disk.is_startup_disk(), "{name}: no boot blocks");
        (path, bytes)
    };
    let (hd_dsk, _) = make("HD Raw", Kind::Floppy1440, FloppyFormat::Raw);
    let (dd_image, _) = make("DD Copy", Kind::Floppy800, FloppyFormat::DiskCopy42);
    let (_, dd_dsk) = make("DD Raw", Kind::Floppy800, FloppyFormat::Raw);
    let (_, sd_dsk) = make("SD Raw", Kind::Floppy400, FloppyFormat::Raw);
    let (_, hd_image) = make("HD Copy", Kind::Floppy1440, FloppyFormat::DiskCopy42);

    p.scsi_hd = Some(boot.to_string_lossy().into_owned());
    p.floppy1 = Some(hd_dsk.to_string_lossy().into_owned());
    p.floppy2 = Some(dd_image.to_string_lossy().into_owned());
    let (mut mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert!(media.floppy[0].is_some() && media.floppy[1].is_some());
    assert!(
        wait_for(&mut mac, "HD Raw", 12_000),
        "{:?}",
        volumes(&mut mac)
    );
    assert!(
        wait_for(&mut mac, "DD Copy", 600),
        "{:?}",
        volumes(&mut mac)
    );
    assert!(mac.floppy_data(1).is_some() && mac.floppy_data(2).is_some());

    // Insert Floppy: a swap into drive 1 (the disk there goes out).
    for (bytes, name) in [
        (dd_dsk, "DD Raw"),
        (sd_dsk, "SD Raw"),
        (hd_image, "HD Copy"),
    ] {
        assert!(mac.swap_floppy(1, bytes), "{name}");
        assert!(
            wait_for(&mut mac, name, 1800),
            "{name}: {:?}",
            volumes(&mut mac)
        );
    }
    let v = volumes(&mut mac);
    assert!(!v.iter().any(|n| n == "HD Raw" || n == "DD Raw"), "{v:?}");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// F12's Eject and the Mac's own ejects keep the configuration right:
/// Eject on a disk still waiting for the Finder lets it go; a disk the
/// Mac ejects by itself frees FD1 (it used to stay in the configuration
/// with an empty drive, where Eject did nothing and the next Apply put
/// it back).
#[test]
fn ejects_free_the_drive_in_the_configuration() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    let boot = config::resolve("disks/System_7.0.1.hda");
    if !p.rom_path().is_file() || !boot.is_file() {
        mac_core::fixtures::skip("missing IIci ROM or disks/System_7.0.1.hda");
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("ejects");
    let tmp = tmp_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let disk = tmp.join("Eject Me.dsk");
    let spec = Spec {
        name: "Eject Me".into(),
        kind: Kind::Floppy800,
        floppy: FloppyFormat::Raw,
        driver: None,
    };
    create(&disk, &spec, 0).unwrap();
    let disk2 = tmp.join("Second.dsk");
    let spec2 = Spec {
        name: "Second".into(),
        ..spec.clone()
    };
    create(&disk2, &spec2, 0).unwrap();
    p.scsi_hd = Some(boot.to_string_lossy().into_owned());
    p.floppy1 = Some(disk.to_string_lossy().into_owned());
    let app = |p: &Profile| {
        let (mac, media, _) = build_machine(p).expect("builds");
        App::new(mac, media, p.clone(), None, false, "software".into(), None)
    };

    // Eject while the disk waits for the Finder.
    let mut a = app(&p);
    assert!(a.mac.floppy_held(1));
    a.notice_guest_ejects();
    assert!(a.profile.floppy1.is_some(), "a held disk is not an eject");
    a.eject_floppy(0);
    assert!(!a.mac.floppy_held(1) && a.profile.floppy1.is_none());
    assert!(!wait_for(&mut a.mac, "Eject Me", 9000), "it stayed out");

    // The Mac ejects the disk itself, from either drive.
    p.floppy2 = Some(disk2.to_string_lossy().into_owned());
    let mut a = app(&p);
    assert!(wait_for(&mut a.mac, "Second", 12_000));
    assert!(wait_for(&mut a.mac, "Eject Me", 12_000));
    a.notice_guest_ejects();
    assert!(a.profile.floppy1.is_some());
    a.mac.eject_floppy(1); // as the Finder's Put Away does
    for _ in 0..300 {
        a.mac.step_frame();
        a.notice_guest_ejects();
        a.collect_ejected();
    }
    assert!(a.mac.floppy_data(1).is_none());
    assert!(a.profile.floppy1.is_none(), "FD1 freed");
    assert!(a.media.floppy[0].is_none() && a.retiring[0].is_none());
    assert!(a.profile.floppy2.is_some(), "FD2 untouched");
    a.mac.eject_floppy(2);
    for _ in 0..300 {
        a.mac.step_frame();
        a.notice_guest_ejects();
        a.collect_ejected();
    }
    assert!(a.profile.floppy2.is_none(), "FD2 freed");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A startup floppy in FD1 still goes in at power-on and starts the
/// Mac, hard disk or not.
#[test]
fn a_startup_floppy_in_fd1_still_starts_the_mac() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    let (boot, sys) = (
        config::resolve("disks/System_7.0.1.hda"),
        config::resolve("disks/System_7.0.1.dsk"),
    );
    if !p.rom_path().is_file() || !boot.is_file() || !sys.is_file() {
        mac_core::fixtures::skip("missing IIci ROM, System_7.0.1.hda or System_7.0.1.dsk");
        return;
    }
    p.scsi_hd = Some(boot.to_string_lossy().into_owned());
    p.floppy1 = Some(sys.to_string_lossy().into_owned());
    let (mut mac, _, _) = build_machine(&p).expect("builds");
    assert!(mac.floppy_data(1).is_some(), "in the drive at power-on");
    assert!(wait_for(&mut mac, "System 7.0.1", 9000));
    // It started the Mac: the floppy's volume is the first one.
    assert_eq!(volumes(&mut mac)[0], "System 7.0.1");
}
