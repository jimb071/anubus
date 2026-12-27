//! The compact Macs on floppies: the 512K (M11), the SE (M01) and the SE
//! FDHD (M26).

use super::*;

fn command(m: &mut Mac68k, adb: u8) {
    m.key_event(0x37, true);
    run(m, 5);
    m.key_event(adb, true);
    run(m, 5);
    m.key_event(adb, false);
    m.key_event(0x37, false);
}

/// M11: the Macintosh 512K profile (`configs/matrix/matrix-11-mac128k-1.1.toml`,
/// its two 1984 floppies copied) through the app's builder.
#[test]
fn m11_mac_512k_system_1_1_two_floppies_macwrite_eject_state_and_restart() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-11-mac128k-1.1.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let fd1 = config::resolve(p.floppy1.as_deref().expect("floppy 1"));
    let fd2 = config::resolve(p.floppy2.as_deref().expect("floppy 2"));
    let paint = fd1.with_file_name("Paint.image.bin");
    if ![&fd1, &fd2, &paint, &p.rom_path()]
        .iter()
        .all(mac_core::fixtures::exists)
    {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m11");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let (c1, c2) = (
        tmp.join("System Disk.image.bin"),
        tmp.join("Write.image.bin"),
    );
    mac_core::fixtures::copy(&fd1, &c1).unwrap();
    mac_core::fixtures::copy(&fd2, &c2).unwrap();
    p.floppy1 = Some(c1.to_string_lossy().into_owned());
    p.floppy2 = Some(c2.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::Compact(m) = &mut mac else {
        panic!("not a compact Mac");
    };
    assert_eq!(m.model, mac_classic::Model::Mac128K);
    let mut pcm = Vec::new();
    for _ in 0..120 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    // 1. The boot beep, then System 1.1's Finder with 512 KB and both
    // floppies (the external one put in when the Finder runs).
    let peak = pcm.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
    assert!(peak > 1000, "no boot beep: peak {peak}");
    let at = 120 + finder(m, 5_000);
    run(m, 300);
    shot(m, "m11-finder");
    assert_eq!(m.g32(0x108), 0x8_0000, "MemTop: 512 KB");
    let vols = || {
        [
            ("System Disk".to_string(), -1i16),
            ("Write".to_string(), -2i16),
        ]
    };
    assert_eq!(m.mounted_volumes(), vols());
    // 2. The Write disk's window; Sample Memo opens MacWrite with it.
    let desktop = black(m, 40, 60, 300, 200);
    click(m, 470, 105);
    click(m, 470, 105);
    run(m, 300);
    shot(m, "m11-write");
    assert!(black(m, 40, 60, 300, 200) < desktop / 2.0, "no window");
    click(m, 212, 92);
    click(m, 212, 92);
    let mut f = 0;
    while !(0..8).all(|i| m.g8(0x910 + i) == b"MacWrite"[i as usize]) {
        run(m, 1);
        f += 1;
        assert!(f < 3000, "MacWrite did not start");
    }
    run(m, 400);
    shot(m, "m11-memo");
    // 3. Typing at the insertion point (the memo's start): "Hi ".
    let before = area(m, 0, 60, 512, 330);
    for (code, shift) in [(0x04u8, true), (0x22, false), (0x31, false)] {
        if shift {
            m.key_event(0x38, true);
            run(m, 3);
        }
        m.key_event(code, true);
        run(m, 4);
        m.key_event(code, false);
        run(m, 4);
        if shift {
            m.key_event(0x38, false);
            run(m, 3);
        }
    }
    run(m, 60);
    shot(m, "m11-typed");
    assert_ne!(area(m, 0, 60, 512, 330), before, "the typing drew");
    // File > Quit, "Save changes" No: back to the Finder.
    point(m, 55, 9);
    m.mouse_button(true);
    run(m, 10);
    point(m, 60, 139);
    run(m, 6);
    m.mouse_button(false);
    run(m, 240);
    shot(m, "m11-save-question");
    click(m, 116, 195);
    finder(m, 3_000);
    run(m, 200);
    // 4. Write selected and ejected with Command-E; Paint into the
    // external drive in its place. MacWrite was launched from Write,
    // whose System and Finder then took over (System 1.x switches to
    // the System of the application's disk): Write is now the top
    // icon, the System Disk the second.
    click(m, 470, 45);
    command(m, 0x0E);
    let mut f = 0;
    while m.floppy_data(2).is_some() {
        run(m, 1);
        f += 1;
        assert!(f < 600, "Write was not ejected");
    }
    assert!(m.take_ejected(2).is_some(), "the ejected disk comes back");
    assert!(m.floppy_data(1).is_some(), "the System Disk stays in");
    assert_eq!(m.control_log.last(), Some(&(2, 7)), "an eject of drive 2");
    run(m, 60);
    let paint_bytes = std::fs::read(&paint).unwrap();
    assert!(m.insert_floppy_now(2, paint_bytes));
    let mut f = 0;
    while !m.mounted_volumes().iter().any(|v| v.0 == "Paint ") {
        run(m, 1);
        f += 1;
        assert!(f < 600, "Paint did not mount: {:?}", m.mounted_volumes());
    }
    run(m, 120);
    shot(m, "m11-swapped");
    // 5. A state saved, the machine run on, the state loaded: the same
    // picture, and the Mac goes on from it.
    let state = m.save_state();
    let saved = m.framebuffer().data.to_vec();
    click(m, 470, 45);
    click(m, 470, 45);
    run(m, 200);
    assert_ne!(m.framebuffer().data, &saved[..], "the window opened");
    m.load_state(&state).expect("the state loads");
    assert_eq!(m.framebuffer().data, &saved[..], "the saved picture");
    run(m, 60);
    assert!(m.finder_running());
    // 6. Restart (the 128K has no Restart command; the programmer's
    // switch): the Finder again from the System Disk, Paint mounted.
    m.reset();
    let again = finder(m, 3_000);
    run(m, 200);
    shot(m, "m11-restarted");
    assert_eq!(
        m.mounted_volumes()
            .iter()
            .map(|v| v.0.as_str())
            .collect::<Vec<_>>(),
        ["System Disk", "Paint "]
    );
    assert!(m.fault().is_none());
    println!(
            "M11: beep peak {peak}; the Finder at frame {at}; after the reset, {again} frames; state {} KB",
            state.len() / 1024
        );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// M01: the Macintosh SE profile (`configs/matrix/matrix-01-se-6.0.3.toml`,
/// its floppy copied) through the app's builder, then its checklist:
/// the startup chime and System 6.0.3 from the floppy to the Finder
/// with 4 MB; the disk's window opened and dragged by its title; the
/// Apple and Special menus; the disk ejected with Command-E (its icon
/// stays, dimmed, as System 6 keeps an ejected volume); a blank 800K
/// floppy inserted, which the Finder offers to initialize,
/// initialized two-sided as "Untitled" (an HFS volume: it was a 400K
/// MFS one, see `Mac68k::keep_two_side_format`); that disk ejected,
/// the startup disk put back, Special > Restart (which ejects the
/// floppy; the ROM's question mark until it goes back in) to the
/// Finder, the restart counted; then Shut Down, to "You may now
/// switch off your Macintosh safely". Screens in the temporary
/// directory (`matrix-m01-*.png`).
#[test]
fn m01_se_system_6_0_3_floppy_finder_eject_initialize_restart_and_shut_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-01-se-6.0.3.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let fd = config::resolve(p.floppy1.as_deref().expect("floppy 1"));
    if !mac_core::fixtures::exists(&fd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m01");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let copy = tmp.join("System_6.0.3.dsk");
    mac_core::fixtures::copy(&fd, &copy).unwrap();
    p.floppy1 = Some(copy.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::Compact(m) = &mut mac else {
        panic!("not a compact Mac");
    };
    // 1. The startup chime (the profile does not skip it), then the
    // Finder from the floppy, with the profile's 4 MB.
    let mut pcm = Vec::new();
    for _ in 0..150 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    let peak = pcm.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
    assert!(peak > 1000, "no startup chime: peak {peak}");
    let at = 150 + finder(m, 20_000);
    run(m, 600);
    shot(m, "m01-finder");
    assert_eq!(m.g32(0x108), 0x40_0000, "MemTop: 4 MB");
    assert_eq!(m.mounted_volumes(), [("System Tools".to_string(), -1)]);
    // 2. The disk's window, dragged by its title; the menus.
    let desktop = black(m, 120, 120, 320, 200);
    click(m, 470, 45);
    click(m, 470, 45);
    run(m, 300);
    shot(m, "m01-window");
    assert!(black(m, 120, 120, 320, 200) < desktop / 2.0, "no window");
    point(m, 100, 31);
    m.mouse_button(true);
    run(m, 10);
    point(m, 180, 131);
    run(m, 10);
    m.mouse_button(false);
    run(m, 120);
    shot(m, "m01-dragged");
    let grey = (desktop - 0.1)..(desktop + 0.1);
    assert!(grey.contains(&black(m, 20, 40, 80, 100)), "where it was");
    assert!(black(m, 150, 180, 400, 250) < 0.15, "where it went");
    for (x, what) in [(22, "apple"), (190, "special")] {
        let before = area(m, 0, 20, 512, 140);
        point(m, x, 9);
        m.mouse_button(true);
        run(m, 60);
        shot(m, &format!("m01-{what}"));
        let after = area(m, 0, 20, 512, 140);
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert!(changed > 300, "the {what} menu: {changed} bytes changed");
        m.mouse_button(false);
        run(m, 60);
    }
    // 3. Command-E on the selected disk; a blank floppy, initialized.
    click(m, 470, 45);
    run(m, 30);
    command(m, 0x0E);
    run(m, 300);
    shot(m, "m01-ejected");
    assert!(m.floppy_data(1).is_none(), "ejected");
    let tools = m.take_ejected(1).expect("the startup disk's contents");
    assert_eq!(m.mounted_volumes().len(), 1, "kept, offline");
    assert!(m.insert_floppy_now(1, vec![0; 800 * 1024]));
    run(m, 400);
    shot(m, "m01-blank");
    // "Do you want to initialize it?": Two-Sided, Erase, the name's OK.
    assert!(black(m, 110, 75, 400, 185) < 0.2, "no dialog");
    for (x, y, wait) in [(346, 159, 120), (344, 159, 300), (254, 159, 2400)] {
        click(m, x, y);
        run(m, wait);
    }
    shot(m, "m01-initialized");
    let vols = m.mounted_volumes();
    assert!(vols.iter().any(|v| v.0 == "Untitled"), "{vols:?}");
    let blank = m.floppy_data(1).expect("in the drive");
    assert_eq!(&blank[1024..1026], b"BD", "an HFS volume written");
    // 4. That disk out, the startup disk back, Special > Restart.
    click(m, 470, 103);
    run(m, 30);
    command(m, 0x0E);
    run(m, 300);
    shot(m, "m01-untitled-out");
    assert!(m.floppy_data(1).is_none(), "Untitled ejected");
    assert!(m.insert_floppy_now(1, tools));
    run(m, 300);
    shot(m, "m01-tools-back");
    let restarts = m.restarts;
    point(m, 190, 9);
    m.mouse_button(true);
    run(m, 20);
    point(m, 190, 107);
    run(m, 20);
    shot(m, "m01-restart-menu");
    m.mouse_button(false);
    // Restart ejects the floppy (as System 6 does), and the ROM, with
    // no disk, shows the disk with the question mark: the startup disk
    // goes back in, as a person would put it back.
    let mut f = 0;
    while m.floppy_data(1).is_some() || !m.icon_shown {
        m.step_frame();
        f += 1;
        assert!(f < 3000, "no restart to the question mark");
    }
    shot(m, "m01-question-mark");
    let tools = m.take_ejected(1).expect("the startup disk, ejected");
    assert!(m.insert_floppy_now(1, tools));
    let again = finder(m, 20_000);
    run(m, 600);
    shot(m, "m01-restarted");
    assert!(m.restarts > restarts, "the guest restarted");
    assert_eq!(m.mounted_volumes(), [("System Tools".to_string(), -1)]);
    // Shut Down: the floppy comes out, and the SE (no soft power)
    // says it may be switched off.
    point(m, 190, 9);
    m.mouse_button(true);
    run(m, 20);
    point(m, 190, 123);
    run(m, 20);
    m.mouse_button(false);
    let mut f = 0;
    while m.floppy_data(1).is_some() {
        m.step_frame();
        f += 1;
        assert!(f < 3000, "Shut Down did not eject the floppy");
    }
    run(m, 300);
    shot(m, "m01-shut-down");
    assert!(black(m, 0, 200, 512, 340) > 0.95, "the black screen");
    assert!(black(m, 80, 80, 440, 120) < 0.2, "its message box");
    eprintln!("M01: the Finder at frame {at}, again {again} frames after the restart");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// M26: the Macintosh SE FDHD profile
/// (`configs/matrix/matrix-26-sefdhd-6.0.8.toml`, its floppy copied) through
/// the app's builder: the ROM's own floppy driver on the SWIM. The
/// startup chime and System 6.0.8 from the internal 1.44 MB drive to
/// the Finder with 4 MB; an 800K disk in the external drive mounts
/// (GCR, through the IWM) and is ejected with Command-E; a blank 1.44
/// MB disk in the external drive is initialized by the Finder (every
/// track formatted and written through the ISM in MFM) and holds an
/// HFS volume; a state saved and loaded; Shut Down. Screens in the
/// temporary directory (`matrix-m26-*.png`).
#[test]
fn m26_se_fdhd_two_superdrives_800k_eject_initialize_state_and_shut_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-26-sefdhd-6.0.8.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let fd = config::resolve(p.floppy1.as_deref().expect("floppy 1"));
    let gcr = config::resolve("disks/System_6.0.3.dsk");
    if ![&fd, &gcr, &p.rom_path()]
        .iter()
        .all(mac_core::fixtures::exists)
    {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m26");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let copy = tmp.join("System_6.0.8.dsk");
    mac_core::fixtures::copy(&fd, &copy).unwrap();
    p.floppy1 = Some(copy.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::Compact(m) = &mut mac else {
        panic!("not a compact Mac");
    };
    assert_eq!(m.model, mac_classic::Model::SeFdhd);
    assert!(!m.hle_active(), "no driver hooks: the SWIM is modelled");
    // 1. The chime, then the Finder from the internal drive (drive 1).
    let mut pcm = Vec::new();
    for _ in 0..150 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    let peak = pcm.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
    assert!(peak > 1000, "no startup chime: peak {peak}");
    let at = 150 + finder(m, 20_000);
    run(m, 600);
    shot(m, "m26-finder");
    assert_eq!(m.g32(0x108), 0x40_0000, "MemTop: 4 MB");
    let vols = m.mounted_volumes();
    assert_eq!(vols.len(), 1, "{vols:?}");
    let startup = vols[0].0.clone();
    // 2. An 800K disk in the external drive: drive 2, read in GCR.
    let gcr_bytes = std::fs::read(&gcr).unwrap();
    assert!(m.insert_floppy_now(2, gcr_bytes));
    let mut f = 0;
    while m.mounted_volumes().len() < 2 {
        run(m, 1);
        f += 1;
        assert!(
            f < 900,
            "the 800K disk did not mount: {:?}",
            m.mounted_volumes()
        );
    }
    run(m, 300);
    shot(m, "m26-800k");
    let vols = m.mounted_volumes();
    let second = vols.iter().find(|v| v.0 != startup).unwrap().0.clone();
    assert!(
        m.fd_io[1][0] > 0,
        "read from the external drive: {:?}",
        m.fd_io
    );
    // 3. Selected (the second icon) and ejected with Command-E.
    click(m, 470, 103);
    run(m, 30);
    command(m, 0x0E);
    let mut f = 0;
    while m.floppy_data(2).is_some() {
        run(m, 1);
        f += 1;
        assert!(f < 900, "the 800K disk was not ejected");
    }
    run(m, 120);
    shot(m, "m26-ejected");
    assert!(m.take_ejected(2).is_some(), "the ejected disk comes back");
    assert!(m.floppy_data(1).is_some(), "the startup disk stays in");
    // 4. A blank 800K disk in the external drive, initialized
    // two-sided: GCR tracks formatted and written through the IWM.
    assert!(m.insert_floppy_now(2, vec![0; 819_200]));
    run(m, 600);
    shot(m, "m26-blank-800k");
    assert!(black(m, 110, 75, 400, 185) < 0.2, "no dialog");
    // Two-Sided, Erase, and the name's OK.
    click(m, 346, 159);
    run(m, 120);
    click(m, 344, 159);
    run(m, 300);
    shot(m, "m26-name-800k");
    click(m, 254, 159);
    let mut f = 0;
    while !m.mounted_volumes().iter().any(|v| v.0 == "Untitled") {
        run(m, 10);
        f += 10;
        assert!(
            f < 20_000,
            "800K not initialized: {:?}",
            m.mounted_volumes()
        );
    }
    let gcr_formatted_in = f;
    run(m, 300);
    shot(m, "m26-initialized-800k");
    let disk = m.floppy_data(2).expect("in the drive").to_vec();
    assert_eq!(&disk[1024..1026], b"BD", "an HFS volume written");
    let blocks = u32::from(u16::from_be_bytes([disk[1024 + 18], disk[1024 + 19]]));
    let block = u32::from_be_bytes(disk[1024 + 20..1024 + 24].try_into().unwrap());
    assert!(
        (780_000..819_200).contains(&(blocks * block)),
        "two-sided: {blocks} x {block}"
    );
    click(m, 470, 165);
    run(m, 30);
    command(m, 0x0E);
    let mut f = 0;
    while m.floppy_data(2).is_some() {
        run(m, 1);
        f += 1;
        assert!(f < 900, "the 800K Untitled was not ejected");
    }
    run(m, 120);
    assert!(m.take_ejected(2).is_some());
    // 5. A blank 1.44 MB disk in the external drive.
    assert!(m.insert_floppy_now(2, vec![0; 1_474_560]));
    run(m, 600);
    shot(m, "m26-blank");
    assert!(black(m, 110, 75, 400, 185) < 0.2, "no dialog");
    // Initialize, Erase, and the name's OK: the driver formats and
    // verifies all 160 tracks, the Finder writes an HFS volume.
    click(m, 345, 159);
    run(m, 200);
    shot(m, "m26-erase");
    click(m, 344, 159);
    run(m, 300);
    shot(m, "m26-name");
    click(m, 254, 159);
    let mut f = 0;
    let untitled = |m: &mut Mac68k| {
        m.mounted_volumes()
            .iter()
            .filter(|v| v.0 == "Untitled")
            .count()
    };
    while untitled(m) < 2 {
        run(m, 10);
        f += 10;
        assert!(f < 20_000, "not initialized: {:?}", m.mounted_volumes());
    }
    let formatted_in = f;
    run(m, 300);
    shot(m, "m26-initialized");
    let formatted = m.floppy_data(2).expect("in the drive").to_vec();
    assert_eq!(&formatted[1024..1026], b"BD", "an HFS volume written");
    let vol = mac_core::hfs_read::Volume::open(&formatted).expect("a good HFS volume");
    assert!(vol.entries().iter().any(|e| e.name == "Untitled"));
    // Its size: 1.44 MB, from the drive's own report of the disk.
    let blocks = u32::from(u16::from_be_bytes([
        formatted[1024 + 18],
        formatted[1024 + 19],
    ]));
    let block = u32::from_be_bytes(formatted[1024 + 20..1024 + 24].try_into().unwrap());
    assert!(blocks * block > 1_400_000, "{blocks} x {block}");
    // 5. A state saved, the machine run on, the state loaded: the same
    // picture, and the Mac goes on (the SWIM and its drives included).
    let state = m.save_state();
    let saved = m.framebuffer().data.to_vec();
    click(m, 470, 45);
    click(m, 470, 45);
    run(m, 300);
    assert_ne!(m.framebuffer().data, &saved[..], "the window opened");
    m.load_state(&state).expect("the state loads");
    assert_eq!(m.framebuffer().data, &saved[..], "the saved picture");
    // The 1.44 MB Untitled (the fourth icon; the third is the 800K
    // one, ejected).
    click(m, 470, 230);
    click(m, 470, 230);
    run(m, 300);
    shot(m, "m26-after-state");
    assert_ne!(m.framebuffer().data, &saved[..], "Untitled's window opened");
    // 6. Shut Down: both floppies come out, and the SE FDHD says it
    // may be switched off.
    point(m, 190, 9);
    m.mouse_button(true);
    run(m, 20);
    point(m, 190, 123);
    run(m, 20);
    m.mouse_button(false);
    let mut f = 0;
    while m.floppy_data(1).is_some() || m.floppy_data(2).is_some() {
        m.step_frame();
        f += 1;
        assert!(f < 3000, "Shut Down did not eject the floppies");
    }
    run(m, 300);
    shot(m, "m26-shut-down");
    assert!(black(m, 0, 200, 512, 340) > 0.95, "the black screen");
    let startup_disk = m.take_ejected(1).expect("the startup disk");
    assert!(mac_core::hfs_read::Volume::open(&startup_disk).is_ok());
    assert!(m.take_ejected(2).is_some(), "Untitled");
    assert!(m.fault().is_none());
    eprintln!(
        "M26: the Finder at frame {at}; {second} mounted from the external drive; \
             800K initialized in {gcr_formatted_in} frames, 1.44 MB in {formatted_in}; \
             blocks moved {:?}",
        m.fd_io
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
