//! Mac OS X 10.2's Installer on the Power Macintosh G3 (Blue and White) and
//! the Power Mac G4 (PCI Graphics), from its first CD: through its pages,
//! a saved state restored on the way, to the point where it writes to the
//! Ultra ATA disk. A shorter stand-in for the whole install, which takes
//! over half an hour a machine (docs/ppc-g3.md, "Mac OS X 10.2 on the Blue
//! and White G3 and the G4 (PCI Graphics)"), and which three faults of the
//! emulator once stopped:
//!
//! - MESH's DBDMA channel could not run `AppleMesh`'s programs: the search
//!   of the empty SCSI bus never ended and no disk was offered;
//! - a channel's interrupt was lost within the pulse of the one before: the
//!   Ultra ATA controller's or the CD's driver waited for ever;
//! - a saved state lost the disks on the Ultra ATA controller.
//!
//! Needs the boot ROM (`G3BW_ROM`, default
//! `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom`), the Rage 128 card's
//! expansion ROM in `roms/PowerPC/expansion`, the first install CD
//! (`G3BW_OSX_CD`, default `disks/Apple Mac OS X 10.2.0 (Build
//! 6C115)/disk1.iso`) and a disk with Mac OS X 10.2 to upgrade
//! (`G3BW_OSX_HD`, default `disks/G4_OSX_10.2_Setup.hda`, sparse; a copy is
//! used). Skipped without the files and in debug builds. `G3BW_SHOT=prefix`
//! writes the card's picture at each page as `prefix-name.ppm`.

use mac_core::sparse::SparseImage;
use ppc_g3::pci::Card;
use ppc_g3::BeigeG3;
use std::path::{Path, PathBuf};

const STEP: u64 = 100_000_000;

/// A file a test needs: the one `var` names, else `default` under the
/// repository, where the fixtures are.
fn path(var: &str, default: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(default))
}

struct Files {
    rom: Vec<u8>,
    card_rom: Vec<u8>,
    cd: Vec<u8>,
    disk: PathBuf,
}

/// The files, or `None` (with a note) when the test cannot run.
fn files() -> Option<Files> {
    use mac_core::fixtures;
    if cfg!(debug_assertions) {
        fixtures::skip("debug build (run with --release)");
        return None;
    }
    let rom = path("G3BW_ROM", "roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom");
    let rom = fixtures::read(rom).ok()?;
    let dir = path("", "roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = Card::info("rage128-pci").expect("a card");
    let Some((_, card_rom)) = info.find_rom(&dir) else {
        fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
        return None;
    };
    let disk = path("G3BW_OSX_HD", "disks/G4_OSX_10.2_Setup.hda");
    if !fixtures::exists(&disk) {
        return None;
    }
    let cd = path(
        "G3BW_OSX_CD",
        "disks/Apple Mac OS X 10.2.0 (Build 6C115)/disk1.iso",
    );
    let cd = fixtures::read(cd).ok()?;
    Some(Files {
        rom,
        card_rom,
        cd,
        disk: fixtures::locate(disk),
    })
}

/// The machine with 256 MB, the Rage 128 card in the 66 MHz slot and the CD
/// in its drive, set to start from it; no hard disk.
fn machine(f: &Files, g4: bool) -> BeigeG3 {
    let mut m = if g4 {
        let mut m = BeigeG3::power_mac_g4_pci(256);
        assert!(m.load_g4_rom(&f.rom), "the boot ROM for the G4");
        m
    } else {
        let mut m = BeigeG3::blue_and_white(256);
        assert!(m.load_rom(&f.rom));
        m
    };
    let card = Card::by_name("rage128-pci").expect("the card");
    assert!(m.insert_pci_card_with_rom("J12", card, Some(f.card_rom.clone())));
    m.bus.attach_cdrom(0, 0, Some(f.cd.clone()));
    assert!(m.set_of_variables(&[("boot-device", ppc_g3::yosemite::BOOT_CD)]));
    m
}

/// The card's picture at the Installer's 800 by 600; `None` at another size.
fn picture(m: &mut BeigeG3) -> Option<Vec<u32>> {
    let mut px = Vec::new();
    m.bus.slots.sync_displays();
    match m.bus.slots.second_screen(&mut px) {
        Some(Some((800, 600))) => Some(px),
        _ => None,
    }
}

/// How many pixels of the rectangle satisfy `is` (red, green, blue).
fn count(
    px: &[u32],
    (x0, y0, x1, y1): (usize, usize, usize, usize),
    is: impl Fn([u32; 3]) -> bool,
) -> usize {
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| px[y * 800 + x]))
        .filter(|p| is([p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF]))
        .count()
}

fn dark([r, g, b]: [u32; 3]) -> bool {
    r.max(g).max(b) < 0x40
}

/// Run until `there` says so of the picture, at most `limit` steps of 100
/// million instructions, and a little longer (the page's other parts).
fn wait_for(m: &mut BeigeG3, what: &str, limit: u32, there: impl Fn(&[u32]) -> bool) {
    for step in 0..limit {
        if picture(m).is_some_and(|px| there(&px)) {
            m.run(5 * STEP);
            eprintln!("  {what} after {step} steps");
            shot(m, what);
            return;
        }
        m.run(STEP);
    }
    shot(m, what);
    panic!("no {what} in {limit} steps");
}

/// Click at a place until `there` says the picture shows what that brings (a
/// click before the page takes it is lost).
fn click_until(m: &mut BeigeG3, at: (i32, i32), what: &str, there: impl Fn(&[u32]) -> bool) {
    for tries in 1..=6 {
        assert!(
            m.click_at(at.0, at.1),
            "the pointer is at {:?}",
            m.pointer()
        );
        for _ in 0..25 {
            m.run(STEP);
            if picture(m).is_some_and(|px| there(&px)) {
                m.run(5 * STEP);
                eprintln!("  {what} (click {tries})");
                shot(m, what);
                return;
            }
        }
    }
    shot(m, what);
    panic!("no {what}");
}

/// The Installer's list of its pages has a bullet for each, blue for the
/// one it is on: the bullet in row `row` is.
fn on_page(px: &[u32], row: usize) -> bool {
    let y = 117 + 22 * row;
    count(px, (103, y - 5, 114, y + 6), |[r, _, b]| b > r + 60) > 20
}

fn shot(m: &mut BeigeG3, name: &str) {
    let (Ok(prefix), Some(px)) = (std::env::var("G3BW_SHOT"), picture(m)) else {
        return;
    };
    let mut out = b"P6 800 600 255\n".to_vec();
    out.extend(
        px.iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]),
    );
    let g = if m.is_g4() { "g4" } else { "g3" };
    let _ = std::fs::write(format!("{prefix}-{g}-{name}.ppm"), out);
}

/// Blocks read from and written to the Ultra ATA controller's first disk.
fn traffic(m: &mut BeigeG3) -> (u64, u64) {
    let c = m.bus.ultra_ata().expect("the controller");
    let d = c.channels[0].drives[0].as_ref().expect("the disk");
    (d.blocks_read, d.blocks_written)
}

const CONTINUE: (i32, i32) = (647, 462);

fn installer_reaches_the_disk(g4: bool, scratch: &str) {
    let Some(f) = files() else { return };
    let scratch = mac_core::fixtures::ScratchDir::new(scratch);
    let copy: &Path = &scratch.join("disk.hda");
    mac_core::fixtures::copy(&f.disk, copy).expect("copy the disk image");
    let attach = |m: &mut BeigeG3| {
        let disk = SparseImage::open(copy).expect("a sparse image");
        m.bus.attach_sparse_disk(ppc_g3::ULTRA_ATA_CELL, 0, disk);
    };
    let mut m = machine(&f, g4);
    attach(&mut m);
    // "Select Language" over its list.
    wait_for(&mut m, "language", 450, |px| {
        count(px, (273, 85, 398, 101), dark) > 200
    });
    // The search of the empty SCSI bus: each ID timed out once.
    assert_eq!(m.bus.mesh.timeouts, [1, 1, 1, 1, 1, 1, 1, 0]);
    click_until(&mut m, CONTINUE, "introduction", |px| on_page(px, 0));
    click_until(&mut m, CONTINUE, "read-me", |px| on_page(px, 1));

    // Saved here, and on in a new machine with the same CD and disk file
    // (whose sectors are not in the state).
    let state = m.save_state();
    drop(m);
    let mut m = machine(&f, g4);
    attach(&mut m);
    m.load_state(&state).expect("the state loads");
    drop(state);
    let before = traffic(&mut m);

    click_until(&mut m, CONTINUE, "license", |px| on_page(px, 2));
    // A sheet asks to agree: its text is dark where the page's list is
    // empty.
    let sheet = |px: &[u32]| count(px, (182, 155, 270, 169), dark) > 80;
    click_until(&mut m, CONTINUE, "sheet", sheet);
    // Agree, and the disk's icon in an otherwise white list.
    let disk = |px: &[u32]| count(px, (310, 165, 370, 235), |[r, _, _]| r < 0xC0) > 500;
    click_until(&mut m, (584, 207), "destination", |px| {
        on_page(px, 3) && disk(px)
    });
    // Continue's name goes from grey to black.
    let ready = |px: &[u32]| count(px, (615, 455, 678, 470), dark) > 60;
    click_until(&mut m, (339, 200), "chosen", ready);
    click_until(&mut m, CONTINUE, "type", |px| on_page(px, 4) && ready(px));
    // Upgrade: the packages are read from the CD and written to the disk.
    click_until(&mut m, CONTINUE, "installing", |px| on_page(px, 5));
    let mut steps = 0;
    while traffic(&mut m).1 < before.1 + WRITTEN {
        m.run(STEP);
        steps += 1;
        assert!(steps < 600, "written: {:?}", traffic(&mut m));
    }
    shot(&mut m, "writing");
    let (read, written) = traffic(&mut m);
    eprintln!("  {read} blocks read, {written} written after {steps} more steps");
}

/// Blocks the Installer must write to the disk (512 bytes each).
const WRITTEN: u64 = 20_000;

#[test]
fn mac_os_x_10_2s_installer_writes_to_the_disk_on_the_blue_and_white_g3() {
    installer_reaches_the_disk(false, "g3bw-osx-installer");
}

#[test]
fn mac_os_x_10_2s_installer_writes_to_the_disk_on_the_power_mac_g4_pci() {
    installer_reaches_the_disk(true, "g4pci-osx-installer");
}
