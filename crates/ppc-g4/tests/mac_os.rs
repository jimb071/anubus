//! The Sawtooth G4 starts Mac OS 9.2.2 from its install CD by itself and
//! reaches the Finder on a Rage 128, with the USB keyboard and mouse
//! working. Open Firmware auto-boots (no key held), loads the CD's
//! `Mac OS ROM`, and the start-up runs past every place it used to stop:
//! system error 10 (`USBShim` calling an ADB hook the ADB Manager only
//! installs when the device tree has USB), the slow heartbeat (KeyLargo's
//! timer), the L2 cache alert (the processor card's EEPROM), the thermal
//! calibration (THRM1-3) and the USB devices the Mac OS ignored (the
//! controllers' interrupt pin and root-hub power switching). Needs the
//! boot ROM (`G4_ROM`) and the Mac OS 9.2.2 CD image (`G4_MACOS_CD`,
//! default `disks/Macintosh/System Software/macos-922-uni/
//! macos-922-uni.iso`); skipped without them and in debug builds (about
//! 8 billion instructions: the desktop comes after about 4).
//!
//! Sound: the System's `'awgc'` output component binds KeyLargo's Screamer
//! (DAVBus cell at `+0x14000`, DBDMA output channel `+0x8800`, OpenPIC
//! source 9), and an alert sound comes out as stereo PCM.

use std::path::PathBuf;

fn repo(rel: &str) -> PathBuf {
    mac_core::fixtures::locate(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

fn file(var: &str, default: &str) -> Option<Vec<u8>> {
    let path = std::env::var(var)
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo(default));
    match mac_core::fixtures::read(&path) {
        Ok(b) => Some(b),
        Err(_) => {
            // (The read reported the file; the variable names another place.)
            mac_core::fixtures::skip(&format!(
                "the environment variable {var} can name another copy of that file"
            ));
            None
        }
    }
}

fn frame(m: &ppc_g4::Sawtooth) -> (u32, u32, Vec<u32>) {
    m.bus
        .rage
        .as_ref()
        .expect("card")
        .frame_xrgb()
        .expect("the CRTC is on")
}

/// The menu bar's bottom rule (row 19) is drawn: the desktop is up.
fn menu_bar(m: &ppc_g4::Sawtooth) -> bool {
    let (w, _, px) = frame(m);
    let row = &px[(19 * w) as usize..(20 * w) as usize];
    row.iter().filter(|&&p| p & 0xFF_FFFF < 0x30_3030).count() > (w as usize) * 95 / 100
}

/// Pixels that differ inside the rectangle (x0, y0)-(x1, y1).
fn changed(a: &[u32], b: &[u32], w: u32, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (y * w + x) as usize))
        .filter(|&i| a[i] != b[i])
        .count()
}

/// Run on until data translation is on. Low memory is read through the
/// processor's address translation: with the machine stopped inside the
/// nanokernel (`MSR[DR]` clear) the same addresses are physical ones, and
/// the Mac OS's globals there read as 0.
fn out_of_the_nanokernel(m: &mut ppc_g4::Sawtooth) {
    for _ in 0..1_000_000 {
        if m.cpu.msr & 0x10 != 0 {
            break;
        }
        m.run(100);
    }
}

#[test]
fn mac_os_9_2_2_starts_from_the_cd_to_the_finder_with_usb_input() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let Some(cd) = file(
        "G4_MACOS_CD",
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ) else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    assert_eq!(m.board_id(), ppc_g4::BOARD_ID);
    // The boot ROM's own ATI driver serves PCI ID 524C (Rage 128 RL).
    m.bus.attach_rage128_as(0x524C);
    // (With the FireWire controller, as the desktop builds the machine.)
    m.bus.attach_firewire();
    m.attach_cdrom(1, 0, Some(cd));
    let mut at = 0;
    while !(m.bus.rage.as_ref().is_some_and(|r| r.mode().is_some()) && menu_bar(&m)) {
        assert!(
            at < 20_000,
            "no desktop after {at} M instructions; low memory DSErrCode {:02X?}",
            m.read_logical(0xAF0, 2)
        );
        m.run(250_000_000);
        at += 250;
    }
    eprintln!("desktop after {at} M instructions");
    // Open Firmware started the Mac OS by itself: no prompt, nothing on the
    // serial port (its console is the screen).
    assert!(!m.console_text().contains("0 >"), "{}", m.console_text());
    out_of_the_nanokernel(&mut m);
    let low = m.read_logical(0, 0x3000);
    assert_eq!(low[0x2408] & 0x04, 0x04, "the USB hardware flag");
    assert_ne!(
        u16::from_be_bytes([low[0xAF0], low[0xAF1]]),
        10,
        "system error 10"
    );
    // The 60.15 Hz heartbeat: 10 guest seconds (1 billion instructions at
    // 100 MIPS) give about 600 ticks.
    let ticks = |m: &mut ppc_g4::Sawtooth| {
        out_of_the_nanokernel(m);
        let t = m.read_logical(0x16A, 4);
        u32::from_be_bytes([t[0], t[1], t[2], t[3]])
    };
    let t0 = ticks(&mut m);
    m.run(1_000_000_000);
    let t1 = ticks(&mut m);
    assert!((500..=700).contains(&(t1 - t0)), "Ticks {t0} -> {t1}");
    // The Mac OS enumerated both USB devices itself (new addresses, its own
    // SET_CONFIGURATION, the keyboard in the boot protocol).
    let kbd = m.bus.usb[0].devices[0].as_ref().expect("keyboard");
    assert_eq!(kbd.configuration, 1);
    assert_eq!(kbd.protocol, 0, "boot protocol");
    assert!(kbd.address > 2, "address {}", kbd.address);
    let mouse = m.bus.usb[0].devices[1].as_ref().expect("mouse");
    assert_eq!(mouse.configuration, 1);
    assert!(mouse.address > 2, "address {}", mouse.address);

    // The mouse moves the pointer from the top left corner.
    let (w, h, before) = frame(&m);
    assert_eq!((w, h), (800, 600));
    for _ in 0..2 {
        m.usb_mouse_event(120, 60, 0);
        m.run(300_000_000);
    }
    let (_, _, after) = frame(&m);
    assert!(
        changed(&before, &after, w, (0, 0, 40, 40)) > 20,
        "the pointer left the corner"
    );
    assert!(
        changed(&before, &after, w, (200, 100, 600, 400)) > 20,
        "the pointer arrived"
    );
    // Sound. At start-up the output component programmed the codec
    // (mutes, attenuation, 44,100 Hz, big-endian stream).
    let s = &m.bus.keylargo.screamer;
    assert!(s.codec_writes > 50, "codec commands: {}", s.codec_writes);
    assert_eq!(s.rate(), 44_100);
    assert!(!s.little_endian());
    // Command-Delete on "Late Breaking News" brings up the Finder's stop
    // alert (the disk is locked; the alert itself is silent). A click
    // outside a modal alert is answered with the alert sound.
    assert!(m.click_at(70, 90), "{:?}", m.pointer());
    m.usb_key(ppc_g4::hid::LEFT_GUI, true);
    m.run(5_000_000);
    m.usb_key(0x2A, true); // Delete
    m.run(5_000_000);
    m.usb_key(0x2A, false);
    m.usb_key(ppc_g4::hid::LEFT_GUI, false);
    m.run(300_000_000);
    let mut pcm = Vec::new();
    m.bus.keylargo.screamer.drain(&mut pcm);
    assert!(pcm.iter().all(|v| *v == 0), "silence until the beep");
    pcm.clear();
    let before = (
        m.bus.keylargo.screamer.frames_played,
        m.bus.keylargo.sound_dma[0].descriptors,
    );
    assert!(m.point_at(600, 500, 1200), "{:?}", m.pointer());
    m.usb_mouse_event(0, 0, 1);
    for _ in 0..6 {
        m.step_frame();
    }
    m.usb_mouse_event(0, 0, 0);
    for _ in 0..90 {
        m.step_frame();
        m.bus.keylargo.screamer.drain(&mut pcm);
    }
    let played = m.bus.keylargo.screamer.frames_played - before.0;
    let descriptors = m.bus.keylargo.sound_dma[0].descriptors - before.1;
    eprintln!("alert sound: {played} frames, {descriptors} descriptors");
    assert!(played >= 5_000, "frames played: {played}");
    assert!(descriptors >= 100, "descriptors: {descriptors}");
    assert!(!m.bus.keylargo.sound_dma[0].running(), "stopped again");
    let peak = |c: usize| {
        pcm.chunks(2)
            .map(|f| f[c].unsigned_abs())
            .max()
            .unwrap_or(0)
    };
    assert!(
        peak(0) > 2_000 && peak(1) > 2_000,
        "peaks {} {}",
        peak(0),
        peak(1)
    );
    let loud = pcm.chunks(2).filter(|f| f[0].unsigned_abs() > 300).count();
    assert!(loud >= 2_000, "{loud} loud frames");
    // Dismiss the alert.
    m.usb_type("\r");
    m.run(300_000_000);

    // The keyboard: typing "Ut" selects Utilities in the CD's window and
    // Command-O opens it.
    let (_, _, before) = frame(&m);
    m.usb_type("Ut");
    m.run(400_000_000);
    m.usb_key(ppc_g4::hid::LEFT_GUI, true);
    m.usb_type("o");
    m.usb_key(ppc_g4::hid::LEFT_GUI, false);
    m.run(1_500_000_000);
    let (_, _, after) = frame(&m);
    let kbd = m.bus.usb[0].devices[0].as_ref().expect("keyboard");
    assert!(kbd.delivered >= 8, "reports {}", kbd.delivered);
    assert!(
        changed(&before, &after, w, (0, 20, 420, 380)) > 20_000,
        "a window opened"
    );

    // A saved state brings this desktop back (the disc stays in the
    // drive): the same picture, and the system runs on as it did.
    let close_window = |m: &mut ppc_g4::Sawtooth| {
        m.usb_key(ppc_g4::hid::LEFT_GUI, true);
        m.usb_type("w");
        m.usb_key(ppc_g4::hid::LEFT_GUI, false);
        m.run(1_000_000_000);
        (frame(m).2, m.cpu.tb, m.cpu.vr, m.cpu.vrsave)
    };
    let state = m.save_state();
    let closed = close_window(&mut m);
    assert!(
        changed(&after, &closed.0, w, (0, 20, 420, 380)) > 20_000,
        "the window closed"
    );
    m.load_state(&state).expect("the state loads");
    assert!(frame(&m).2 == after, "the saved picture is back");
    assert!(m.save_state() == state, "the same state again");
    drop(state);
    let again = close_window(&mut m);
    assert!(again.0 == closed.0, "the window closes as it did");
    assert_eq!(
        (again.1, again.3),
        (closed.1, closed.3),
        "time base, VRSAVE"
    );
    assert!(again.2 == closed.2, "the AltiVec registers");
}

/// A USB card in PCI slot 2 (`usb@12`, probed through the `nvramrc` the
/// machine stores) with the USB mouse moved onto it: the Mac OS starts its
/// OHCI controller, enumerates the mouse and follows it, while the
/// keyboard stays on KeyLargo's `usb@18`.
#[test]
fn a_usb_mouse_on_a_pci_card_moves_the_pointer() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let Some(cd) = file(
        "G4_MACOS_CD",
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ) else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    let card = mac_devices::pci::Card::by_name("usb").expect("the USB card");
    assert!(m.insert_pci_card("2", card));
    assert!(m.sync_slot_probe(), "the nvramrc went into the blank NVRAM");
    let mouse = m.bus.usb[0].detach(1).expect("the mouse");
    m.pci_card("2")
        .and_then(|c| c.ohci())
        .expect("a USB controller")
        .attach(0, mouse);
    m.bus.attach_rage128_as(0x524C);
    m.attach_cdrom(1, 0, Some(cd));
    let mut at = 0;
    while !(m.bus.rage.as_ref().is_some_and(|r| r.mode().is_some()) && menu_bar(&m)) {
        assert!(at < 20_000, "no desktop after {at} M instructions");
        m.run(250_000_000);
        at += 250;
    }
    eprintln!("desktop after {at} M instructions");
    m.run(1_000_000_000);
    let ohci = m.pci_card("2").and_then(|c| c.ohci()).expect("the card");
    eprintln!("card: frames {} TDs {}", ohci.frames, ohci.completed);
    let mouse = ohci.devices[0].as_ref().expect("the mouse");
    assert_eq!(mouse.configuration, 1, "the Mac OS configured the mouse");
    assert!(mouse.address > 0, "address {}", mouse.address);
    // The mouse moves the pointer from the top left corner.
    let (w, _, before) = frame(&m);
    for _ in 0..2 {
        assert!(m.usb_mouse_event(120, 60, 0));
        m.run(300_000_000);
    }
    let (_, _, after) = frame(&m);
    assert!(
        changed(&before, &after, w, (0, 0, 40, 40)) > 20,
        "the pointer left the corner"
    );
    assert!(
        changed(&before, &after, w, (200, 100, 600, 400)) > 20,
        "the pointer arrived"
    );
    // The keyboard on KeyLargo's controller still works alongside.
    let kbd = m.bus.usb[0].devices[0].as_ref().expect("keyboard");
    assert_eq!(kbd.configuration, 1);
}

/// The volumes the File Manager has mounted: the names in its volume
/// control block queue (`VCBQHdr` at `$356`, the head at `$358`; a VCB's
/// name, `vcbVN`, is a Pascal string at offset 44).
fn volumes(m: &mut ppc_g4::Sawtooth) -> Vec<String> {
    out_of_the_nanokernel(m);
    let m = &*m;
    let byte = |ea: u32| -> u8 {
        m.cpu
            .translate_peek(ea, ppc_core::Access::Read, |pa| {
                (0..4).fold(0, |v, k| {
                    v << 8 | u32::from(m.bus.peek8(pa + k).unwrap_or(0))
                })
            })
            .and_then(|pa| m.bus.peek8(pa))
            .unwrap_or(0)
    };
    let long = |ea: u32| (0..4).fold(0u32, |v, k| v << 8 | u32::from(byte(ea + k)));
    let mut out = Vec::new();
    let mut vcb = long(0x358);
    while vcb != 0 && out.len() < 16 {
        let len = byte(vcb + 44).min(27);
        let name: Vec<u8> = (0..u32::from(len)).map(|k| byte(vcb + 45 + k)).collect();
        out.push(mac_core::hfs_read::mac_roman(&name));
        vcb = long(vcb);
    }
    out
}

fn double_click(m: &mut ppc_g4::Sawtooth, x: i32, y: i32) {
    assert!(m.point_at(x, y, 1200), "{:?}", m.pointer());
    for _ in 0..2 {
        m.usb_mouse_event(0, 0, 1);
        for _ in 0..4 {
            m.step_frame();
        }
        m.usb_mouse_event(0, 0, 0);
        for _ in 0..4 {
            m.step_frame();
        }
    }
}

/// Press `key` (an ADB key code) with Command (0x37) held.
fn command_key(m: &mut ppc_g4::Sawtooth, key: u8) {
    for (code, down) in [(0x37, true), (key, true), (key, false), (0x37, false)] {
        m.key_event(code, down);
        m.run(50_000_000);
    }
}

/// A G4 with the 53C875 card and its ROM in slot 3, `disk` at SCSI ID 0 on
/// it, and the Mac OS 9.2.2 CD (or, without one, `boot-device` set to the
/// card's disk), started to the Finder.
fn g4_with_a_scsi_card(
    rom: &[u8],
    card_rom: &[u8],
    cd: Option<&[u8]>,
    disk: mac_core::sparse::SparseImage,
) -> ppc_g4::Sawtooth {
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(rom));
    let mut card = mac_devices::pci::Card::by_name("scsi-53c875").unwrap();
    card.scsi()
        .unwrap()
        .targets
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(disk));
    assert!(m.insert_pci_card_with_rom("3", card, Some(card_rom.to_vec())));
    assert!(m.sync_slot_probe());
    m.bus.attach_rage128_as(0x524C);
    match cd {
        Some(cd) => m.attach_cdrom(1, 0, Some(cd.to_vec())),
        // The card's disk by unit addresses (`/pci@f2000000/@13/@0:,\:tbxi`).
        None => {
            let path = ppc_g4::scsi_card_boot_path("3", 0).unwrap();
            assert!(m.set_of_variables(&[("boot-device", &path)]));
        }
    }
    let mut at = 0;
    while !(m.bus.rage.as_ref().is_some_and(|r| r.mode().is_some()) && menu_bar(&m)) {
        assert!(at < 20_000, "no desktop after {at} M instructions");
        m.run(250_000_000);
        at += 250;
    }
    m
}

/// From the CD's Finder at 800x600: Utilities in the CD's window, Drive
/// Setup in it, the SCSI disk's row (under the CD's), Initialize...,
/// Initialize. Drive Setup stays open in front.
fn drive_setup_initializes_the_card_disk(m: &mut ppc_g4::Sawtooth) {
    double_click(m, 330, 213);
    m.run(1_500_000_000);
    assert!(m.usb_type("Drive Setup"));
    m.run(300_000_000);
    command_key(m, 0x1F);
    m.run(3_000_000_000);
    assert!(m.click_at(310, 178));
    m.run(500_000_000);
    assert!(m.click_at(490, 310));
    m.run(1_500_000_000);
    assert!(m.click_at(506, 303));
    m.run(6_000_000_000);
}

/// Press and release Return (the default button).
fn press_return(m: &mut ppc_g4::Sawtooth) {
    m.key_event(0x24, true);
    m.run(50_000_000);
    m.key_event(0x24, false);
    m.run(3_000_000_000);
}

/// After [`drive_setup_initializes_the_card_disk`]: quit Drive Setup,
/// close Utilities, open Mac OS Install from the CD's window (typing its
/// name, Command-O), take the defaults (Continue; destination "untitled",
/// the only disk it can install on; Select; Continue twice), Agree to the
/// license, Start, wait for the installation's writes to stop, Quit, and put
/// the disk away (its icon on the desktop, Command-Y, OK), which writes its
/// volume out. A copy of the CD's System Folder would not do: started from
/// another disk it stops with "only functions on the original media".
fn install_mac_os_onto_the_card_disk(m: &mut ppc_g4::Sawtooth) {
    command_key(m, 0x0C);
    m.run(1_500_000_000);
    command_key(m, 0x0D);
    m.run(1_000_000_000);
    assert!(m.usb_type("Mac OS Install"));
    m.run(500_000_000);
    command_key(m, 0x1F);
    m.run(6_000_000_000);
    for _ in 0..5 {
        press_return(m);
    }
    assert!(m.click_at(530, 366), "Agree");
    m.run(3_000_000_000);
    press_return(m);
    let written = |m: &mut ppc_g4::Sawtooth| {
        m.pci_card("3")
            .and_then(|c| c.scsi())
            .map_or(0, |s| s.targets.blocks_written)
    };
    let (mut last, mut still) = (written(m), 0);
    for _ in 0..400 {
        m.run(2_000_000_000);
        let now = written(m);
        still = if now == last { still + 1 } else { 0 };
        if still >= 4 {
            break;
        }
        last = now;
    }
    press_return(m);
    assert!(m.click_at(751, 117));
    command_key(m, 0x10);
    m.run(1_000_000_000);
    assert!(m.click_at(544, 209));
    m.run(2_000_000_000);
}

/// A Symbios 53C875 SCSI card with ATTO's ExpressPCI ROM (1.66) in slot 3
/// and a blank sparse disk at SCSI ID 0 on it. Mac OS 9.2.2 from its CD
/// loads ATTO's driver from the card's ROM (its `driver,AAPL,MacOS,PowerPC`,
/// a SCSI Manager 4.3 SIM), which tests the chip and scans the bus;
/// Drive Setup lists the disk on that bus and initializes it, which puts
/// Apple's SCSI driver and an HFS volume on it and mounts "untitled". Started
/// again from the CD with the same disk, the Mac OS loads that driver from
/// the disk at start-up and mounts the volume. Skipped without ATTO's ROM
/// in `roms/PowerPC/expansion/` (about 30 billion instructions).
#[test]
fn mac_os_mounts_a_disk_on_a_pci_scsi_card() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let dir = repo("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("scsi-53c875").expect("a card");
    let Some((_, card_rom)) = info.find_rom(&dir) else {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the scsi-53c875 card in roms/PowerPC/expansion",
        );
        return;
    };
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let Some(cd) = file(
        "G4_MACOS_CD",
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ) else {
        return;
    };
    let tmp = mac_core::fixtures::ScratchDir::new("pci-scsi");
    let image = tmp.join("scsi.hda");
    let disk = mac_core::sparse::SparseImage::create(&image, 200 << 20).unwrap();
    let mut m = g4_with_a_scsi_card(&rom, &card_rom, Some(&cd), disk);
    m.run(4_000_000_000);
    assert_eq!(volumes(&mut m), ["Mac OS 9.2.2"]);
    drive_setup_initializes_the_card_disk(&mut m);
    let scsi = m.pci_card("3").and_then(|c| c.scsi()).expect("the card");
    eprintln!(
        "Drive Setup: {} SCRIPTS instructions, {} commands, {} blocks read, {} written",
        scsi.instructions, scsi.commands, scsi.targets.blocks_read, scsi.targets.blocks_written
    );
    assert!(scsi.targets.blocks_written > 16, "the disk was written");
    assert!(
        volumes(&mut m).iter().any(|v| v == "untitled"),
        "{:?}",
        volumes(&mut m)
    );
    drop(m);

    // What Drive Setup wrote: Apple's partition map with its SCSI driver
    // and an HFS volume.
    let disk = mac_core::sparse::SparseImage::open(&image).unwrap();
    let mut block = [0u8; 512];
    disk.read_at(0, &mut block).unwrap();
    assert_eq!(&block[..2], b"ER");
    let mut kinds = Vec::new();
    for n in 1..16u64 {
        disk.read_at(n * 512, &mut block).unwrap();
        if &block[..2] != b"PM" {
            break;
        }
        kinds.push(
            String::from_utf8_lossy(&block[48..80])
                .trim_end_matches('\0')
                .to_string(),
        );
    }
    assert!(kinds.iter().any(|k| k == "Apple_Driver43"), "{kinds:?}");
    assert!(kinds.iter().any(|k| k == "Apple_HFS"), "{kinds:?}");

    // Started again with the disk: the volume is there at the Finder.
    let mut m = g4_with_a_scsi_card(&rom, &card_rom, Some(&cd), disk);
    m.run(4_000_000_000);
    let names = volumes(&mut m);
    assert!(names.iter().any(|v| v == "untitled"), "{names:?}");
    let scsi = m.pci_card("3").and_then(|c| c.scsi()).expect("the card");
    eprintln!(
        "start-up: {} commands, {} blocks read",
        scsi.commands, scsi.targets.blocks_read
    );
    drop(m);
}

/// Mac OS 9.2.2 starts from a disk on the 53C875 card, with no CD. The
/// disk is made in the guest: from the CD, Drive Setup initializes a blank
/// sparse disk (1,000 MB) on the card and Mac OS Install installs 9.2.2 on
/// it; the disk is put away. Then a G4 without the CD,
/// `boot-device` naming the card's disk: Open Firmware opens it through
/// ATTO's FCode and loads the blessed folder's `Mac OS ROM`, and the Mac OS
/// loads the card's driver and Apple's driver from the disk and reaches the
/// Finder with that disk as its only volume. `G4_SCSI_SYSTEM_DISK` names a
/// sparse image with a system to start instead (used through a copy).
/// Skipped without ATTO's ROM or the CD (about 120 billion instructions,
/// four minutes).
#[test]
fn mac_os_starts_from_a_disk_on_a_pci_scsi_card() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let dir = repo("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("scsi-53c875").expect("a card");
    let Some((_, card_rom)) = info.find_rom(&dir) else {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the scsi-53c875 card in roms/PowerPC/expansion",
        );
        return;
    };
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let tmp = mac_core::fixtures::ScratchDir::new("pci-scsi-boot");
    let image = tmp.join("system.hda");
    let volume = if let Some(system) = std::env::var_os("G4_SCSI_SYSTEM_DISK") {
        mac_core::fixtures::copy(&system, &image).unwrap();
        None
    } else {
        let Some(cd) = file(
            "G4_MACOS_CD",
            "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
        ) else {
            return;
        };
        let disk = mac_core::sparse::SparseImage::create(&image, 1000 << 20).unwrap();
        let mut m = g4_with_a_scsi_card(&rom, &card_rom, Some(&cd), disk);
        m.run(4_000_000_000);
        drive_setup_initializes_the_card_disk(&mut m);
        install_mac_os_onto_the_card_disk(&mut m);
        let scsi = m.pci_card("3").and_then(|c| c.scsi()).expect("the card");
        eprintln!(
            "Mac OS installed: {} blocks written",
            scsi.targets.blocks_written
        );
        // A full installation writes about 680,000 blocks. One that stops
        // near 231,000 is the Installer's own stop ("Problems were
        // encountered reading the source file "Big System Morsels""): its
        // engine ran out of memory (-108), which happens for some timings
        // on any destination disk (docs/ppc-g4.md, the last section). Said here, not by the start-up below
        // failing on the disk it left.
        assert!(
            scsi.targets.blocks_written > 600_000,
            "Mac OS Install stopped early ({} blocks written)",
            scsi.targets.blocks_written
        );
        assert_eq!(volumes(&mut m), ["Mac OS 9.2.2"], "the disk was put away");
        drop(m);
        Some("untitled")
    };
    let disk = mac_core::sparse::SparseImage::open(&image).unwrap();
    let mut m = g4_with_a_scsi_card(&rom, &card_rom, None, disk);
    m.run(4_000_000_000);
    let names = volumes(&mut m);
    let scsi = m.pci_card("3").and_then(|c| c.scsi()).expect("the card");
    eprintln!(
        "started from the card: volumes {names:?}, {} commands, {} blocks read",
        scsi.commands, scsi.targets.blocks_read
    );
    assert_eq!(names.len(), 1, "the card's disk alone: {names:?}");
    if let Some(v) = volume {
        assert_eq!(names[0], v);
    }
    drop(m);
}

/// A Rage 128 PCI card with its Mac expansion ROM in slot 4 beside the AGP
/// Rage 128: Open Firmware runs the card's FCode (`ATY,Rage128y@1a`), and
/// Mac OS 9.2.2 from its CD drives the card with the CD's own `ATI Driver
/// Update` as a second monitor: the desktop extends onto it at 1600x1200
/// (the largest 4:3 mode in the monitor's EDID) in millions of colours,
/// while the main screen reaches the Finder as before. Skipped without the card's ROM in `roms/PowerPC/expansion/`.
#[test]
fn the_mac_os_extends_its_desktop_onto_a_pci_rage_128() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let dir = repo("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").expect("a card");
    let Some((_, card_rom)) = info.find_rom(&dir) else {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card in roms/PowerPC/expansion",
        );
        return;
    };
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let Some(cd) = file(
        "G4_MACOS_CD",
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ) else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    let card = mac_devices::pci::Card::by_name("rage128-pci").unwrap();
    assert!(m.insert_pci_card_with_rom("4", card, Some(card_rom)));
    assert!(m.sync_slot_probe());
    m.bus.attach_rage128_as(0x524C);
    m.attach_cdrom(1, 0, Some(cd));
    let mut at = 0;
    while !(m.bus.rage.as_ref().is_some_and(|r| r.mode().is_some()) && menu_bar(&m)) {
        assert!(at < 20_000, "no desktop after {at} M instructions");
        m.run(250_000_000);
        at += 250;
    }
    m.run(1_000_000_000);
    let mac_devices::pci::Card::Rage128(r) = m.pci_card("4").expect("the card") else {
        panic!("the card");
    };
    assert!(
        r.writes > 1000,
        "the driver programmed the card: {}",
        r.writes
    );
    let (w, h, px) = r.picture().expect("a mode on the second screen");
    assert_eq!((w, h, r.depth()), (1600, 1200, 32));
    // The desktop picture: light pixels nearly everywhere, the corners
    // rounded (black).
    let light = px.iter().filter(|&&p| p & 0xFF > 0x80).count();
    assert!(
        light > px.len() * 3 / 4,
        "the desktop: {light} light pixels"
    );
    assert_eq!(px[0] & 0xFF_FFFF, 0, "a rounded corner");
    let shot = |name: &str, w: u32, h: u32, px: &[u32]| {
        if let Some(dir) = std::env::var_os("G4_SHOTS") {
            let mut ppm = format!(
                "P6
{w} {h}
255
"
            )
            .into_bytes();
            for p in px {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(PathBuf::from(dir).join(name), ppm).unwrap();
        }
    };
    shot("second-screen.ppm", w, h, &px);
    // The pointer, moved right past the main screen's edge, goes onto the
    // second screen (to the main screen's right): the Mac OS puts it in the
    // card's hardware cursor, which the card's picture shows.
    let before = px;
    for _ in 0..60 {
        m.usb_mouse_event(40, 0, 0);
        m.step_frame();
        m.step_frame();
    }
    // (It stops at the second screen's far edge; back into its middle.)
    for _ in 0..10 {
        m.usb_mouse_event(-30, 20, 0);
        m.step_frame();
        m.step_frame();
    }
    m.run(300_000_000);
    let mac_devices::pci::Card::Rage128(r) = m.pci_card("4").expect("the card") else {
        panic!("the card");
    };
    let (w, h, after) = r.picture().expect("a mode on the second screen");
    shot("second-screen-pointer.ppm", w, h, &after);
    let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert!(
        changed > 80,
        "the pointer on the second screen: {changed} pixels"
    );
}
