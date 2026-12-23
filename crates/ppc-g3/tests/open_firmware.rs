//! Boots the Beige G3 ROM to the Open Firmware prompt, on the ATI screen and
//! on the serial console, and talks Forth to it.
//!
//! No Old World G3 ROM ships with the repository (`roms/` is git-ignored).
//! Point `G3_ROM` at a 4 MB Beige G3 image, or drop a file whose name
//! contains "G3", "Gossamer" or "Beige" into `roms/PowerPC/`; otherwise the
//! tests are skipped. They are also skipped in debug builds (too slow).

use ppc_g3::BeigeG3;
use std::path::PathBuf;

fn find_rom() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("G3_ROM") {
        return Some(PathBuf::from(p));
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/PowerPC");
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase());
            n.is_some_and(|n| ["g3", "gossamer", "beige"].iter().any(|k| n.contains(k)))
        })
        .collect();
    // The Gossamer boot ROM with Open Firmware 2.0f1 (header 79D68D63) first.
    found.sort_by_key(|p| !p.to_string_lossy().to_uppercase().contains("79D68D63"));
    found.into_iter().next()
}

/// The ROM image, or `None` (with a note) when the test cannot run.
fn rom() -> Option<Vec<u8>> {
    let Some(path) = find_rom() else {
        mac_core::fixtures::skip("missing Beige G3 ROM (set G3_ROM)");
        return None;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    Some(mac_core::fixtures::read(path).expect("read ROM"))
}

fn machine(image: &[u8]) -> BeigeG3 {
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(image), "ROM must be 4 MB or smaller");
    m
}

/// Instructions allowed for the firmware to reach a prompt or answer a line.
const PROMPT: u64 = 600_000_000;

/// The ROM's power-on code plays the start-up chime before anything else
/// and waits for it: 2.35 s with ROM 79D68D63, 4.6 s with 78F57389 (626
/// and 1,220 million instructions at the real machine's rate). Run until
/// the sound output channel has played something and stays stopped.
fn past_the_chime(m: &mut BeigeG3) {
    let mut quiet = 0;
    for _ in 0..250 {
        m.run(10_000_000);
        let done = m.bus.screamer.frames_played > 0 && !m.bus.sound_dma[0].running();
        quiet = if done { quiet + 1 } else { 0 };
        if quiet >= 3 {
            return;
        }
    }
    panic!(
        "the start-up chime never ended: {} frames played",
        m.bus.screamer.frames_played
    );
}

/// Run until the serial console shows the Open Firmware prompt.
fn wait_for_serial_prompt(m: &mut BeigeG3) {
    past_the_chime(m);
    assert!(
        m.run_until_console(0, " ok\r\n0 > ", PROMPT),
        "no Open Firmware prompt on the serial console: {:?}",
        m.console_text()
    );
    // Let the line editor finish drawing the empty input line.
    m.run(2_000_000);
}

fn command(m: &mut BeigeG3, line: &str) -> String {
    let out = m
        .of_command(line, PROMPT)
        .unwrap_or_else(|| panic!("no answer to {line:?}: {:?}", m.console_text()));
    eprintln!("{out}");
    out
}

/// Without keys the firmware reads the DIMM SPD EEPROMs through Cuda, builds
/// its RAM bank list so the hash table lands in RAM (an empty list used to
/// put it at `0xCC3FE000`), probes the ATI chip, turns the MMU on and starts
/// the Mac OS (the PowerPC nanokernel's 68k emulator runs at `0x68xx_xxxx`).
#[test]
fn the_rom_boots_the_mac_os_when_no_keys_are_held() {
    let Some(image) = rom() else { return };
    let mut m = machine(&image);
    past_the_chime(&mut m);
    m.run(300_000_000);
    let i2c_reads = m
        .bus
        .cuda
        .packets
        .iter()
        .filter(|(q, a)| q.get(1) == Some(&0x25) && a.len() > 3)
        .count();
    eprintln!(
        "pc={:#010x} msr={:#x} sdr1={:#x} DIMMs read={i2c_reads} unmapped={:x?}",
        m.cpu.pc,
        m.cpu.msr,
        m.cpu.sdr1,
        &m.bus.unmapped[..m.bus.unmapped.len().min(8)]
    );
    assert!(i2c_reads >= 1, "the ROM never read a DIMM through Cuda");
    let htab = m.cpu.sdr1 & 0xFFFF_0000;
    assert!(
        (htab as usize) < m.bus.ram.len(),
        "hash table at {htab:#x} is outside the {} MB of RAM (empty bank list?)",
        m.bus.ram.len() >> 20
    );
    assert!(m.cpu.msr & 0x30 == 0x30, "the MMU is on once the OS starts");
    assert!(
        m.bus.unmapped.is_empty(),
        "stray accesses: {:x?}",
        m.bus.unmapped
    );
    assert_eq!(m.bus.cuda.key_packets, 0);
    assert_eq!(m.cpu.pc >> 24, 0x68, "the 68k emulator is running");
    assert_eq!(m.console_text(), "", "nothing on the serial port");
    // Open Firmware assigned the video chip its windows on the way.
    let a = m.bus.ati.as_ref().unwrap();
    assert_ne!(a.bar(0), 0, "frame buffer window assigned");
}

/// Command-Option-O-F held at power-on: the firmware stops in Open Firmware
/// and draws its banner and the `0 >` prompt on the ATI screen; typing on the
/// ADB keyboard is echoed there and `ttya io` moves the console to the
/// serial port.
#[test]
fn held_command_option_o_f_gives_the_prompt_on_the_screen() {
    let Some(image) = rom() else { return };
    let mut m = machine(&image);
    m.hold_keys(&ppc_g3::ADB_OPEN_FIRMWARE);
    past_the_chime(&mut m);
    let mut text = String::new();
    for _ in 0..60 {
        m.run(10_000_000);
        text = m.screen_text().unwrap_or_default();
        if text.contains("0 >") {
            break;
        }
    }
    eprintln!("screen:\n{text}");
    assert!(
        m.bus.cuda.key_packets >= 2,
        "the firmware read the held keys"
    );
    assert_eq!(m.cpu.pc >> 24, 0xFF, "still in Open Firmware");
    assert!(text.contains("Open Firmware, 2."), "banner: {text:?}");
    assert!(text.contains("TTYA IO<return>"), "serial hint: {text:?}");
    assert!(text.contains("\n ok\n0 >"), "prompt: {text:?}");
    assert_eq!(m.console_text(), "", "the console is the screen");
    // The driver programmed an 8-bit mode and a black-on-white palette.
    let a = m.bus.ati.as_ref().unwrap();
    let (w, h, bpp, _, _) = a.mode().expect("a video mode");
    assert!(w >= 640 && h >= 480 && bpp == 8, "{w}x{h} at {bpp} bits");
    let f = a.frame().unwrap();
    assert!(f.pixels.iter().filter(|p| **p == 0xFF_FFFF).count() > f.pixels.len() / 2);
    assert!(f.pixels.contains(&0), "black text");
    assert!(m.bus.unmapped.is_empty(), "stray: {:x?}", m.bus.unmapped);

    // Type on the keyboard: the line shows up on the screen.
    m.release_keys(&ppc_g3::ADB_OPEN_FIRMWARE);
    m.type_text("1 2 + .\r");
    for _ in 0..60 {
        m.run(10_000_000);
        text = m.screen_text().unwrap_or_default();
        if text.contains("1 2 + . 3") {
            break;
        }
    }
    assert!(text.contains("0 > 1 2 + . 3  ok"), "screen: {text:?}");

    // TTYA IO as the banner suggests: the prompt moves to SCC channel A.
    m.type_text("ttya io\r");
    assert!(
        m.run_until_console(0, " ok\r\n0 > ", PROMPT),
        "no prompt on serial after TTYA IO: {:?}",
        m.console_text()
    );
    m.run(2_000_000);
    let out = command(&mut m, "3 4 * .");
    assert!(out.contains("3 4 * . C  ok"), "{out:?}");
}

/// Without a display Open Firmware falls back to the serial port by itself;
/// the device tree, aliases and variables can be inspected from there.
#[test]
fn a_machine_without_a_display_gets_the_prompt_on_serial_and_answers_forth() {
    let Some(image) = rom() else { return };
    let mut m = machine(&image);
    m.bus.ati = None;
    m.hold_keys(&ppc_g3::ADB_OPEN_FIRMWARE);
    wait_for_serial_prompt(&mut m);
    let banner = ppc_g3::plain_text(&m.bus.console);
    eprintln!("{banner}");
    assert!(banner.contains("Open Firmware, 2."), "{banner:?}");
    m.release_keys(&ppc_g3::ADB_OPEN_FIRMWARE);

    let out = command(&mut m, "1 2 + .");
    assert!(out.starts_with("0 > 1 2 + . 3  ok"), "{out:?}");

    let tree = command(&mut m, "dev / ls");
    for node in [
        "/cpus@0",
        "/PowerPC,750@0",
        "/memory@0",
        "/pci@80000000",
        "/mac-io@10",
        "/escc@13000",
        "/ch-a@13020",
        "/nvram@60000",
        "/via-cuda@16000",
        "/keyboard@0,0",
    ] {
        assert!(tree.contains(node), "{node} missing from:\n{tree}");
    }
    assert!(!tree.contains("ATY,"), "no display node without the chip");

    let aliases = command(&mut m, "devalias");
    assert!(aliases.contains("/pci/mac-io/escc/ch-a"), "{aliases}");
    assert!(aliases.contains("/pci/mac-io/via-cuda/adb/keyboard"));

    let env = command(&mut m, "printenv");
    let var = |name: &str| {
        env.lines()
            .find(|l| l.starts_with(name))
            .unwrap_or_else(|| panic!("{name} missing from:\n{env}"))
            .split_whitespace()
            .skip(1)
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(var("auto-boot?"), ["true", "true"]);
    assert_eq!(var("input-device"), ["kbd", "kbd"]);
    assert_eq!(var("output-device"), ["screen", "screen"]);
    assert_eq!(var("boot-device"), ["/AAPL,ROM", "/AAPL,ROM"]);

    // An unknown word is reported and the interpreter carries on.
    let out = command(&mut m, "no-such-word");
    assert!(out.contains("unknown word"), "{out:?}");
    let out = command(&mut m, "hex 10 20 + .");
    assert!(out.contains(" 30  ok"), "{out:?}");
    assert!(m.bus.unmapped.is_empty(), "stray: {:x?}", m.bus.unmapped);
}

/// The console can be chosen in NVRAM: with `input-device` and
/// `output-device` set to `ttya` and `auto-boot?` false the machine stops at
/// the prompt on serial with no keys held, display present. `setenv` in the
/// guest rewrites the block with a checksum the host-side parser accepts.
#[test]
fn nvram_variables_select_the_serial_console_and_setenv_persists() {
    let Some(image) = rom() else { return };
    let mut m = machine(&image);
    assert!(m.set_of_variables(&[
        ("input-device", "ttya"),
        ("output-device", "ttya"),
        ("auto-boot?", "false"),
    ]));
    wait_for_serial_prompt(&mut m);
    assert_eq!(m.bus.cuda.key_packets, 0, "no keys were involved");
    let banner = ppc_g3::plain_text(&m.bus.console);
    assert!(
        !banner.contains("NV-RAM is bad"),
        "the firmware accepted the block: {banner:?}"
    );

    // The firmware read our block: printenv shows the values.
    let env = command(&mut m, "printenv output-device");
    assert!(
        env.lines().any(
            |l| l.split_whitespace().collect::<Vec<_>>() == ["output-device", "ttya", "screen"]
        ),
        "{env}"
    );
    // The display is in the tree and is what `screen` means.
    let tree = command(&mut m, "dev /pci ls");
    assert!(tree.contains("ATY,mach64_3DU"), "{tree}");
    assert!(tree.contains("/mac-io@10"), "{tree}");
    let aliases = command(&mut m, "devalias screen");
    assert!(aliases.contains("/pci/ATY,mach64_3DU"), "{aliases}");

    // setenv writes NVRAM through Heathrow; the block stays valid.
    command(&mut m, "setenv boot-file hello world");
    command(&mut m, "setenv load-base 8000");
    command(&mut m, "setenv diag-switch? true");
    let c = m.of_variables().expect("a valid block after setenv");
    assert_eq!(c.get("boot-file").as_deref(), Some("hello world"));
    assert_eq!(c.get("load-base").as_deref(), Some("8000"));
    assert_eq!(c.get("diag-switch?").as_deref(), Some("true"));
    assert_eq!(c.get("output-device").as_deref(), Some("ttya"));
    assert_eq!(c.get("auto-boot?").as_deref(), Some("false"));

    // A second machine started from that NVRAM comes up the same way.
    let mut again = machine(&image);
    again.bus.nvram = m.bus.nvram.clone();
    wait_for_serial_prompt(&mut again);
    let env = command(&mut again, "printenv boot-file");
    assert!(env.contains("hello world"), "{env}");
}

// ---- ATA disks and ATAPI discs under Open Firmware ---------------------------

/// A Beige G3 ROM by the checksum in its file name (`G3_ROM_24` overrides
/// the search for the Open Firmware 2.4 one).
fn rom_named(tag: &str) -> Option<Vec<u8>> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let path = match std::env::var_os("G3_ROM_24").filter(|_| tag == "78F57389") {
        Some(p) => PathBuf::from(p),
        None => {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/PowerPC");
            let found = std::fs::read_dir(dir).ok().and_then(|d| {
                d.flatten()
                    .map(|e| e.path())
                    .find(|p| p.to_string_lossy().to_uppercase().contains(tag))
            });
            match found {
                Some(p) => p,
                None => {
                    mac_core::fixtures::skip(&format!(
                        "missing Beige G3 ROM {tag} in roms/PowerPC"
                    ));
                    return None;
                }
            }
        }
    };
    mac_core::fixtures::read(path).ok()
}

const HELLO: &str = "Hello from an ATA disk on the Beige G3.\r";

/// An Apple-partitioned disk image (driver descriptor map, partition map, a
/// driver partition, an HFS volume "G3TEST" as partition 3) holding
/// `HELLO.TXT` and a 200 KB `BIG.BIN`.
fn hfs_disk() -> Vec<u8> {
    // One folder per call: the tests run side by side.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("g3-disk-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(dir.join("HELLO.TXT"), HELLO.repeat(40)).expect("write");
    let big: Vec<u8> = (0..200_000u32).map(|i| (i * 7 + 3) as u8).collect();
    std::fs::write(dir.join("BIG.BIN"), big).expect("write");
    // Open Firmware does not run the driver partition: any bytes will do.
    let packed = mac_core::hostpack::pack_folder(&dir, Some("G3TEST"), &[0u8; 1024], 0)
        .expect("pack the folder");
    let _ = std::fs::remove_dir_all(&dir);
    packed.hda
}

/// A machine on the serial console that stops at the prompt.
fn serial_machine(image: &[u8]) -> BeigeG3 {
    let mut m = machine(image);
    assert!(m.set_of_variables(&[
        ("input-device", "ttya"),
        ("output-device", "ttya"),
        ("auto-boot?", "false"),
    ]));
    m
}

/// Open `HELLO.TXT` on partition 3 of the first IDE drive, read 512 bytes
/// and dump the start; then `load` the big file. Returns the dump.
fn read_hello_through_open_firmware(m: &mut BeigeG3) -> String {
    // Open Firmware 2.4's mac-io node has no decode-unit word, so the path
    // names the nodes without unit addresses (the first `ide`, its `disk`).
    let opened = command(
        m,
        r#"" /pci/mac-io/ide/disk:3,\HELLO.TXT" open-dev dup u. value f"#,
    );
    assert!(
        !opened.contains("u. value f 0 "),
        "the file opens (an instance handle, not 0): {opened}"
    );
    command(m, "200 alloc-mem value b");
    let read = command(m, "b 200 \" read\" f $call-method u.");
    assert!(read.contains(" 200 "), "512 bytes read: {read}");
    let dump = command(m, "b 30 dump");
    let loaded = command(m, r"load /pci/mac-io/ide/disk:3,\BIG.BIN");
    // The 200 KB file is read in full; it is not a program, which the
    // loader says after looking at it.
    assert!(
        loaded.contains("unrecognized client program format"),
        "{loaded}"
    );
    dump
}

/// Open Firmware 2.4 reads a file from an HFS volume on an ATA hard disk:
/// its `ata-disk` driver identifies the drive and reads sectors in PIO mode
/// (CHS addressing), `mac-parts` finds partition 3 and `mac-files` the file.
#[test]
fn open_firmware_reads_a_file_from_an_ata_hard_disk() {
    let Some(image) = rom_named("78F57389") else {
        return;
    };
    let mut m = serial_machine(&image);
    m.bus.attach_disk(0, 0, hfs_disk());
    wait_for_serial_prompt(&mut m);
    let dump = read_hello_through_open_firmware(&mut m);
    assert!(dump.contains(":Hello from an AT:"), "{dump}");
    assert!(dump.contains("48 65 6C 6C 6F 20 66 72 6F 6D"), "{dump}");
    // What the drive saw: IDENTIFY DEVICE, SET FEATURES, INITIALIZE DEVICE
    // PARAMETERS and READ SECTORS; hundreds of sectors for the big file.
    let ata = &m.bus.ata[0];
    for cmd in [0xECu8, 0xEF, 0x91, 0x20] {
        assert!(
            ata.log.contains(&(0, cmd)),
            "command {cmd:02x}: {:02x?}",
            ata.log
        );
    }
    let drive = ata.drives[0].as_ref().expect("the disk");
    assert!(
        drive.blocks_read > 400,
        "{} sectors read",
        drive.blocks_read
    );
    assert!(!drive.dirty, "nothing was written");
    assert!(
        m.bus.ata[1].log.is_empty(),
        "the other channel was left alone"
    );
}

/// The same from an ATAPI CD-ROM drive: IDENTIFY PACKET DEVICE, then READ
/// (12) packets of 2048-byte blocks.
#[test]
fn open_firmware_reads_a_file_from_an_atapi_cd_rom() {
    let Some(image) = rom_named("78F57389") else {
        return;
    };
    let mut m = serial_machine(&image);
    // The drive is the first channel's master here (see the path note above).
    m.bus.attach_cdrom(0, 0, Some(hfs_disk()));
    wait_for_serial_prompt(&mut m);
    let dump = read_hello_through_open_firmware(&mut m);
    assert!(dump.contains(":Hello from an AT:"), "{dump}");
    let ata = &m.bus.ata[0];
    assert!(
        ata.log.contains(&(0, 0xA1)),
        "IDENTIFY PACKET DEVICE: {:02x?}",
        ata.log
    );
    assert!(ata.log.contains(&(0, 0xA0)), "PACKET");
    assert!(
        ata.packets.iter().any(|p| p[0] == 0xA8),
        "READ (12): {:02x?}",
        ata.packets
    );
    assert!(ata.drives[0].as_ref().expect("the drive").blocks_read > 100);
}

/// Open Firmware 2.0f1 identifies the drives on both channels when the boot
/// device is an IDE path: an ATA disk on `ide@20000`, an ATAPI drive on
/// `ide@21000` (by its $EB14 signature). (Its disk driver cannot open them:
/// it calls a `set-device-id` word the controller driver of that ROM does
/// not have.)
#[test]
fn open_firmware_2_0f1_identifies_ata_and_atapi_drives() {
    let Some(image) = rom_named("79D68D63") else {
        return;
    };
    let mut m = serial_machine(&image);
    assert!(m.set_of_variables(&[("boot-device", "ide0/disk@0:0")]));
    m.bus.attach_disk(0, 0, hfs_disk());
    m.bus.attach_cdrom(1, 0, Some(hfs_disk()));
    wait_for_serial_prompt(&mut m);
    let aliases = command(&mut m, "devalias");
    assert!(aliases.contains("/pci/mac-io/ide@20000"), "{aliases}");
    assert!(aliases.contains("/pci/mac-io/ide@21000"), "{aliases}");
    let ide0 = command(&mut m, "dev /pci/mac-io/ide@20000 ls");
    assert!(ide0.contains("[ata-disk]"), "{ide0}");
    let ide1 = command(&mut m, "dev /pci/mac-io/ide@21000 ls");
    assert!(ide1.contains("[atapi-disk]"), "{ide1}");
    let props = command(&mut m, ".properties");
    assert!(
        props.contains("0000000E 00000003"),
        "interrupts 14 and 3: {props}"
    );
    assert!(props.contains("00008C00"), "the DBDMA channel: {props}");
}

/// A USB card in PCI slot A1 (device `0x0D`): Open Firmware 2.0f1 probes
/// it, assigns its register window and builds `pci1045,c861@D` with the
/// slot's name and Heathrow interrupt 0x17 (`device_type usb`, and no
/// `pciclass` entry in `compatible`); the card's OHCI registers answer
/// there (HcRevision `0x10`).
#[test]
fn open_firmware_2_0f1_builds_a_node_for_a_usb_card_in_slot_a1() {
    let Some(image) = rom_named("79D68D63") else {
        return;
    };
    let mut m = serial_machine(&image);
    let card = ppc_g3::pci::Card::by_name("usb").expect("the USB card");
    assert!(m.insert_pci_card("A1", card));
    wait_for_serial_prompt(&mut m);
    let tree = command(&mut m, "dev / ls");
    assert!(tree.contains("/pci1045,c861@D"), "{tree}");
    let props = command(&mut m, "dev /pci/pci1045,c861@D .properties");
    assert!(props.contains("A1"), "the slot name: {props}");
    assert!(props.contains("00000017"), "AAPL,interrupts 0x17: {props}");
    assert!(props.contains("usb"), "device_type: {props}");
    let window = m.bus.slots.cards[0].card.card().config().memory_window(0);
    let (base, size) = window.expect("the firmware assigned the window");
    assert_eq!(size, 0x1000);
    use ppc_core::Bus;
    assert_eq!(m.bus.read32(base), 0x1000_0000, "HcRevision, little-endian");
}

/// An expansion ROM in `roms/PowerPC/expansion/` for the card `name`
/// (skipped, with a line saying so, when there is none).
fn card_rom(name: &str) -> Option<Vec<u8>> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../roms")
        .join(mac_core::pci_rom::EXPANSION_DIR);
    let info = ppc_g3::pci::Card::info(name).expect("a card");
    match info.find_rom(&dir) {
        Some((_, bytes)) => Some(bytes),
        None => {
            mac_core::fixtures::skip(&format!(
                "missing the expansion ROM for the {name} card in roms/{}",
                mac_core::pci_rom::EXPANSION_DIR
            ));
            None
        }
    }
}

/// A Rage 128 PCI card with its Mac expansion ROM in slot B1: Open
/// Firmware 2.0f1 sizes, enables and reads the ROM and runs its FCode,
/// which builds `ATY,Rage128y` (a display) with the slot's name and
/// Heathrow interrupt.
#[test]
fn open_firmware_2_0f1_runs_a_pci_cards_expansion_rom() {
    let Some(image) = rom_named("79D68D63") else {
        return;
    };
    let Some(card_rom) = card_rom("rage128-pci") else {
        return;
    };
    let mut m = serial_machine(&image);
    m.bus.ati = None;
    let card = ppc_g3::pci::Card::by_name("rage128-pci").unwrap();
    assert!(m.insert_pci_card_with_rom("B1", card, Some(card_rom)));
    wait_for_serial_prompt(&mut m);
    assert!(m.bus.slots.cards[0].rom_reads >= 32 * 1024);
    let props = command(&mut m, "\" /pci/ATY,Rage128y\" find-device .properties");
    for want in ["B1", "00000018", "display", "00000280"] {
        assert!(props.contains(want), "{want}: {props}");
    }
}

/// A Symbios 53C875 SCSI card with a Mac expansion ROM in slot A1: its
/// FCode builds the node with the Mac OS driver. Skipped without such a
/// ROM (none was available when this was written).
#[test]
fn open_firmware_2_0f1_builds_a_scsi_cards_node_from_its_rom() {
    let Some(image) = rom_named("79D68D63") else {
        return;
    };
    let Some(card_rom) = card_rom("scsi-53c875") else {
        return;
    };
    let mut m = serial_machine(&image);
    let card = ppc_g3::pci::Card::by_name("scsi-53c875").unwrap();
    assert!(m.insert_pci_card_with_rom("A1", card, Some(card_rom)));
    wait_for_serial_prompt(&mut m);
    let tree = command(&mut m, "dev / ls");
    assert!(tree.contains("@D"), "{tree}");
}

/// The 3dfx cards in Open Firmware 2.0f1: the Voodoo4's and Voodoo5's
/// MacVoodoo FCode in A1 builds `3dfx,Voodoo4` / `3dfx,Voodoo5`; a Voodoo2
/// (no ROM) in B1 gets a generic `pci121a,2` node. Skipped without the
/// ROMs.
#[test]
fn open_firmware_2_0f1_builds_nodes_for_the_3dfx_cards() {
    let Some(image) = rom_named("79D68D63") else {
        return;
    };
    for (card, name) in [("voodoo4", "3dfx,Voodoo4"), ("voodoo5", "3dfx,Voodoo5")] {
        let Some(card_rom) = card_rom(card) else {
            continue;
        };
        let mut m = serial_machine(&image);
        let c = ppc_g3::pci::Card::by_name(card).unwrap();
        assert!(m.insert_pci_card_with_rom("A1", c, Some(card_rom)));
        wait_for_serial_prompt(&mut m);
        let tree = command(&mut m, "dev / ls");
        assert!(tree.contains(&format!("{name}@D")), "{card}: {tree}");
    }
    let mut m = serial_machine(&image);
    let c = ppc_g3::pci::Card::by_name("voodoo2").unwrap();
    assert!(m.insert_pci_card_with_rom("B1", c, None));
    wait_for_serial_prompt(&mut m);
    let tree = command(&mut m, "dev / ls");
    assert!(tree.contains("pci121a,2@E"), "{tree}");
}
