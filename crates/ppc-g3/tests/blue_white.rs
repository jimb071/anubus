//! The Power Macintosh G3 (Blue and White), `PowerMac1,1`: its 1 MB boot
//! ROM (1.1f4, the image `mac_core::fw_update` takes out of Apple's "G3
//! Firmware Update 1.1") starts on the Yosemite board, Open Firmware 3.1.1
//! reaches its prompt on the serial console and describes the machine, and
//! Mac OS 9.2.2 starts from a disk on the Paddington ATA cell to the Finder
//! on a Rage 128 card in the 66 MHz slot, plays its alert sounds through
//! the Burgundy codec and switches the card's modes. Mac OS X 10.2 starts
//! from the same cell to its WindowServer. Mac OS 9.0.4 starts from its CD
//! on the Anubus Virtual Display.
//!
//! Needs the ROM (`G3BW_ROM`, default
//! `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom`, also looked for under
//! `ANUBUS_FIXTURES_DIR`); the Mac OS tests also need the Rage 128 card's
//! expansion ROM in `roms/PowerPC/expansion` and a disk with Mac OS 9.2.2
//! and its `Mac OS ROM` file (`G3BW_MACOS922_HD`, default
//! `disks/G4_9.2.2_Sparse_2047MB_ID0.hda`, sparse or raw) or with Mac OS X
//! 10.2 as its Installer left it (`G3BW_OSX_HD`, default
//! `disks/G4_OSX_10.2_Setup.hda`); the tests work on copies. Skipped
//! without the files and in debug builds. `G3BW_SHOT=prefix` writes the
//! card's picture at some points as `prefix-name.ppm`.

use ppc_g3::pci::{Card, PciCard};
use ppc_g3::BeigeG3;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The boot ROM, or `None` (with a note) when the test cannot run.
fn rom() -> Option<Vec<u8>> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let path = std::env::var_os("G3BW_ROM")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom"));
    mac_core::fixtures::read(path).ok()
}

fn machine(image: &[u8], ram_mb: usize) -> BeigeG3 {
    let mut m = BeigeG3::blue_and_white(ram_mb);
    assert_eq!(image.len(), ppc_g3::yosemite::ROM_SIZE, "a 1 MB boot ROM");
    assert!(m.load_rom(image));
    m
}

/// Instructions allowed for the firmware to reach a prompt or answer a line
/// (the start-up chime alone is about 1.3 billion).
const PROMPT: u64 = 4_000_000_000;

fn command(m: &mut BeigeG3, line: &str) -> String {
    let out = m
        .of_command(line, PROMPT)
        .unwrap_or_else(|| panic!("no answer to {line:?}: {:?}", m.console_text()));
    eprintln!("{out}");
    out
}

#[test]
fn open_firmware_3_1_1_reaches_its_prompt_and_describes_the_machine() {
    let Some(image) = rom() else { return };
    let mut m = machine(&image, 64);
    // The serial port as console, and no automatic boot: CHRP variables.
    assert!(m.set_of_variables(&[
        ("input-device", "ttya"),
        ("output-device", "ttya"),
        ("auto-boot?", "false"),
    ]));
    assert!(
        m.run_until_console(0, "\n0 > ", PROMPT),
        "no Open Firmware prompt on the serial console: {:?}",
        m.console_text()
    );
    m.run(2_000_000);
    let banner = m.console_text();
    assert!(
        banner.contains("Apple PowerMac1,1 1.1f4 BootROM"),
        "{banner:?}"
    );
    assert!(banner.contains("OpenFirmware 3.1.1"), "{banner:?}");
    // The boot block configured the 21154 and Paddington; Open Firmware
    // moved Paddington to 0x80800000 and the cells followed.
    assert_eq!(m.bus.mio_base, 0x8080_0000);
    let bridge = m.bus.bridge.as_ref().expect("the 21154");
    assert_eq!((bridge.secondary(), bridge.subordinate()), (1, 1));
    // The start-up chime, through the Burgundy at the volume the chip
    // starts with: two and a half seconds, and its channel stopped.
    assert_eq!(m.bus.screamer.rate(), 44_100);
    assert!(
        m.bus.screamer.frames_played > 100_000,
        "the start-up chime: {} frames",
        m.bus.screamer.frames_played
    );
    let gain = m.bus.screamer.gain();
    assert!(gain[0] > 0 && gain[1] > 0, "the chime is muted: {gain:?}");
    assert!(!m.bus.sound_dma[0].running(), "the chime's channel stopped");

    let tree = command(&mut m, "dev / ls");
    for node in [
        "/PowerPC,750@0",
        "/pci@80000000",
        "/pci-bridge@d",
        "/mac-io@5",
        "/via-cuda@16000",
        "/keyboard@2",
        "/ata-3@20000",
        "/ethernet@11000",
        "/nvram@60000",
        "/usb@6",
    ] {
        assert!(tree.contains(node), "no {node} in the device tree");
    }
    let mac_io = command(&mut m, "dev /pci/@d/mac-io .properties");
    assert!(mac_io.contains("paddington"), "{mac_io}");
    assert!(mac_io.contains("0000106b") && mac_io.contains("00000017"));
    assert!(mac_io.contains("80800000"), "assigned-addresses: {mac_io}");
    let sound = command(&mut m, "dev /pci/@d/mac-io/davbus/sound .properties");
    assert!(sound.contains("burgundy"), "{sound}");
    let usb = command(&mut m, "dev /pci/@d/usb .properties");
    assert!(usb.contains("pciclass,0c0310"), "{usb}");
    // The firmware took the three variables from the `common` partition
    // and left the partition as it was (the others have their defaults).
    let vars = ppc_g3::nvram_chrp::variables(&m.bus.nvram);
    let get = |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("output-device"), Some("ttya"));
    assert_eq!(get("auto-boot?"), Some("false"));
    let env = command(&mut m, "printenv boot-command");
    assert!(env.contains("mac-boot"), "{env}");
    // 64 MB in the first DIMM slot, read through Cuda's I2C.
    let memory = command(&mut m, "dev /memory .properties");
    assert!(memory.contains("04000000"), "{memory}");
    // The firmware measures the bus clock against the VIA and gives the
    // time base as a quarter of it, to the megahertz: what the machine has
    // (above 35 MHz it would report 35, and the Mac OS's clock would run
    // fast).
    let cpu = command(&mut m, "dev /cpus/PowerPC,750 .properties");
    let reported = cpu
        .lines()
        .find_map(|l| l.strip_prefix("timebase-frequency"))
        .and_then(|v| u32::from_str_radix(v.trim(), 16).ok())
        .expect("timebase-frequency");
    let real = m.bus.mips * 1_000_000 / m.cpu.tb_div;
    assert!(
        reported.abs_diff(real) < real / 20,
        "the firmware's time base {reported} Hz, the machine's {real} Hz"
    );
}

/// The display card's picture.
fn picture(m: &mut BeigeG3) -> Option<(u32, u32, Vec<u32>)> {
    let mut px = Vec::new();
    // (What a host GPU drew of the card's 3D, first.)
    m.bus.slots.sync_displays();
    match m.bus.slots.second_screen(&mut px) {
        Some(Some((w, h))) => Some((w, h, px)),
        _ => None,
    }
}

/// The Finder's menu bar: light grey across row 2 and the black rule under
/// it on row 19.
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

/// The Rage 128 card's expansion ROM, or `None` (with a note).
fn card_rom() -> Option<Vec<u8>> {
    let dir = root().join("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = Card::info("rage128-pci").expect("a card");
    let rom = info.find_rom(&dir).map(|(_, rom)| rom);
    if rom.is_none() {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
    }
    rom
}

/// A copy of the disk image `var` names (`default` under the repository
/// otherwise) in a scratch directory: starting a system writes to its
/// disk. `None` (with a note) without the image.
fn disk_copy(
    var: &str,
    default: &str,
    scratch: &str,
) -> Option<(mac_core::fixtures::ScratchDir, PathBuf)> {
    let disk = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join(default));
    let disk = mac_core::fixtures::locate(disk);
    if !disk.is_file() {
        mac_core::fixtures::missing(&disk);
        return None;
    }
    let scratch = mac_core::fixtures::ScratchDir::new(scratch);
    let copy = scratch.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");
    Some((scratch, copy))
}

/// The machine with the Rage 128 card in the 66 MHz slot and `disk` (sparse
/// or raw) as the master on Paddington's ATA cell, set to start from it.
fn machine_with_disk(image: &[u8], ram_mb: usize, card_rom: Vec<u8>, disk: &Path) -> BeigeG3 {
    machine_with_disk_on(image, ram_mb, card_rom, disk, 0)
}

/// [`machine_with_disk`] with the disk as the master of ATA bus `cell`: 0
/// is Paddington's cell, [`ppc_g3::ULTRA_ATA_CELL`] the Ultra ATA
/// controller's first bus, where the firmware's `hd` alias points.
fn machine_with_disk_on(
    image: &[u8],
    ram_mb: usize,
    card_rom: Vec<u8>,
    disk: &Path,
    cell: usize,
) -> BeigeG3 {
    with_card_and_disk(machine(image, ram_mb), card_rom, disk, cell)
}

/// `m` with the Rage 128 card in the 66 MHz slot and `disk` as the master
/// of ATA bus `cell`, set to start from it.
fn with_card_and_disk(mut m: BeigeG3, card_rom: Vec<u8>, disk: &Path, cell: usize) -> BeigeG3 {
    let card = Card::by_name("rage128-pci").expect("the card");
    assert!(m.insert_pci_card_with_rom("J12", card, Some(card_rom)));
    match mac_core::sparse::SparseImage::open(disk) {
        Ok(sparse) => m.bus.attach_sparse_disk(cell, 0, sparse),
        Err(_) => m
            .bus
            .attach_disk(cell, 0, std::fs::read(disk).expect("read the disk")),
    }
    let path = if cell == 0 {
        ppc_g3::yosemite::BOOT_MASTER
    } else {
        ppc_g3::yosemite::BOOT_ULTRA
    };
    assert!(m.set_of_variables(&[("boot-device", path)]));
    m
}

/// What the Ultra ATA controller did: task-file accesses, DMA transfers
/// started, bytes moved by DMA.
fn ultra_ata(m: &mut BeigeG3) -> (u64, u64, u64) {
    let c = m.bus.ultra_ata().expect("the controller");
    (c.accesses, c.dma_starts, c.dma_bytes)
}

/// The disk with Mac OS 9.2.2 the Mac OS tests start from.
const MACOS922: (&str, &str) = ("G3BW_MACOS922_HD", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda");

/// Run to the Finder's menu bar; the number of 250 million instruction
/// steps it took.
fn to_finder(m: &mut BeigeG3) -> Option<u32> {
    for step in 1..=160u32 {
        m.run(250_000_000);
        if menu_bar(m) {
            return Some(step);
        }
    }
    None
}

#[test]
fn mac_os_9_2_2_starts_from_the_ata_disk_to_the_finder() {
    mac_os_9_2_2_starts(0, "g3bw-macos");
}

/// The same from the Ultra ATA controller (the CMD646, `pci-ata@1`), where
/// the machine's own hard disk is: Open Firmware's `ata-4` driver reads
/// the system file from it and the Mac OS's ATA Manager mounts it.
#[test]
fn mac_os_9_2_2_starts_from_the_ultra_ata_disk_to_the_finder() {
    mac_os_9_2_2_starts(ppc_g3::ULTRA_ATA_CELL, "g3bw-macos-ultra");
}

fn mac_os_9_2_2_starts(cell: usize, scratch: &str) {
    let Some(image) = rom() else { return };
    let Some(card_rom) = card_rom() else { return };
    let Some((_scratch, copy)) = disk_copy(MACOS922.0, MACOS922.1, scratch) else {
        return;
    };
    let mut m = machine_with_disk_on(&image, 128, card_rom, &copy, cell);

    let reached = to_finder(&mut m);
    shot(&mut m, scratch);
    let written = if cell == 0 {
        m.bus.ata[0].drives[0].as_ref().expect("the disk").dirty
    } else {
        let ultra = ultra_ata(&mut m);
        eprintln!(
            "the Ultra ATA controller: {} task-file accesses, {} DMA transfers, {} bytes by DMA",
            ultra.0, ultra.1, ultra.2
        );
        assert!(ultra.0 > 1000, "the controller was not used");
        let c = m.bus.ultra_ata().expect("the controller");
        c.channels[0].drives[0].as_ref().expect("the disk").dirty
    };
    let size = picture(&mut m).map(|(w, h, _)| (w, h));
    eprintln!(
        "Blue and White G3, Mac OS 9.2.2: menu bar after {:?} x 250M instructions, picture {:?}, \
         {} sound frames, disk written: {}",
        reached, size, m.bus.screamer.frames_played, written
    );
    assert!(reached.is_some(), "no Finder menu bar");
    // The Mac OS drives the card itself by then (Open Firmware's driver
    // only set 640x480 in 256 colours), and took its interrupts.
    let Some(Card::Rage128(r)) = m.pci_card("J12") else {
        panic!("no card in J12");
    };
    assert!(r.writes > 1000, "the driver never programmed the card");
    // Paddington was left where Open Firmware put it.
    assert_eq!(m.bus.mio_base, 0x8080_0000);
    // The system calibrated the 750's thermal unit on the way (it waited
    // for ever without it).
    assert!(m.cpu.thermal_750);
}

/// Where the Mac OS X 10.2 kernel (Darwin 6.0, `mach_kernel` of build
/// 6C115) keeps `gPEClockFrequencyInfo`: the bus clock's rate, the
/// processor's and the time base's, in hertz (the kernel's addresses are
/// physical ones).
const CLOCK_INFO: usize = 0x30_80F0;

/// The Mac OS 9.0.4 CD starts to the Finder with the Anubus Virtual
/// Display as the screen. (With the Rage 128 card the same start ends at a
/// dummy 32 by 32 screen and the start-up icon stays up: the card's ROM
/// dump stops in the middle of its Mac OS driver, and this CD has none of
/// its own as 9.2.2's does.) Needs the CD (`G3BW_MACOS904_CD`).
#[test]
fn mac_os_9_0_4_starts_from_its_cd_on_the_anubus_display() {
    let Some(image) = rom() else { return };
    let cd = std::env::var_os("G3BW_MACOS904_CD")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            root()
                .join("disks/Macintosh/System Software/Installation CD")
                .join("Mac_OS_9.0.4_English-International.iso")
        });
    let Ok(cd) = mac_core::fixtures::read(cd) else {
        return;
    };
    let mut m = machine(&image, 128);
    let card = Card::by_name("anubus-gfx").expect("the card");
    assert!(m.insert_pci_card_with_rom("J12", card, None));
    m.bus.attach_cdrom(0, 0, Some(cd));
    let reached = to_finder(&mut m);
    shot(&mut m, "904");
    eprintln!("Mac OS 9.0.4: the menu bar after {reached:?} x 250M instructions");
    assert!(reached.is_some(), "no menu bar");
}

/// Mac OS X 10.2 starts from the ATA disk and its WindowServer draws.
///
/// Two things stopped it, both in how the kernel sees the board. It times
/// a loop of 11.25 million instructions against the time base and the
/// VIA's timer 1 (`PE_Determine_Clock_Speeds`); with a time base ticking
/// every other instruction the 64-bit product of that count overflowed,
/// the kernel took the bus for 1 MHz and its time ran some 500 times
/// fast: 73 one-minute waits for the root device went by in seconds and a
/// timer set for a day later (`in6_tmpaddrtimer`) fired within three
/// minutes and read through a null `nd_ifinfo` (a data access exception
/// at address `0x66`). And Cuda marked an ADB command no device answered
/// with a flag `AppleCuda` does not read, so `IOADBController` found a
/// device at each of the 15 addresses and stopped the thread that had
/// started it in `Debugger`.
///
/// Needs the disk as the Installer left it (`G3BW_OSX_HD`, default
/// `disks/G4_OSX_10.2_Setup.hda`, sparse or raw).
#[test]
fn mac_os_x_10_2_starts_from_the_ata_disk() {
    mac_os_x_10_2_starts(0, "g3bw-osx");
}

/// The same from the Ultra ATA controller: the kernel's `CMD646Root`
/// driver finds the root device there.
#[test]
fn mac_os_x_10_2_starts_from_the_ultra_ata_disk() {
    mac_os_x_10_2_starts(ppc_g3::ULTRA_ATA_CELL, "g3bw-osx-ultra");
}

fn mac_os_x_10_2_starts(cell: usize, scratch: &str) {
    let Some(image) = rom() else { return };
    let Some(card_rom) = card_rom() else { return };
    let Some((_scratch, copy)) = disk_copy("G3BW_OSX_HD", "disks/G4_OSX_10.2_Setup.hda", scratch)
    else {
        return;
    };
    let mut m = machine_with_disk_on(&image, 256, card_rom, &copy, cell);
    // The WindowServer's screen is 800 by 600 (the kernel's console and
    // the grey start-up screen are 640 by 480), blue before the first
    // window.
    let mut reached = None;
    for step in 1..=200u32 {
        m.run(250_000_000);
        if let Some((800, 600, px)) = picture(&mut m) {
            let blue = px.iter().filter(|&&p| p & 0xFF_FFFF == 0x42_6BAD).count();
            let colours: std::collections::BTreeSet<u32> = px.iter().copied().collect();
            if blue > px.len() / 2 || colours.len() > 64 {
                reached = Some(step);
                break;
            }
        }
    }
    shot(&mut m, scratch);
    if cell != 0 {
        let ultra = ultra_ata(&mut m);
        eprintln!(
            "the Ultra ATA controller: {} task-file accesses, {} DMA transfers, {} bytes by DMA",
            ultra.0, ultra.1, ultra.2
        );
        assert!(ultra.0 > 1000, "the controller was not used");
    }
    let word = |m: &BeigeG3, at: usize| {
        u32::from_be_bytes(m.bus.ram[at..at + 4].try_into().expect("four bytes"))
    };
    let (bus, cpu, dec) = (
        word(&m, CLOCK_INFO),
        word(&m, CLOCK_INFO + 4),
        word(&m, CLOCK_INFO + 8),
    );
    let count =
        |m: &BeigeG3, text: &[u8]| m.bus.ram.windows(text.len()).filter(|w| *w == text).count();
    // The kernel holds each text once, as a constant; a second copy is in
    // its message buffer.
    let waits = count(&m, b"Still waiting for root device\n").saturating_sub(1);
    let debugger = count(
        &m,
        b"No debugger configured - dumping debug information\nMSR=",
    );
    eprintln!(
        "Blue and White G3, Mac OS X 10.2: WindowServer after {reached:?} x 250M instructions; \
         the kernel's clocks: bus {bus} Hz, processor {cpu} Hz, time base {dec} Hz; \
         {waits} waits for the root device, {debugger} stops in the debugger, {} sound frames",
        m.bus.screamer.frames_played
    );
    // The kernel looks for a device at each ID of the empty SCSI bus with
    // programs its DBDMA channel runs. A search that hangs keeps the disk
    // arbitration, and with it the Installer's list of disks, waiting.
    // (The installed system searches twice, the install CD's once.)
    let timeouts = m.bus.mesh.timeouts;
    assert!(
        timeouts[0] > 0 && timeouts[..7].iter().all(|&n| n == timeouts[0]),
        "selections that timed out on MESH: {timeouts:?}"
    );
    // The time base as the machine has it, and a processor some whole
    // multiple of half the bus clock faster than the bus.
    let real = m.bus.mips * 1_000_000 / m.cpu.tb_div;
    assert!(
        dec.abs_diff(real) < real / 20,
        "the kernel's time base {dec} Hz, the machine's {real} Hz"
    );
    assert_eq!(dec, bus / 4);
    assert!(cpu > bus, "processor {cpu} Hz, bus {bus} Hz");
    assert_eq!(waits, 0, "the kernel waited for its root device");
    assert_eq!(debugger, 0, "a kernel thread stopped in the debugger");
    assert!(reached.is_some(), "no WindowServer picture");
}

/// `G3BW_SHOT=prefix` writes the card's picture to `prefix-name.ppm` (for
/// finding one's way).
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

fn wait(m: &mut BeigeG3, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// How many pixels of the rectangle are dark (text).
fn dark(w: u32, px: &[u32], (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| px[(y * w + x) as usize] & 0xFF_FFFF < 0x30_3030)
        .count()
}

/// Run until the Finder has drawn its menu titles ("File", dark on the
/// light bar) and its windows, then a little longer. The menu bar itself
/// is there some 3000 frames earlier.
fn settle(m: &mut BeigeG3) -> bool {
    for _ in 0..200 {
        wait(m, 60);
        let Some((w, _, px)) = picture(m) else {
            continue;
        };
        if dark(w, &px, (40, 4, 70, 16)) > 20 {
            wait(m, 600);
            return true;
        }
    }
    false
}

/// Press `key` (an ADB key code) with Command held.
fn command_key(m: &mut BeigeG3, key: u8) {
    m.key_event(0x37, true);
    wait(m, 6);
    m.key_event(key, true);
    wait(m, 6);
    m.key_event(key, false);
    wait(m, 6);
    m.key_event(0x37, false);
    wait(m, 6);
}

/// Apple menu > Control Panels (opens the folder), the panel's name typed
/// to select it, Command-O. `shown` says when the panel's window is there
/// (the Sound panel takes some 2000 frames).
fn open_control_panel(m: &mut BeigeG3, name: &str, shown: &dyn Fn(u32, &[u32]) -> bool) {
    assert!(m.click_at(22, 9), "{:?}", m.pointer());
    wait(m, 60);
    assert!(m.click_at(95, 104), "{:?}", m.pointer());
    wait(m, 600);
    for c in name.chars() {
        m.type_text(&c.to_string());
        wait(m, 10);
    }
    wait(m, 120);
    command_key(m, 0x1F); // O
    for _ in 0..150 {
        wait(m, 60);
        if picture(m).is_some_and(|(w, _, px)| shown(w, &px)) {
            wait(m, 300);
            return;
        }
    }
    shot(m, "no-panel");
    panic!("the {name} control panel did not open");
}

/// Mac OS 9.2.2 with the desktop up and settled, on a copy of the disk.
fn mac_os_9_desktop(scratch: &str, ddc: bool) -> Option<(BeigeG3, mac_core::fixtures::ScratchDir)> {
    let image = rom()?;
    let card_rom = card_rom()?;
    let (scratch, copy) = disk_copy(MACOS922.0, MACOS922.1, scratch)?;
    let mut m = machine_with_disk(&image, 128, card_rom, &copy);
    if !ddc {
        // A monitor without DDC: the Mac OS stays at 640x480, where the
        // positions these tests click are.
        if let Some(Card::Rage128(r)) = m.pci_card("J12") {
            r.chip.ddc.image.clear();
        }
    }
    assert!(to_finder(&mut m).is_some(), "no Finder menu bar");
    assert!(settle(&mut m), "no Finder menus");
    Some((m, scratch))
}

/// In the Sound control panel at 640 by 480: the Mute box and the main
/// volume slider's row and ends.
const MUTE: (i32, i32) = (443, 377);
const VOLUME_Y: i32 = 377;
const VOLUME_ENDS: (i32, i32) = (254, 382);

/// The main volume slider's knob (blue on the grey track).
fn volume_knob(m: &mut BeigeG3) -> i32 {
    let (w, _, px) = picture(m).expect("a picture");
    (245..392u32)
        .find(|&x| {
            let p = px[(VOLUME_Y as u32 * w + x) as usize];
            (p & 0xFF) > 0x90 && (p >> 16 & 0xFF) < 0x80
        })
        .expect("the volume slider's knob") as i32
}

/// Drag the main volume slider's knob to `x`.
fn drag_volume(m: &mut BeigeG3, x: i32) {
    let at = volume_knob(m);
    assert!(m.point_at(at + 4, VOLUME_Y, 1200), "{:?}", m.pointer());
    m.mouse_button(true);
    wait(m, 20);
    assert!(m.point_at(x, VOLUME_Y, 1200), "{:?}", m.pointer());
    wait(m, 20);
    m.mouse_button(false);
}

/// What one sound did, a video frame (a sixtieth of a second) at a time.
struct Heard {
    /// Frames the codec played.
    frames: u64,
    /// DBDMA descriptors the output channel ran.
    descriptors: u64,
    /// Exceptions the processor took.
    exceptions: u64,
    /// The host's stream: 44,100 Hz, 16 bits, left and right.
    pcm: Vec<i16>,
    /// Frames played in each video frame from the first that played any
    /// to the last.
    per_frame: Vec<u64>,
}

impl Heard {
    fn peak(&self) -> u16 {
        self.pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0)
    }

    /// Samples at full scale.
    fn clipped(&self) -> usize {
        self.pcm
            .iter()
            .filter(|v| v.unsigned_abs() >= 32767)
            .count()
    }
}

/// Run `frames` video frames and collect what is played.
fn listen(m: &mut BeigeG3, frames: u32) -> Heard {
    let before = (
        m.bus.screamer.frames_played,
        m.bus.sound_dma[0].descriptors,
        m.cpu.exceptions,
    );
    let mut pcm = Vec::new();
    let mut per_frame = Vec::new();
    let mut last = before.0;
    for _ in 0..frames {
        m.step_frame();
        m.drain_audio(&mut pcm);
        let now = m.bus.screamer.frames_played;
        if now != last || !per_frame.is_empty() {
            per_frame.push(now - last);
        }
        last = now;
    }
    while per_frame.last() == Some(&0) {
        per_frame.pop();
    }
    Heard {
        frames: m.bus.screamer.frames_played - before.0,
        descriptors: m.bus.sound_dma[0].descriptors - before.1,
        exceptions: m.cpu.exceptions - before.2,
        pcm,
        per_frame,
    }
}

/// Sound on the Blue and White G3 under Mac OS 9.2.2: the Burgundy codec
/// behind Paddington's sound cell and DBDMA channel 8, the path the Beige
/// G3's Screamer uses (the sound cell and the channel are the same; only
/// the codec's registers differ, see `mac_devices::screamer::burgundy`).
/// The Sound control panel plays an alert when another is chosen in its
/// list, and the volume it sets reaches the codec.
#[test]
fn mac_os_9_2_2_plays_sounds_through_the_burgundy() {
    let Some((mut m, _scratch)) = mac_os_9_desktop("g3bw-sound", false) else {
        return;
    };
    // The system programmed the codec, and nothing plays at the desktop.
    assert_eq!(m.bus.screamer.rate(), 44_100);
    assert!(m.bus.screamer.codec_writes > 100);
    let idle = listen(&mut m, 240);
    eprintln!("idle: {} exceptions in 240 video frames", idle.exceptions);
    assert!(idle.exceptions > 1_000, "the system is running");
    assert_eq!(idle.frames, 0, "a sound at the idle desktop");
    assert!(!m.bus.sound_dma[0].running());

    open_control_panel(&mut m, "Sound", &|w, px| {
        dark(w, px, (130, 371, 215, 384)) > 30
    });
    shot(&mut m, "sound");
    // The volume the installation was left at: neither muted nor full.
    let gain = m.bus.screamer.gain();
    assert!(
        gain[0] > 0 && gain[0] < 32768 && gain[0] == gain[1],
        "{gain:?}"
    );

    // Three alerts one after the other (the list has the keyboard; each
    // arrow chooses another sound and plays it).
    for (k, key) in [0x3E_u8, 0x3D, 0x3E].into_iter().enumerate() {
        m.key_event(key, true);
        wait(&mut m, 10);
        m.key_event(key, false);
        let heard = listen(&mut m, 240);
        let least = heard.per_frame.iter().min().copied().unwrap_or(0);
        let most = heard.per_frame.iter().max().copied().unwrap_or(0);
        eprintln!(
            "alert {k}: {} frames in {} video frames ({least} to {most} each), {} descriptors, \
             {} exceptions, peak {}, {} samples at full scale",
            heard.frames,
            heard.per_frame.len(),
            heard.descriptors,
            heard.exceptions,
            heard.peak(),
            heard.clipped()
        );
        assert!(heard.frames >= 6_000, "frames played: {}", heard.frames);
        // (The host's stream also holds the silence around the sound.)
        let loud = heard.pcm.iter().filter(|v| v.unsigned_abs() > 16).count();
        assert!(
            loud as u64 > heard.frames / 8,
            "{loud} samples above silence"
        );
        // The codec's clock: a sixtieth of a second is 735 frames, and no
        // video frame goes by without sound while one plays.
        assert!(least > 0, "the sound stalled: {:?}", heard.per_frame);
        assert!(most <= 2 * 735, "a burst: {:?}", heard.per_frame);
        let rate = heard.frames as f64 * 60.0 / heard.per_frame.len() as f64;
        assert!(
            (40_000.0..48_500.0).contains(&rate),
            "{rate} frames a second"
        );
        // No storm of interrupts: the processor takes about twice the
        // exceptions of the idle desktop over the same four seconds (the
        // channel's interrupts and the system's own work on the sound).
        assert!(
            heard.exceptions < idle.exceptions * 4,
            "{} exceptions with the sound, {} idle, {} descriptors",
            heard.exceptions,
            idle.exceptions,
            heard.descriptors
        );
    }
    assert!(!m.bus.sound_dma[0].running(), "the channel was stopped");

    // Mute, and back.
    assert!(m.click_at(MUTE.0, MUTE.1), "{:?}", m.pointer());
    wait(&mut m, 120);
    assert_eq!(m.bus.screamer.gain(), [0, 0], "muted");
    assert!(m.click_at(MUTE.0, MUTE.1), "{:?}", m.pointer());
    let heard = listen(&mut m, 240);
    assert_eq!(m.bus.screamer.gain(), gain, "not muted");
    assert!(heard.frames >= 6_000, "the alert played on unmuting");
    // The slider at its ends: full volume, and silence.
    drag_volume(&mut m, VOLUME_ENDS.1);
    let loud = listen(&mut m, 240);
    assert_eq!(m.bus.screamer.gain(), [32768, 32768]);
    assert!(loud.frames >= 6_000);
    assert!(
        loud.peak() > 4 * heard.peak(),
        "louder at the top: {} against {}",
        loud.peak(),
        heard.peak()
    );
    assert_eq!(loud.clipped(), 0, "clipped at full volume");
    drag_volume(&mut m, VOLUME_ENDS.0);
    wait(&mut m, 240);
    assert_eq!(m.bus.screamer.gain(), [0, 0], "the slider at the bottom");
    shot(&mut m, "volume");
}

/// The card's mode: width, height, bits a pixel, and the pixel clock in
/// kHz from the 29.5 MHz reference.
fn card_mode(m: &mut BeigeG3) -> Option<(u32, u32, u32, u32)> {
    let Some(Card::Rage128(r)) = m.pci_card("J12") else {
        return None;
    };
    let (w, h, bpp, ..) = r.chip.mode()?;
    Some((w, h, bpp, r.chip.pixel_clock(29_500)?))
}

/// What the card in J12 has counted: vertical blanks, the ones the driver
/// acknowledged, indirect buffers, pixels the engine drew, blits through the
/// registers, and command packets the model did not know.
fn card_counts(m: &mut BeigeG3) -> (u64, u64, u64, u64, u64, usize) {
    let Some(Card::Rage128(r)) = m.pci_card("J12") else {
        panic!("no Rage 128 in J12");
    };
    let c = &r.chip;
    (
        c.frames,
        c.vblank_acks,
        c.indirect_buffers,
        c.engine_pixels,
        c.register_blits,
        c.cce_unknown.len(),
    )
}

/// The Monitors control panel as it opens on the 1280x1024 desktop (its
/// window stays where it is when the size changes): the depth list's lines
/// (256, Thousands, Millions), the resolution list's six lines and its
/// down arrow. The list holds eight sizes, 640x480, 800x600, 1024x768,
/// 1152x870, 1280x960, 1280x1024, 1600x1200 and 1920x1080; after a switch
/// it shows the first six when the chosen size is among them and the last
/// six otherwise.
const DEPTHS: (i32, [i32; 3]) = (520, [519, 532, 545]);
const RESOLUTIONS: (i32, [i32; 6]) = (713, [554, 567, 580, 593, 606, 619]);
const SCROLL_DOWN: (i32, i32) = (853, 620);

/// The Mac OS 9.2.2 driver of the Rage 128 in the 66 MHz slot. It reads
/// the monitor's EDID and starts in 1280x1024 at 60 Hz (the size closest to
/// 72 dots an inch on the monitor's picture), draws its pointer with the
/// hardware cursor and takes one interrupt per vertical blank through J12's
/// line. Monitors offers the EDID's sizes, 1024x768 and 1600x1200 among
/// them, and switches sizes and depths with the right dot clocks, the
/// desktop redrawn each time (so pitch and pixel format are right: the
/// menu bar is found at each).
#[test]
fn mac_os_9_2_2_switches_the_rage_128s_modes_and_depths() {
    let Some((mut m, _scratch)) = mac_os_9_desktop("g3bw-modes", true) else {
        return;
    };
    assert_eq!(card_mode(&mut m), Some((1280, 1024, 32, 108_000)));
    let Some(Card::Rage128(r)) = m.pci_card("J12") else {
        panic!("no Rage 128 in J12");
    };
    assert!(r.chip.ddc.bytes_read >= 128, "the EDID was not read");

    // The vertical blank: one a video frame, each one acknowledged by the
    // driver's interrupt handler.
    let before = card_counts(&mut m);
    wait(&mut m, 240);
    let after = card_counts(&mut m);
    let (blanks, acks) = (after.0 - before.0, after.1 - before.1);
    eprintln!("240 frames: {blanks} vertical blanks, {acks} acknowledged");
    assert!((236..=244).contains(&blanks), "{blanks} vertical blanks");
    assert!(acks + 4 >= blanks, "{acks} of {blanks} blanks acknowledged");

    // The hardware cursor follows the mouse.
    for (x, y) in [(100, 300), (900, 120)] {
        assert!(m.click_at(x, y), "the pointer did not reach ({x}, {y})");
        let (px, py) = m.pointer().expect("no hardware cursor");
        assert!((px - x).abs() <= 2 && (py - y).abs() <= 2, "({px}, {py})");
        wait(&mut m, 30);
    }

    open_control_panel(&mut m, "Monitors", &|w, px| {
        w == 1280 && dark(w, px, (660, 545, 760, 625)) > 20
    });
    wait(&mut m, 300);
    let expect = |m: &mut BeigeG3, name: &str, (x, y): (i32, i32), mode| {
        assert!(m.click_at(x, y), "{name}: the pointer did not arrive");
        wait(m, 600);
        shot(m, name);
        assert_eq!(card_mode(m), Some(mode), "{name}");
        let (w, h, _) = picture(m).expect("no picture");
        assert_eq!((w, h), (mode.0, mode.1), "{name}: picture size");
        assert!(menu_bar(m), "{name}: no menu bar in the picture");
    };
    let (dx, dy) = DEPTHS;
    let (rx, ry) = RESOLUTIONS;
    expect(&mut m, "1024", (rx, ry[2]), (1024, 768, 32, 65_000));
    expect(&mut m, "1024-256", (dx, dy[0]), (1024, 768, 8, 65_000));
    expect(
        &mut m,
        "1024-thousands",
        (dx, dy[1]),
        (1024, 768, 15, 65_000),
    );
    // Two lines down: the list's last six sizes.
    for _ in 0..2 {
        assert!(m.click_at(SCROLL_DOWN.0, SCROLL_DOWN.1));
        wait(&mut m, 120);
    }
    expect(&mut m, "1600", (rx, ry[4]), (1600, 1200, 15, 162_000));
    expect(
        &mut m,
        "1600-millions",
        (dx, dy[2]),
        (1600, 1200, 32, 162_000),
    );
    expect(&mut m, "1600-256", (dx, dy[0]), (1600, 1200, 8, 162_000));
    expect(&mut m, "1280", (rx, ry[3]), (1280, 1024, 8, 108_000));
    expect(
        &mut m,
        "1280-millions",
        (dx, dy[2]),
        (1280, 1024, 32, 108_000),
    );
    expect(&mut m, "800", (rx, ry[1]), (800, 600, 32, 40_000));

    // The 2D engine did the drawing, with nothing the model did not know.
    let end = card_counts(&mut m);
    eprintln!(
        "{} indirect buffers, {} pixels by the engine, {} register blits, {} unknown packets",
        end.2, end.3, end.4, end.5
    );
    assert!(end.3 > after.3, "the engine drew nothing");
    assert_eq!(end.5, 0, "command packets the model does not know");
    let (blanks, acks) = (end.0 - after.0, end.1 - after.1);
    assert!(
        acks * 10 >= blanks * 9,
        "{acks} of {blanks} blanks acknowledged"
    );
}

/// With a monitor that has no DDC the driver stays at 640x480 at 60 Hz.
#[test]
fn mac_os_9_2_2_keeps_640x480_on_a_monitor_without_ddc() {
    let Some((mut m, _scratch)) = mac_os_9_desktop("g3bw-640", false) else {
        return;
    };
    assert_eq!(card_mode(&mut m), Some((640, 480, 32, 25_125)));
    assert!(menu_bar(&mut m));
}

/// A 3DMF model as text: a red box.
const BOX_3DMF: &[&str] = &[
    "3DMetafile ( 1 6 Normal tableofcontents0> )",
    "Container (",
    "    Box ( 0 1.2 0  0 0 1.2  1.2 0 0  -0.6 -0.6 -0.6 )",
    "    Container (",
    "        AttributeSet ( )",
    "        DiffuseColor ( 0.9 0.2 0.1 )",
    "    )",
    ")",
    "tableofcontents0:",
    "TableOfContents (",
    "    tableofcontents1> #next TOC",
    "    1 #reference seed",
    "    -1 #typeSeed",
    "    1 #tocEntryType",
    "    16 #tocEntrySize",
    "    0 #nEntries",
    ")",
];

/// A disk named after `folder` holding the model `Box` (type `3DMF`,
/// SimpleText's creator), behind the ATA driver of the disk `boot`.
fn model_disk(scratch: &mac_core::fixtures::ScratchDir, boot: &Path) -> Vec<u8> {
    let folder = scratch.join("Models");
    std::fs::create_dir_all(&folder).expect("the folder");
    let file = mac_core::macbinary::encode(&mac_core::macbinary::MacBinary {
        name: b"Box".to_vec(),
        file_type: *b"3DMF",
        creator: *b"ttxt",
        flags: 0,
        created: 0xB000_0000,
        modified: 0xB000_0000,
        data: (BOX_3DMF.join("\r") + "\r").into_bytes(),
        rsrc: Vec::new(),
        version: 2,
        location: (0, 0),
        folder: 0,
        locked: false,
    });
    std::fs::write(folder.join("Box.bin"), file).expect("the model");
    let head = mac_core::hda::ata_driver_head_of_file(boot).expect("the boot disk's ATA driver");
    let packed = mac_core::hostpack::pack_folder_disk(&folder, &[0; 512], Some(&head), 0)
        .expect("the folder packs");
    assert_eq!(packed.files, 1);
    packed.hda
}

/// How many pixels of the rectangle are the model's red.
fn red(m: &mut BeigeG3, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let Some((w, _, px)) = picture(m) else {
        return 0;
    };
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let p = px[(y * w + x) as usize];
            let (r, g, b) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
            r > 0xC0 && g < 0xA0 && b < 0x90
        })
        .count()
}

/// Mac OS 9.2.2 at the Finder with a second disk holding a 3DMF model,
/// which SimpleText opens in its QuickDraw 3D viewer: ATI's RAVE engine
/// draws it on the Rage 128 with `backend`. Gives the machine and how
/// many more pixels where the viewer's window is are the model's red.
fn quickdraw_3d(
    backend: mac_devices::radeon_raster::Radeon3dBackend,
    scratch: &str,
) -> Option<(BeigeG3, usize)> {
    let image = rom()?;
    let card_rom = card_rom()?;
    let (scratch, copy) = disk_copy(MACOS922.0, MACOS922.1, scratch)?;
    let mut m = machine_with_disk_on(&image, 128, card_rom, &copy, ppc_g3::ULTRA_ATA_CELL);
    let models = model_disk(&scratch, &copy);
    m.bus.attach_disk(0, 0, models);
    // (A monitor without DDC: 640x480, where the icons below are.)
    if let Some(Card::Rage128(r)) = m.pci_card("J12") {
        r.chip.ddc.image.clear();
    }
    m.bus.slots.choose_rage128_3d(backend);
    assert!(to_finder(&mut m).is_some(), "no Finder menu bar");
    assert!(settle(&mut m), "no Finder menus");
    const WINDOW: (u32, u32, u32, u32) = (50, 40, 400, 270);
    // (An icon has a little red of its own.)
    let before = red(&mut m, WINDOW);
    assert!(before < 1000, "{before} red pixels before the model");
    // A click on the start-up volume makes the desktop the Finder's
    // active window; then the model's volume by its name, opened, and
    // the model by its name, opened.
    assert!(m.click_at(592, 48));
    wait(&mut m, 60);
    m.type_text("mod");
    wait(&mut m, 120);
    command_key(&mut m, 0x1F);
    wait(&mut m, 600);
    m.type_text("box");
    wait(&mut m, 120);
    command_key(&mut m, 0x1F);
    wait(&mut m, 3000);
    shot(&mut m, &format!("3d-{}", backend.name()));
    let count = red(&mut m, WINDOW).saturating_sub(before);
    Some((m, count))
}

/// The Rage 128's 3D engine under Mac OS 9.2.2, drawn by the software
/// rasteriser: SimpleText's QuickDraw 3D viewer shows a red box, every
/// packet of the command stream taken.
#[test]
fn mac_os_9_2_2_draws_quickdraw_3d_on_the_rage_128() {
    use mac_devices::radeon_raster::Radeon3dBackend;
    let Some((mut m, count)) = quickdraw_3d(Radeon3dBackend::Cpu, "g3bw-3d-cpu") else {
        return;
    };
    let Some(Card::Rage128(r)) = m.pci_card("J12") else {
        panic!("no card");
    };
    assert!(r.chip.cce_unknown.is_empty(), "{:x?}", r.chip.cce_unknown);
    assert_eq!(r.chip.cp.draws_skipped, 0);
    assert_eq!(r.chip.backend_3d(), Radeon3dBackend::Cpu);
    // The box's face: about 148 pixels a side.
    assert!((15_000..30_000).contains(&count), "{count} red pixels");
}

/// The same on the host GPU, which is taken at the first 3D draw and
/// holds the card's video RAM from then on: the same picture, read back
/// for the screen.
#[test]
fn mac_os_9_2_2_draws_quickdraw_3d_on_the_rage_128_through_the_host_gpu() {
    use mac_devices::radeon_raster::Radeon3dBackend;
    let Some((mut m, count)) = quickdraw_3d(Radeon3dBackend::Gpu, "g3bw-3d-gpu") else {
        return;
    };
    let Some(Card::Rage128(r)) = m.pci_card("J12") else {
        panic!("no card");
    };
    assert!(r.chip.cce_unknown.is_empty(), "{:x?}", r.chip.cce_unknown);
    assert_eq!(r.chip.cp.draws_skipped, 0);
    assert!((15_000..30_000).contains(&count), "{count} red pixels");
    if let Some(note) = &r.chip.gpu3d_note {
        // (Drawn on the CPU then, as the checks above saw.)
        mac_core::fixtures::skip(&format!("no host GPU for the Rage 128's 3D: {note}"));
        return;
    }
    assert_eq!(r.chip.backend_3d(), Radeon3dBackend::Gpu);
}

/// A Power Mac G4 (PCI Graphics): the board with a 7400 and the Blue and
/// White G3's firmware, let onto that processor.
fn g4_machine(image: &[u8], ram_mb: usize) -> BeigeG3 {
    let mut m = BeigeG3::power_mac_g4_pci(ram_mb);
    assert!(m.load_g4_rom(image), "the boot ROM for the G4");
    assert!(m.is_g4());
    m
}

/// The Blue and White G3's firmware as it is stops on a 7400 before it
/// says anything (the G3 Firmware Update 1.1's "G4 block"); let onto the
/// processor it starts, finds the same board, calls the processor by the
/// 7400's name with its AltiVec property, and `nvramrc` names the machine
/// `PowerMac1,2`.
#[test]
fn open_firmware_starts_on_the_power_mac_g4_pci_and_names_it() {
    let Some(image) = rom() else { return };
    let console = [
        ("input-device", "ttya"),
        ("output-device", "ttya"),
        ("auto-boot?", "false"),
    ];
    // The firmware unchanged, on the 7400: nothing.
    let mut blocked = BeigeG3::power_mac_g4_pci(64);
    assert!(blocked.load_rom(&image));
    assert!(blocked.set_of_variables(&console));
    assert!(
        !blocked.run_until_console(
            0,
            "
0 > ",
            PROMPT / 4
        ),
        "the G4 block: {:?}",
        blocked.console_text()
    );
    assert_eq!(blocked.console_text(), "");

    let mut m = g4_machine(&image, 64);
    assert!(m.set_of_variables(&console));
    assert!(
        m.run_until_console(
            0, "
0 > ", PROMPT
        ),
        "no Open Firmware prompt on the serial console: {:?}",
        m.console_text()
    );
    m.run(2_000_000);
    assert!(m.console_text().contains("OpenFirmware 3.1.1"));
    let root = command(&mut m, "dev / .properties");
    let value = |text: &str, name: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(name))
            .map(|v| v.trim().to_string())
    };
    assert_eq!(
        value(&root, "model").as_deref(),
        Some("PowerMac1,2"),
        "{root}"
    );
    assert_eq!(value(&root, "compatible").as_deref(), Some("PowerMac1,2"));
    assert!(root.contains("MacRISC") && root.contains("Power Macintosh"));
    // The board's own name comes after it (`yosemite::G4_NVRAMRC` has why).
    assert_eq!(root.matches("PowerMac1,1").count(), 1, "{root}");
    let cpus = command(&mut m, "dev /cpus ls");
    assert!(cpus.contains("/PowerPC,Max@0"), "{cpus}");
    let cpu = command(&mut m, "dev /cpus/@0 .properties");
    assert_eq!(value(&cpu, "cpu-version").as_deref(), Some("000c0209"));
    assert!(cpu.contains("altivec"), "{cpu}");
    // The same board under it.
    let tree = command(&mut m, "dev / ls");
    for node in ["/pci-bridge@d", "/mac-io@5", "/pci-ata@1", "/usb@6"] {
        assert!(tree.contains(node), "no {node} in the device tree");
    }
    // The script is still in NVRAM beside the console's variables.
    let vars = ppc_g3::nvram_chrp::variables(&m.bus.nvram);
    let get = |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("use-nvramrc?"), Some("true"));
    assert_eq!(get("nvramrc"), Some(ppc_g3::yosemite::G4_NVRAMRC));
}

/// Mac OS 9.2.2 starts on the Power Mac G4 (PCI Graphics) from the Ultra
/// ATA disk to the Finder, and uses the 7400's vector unit on the way.
#[test]
fn mac_os_9_2_2_starts_on_the_power_mac_g4_pci() {
    let Some(image) = rom() else { return };
    let Some(card_rom) = card_rom() else { return };
    let Some((_scratch, copy)) = disk_copy(MACOS922.0, MACOS922.1, "g4pci-macos") else {
        return;
    };
    let m = g4_machine(&image, 128);
    let mut m = with_card_and_disk(m, card_rom, &copy, ppc_g3::ULTRA_ATA_CELL);
    let reached = to_finder(&mut m);
    shot(&mut m, "g4pci-macos");
    let vectors = m.cpu.vr.iter().filter(|&&v| v != 0).count();
    eprintln!(
        "Power Mac G4 (PCI Graphics), Mac OS 9.2.2: menu bar after {reached:?} x 250M instructions, picture {:?}, {vectors} vector registers in use, VRSAVE {:08x}",
        picture(&mut m).map(|(w, h, _)| (w, h)),
        m.cpu.vrsave
    );
    assert!(reached.is_some(), "no Finder menu bar");
    assert!(m.is_g4());
    // What the Mac OS knows the machine by. The name registry holds the
    // device tree's name; and the nanokernel's processor record, 0xC0
    // under the top of RAM, starts with the processor version register,
    // from which Gestalt answers the processor's type (a 7400, revision
    // 2.9).
    let named = m.bus.ram.windows(11).any(|w| w == b"PowerMac1,2");
    assert!(named, "PowerMac1,2 is nowhere in the Mac OS's memory");
    let at = m.bus.ram.len() - 0xC0;
    let pvr = u32::from_be_bytes([
        m.bus.ram[at],
        m.bus.ram[at + 1],
        m.bus.ram[at + 2],
        m.bus.ram[at + 3],
    ]);
    assert_eq!(pvr, 0x000C_0209, "the nanokernel's processor record");
    assert!(ultra_ata(&mut m).0 > 1000, "the controller was not used");
    assert!(vectors > 0, "the Mac OS never used AltiVec");
}

/// Mac OS 9.2.2 started from the Ultra ATA controller's master, with a
/// second disk as that bus's slave: the slave is identified and read with
/// DMA, its volume opens in the Finder, and a 3DMF model on it opens in
/// SimpleText's QuickDraw 3D viewer (drawn by the Rage 128 on the CPU).
/// On the Blue and White G3 (`g4` false) or the Power Mac G4 (PCI
/// Graphics).
fn ultra_ata_slave(g4: bool, scratch: &str) {
    let Some(image) = rom() else {
        return;
    };
    let Some(card_rom) = card_rom() else {
        return;
    };
    let Some((scratch, copy)) = disk_copy(MACOS922.0, MACOS922.1, scratch) else {
        return;
    };
    let m = if g4 {
        g4_machine(&image, 128)
    } else {
        machine(&image, 128)
    };
    let mut m = with_card_and_disk(m, card_rom, &copy, ppc_g3::ULTRA_ATA_CELL);
    let models = model_disk(&scratch, &copy);
    m.bus.attach_disk(ppc_g3::ULTRA_ATA_CELL, 1, models);
    if let Some(Card::Rage128(r)) = m.pci_card("J12") {
        r.chip.ddc.image.clear();
    }
    assert!(to_finder(&mut m).is_some(), "no Finder menu bar");
    assert!(settle(&mut m), "no Finder menus");
    let bus = m.bus.ata_bus(ppc_g3::ULTRA_ATA_CELL).expect("the bus");
    eprintln!(
        "commands: master {:02X?}, slave {:02X?}",
        bus.first[0], bus.first[1]
    );
    assert!(bus.first[1].contains(&0xEC), "the slave was not identified");
    assert!(
        bus.first[1].contains(&0xC8),
        "the Mac OS read nothing from the slave"
    );
    // Its volume, opened by name in the Finder, and the model on it opened:
    // SimpleText's viewer draws the red box.
    const WINDOW: (u32, u32, u32, u32) = (50, 40, 400, 270);
    let before = red(&mut m, WINDOW);
    assert!(m.click_at(592, 48));
    wait(&mut m, 60);
    m.type_text("mod");
    wait(&mut m, 120);
    command_key(&mut m, 0x1F);
    wait(&mut m, 600);
    m.type_text("box");
    wait(&mut m, 120);
    command_key(&mut m, 0x1F);
    wait(&mut m, 3000);
    shot(
        &mut m,
        if g4 {
            "g4pci-ultra-slave"
        } else {
            "ultra-slave"
        },
    );
    let count = red(&mut m, WINDOW).saturating_sub(before);
    assert!(
        (15_000..30_000).contains(&count),
        "{count} red pixels: the model on the slave did not open"
    );
}

#[test]
fn mac_os_9_2_2_mounts_the_ultra_ata_slave() {
    ultra_ata_slave(false, "g3bw-slave");
}

#[test]
fn mac_os_9_2_2_mounts_the_ultra_ata_slave_on_the_power_mac_g4_pci() {
    ultra_ata_slave(true, "g4pci-slave");
}

/// Run a bare-metal payload at `at` in real mode to its last `b .`; the
/// host's seconds and the guest's instructions it took.
fn run_payload(m: &mut BeigeG3, at: u32, code: &[u32]) -> (f64, u64) {
    for (k, w) in code.iter().enumerate() {
        let a = at as usize + 4 * k;
        m.bus.ram[a..a + 4].copy_from_slice(&w.to_be_bytes());
    }
    m.cpu.invalidate_code(at, 4 * code.len() as u32);
    let end = at + 4 * (code.len() as u32 - 1);
    m.cpu.pc = at;
    m.cpu.msr &= !(0x8000 | 0x30);
    let (t, n) = (std::time::Instant::now(), m.cpu.instructions);
    for _ in 0..10_000_000 {
        if m.cpu.pc == end {
            return (t.elapsed().as_secs_f64(), m.cpu.instructions - n);
        }
        m.run(256);
    }
    panic!("the payload did not finish: pc {:08X}", m.cpu.pc);
}

/// The Anubus Virtual Display in a slot of `m`: Open Firmware gives it a
/// node and its two windows, and PowerPC code in RAM (no system) fills
/// rectangles through its command ring.
fn anubus_ring_from_a_guest(mut m: BeigeG3, slot: &str, bus: &str, node: &str) {
    assert!(m.set_of_variables(&[
        ("input-device", "ttya"),
        ("output-device", "ttya"),
        ("auto-boot?", "false"),
    ]));
    assert!(m.insert_pci_card(slot, Card::by_name("anubus-gfx").unwrap()));
    assert!(
        m.run_until_console(0, "\n0 > ", PROMPT),
        "no prompt; console: {}",
        m.console_text()
    );
    let devs = command(&mut m, &format!("dev {bus} ls"));
    assert!(devs.contains(node), "no node {node} for {slot}: {devs}");
    let props = command(&mut m, &format!("dev {bus}/{node} .properties"));
    let map = command(&mut m, &format!("dev {bus} .properties"));
    let Some(Card::Anubus(c)) = m.pci_card(slot) else {
        panic!("the card");
    };
    let fb = c.frame_base().expect("BAR 0 assigned");
    let regs = c.config().memory_window(1).expect("BAR 1 assigned").0;
    // The node's `assigned-addresses`: both windows where the card has
    // them (a slot behind the 21154 is on bus 1).
    let info = *ppc_g3::YOSEMITE_SLOTS
        .iter()
        .find(|s| s.name == slot)
        .unwrap();
    let bus_no = u32::from(bus != "/pci");
    let phys = 0x8200_0000 | bus_no << 16 | u32::from(info.dev) << 11;
    for (bar, base) in [(0x10, fb), (0x14, regs)] {
        let entry = format!("{:08x} 00000000 {base:08x}", phys | bar);
        assert!(props.contains(&entry), "no {entry} in the node: {props}");
    }
    assert!(c.set_mode(mac_devices::anubus_gfx::Mode {
        width: 640,
        height: 480,
        format: mac_devices::anubus_gfx::PixelFormat::Xrgb8888,
    }));
    c.set_enabled(true);
    let (batches, per) = (10, 100);
    let (secs, n) = run_payload(
        &mut m,
        0x0080_0000,
        &mac_devices::anubus_gfx::payload::ring_fills(regs, 0x0090_0000, batches, per, (64, 64)),
    );
    let Some(Card::Anubus(c)) = m.pci_card(slot) else {
        panic!("the card");
    };
    assert_eq!(c.ring.status, 0, "the ring stopped: {:08X}", c.ring.status);
    assert_eq!(c.ring.done, batches * per, "every command ran");
    let mut out = Vec::new();
    c.frame(&mut out).expect("on");
    let (x, y) = (4 * (per - 1), 3 * (per - 1));
    assert_eq!(out[(y * 640 + x) as usize], 0x8000 + batches * per - 1);
    eprintln!(
        "anubus-gfx in {slot}: frame buffer at {fb:08X}, registers at {regs:08X}; \
         {} fills of 64x64 through the ring: {:.1} us and {:.1} guest instructions a fill",
        batches * per,
        secs * 1e6 / f64::from(batches * per),
        n as f64 / f64::from(batches * per)
    );
    // The vertical-blank interrupt enabled: the slot's input on the
    // interrupt controller rises at the next blank.
    let irq = ppc_g3::YOSEMITE_SLOTS
        .iter()
        .find(|s| s.name == slot)
        .expect("a slot of the board")
        .irq;
    // The bus's `interrupt-map` (six cells an entry: the address, the pin,
    // the controller's handle and its input) sends the slot there.
    let mapped: Vec<(u32, u32)> = property_cells(&map, "interrupt-map")
        .as_chunks::<6>()
        .0
        .iter()
        .map(|e| (e[0] >> 11 & 0x1F, e[5]))
        .collect();
    let dev = ppc_g3::YOSEMITE_SLOTS
        .iter()
        .find(|s| s.name == slot)
        .map(|s| u32::from(s.dev))
        .unwrap();
    assert!(
        mapped.contains(&(dev, irq)),
        "{slot}: device {dev} to input {irq} not in {mapped:?}"
    );
    // The input's level in the controller (`irq_debug`'s `level=` of its
    // bank).
    let level = |m: &BeigeG3| {
        let d = m.bus.irq_debug();
        let banks: Vec<u32> = d
            .split("level=")
            .skip(1)
            .filter_map(|s| u32::from_str_radix(&s[..8], 16).ok())
            .collect();
        banks[(irq / 32) as usize] & 1 << (irq % 32) != 0
    };
    assert!(!level(&m), "{slot}: the interrupt is off until enabled");
    let Some(Card::Anubus(c)) = m.pci_card(slot) else {
        panic!("the card");
    };
    use mac_devices::anubus_gfx::{reg, VBL_ENABLE};
    c.write(1, reg::VBLANK_IRQ, VBL_ENABLE, !0, &mut []);
    for _ in 0..3 {
        m.step_frame();
    }
    assert!(level(&m), "{slot}: the card's interrupt at input {irq}");
}

/// The cells of property `name` in a `.properties` listing: the hex words
/// on its line and the indented lines that continue it.
fn property_cells(listing: &str, name: &str) -> Vec<u32> {
    let mut cells = Vec::new();
    let mut inside = false;
    for line in listing.lines() {
        let words = if let Some(rest) = line.strip_prefix(name).filter(|r| r.starts_with(' ')) {
            inside = true;
            rest
        } else if inside && line.starts_with(' ') {
            line
        } else {
            inside = false;
            continue;
        };
        cells.extend(
            words
                .split_whitespace()
                .filter_map(|w| u32::from_str_radix(w, 16).ok()),
        );
    }
    cells
}

/// The card on the Blue and White G3, in the 66 MHz slot on bus 0.
#[test]
fn the_anubus_card_takes_ring_commands_on_the_blue_and_white() {
    let Some(image) = rom() else { return };
    anubus_ring_from_a_guest(machine(&image, 128), "J12", "/pci", "@10");
}

/// The card on the Power Mac G4 (PCI Graphics), in a 33 MHz slot behind
/// the 21154.
#[test]
fn the_anubus_card_takes_ring_commands_on_the_power_mac_g4_pci() {
    let Some(image) = rom() else { return };
    anubus_ring_from_a_guest(g4_machine(&image, 128), "J11", "/pci/@d", "@2");
}

/// The card on the Power Mac G4 (PCI Graphics) in `J10`, device 3 behind
/// the 21154.
#[test]
fn the_anubus_card_takes_ring_commands_in_j10_on_the_power_mac_g4_pci() {
    let Some(image) = rom() else { return };
    anubus_ring_from_a_guest(g4_machine(&image, 128), "J10", "/pci/@d", "@3");
}

/// The card on the Power Mac G4 (PCI Graphics) in `J9`, device 4 behind the
/// 21154.
#[test]
fn the_anubus_card_takes_ring_commands_in_j9_on_the_power_mac_g4_pci() {
    let Some(image) = rom() else { return };
    anubus_ring_from_a_guest(g4_machine(&image, 128), "J9", "/pci/@d", "@4");
}

/// Mac OS 9.2.2 on the BMac+ in Paddington, as `mac_os_hd` has it on the
/// Beige G3: Internet Explorer gets an address from DHCP and fetches a page
/// from a server on the host.
fn mac_os_9_2_2_fetches_a_page(g4: bool, scratch: &str) {
    use std::io::{Read, Write};
    let Some(image) = rom() else { return };
    let Some(card_rom) = card_rom() else { return };
    let Some((_scratch, copy)) = disk_copy(MACOS922.0, MACOS922.1, scratch) else {
        return;
    };
    let m = if g4 {
        g4_machine(&image, 128)
    } else {
        machine(&image, 128)
    };
    let mut m = with_card_and_disk(m, card_rom, &copy, ppc_g3::ULTRA_ATA_CELL);
    let mut nat = mac_devices::slirp::Nat::new();
    nat.host_only = true;
    m.nat = Some(nat);
    assert!(to_finder(&mut m).is_some(), "no Finder menu bar");
    assert!(settle(&mut m), "the desktop never settled");
    let (w, h, _) = picture(&mut m).expect("a picture");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    // "Browse the Internet" on the desktop, by its name; its start page
    // fails (no outside network), Return ends the alert, Command-L and the
    // address.
    assert!(
        m.click_at(w as i32 - 40, h as i32 - 20),
        "{:?}",
        m.pointer()
    );
    wait(&mut m, 30);
    m.type_text("Browse");
    wait(&mut m, 60);
    command_key(&mut m, 0x1F); // O
    wait(&mut m, 1200);
    shot(&mut m, &format!("{scratch}-browser"));
    let stats = m.nat.as_ref().unwrap().stats.clone();
    assert!(stats.dhcp_acks >= 1, "no address from DHCP: {stats:?}");
    m.type_text("\r");
    wait(&mut m, 120);
    command_key(&mut m, 0x25); // L
    wait(&mut m, 30);
    m.type_text(&format!("http://10.0.2.2:{port}/\r"));
    let mut server = None;
    let mut got = Vec::new();
    for _ in 0..2400 {
        wait(&mut m, 1);
        if server.is_none() {
            server = listener.accept().ok().map(|(s, _)| s);
            if let Some(s) = &server {
                s.set_nonblocking(true).unwrap();
            }
        }
        let mut buf = [0u8; 2048];
        if let Some(Ok(n)) = server.as_mut().map(|s| s.read(&mut buf)) {
            got.extend_from_slice(&buf[..n]);
        }
        if got.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let request = String::from_utf8_lossy(&got).into_owned();
    assert!(request.starts_with("GET / HTTP/1."), "{request:?}");
    let body = "<html><body><h1>Hello from the host</h1></body></html>";
    let reply = format!(
        "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut server = server.expect("the connection");
    server.write_all(reply.as_bytes()).expect("the page");
    drop(server);
    wait(&mut m, 300);
    shot(&mut m, &format!("{scratch}-page"));
    let stats = m.nat.as_ref().unwrap().stats.clone();
    assert!(stats.tcp_bytes_in > 100, "the page went back: {stats:?}");
}

#[test]
fn mac_os_9_2_2_fetches_a_page_from_the_host_over_ethernet() {
    mac_os_9_2_2_fetches_a_page(false, "g3bw-enet");
}

#[test]
fn mac_os_9_2_2_fetches_a_page_from_the_host_on_the_power_mac_g4_pci() {
    mac_os_9_2_2_fetches_a_page(true, "g4pci-enet");
}
