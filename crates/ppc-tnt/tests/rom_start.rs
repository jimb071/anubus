//! The Power Macintosh 8500's ROM on the modelled board: the start-up
//! code, Open Firmware's PCI probe, RAM sizing and the Mac OS ROM's 68k
//! start-up, which sets up Control video, draws the grey desktop and looks
//! for a start-up disk on both SCSI buses; System 7.5.3 from either bus to
//! the Finder. Needs `roms/PowerPC/PowerMac7300-7500-8500-9500_96CD923D.rom`
//! (or the later `9630C68B` ROM); release only. The start-ups from disk
//! also need `disks/apple_scsi_driver.bin` and the System 7.5.3 start-up
//! volume (`Startup 7.5.3.hfv`).

use mac_core::fixtures;
use ppc_core::Bus;
use ppc_tnt::control::{reg, Mode, Monitor};
use ppc_tnt::{irq, Pm8500, GC_BASE};

fn rom() -> Option<Vec<u8>> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/PowerPC");
    let rom = fixtures::read_any(&[
        dir.join("PowerMac7300-7500-8500-9500_96CD923D.rom"),
        dir.join("PowerMac7500-8500-9500_9630C68B.rom"),
    ])?;
    if cfg!(debug_assertions) {
        fixtures::skip("debug build (run with --release)");
        return None;
    }
    Some(rom)
}

/// The screen as `00RRGGBB` words, with its size.
fn screen(m: &Pm8500) -> (usize, usize, Vec<u32>) {
    let mut px = Vec::new();
    let (w, h) = m.render_xrgb(&mut px).expect("Control's display is on");
    (w, h, px)
}

/// The start-up screen: the desktop's grey (black and white pixels in a
/// checkerboard) everywhere but the pointer and the rounded corners.
fn assert_grey_desktop(m: &Pm8500) {
    let (w, h, px) = screen(m);
    let at = |x: usize, y: usize| px[y * w + x];
    let mut checker = 0;
    for y in h / 4..h - 1 {
        for x in w / 4..w - 1 {
            let p = at(x, y);
            if (p == 0 || p == 0xFF_FFFF)
                && at(x + 1, y) == !p & 0xFF_FFFF
                && at(x, y + 1) == at(x + 1, y)
            {
                checker += 1;
            }
        }
    }
    let area = (h - 1 - h / 4) * (w - 1 - w / 4);
    assert!(
        checker > area * 99 / 100,
        "{checker} of {area} pixels in the grey"
    );
    // The rounded corners: black, symmetric within the dither's pixel.
    assert_eq!(at(0, 0), 0);
    assert_eq!(at(w - 1, h - 1), 0);
    for y in [0, 1, h - 2, h - 1] {
        let left = (0..w).take_while(|x| at(*x, y) == 0).count();
        let right = (0..w).rev().take_while(|x| at(*x, y) == 0).count();
        assert!(
            left.abs_diff(right) <= 1,
            "row {y}: {left} and {right} black"
        );
    }
}

/// The "?" disk in the middle of the screen (it blinks: look a few times).
fn question_disk_shown(m: &mut Pm8500) -> bool {
    for _ in 0..8 {
        let (w, h, px) = screen(m);
        let (cx, cy) = (w / 2, h / 2);
        let mut odd = 0;
        for y in cy - 20..cy + 20 {
            for x in cx - 20..cx + 20 {
                if px[y * w + x + 1] == px[y * w + x] {
                    odd += 1;
                }
            }
        }
        if odd > 300 {
            return true;
        }
        m.run(30_000_000);
    }
    false
}

/// Low memory, a long at a 68k address (logical = physical there).
fn low_long(m: &Pm8500, a: usize) -> u32 {
    u32::from_be_bytes(m.bus.ram[a..a + 4].try_into().unwrap())
}

#[test]
fn the_rom_starts_the_mac_os_and_its_drivers() {
    let Some(rom) = rom() else { return };
    let mut m = Pm8500::new(64);
    assert!(m.load_rom(&rom));
    let mut pcm = Vec::new();
    for _ in 0..80 {
        m.run(50_000_000);
        m.drain_audio(&mut pcm);
    }

    // The start-up chime: the ROM's DBDMA program and its samples (both in
    // ROM) went through AWACS's output channel at 22,050 Hz, 21 dB down:
    // 51,928 frames, about 2.35 s, and the host heard them on both sides.
    let snd = &m.bus.sound;
    assert!(
        snd.awacs.frames_played > 40_000,
        "{}",
        snd.awacs.frames_played
    );
    assert!(snd.out_dma.descriptors >= 7);
    assert!(!snd.out_dma.running(), "the chime ended");
    for side in 0..2 {
        let loud = pcm
            .iter()
            .skip(side)
            .step_by(2)
            .filter(|s| s.unsigned_abs() > 64)
            .count();
        assert!(loud > 50_000, "side {side}: {loud} loud samples");
    }

    // Open Firmware's probe placed Grand Central at its usual address and
    // turned on its memory decoding.
    assert_eq!(m.bus.gc_cfg.read(0x10), GC_BASE);
    assert_ne!(m.bus.gc_cfg.read(4) & 2, 0, "memory space enabled");
    // RAM sizing found the 64 MB in bank 0 (4 MB units) and nothing else.
    let bank = |n: u32| {
        let hi = m
            .bus
            .hammerhead
            .get(&(0x1C0 + 0x20 * n))
            .copied()
            .unwrap_or(0);
        let lo = m
            .bus
            .hammerhead
            .get(&(0x1D0 + 0x20 * n))
            .copied()
            .unwrap_or(0);
        hi << 8 | lo
    };
    assert_eq!(bank(0), 0);
    for n in 1..26 {
        assert_eq!(bank(n), 64 / 4, "bank {n} starts where the RAM ends");
    }
    // The 68k start-up is running and its clock is ticking: Ticks counts
    // the 60 Hz interrupts, and no interrupt storm holds it up (the 68k
    // code once spent all its time in a VIA handler that found nothing).
    let t0 = low_long(&m, 0x16A);
    m.run(240_000_000);
    let t1 = low_long(&m, 0x16A);
    assert!(t1 > t0 + 60, "Ticks {t0} -> {t1}");
    // The VIA is where the 68k code looks for it.
    assert_eq!(low_long(&m, 0x1D4), GC_BASE + 0x16000);
    // The display driver found the 13" display by its sense lines and the
    // standard 2 MB VRAM bank (on the wide bus, the ROM's 'Nano' probe saw
    // the bank twice), and set 640 x 480 at 66.7 Hz (525 lines of 864
    // pixels) in millions of colours, with a linear colour table.
    let c = &m.bus.control;
    assert_eq!(
        c.mode(),
        Some(Mode {
            width: 640,
            height: 480,
            depth: 32,
            start: 0x210,
            pitch: 0xA20,
            cursor: Some(0x200),
        })
    );
    assert_eq!(c.regs[reg::VPERIOD], 1050, "525 lines, in half lines");
    assert_eq!((c.regs[reg::HPERIOD] + 2) * 2, 864);
    assert_eq!(
        c.regs[reg::VRAM_ATTR] & 0x48,
        0,
        "standard bank, narrow bus"
    );
    for (i, colour) in c.dac.clut.iter().enumerate().take(256) {
        assert_eq!(*colour, [i as u8; 3]);
    }
    // The screen is the start-up desktop, which QuickDraw drew through the
    // big-endian aperture (`ScrnBase`, 68k address 0x824).
    assert_eq!(low_long(&m, 0x824), 0x90C0_0210);
    assert_grey_desktop(&m);
    // Its VBL interrupt (Grand Central input 26) is enabled at both ends.
    assert_eq!(c.regs[reg::INT_ENABLE] & 4, 4);
    assert_ne!(m.bus.int_enable & 1 << irq::CONTROL, 0);
    assert!(c.frames > 1000);
    // The SCSI Manager looked for a start-up disk on both buses and found
    // none: every MESH selection (IDs 0 to 6) timed out, the 53C94 was
    // polled too, and the blinking "?" disk is up.
    let s = &m.bus.scsi;
    assert!(
        s.mesh.timeouts[..7].iter().all(|&n| n > 10),
        "{:?}",
        s.mesh.timeouts
    );
    assert_eq!(s.mesh.scsi_commands, [0; 8]);
    assert!(s.curio.commands > 100);
    assert!(question_disk_shown(&mut m));
    // And a state taken now restores.
    let state = m.save_state();
    let mut n = Pm8500::new(64);
    n.load_rom(&rom);
    n.load_state(&state).expect("loads");
    assert_eq!(screen(&n), screen(&m));
    n.run(10_000_000);
    assert_eq!(n.bus.read32(0x1D4), GC_BASE + 0x16000);
}

/// System 7.5.3 (a start-up volume wrapped with Apple's SCSI driver)
/// starts from ID 0 of the internal bus (MESH) and of the external bus
/// (the 53C94) to the Finder. The ROM finds the driver by the type in
/// extended PRAM byte `$77` (NVRAM `0x1377`), so NVRAM's paging has to be
/// right; on the internal bus everything goes through MESH's FIFO, on the
/// external one the 53C94's DBDMA channel moves the data. From the internal
/// bus the Finder then beeps: Erase Disk on the start-up disk puts up a
/// stop alert, and a click outside it plays the alert sound (Simple Beep,
/// 240 ms) through the Mac OS's AWACS driver, whole.
#[test]
fn system_7_5_3_starts_from_either_bus_to_the_finder() {
    let Some(rom) = rom() else { return };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Ok(driver), Ok(volume)) = (
        fixtures::read(root.join("disks/apple_scsi_driver.bin")),
        fixtures::read(
            root.join("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv"),
        ),
    ) else {
        return;
    };
    let disk = mac_core::hda::ensure_partitioned(&volume, Some(&driver)).expect("wrapped");
    for external in [false, true] {
        let mut m = Pm8500::new(64);
        assert!(m.load_rom(&rom));
        if external {
            m.attach_external_disk(0, disk.clone());
        } else {
            m.attach_internal_disk(0, disk.clone());
        }
        let mut ran = 0u64;
        while !m.finder_running() && ran < 8_000_000_000 {
            m.run(250_000_000);
            ran += 250_000_000;
        }
        assert!(
            m.finder_running(),
            "external {external}: no Finder after {ran}"
        );
        // The Finder's menu bar: a white bar with black text along the top.
        let (w, _, px) = screen(&m);
        let white = px[2 * w..18 * w]
            .iter()
            .filter(|&&p| p == 0xFF_FFFF)
            .count();
        assert!(white > 16 * w / 2, "external {external}: no menu bar");
        let s = &m.bus.scsi;
        if external {
            assert!(s.curio_dma.descriptors > 1000);
            assert!(m.bus.external.blocks_read > 1000);
            assert_eq!(m.bus.internal.blocks_read, 0);
        } else {
            assert!(s.mesh.scsi_commands[0] > 1000);
            assert!(m.bus.internal.blocks_read > 1000);
            assert_eq!(m.bus.external.blocks_read, 0);
            the_finder_beeps(&mut m);
        }
    }
}

/// Run until the Finder is the current application and a while on (it
/// turns current before it has drawn); false if it never does.
fn to_the_finder(m: &mut Pm8500) -> bool {
    let mut ran = 0u64;
    while !m.finder_running() && ran < 8_000_000_000 {
        m.run(250_000_000);
        ran += 250_000_000;
    }
    m.run(500_000_000);
    m.finder_running()
}

/// Every start-up after the first runs with the NVRAM the last one left,
/// whose extended PRAM `$B1` turns the ROM's dynamic-recompilation 68k
/// emulator on (its cache, `(high nibble + 1) * 64` KB; System 7.5.2
/// Update's 'gpch' 156 raises it to 512 KB). That start once ended in a
/// "bus error" (docs/power-mac-8500.md): Cuda answered I2C probes of absent
/// chips as if they were there, the Mac OS published Gestalt 'tv  ' =
/// `0x3F`, and a video digitizer read the 68k ROM's address `0x40800012`.
/// Here the first start's NVRAM goes to a file, as the desktop app keeps it,
/// and the second machine starts from that file and the disk as written.
#[test]
fn system_7_5_3_starts_again_with_the_nvram_it_left() {
    let Some(rom) = rom() else { return };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Ok(driver), Ok(volume)) = (
        fixtures::read(root.join("disks/apple_scsi_driver.bin")),
        fixtures::read(
            root.join("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv"),
        ),
    ) else {
        return;
    };
    let dir = fixtures::ScratchDir::new("pm8500-nvram");
    let nvram_file = dir.join("nvram-pm8500.bin");
    let mut disk = mac_core::hda::ensure_partitioned(&volume, Some(&driver)).expect("wrapped");
    for start in 1..=2 {
        let mut m = Pm8500::new(64);
        assert!(m.load_rom(&rom));
        if let Ok(image) = std::fs::read(&nvram_file) {
            assert_eq!(image.len(), m.bus.nvram.len());
            m.bus.nvram.copy_from_slice(&image);
        }
        let dr_cache = m.bus.nvram[0x13B1] >> 4;
        m.attach_internal_disk(0, disk);
        assert!(to_the_finder(&mut m), "start {start}: no Finder");
        assert_eq!(
            low_long(&m, 0xAF0) >> 16,
            0,
            "start {start}: a system error (DSErrCode)"
        );
        // The ROM read $B1 before anything set it at the first start (the
        // interpreting emulator); the second has the DR emulator, with the
        // 512 KB the System's patch asked for.
        if start == 1 {
            assert_eq!(dr_cache, 0, "the first start begins with blank NVRAM");
        } else {
            assert_ne!(dr_cache, 0, "the second start runs the DR emulator");
            assert_eq!(m.bus.nvram[0x13B1] >> 4, 7, "512 KB");
        }
        std::fs::write(&nvram_file, &m.bus.nvram).expect("NVRAM kept");
        disk = m.bus.internal.disk_at(0).expect("the disk").to_vec();
    }
}

/// Select the start-up disk's icon, choose Special > Erase Disk (the
/// Finder refuses with a stop alert) and click outside the alert: the
/// alert sound plays.
fn the_finder_beeps(m: &mut Pm8500) {
    for _ in 0..300 {
        m.step_frame();
    }
    assert!(m.click_at(600, 51), "the disk icon");
    m.point_at(232, 9, 600);
    m.mouse_button(true);
    for _ in 0..20 {
        m.step_frame();
    }
    m.point_at(255, 91, 600);
    m.mouse_button(false);
    for _ in 0..120 {
        m.step_frame();
    }
    let mut pcm = Vec::new();
    m.drain_audio(&mut pcm);
    pcm.clear();
    let (frames, codec_writes) = (
        m.bus.sound.awacs.frames_played,
        m.bus.sound.awacs.codec_writes,
    );
    m.point_at(40, 440, 1200);
    m.mouse_button(true);
    for f in 0..60 {
        if f == 8 {
            m.mouse_button(false);
        }
        m.run(2_000_000);
        m.drain_audio(&mut pcm);
    }
    // The Mac OS's driver set the codec up (attenuation and mutes) and
    // played at 44,100 Hz through a ring of two half-buffers whose
    // interrupts (Grand Central input 8) it answered in time.
    let a = &m.bus.sound.awacs;
    assert!(codec_writes > 20, "{codec_writes} codec commands");
    assert_eq!(a.rate(), 44_100);
    let played = a.frames_played - frames;
    assert!(played > 10_000, "{played} frames");
    // The beep is one piece about a quarter of a second long, loud on both
    // sides, with no silence inside it.
    let left: Vec<i16> = pcm.iter().step_by(2).copied().collect();
    let loud: Vec<usize> = (0..left.len())
        .filter(|&i| left[i].unsigned_abs() > 64)
        .collect();
    let (first, last) = (loud[0], loud[loud.len() - 1]);
    assert!(
        (9_000..15_000).contains(&(last - first)),
        "{} frames of sound",
        last - first
    );
    let gap = loud.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    assert!(gap < 100, "a gap of {gap} frames inside the beep");
    assert!(
        pcm.iter()
            .skip(1)
            .step_by(2)
            .filter(|s| s.unsigned_abs() > 64)
            .count()
            > 5_000
    );
}

/// With 4 MB of VRAM (both banks: on the wide bus offset 8 is the second
/// bank) and a 17" multiple-scan display, the driver picks 832 x 624 in
/// millions of colours, which fits one bank: it turns the standard bank off
/// and draws in the optional one (the fourth 2 MB window of the big-endian
/// aperture). With no monitor on the sense lines it leaves the display off.
#[test]
fn the_display_driver_follows_the_monitor_and_vram() {
    let Some(rom) = rom() else { return };
    let mut m = Pm8500::with_vram(64, 4);
    assert!(m.load_rom(&rom));
    m.bus.control.set_monitor(Monitor::MULTISCAN_17);
    m.run(3_000_000_000);
    let c = &m.bus.control;
    let mode = c.mode().expect("a mode");
    assert_eq!((mode.width, mode.height, mode.depth), (832, 624, 32));
    assert_eq!(
        c.regs[reg::VRAM_ATTR] & 0x48,
        0x08,
        "the optional bank alone"
    );
    assert_eq!(low_long(&m, 0x824), 0x90E0_0210);
    assert_grey_desktop(&m);

    let mut dark = Pm8500::new(64);
    assert!(dark.load_rom(&rom));
    dark.bus.control.set_monitor(Monitor::NONE);
    dark.run(3_000_000_000);
    assert!(!dark.bus.control.enabled());
    assert_eq!(dark.render_xrgb(&mut Vec::new()), None);
}

/// With `auto-boot?` off in NVRAM (the Beige G3's Old World block, which
/// this ROM writes the same way), Open Firmware 1.0.5 stops at its prompt
/// on the serial port (its default console is `ttya`) and lists the
/// machine: the 604, Bandit with Grand Central's cells, Chaos with Control
/// and the Hammerhead.
#[test]
fn open_firmware_1_0_5_reaches_its_prompt_and_lists_the_board() {
    let Some(rom) = rom() else { return };
    let mut m = Pm8500::new(64);
    assert!(m.load_rom(&rom));
    let mut of = ppc_g3::nvram::OfConfig::default();
    assert!(of.set("auto-boot?", "false"));
    assert!(of.write(&mut m.bus.nvram));
    assert!(
        m.run_until_console(0, "0 > ", 1_500_000_000),
        "{}",
        ppc_tnt::plain_text(&m.bus.console)
    );
    assert!(ppc_tnt::plain_text(&m.bus.console).contains("Open Firmware, 1.0.5"));
    let tree = m
        .of_command("dev / ls", 1_000_000_000)
        .expect("a prompt after ls");
    for node in [
        "/PowerPC,604@0",
        "/bandit@F2000000",
        "/gc@10",
        "/mesh@18000",
        "/53c94@10000",
        "/via-cuda@16000",
        "/awacs@14000",
        "/swim3@15000",
        "/chaos@F0000000",
        "/control@B",
        "/hammerhead@F8000000",
    ] {
        assert!(tree.contains(node), "{node} in\n{tree}");
    }
    // The interrupt numbers the board model uses are the tree's.
    let mesh = m
        .of_command("dev /bandit/gc/mesh .properties", 1_000_000_000)
        .unwrap();
    assert!(
        mesh.contains("AAPL,interrupts         0000000D 0000000A"),
        "{mesh}"
    );
    let cuda = m
        .of_command("dev /bandit/gc/via-cuda .properties", 1_000_000_000)
        .unwrap();
    assert!(cuda.contains(&format!(
        "AAPL,interrupts         {:08X}",
        ppc_tnt::irq::VIA
    )));
    // Control's VBL is input 26 (0x1A), and its windows are where the
    // board model expects them.
    let control = m
        .of_command("dev /chaos/control .properties", 1_000_000_000)
        .unwrap();
    for line in [
        "AAPL,interrupts         0000001A",
        "assigned-addresses      82015814 00000000 94000000  00000000 00001000",
        "82015818 00000000 90000000  00000000 04000000",
    ] {
        assert!(control.contains(line), "{line} in\n{control}");
    }
    assert_eq!(irq::CONTROL, 0x1A);
    let memory = m
        .of_command("dev /memory .properties", 1_000_000_000)
        .unwrap();
    assert!(
        memory.contains("reg                     00000000  04000000"),
        "{memory}"
    );
}

/// Mac OS 8.0, 8.5 and 9.0.4 from their CDs, at SCSI ID 3 of the internal
/// bus, to the Finder at the first start.
#[test]
fn later_systems_start_from_their_cds() {
    let Some(rom) = rom() else { return };
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../disks/Macintosh/System Software/Installation CD");
    std::thread::scope(|s| {
        for file in [
            "Mac_OS_8.0.iso",
            "Mac_OS_8.5.iso",
            "Mac_OS_9.0.4_English-International.iso",
        ] {
            let (rom, dir) = (&rom, &dir);
            s.spawn(move || {
                let Ok(disc) = fixtures::read(dir.join(file)) else {
                    return;
                };
                let mut m = Pm8500::new(64);
                assert!(m.load_rom(rom));
                m.bus.internal.attach_cdrom(3, disc);
                assert!(to_the_finder(&mut m), "{file}: no Finder");
                assert!(m.bus.internal.cdrom_present(3), "{file}: the disc");
                assert_eq!(m.bus.ram[0xAF0..0xAF2], [0, 0], "{file}: a system error");
            });
        }
    });
}
