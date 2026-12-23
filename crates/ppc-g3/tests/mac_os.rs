//! Boots Mac OS 8.5 from its install CD to the Finder on the Beige G3.
//!
//! Needs a Beige G3 ROM (`G3_ROM`, or a file in `roms/PowerPC/` whose name
//! contains "G3", "Gossamer" or "Beige") and a Mac OS 8.5 install CD image
//! (`G3_MACOS_CD`, or `Mac_OS_8.5.iso` in `disks/` or in
//! `disks/Macintosh/System Software/Installation CD/`). Neither ships
//! with the repository; without them, and in debug builds, the test is
//! skipped.

use ppc_g3::ati::reg;
use ppc_g3::BeigeG3;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn find_rom() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("G3_ROM") {
        return Some(PathBuf::from(p));
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(root().join("roms/PowerPC"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase());
            n.is_some_and(|n| ["g3", "gossamer", "beige"].iter().any(|k| n.contains(k)))
        })
        .collect();
    found.sort_by_key(|p| !p.to_string_lossy().to_uppercase().contains("79D68D63"));
    found.into_iter().next()
}

fn find_cd() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("G3_MACOS_CD") {
        return Some(PathBuf::from(p));
    }
    [
        "disks/Mac_OS_8.5.iso",
        "disks/Macintosh/System Software/Installation CD/Mac_OS_8.5.iso",
    ]
    .iter()
    .map(|p| mac_core::fixtures::locate(root().join(p)))
    .find(|p| p.is_file())
}

/// The cursor position the video driver programmed: (x, y).
fn cursor(m: &BeigeG3) -> (u32, u32) {
    let posn = m.bus.ati.as_ref().unwrap().reg32(reg::CUR_HORZ_VERT_POSN);
    (posn & 0x7FF, (posn >> 16) & 0x7FF)
}

/// Of a 640x480 picture: light and dark pixels in the menu bar's row 10,
/// and white pixels where the Finder opens the disc's window.
fn picture(px: &[u32]) -> (usize, usize, usize) {
    let bar = &px[10 * 640..11 * 640];
    let light = bar.iter().filter(|p| **p & 0xFF >= 0xC0).count();
    let dark = bar.iter().filter(|p| **p & 0xFF < 0x40).count();
    let white = (60..200)
        .flat_map(|y| (150..350).map(move |x| y * 640 + x))
        .filter(|i| px[*i] == 0xFF_FFFF)
        .count();
    (light, dark, white)
}

fn cursor_on(m: &BeigeG3) -> bool {
    m.bus.ati.as_ref().unwrap().reg32(reg::GEN_TEST_CNTL) & 0x80 != 0
}

/// The Mac OS ROM takes over from Open Firmware, finds the CD on the
/// second ATA cell, loads the disc's `.AppleCD` driver, and the system
/// starts from it: 640x480 in 256 colours on the ATI chip, the Finder's
/// menu bar and the disc's window on the desktop, the pointer following
/// the ADB mouse.
#[test]
fn mac_os_8_5_boots_from_its_cd_to_the_finder() {
    let (Some(rom), Some(cd)) = (find_rom(), find_cd()) else {
        mac_core::fixtures::skip(
            "missing Beige G3 ROM or Mac OS 8.5 CD image (G3_ROM, G3_MACOS_CD)",
        );
        return;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(&mac_core::fixtures::read(rom).expect("read ROM")));
    m.bus.attach_cdrom(
        1,
        0,
        Some(mac_core::fixtures::read(cd).expect("read the CD image")),
    );
    // A slower processor than the real one, as the desktop runs it: less
    // work per frame for the host, the same guest time.
    m.bus.mips = 100;

    // The Finder is up when the menu bar has its titles and the disc's
    // window is open (looked for once a second).
    let mut px = Vec::new();
    let mut frames = 0u64;
    let mut up = false;
    while !up && frames < 9000 {
        for _ in 0..60 {
            m.step_frame();
        }
        frames += 60;
        let ati = m.bus.ati.as_ref().unwrap();
        if cursor_on(&m) && ati.render_xrgb(&mut px) == Some((640, 480)) {
            let (light, dark, white) = picture(&px);
            up = light > 400 && dark > 20 && white > 10_000;
        }
    }
    assert!(up, "no Finder after {frames} frames");
    for _ in 0..120 {
        m.step_frame();
    }
    frames += 120;
    eprintln!("Finder after {frames} frames");

    // What it took to get here.
    let ati = m.bus.ati.as_ref().unwrap();
    let (w, h, bpp, _, stride) = ati.mode().expect("a video mode");
    assert_eq!((w, h, bpp, stride), (640, 480, 8, 640));
    assert!(ati.vblanks >= frames, "a vertical blank per frame");
    let packets = m.bus.ata[1].packets.len();
    assert!(packets > 1000, "the system was read from the CD: {packets}");
    assert!(
        m.bus.ata[1].packets.iter().any(|p| p[0] == 0xBE),
        "the ROM reads with READ CD"
    );
    assert!(
        m.bus.mesh.timeouts.iter().take(7).all(|n| *n >= 1),
        "the SCSI bus was scanned: {:?}",
        m.bus.mesh.timeouts
    );
    assert!(m.bus.cuda.autopoll, "ADB autopoll is on");
    assert_eq!(m.resets, 0);

    // The picture: a light menu bar with dark titles, a desktop of many
    // colours, and the window's white content area.
    assert_eq!(ati.render_xrgb(&mut px), Some((640, 480)));
    let (light, dark, white) = picture(&px);
    assert!(
        light > 400 && dark > 20,
        "the menu bar: {light} light, {dark} dark"
    );
    assert!(white > 10_000, "the disc's window is open: {white}");
    let mut colours: Vec<u32> = px.clone();
    colours.sort_unstable();
    colours.dedup();
    assert!(colours.len() > 30, "a colour desktop: {}", colours.len());

    // The pointer follows the mouse (the cursor task runs from the
    // vertical-blank interrupt on Heathrow line 22).
    let before = cursor(&m);
    let packets = m.bus.cuda.key_packets;
    m.mouse_move(60, 40);
    for _ in 0..30 {
        m.step_frame();
    }
    let after = cursor(&m);
    assert!(m.bus.cuda.key_packets > packets, "the mouse was polled");
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "the pointer moved right and down: {before:?} -> {after:?}"
    );
    m.mouse_move(-30, -20);
    for _ in 0..30 {
        m.step_frame();
    }
    let back = cursor(&m);
    assert!(
        back.0 < after.0 && back.1 < after.1,
        "{after:?} -> {back:?}"
    );
    // A saved state brings this desktop back: the same picture, and the
    // system runs on (the disc stays in the drive).
    let mut shot = Vec::new();
    m.bus.ati.as_ref().unwrap().render_xrgb(&mut shot);
    let state = m.save_state();
    m.mouse_move(100, 90);
    for _ in 0..60 {
        m.step_frame();
    }
    let moved = cursor(&m);
    assert_ne!(moved, back);
    m.load_state(&state).expect("the state loads");
    assert_eq!(cursor(&m), back);
    let mut again = Vec::new();
    m.bus.ati.as_ref().unwrap().render_xrgb(&mut again);
    assert!(again == shot, "the saved picture is back");
    m.mouse_move(100, 90);
    for _ in 0..60 {
        m.step_frame();
    }
    assert_eq!(cursor(&m), moved, "and the machine runs on as before");

    // The cursor image is part of the rendered frame.
    let mut with = Vec::new();
    let ati = m.bus.ati.as_ref().unwrap();
    ati.render_xrgb(&mut with);
    let mut plain = ati.clone();
    plain.write(ppc_g3::ati::Target::Reg(0x400 + reg::GEN_TEST_CNTL), 0);
    let mut without = Vec::new();
    plain.render_xrgb(&mut without);
    let differing = with.iter().zip(&without).filter(|(a, b)| a != b).count();
    assert!(
        (20..600).contains(&differing),
        "an arrow: {differing} pixels"
    );
}

/// A full Mac OS 9.0.4 installation at its desktop, started from a disc
/// made of the 8.5 CD's partition map and driver partitions followed by
/// the installed volume (`G3_MACOS9_VOLUME`, or
/// `disks/Macintosh/Volumes/Mac OS 9.0.4.hfv`). `None` (with a message)
/// without the files or in a debug build.
fn mac_os_9_at_its_desktop() -> Option<BeigeG3> {
    mac_os_9_desktop(false)
}

/// Mac OS 9.0.4 at its desktop. Without `ddc` the monitor has no DDC (only
/// its sense lines: the Mac OS starts at 640x480); with it the monitor
/// answers the driver's EDID read and the Mac OS starts at the largest
/// mode it offers.
fn mac_os_9_desktop(ddc: bool) -> Option<BeigeG3> {
    let volume = std::env::var_os("G3_MACOS9_VOLUME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            mac_core::fixtures::locate(root().join("disks/Macintosh/Volumes/Mac OS 9.0.4.hfv"))
        });
    let (Some(rom), Some(cd), true) = (find_rom(), find_cd(), volume.is_file()) else {
        mac_core::fixtures::skip(
            "missing Beige G3 ROM, Mac OS 8.5 CD image or Mac OS 9.0.4 volume",
        );
        return None;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    // The CD up to its HFS partition (512-byte block 964), then the volume.
    let mut disc = mac_core::fixtures::read(cd).expect("read the CD image");
    disc.truncate(964 * 512);
    disc.extend(mac_core::fixtures::read(volume).expect("read the volume"));
    disc.resize(disc.len().next_multiple_of(2048), 0);

    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(&mac_core::fixtures::read(rom).expect("read ROM")));
    if !ddc {
        no_ddc(&mut m);
    }
    m.bus.attach_cdrom(1, 0, Some(disc));
    m.bus.mips = 100;
    // The desktop with the Control Strip along the bottom: its tab is
    // light where the bare desktop is not.
    let mut px = Vec::new();
    let mut frames = 0;
    let strip = |px: &[u32], w: usize, h: usize| {
        (2..400)
            .filter(|x| px[(h - 4) * w + x] & 0xFF >= 0xC0)
            .count()
    };
    loop {
        for _ in 0..120 {
            m.step_frame();
        }
        frames += 120;
        let ati = m.bus.ati.as_ref().unwrap();
        if let (true, Some((w, h))) = (cursor_on(&m), ati.render_xrgb(&mut px)) {
            let menu_bar = (0..w).filter(|x| px[10 * w + x] & 0xFF >= 0xC0).count();
            if (ddc || (w, h) == (640, 480)) && menu_bar > w * 5 / 8 && strip(&px, w, h) > 300 {
                break;
            }
        }
        assert!(frames < 9000, "no Control Strip after {frames} frames");
    }
    for _ in 0..300 {
        m.step_frame();
    }
    eprintln!("Mac OS 9 desktop after {frames} frames");
    Some(m)
}

/// The Control Strip of Mac OS 9 changes the screen: the Mac OS sees a
/// multiple-scan display through the sense lines and offers its
/// resolutions and depths.
#[test]
fn the_guest_changes_resolution_and_depth_on_mac_os_9() {
    let Some(mut m) = mac_os_9_at_its_desktop() else {
        return;
    };
    let mut px = Vec::new();
    let mode = |m: &BeigeG3| m.bus.ati.as_ref().unwrap().mode().map(|v| (v.0, v.1, v.2));
    assert_eq!(mode(&m), Some((640, 480, 8)));
    let state = m.save_state();

    // The resolution module: press on it, drag to "1024 x 768, 60Hz".
    let choose = |m: &mut BeigeG3, module: (i32, i32), item: (i32, i32)| {
        assert!(m.point_at(module.0, module.1, 1200), "{:?}", m.pointer());
        m.mouse_button(true);
        for _ in 0..40 {
            m.step_frame();
        }
        assert!(m.point_at(item.0, item.1, 1200), "{:?}", m.pointer());
        for _ in 0..20 {
            m.step_frame();
        }
        m.mouse_button(false);
        for _ in 0..300 {
            m.step_frame();
        }
    };
    choose(&mut m, (228, 467), (280, 451));
    assert_eq!(mode(&m), Some((1024, 768, 8)));
    let ati = m.bus.ati.as_ref().unwrap();
    assert_eq!(ati.render_xrgb(&mut px), Some((1024, 768)));
    // The menu bar spans the new width and the confirmation alert is up
    // (a white box in the middle of the screen).
    let light = (0..1024)
        .filter(|x| px[10 * 1024 + x] & 0xFF >= 0xC0)
        .count();
    assert!(light > 800, "{light}");
    let white = (330..440)
        .flat_map(|y| (330..700).map(move |x| y * 1024 + x))
        .filter(|i| px[*i] == 0xFF_FFFF)
        .count();
    assert!(white > 20_000, "the alert: {white}");

    // Back at 640x480: the depth module's last entry is millions of colours.
    m.load_state(&state).expect("the state loads");
    assert_eq!(mode(&m), Some((640, 480, 8)));
    choose(&mut m, (197, 467), (230, 452));
    assert_eq!(mode(&m), Some((640, 480, 32)));
    let ati = m.bus.ati.as_ref().unwrap();
    assert_eq!(ati.render_xrgb(&mut px), Some((640, 480)));
    let bar = &px[10 * 640..11 * 640];
    assert!(bar.iter().filter(|p| **p & 0xFF >= 0xC0).count() > 400);
    let mut colours = px.clone();
    colours.sort_unstable();
    colours.dedup();
    assert!(
        colours.len() > 256,
        "more colours than a palette: {}",
        colours.len()
    );
}

fn find_922() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("G3_MACOS922_CD") {
        return Some(PathBuf::from(p));
    }
    [
        "disks/macos-922-uni.iso",
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ]
    .iter()
    .map(|p| mac_core::fixtures::locate(root().join(p)))
    .find(|p| p.is_file())
}

/// The partition types of an Apple partition map, in order.
fn partition_types(disk: &[u8]) -> Vec<String> {
    (1..32)
        .map_while(|b| disk.get(b * 512..b * 512 + 512))
        .take_while(|e| &e[..2] == b"PM")
        .map(|e| {
            let t = &e[48..80];
            String::from_utf8_lossy(&t[..t.iter().position(|c| *c == 0).unwrap_or(32)]).into_owned()
        })
        .collect()
}

/// Mac OS 9.2.2 starts from its CD (`G3_MACOS922_CD`, or
/// `macos-922-uni.iso` in `disks/` or `disks/Macintosh/.../macos-922-uni/`), and
/// its Drive Setup initializes a blank ATA hard disk: the guest writes
/// the partition map, Apple's ATA driver partitions and an HFS volume,
/// which then mounts. The image survives a saved state, and with that
/// disk alone the ROM loads the driver from it.
#[test]
fn drive_setup_on_mac_os_9_2_2_initializes_a_blank_ata_disk() {
    let (Some(rom), Some(cd)) = (find_rom(), find_922()) else {
        mac_core::fixtures::skip("missing Beige G3 ROM or Mac OS 9.2.2 CD image");
        return;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = mac_core::fixtures::read(rom).expect("read ROM");
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(&rom));
    m.bus.attach_cdrom(
        1,
        0,
        Some(mac_core::fixtures::read(cd).expect("read the CD image")),
    );
    m.bus.attach_disk(0, 0, vec![0; 96 << 20]);
    m.bus.mips = 100;
    let mut px = Vec::new();
    run_drive_setup(&mut m, &|m| {
        &ata_disk(m).image.as_ref().unwrap()[..2] == b"ER"
    });
    let d = ata_disk(&m);
    assert!(d.dirty && d.blocks_written > 1000, "{}", d.blocks_written);
    let image = d.image.clone().unwrap();
    let types = partition_types(&image);
    eprintln!("partitions: {types:?}");
    assert_eq!(types[0], "Apple_partition_map");
    assert_eq!(types.iter().filter(|t| *t == "Apple_Driver_ATA").count(), 2);
    assert!(types.iter().any(|t| t == "Apple_HFS"));
    // The driver descriptors of block 0: the 68k and PowerPC ATA drivers.
    assert_eq!(u16::from_be_bytes([image[16], image[17]]), 2);
    assert_eq!(&image[24..26], [0x07, 0x01]);
    // The new volume is on the desktop: its icon under the CD's.
    let ati = m.bus.ati.as_ref().unwrap();
    ati.render_xrgb(&mut px);
    let dark = (100..135)
        .flat_map(|y| (560..625).map(move |x| y * 640 + x))
        .filter(|i| px[*i] & 0xFF < 0x60)
        .count();
    assert!(dark > 150, "the hard disk's icon: {dark}");

    // A saved state carries the written disk.
    let state = m.save_state();
    let mut again = BeigeG3::new(64);
    assert!(again.load_rom(&rom));
    again.bus.attach_cdrom(1, 0, None);
    again.bus.attach_disk(0, 0, vec![0; 96 << 20]);
    again.load_state(&state).expect("the state loads");
    assert!(ata_disk(&again).image.as_ref().unwrap() == &image);

    // The disk alone: the ROM finds Apple's ATA driver on it and runs it
    // (reads far beyond block 0), instead of ignoring the disk.
    let mut alone = BeigeG3::new(64);
    assert!(alone.load_rom(&rom));
    alone.bus.attach_disk(0, 0, image);
    alone.bus.mips = 100;
    for _ in 0..900 {
        alone.step_frame();
    }
    let d = ata_disk(&alone);
    assert!(
        d.blocks_read > 200,
        "the driver was loaded: {}",
        d.blocks_read
    );
    assert!(!d.dirty);
}

fn ata_disk(m: &BeigeG3) -> &ppc_g3::ata::Drive {
    m.bus.ata[0].drives[0].as_ref().unwrap()
}

/// A hard disk in a sparse image file (what the desktop's Create Sparse
/// HDA makes; here blank and 2,047 MB) is the ATA disk in place: Drive
/// Setup sees its real size, initializes it, and the partition map and
/// the drivers are in the file afterwards. The disk used to be the
/// container file read as a raw image, which Drive Setup could not
/// initialize.
#[test]
fn drive_setup_initializes_a_2_gb_sparse_ata_disk() {
    use mac_core::sparse::SparseImage;
    let (Some(rom), Some(cd)) = (find_rom(), find_922()) else {
        mac_core::fixtures::skip("missing Beige G3 ROM or Mac OS 9.2.2 CD image");
        return;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("g3sparse");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("big.hda");
    const SIZE: u64 = 2047 << 20;
    let image = SparseImage::create(&path, SIZE).expect("create the sparse image");
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(&mac_core::fixtures::read(rom).expect("read ROM")));
    m.bus.attach_cdrom(
        1,
        0,
        Some(mac_core::fixtures::read(cd).expect("read the CD image")),
    );
    m.bus.attach_sparse_disk(0, 0, image);
    m.bus.mips = 100;
    assert_eq!(ata_disk(&m).blocks(), SIZE / 512);
    let block0 = |m: &BeigeG3| {
        let mut b = [0u8; 2];
        let s = ata_disk(m).sparse.0.as_ref().unwrap();
        s.read_at(0, &mut b).unwrap();
        b
    };
    run_drive_setup(&mut m, &|m| &block0(m) == b"ER");
    let d = ata_disk(&m);
    assert!(d.blocks_written > 1000, "{}", d.blocks_written);
    // What is in the file, through a handle of its own.
    drop(m);
    let file = SparseImage::open(&path).expect("open the image again");
    assert_eq!(file.len(), SIZE);
    let mut head = vec![0u8; 64 * 512];
    file.read_at(0, &mut head).unwrap();
    let types = partition_types(&head);
    eprintln!("partitions: {types:?}");
    assert_eq!(types[0], "Apple_partition_map");
    assert_eq!(types.iter().filter(|t| *t == "Apple_Driver_ATA").count(), 2);
    assert!(types.iter().any(|t| t == "Apple_HFS"));
    // The disk's size in block 0 (sbBlkCount) is the whole 2,047 MB (Drive
    // Setup leaves the last sector out), and the file holds only what was
    // written.
    let blocks = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as u64;
    assert!(
        (SIZE / 512 - 2048..=SIZE / 512).contains(&blocks),
        "{blocks} blocks"
    );
    let on_host = std::fs::metadata(&path).unwrap().len();
    assert!(on_host < 64 << 20, "{on_host} bytes on the host");
    drop(file);
    let _ = std::fs::remove_dir_all(&dir);
}

/// From power-on with the Mac OS 9.2.2 CD: to the Finder, then Utilities >
/// Drive Setup, the ATA drive, Initialize..., Initialize; returns once
/// `initialized` says the disk is written and the volume has had time to
/// mount.
/// A monitor without DDC: the Mac OS sees only its sense lines (a
/// multiple-scan display) and starts at 640x480, where these tests click.
fn no_ddc(m: &mut BeigeG3) {
    m.bus.ati.as_mut().unwrap().ddc.image.clear();
}

fn run_drive_setup(m: &mut BeigeG3, initialized: &dyn Fn(&BeigeG3) -> bool) {
    no_ddc(m);
    let mut px = Vec::new();
    let mut frames = 0;
    loop {
        for _ in 0..120 {
            m.step_frame();
        }
        frames += 120;
        let ati = m.bus.ati.as_ref().unwrap();
        if cursor_on(m) && ati.render_xrgb(&mut px) == Some((640, 480)) {
            let (light, dark, white) = picture(&px);
            if light > 400 && dark > 20 && white > 10_000 {
                break;
            }
        }
        assert!(frames < 9000, "no Finder after {frames} frames");
    }
    for _ in 0..300 {
        m.step_frame();
    }
    eprintln!("Mac OS 9.2.2 Finder after {frames} frames");
    assert!(!ata_disk(m).dirty, "nothing was written yet");

    let wait = |m: &mut BeigeG3, n: u32| {
        for _ in 0..n {
            m.step_frame();
        }
    };
    let double_click = |m: &mut BeigeG3, x: i32, y: i32| {
        assert!(m.point_at(x, y, 1200), "{:?}", m.pointer());
        for _ in 0..2 {
            m.mouse_button(true);
            for _ in 0..4 {
                m.step_frame();
            }
            m.mouse_button(false);
            for _ in 0..4 {
                m.step_frame();
            }
        }
    };
    // Utilities > Drive Setup; the "<not initialized>" ATA drive;
    // Initialize...; Initialize.
    double_click(m, 330, 212);
    wait(m, 400);
    double_click(m, 187, 175);
    wait(m, 900);
    m.click_at(230, 143);
    wait(m, 120);
    m.click_at(413, 287);
    wait(m, 300);
    m.click_at(427, 279);
    let mut waited = 0;
    while !initialized(m) || waited < 600 {
        wait(m, 60);
        waited += 60;
        assert!(waited < 6000, "the disk was not initialized");
    }
    wait(m, 600);
}

/// Sound on Mac OS 9: the System's `'awgc'` output component binds the
/// Screamer codec (its GCAwacs plug-in reads the codec's revision from
/// `CODEC_STATUS` and registers only for 2 or 3), sets the rate and the
/// volume, and an alert sound goes out through the DAVBus cell's DBDMA
/// output channel as one unbroken piece.
#[test]
fn mac_os_9_binds_the_screamer_and_plays_an_alert_sound() {
    let Some(mut m) = mac_os_9_at_its_desktop() else {
        return;
    };
    // The ROM played its start-up chime out of the ROM (2.35 s at
    // 22,050 Hz), before any system software.
    let s = &m.bus.screamer;
    assert!(s.frames_played >= 50_000, "the chime: {}", s.frames_played);
    // The component is bound: the driver has programmed the codec (input
    // selection, mutes, both attenuators) and chosen 44,100 Hz.
    assert!(s.codec_writes > 50, "codec commands: {}", s.codec_writes);
    assert_eq!(s.rate(), 44_100);
    assert!(!s.little_endian());
    let gain = s.gain();
    assert!(gain[0] > 0 && gain[1] > 0, "not muted: {gain:?}");
    let before = (
        s.frames_played,
        s.codec_writes,
        m.bus.sound_dma[0].descriptors,
    );

    // The Control Strip's volume module: press, drag up the slider, let
    // go. The Mac OS plays the alert sound at the new volume.
    let mut pcm = Vec::new();
    m.drain_audio(&mut pcm);
    pcm.clear();
    assert!(m.point_at(318, 467, 1200), "{:?}", m.pointer());
    m.mouse_button(true);
    for _ in 0..40 {
        m.step_frame();
    }
    assert!(m.point_at(318, 425, 1200), "{:?}", m.pointer());
    for _ in 0..20 {
        m.step_frame();
    }
    m.drain_audio(&mut pcm);
    assert!(pcm.iter().all(|v| *v == 0), "silence until then");
    pcm.clear();
    m.mouse_button(false);
    let mut per_frame = Vec::new();
    for _ in 0..180 {
        m.step_frame();
        let had = pcm.len();
        m.drain_audio(&mut pcm);
        per_frame.push((pcm.len() - had) / 2);
    }

    // DAVBus and DBDMA activity: the output program ran (hundreds of
    // descriptors: two half-buffers of 512 frames, twelve descriptors
    // each) and the codec took its frames.
    let s = &m.bus.screamer;
    let played = s.frames_played - before.0;
    let descriptors = m.bus.sound_dma[0].descriptors - before.2;
    eprintln!(
        "alert sound: {played} frames, {descriptors} descriptors, {} codec writes",
        s.codec_writes - before.1
    );
    assert!(played >= 6_000, "frames played: {played}");
    assert!(descriptors >= 150, "descriptors: {descriptors}");
    assert!(
        !m.bus.sound_dma[0].running(),
        "the driver stopped the channel"
    );
    // The host stream is continuous: a sixtieth of a second every frame,
    // sound or silence.
    assert!(
        per_frame.iter().all(|n| (733..=737).contains(n)),
        "{per_frame:?}"
    );
    assert_eq!(pcm.len(), 2 * per_frame.iter().sum::<usize>());
    // It is a sound: loud, both channels, and smooth (neighbouring samples
    // differ by far less than the level).
    let left: Vec<i32> = pcm.chunks(2).map(|f| i32::from(f[0])).collect();
    let right: Vec<i32> = pcm.chunks(2).map(|f| i32::from(f[1])).collect();
    let peak = left.iter().map(|v| v.abs()).max().unwrap();
    assert!(peak > 2_000, "peak {peak}");
    assert!(right.iter().map(|v| v.abs()).max().unwrap() > 2_000);
    let first = left.iter().position(|v| v.abs() > 300).unwrap();
    let last = left.iter().rposition(|v| v.abs() > 300).unwrap();
    assert!(last - first >= 5_000, "{first}..{last}");
    let body = &left[first..=last];
    let level: i64 = body.iter().map(|v| i64::from(v.abs())).sum();
    let change: i64 = body
        .windows(2)
        .map(|w| i64::from((w[1] - w[0]).abs()))
        .sum();
    assert!(change * 4 < level, "level {level}, change {change}");
    // And in one piece: no stretch of silence inside it (the driver's
    // underrun guard, which restarts the channel after two silent
    // half-buffers, did not strike at the start).
    let mut run = 0;
    let mut longest = 0;
    for v in body {
        run = if *v == 0 { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    assert!(longest < 64, "{longest} frames of silence inside the sound");
}

/// A monitor with DDC: the Mac OS ATI driver reads its EDID over two of
/// the sense lines (SCL on B, SDA on A), names the display after it and
/// offers 640x480 to 1600x1200 (Mac OS 9.0.4 stays in the mode it had;
/// 9.2.2 switches a newly seen monitor to the largest). The Control Strip
/// switches to 1280x1024, a mode the sense lines alone never offer.
#[test]
fn a_ddc_monitor_offers_the_large_modes_on_mac_os_9() {
    let Some(mut m) = mac_os_9_desktop(true) else {
        return;
    };
    let ati = m.bus.ati.as_ref().unwrap();
    assert!(
        ati.ddc.bytes_read >= 128,
        "EDID read: {}",
        ati.ddc.bytes_read
    );
    let mode = |m: &BeigeG3| m.bus.ati.as_ref().unwrap().mode().map(|v| (v.0, v.1, v.2));
    assert_eq!(mode(&m), Some((640, 480, 8)));
    // The resolution module; its menu opens upwards with the largest mode
    // (1600x1200) at the bottom and 1280x1024 above it.
    assert!(m.point_at(228, 467, 1200), "{:?}", m.pointer());
    m.mouse_button(true);
    for _ in 0..40 {
        m.step_frame();
    }
    assert!(m.point_at(280, 438, 1200), "{:?}", m.pointer());
    for _ in 0..20 {
        m.step_frame();
    }
    m.mouse_button(false);
    for _ in 0..300 {
        m.step_frame();
    }
    assert_eq!(mode(&m), Some((1280, 1024, 8)));
    let mut px = Vec::new();
    let ati = m.bus.ati.as_ref().unwrap();
    assert_eq!(ati.render_xrgb(&mut px), Some((1280, 1024)));
    let menu_bar = (0..1280)
        .filter(|x| px[10 * 1280 + x] & 0xFF >= 0xC0)
        .count();
    assert!(
        menu_bar > 800,
        "the menu bar spans the new width: {menu_bar}"
    );
}

/// The PC-style floppy controller (`fdc`, an 82077/PC87308 at Heathrow
/// `+0x15000` with DBDMA channel 1): a 1.44 MB HFS floppy inserted while
/// Mac OS 9 runs is noticed by the ROM's MFM floppy driver, read (the
/// driver sizes the track with READ IDs, then reads through DMA ended by
/// terminal count) and written (the Finder updates a disk it mounts).
#[test]
fn a_floppy_mounts_on_mac_os_9() {
    let Some(mut m) = mac_os_9_at_its_desktop() else {
        return;
    };
    let file = mac_core::hfs_write::HfsFile {
        name: "Hello".into(),
        file_type: *b"TEXT",
        creator: *b"ttxt",
        data: b"Hello from the host.\r".to_vec(),
        rsrc: Vec::new(),
    };
    let image = mac_core::hfs_write::build_volume("Test Floppy", &file, 1_474_560, 0)
        .expect("build the floppy");
    assert!(
        !m.insert_floppy(vec![0; 819_200], false),
        "800K GCR is refused"
    );
    assert!(m.insert_floppy(image.clone(), false));
    for _ in 0..900 {
        m.step_frame();
    }
    let fdc = &m.bus.fdc;
    eprintln!(
        "floppy: {} sectors read, {} written",
        fdc.sectors_read, fdc.sectors_written
    );
    assert!(fdc.sectors_read >= 10, "read: {}", fdc.sectors_read);
    assert!(
        fdc.sectors_written > 0,
        "the Finder writes to a disk it mounts"
    );
    let disk = m.floppy().expect("still in the drive");
    assert!(disk.dirty);
    // Still an HFS volume of that name, with the file's data untouched.
    assert_eq!(&disk.data[1024..1026], b"BD");
    assert_eq!(
        &disk.data[1024 + 0x24..1024 + 0x24 + 12],
        b"\x0bTest Floppy"
    );
    let data = b"Hello from the host.\r";
    assert!(disk.data.windows(data.len()).any(|w| w == data));
    // Out of the drive by hand: the image comes back.
    let out = m.eject_floppy().expect("ejected");
    assert_eq!(out.data.len(), image.len());
    assert!(m.floppy().is_none());
}

/// The volumes the File Manager has mounted: the names in its volume
/// control block queue (`VCBQHdr` at `$356`, the head at `$358`; a VCB's
/// name, `vcbVN`, is a Pascal string at offset 44). Low memory is read
/// through the processor's address translation, so the machine is first
/// run on until data translation is on: stopped inside the nanokernel
/// (`MSR[DR]` clear) the same addresses are physical ones and the queue
/// reads as empty.
fn volumes(m: &mut BeigeG3) -> Vec<String> {
    for _ in 0..1_000_000 {
        if m.cpu.msr & 0x10 != 0 {
            break;
        }
        m.run(100);
    }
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

/// A Beige G3 with the 53C875 card and ATTO's ROM in slot A1, `disk` at
/// SCSI ID 0 on it and the Mac OS 9.2.2 CD, started to the Finder at
/// 640x480.
fn g3_with_a_scsi_card(
    rom: &[u8],
    card_rom: &[u8],
    cd: &[u8],
    disk: mac_core::sparse::SparseImage,
) -> BeigeG3 {
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(rom));
    no_ddc(&mut m);
    let mut card = mac_devices::pci::Card::by_name("scsi-53c875").unwrap();
    card.scsi()
        .unwrap()
        .targets
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(disk));
    assert!(m.insert_pci_card_with_rom("A1", card, Some(card_rom.to_vec())));
    m.bus.attach_cdrom(1, 0, Some(cd.to_vec()));
    m.bus.mips = 100;
    let mut px = Vec::new();
    let mut frames = 0;
    loop {
        for _ in 0..120 {
            m.step_frame();
        }
        frames += 120;
        let ati = m.bus.ati.as_ref().unwrap();
        if cursor_on(&m) && ati.render_xrgb(&mut px) == Some((640, 480)) {
            let (light, dark, white) = picture(&px);
            if light > 400 && dark > 20 && white > 10_000 {
                break;
            }
        }
        assert!(frames < 9000, "no Finder after {frames} frames");
    }
    for _ in 0..600 {
        m.step_frame();
    }
    m
}

/// The 53C875 SCSI card with ATTO's ExpressPCI ROM (1.66) in slot A1 under
/// Mac OS 9.2.2: ATTO's driver scans its bus (SCSI Manager bus 1, the G3's
/// own MESH being bus 0); Drive Setup lists the blank sparse disk at ID 0
/// as "<not initialized>" and initializes it, which mounts "untitled"; the
/// disk holds Apple's partition map with its SCSI driver; a new start from
/// the CD mounts it. Skipped without ATTO's ROM, the ROM or the CD.
#[test]
fn mac_os_9_2_2_mounts_a_disk_on_a_pci_scsi_card() {
    let (Some(rom), Some(cd)) = (find_rom(), find_922()) else {
        mac_core::fixtures::skip("missing Beige G3 ROM or Mac OS 9.2.2 CD image");
        return;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let dir = root().join("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("scsi-53c875").expect("a card");
    let Some((_, card_rom)) = info.find_rom(&dir) else {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the scsi-53c875 card in roms/PowerPC/expansion",
        );
        return;
    };
    let rom = mac_core::fixtures::read(rom).expect("read ROM");
    let cd = mac_core::fixtures::read(cd).expect("read the CD image");
    let tmp = mac_core::fixtures::ScratchDir::new("g3-pci-scsi");
    let image = tmp.join("scsi.hda");
    let disk = mac_core::sparse::SparseImage::create(&image, 200 << 20).unwrap();
    let mut m = g3_with_a_scsi_card(&rom, &card_rom, &cd, disk);
    assert_eq!(volumes(&mut m), ["Mac OS 9.2.2"]);
    let wait = |m: &mut BeigeG3, n: u32| {
        for _ in 0..n {
            m.step_frame();
        }
    };
    let double_click = |m: &mut BeigeG3, x: i32, y: i32| {
        assert!(m.point_at(x, y, 1200), "{:?}", m.pointer());
        for _ in 0..2 {
            m.mouse_button(true);
            wait(m, 4);
            m.mouse_button(false);
            wait(m, 4);
        }
    };
    // Utilities > Drive Setup; the "<not initialized>" SCSI drive on bus
    // 1; Initialize...; Initialize.
    double_click(&mut m, 330, 212);
    wait(&mut m, 400);
    double_click(&mut m, 187, 175);
    wait(&mut m, 1200);
    assert!(m.click_at(230, 153));
    wait(&mut m, 120);
    assert!(m.click_at(413, 287));
    wait(&mut m, 300);
    assert!(m.click_at(427, 279));
    let mut waited = 0;
    while !volumes(&mut m).iter().any(|v| v == "untitled") {
        wait(&mut m, 60);
        waited += 60;
        assert!(waited < 6000, "not mounted: {:?}", volumes(&mut m));
    }
    wait(&mut m, 600);
    let s = m.pci_card("A1").and_then(|c| c.scsi()).expect("the card");
    eprintln!(
        "Drive Setup: {} commands, {} blocks read, {} written",
        s.commands, s.targets.blocks_read, s.targets.blocks_written
    );
    drop(m);
    let disk = mac_core::sparse::SparseImage::open(&image).unwrap();
    let mut head = vec![0u8; 64 * 512];
    disk.read_at(0, &mut head).unwrap();
    let types = partition_types(&head);
    assert!(types.iter().any(|t| t == "Apple_Driver43"), "{types:?}");
    assert!(types.iter().any(|t| t == "Apple_HFS"), "{types:?}");
    // Started again with the disk: mounted at the Finder.
    let mut m = g3_with_a_scsi_card(&rom, &card_rom, &cd, disk);
    let names = volumes(&mut m);
    assert!(names.iter().any(|v| v == "untitled"), "{names:?}");
    drop(m);
}

/// The current application's name (`CurApName`, `$910`), through the MMU.
fn cur_ap_name(m: &BeigeG3) -> String {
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
    let len = byte(0x910).min(31);
    let name: Vec<u8> = (0..u32::from(len)).map(|k| byte(0x911 + k)).collect();
    mac_core::hfs_read::mac_roman(&name)
}

/// The ROM's SCSI driver on MESH no longer stops after its first command
/// (it waited for REQ to drop after the status byte, which the model only
/// showed for one read). With System 7.0.1 at ID 0 the ROM reads the disk
/// and starts its System, which says it will not work on this model: dozens
/// of commands on ID 0, where it used to be one.
#[test]
fn the_rom_reads_a_scsi_disk_on_mesh_past_its_first_command() {
    let Some(rom) = find_rom() else {
        mac_core::fixtures::skip("missing Beige G3 ROM");
        return;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Ok(disk) = mac_core::fixtures::read(root().join("disks/20MB_Test.hda")) else {
        return;
    };
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(&mac_core::fixtures::read(rom).expect("read ROM")));
    no_ddc(&mut m);
    m.bus.attach_scsi_disk(0, disk);
    m.bus.mips = 100;
    let mut frames = 0;
    while m.bus.mesh.scsi_commands[0] < 50 {
        for _ in 0..60 {
            m.step_frame();
        }
        frames += 60;
        assert!(
            frames < 3600,
            "{} commands on ID 0 after {frames} frames",
            m.bus.mesh.scsi_commands[0]
        );
    }
}

/// Mac OS 9.2.2 starts to the Finder from a SCSI disk on the G3's own MESH
/// bus (`disks/SCSI_TEST_8GB.hda`, a sparse image of a disk Drive Setup
/// initialized with Apple's SCSI driver; booted from a copy). Skipped
/// without the ROM or the disk.
#[test]
fn mac_os_9_2_2_starts_from_a_scsi_disk_on_mesh() {
    let Some(rom) = find_rom() else {
        mac_core::fixtures::skip("missing Beige G3 ROM");
        return;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let src = root().join("disks/SCSI_TEST_8GB.hda");
    if !mac_core::fixtures::exists(&src) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("g3-mesh");
    let image = tmp.join("scsi.hda");
    mac_core::fixtures::copy(mac_core::fixtures::locate(&src), &image).expect("copy the disk");
    let disk = mac_core::sparse::SparseImage::open(&image).expect("a sparse image");
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(&mac_core::fixtures::read(rom).expect("read ROM")));
    no_ddc(&mut m);
    m.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(disk));
    m.bus.mips = 100;
    let mut frames = 0;
    loop {
        for _ in 0..120 {
            m.step_frame();
        }
        frames += 120;
        if m.cpu.msr & 0x10 != 0 && cur_ap_name(&m) == "Finder" {
            break;
        }
        assert!(
            frames < 9000,
            "no Finder after {frames} frames ({} commands on ID 0)",
            m.bus.mesh.scsi_commands[0]
        );
    }
    assert_eq!(volumes(&mut m), ["SCSI Test"]);
    assert_eq!(m.bus.mesh.timeouts[0], 0, "ID 0 always answered");
}
