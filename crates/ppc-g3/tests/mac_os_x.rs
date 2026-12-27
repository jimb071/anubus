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
//! And the installed system on both: the Setup Assistant to the Finder,
//! with the film's music, the network, the volume, a saved state, a
//! restart and Shut Down (`setup_assistant_to_the_finder`). Two faults
//! those tests found: the Ethernet cell had the Beige G3's chip ID, for
//! which Mac OS X has no driver on this board, and the G4 could not set
//! its volume. Two more disks: one the slave behind the CD-ROM drive (Mac
//! OS X never looked at one there until each drive on a cable had its own
//! registers), one on the I/O chip's SCSI bus, whose data `AppleMesh` moves
//! through the cell's DBDMA channel. Both mount.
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

/// Run `million` million instructions, keeping the sound played.
fn wait(m: &mut BeigeG3, million: u64, pcm: &mut Vec<i16>) {
    for _ in 0..million.div_ceil(100) {
        m.run(STEP);
        m.drain_audio(pcm);
    }
}

/// Press and release a key (an ADB code), the Command key held around it
/// if `command`.
fn press(m: &mut BeigeG3, command: bool, code: u8) {
    let mut none = Vec::new();
    if command {
        m.key_event(0x37, true);
        wait(m, 100, &mut none);
    }
    m.key_event(code, true);
    m.run(30_000_000);
    m.key_event(code, false);
    wait(m, 200, &mut none);
    if command {
        m.key_event(0x37, false);
        wait(m, 100, &mut none);
    }
}

const COMMAND: bool = true;
const KEY_Q: u8 = 0x0C;
const KEY_K: u8 = 0x28;
const KEY_TAB: u8 = 0x30;
const KEY_RETURN: u8 = 0x24;

fn blue([r, _, b]: [u32; 3]) -> bool {
    b > r + 60
}

fn white(p: [u32; 3]) -> bool {
    p == [0xFF; 3]
}

/// The Setup Assistant's first page: a white page below its list, the blue
/// strip on the left, the title's black text.
fn welcome(px: &[u32]) -> bool {
    count(px, (200, 420, 784, 540), white) * 100 > 584 * 120 * 99
        && count(px, (0, 0, 150, 600), blue) * 10 > 150 * 600 * 8
        && count(px, (200, 25, 400, 75), dark) > 300
}

/// The Finder at 800 by 600: a light menu bar, the blue desktop at the
/// right and on the left of its window, the window's white inside.
fn finder(px: &[u32]) -> bool {
    let light = |[r, _, b]: [u32; 3]| r > 0xE0 && b > 0xE0;
    count(px, (300, 5, 301, 6), light) == 1
        && count(px, (500, 5, 501, 6), light) == 1
        && count(px, (780, 295, 790, 305), blue) == 100
        && count(px, (35, 295, 45, 305), blue) == 100
        && count(px, (395, 295, 405, 305), white) == 100
}

/// A small partitioned disk with one HFS volume, "Second".
fn second_disk(scratch: &mac_core::fixtures::ScratchDir) -> Vec<u8> {
    let folder = scratch.join("Second");
    std::fs::create_dir_all(&folder).expect("the folder");
    std::fs::write(folder.join("Read Me"), "On the second disk.").expect("its file");
    mac_core::hostpack::pack_folder_disk(&folder, &[0; 512], None, 0)
        .expect("the folder packs")
        .hda
}

/// The master directory blocks of the two extra disks' volumes, as they are
/// now: the one behind the CD-ROM drive and the one on the SCSI bus.
fn extra_volumes(m: &BeigeG3) -> [Vec<u8>; 2] {
    let slave = m.bus.ata[0].drives[1].as_ref();
    let images = [
        slave.and_then(|d| d.image.as_deref()),
        m.bus.scsi.disk_at(SCSI_ID),
    ];
    images.map(|image| {
        let image = image.expect("the disk").to_vec();
        let part = mac_core::partition::volumes(&image)
            .into_iter()
            .find(|p| p.kind == "Apple_HFS")
            .expect("its volume");
        let at = part.start as usize + 1024;
        image[at..at + 512].to_vec()
    })
}

const SCSI_ID: u8 = 2;

/// The volume was unmounted cleanly: the bit a system clears while it has
/// the volume mounted.
fn clean(mdb: &[u8]) -> bool {
    assert_eq!(&mdb[..2], b"BD", "an HFS volume");
    mdb[10] & 1 != 0
}

/// The installed system's Setup Assistant to the Finder, with what the
/// Installer's test leaves open on these boards: the Assistant's music
/// through the Screamer, an address from DHCP and a request to a server on
/// the host over BMac's Ethernet, a state restored at the Finder, a restart
/// from the Apple menu, and a shut-down that unmounts the disk and powers
/// the Mac off.
fn setup_assistant_to_the_finder(g4: bool, scratch: &str) {
    let Some(f) = files() else { return };
    let scratch = mac_core::fixtures::ScratchDir::new(scratch);
    let copy: &Path = &scratch.join("disk.hda");
    mac_core::fixtures::copy(&f.disk, copy).expect("copy the disk image");
    let second = second_disk(&scratch);
    let build = || {
        let mut m = machine(&f, g4);
        // Fewer instructions a second of the devices' time, as the
        // Sawtooth's tests have it: the film is that much shorter to run.
        m.bus.mips = 100;
        m.bus.attach_cdrom(0, 0, None);
        m.bus.attach_disk(0, 1, second.clone());
        m.bus.scsi.attach_disk(SCSI_ID, second.clone());
        let disk = SparseImage::open(copy).expect("a sparse image");
        m.bus.attach_sparse_disk(ppc_g3::ULTRA_ATA_CELL, 0, disk);
        let mut nat = mac_devices::slirp::Nat::new();
        nat.host_only = true;
        m.nat = Some(nat);
        m
    };
    let mut m = build();
    assert!(extra_volumes(&m).iter().all(|v| clean(v)), "as made");
    assert!(m.set_of_variables(&[("boot-device", ppc_g3::yosemite::BOOT_MASTER)]));
    let mut pcm = Vec::new();
    // Past the chime; the Assistant opens with a film and its music.
    wait(&mut m, 5000, &mut pcm);
    pcm.clear();
    let mut steps = 0;
    while !picture(&mut m).is_some_and(|px| welcome(&px)) {
        wait(&mut m, 500, &mut pcm);
        steps += 1;
        assert!(steps < 160, "no Setup Assistant");
    }
    eprintln!(
        "  welcome after {steps} x 500 million, {} frames heard",
        pcm.len() / 2
    );
    wait(&mut m, 500, &mut pcm);
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    eprintln!("  the Assistant's sound: peak {peak}");
    assert!(peak > 5_000, "the film was silent: peak {peak}");

    let page: (i32, i32) = (706, 562); // Continue
    let click = |m: &mut BeigeG3, at: (i32, i32), then: u64, what: &str| {
        assert!(m.click_at(at.0, at.1), "{what}: {:?}", m.pointer());
        wait(m, then, &mut Vec::new());
        shot(m, what);
    };
    click(&mut m, page, 4000, "keyboard");
    click(&mut m, page, 4000, "registration");
    m.type_text("Test");
    wait(&mut m, 300, &mut pcm);
    click(&mut m, page, 4000, "unfilled");
    click(&mut m, (549, 107), 1500, "registration-again");
    press(&mut m, COMMAND, KEY_Q);
    wait(&mut m, 3000, &mut pcm);
    click(&mut m, (317, 248), 4000, "account");
    m.type_text("mac");
    wait(&mut m, 200, &mut pcm);
    press(&mut m, false, KEY_TAB);
    m.type_text("mac");
    wait(&mut m, 300, &mut pcm);
    click(&mut m, page, 5000, "after-account");
    click(&mut m, page, 4000, "date");
    click(&mut m, page, 4000, "done");
    click(&mut m, (472, 325), 100, "leaving");
    wait_for(&mut m, "finder", 300, finder);
    let stats = m.nat.as_ref().unwrap().stats.clone();
    assert!(stats.dhcp_acks >= 1, "no address from DHCP: {stats:?}");
    let slave = m.bus.ata[0].drives[1].as_ref().expect("the second disk");
    eprintln!(
        "  the slave: {} blocks read, {} written; the SCSI disk: {} and {}, {} descriptors",
        slave.blocks_read,
        slave.blocks_written,
        m.bus.scsi.blocks_read,
        m.bus.scsi.blocks_written,
        m.bus.mesh_dma.descriptors
    );
    let mounted = extra_volumes(&m).map(|v| !clean(&v));
    assert_eq!(mounted, [true; 2], "the ATA and the SCSI disk");

    // The volume the driver set is in the codec (on the G4 the driver
    // found no outputs, and the volume stayed as it was at power-on).
    let gain = m.bus.screamer.gain();
    assert!(gain[0] < 32_768, "the volume was never set: {gain:?}");

    // The Finder, saved and on in a new machine with the disk as it is.
    let state = m.save_state();
    drop(m);
    let mut m = build();
    m.load_state(&state).expect("the state loads");
    drop(state);
    assert!(picture(&mut m).is_some_and(|px| finder(&px)));
    let mounted = extra_volumes(&m).map(|v| !clean(&v));
    assert_eq!(mounted, [true; 2], "after the state");

    // Connect to Server, with a server on the host: it asks for the
    // address it was given.
    let stats = m.nat.as_ref().unwrap().stats.clone();
    assert_eq!(stats.tcp_connections, 0);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    press(&mut m, COMMAND, KEY_K);
    wait(&mut m, 2000, &mut pcm);
    for c in format!("http://10.0.2.2:{port}/").chars() {
        m.type_text(&c.to_string());
        m.run(STEP / 2);
    }
    shot(&mut m, "connect");
    press(&mut m, false, KEY_RETURN);
    let mut asked = None;
    for _ in 0..200 {
        m.run(STEP);
        if let Ok((s, _)) = listener.accept() {
            asked = Some(s);
            break;
        }
    }
    shot(&mut m, "asked");
    let stats = m.nat.as_ref().unwrap().stats.clone();
    let mut asked = asked.unwrap_or_else(|| panic!("no connection from the Mac: {stats:?}"));
    asked.set_nonblocking(true).unwrap();
    let mut got = Vec::new();
    for _ in 0..100 {
        m.run(STEP / 2);
        let mut buf = [0u8; 2048];
        if let Ok(n) = std::io::Read::read(&mut asked, &mut buf) {
            got.extend_from_slice(&buf[..n]);
        }
        if got.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let line = String::from_utf8_lossy(&got)
        .lines()
        .next()
        .map(String::from);
    eprintln!("  the Finder's request: {line:?}; {stats:?}");
    assert!(
        line.as_deref().is_some_and(|l| l.contains(" HTTP/1.")),
        "{line:?}"
    );
    // Refused: the Finder shows an alert, Return ends it.
    let _ = std::io::Write::write_all(
        &mut asked,
        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    drop((asked, listener));
    wait(&mut m, 2500, &mut pcm);
    shot(&mut m, "refused");
    press(&mut m, false, KEY_RETURN);
    wait(&mut m, 1000, &mut pcm);

    // Apple menu > Restart..., to the Finder again, then Shut Down....
    let menu = |m: &mut BeigeG3, y: i32, what: &str| {
        click(m, (27, 11), 800, "apple-menu");
        click(m, (70, y), 2000, what);
        press(m, false, KEY_RETURN);
    };
    menu(&mut m, 235, "restart");
    wait_for(&mut m, "gone", 150, |px| !finder(px));
    let at = m.bus.frames;
    wait_for(&mut m, "finder-again", 500, finder);
    eprintln!(
        "  the Finder {} frames after the restart",
        m.bus.frames - at
    );
    let gone = m.nat.as_ref().unwrap().stats.dhcp_acks;
    assert!(gone >= 1, "no address after the restart");
    menu(&mut m, 254, "shut-down");
    let mut steps = 0;
    while !m.powered_off() {
        m.run(STEP);
        steps += 1;
        assert!(steps < 200, "no power-off");
    }
    let mounted = extra_volumes(&m).map(|v| !clean(&v));
    assert_eq!(mounted, [false; 2], "after Shut Down");
    drop(m);
    let disk = mac_core::hfs_read::open_file(copy).expect("the disk opens");
    let v = mac_core::hfs_read::Volume::open(&*disk).expect("its volume");
    assert!(v.info.attributes & 1 << 8 != 0, "not unmounted cleanly");
}

#[test]
fn mac_os_x_10_2_sets_up_to_the_finder_on_the_blue_and_white_g3() {
    setup_assistant_to_the_finder(false, "g3bw-osx-finder");
}

#[test]
fn mac_os_x_10_2_sets_up_to_the_finder_on_the_power_mac_g4_pci() {
    setup_assistant_to_the_finder(true, "g4pci-osx-finder");
}
