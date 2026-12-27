//! The Anubus Virtual Display (`anubus-gfx`) under Mac OS 9.2.2 on the
//! Sawtooth G4, started from a disk made for the test: the System Folder of
//! an installed Mac OS 9.2.2 (`G4_SYSTEM_DISK`, default
//! `disks/G4_9.2.2_Sparse_2047MB_ID0.hda`, read only) packed into a new HFS
//! volume behind that disk's ATA driver partitions. Skipped without the
//! disk or the ROM, and in debug builds.

use std::path::PathBuf;

use mac_core::hfs_tree::TreeDir;
use mac_devices::pci::{Card, PciCard};

fn repo(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

/// The boot blocks (the first 1024 bytes) of the first `Apple_HFS`
/// partition of a partitioned disk.
fn boot_blocks(disk: &mac_core::sparse::SparseImage) -> Option<[u8; 1024]> {
    let mut block = [0u8; 512];
    for n in 1..64u64 {
        disk.read_at(n * 512, &mut block).ok()?;
        if &block[..2] != b"PM" {
            break;
        }
        if &block[48..57] == b"Apple_HFS" {
            let start = u64::from(u32::from_be_bytes(block[8..12].try_into().ok()?));
            let mut bb = [0u8; 1024];
            disk.read_at(start * 512, &mut bb).ok()?;
            return (&bb[..2] == b"LK").then_some(bb);
        }
    }
    None
}

/// A start-up disk: the installed system's System Folder in a new blessed
/// HFS volume behind the source disk's ATA driver partitions.
fn system_disk() -> Option<Vec<u8>> {
    let src = std::env::var_os("G4_SYSTEM_DISK")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo("disks/G4_9.2.2_Sparse_2047MB_ID0.hda"));
    if !mac_core::fixtures::exists(&src) {
        return None;
    }
    let image = mac_core::sparse::SparseImage::open_read_only(&src).ok()?;
    let vol = mac_core::hfs_read::Volume::open(&image).ok()?;
    let id = vol.children(2).find(|e| e.name == "System Folder")?.id;
    // A folder of this test's own: the tests run at once, and a shared one
    // was removed under another's export (the test then skipped).
    let tmp = mac_core::fixtures::ScratchDir::new("anubus-system");
    mac_core::hfs_read::export(&vol, &[id], tmp.path());
    let (mut system, _) = mac_core::hostpack::load_folder(&tmp.join("System Folder")).ok()?;
    drop(tmp);
    system.name = "System Folder".into();
    let root = TreeDir {
        name: "Anubus Test".into(),
        files: Vec::new(),
        dirs: vec![system],
    };
    let mut hfs = mac_core::hfs_tree::build_tree_free("Anubus Test", &root, 0, 64 << 20).ok()?;
    drop(root);
    hfs[..1024].copy_from_slice(&boot_blocks(&image)?);
    let head = mac_core::hda::ata_driver_head_of_file(&src)?;
    mac_core::hda::build_hda_on_head(&head, &hfs, "Anubus Test").ok()
}

/// A menu bar in an XRGB picture `w` wide: its bottom line (row 19) nearly
/// all dark, the bar above it (row 4) mostly light.
fn has_menu_bar(w: u32, px: &[u32]) -> bool {
    let row = |y: u32| px.get((y * w) as usize..((y + 1) * w) as usize);
    let (Some(line), Some(bar)) = (row(19), row(4)) else {
        return false;
    };
    let dark = |p: &&u32| **p & 0xFF_FFFF < 0x30_3030;
    line.iter().filter(dark).count() > (w as usize) * 95 / 100
        && bar.iter().filter(|p| !dark(p)).count() > (w as usize) / 2
}

fn save(name: &str, w: u32, h: u32, px: &[u32]) {
    if let Some(dir) = std::env::var_os("G4_SHOTS") {
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in px {
            ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        std::fs::write(PathBuf::from(dir).join(name), ppm).unwrap();
    }
}

/// A G4 with the card in slot 4, started from `disk` and run for `g`
/// thousand million instructions. `rage`: the AGP Rage 128 is there too
/// (the card is then the second screen). `preferred`: the size the driver
/// opens at, as the Mac OS's saved configuration.
fn boot(
    disk: Vec<u8>,
    rom: &[u8],
    rage: bool,
    preferred: Option<(u32, u32)>,
    g: u64,
) -> ppc_g4::Sawtooth {
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(rom));
    // (The built-in Ethernet and FireWire, as the application builds the
    // machine: with FireWire Open Firmware sees a later UniNorth.)
    m.bus.attach_gmac();
    m.bus.attach_firewire();
    let mut card = Card::by_name("anubus-gfx").unwrap();
    // (With its 3D engine, as the application builds it: a second
    // function the Mac OS has no driver for here, and leaves alone.)
    if let Card::Anubus(c) = &mut card {
        c.set_3d(true);
    }
    if let (Card::Anubus(c), Some((w, h))) = (&mut card, preferred) {
        assert!(c.start_at(w, h));
    }
    assert!(m.insert_pci_card("4", card));
    assert!(m.sync_slot_probe());
    m.attach_usb_hid();
    if rage {
        m.bus.attach_rage128_as(0x524C);
    }
    m.attach_disk(0, 0, disk);
    m.run(g * 1_000_000_000);
    m
}

/// The card's picture and what the driver was asked.
fn report(m: &mut ppc_g4::Sawtooth, name: &str) -> (u32, u32, Vec<u32>) {
    let mut out = Vec::new();
    let shot = m.bus.bridges[1].slots.second_screen(&mut out);
    let (w, h) = shot.flatten().unwrap_or((0, 0));
    if w > 0 {
        save(&format!("{name}.ppm"), w, h, &out);
    }
    let Some(Card::Anubus(c)) = m.pci_card("4") else {
        panic!("the card");
    };
    let mut seen = std::collections::BTreeMap::new();
    for t in &c.driver.trace {
        *seen.entry(*t).or_insert(0u32) += 1;
    }
    eprintln!(
        "{name}: {w}x{h}, mode {:?}, {} driver calls: {seen:?}; handler {} (set-up {:?}), {} blanks",
        c.mode(),
        c.driver.calls,
        c.driver.handler,
        c.driver.setup,
        c.driver.blanks
    );
    (w, h, out)
}

fn fixtures() -> Option<(Vec<u8>, Vec<u8>)> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let rom =
        mac_core::fixtures::read(repo("roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom")).ok()?;
    let Some(disk) = system_disk() else {
        mac_core::fixtures::skip(
            "missing an installed Mac OS 9.2.2 disk for the system (G4_SYSTEM_DISK)",
        );
        return None;
    };
    Some((rom, disk))
}

/// Beside the Rage 128 the card is the Mac OS's second screen: Open
/// Firmware runs the card's FCode, the Mac OS loads the driver from the
/// node's `driver,AAPL,MacOS,PowerPC`, opens it and draws the desktop
/// pattern in the card's memory.
#[test]
fn mac_os_opens_the_anubus_display() {
    let Some((rom, disk)) = fixtures() else {
        return;
    };
    let mut m = boot(disk, &rom, true, None, 12);
    let (_, _, px) = report(&mut m, "anubus-second");
    let Some(Card::Anubus(c)) = m.pci_card("4") else {
        panic!("the card");
    };
    assert!(c.driver.open, "the Mac OS opened the driver");
    assert!(c.enabled());
    let purple = px
        .iter()
        .filter(|&&p| (p & 0xFF) > 0x80 && (p & 0xFF) > (p >> 16 & 0xFF))
        .count();
    assert!(
        purple > px.len() * 3 / 4,
        "the desktop on the card ({purple} of {} pixels)",
        px.len()
    );
}

/// Without the Rage 128 the card is the only display: the Finder's menu
/// bar is on it, at the size the driver opened with (1920x1080 in
/// millions of colours), and the pointer moves.
#[test]
fn mac_os_starts_on_the_anubus_display_alone() {
    let Some((rom, disk)) = fixtures() else {
        return;
    };
    let mut m = boot(disk, &rom, false, Some((1920, 1080)), 12);
    let (w, h, px) = report(&mut m, "anubus-alone");
    assert_eq!((w, h), (1920, 1080));
    assert!(has_menu_bar(w, &px), "the Finder's menu bar");
    // The pointer moves in this screen's blanking tasks, which run from
    // the driver's interrupt handler, and the Mac OS draws it (an arrow:
    // black outline, some 50 pixels of it).
    assert!(m.point_at(960, 540, 1200), "the pointer follows the mouse");
    for _ in 0..30 {
        m.step_frame();
    }
    let (_, _, px) = report(&mut m, "anubus-pointer");
    let dark = (540..556)
        .flat_map(|y| (960..972).map(move |x| (x, y)))
        .filter(|&(x, y)| px[y * 1920 + x] & 0xFF_FFFF < 0x30_3030)
        .count();
    assert!(dark > 30, "the pointer drawn where it is ({dark} pixels)");
    let Some(Card::Anubus(c)) = m.pci_card("4") else {
        panic!("the card");
    };
    assert!(c.driver.handler, "the interrupt handler installed");
    assert!(c.driver.blanks > 1000, "blanks handed to the Mac OS");
}

/// The Monitors control panel on the card's own screen: it lists the
/// card's sizes and depths, and a click on one switches to it (1024x768
/// in millions to 1600x1200, then to 256 colours, whose colour table the
/// Mac OS loads).
#[test]
fn monitors_switches_the_size_and_the_depth() {
    let Some((rom, disk)) = fixtures() else {
        return;
    };
    let mut m = boot(disk, &rom, false, Some((1024, 768)), 12);
    let wait = |m: &mut ppc_g4::Sawtooth, frames: u32| {
        for _ in 0..frames {
            m.step_frame();
        }
    };
    // The Apple menu, Control Panels, Monitors.
    m.click_at(15, 10);
    wait(&mut m, 90);
    m.point_at(100, 105, 1200);
    wait(&mut m, 90);
    m.point_at(230, 105, 1200);
    wait(&mut m, 90);
    m.click_at(250, 407);
    wait(&mut m, 600);
    report(&mut m, "anubus-monitors");
    // "1600 x 1200, 60Hz" in the Resolution list.
    m.click_at(566, 491);
    wait(&mut m, 300);
    let (w, h, px) = report(&mut m, "anubus-1600");
    assert_eq!((w, h), (1600, 1200), "the size chosen in Monitors");
    assert!(has_menu_bar(w, &px));
    // "256" in the Color Depth list.
    m.click_at(373, 390);
    wait(&mut m, 300);
    let (w, h, px) = report(&mut m, "anubus-256");
    assert_eq!((w, h), (1600, 1200));
    assert!(has_menu_bar(w, &px), "drawn through the colour table");
    let Some(Card::Anubus(c)) = m.pci_card("4") else {
        panic!("the card");
    };
    assert_eq!(
        c.mode().format,
        mac_devices::anubus_gfx::PixelFormat::Clut8,
        "the depth chosen in Monitors"
    );
}

/// Run a payload at `at` in real mode (translation and interrupts off)
/// until it reaches its last word (`b .`): the host's seconds and the
/// guest's instructions (to within 256).
fn run_payload(m: &mut ppc_g4::Sawtooth, at: u32, code: &[u32]) -> (f64, u64) {
    for (k, w) in code.iter().enumerate() {
        let a = at as usize + 4 * k;
        m.bus.ram[a..a + 4].copy_from_slice(&w.to_be_bytes());
    }
    // (Code compiled from these addresses before is stale now.)
    m.cpu.invalidate_code(at, 4 * code.len() as u32);
    let end = at + 4 * (code.len() as u32 - 1);
    m.cpu.pc = at;
    m.cpu.msr &= !(0x8000 | 0x30);
    let (t, n) = (std::time::Instant::now(), m.cpu.instructions);
    // (Steps of 256 instructions: the count is the payload's to within
    // that many turns of its last `b .`.)
    for _ in 0..10_000_000 {
        if m.cpu.pc == end {
            return (t.elapsed().as_secs_f64(), m.cpu.instructions - n);
        }
        m.run(256);
    }
    panic!("the payload did not finish: pc {:08X}", m.cpu.pc);
}

/// The command ring from a guest: on a G4 at Open Firmware's prompt, with
/// the card in slot 4 beside a Radeon 7500 on the AGP bus, PowerPC code in
/// RAM (no system) fills rectangles through the ring, and then the same
/// fills through the Radeon's registers. Checks that the firmware gave
/// the card its windows, that every command ran, and the pixels; prints
/// what each way cost the host and the guest. Needs only the boot ROM.
#[test]
fn a_guest_draws_through_the_command_ring_and_through_the_radeon() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Ok(rom) = mac_core::fixtures::read(repo("roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom"))
    else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    // (The firmware's console on the serial port, with two display cards.)
    assert!(m.set_of_variables(&[("input-device", "ttya"), ("output-device", "ttya")]));
    assert!(m.insert_pci_card("4", Card::by_name("anubus-gfx").unwrap()));
    assert!(m.sync_slot_probe());
    m.bus
        .attach_rage128_as(mac_devices::rage128::radeon::DEVICE);
    m.hold_open_firmware_keys();
    assert!(
        m.run_until_console(0, "0 > ", 3_000_000_000),
        "no prompt; console: {}",
        m.console_text()
    );
    m.release_open_firmware_keys();
    // The card as Open Firmware found it: its node and its two windows.
    let tree = m.of_command("dev /pci@f2000000 ls", 500_000_000).unwrap();
    assert!(tree.contains("@1a"), "no node for slot 4: {tree}");
    let Some(Card::Anubus(c)) = m.pci_card("4") else {
        panic!("the card");
    };
    let fb = c.frame_base().expect("BAR 0 assigned");
    let regs = c.config().memory_window(1).expect("BAR 1 assigned").0;
    assert!(c.set_mode(mac_devices::anubus_gfx::Mode {
        width: 640,
        height: 480,
        format: mac_devices::anubus_gfx::PixelFormat::Xrgb8888,
    }));
    c.set_enabled(true);
    eprintln!("anubus-gfx: frame buffer at {fb:08X}, registers at {regs:08X}");
    let ring = 0x0090_0000;
    let code = 0x0080_0000;
    let mut report = Vec::new();
    for (size, batches, per) in [((64, 64), 40, 100), ((8, 8), 40, 100)] {
        let count = batches * per;
        let done_before = match m.pci_card("4") {
            Some(Card::Anubus(c)) => c.ring.done,
            _ => 0,
        };
        let (secs, n) = run_payload(
            &mut m,
            code,
            &mac_devices::anubus_gfx::payload::ring_fills(regs, ring, batches, per, size),
        );
        let Some(Card::Anubus(c)) = m.pci_card("4") else {
            panic!("the card");
        };
        assert_eq!(c.ring.status, 0, "the ring stopped: {:08X}", c.ring.status);
        assert_eq!(c.ring.done - done_before, count, "every command ran");
        // The last fill of the last batch: at (4 (per-1), 3 (per-1)), the
        // colour 0x8000 + count - 1.
        let mut out = Vec::new();
        c.frame(&mut out).expect("on");
        let (x, y) = (4 * (per - 1), 3 * (per - 1));
        assert_eq!(
            out[(y * 640 + x) as usize],
            0x8000 + count - 1,
            "the last fill"
        );
        report.push(format!(
            "ring, {count} fills of {}x{}: {:.1} us and {:.1} guest instructions a fill",
            size.0,
            size.1,
            secs * 1e6 / f64::from(count),
            n as f64 / f64::from(count)
        ));
        // The same through the Radeon: its control word, destination (8 MB
        // into its memory, 640 pixels of 4 bytes a row), scissor and mask.
        let rregs = m.bus.bridges[0]
            .function(ppc_g4::DEV_RAGE, 0)
            .and_then(|f| f.memory_window(2))
            .expect("the Radeon's registers assigned")
            .0;
        let r = m.bus.rage.as_mut().expect("the Radeon");
        use mac_devices::rage128::{radeon, reg};
        let gpu_fb = (r.reg(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
        r.write(
            reg::DST_PITCH_OFFSET,
            40 << 22 | (gpu_fb + 0x80_0000) >> 10,
            !0,
        );
        r.write(
            reg::DP_GUI_MASTER_CNTL,
            2 | 13 << 4 | 6 << 8 | 3 << 12 | 0xF0 << 16 | 1 << 28,
            !0,
        );
        r.write(reg::DEFAULT_SC_BOTTOM_RIGHT, 0x1FFF << 16 | 0x1FFF, !0);
        r.write(reg::DP_WRITE_MASK, !0, !0);
        let fills_before = r.register_fills;
        let (secs, n) = run_payload(
            &mut m,
            code,
            &mac_devices::anubus_gfx::payload::radeon_fills(rregs, count, size),
        );
        let r = m.bus.rage.as_mut().expect("the Radeon");
        assert_eq!(
            r.register_fills - fills_before,
            u64::from(count),
            "every fill started"
        );
        // The last fill's first pixel, little-endian in video RAM.
        let (x, y) = (4 * (count - 1), 3 * (count - 1));
        if y < 1024 && x < 640 {
            let at = 0x80_0000 + (y * 2560 + x * 4) as usize;
            let v = u32::from_le_bytes(r.vram[at..at + 4].try_into().unwrap());
            assert_eq!(v, 0x8000 + count - 1, "the Radeon's last fill");
        }
        report.push(format!(
            "Radeon registers, {count} fills of {}x{}: {:.1} us and {:.1} guest instructions a fill",
            size.0,
            size.1,
            secs * 1e6 / f64::from(count),
            n as f64 / f64::from(count)
        ));
    }
    for line in &report {
        eprintln!("{line}");
    }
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

/// The card alone in the PCI slot named `slot` (see `ppc_g4::PCI_SLOTS`),
/// at Open Firmware's prompt: the firmware builds its node with both
/// windows assigned and the slot's interrupt in the bus's `interrupt-map`;
/// PowerPC code in RAM fills rectangles through the command ring and the
/// picture shows the last; and the card's vertical-blank interrupt reaches
/// the OpenPIC source the firmware mapped the slot to.
fn anubus_ring_in_slot(slot: &str) {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Ok(rom) = mac_core::fixtures::read(repo("roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom"))
    else {
        return;
    };
    let info = *ppc_g4::PCI_SLOTS
        .iter()
        .find(|s| s.name == slot)
        .expect("a slot of the Sawtooth");
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    assert!(m.set_of_variables(&[("input-device", "ttya"), ("output-device", "ttya")]));
    assert!(m.insert_pci_card(slot, Card::by_name("anubus-gfx").unwrap()));
    assert!(m.sync_slot_probe());
    m.hold_open_firmware_keys();
    assert!(
        m.run_until_console(0, "0 > ", 3_000_000_000),
        "no prompt; console: {}",
        m.console_text()
    );
    m.release_open_firmware_keys();
    let node = format!("/pci@f2000000/@{:x}", info.dev);
    let tree = m.of_command("dev /pci@f2000000 ls", 500_000_000).unwrap();
    assert!(
        tree.contains(&format!("@{:x}", info.dev)),
        "no node for slot {slot}: {tree}"
    );
    let props = m
        .of_command(&format!("dev {node} .properties"), 500_000_000)
        .unwrap();
    let map = m
        .of_command("dev /pci@f2000000 .properties", 500_000_000)
        .unwrap();
    let Some(Card::Anubus(c)) = m.pci_card(slot) else {
        panic!("the card");
    };
    let fb = c.frame_base().expect("BAR 0 assigned");
    let regs = c.config().memory_window(1).expect("BAR 1 assigned").0;
    eprintln!("anubus-gfx in slot {slot}: frame buffer at {fb:08X}, registers at {regs:08X}");
    // The node's `assigned-addresses`: both windows where the card has
    // them (bus 0, the slot's device, BARs 0 and 1).
    let phys = 0x8200_0000 | u32::from(info.dev) << 11;
    for (bar, base) in [(0x10, fb), (0x14, regs)] {
        let entry = format!("{:08x} 00000000 {base:08x}", phys | bar);
        assert!(props.contains(&entry), "no {entry} in the node: {props}");
    }
    // The bus's `interrupt-map` (entries of seven cells: the address,
    // the pin, the OpenPIC's handle, its source and sense) sends the
    // slot's device to the source the machine wires it to.
    let mapped: Vec<(u32, u32)> = property_cells(&map, "interrupt-map")
        .as_chunks::<7>()
        .0
        .iter()
        .map(|e| (e[0] >> 11 & 0x1F, e[5]))
        .collect();
    assert!(
        mapped.contains(&(u32::from(info.dev), info.irq)),
        "slot {slot}: device {:#x} to OpenPIC {:#x} not in {mapped:x?}",
        info.dev,
        info.irq
    );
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
    // (The interrupt is off until enabled.)
    assert!(!m.bus.keylargo.mpic.source_level(info.irq));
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
        "{} fills of 64x64 through the ring: {:.1} us and {:.1} guest instructions a fill",
        batches * per,
        secs * 1e6 / f64::from(batches * per),
        n as f64 / f64::from(batches * per)
    );
    // The vertical-blank interrupt enabled: the slot's OpenPIC source
    // rises at the next blank.
    use mac_devices::anubus_gfx::{reg, VBL_ENABLE};
    c.write(1, reg::VBLANK_IRQ, VBL_ENABLE, !0, &mut []);
    for _ in 0..3 {
        m.step_frame();
    }
    assert!(
        m.bus.keylargo.mpic.source_level(info.irq),
        "the card's interrupt at OpenPIC {:#x}",
        info.irq
    );
}

#[test]
fn the_anubus_card_takes_ring_commands_in_slot_2() {
    anubus_ring_in_slot("2");
}

#[test]
fn the_anubus_card_takes_ring_commands_in_slot_3() {
    anubus_ring_in_slot("3");
}
