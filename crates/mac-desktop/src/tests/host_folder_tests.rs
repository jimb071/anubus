use crate::*;
use mac_classic::Guest68k;

/// `clock::ClockSync` on a IIci at the Finder: the clock chip and the
/// Mac OS's `Time` run ahead of a host that stands still (as at 2x)
/// and are brought back together; a pause is caught up; a date the
/// user set in the Mac is kept. Skipped without the ROM and disk, and
/// in debug builds.
#[test]
fn the_guest_clock_is_kept_with_the_hosts_at_any_speed() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    let disk = config::resolve("disks/System_7.0.1.hda");
    if !p.rom_path().is_file() || !disk.is_file() {
        mac_core::fixtures::skip("missing IIci ROM or disks/System_7.0.1.hda");
        return;
    }
    // A copy: the Mac writes to its start-up disk.
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("clocksync");
    let tmp = tmp_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let copy = tmp.join("System_7.0.1.hda");
    mac_core::fixtures::copy(&disk, &copy).unwrap();
    p.scsi_hd = Some(copy.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut frames = 0;
    loop {
        for _ in 0..60 {
            mac.step_frame();
        }
        frames += 60;
        let Mac::Iici(m) = &mut mac else {
            panic!("not the IIci");
        };
        if m.mounted_volumes().iter().any(|(n, _)| n == "Syatem 7.0.1") {
            break;
        }
        assert!(frames < 9000, "the Mac did not start");
    }
    let time = |mac: &mut Mac| i64::from(mac.low_time().unwrap());
    let chip = |mac: &Mac| i64::from(mac.clock());
    assert!(
        (time(&mut mac) - chip(&mac)).abs() <= 1,
        "the Mac OS counts with the chip: {} {}",
        time(&mut mac),
        chip(&mac)
    );
    let host = chip(&mac);
    let mut sync = crate::clock::ClockSync::default();
    assert_eq!(sync.check(&mut mac, host), None);
    // Ten seconds of the Mac's time in five of the host's.
    for _ in 0..600 {
        mac.step_frame();
    }
    let moved = sync.check(&mut mac, host + 5).expect("pulled back");
    assert!((-6..=-4).contains(&moved), "{moved}");
    assert_eq!(chip(&mac), host + 5);
    assert!(
        (time(&mut mac) - (host + 5)).abs() <= 1,
        "Time {}",
        time(&mut mac)
    );
    // A minute's pause: caught up.
    assert_eq!(sync.check(&mut mac, host + 65), Some(60));
    assert!((time(&mut mac) - (host + 65)).abs() <= 1);
    // The user sets the clock an hour on: kept from then on.
    let set = chip(&mac) + 3600;
    mac.set_clock(set as u32);
    for _ in 0..60 {
        mac.step_frame();
    }
    assert_eq!(sync.check(&mut mac, host + 66), None);
    assert!((chip(&mac) - (host + 66 + 3600)).abs() <= 1);
    drop(mac);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A flat boot disk converted to a sparse image (`sparse::convert_raw`,
/// the Disk Manager's Convert to Sparse...) starts the IIci the same
/// way, used in place rather than read into memory. The flat disk is
/// only read. Skipped without the ROM and disk, and in debug builds.
#[test]
fn a_converted_sparse_boot_disk_starts_the_mac() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    let flat = config::resolve("disks/System_7.0.1.hda");
    if !p.rom_path().is_file() || !flat.is_file() {
        mac_core::fixtures::skip("missing IIci ROM or disks/System_7.0.1.hda");
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("sparseboot");
    let tmp = tmp_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let image = tmp.join("System_7.0.1.sparse.hda");
    let before = std::fs::read(&flat).unwrap();
    let c = mac_core::sparse::convert_raw(&flat, &image, false, &mut |_, _| true).unwrap();
    assert_eq!(c.size, before.len() as u64);
    assert!(mac_core::sparse::same_as_raw(&flat, &image).unwrap());
    p.scsi_hd = Some(image.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert!(
        mac.hd_data(0).is_none(),
        "used in place, not read into memory"
    );
    let mut frames = 0;
    // The disk's volume name, spelled so.
    let mounted = loop {
        for _ in 0..60 {
            mac.step_frame();
        }
        frames += 60;
        let Mac::Iici(m) = &mut mac else {
            panic!("not the IIci");
        };
        if m.mounted_volumes().iter().any(|(n, _)| n == "Syatem 7.0.1") {
            break true;
        }
        if frames > 9000 {
            break false;
        }
    };
    assert!(mounted, "the Mac started from the sparse disk");
    drop(mac);
    assert_eq!(
        std::fs::read(&flat).unwrap(),
        before,
        "the flat disk untouched"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A host folder at SCSI ID 1 of a IIci booting System 7.0.1 from ID
/// 0: packed when the machine is built, mounted by the Mac as a volume
/// named after the folder, and copied back without stray files once
/// the Mac has written its housekeeping (Desktop DB) to it. Skipped
/// without the ROM and disk, and in debug builds.
#[test]
fn a_host_folder_mounts_in_the_mac_and_syncs_back_clean() {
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
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("hostfolder");
    let tmp = tmp_scratch.path().to_path_buf();
    let folder = tmp.join("Shared Stuff");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(folder.join("Sub")).unwrap();
    std::fs::write(folder.join("hello.txt"), b"Hello, Mac.\r").unwrap();
    std::fs::write(folder.join("Sub").join("data.bin.txt"), vec![7u8; 5000]).unwrap();
    p.scsi_hd = Some(boot.to_string_lossy().into_owned());
    let image = tmp.join("Shared_ID1.hda");
    p.set_scsi_disk(1, Some(image.to_string_lossy().into_owned()));
    p.host_folders
        .insert("1".into(), folder.to_string_lossy().into_owned());
    let (mut mac, mut media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert_eq!(media.folders.len(), 1);
    assert!(image.is_file(), "the folder was packed into its image");
    assert!(packcache::record_path(&image).is_file(), "and recorded");
    assert!(!media.folders[0].since.is_empty(), "the catalog as packed");
    let mut frames = 0;
    let mounted = loop {
        for _ in 0..60 {
            mac.step_frame();
        }
        frames += 60;
        let Mac::Iici(m) = &mut mac else {
            panic!("not the IIci");
        };
        if m.mounted_volumes().iter().any(|(n, _)| n == "Shared Stuff") {
            break true;
        }
        if frames > 9000 {
            break false;
        }
    };
    assert!(mounted, "the Mac mounted the folder's volume");
    // Let the Finder settle and write its files to the volume.
    for _ in 0..600 {
        mac.step_frame();
    }
    let r = sync_folder_disks(&mac, &mut media.folders);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(
        r.written, 0,
        "nothing the user changed, nothing copied back"
    );
    assert!(r.trashed.is_empty() && r.kept.is_empty(), "nothing deleted");
    // The image is sparse and used in place, so the Mac's writes are
    // already in the file; the app records it (`flush_hd`) and the next
    // build uses it as it is, the Mac's housekeeping included, instead
    // of packing the folder again.
    assert!(mac.hd_data(1).is_none(), "not read into memory");
    assert!(mac_core::sparse::is_sparse_file(&image));
    assert!(
        media.hd.iter().all(|(id, _)| *id != 1),
        "nothing to write back"
    );
    let f = &media.folders[0];
    assert!(f.listing.is_some(), "only the sync changed the folder");
    packcache::save(&f.image, &crate::builder::folder_state(f));
    let written_back = std::fs::read(&image).unwrap();
    let (again, media2, warn) = build_machine(&p).expect("builds again");
    assert!(warn.is_empty(), "{warn:?}");
    assert_eq!(
        std::fs::read(&image).unwrap(),
        written_back,
        "not packed again"
    );
    assert_eq!(media2.folders[0].map, media.folders[0].map);
    drop(again);
    // A file changed on the host: packed again, the Mac's files gone.
    std::fs::write(folder.join("hello.txt"), b"Hello again.\r").unwrap();
    let (_again, _, warn) = build_machine(&p).expect("builds a third time");
    assert!(warn.is_empty(), "{warn:?}");
    // Replaced while the running machine still has it open, as when the
    // app builds the next machine before dropping the last.
    assert_ne!(std::fs::read(&image).unwrap(), written_back, "packed again");
    drop(mac);
    std::fs::write(folder.join("hello.txt"), b"Hello, Mac.\r").unwrap();
    assert_eq!(
        std::fs::read(folder.join("hello.txt")).unwrap(),
        b"Hello, Mac.\r"
    );
    let names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names.len(),
        2,
        "no housekeeping files on the host: {names:?}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The app does not wait for a host folder to be packed: the rebuild
/// comes back at once with a stand-in machine that does not run and a
/// pack under way, and the machine is built with its folder disk when
/// the worker is done. Built again, the folder's image is ready (no
/// pack). A pack under way stops when another configuration is
/// started, and its image is left as it was. Needs the IIci ROM and
/// the Apple SCSI driver (no disk; the Mac is not started).
#[test]
fn a_host_folder_is_packed_while_the_app_runs() {
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    if !p.rom_path().is_file() || !p.driver_path().is_file() {
        mac_core::fixtures::skip("missing IIci ROM or the Apple SCSI driver");
        return;
    }
    p.ram_kb = 8192;
    let (mac, media, _) = build_machine(&p).expect("builds");
    let mut a = App::new(mac, media, p.clone(), None, false, "software".into(), None);
    let tmp = mac_core::fixtures::ScratchDir::new("packing-app");
    let folder = tmp.join("Shared Stuff");
    std::fs::create_dir_all(&folder).unwrap();
    for i in 0..30 {
        std::fs::write(folder.join(format!("file {i}.txt")), vec![i as u8; 100_000]).unwrap();
    }
    let image = tmp.join("Shared_ID1.hda");
    let mut q = p.clone();
    q.set_scsi_disk(1, Some(image.to_string_lossy().into_owned()));
    q.host_folders
        .insert("1".into(), folder.to_string_lossy().into_owned());
    let t = std::time::Instant::now();
    assert!(a.rebuild(q.clone(), true));
    assert!(a.pack.is_some(), "packing on the worker");
    assert_eq!(a.stopped.as_deref(), Some(PACK_TEXT), "the stand-in waits");
    assert!(a.media.folders.is_empty() && a.profile == q);
    assert!(a.title().contains('%'), "{}", a.title());
    let mut polls = 0;
    while a.pack.is_some() {
        a.poll_pack();
        polls += 1;
        assert!(t.elapsed().as_secs() < 120, "the pack did not finish");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(polls > 1, "the app ran while the folder was packed");
    assert!(a.stopped.is_none(), "started: {:?}", a.stopped);
    assert_eq!(a.media.folders.len(), 1);
    assert_eq!(a.media.folders[0].map.len(), 30);
    assert!(packcache::record_path(&image).is_file());
    assert!(a.notices.borrow().is_empty(), "{:?}", a.notices.borrow());
    // Built again (Cold Reboot): the image is used as it is.
    assert!(a.rebuild(q.clone(), true));
    assert!(a.pack.is_none(), "nothing to pack");
    assert_eq!(a.media.folders.len(), 1);
    // A change on the host, then another configuration before the
    // pack is done: it stops, and the image is as it was.
    let before = std::fs::read(&image).unwrap();
    std::fs::write(folder.join("new.txt"), vec![9u8; 40 << 20]).unwrap();
    assert!(a.rebuild(q.clone(), true));
    assert!(a.pack.is_some());
    assert!(a.rebuild(p.clone(), true), "another configuration");
    assert!(a.pack.is_none() && a.stopped.is_none());
    assert!(a.media.folders.is_empty());
    // (The worker stops at its next file or megabyte; give it time.)
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(std::fs::read(&image).unwrap(), before, "left as it was");
    drop(a);
}
