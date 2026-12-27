//! The PDM Power Macintoshes' ROM on the modelled board: the start-up
//! chime, RAM sizing, the grey desktop with the blinking "?" disk when
//! there is no start-up disk, and System 7.5.3 from a SCSI disk to the
//! Finder on the 7100 and the 8100 (with a saved state restored on the
//! way), where the Finder plays the alert sound. Needs
//! `roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom`; release only. The
//! start-ups from disk also need `disks/apple_scsi_driver.bin` and the
//! System 7.5.3 start-up volume (`Startup 7.5.3.hfv`, or its copy
//! `disks/Startup_7.5.3.hfv`).

use mac_core::fixtures;
use ppc_pdm::{Model, Pdm};

fn rom() -> Option<Vec<u8>> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/PowerPC");
    let rom = fixtures::read(dir.join("PowerMac6100-7100-8100_9FEB69B3.rom")).ok()?;
    if cfg!(debug_assertions) {
        fixtures::skip("debug build (run with --release)");
        return None;
    }
    Some(rom)
}

/// The System 7.5.3 start-up volume in a partition map with Apple's
/// driver: the collection's volume, or the copy the 8500's default
/// profile uses (`disks/Startup_7.5.3.hfv`).
fn disk() -> Option<Vec<u8>> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let driver = fixtures::read(root.join("disks/apple_scsi_driver.bin")).ok()?;
    let volume = fixtures::read_any(&[
        root.join("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv"),
        root.join("disks/Startup_7.5.3.hfv"),
    ])?;
    Some(mac_core::hda::ensure_partitioned(&volume, Some(&driver)).expect("wrapped"))
}

/// The screen as `00RRGGBB` words, with its size.
fn screen(m: &Pdm) -> (usize, usize, Vec<u32>) {
    let mut px = Vec::new();
    let (w, h) = m.bus.render(&mut px).expect("the display is on");
    (w as usize, h as usize, px)
}

/// The desktop's grey: two colours in a checkerboard over most of the
/// screen's lower three quarters.
fn grey_share(m: &Pdm) -> f64 {
    let (w, h, px) = screen(m);
    let at = |x: usize, y: usize| px[y * w + x];
    let mut checker = 0;
    for y in h / 4..h - 1 {
        for x in 0..w - 1 {
            let p = at(x, y);
            if at(x + 1, y) != p && at(x, y + 1) == at(x + 1, y) {
                checker += 1;
            }
        }
    }
    checker as f64 / ((h - 1 - h / 4) * (w - 1)) as f64
}

/// Something other than the grey in the middle of the screen: the "?"
/// disk (it blinks: look a few times).
fn question_disk_shown(m: &mut Pdm) -> bool {
    for _ in 0..8 {
        let (w, h, px) = screen(m);
        let (cx, cy) = (w / 2, h / 2);
        let same = (cy - 16..cy + 16)
            .flat_map(|y| (cx - 16..cx + 16).map(move |x| (x, y)))
            .filter(|&(x, y)| px[y * w + x + 1] == px[y * w + x])
            .count();
        if same > 300 {
            return true;
        }
        m.run(30_000_000);
    }
    false
}

#[test]
fn the_rom_chimes_and_shows_the_question_disk() {
    let Some(rom) = rom() else { return };
    for model in [Model::Pm6100, Model::Pm7100] {
        chime_and_question_disk(model, &rom);
    }
}

fn chime_and_question_disk(model: Model, rom: &[u8]) {
    let mut m = Pdm::new(model, 8);
    assert!(m.load_rom(rom));
    // The chime: within the first 300 million instructions, a sound of
    // about two seconds from AMIC's buffers through the AWACS.
    let mut pcm = Vec::new();
    for _ in 0..30 {
        m.run(10_000_000);
        m.drain_audio(&mut pcm);
    }
    let loud = pcm.iter().filter(|s| s.unsigned_abs() > 2000).count() / 2;
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(peak > 5_000, "peak {peak}");
    assert!(loud > 44_100 / 2, "{loud} loud frames");
    assert!(m.bus.sound.buffers > 40, "{} buffers", m.bus.sound.buffers);
    // The ROM set the codec up (both outputs 6 dB down, nothing muted) and
    // nothing clipped.
    let a = &m.bus.sound.awacs;
    assert!(a.codec_writes >= 5, "{} codec commands", a.codec_writes);
    assert_eq!(a.gain(), [16_423, 16_423]);
    let clipped = pcm.iter().filter(|s| s.unsigned_abs() >= 32_767).count();
    assert_eq!(clipped, 0, "{clipped} clipped samples");
    // No start-up disk: the grey desktop and the "?" disk, 640 x 480 for
    // the 13" monitor the board senses.
    m.run(1_500_000_000);
    let (w, h, _) = screen(&m);
    assert_eq!((w, h), (640, 480));
    let grey = grey_share(&m);
    assert!(grey > 0.95, "{grey} of the screen grey");
    assert!(question_disk_shown(&mut m), "no \"?\" disk");
    // RAM sizing and the slot probes, and nothing else: every address
    // nothing models is the top 8 bytes of a 2 MB step below 512 MB (the
    // ROM sizing the banks), AMIC's, the HMC's or the machine ID's
    // registers, or NuBus space (the slots' declaration ROMs); nothing
    // runs away through the address space.
    let probe = |a: u32| a < 0x2000_0000 && a & 0x1F_FFF8 == 0x1F_FFF8;
    let io =
        |a: u32| (0x50F0_0000..0x50F5_0000).contains(&a) || (0x5FFF_FFFC..0x6000_0000).contains(&a);
    let stray: Vec<u32> = m
        .bus
        .unmapped
        .keys()
        .map(|&(a, _, _)| a)
        .filter(|&a| !(probe(a) || io(a) || a >= 0xF000_0000))
        .collect();
    assert!(stray.is_empty(), "stray accesses {stray:08X?}");
    assert!(m.bus.unmapped.len() < 4096, "{}", m.bus.unmapped.len());
    // The SCSI scan found nobody and the PRAM holds the host's ID (7).
    assert_eq!(m.bus.cuda.pram[2] & 7, 7);
    assert!(!m.finder_running());
}

#[test]
fn system_7_5_3_starts_to_the_finder() {
    let Some(rom) = rom() else { return };
    let Some(disk) = disk() else { return };
    for model in [Model::Pm6100, Model::Pm7100, Model::Pm8100] {
        let mut m = Pdm::new(model, 8);
        assert!(m.load_rom(&rom));
        m.attach_disk(0, disk.clone());
        if model == Model::Pm7100 {
            // Part of the way, then a new machine from the saved state.
            m.run(1_000_000_000);
            let state = m.save_state();
            let mut n = Pdm::new(model, 8);
            assert!(n.load_rom(&rom));
            n.attach_disk(0, disk.clone());
            n.load_state(&state).expect("the state loads");
            assert_eq!(n.cpu.pc, m.cpu.pc);
            assert_eq!(n.bus.ram, m.bus.ram);
            m = n;
        }
        let mut ran = 0u64;
        while !m.finder_running() && ran < 5_000_000_000 {
            m.run(250_000_000);
            ran += 250_000_000;
        }
        assert!(m.finder_running(), "{model:?}: no Finder after {ran}");
        // The Finder's menu bar: a white bar along the top, in 8-bit
        // colour.
        let (w, _, px) = screen(&m);
        let white = px[2 * w..18 * w]
            .iter()
            .filter(|&&p| p == 0xFF_FFFF)
            .count();
        assert!(white > 16 * w / 2, "{model:?}: no menu bar");
        assert_eq!(m.bus.video.bits(), 8);
        assert!(m.bus.targets.blocks_read > 1000);
        assert_eq!(m.bus.targets2.blocks_read, 0);
        // The machine the Mac OS takes this for: the ROM picks the kind
        // (`BoxFlag`, `$CB3`; Gestalt 'mach' is 6 more: 75, 112, 65) from
        // the board's ID and the processor clock it measured with the
        // decrementer, which the nanokernel keeps at `+4` of the block
        // `$5FFFEFD8` points to. Until the 601's decrementer counted
        // nanoseconds the measurement overflowed and the 6100 and 7100
        // were both kind 55, the 8100 kind 60. The bus clock is at `+8`:
        // the ROM times uncached reads with the HMC's extra wait and
        // without (0 until the model had that wait).
        let (kind, mhz) = match model {
            Model::Pm6100 => (69, 60),
            Model::Pm7100 => (106, 66),
            Model::Pm8100 => (59, 80),
        };
        assert_eq!(m.peek_logical(0xCB3), Some(kind), "{model:?}: BoxFlag");
        let info = low_long(&m, 0x5FFF_EFD8);
        let measured = [4, 8].map(|at| low_long(&m, info + at));
        assert_eq!(
            measured,
            [mhz * 1_000_000, mhz * 500_000],
            "{model:?}: the processor's and the bus's clock"
        );
        // Nearly all of it compiled: the 68k emulator, in the ROM, once
        // ran interpreted here, 14 times slower.
        if let Some([_, _, in_blocks, stepped, ..]) = m.cpu.jit_stats() {
            assert!(in_blocks > 50 * stepped, "{model:?}: {in_blocks} {stepped}");
        }
        a_moving_pointer_is_whole_in_every_frame(&mut m);
        the_finder_beeps(&mut m);
    }
}

/// The Mac OS erases and redraws a moving pointer just after the vertical
/// blank, over about a five-hundredth of the frame: the picture after each
/// [`Pdm::step_frame`] must not be from within that. The first step starts
/// inside it, where every step used to end for minutes at a time.
fn a_moving_pointer_is_whole_in_every_frame(m: &mut Pdm) {
    const W: i32 = 640;
    for _ in 0..400 {
        m.step_frame();
    }
    // The pointer at rest in two places an odd number of pixels apart, over
    // the desktop's checkerboard: what is the same in both is the pointer.
    let mut rest = |x, y| {
        assert!(m.point_at(x, y, 1200));
        for _ in 0..20 {
            m.step_frame();
        }
        (m.pointer(), screen(m).2)
    };
    let (a, in_a) = rest(200, 200);
    let (b, in_b) = rest(301, 260);
    let at = |(x, y): (i32, i32), dx: i32, dy: i32| ((y + dy) * W + x + dx) as usize;
    let around = || (-16..16).flat_map(|dy| (-16..16).map(move |dx| (dx, dy)));
    let mut desktop = in_a.clone();
    for (dx, dy) in around() {
        desktop[at(a, dx, dy)] = in_b[at(a, dx, dy)];
    }
    let pointer: Vec<(i32, i32, u32)> = around()
        .filter(|&(dx, dy)| {
            let (i, j) = (at(a, dx, dy), at(b, dx, dy));
            in_a[i] == in_b[j] && (in_a[i] != desktop[i] || in_b[j] != desktop[j])
        })
        .map(|(dx, dy)| (dx, dy, in_a[at(a, dx, dy)]))
        .collect();
    assert!((60..200).contains(&pointer.len()), "{}", pointer.len());

    let blank = m.bus.frames;
    while m.bus.frames == blank {
        m.run(256);
    }
    m.run(m.bus.model.instructions_per_second() / 60 * 55 / 10_000);
    let mut places = std::collections::BTreeSet::new();
    for step in 0..60 {
        let d = if step / 10 % 2 == 0 { 1 } else { -1 };
        m.mouse_move(5 * d, 2 * d);
        m.step_frame();
        let px = screen(m).2;
        let place = (180..460)
            .flat_map(|y| (180..600).map(move |x| (x, y)))
            .find(|&p| pointer.iter().all(|&(dx, dy, v)| px[at(p, dx, dy)] == v));
        let Some(place) = place else {
            panic!(
                "{:?}: a broken pointer in frame {step}, at {:?}",
                m.bus.model,
                m.pointer()
            );
        };
        places.insert(place);
    }
    assert!(places.len() >= 10, "it moved: {places:?}");
}

/// Ask the Finder to erase the start-up disk (it refuses with a stop
/// alert) and click outside the alert: the alert sound plays, through
/// AMIC's buffers at 22,050 Hz.
fn the_finder_beeps(m: &mut Pdm) {
    for _ in 0..300 {
        m.step_frame();
    }
    // The disk's icon, the Special menu, Erase Disk.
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
    let (frames, buffers) = (m.bus.sound.awacs.frames_played, m.bus.sound.buffers);
    m.point_at(40, 440, 1200);
    m.mouse_button(true);
    for f in 0..60 {
        if f == 8 {
            m.mouse_button(false);
        }
        m.run(2_000_000);
        m.drain_audio(&mut pcm);
    }
    let a = &m.bus.sound.awacs;
    assert_eq!(m.bus.sound.rate(), 22_050);
    let played = a.frames_played - frames;
    assert!(played > 4_000, "{played} frames");
    assert!(m.bus.sound.buffers > buffers);
    // The beep is one piece about a quarter of a second long, with no
    // silence inside it, on both sides, and nothing clipped.
    let left: Vec<i16> = pcm.iter().step_by(2).copied().collect();
    let loud: Vec<usize> = (0..left.len())
        .filter(|&i| left[i].unsigned_abs() > 64)
        .collect();
    assert!(!loud.is_empty(), "no beep");
    let (first, last) = (loud[0], loud[loud.len() - 1]);
    assert!(
        (9_000..15_000).contains(&(last - first)),
        "{} frames of sound",
        last - first
    );
    let gap = loud.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    assert!(gap < 100, "a gap of {gap} frames inside the beep");
    let right = pcm.iter().skip(1).step_by(2);
    assert!(right.filter(|s| s.unsigned_abs() > 64).count() > 5_000);
    assert!(pcm.iter().all(|s| s.unsigned_abs() < 32_767), "clipped");
}

/// The 8100 starts System 7.5.3 from ID 0 of its internal Fast SCSI bus
/// (the second 53C94, its pseudo-DMA port and AMIC's second channel), with
/// Curio's bus empty, and keeps going after a state saved on the way.
#[test]
fn the_8100_starts_from_its_internal_bus() {
    let Some(rom) = rom() else { return };
    let Some(disk) = disk() else { return };
    let mut m = Pdm::new(Model::Pm8100, 8);
    assert!(m.load_rom(&rom));
    m.attach_internal_disk(0, disk.clone());
    // From the internal bus the start-up is quicker than from Curio's (the
    // Finder by about a billion instructions): save on the way there. The
    // disks' counters are not in the state.
    m.run(500_000_000);
    let before = m.bus.targets2.blocks_read;
    let state = m.save_state();
    let mut n = Pdm::new(Model::Pm8100, 8);
    assert!(n.load_rom(&rom));
    n.attach_internal_disk(0, disk);
    n.load_state(&state).expect("the state loads");
    m = n;
    let mut ran = 500_000_000u64;
    while !m.finder_running() && ran < 6_000_000_000 {
        m.run(250_000_000);
        ran += 250_000_000;
    }
    assert!(m.finder_running(), "no Finder after {ran}");
    let read = before + m.bus.targets2.blocks_read;
    assert!(read > 1000, "{read} blocks read");
    assert!(
        m.bus.targets2.blocks_read > 0,
        "read after the state was loaded"
    );
    assert_eq!(m.bus.targets.blocks_read, 0);
    assert_ne!(m.bus.scsi.dma2.base, 0, "the second channel was programmed");
}

/// 32 MB in all: the SIMMs' 24 MB are a 16 MB bank and an 8 MB one in
/// their own sockets, and System 7.5.3 starts to the Finder with nearly
/// all of it (BufPtr, `$10C`, just under 32 MB). It used to stop at
/// "Welcome to Macintosh": the model answered the first bank at a second
/// window too and the nanokernel got the same RAM twice.
#[test]
fn system_7_5_3_starts_with_32_mb() {
    let Some(rom) = rom() else { return };
    let Some(disk) = disk() else { return };
    let mut m = Pdm::new(Model::Pm7100, 24);
    assert!(m.load_rom(&rom));
    assert_eq!(m.bus.sockets, [16 << 20, 8 << 20]);
    m.attach_disk(0, disk);
    let mut ran = 0u64;
    while !m.finder_running() && ran < 5_000_000_000 {
        m.run(250_000_000);
        ran += 250_000_000;
    }
    assert!(m.finder_running(), "no Finder after {ran}");
    let long = |a: u32| {
        (0..4).fold(0u32, |v, k| {
            v << 8 | u32::from(m.peek_logical(a + k).unwrap_or(0))
        })
    };
    let buf_ptr = long(0x10C);
    assert!(
        (30 << 20..32 << 20).contains(&buf_ptr),
        "BufPtr {buf_ptr:08x}"
    );
}

/// The long at logical address `at` (as the Mac OS maps it).
fn low_long(m: &Pdm, at: u32) -> u32 {
    u32::from_be_bytes([0, 1, 2, 3].map(|k| m.peek_logical(at + k).unwrap_or(0)))
}

/// The 6100 with nothing in its SIMM sockets: System 7.5.3 starts to the
/// Finder in the board's 8 MB, and again with the PRAM and the disk the
/// first start left. Until its ID register read `A55A 3011` (it read
/// `3010`, which this ROM's product table does not have) the ROM stopped
/// after the chime.
#[test]
fn the_6100_starts_twice_in_its_8_mb() {
    let Some(rom) = rom() else { return };
    let Some(disk) = disk() else { return };
    let mut media = disk;
    let mut pram: Option<Vec<u8>> = None;
    for start in 1..=2 {
        let mut m = Pdm::new(Model::Pm6100, 0);
        assert!(m.load_rom(&rom));
        assert_eq!(m.bus.ram.len(), 8 << 20);
        if let Some(image) = &pram {
            m.bus.cuda.pram[..256].copy_from_slice(image);
        }
        m.attach_disk(0, media);
        let mut ran = 0u64;
        while !m.finder_running() && ran < 8_000_000_000 {
            m.run(250_000_000);
            ran += 250_000_000;
        }
        m.run(500_000_000);
        assert!(m.finder_running(), "start {start}: no Finder");
        assert_eq!(low_word(&m, 0xAF0), 0, "start {start}: a system error");
        // All of the 8 MB and no more: BufPtr just under it.
        let buf_ptr = low_long(&m, 0x10C);
        assert!(
            (7 << 20..8 << 20).contains(&buf_ptr),
            "start {start}: BufPtr {buf_ptr:08x}"
        );
        assert_eq!(m.peek_logical(0xCB3), Some(69), "BoxFlag");
        pram = Some(m.bus.cuda.pram[..256].to_vec());
        media = m.bus.targets.disk_at(0).expect("the disk").to_vec();
    }
}

/// The 6100's pair of SIMMs, which its ROM entry sizes in one window from
/// `0x08000000`: with 16 and with 64 MB of them (24 and 72 MB in all, the
/// most Apple sold) System 7.5.3 starts to the Finder and has all of it
/// (BufPtr, `$10C`, within 2 MB of the top), with a state saved and loaded
/// on the way.
#[test]
fn the_6100_finds_its_simms() {
    let Some(rom) = rom() else { return };
    let Some(disk) = disk() else { return };
    for simm_mb in [16usize, 64] {
        let mut m = Pdm::new(Model::Pm6100, simm_mb);
        assert!(m.load_rom(&rom));
        assert_eq!(m.bus.sockets, [simm_mb << 20]);
        m.attach_disk(0, disk.clone());
        m.run(1_000_000_000);
        let state = m.save_state();
        // (The disk is in it too.)
        let most = ((simm_mb + 9) << 20) + disk.len();
        assert!(state.len() < most, "{} bytes", state.len());
        let mut n = Pdm::new(Model::Pm6100, simm_mb);
        assert!(n.load_rom(&rom));
        n.attach_disk(0, disk.clone());
        n.load_state(&state).expect("the state loads");
        assert_eq!(n.cpu.pc, m.cpu.pc);
        assert!(n.bus.ram == m.bus.ram, "the RAM came back");
        m = n;
        let mut ran = 0u64;
        while !m.finder_running() && ran < 5_000_000_000 {
            m.run(250_000_000);
            ran += 250_000_000;
        }
        assert!(m.finder_running(), "{simm_mb} MB: no Finder after {ran}");
        // (`DSErrCode` holds 40, "Welcome to Macintosh", for a moment more.)
        m.run(500_000_000);
        let top = (8 + simm_mb as u32) << 20;
        let buf_ptr = low_long(&m, 0x10C);
        assert!(
            (top - (2 << 20)..top).contains(&buf_ptr),
            "{simm_mb} MB: BufPtr {buf_ptr:08x}"
        );
        assert_eq!(low_word(&m, 0xAF0), 0, "{simm_mb} MB: a system error");
    }
}

/// The 68k's low-memory word at `at` (as the Mac OS maps it).
fn low_word(m: &Pdm, at: u32) -> u16 {
    u16::from_be_bytes([0, 1].map(|k| m.peek_logical(at + k).unwrap_or(0)))
}

/// Two start-ups in a row with the PRAM the first left, kept in a file as
/// the desktop app keeps it, and the disk as the first left it: the 6100,
/// the 7100 and the 8100, each from the start-up disk and from the System
/// 7.5.3 CD (each of the six with a PRAM file of its own). On the
/// 8500 the second start ended in a bus error: Cuda answered I2C probes of
/// absent chips as if they were there, and under the ROM's DR emulator a
/// video digitizer read the 68k ROM's address `0x40800012`, which nothing
/// maps on that board (docs/power-mac-8500.md). This board's Cuda answers
/// the same probes the same way, but its ROM has no DR emulator and the
/// nanokernel maps the 68k ROM at `0x40800000`, so both starts reach the
/// Finder with no system error (docs/power-mac-pdm.md).
#[test]
fn system_7_5_3_starts_again_with_the_pram_it_left() {
    let Some(rom) = rom() else { return };
    let Some(disk) = disk() else { return };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let Ok(cd) = fixtures::read(
        root.join("disks/Macintosh/System Software/Apple Mac OS 7.5.3/System753.iso"),
    ) else {
        return;
    };
    let dir = fixtures::ScratchDir::new("pdm-pram");
    for (model, from_cd) in [
        (Model::Pm6100, false),
        (Model::Pm6100, true),
        (Model::Pm7100, false),
        (Model::Pm7100, true),
        (Model::Pm8100, false),
        (Model::Pm8100, true),
    ] {
        let what = format!("{model:?} from the {}", if from_cd { "CD" } else { "disk" });
        let medium = if from_cd { "cd" } else { "disk" };
        let pram_file = dir.join(&format!("pram-{model:?}-{medium}.bin"));
        let mut media = if from_cd { cd.clone() } else { disk.clone() };
        for start in 1..=2 {
            let mut m = Pdm::new(model, 16);
            assert!(m.load_rom(&rom));
            if let Ok(image) = std::fs::read(&pram_file) {
                m.bus.cuda.pram[..256].copy_from_slice(&image);
            }
            if from_cd {
                m.bus.targets.attach_cdrom(3, media);
            } else {
                m.attach_disk(0, media);
            }
            let mut ran = 0u64;
            while !m.finder_running() && ran < 8_000_000_000 {
                m.run(250_000_000);
                ran += 250_000_000;
            }
            m.run(500_000_000);
            assert!(m.finder_running(), "{what}, start {start}: no Finder");
            assert_eq!(
                low_word(&m, 0xAF0),
                0,
                "{what}, start {start}: a system error (DSErrCode)"
            );
            // The 68k ROM where the 68k Macs have it, the address the
            // 8500's digitizer read.
            let at: Vec<u8> = (0..4)
                .filter_map(|k| m.peek_logical(0x4080_0010 + k))
                .collect();
            assert_eq!(at, rom[0x10..0x14], "{what}: the ROM at 0x40800000");
            std::fs::write(&pram_file, &m.bus.cuda.pram[..256]).expect("PRAM kept");
            media = if from_cd {
                cd.clone()
            } else {
                m.bus.targets.disk_at(0).expect("the disk").to_vec()
            };
        }
    }
}

/// A later Mac OS from its CD. The PRAM of a new machine says 24-bit
/// addressing: the System turns 32-bit addressing on in it, lets the disc
/// out and restarts by a jump into the ROM, which then waits at the "?"
/// disk (the 68k Macs do the same, docs/quadra-700.md). With the disc put
/// back, the second start with that PRAM reaches the Finder. The ROM used
/// to hang between the two, in its first words with Cuda
/// (`a_mac_that_ignores_a_collision_sends_its_packet_all_the_same`).
fn a_later_system_starts_from_its_cd(model: Model, file: &str) {
    let Some(rom) = rom() else { return };
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../disks/Macintosh/System Software/Installation CD");
    let Ok(disc) = fixtures::read(dir.join(file)) else {
        return;
    };
    let what = format!("{model:?}, {file}");
    // The CD drive of the 8100 is on its internal bus.
    let internal = model == Model::Pm8100;
    let machine = |disc: Vec<u8>, pram: Option<&[u8]>| {
        let mut m = Pdm::new(model, 32);
        assert!(m.load_rom(&rom));
        if let Some(p) = pram {
            m.bus.cuda.pram[..256].copy_from_slice(p);
        }
        let bus = if internal {
            &mut m.bus.targets2
        } else {
            &mut m.bus.targets
        };
        bus.attach_cdrom(3, disc);
        m
    };
    let in_drive = |m: &Pdm| {
        let bus = if internal {
            &m.bus.targets2
        } else {
            &m.bus.targets
        };
        bus.cdrom_present(3)
    };
    let mut m = machine(disc.clone(), None);
    let mut ran = 0u64;
    while in_drive(&m) && ran < 5_000_000_000 {
        m.run(100_000_000);
        ran += 100_000_000;
    }
    assert!(!in_drive(&m), "{what}: the first start kept the disc");
    assert_eq!(
        m.bus.cuda.pram[0x8A] & 0x20,
        0x20,
        "{what}: 32-bit addressing is on in the PRAM"
    );
    m.run(1_500_000_000);
    assert!(question_disk_shown(&mut m), "{what}: no \"?\" disk");
    let pram = m.bus.cuda.pram[..256].to_vec();
    let mut m = machine(disc, Some(&pram));
    ran = 0;
    while !m.finder_running() && ran < 10_000_000_000 {
        m.run(250_000_000);
        ran += 250_000_000;
    }
    m.run(500_000_000);
    assert!(m.finder_running(), "{what}: no Finder after {ran}");
    assert_eq!(low_word(&m, 0xAF0), 0, "{what}: a system error");
    assert!(in_drive(&m), "{what}: started from the disc");
}

const MAC_OS_8_0: &str = "Mac_OS_8.0.iso";
const MAC_OS_8_5: &str = "Mac_OS_8.5.iso";
const MAC_OS_9_0_4: &str = "Mac_OS_9.0.4_English-International.iso";

#[test]
fn the_6100_starts_from_later_cds() {
    for cd in [MAC_OS_8_0, MAC_OS_8_5, MAC_OS_9_0_4] {
        a_later_system_starts_from_its_cd(Model::Pm6100, cd);
    }
}

#[test]
fn the_7100_starts_from_later_cds() {
    for cd in [MAC_OS_8_0, MAC_OS_8_5, MAC_OS_9_0_4] {
        a_later_system_starts_from_its_cd(Model::Pm7100, cd);
    }
}

#[test]
fn the_8100_starts_from_later_cds() {
    for cd in [MAC_OS_8_0, MAC_OS_8_5, MAC_OS_9_0_4] {
        a_later_system_starts_from_its_cd(Model::Pm8100, cd);
    }
}
