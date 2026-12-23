//! The Sawtooth G4 boots Apple's Open Firmware 4.2.8f1 to its prompt on
//! the serial port, with Command-Option-O-F held on the USB keyboard from
//! power-on (without it Open Firmware starts the Mac OS). Needs the 1 MB
//! boot ROM (`G4_ROM`, default `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom`,
//! CRC32 `EF98482C`); skipped without it and in debug builds (billions of
//! instructions).

use std::path::PathBuf;

fn rom() -> Option<Vec<u8>> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let path = std::env::var("G4_ROM")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom")
        });
    match mac_core::fixtures::read(&path) {
        Ok(r) => Some(r),
        Err(_) => {
            mac_core::fixtures::skip(
                "the environment variable G4_ROM can name another copy of that file",
            );
            None
        }
    }
}

#[test]
fn open_firmware_4_2_8_reaches_its_prompt_on_the_serial_port() {
    let Some(image) = rom() else { return };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&image));
    // 2002-01-01 00:00 local.
    m.set_clock(1_009_843_200);
    m.hold_open_firmware_keys();
    assert!(
        m.run_until_console(0, "0 > ", 3_000_000_000),
        "no prompt; console: {}",
        m.console_text()
    );
    m.release_open_firmware_keys();
    let text = m.console_text();
    assert!(text.contains("Apple PowerMac3,1 4.2.8f1 BootROM"), "{text}");
    assert!(text.contains("Welcome to Open Firmware"), "{text}");
    assert!(text.contains("01/01/2002"), "the PMU clock: {text}");
    // A blank flash is set up; a desktop on AC power shows no battery.
    assert!(text.contains("NVRAM corrupted"), "{text}");
    assert!(!text.contains("battery"), "{text}");
    // The boot ROM sized RAM from the SPD EEPROM on UniNorth's I2C bus
    // and talked to the PMU.
    assert!(m.bus.uni_n_i2c.log.iter().any(|t| t.1 == 0xA1));
    assert!(m.bus.keylargo.pmu.history.len() > 7);

    let tree = m.of_command("dev / ls", 500_000_000).expect("ls");
    for node in [
        "/PowerPC,G4@0",
        "/uni-n@f8000000",
        "/mac-io@17",
        "/interrupt-controller@40000",
        "/escc@13000",
        "/via-pmu@16000",
        "/ata-4@1f000",
        "/nvram@fff04000",
        // With the board identity 0x23C1 the PCI bus declares its built-in
        // USB controllers, and the OHCI model answers the probe.
        "/usb@18",
        "/usb@19",
        // The virtual keyboard and mouse, enumerated by Open Firmware's
        // OHCI driver, and the 1 MB L2 cache the processor card's EEPROM
        // describes.
        "/keyboard@1",
        "/mouse@2",
        "/l2-cache",
    ] {
        assert!(tree.contains(node), "{node} missing from:\n{tree}");
    }
    let cpu = m
        .of_command("dev /cpus/PowerPC,G4@0 .properties", 500_000_000)
        .expect("cpu properties");
    assert!(cpu.contains("cpu-version             000c0209"), "{cpu}");
    assert!(cpu.contains("altivec"), "{cpu}");
    // The memory node holds the 128 MB the SPD described.
    let mem = m
        .of_command("dev /memory .properties", 500_000_000)
        .expect("memory properties");
    assert!(mem.contains("08000000"), "{mem}");
    // The power-on self test passed (the L2 test used to fail without the
    // processor card's EEPROM, and the Mac OS then reported a cache fault).
    let post = m
        .of_command("dev /diagnostics .properties", 500_000_000)
        .expect("diagnostics");
    assert!(post.contains("post-results            00000000"), "{post}");
    // Open Firmware configured the keyboard in the boot protocol.
    let kbd = m.bus.usb[0].devices[0].as_ref().expect("keyboard");
    assert_eq!((kbd.address, kbd.configuration, kbd.protocol), (1, 1, 0));
    // Typing works both ways: an NVRAM variable set and read back.
    m.of_command("setenv auto-boot? false", 500_000_000)
        .expect("setenv");
    let env = m
        .of_command("printenv auto-boot?", 500_000_000)
        .expect("printenv");
    assert!(env.contains("auto-boot?              false"), "{env}");
}

/// A machine at its prompt, with NVRAM from `nvram` if given.
fn at_prompt(image: &[u8], nvram: Option<&[u8]>) -> ppc_g4::Sawtooth {
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(image));
    if let Some(n) = nvram {
        assert!(m.load_nvram_image(n));
    }
    m.hold_open_firmware_keys();
    assert!(
        m.run_until_console(0, "0 > ", 3_000_000_000),
        "no prompt; console: {}",
        m.console_text()
    );
    m.release_open_firmware_keys();
    m
}

#[test]
fn nvram_settings_survive_reset_all_and_a_new_machine() {
    let Some(image) = rom() else { return };
    let mut m = at_prompt(&image, None);
    m.of_command("setenv auto-boot? false", 500_000_000)
        .expect("setenv");
    // reset-all commits NVRAM to the flash (erase, program, swap the two
    // 8 KB blocks) and resets through the PMU.
    let at = m.bus.keylargo.console.len();
    // Held again so that Open Firmware stops after the reset.
    m.hold_open_firmware_keys();
    m.serial_send("reset-all\r");
    assert!(
        m.run_until_console(at, "0 > ", 3_000_000_000),
        "{}",
        m.console_text()
    );
    assert_eq!(m.resets, 1);
    assert!(m.bus.flash.erases >= 1 && m.bus.flash.programs > 100);
    let after = mac_devices::console::plain_text(&m.bus.keylargo.console[at..]);
    assert!(after.contains("swapping blocks"), "{after}");
    assert!(after.contains("Welcome to Open Firmware"), "{after}");
    assert!(!after.contains("NVRAM corrupted"), "{after}");
    // The image carries the setting to another machine.
    let nvram = m.nvram_image();
    let mut m2 = at_prompt(&image, Some(&nvram));
    assert!(!m2.console_text().contains("NVRAM corrupted"));
    let env = m2
        .of_command("printenv auto-boot?", 500_000_000)
        .expect("printenv");
    assert!(env.contains("auto-boot?              false"), "{env}");
}

/// An Apple-partitioned disk image with an HFS volume "G4TEST" holding
/// `HELLO.TXT` (Open Firmware does not run the driver partition).
fn hfs_disk() -> Vec<u8> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("g4-disk-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(
        dir.join("HELLO.TXT"),
        "Hello from KeyLargo ATA.\r".repeat(40),
    )
    .expect("write");
    let packed = mac_core::hostpack::pack_folder(&dir, Some("G4TEST"), &[0u8; 1024], 0)
        .expect("pack the folder");
    let _ = std::fs::remove_dir_all(&dir);
    packed.hda
}

#[test]
fn open_firmware_lists_files_on_the_hd_and_cd_aliases() {
    let Some(image) = rom() else { return };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&image));
    // `hd` is ata-4's master, `cd` ata-3@20000's master (an ATAPI drive).
    m.attach_disk(0, 0, hfs_disk());
    m.attach_cdrom(1, 0, Some(hfs_disk()));
    m.hold_open_firmware_keys();
    assert!(
        m.run_until_console(0, "0 > ", 3_000_000_000),
        "{}",
        m.console_text()
    );
    for dev in ["hd", "cd"] {
        let out = m
            .of_command(&format!("dir {dev}:3,\\"), 3_000_000_000)
            .unwrap_or_else(|| panic!("dir {dev}: {}", m.console_text()));
        assert!(out.contains("G4TEST"), "{dev}: {out}");
        let out = m
            .of_command(&format!("load {dev}:3,\\HELLO.TXT"), 3_000_000_000)
            .unwrap_or_else(|| panic!("load {dev}: {}", m.console_text()));
        // The whole file came over ATA (1,000 bytes; the same Adler-32 from
        // both drives). `dir` on this volume shows only its name: Open
        // Firmware 4's directory walk does not list `hostpack`'s HFS catalog
        // (it lists the Mac OS 9.2.2 CD's and an HFS+ disk's).
        assert!(
            out.contains("load-size=3e8 adler32=f15148a8"),
            "{dev}: {out}"
        );
    }
}

#[test]
fn open_firmware_draws_its_console_on_a_rage_128() {
    let Some(image) = rom() else { return };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&image));
    // The boot ROM's own ATI driver serves the Rage 128 with PCI ID 524C
    // (the AGP Rage 128 Pro, 5046, brings its driver in the card's ROM).
    m.bus.attach_rage128_as(0x524C);
    m.hold_open_firmware_keys();
    m.run(1_200_000_000);
    let rage = m.bus.rage.as_ref().expect("card");
    let (w, h, px) = rage.frame_xrgb().expect("the CRTC is on");
    assert_eq!((w, h), (800, 600));
    // White background with black text in the top part (the banner).
    let dark = px[..(w * 200) as usize].iter().filter(|&&p| p == 0).count();
    let light = px.iter().filter(|&&p| p == 0x00FF_FFFF).count();
    assert!(dark > 1000, "text pixels: {dark}");
    assert!(light > (w * h / 2) as usize, "background: {light}");
    // Nothing went to the serial port: the console is the screen.
    assert!(
        !m.console_text().contains("Welcome"),
        "{}",
        m.console_text()
    );
}

#[test]
fn open_firmware_starts_the_mac_os_when_no_key_is_held() {
    let Some(image) = rom() else { return };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&image));
    // `auto-boot?` is true: with nothing to boot from, Open Firmware looks
    // for a system instead of stopping at its prompt. (It used to stop on
    // every start: the programmer's button GPIO read as held, which also
    // reset its settings with `auto-boot?` false.)
    m.run(2_000_000_000);
    let text = m.console_text();
    assert!(!text.contains("0 >"), "{text}");
    assert!(!text.contains("To continue booting"), "{text}");
    let button = ppc_g4::keylargo::GPIO_PROGRAMMER_BUTTON as u32;
    assert_eq!(
        m.bus.keylargo.read(button, 1, &mut []) & 2,
        2,
        "the programmer's button reads released"
    );
}

/// Each preset's processor card, clock and memory as Open Firmware reports
/// them (the Rage 128 left out so the console stays on the serial port).
#[test]
fn the_presets_show_their_processor_clock_and_memory_in_open_firmware() {
    let Some(image) = rom() else { return };
    for p in &ppc_g4::presets::PRESETS {
        let mut m = ppc_g4::Sawtooth::new(p.ram_mb);
        m.set_cpu_model(p.cpu);
        assert!(m.set_cpu_mhz(p.mhz));
        m.bus.mips = 100;
        assert!(m.load_rom(&image));
        m.hold_open_firmware_keys();
        assert!(m.run_until_console(0, "0 > ", 3_000_000_000), "{}", p.id);
        m.release_open_firmware_keys();
        let node = if p.cpu == ppc_core::CpuModel::Ppc750 {
            "PowerPC,750@0"
        } else {
            "PowerPC,G4@0"
        };
        let cpu = m
            .of_command(&format!("dev /cpus/{node} .properties"), 500_000_000)
            .expect("cpu");
        let hz = format!("clock-frequency         {:08x}", p.mhz * 1_000_000);
        assert!(cpu.contains(&hz), "{}: {cpu}", p.id);
        let mem = m
            .of_command("dev /memory .properties", 500_000_000)
            .expect("memory");
        assert!(
            mem.contains(&format!("{:08x}", p.ram_mb << 20)),
            "{}: {mem}",
            p.id
        );
    }
}

/// The folder of PCI cards' expansion ROMs.
fn expansion_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../roms")
        .join(mac_core::pci_rom::EXPANSION_DIR)
}

/// An expansion ROM in `roms/PowerPC/expansion/` for the card `name`
/// (skipped, with a line saying so, when there is none).
fn card_rom(name: &str) -> Option<Vec<u8>> {
    let info = mac_devices::pci::Card::info(name).expect("a card");
    match info.find_rom(&expansion_dir()) {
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

/// A Rage 128 PCI card with its Mac expansion ROM in slot 2: Open Firmware
/// sizes the ROM window from the image (128 KB for the 74 KB image),
/// enables it, reads the image and runs its FCode, which builds
/// `ATY,Rage128y@12` (a display, with the ROM's own properties) and makes
/// it the `screen`. The console is kept on the serial port through the
/// NVRAM; without that the firmware's banner comes up on the card's
/// screen. (The dump in hand is cut at 32 KB, inside the Mac OS driver's
/// strings: there is no `driver,AAPL,MacOS,PowerPC`.)
#[test]
fn open_firmware_runs_a_pci_cards_expansion_rom() {
    let (Some(image), Some(card_rom)) = (rom(), card_rom("rage128-pci")) else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(128);
    assert!(m.load_rom(&image));
    assert!(m.set_of_variables(&[("input-device", "ttya"), ("output-device", "ttya")]));
    let card = mac_devices::pci::Card::by_name("rage128-pci").unwrap();
    assert!(m.insert_pci_card_with_rom("2", card, Some(card_rom.clone())));
    assert!(m.sync_slot_probe());
    m.hold_open_firmware_keys();
    assert!(
        m.run_until_console(0, "0 > ", 3_000_000_000),
        "{}",
        m.console_text()
    );
    m.release_open_firmware_keys();
    let p = &m.bus.bridges[1].slots.cards[0];
    assert!(
        p.rom_reads >= 32 * 1024,
        "the image was read: {}",
        p.rom_reads
    );
    let tree = m.of_command("dev /pci@f2000000 ls", 500_000_000).unwrap();
    assert!(tree.contains("/ATY,Rage128y@12"), "{tree}");
    let props = m
        .of_command("dev /pci@f2000000/ATY,Rage128y .properties", 500_000_000)
        .unwrap();
    for want in [
        "ATY,Rage128",
        "device_type             display",
        "312e3635",
        "00000280",
    ] {
        assert!(props.contains(want), "{want}: {props}");
    }
    let alias = m.of_command("devalias screen", 500_000_000).unwrap();
    assert!(alias.contains("ATY,Rage128y@12"), "{alias}");

    // Without the NVRAM's console settings the banner is drawn on the card.
    let mut m = ppc_g4::Sawtooth::new(128);
    assert!(m.load_rom(&image));
    let card = mac_devices::pci::Card::by_name("rage128-pci").unwrap();
    assert!(m.insert_pci_card_with_rom("2", card, Some(card_rom)));
    m.sync_slot_probe();
    m.hold_open_firmware_keys();
    let text = |m: &ppc_g4::Sawtooth| {
        let mac_devices::pci::Card::Rage128(r) = &m.bus.bridges[1].slots.cards[0].card else {
            panic!("the card");
        };
        r.picture().map(|(w, h, px)| {
            let first = px[0];
            (w, h, px.iter().filter(|&&p| p != first).count())
        })
    };
    let mut at = 0;
    while text(&m).is_none_or(|t| t.2 < 2000) {
        assert!(at < 6000, "no text on the card's screen: {:?}", text(&m));
        m.run(250_000_000);
        at += 250;
    }
    let (w, h, _) = text(&m).unwrap();
    assert_eq!((w, h), (640, 480));
    assert!(
        !m.console_text().contains("0 >"),
        "the serial port stays quiet"
    );
}

/// A Symbios 53C875 SCSI card with a Mac expansion ROM in slot 3: Open
/// Firmware runs its FCode and builds the card's node with the Mac OS
/// driver. Skipped without such a ROM in `roms/PowerPC/expansion/`
/// (none was available when this was written).
#[test]
fn open_firmware_builds_a_scsi_cards_node_from_its_rom() {
    let (Some(image), Some(card_rom)) = (rom(), card_rom("scsi-53c875")) else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(128);
    assert!(m.load_rom(&image));
    let card = mac_devices::pci::Card::by_name("scsi-53c875").unwrap();
    assert!(m.insert_pci_card_with_rom("3", card, Some(card_rom)));
    assert!(m.sync_slot_probe());
    m.hold_open_firmware_keys();
    assert!(m.run_until_console(0, "0 > ", 3_000_000_000));
    m.release_open_firmware_keys();
    let tree = m.of_command("dev /pci@f2000000 ls", 500_000_000).unwrap();
    assert!(tree.contains("@13"), "{tree}");
    let props = m
        .of_command("dev /pci@f2000000/@13 .properties", 500_000_000)
        .unwrap();
    assert!(props.contains("driver,AAPL,MacOS,PowerPC"), "{props}");
}

/// The Voodoo4 4500's and Voodoo5 5500's Mac ROMs (MacVoodoo's) in slot 3:
/// Open Firmware runs their FCode, which builds `3dfx,Voodoo4` /
/// `3dfx,Voodoo5` with its Mac OS driver; the console stays on the serial
/// port. Skipped without the ROMs in `roms/PowerPC/expansion/`.
#[test]
fn open_firmware_runs_the_voodoo4_and_voodoo5_roms() {
    let Some(image) = rom() else {
        return;
    };
    for (card, name) in [("voodoo4", "3dfx,Voodoo4"), ("voodoo5", "3dfx,Voodoo5")] {
        let Some(card_rom) = card_rom(card) else {
            continue;
        };
        let mut m = ppc_g4::Sawtooth::new(128);
        assert!(m.load_rom(&image));
        let c = mac_devices::pci::Card::by_name(card).unwrap();
        assert!(m.insert_pci_card_with_rom("3", c, Some(card_rom)));
        assert!(m.sync_slot_probe());
        // The console on the serial port, not the card's screen.
        assert!(m.set_of_variables(&[("output-device", "ttya"), ("input-device", "ttya")]));
        m.hold_open_firmware_keys();
        assert!(m.run_until_console(0, "0 > ", 3_000_000_000), "{card}");
        m.release_open_firmware_keys();
        let tree = m.of_command("dev /pci@f2000000 ls", 500_000_000).unwrap();
        assert!(tree.contains(&format!("{name}@13")), "{card}: {tree}");
        let props = m
            .of_command("dev /pci@f2000000/@13 .properties", 500_000_000)
            .unwrap();
        assert!(
            props.contains("driver,AAPL,MacOS,PowerPC"),
            "{card}: {props}"
        );
        assert!(
            props.contains("0000121a") && props.contains("00000009"),
            "{props}"
        );
    }
}

/// A Voodoo2 (no expansion ROM) in slot 4: Open Firmware probes it and
/// makes its generic node, `pci121a,2`, class 040000, which the Mac OS
/// drivers find it by. Needs only the boot ROM.
#[test]
fn open_firmware_makes_a_node_for_a_voodoo2() {
    let Some(image) = rom() else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(128);
    assert!(m.load_rom(&image));
    let c = mac_devices::pci::Card::by_name("voodoo2").unwrap();
    assert!(m.insert_pci_card_with_rom("4", c, None));
    assert!(m.sync_slot_probe());
    m.hold_open_firmware_keys();
    assert!(m.run_until_console(0, "0 > ", 3_000_000_000));
    m.release_open_firmware_keys();
    let tree = m.of_command("dev /pci@f2000000 ls", 500_000_000).unwrap();
    assert!(tree.contains("pci121a,2@1a"), "{tree}");
    let props = m
        .of_command("dev /pci@f2000000/@1a .properties", 500_000_000)
        .unwrap();
    assert!(props.contains("00040000"), "{props}");
}

/// The device tree a Mac OS X boot loader (BootX) and kernel read, as
/// Apple's firmware builds it for this machine: the model and firmware
/// version, the built-in FireWire controller as `firewire@e` on the
/// internal bus (the firmware's own driver names it once it has written
/// the GUID, tested the PHY and found the bus empty), its interrupt in
/// the bridge's map, the graphics card, `/chosen` and the boot device.
#[test]
fn the_tree_mac_os_x_reads_has_the_model_firewire_the_display_and_chosen() {
    let Some(image) = rom() else { return };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&image));
    assert!(m.set_of_variables(&[("input-device", "ttya"), ("output-device", "ttya")]));
    m.bus.attach_rage128_as(0x524C);
    m.bus.attach_gmac();
    m.bus.attach_firewire();
    m.attach_cdrom(1, 0, None);
    m.hold_open_firmware_keys();
    assert!(
        m.run_until_console(0, "0 > ", 3_000_000_000),
        "{}",
        m.console_text()
    );
    m.release_open_firmware_keys();
    let banner = m.console_text();
    assert!(
        banner.contains("Apple PowerMac3,1 4.2.8f1 BootROM"),
        "{banner}"
    );
    let mut ask = |c: &str| m.of_command(c, 1_500_000_000).unwrap_or_default();
    // Each property's name, then its value's words.
    let has = |text: &str, words: &[&str]| {
        text.lines()
            .any(|l| l.split_whitespace().collect::<Vec<_>>() == words)
    };

    let root = ask("dev / .properties");
    assert!(has(&root, &["model", "PowerMac3,1"]), "{root}");
    assert!(has(&root, &["compatible", "PowerMac3,1"]), "{root}");
    for name in ["MacRISC2", "MacRISC", "Power Macintosh"] {
        assert!(root.lines().any(|l| l.trim() == name), "{name}: {root}");
    }
    let openprom = ask("dev /openprom .properties");
    assert!(
        has(&openprom, &["model", "OpenFirmware", "3"]),
        "{openprom}"
    );

    let internal = ask("dev /pci@f4000000 ls");
    assert!(internal.contains("/firewire@e"), "{internal}");
    assert!(internal.contains("/ethernet@f"), "{internal}");
    let fw = ask("dev /pci@f4000000/firewire .properties");
    for words in [
        ["name", "firewire"],
        ["device_type", "ieee1394"],
        ["vendor-id", "0000106b"],
        ["device-id", "00000018"],
        ["class-code", "000c0010"],
        ["compatible", "pci106b,18"],
    ] {
        assert!(has(&fw, &words), "{words:?}: {fw}");
    }
    // The 4 KB of registers, where the firmware put them.
    assert!(
        has(
            &fw,
            &[
                "assigned-addresses",
                "82007010",
                "00000000",
                "f5000000",
                "00000000",
                "00001000"
            ]
        ),
        "{fw}"
    );
    // The GUID the firmware made from the machine's Ethernet address and
    // wrote to the controller.
    let guid = fw
        .lines()
        .find(|l| l.starts_with("local-guid"))
        .map(|l| l.split_whitespace().skip(1).collect::<String>())
        .unwrap_or_default();
    let chip = m.bus.firewire.as_ref().expect("attached");
    assert_eq!(
        guid,
        format!("{:08x}{:08x}", chip.peek(0x24), chip.peek(0x28)),
        "{fw}"
    );
    assert_ne!(chip.peek(0x24), 0);
    assert!(chip.resets > 0, "the firmware reset the bus");
    // Device 14 (`7000`), pin A, is OpenPIC source 0x28.
    let mut ask = |c: &str| m.of_command(c, 1_500_000_000).unwrap_or_default();
    let bridge = ask("dev /pci@f4000000 .properties");
    let map: Vec<&str> = bridge
        .lines()
        .skip_while(|l| !l.starts_with("interrupt-map "))
        .take(2)
        .flat_map(|l| l.split_whitespace())
        .collect();
    assert_eq!(
        map.get(1..8),
        Some(&["00007000", "00000000", "00000000", "00000000", map[5], "00000028", "00000001"][..]),
        "{bridge}"
    );
    assert_eq!(ppc_g4::firewire::IRQ, 0x28);
    let alias = ask("devalias");
    assert!(has(&alias, &["fw", "/pci@f4000000/firewire"]), "{alias}");
    assert!(
        has(&alias, &["screen", "/pci@f0000000/ATY,Rage128k@10"]),
        "{alias}"
    );

    let chosen = ask("dev /chosen .properties");
    for name in [
        "stdin",
        "stdout",
        "memory",
        "mmu",
        "cpu",
        "nvram",
        "bootpath",
        "bootargs",
        "interrupt-controller",
    ] {
        assert!(
            chosen
                .lines()
                .any(|l| l.split_whitespace().next() == Some(name)),
            "{name}: {chosen}"
        );
    }
    let memory = ask("dev /memory .properties");
    assert!(has(&memory, &["reg", "00000000", "08000000"]), "{memory}");
    let options = ask("dev /options .properties");
    assert!(has(&options, &["boot-device", r"hd:,\\:tbxi"]), "{options}");
}

/// 1, 1.5 and 2 GB: one 512 MB DIMM per slot, and Open Firmware's `/memory`
/// holds it all (its `reg` is one (base, size) pair per DIMM bank).
#[test]
fn open_firmware_sees_one_to_two_gigabytes() {
    let Some(image) = rom() else { return };
    for mb in [1024usize, 1536, 2048] {
        let mut m = ppc_g4::Sawtooth::new(mb);
        m.bus.mips = 100;
        assert!(m.load_rom(&image));
        m.hold_open_firmware_keys();
        assert!(m.run_until_console(0, "0 > ", 3_000_000_000), "{mb} MB");
        m.release_open_firmware_keys();
        let mem = m
            .of_command("dev /memory .properties", 500_000_000)
            .expect("memory");
        // One (base, size) per 512 MB DIMM, end to end from 0: 2 GB ends
        // at 0x7FFF_FFFF, below the PCI windows.
        for i in 0..mb / 512 {
            let bank = format!("{:08x}  20000000", i * 0x2000_0000);
            assert!(
                mem.contains(&bank),
                "{mb} MB: no bank {bank}:
{mem}"
            );
        }
        let slots = mem.matches("SDRAM").count();
        assert_eq!(slots, mb / 512, "{mb} MB: {mem}");
        let post = m
            .of_command("dev /diagnostics .properties", 500_000_000)
            .expect("diagnostics");
        assert!(
            post.contains("post-results            00000000"),
            "{mb} MB: {post}"
        );
    }
}
