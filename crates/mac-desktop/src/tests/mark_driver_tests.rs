use super::g3_tests::{g3_profile, g3_volumes, volume_queue};
use crate::*;

/// A copy in `dir` of the 20 MB SCSI disk an early Anubus made
/// (`20MB_Test.hda`), whose driver partition has no mark. It holds System
/// 7.0.1, too old for the machines here, so each is told to start from its
/// own disk.
fn old_disk(dir: &mac_core::fixtures::ScratchDir) -> Option<PathBuf> {
    let src = config::resolve("disks/20MB_Test.hda");
    if !mac_core::fixtures::exists(&src) {
        return None;
    }
    let to = dir.join("old.hda");
    mac_core::fixtures::copy(mac_core::fixtures::locate(&src), &to).expect("copy the disk");
    Some(to)
}

/// `mac-disk-manager mark-driver` on the image: what it reports.
fn mark(image: &std::path::Path, check: bool) -> String {
    use mac_disk_manager::marktool::{run, Request};
    let image = image.to_path_buf();
    run(&Request { image, check }).expect("the tool runs")
}

/// Run to the Finder and ten seconds on.
fn to_the_finder(mac: &mut Mac) {
    let mut frames = 0;
    while !mac.finder_running() {
        mac.step_frame();
        frames += 1;
        assert!(frames < 12_000, "no Finder");
    }
    for _ in 0..600 {
        mac.step_frame();
    }
    assert!(mac.fault().is_none());
}

/// The old disk beside the start-up disk, before and after the repair: the
/// Mac mounts it only once it has the mark, and what the Mac leaves on it
/// is a whole volume. `start` starts the machine with the image and gives
/// the mounted volumes and the image's bytes at the end.
fn mounts_once_marked(
    dir: &mac_core::fixtures::ScratchDir,
    image: &std::path::Path,
    start: impl Fn() -> (Vec<String>, Vec<u8>),
) {
    let name = {
        let bytes = std::fs::read(image).unwrap();
        mac_core::hfs_read::Volume::open(&bytes)
            .expect("the image's volume")
            .name
            .clone()
    };
    assert!(mark(image, true).contains("not marked"));
    let (volumes, _) = start();
    assert_eq!(volumes.len(), 1, "unmarked: {volumes:?}");
    assert_ne!(volumes[0], name);

    let report = mark(image, false);
    assert!(report.contains("mark written"), "{report}");
    assert!(dir.join("old.hda.bak").is_file());
    let (volumes, after) = start();
    assert_eq!(volumes.len(), 2, "marked: {volumes:?}");
    assert_eq!(volumes[1], name);
    let v = mac_core::hfs_read::Volume::open(&after).expect("still a volume");
    assert_eq!(v.name, name);
    eprintln!("mounted: {volumes:?}");
}

/// The Power Macintosh 8500 under System 7.5.3, the disk at ID 1 of the
/// internal bus.
#[test]
fn a_repaired_disk_mounts_beside_the_8500s_start_up_disk() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = crate::defaults::default_profile("pm8500", &Default::default()).unwrap();
    let hfv = config::resolve("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv");
    let driver = config::resolve("disks/apple_scsi_driver.bin");
    if [&p.rom_path(), &hfv, &driver]
        .iter()
        .any(|f| !mac_core::fixtures::exists(f))
    {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("pm8500-marked");
    let Some(image) = old_disk(&dir) else { return };
    let text = |f: PathBuf| Some(f.to_string_lossy().into_owned());
    let system = dir.join("system.hfv");
    p.rom = text(mac_core::fixtures::locate(p.rom_path()));
    p.scsi_driver = text(mac_core::fixtures::locate(&driver));
    p.scsi_hd = text(system.clone());
    p.set_scsi_disk(1, text(image.clone()));
    p.startup_scsi_id = Some(0);
    mounts_once_marked(&dir, &image, || {
        mac_core::fixtures::copy(&hfv, &system).unwrap();
        let (mut mac, _, warn) = build_machine(&p).expect("builds");
        assert!(warn.is_empty(), "{warn:?}");
        to_the_finder(&mut mac);
        let Mac::Tnt(m) = &mac else {
            panic!("not the 8500");
        };
        let ram = &m.pm.bus.ram;
        let volumes = volume_queue(|a| ram.get(a as usize).copied().unwrap_or(0));
        (volumes, mac.hd_data(1).expect("ID 1").to_vec())
    });
}

/// The Beige G3 under Mac OS 9.2.2 on its ATA disk, the disk at SCSI ID 5.
#[test]
fn a_repaired_disk_mounts_on_the_beige_g3s_scsi_bus() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = g3_profile();
    let ata = config::resolve("disks/G3_9.2.2_Sparse_2047MB_ID0.hda");
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing Power Macintosh G3 ROM");
        return;
    }
    if !mac_core::fixtures::exists(&ata) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g3-marked");
    let Some(image) = old_disk(&dir) else { return };
    let system = dir.join("ata.hda");
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.boot_device = "hd".into();
    p.set_scsi_disk(5, Some(image.to_string_lossy().into_owned()));
    mounts_once_marked(&dir, &image, || {
        mac_core::fixtures::copy(mac_core::fixtures::locate(&ata), &system).unwrap();
        let (mut mac, _, warn) = build_machine(&p).expect("builds");
        assert!(warn.is_empty(), "{warn:?}");
        to_the_finder(&mut mac);
        let volumes = g3_volumes(&mut mac);
        (volumes, mac.hd_data(5).expect("ID 5").to_vec())
    });
}
