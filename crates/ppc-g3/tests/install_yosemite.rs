//! Mac OS 9.2.2 installed from its CD on the Power Macintosh G3 (Blue and
//! White) and on the Power Mac G4 (PCI Graphics), the way a user does it:
//! the machine starts from the CD with a blank hard disk on the Ultra ATA
//! controller, Drive Setup initializes the disk, Mac OS Install installs
//! onto it, and the machine is shut down from the Finder. Without the CD
//! it then starts from the new disk twice, the second time with the NVRAM
//! and parameter RAM the first left. Open Firmware variables are never
//! set: the firmware finds the CD and later the disk by itself.
//!
//! Needs the boot ROM (`G3BW_ROM`, default
//! `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom`), the Rage 128 card's
//! expansion ROM in `roms/PowerPC/expansion` and the Mac OS 9.2.2 CD
//! (`G3BW_MACOS922_CD`, default
//! `disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso`).
//! Skipped without the files and in debug builds; about 160 billion
//! instructions a machine. `G3BW_SHOT=prefix` writes the card's picture
//! at some points as `prefix-name.ppm`.

use mac_core::sparse::SparseImage;
use ppc_g3::pci::Card;
use ppc_g3::BeigeG3;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A file a test needs: the one `var` names, else `default` under the
/// repository. `None` (with a note) without it.
fn file(var: &str, default: &str) -> Option<Vec<u8>> {
    let path = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join(default));
    mac_core::fixtures::read(path).ok()
}

/// The boot ROM, the Rage 128 card's expansion ROM and the CD, or `None`
/// (with a note) when the test cannot run.
fn files() -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let rom = file("G3BW_ROM", "roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom")?;
    let dir = root().join("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = Card::info("rage128-pci").expect("a card");
    let Some((_, card_rom)) = info.find_rom(&dir) else {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
        return None;
    };
    let cd = file(
        "G3BW_MACOS922_CD",
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    )?;
    Some((rom, card_rom, cd))
}

/// The machine with 128 MB, the Rage 128 card in the 66 MHz slot on a
/// monitor without DDC (the Mac OS then stays at 640 by 480, where these
/// tests click) and `disk` as the Ultra ATA controller's master.
fn machine(g4: bool, rom: &[u8], card_rom: &[u8], disk: SparseImage) -> BeigeG3 {
    let mut m = if g4 {
        let mut m = BeigeG3::power_mac_g4_pci(128);
        assert!(m.load_g4_rom(rom), "the boot ROM for the G4");
        m
    } else {
        let mut m = BeigeG3::blue_and_white(128);
        assert!(m.load_rom(rom), "the boot ROM");
        m
    };
    let card = Card::by_name("rage128-pci").expect("the card");
    assert!(m.insert_pci_card_with_rom("J12", card, Some(card_rom.to_vec())));
    if let Some(Card::Rage128(r)) = m.pci_card("J12") {
        r.chip.ddc.image.clear();
    }
    m.bus.attach_sparse_disk(ppc_g3::ULTRA_ATA_CELL, 0, disk);
    m
}

/// The display card's picture.
fn picture(m: &mut BeigeG3) -> Option<(u32, u32, Vec<u32>)> {
    let mut px = Vec::new();
    m.bus.slots.sync_displays();
    match m.bus.slots.second_screen(&mut px) {
        Some(Some((w, h))) => Some((w, h, px)),
        _ => None,
    }
}

/// `G3BW_SHOT=prefix` writes the card's picture to `prefix-name.ppm`.
fn shot(m: &mut BeigeG3, name: &str) {
    let Ok(prefix) = std::env::var("G3BW_SHOT") else {
        return;
    };
    if let Some((w, h, px)) = picture(m) {
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for p in &px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        let _ = std::fs::write(format!("{prefix}-{name}.ppm"), out);
    }
}

/// How many pixels of the rectangle are dark (text).
fn dark(w: u32, px: &[u32], (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| px[(y * w + x) as usize] & 0xFF_FFFF < 0x30_3030)
        .count()
}

/// The menu bar: light grey across row 2 and the black rule under it on
/// row 19.
fn menu_bar(m: &mut BeigeG3) -> bool {
    let Some((w, _, px)) = picture(m) else {
        return false;
    };
    let row = |y: u32| &px[(y * w) as usize..((y + 1) * w) as usize];
    let light = |p: u32| (0..3).all(|k| (p >> (8 * k)) & 0xFF > 0xA0);
    row(19)
        .iter()
        .filter(|&&p| p & 0xFF_FFFF < 0x30_3030)
        .count()
        > (w as usize) * 95 / 100
        && row(2).iter().filter(|&&p| light(p)).count() > (w as usize) * 80 / 100
}

/// The Finder is in front: its menu bar has the title "Special" (the
/// Mac OS Setup Assistant's ends at "Help", left of it).
fn finder_in_front(m: &mut BeigeG3) -> bool {
    picture(m).is_some_and(|(w, _, px)| dark(w, &px, (222, 4, 270, 16)) > 20)
}

fn wait(m: &mut BeigeG3, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// From power-on to the desktop with its menu titles drawn, and ten
/// seconds more; the steps of 250 million instructions to the menu bar.
fn to_desktop(m: &mut BeigeG3) -> u32 {
    let reached = (1..=200u32).find(|_| {
        m.run(250_000_000);
        menu_bar(m)
    });
    let Some(reached) = reached else {
        shot(m, "no-menu-bar");
        panic!("no menu bar after 50 billion instructions");
    };
    for _ in 0..200 {
        wait(m, 60);
        if picture(m).is_some_and(|(w, _, px)| dark(w, &px, (40, 4, 70, 16)) > 20) {
            wait(m, 600);
            return reached;
        }
    }
    shot(m, "no-menus");
    panic!("the menu bar stayed empty");
}

/// Press and release `key` (an ADB key code).
fn key(m: &mut BeigeG3, key: u8) {
    m.key_event(key, true);
    wait(m, 6);
    m.key_event(key, false);
    wait(m, 6);
}

const RETURN: u8 = 0x24;

/// Press `key` with Command held.
fn command_key(m: &mut BeigeG3, k: u8) {
    m.key_event(0x37, true);
    wait(m, 6);
    key(m, k);
    m.key_event(0x37, false);
    wait(m, 6);
}

/// In the Finder: type an icon's name to select it, and open it
/// (Command-O).
fn open_by_name(m: &mut BeigeG3, name: &str) {
    for c in name.chars() {
        m.type_text(&c.to_string());
        wait(m, 10);
    }
    wait(m, 60);
    command_key(m, 0x1F);
}

fn click(m: &mut BeigeG3, x: i32, y: i32) {
    assert!(m.click_at(x, y), "the pointer at {:?}", m.pointer());
}

/// A long word of the Mac OS's memory, read through the processor's
/// address translation once data translation is on (inside the nanokernel
/// the same addresses are physical ones).
fn long(m: &mut BeigeG3, ea: u32) -> u32 {
    for _ in 0..1_000_000 {
        if m.cpu.msr & 0x10 != 0 {
            break;
        }
        m.run(100);
    }
    let m = &*m;
    let byte = |ea: u32| -> u32 {
        m.cpu
            .translate_peek(ea, ppc_core::Access::Read, |pa| {
                (0..4).fold(0, |v, k| {
                    v << 8 | u32::from(m.bus.peek8(pa + k).unwrap_or(0))
                })
            })
            .and_then(|pa| m.bus.peek8(pa))
            .map_or(0, u32::from)
    };
    (0..4).fold(0u32, |v, k| v << 8 | byte(ea + k))
}

/// The volumes the File Manager has mounted: the names in its volume
/// control block queue (`VCBQHdr` at `$356`, the head at `$358`; a VCB's
/// name is a Pascal string at offset 44).
fn volumes(m: &mut BeigeG3) -> Vec<String> {
    let mut out = Vec::new();
    let mut vcb = long(m, 0x358);
    while vcb != 0 && out.len() < 16 {
        let len = (long(m, vcb + 44) >> 24).min(27);
        let name: Vec<u8> = (0..len)
            .map(|k| (long(m, vcb + 45 + k) >> 24) as u8)
            .collect();
        out.push(mac_core::hfs_read::mac_roman(&name));
        vcb = long(m, vcb);
    }
    out
}

/// The Mac OS's `Ticks` (`$16A`): sixtieths of a second since it started.
fn ticks(m: &mut BeigeG3) -> u32 {
    long(m, 0x16A)
}

/// The hard disk: the Ultra ATA controller's master.
fn disk(m: &BeigeG3) -> &ppc_g3::ata::Drive {
    let bus = m.bus.ata_bus(ppc_g3::ULTRA_ATA_CELL).expect("the bus");
    bus.drives[0].as_ref().expect("the disk")
}

/// The partition types of the hard disk's Apple partition map, in order
/// (empty when block 0 is not a driver descriptor map).
fn partition_types(m: &BeigeG3) -> Vec<String> {
    let image = disk(m).sparse.0.as_ref().expect("a sparse image");
    let mut block = [0u8; 512];
    image.read_at(0, &mut block).expect("read block 0");
    let mut types = Vec::new();
    if &block[..2] != b"ER" {
        return types;
    }
    for n in 1..32u64 {
        image.read_at(n * 512, &mut block).expect("read the map");
        if &block[..2] != b"PM" {
            break;
        }
        let t = &block[48..80];
        types.push(
            String::from_utf8_lossy(&t[..t.iter().position(|c| *c == 0).unwrap_or(32)])
                .into_owned(),
        );
    }
    types
}

/// Special > Shut Down in the Finder; the machine is then off.
fn shut_down(m: &mut BeigeG3) {
    click(m, 245, 9);
    wait(m, 60);
    click(m, 270, 135);
    for _ in 0..60 {
        if m.powered_off() {
            return;
        }
        wait(m, 60);
    }
    shot(m, "no-shut-down");
    panic!("the machine did not shut down");
}

/// From power-on with the Mac OS 9.2.2 CD and a blank disk (1,000 MB) in
/// the file `image`: Drive Setup, Mac OS Install, Shut Down.
fn install_from_the_cd(g4: bool, rom: &[u8], card_rom: &[u8], cd: Vec<u8>, image: &Path) {
    let blank = SparseImage::create(image, 1000 << 20).expect("create the disk image");
    let mut m = machine(g4, rom, card_rom, blank);
    m.bus.attach_cdrom(0, 0, Some(cd));
    let steps = to_desktop(&mut m);
    shot(&mut m, "cd");
    assert_eq!(volumes(&mut m), ["Mac OS 9.2.2"]);
    assert!(partition_types(&m).is_empty(), "the disk is blank");

    // Utilities (in the CD's window) > Drive Setup; the "<not
    // initialized>" ATA drive on bus 1; Initialize...; Initialize; Quit.
    click(&mut m, 330, 212);
    wait(&mut m, 30);
    command_key(&mut m, 0x1F);
    wait(&mut m, 300);
    open_by_name(&mut m, "Drive Setup");
    wait(&mut m, 900);
    click(&mut m, 230, 154);
    wait(&mut m, 120);
    click(&mut m, 413, 287);
    wait(&mut m, 300);
    click(&mut m, 427, 279);
    wait(&mut m, 900);
    shot(&mut m, "drive-setup");
    let types = partition_types(&m);
    eprintln!(
        "CD desktop after {steps} x 250M instructions; Drive Setup wrote {} blocks: {types:?}",
        disk(&m).blocks_written
    );
    assert_eq!(
        types.first().map(String::as_str),
        Some("Apple_partition_map")
    );
    assert!(types.iter().any(|t| t == "Apple_Driver_ATA"), "{types:?}");
    assert!(types.iter().any(|t| t == "Apple_HFS"), "{types:?}");
    assert_eq!(volumes(&mut m), ["Mac OS 9.2.2", "untitled"]);
    command_key(&mut m, 0x0C);
    wait(&mut m, 300);

    // Close Utilities; Mac OS Install in the CD's window; the defaults
    // (Continue; "untitled", the only disk it can install on; Select;
    // Continue twice); Agree; Start.
    command_key(&mut m, 0x0D);
    wait(&mut m, 300);
    open_by_name(&mut m, "Mac OS Install");
    wait(&mut m, 1500);
    for _ in 0..5 {
        key(&mut m, RETURN);
        wait(&mut m, 500);
    }
    click(&mut m, 450, 306);
    wait(&mut m, 600);
    key(&mut m, RETURN);
    // The installation is over when the disk has been quiet for forty
    // seconds.
    // It first brings the disk's drivers up to date, which is a matter of
    // seconds, then writes about 670,000 blocks.
    let (mut last, mut quiet) = (disk(&m).blocks_written, 0);
    for _ in 0..100 {
        wait(&mut m, 600);
        let now = disk(&m).blocks_written;
        quiet = if now == last { quiet + 1 } else { 0 };
        last = now;
        if quiet >= 4 {
            break;
        }
    }
    shot(&mut m, "installed");
    eprintln!("Mac OS Install wrote {last} blocks in all");
    // One that stops near 231,000 blocks would be the Installer's own stop
    // ("Problems were encountered reading the source file "Big System
    // Morsels""), seen for some timings on the Sawtooth G4
    // (docs/ppc-g4.md, "the Installer's heap"); not seen here.
    assert!(
        last > 600_000,
        "Mac OS Install stopped early ({last} blocks written)"
    );
    // "The installation process has finished": Quit, and shut down.
    key(&mut m, RETURN);
    wait(&mut m, 900);
    assert!(finder_in_front(&mut m), "Mac OS Install did not quit");
    shut_down(&mut m);
}

/// Start from the disk in `image` with nothing else attached, to the
/// desktop; quit the Mac OS Setup Assistant if it is in front (it opens
/// at a new system's first start); shut down. Returns the NVRAM and
/// parameter RAM the session left and whether the Assistant was there.
fn start_from_the_disk(
    g4: bool,
    rom: &[u8],
    card_rom: &[u8],
    image: &Path,
    nvram: Option<&[u8]>,
    name: &str,
) -> (Vec<u8>, bool) {
    let sparse = SparseImage::open(image).expect("open the disk image");
    let mut m = machine(g4, rom, card_rom, sparse);
    if let Some(nvram) = nvram {
        assert!(m.load_nvram_image(nvram));
    }
    let steps = to_desktop(&mut m);
    wait(&mut m, 300);
    shot(&mut m, name);
    assert_eq!(volumes(&mut m), ["untitled"]);
    assert_eq!(picture(&mut m).map(|(w, h, _)| (w, h)), Some((640, 480)));
    assert_eq!(m.is_g4(), g4);
    let assistant = !finder_in_front(&mut m);
    if assistant {
        // Command-Q; "Are you sure you want to quit?": Quit.
        command_key(&mut m, 0x0C);
        wait(&mut m, 300);
        key(&mut m, RETURN);
        wait(&mut m, 600);
    }
    // A system error's alert would be in front here instead of the
    // Finder, and Shut Down would not be reachable.
    assert!(finder_in_front(&mut m), "the Finder is not in front");
    // The Mac OS's time runs at the machine's: ten seconds of frames are
    // ten seconds of its ticks (with the time base under 12.5 MHz they
    // were two).
    let t0 = ticks(&mut m);
    wait(&mut m, 600);
    let counted = ticks(&mut m) - t0;
    assert!(
        (570..=630).contains(&counted),
        "{counted} ticks in 600 frames"
    );
    let before = disk(&m).blocks_written;
    shut_down(&mut m);
    eprintln!(
        "{name}: the desktop after {steps} x 250M instructions, Setup Assistant {assistant}, \
         {} blocks read, {before} written before Shut Down, {} sound frames",
        disk(&m).blocks_read,
        m.bus.screamer.frames_played
    );
    (m.nvram_image(), assistant)
}

fn installs_and_starts(g4: bool, tag: &str) {
    let Some((rom, card_rom, cd)) = files() else {
        return;
    };
    let scratch = mac_core::fixtures::ScratchDir::new(tag);
    let image = scratch.join("disk.hda");
    install_from_the_cd(g4, &rom, &card_rom, cd, &image);
    let (nvram, assistant) = start_from_the_disk(
        g4,
        &rom,
        &card_rom,
        &image,
        None,
        &format!("{tag}-first-start"),
    );
    assert!(assistant, "no Mac OS Setup Assistant at the first start");
    let (_, assistant) = start_from_the_disk(
        g4,
        &rom,
        &card_rom,
        &image,
        Some(&nvram),
        &format!("{tag}-second-start"),
    );
    assert!(!assistant, "the Mac OS Setup Assistant came back");
}

/// The Blue and White G3: Mac OS 9.2.2 from the CD onto a blank Ultra ATA
/// disk, then two starts from that disk.
#[test]
fn mac_os_9_2_2_installs_on_the_blue_and_white_g3_and_starts_from_its_disk() {
    installs_and_starts(false, "g3bw-install");
}

/// The same on the Power Mac G4 (PCI Graphics).
#[test]
fn mac_os_9_2_2_installs_on_the_power_mac_g4_pci_and_starts_from_its_disk() {
    installs_and_starts(true, "g4pci-install");
}
