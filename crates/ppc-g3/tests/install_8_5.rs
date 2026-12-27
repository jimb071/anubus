//! Mac OS 8.5 installed from its CD on the Beige Power Macintosh G3, the
//! new disk started on its own, and the Mac OS 8.6 Update run on it: once on
//! an ATA disk, once on a SCSI disk of the built-in bus.
//!
//! The Installer used to stop with "Problems were encountered reading the
//! source file ...": a CD read that filled the ATA driver's DMA program
//! ended in an error, because the drive reported itself done with the last
//! byte and the channel's interrupt stayed up after its acknowledge (see
//! docs/ppc-g3.md, "Mac OS 8.5 installs").
//!
//! Needs the Beige G3 ROM (`roms/PowerPC/PowerMacG3_79D68D63.rom`), the Mac
//! OS 8.5 CD, a disk Drive Setup initialized (its ATA driver goes onto the
//! blank ATA disk), the Mac OS 8.6 Update volume and Apple's SCSI driver for
//! the disk it is put on and for the blank SCSI disk. Skipped without them
//! and in debug builds; some 70 billion instructions each. `G3_SHOT=prefix`
//! writes the picture at some points as `prefix-bus-name.ppm`.

use mac_core::sparse::{DiskStore, SparseImage};
use ppc_g3::BeigeG3;
use std::path::{Path, PathBuf};

const CD: &str = "disks/Macintosh/System Software/Installation CD/Mac_OS_8.5.iso";
const UPDATE: &str =
    "disks/Macintosh/System Software (extracted)/System 8.6 Update/Mac OS 8.6 Update.hfv";
const ATA_DISK: &str = "disks/G3_9.2.2_Sparse_2047MB_ID0.hda";
const SCSI_DRIVER: &str = "disks/apple_scsi_driver.bin";

const RETURN: u8 = 0x24;
const COMMAND: u8 = 0x37;
const Q: u8 = 0x0C;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Option<Vec<u8>> {
    mac_core::fixtures::read(root().join(path)).ok()
}

/// Where the system goes: the ATA master, or SCSI ID 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Ata,
    Scsi,
}

/// 128 MB, 100 MIPS, `image` as the hard disk. The screen is 640 by 480.
fn machine(rom: &[u8], image: &Path, on: On) -> BeigeG3 {
    let mut m = BeigeG3::new(128);
    assert!(m.load_rom(rom), "the ROM");
    let disk = SparseImage::open(image).expect("open the disk");
    match on {
        On::Ata => m.bus.attach_sparse_disk(0, 0, disk),
        On::Scsi => m.bus.scsi.attach_store(0, DiskStore::Sparse(disk)),
    }
    m.set_mips(100);
    m
}

fn wait(m: &mut BeigeG3, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

fn shot(m: &BeigeG3, on: On, name: &str) {
    let Ok(prefix) = std::env::var("G3_SHOT") else {
        return;
    };
    if let Some(f) = m.bus.ati.as_ref().and_then(|a| a.frame()) {
        let _ = std::fs::write(format!("{prefix}-{on:?}-{name}.ppm"), f.to_ppm());
    }
}

fn key(m: &mut BeigeG3, key: u8) {
    m.key_event(key, true);
    wait(m, 6);
    m.key_event(key, false);
}

fn click(m: &mut BeigeG3, x: i32, y: i32) {
    assert!(m.click_at(x, y), "the pointer at {:?}", m.pointer());
}

fn double_click(m: &mut BeigeG3, x: i32, y: i32) {
    m.point_at(x, y, 1200);
    for _ in 0..2 {
        m.mouse_button(true);
        wait(m, 4);
        m.mouse_button(false);
        wait(m, 4);
    }
}

/// Special > Shut Down in the Finder.
fn shut_down(m: &mut BeigeG3) {
    m.point_at(180, 9, 1200);
    m.mouse_button(true);
    wait(m, 60);
    m.point_at(205, 119, 1200);
    wait(m, 20);
    m.mouse_button(false);
    wait(m, 900);
    if !m.powered_off() {
        panic!("the machine did not shut down");
    }
}

/// `SysVersion` (`$15A`): the version of the System that is running.
fn system_version(m: &BeigeG3) -> u32 {
    (0..2).fold(0, |v, k| {
        v << 8 | u32::from(m.bus.peek8(0x15A + k).unwrap_or(0))
    })
}

fn written(m: &BeigeG3) -> u64 {
    let ata = m.bus.ata[0].drives[0].as_ref();
    ata.map_or(m.bus.scsi.blocks_written, |d| d.blocks_written)
}

/// Run until the disk has been quiet for half a minute; the blocks written
/// since `from`.
fn installed(m: &mut BeigeG3, from: u64) -> u64 {
    let (mut last, mut quiet) = (written(m), 0);
    for _ in 0..200 {
        wait(m, 300);
        let now = written(m);
        quiet = if now == last { quiet + 1 } else { 0 };
        last = now;
        if quiet >= 6 {
            break;
        }
    }
    last - from
}

/// The Installer's first pages (Welcome, the disk, Important Information,
/// the licence and Agree), then Start.
fn through_the_pages(m: &mut BeigeG3) {
    for pause in [400, 600, 400, 400] {
        key(m, RETURN);
        wait(m, pause);
    }
    click(m, 450, 306);
    wait(m, 600);
    key(m, RETURN);
    wait(m, 1500);
}

#[test]
fn mac_os_8_5_installs_starts_and_takes_the_8_6_update() {
    install_start_and_update(On::Ata);
}

#[test]
fn mac_os_8_5_installs_starts_and_takes_the_8_6_update_on_a_scsi_disk() {
    install_start_and_update(On::Scsi);
}

fn install_start_and_update(on: On) {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Some(cd), Some(update), Some(driver)) = (
        read("roms/PowerPC/PowerMacG3_79D68D63.rom"),
        read(CD),
        read(UPDATE),
        read(SCSI_DRIVER),
    ) else {
        return;
    };

    // A blank volume, on SCSI behind the driver the app gives its disks,
    // on ATA behind the one Drive Setup wrote on another disk.
    let dir = mac_core::fixtures::ScratchDir::new(&format!("g3-install-8-5-{on:?}"));
    let image = dir.join("disk.hda");
    if on == On::Scsi {
        mac_core::hda::create_sparse_hda(&image, &driver, 1000, true).expect("create the disk");
    } else {
        let ata_disk = mac_core::fixtures::locate(root().join(ATA_DISK));
        if !mac_core::fixtures::exists(&ata_disk) {
            return;
        }
        let head = mac_core::hda::ata_driver_head_of_file(&ata_disk).expect("the ATA driver");
        let volume =
            mac_core::hfs_write::build_empty_volume("Untitled", 1000 << 20, 0).expect("a volume");
        let disk = mac_core::hda::build_hda_on_head(&head, &volume, "Untitled").expect("a disk");
        let mut sparse = SparseImage::create(&image, disk.len() as u64).expect("create the disk");
        for (i, chunk) in (0u64..).zip(disk.chunks(1 << 20)) {
            if chunk.iter().any(|b| *b != 0) {
                sparse.write_at(i << 20, chunk).expect("write the disk");
            }
        }
        sparse.flush().expect("write the disk");
    }

    // Mac OS Install from the CD.
    let mut m = machine(&rom, &image, on);
    m.bus.attach_cdrom(1, 0, Some(cd));
    m.run(6_000_000_000);
    wait(&mut m, 3000);
    shot(&m, on, "cd");
    double_click(&mut m, 194, 150);
    wait(&mut m, 900);
    through_the_pages(&mut m);
    if on == On::Scsi {
        // The disk's driver "cannot be updated": Continue.
        click(&mut m, 452, 314);
    }
    let blocks = installed(&mut m, 0);
    shot(&m, on, "installed-8-5");
    eprintln!("{on:?}: Mac OS 8.5: {blocks} blocks written");
    // The Installer's stops came after 69,000 to 227,000 blocks.
    assert!(blocks > 300_000, "it stopped early ({blocks} blocks)");
    key(&mut m, RETURN); // Quit
    wait(&mut m, 900);
    shut_down(&mut m);
    drop(m);

    // The new disk on its own, with the update on a SCSI disk.
    let update = mac_core::hda::ensure_partitioned(&update, Some(&driver)).expect("a disk");
    let mut m = machine(&rom, &image, on);
    m.bus.scsi.attach_store(1, DiskStore::from(update));
    wait(&mut m, 10_000);
    shot(&m, on, "started-8-5");
    assert_eq!(system_version(&m), 0x0850);
    // Quit the Mac OS Setup Assistant (Command-Q, Quit).
    m.key_event(COMMAND, true);
    key(&mut m, Q);
    m.key_event(COMMAND, false);
    wait(&mut m, 600);
    key(&mut m, RETURN);
    wait(&mut m, 900);

    // Update to Mac OS 8.6, in the window that opened with the volume.
    double_click(&mut m, 200, 152);
    wait(&mut m, 900);
    through_the_pages(&mut m);
    // "... cannot take place while other applications are running".
    key(&mut m, RETURN);
    wait(&mut m, 3000);
    // The driver of the disk with the update is not its to replace, nor
    // is the SCSI disk's: a longer list, with Continue further down.
    let before = written(&m);
    click(&mut m, 452, if on == On::Scsi { 372 } else { 314 });
    let blocks = installed(&mut m, before);
    shot(&m, on, "installed-8-6");
    eprintln!("{on:?}: Mac OS 8.6 Update: {blocks} blocks written");
    assert!(blocks > 50_000, "it stopped early ({blocks} blocks)");
    key(&mut m, RETURN); // Restart
    wait(&mut m, 9000);
    shot(&m, on, "started-8-6");
    assert_eq!(system_version(&m), 0x0860);
    shut_down(&mut m);
}
