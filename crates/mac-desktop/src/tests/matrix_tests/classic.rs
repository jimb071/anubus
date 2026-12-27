//! The Classic: System 6.0.8 from a floppy (M02) and System 7.0.1 from a
//! SCSI disk (M03).

use super::*;

fn compact(a: &mut App) -> &mut Mac68k {
    match &mut a.mac {
        Mac::Compact(m) => m,
        _ => panic!("not a compact Mac"),
    }
}

/// M02: the Macintosh Classic profile
/// (`configs/matrix/matrix-02-classic-6.0.8.toml`, its 1.44 MB floppy copied)
/// built as the app builds it and run inside the app (`App`, for F5
/// and F9), then its checklist: the startup chime and System 6.0.8
/// from the floppy to the Finder with 4 MB; the Apple menu; the
/// Control Panel opened from it and the desktop pattern changed (grey
/// to the next, black), which the System writes to the floppy; F5,
/// then the disk's window opened, then F9: the screen as it was saved,
/// and the Mac goes on (Special opens); Shut Down, to "You may now
/// switch off your Macintosh safely". Printing (checklist step 3) is
/// not here: the floppy has no printer driver, and no System 6
/// LaserWriter driver is among the fixtures. Screens in the temporary
/// directory (`matrix-m02-*.png`).
#[test]
fn m02_classic_system_6_0_8_floppy_control_panel_quick_state_and_shut_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-02-classic-6.0.8.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let fd = config::resolve(p.floppy1.as_deref().expect("floppy 1"));
    if !mac_core::fixtures::exists(&fd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m02");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let copy = tmp.join("System_6.0.8.dsk");
    mac_core::fixtures::copy(&fd, &copy).unwrap();
    p.floppy1 = Some(copy.to_string_lossy().into_owned());
    p.name = format!("test-matrix-m02-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    let m = compact(&mut a);
    // 1. The chime, then the Finder from the floppy with 4 MB.
    let mut pcm = Vec::new();
    for _ in 0..150 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    let peak = pcm.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
    assert!(peak > 1000, "no startup chime: peak {peak}");
    let at = 150 + finder(m, 20_000);
    run(m, 600);
    shot(m, "m02-finder");
    assert_eq!(m.g32(0x108), 0x40_0000, "MemTop: 4 MB");
    assert_eq!(m.mounted_volumes(), [("System Startup".to_string(), -1)]);
    // 2. Apple menu > Control Panel; the desktop pattern's next one,
    // set by a click on its preview; the window closed.
    let grey = black(m, 0, 300, 400, 340);
    assert!((0.4..0.6).contains(&grey), "the grey desktop: {grey}");
    point(m, 22, 9);
    m.mouse_button(true);
    run(m, 60);
    shot(m, "m02-apple");
    point(m, 60, 123);
    run(m, 10);
    m.mouse_button(false);
    run(m, 600);
    shot(m, "m02-control-panel");
    assert!(black(m, 190, 140, 255, 150) < 0.5, "no Control Panel");
    let written = m.fd_io[0][1];
    click(m, 297, 69);
    run(m, 60);
    click(m, 275, 92);
    run(m, 120);
    click(m, 107, 43);
    run(m, 600);
    shot(m, "m02-pattern");
    assert!(
        black(m, 0, 300, 400, 340) > 0.95,
        "the desktop is not black"
    );
    assert!(
        m.fd_io[0][1] > written,
        "the pattern was not saved to the disk"
    );
    // 4. F5; the disk's window opened; F9 brings back the screen.
    let saved: Vec<u8> = m.framebuffer().data.to_vec();
    let quick = a.quick_path();
    a.host_key_pressed(HostKey::QuickSave);
    assert!(quick.exists(), "F5 wrote {}", quick.display());
    let m = compact(&mut a);
    click(m, 470, 45);
    click(m, 470, 45);
    run(m, 300);
    shot(m, "m02-window");
    assert_ne!(m.framebuffer().data, &saved[..], "the window opened");
    a.host_key_pressed(HostKey::QuickLoad);
    let _ = std::fs::remove_file(&quick);
    let m = compact(&mut a);
    assert_eq!(m.framebuffer().data, &saved[..], "F9: the saved screen");
    run(m, 120);
    let before = area(m, 0, 20, 512, 140);
    point(m, 190, 9);
    m.mouse_button(true);
    run(m, 60);
    let changed = before
        .iter()
        .zip(&area(m, 0, 20, 512, 140))
        .filter(|(x, y)| x != y)
        .count();
    assert!(
        changed > 300,
        "the loaded Mac's Special menu: {changed} bytes changed"
    );
    // 5. Special > Shut Down: the floppy comes out, then the message.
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
    shot(m, "m02-shut-down");
    assert!(black(m, 0, 200, 512, 340) > 0.95, "the black screen");
    assert!(black(m, 80, 80, 440, 120) < 0.2, "its message box");
    eprintln!("M02: the Finder at frame {at}");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The System Folder on the disk at SCSI `id`, as the image holds it
/// now: each path with both forks.
fn system_folder(m: &Mac68k, id: u8) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let disk = m.scsi().disk_at(id).expect("attached").to_vec();
    let v = mac_core::hfs_read::Volume::open(&disk).expect("an HFS volume");
    let mut out: Vec<_> = v
        .entries()
        .iter()
        .filter(|e| v.path(e).first().map(String::as_str) == Some("System Folder"))
        .map(|e| {
            let forks = |r| {
                if e.dir {
                    Vec::new()
                } else {
                    v.read(e, r).expect("a fork")
                }
            };
            (v.path(e).join("/"), forks(false), forks(true))
        })
        .collect();
    out.sort();
    out
}

/// M03: the Macintosh Classic profile with System 7.0.1 on SCSI ID 0
/// and a 20 MB data disk on ID 1
/// (`configs/matrix/matrix-03-classic-7.0.1-hd.toml`, both disks copied), run
/// inside the app, with ID 0 as the profile's start-up disk (the ROM
/// otherwise starts from the highest ID). Its checklist: the chime
/// and the Finder with both disks; the System Folder dragged from the
/// start-up disk onto the 20 MB disk's icon, the copy compared fork by
/// fork on the disk; About This Macintosh (4,096K, by eye in the
/// screen); Special > Restart, back to the Finder with both disks (the
/// second was missing after a restart: `Mac68k::watch_restarts`) and
/// the copy as it was; Special > Shut Down, to "It is now safe to
/// switch off your Macintosh"; the app writes the disks back and the
/// copy is in the 20 MB disk's file. Screens in the temporary
/// directory (`matrix-m03-*.png`).
#[test]
fn m03_classic_system_7_0_1_scsi_copy_restart_about_and_shut_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-03-classic-7.0.1-hd.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let hd = config::resolve(p.scsi_hd.as_deref().expect("ID 0"));
    let hd2 = config::resolve(p.scsi_hd2.as_deref().expect("ID 1"));
    if !mac_core::fixtures::exists(&hd)
        || !mac_core::fixtures::exists(&hd2)
        || !mac_core::fixtures::exists(p.rom_path())
    {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m03");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    for (from, to, slot) in [(&hd, "System_7.0.1.hda", 0), (&hd2, "20MB_Test.hda", 1)] {
        let copy = tmp.join(to);
        mac_core::fixtures::copy(from, &copy).unwrap();
        let c = Some(copy.to_string_lossy().into_owned());
        if slot == 0 {
            p.scsi_hd = c
        } else {
            p.scsi_hd2 = c
        }
    }
    p.name = format!("test-matrix-m03-{}", std::process::id());
    // Start from ID 0 (the profile's start-up disk setting): with no
    // choice in PRAM the ROM takes the disk with the highest ID, the 20
    // MB one with its Disk Tools. The PRAM starts blank here, so the
    // ROM sets it up before the record goes in.
    p.startup_scsi_id = Some(0);
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    let m = compact(&mut a);
    let mut pcm = Vec::new();
    for _ in 0..150 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    let peak = pcm.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
    assert!(peak > 1000, "no startup chime: peak {peak}");
    let at = 150 + finder(m, 20_000);
    run(m, 900);
    shot(m, "m03-finder");
    click(m, 470, 52);
    click(m, 470, 52);
    run(m, 300);
    shot(m, "m03-disk");
    point(m, 28, 88);
    m.mouse_button(true);
    run(m, 10);
    point(m, 470, 101);
    run(m, 10);
    m.mouse_button(false);
    run(m, 120);
    shot(m, "m03-copying");
    let mut last = m.framebuffer().data.to_vec();
    let (mut still, mut f) = (0, 0);
    while still < 300 {
        run(m, 30);
        f += 30;
        assert!(f < 30_000, "the copy did not finish");
        let now = m.framebuffer().data.to_vec();
        still = if now == last { still + 30 } else { 0 };
        last = now;
    }
    shot(m, "m03-copied");
    let (src, dst) = (system_folder(m, 0), system_folder(m, 1));
    assert_eq!(src.len(), 11);
    // Every fork as it was, except bytes 16-127 of a resource fork
    // (reserved for the system), where the Finder writes its own
    // record of the file's name, type, creator and flags as it copies.
    let reserved = |f: &[u8]| {
        let mut f = f.to_vec();
        f.iter_mut().take(128).skip(16).for_each(|b| *b = 0);
        f
    };
    for (a, b) in src.iter().zip(&dst) {
        assert_eq!(a.0, b.0);
        assert!(a.1 == b.1, "{}: the data fork differs", a.0);
        assert!(
            reserved(&a.2) == reserved(&b.2),
            "{}: the resource fork differs",
            a.0
        );
    }
    // 3. About This Macintosh (straight down from the Apple: across
    // the bar the File menu would take over). Its window is checked by
    // eye in `matrix-m03-about.png`: "Total Memory: 4,096K".
    point(m, 22, 9);
    m.mouse_button(true);
    run(m, 30);
    point(m, 22, 28);
    run(m, 10);
    m.mouse_button(false);
    run(m, 300);
    shot(m, "m03-about");
    // 2, 4. Special > Restart, to the Finder again; the copy is there.
    let restarts = m.restarts;
    point(m, 230, 9);
    m.mouse_button(true);
    run(m, 30);
    point(m, 250, 123);
    run(m, 10);
    shot(m, "m03-restart-menu");
    m.mouse_button(false);
    let mut f = 0;
    while m.restarts == restarts {
        m.step_frame();
        f += 1;
        assert!(f < 3000, "no restart");
    }
    let again = finder(m, 20_000);
    run(m, 900);
    shot(m, "m03-restarted");
    assert_eq!(
        m.mounted_volumes(),
        [
            ("Syatem 7.0.1".to_string(), -1),
            ("20MB_Data".to_string(), -2)
        ]
    );
    assert!(system_folder(m, 1) == dst, "the copy after the restart");
    // 4. Special > Shut Down: the Classic has no soft power off.
    point(m, 230, 9);
    m.mouse_button(true);
    run(m, 30);
    point(m, 250, 139);
    run(m, 10);
    m.mouse_button(false);
    run(m, 900);
    shot(m, "m03-shut-down");
    assert!(black(m, 0, 200, 512, 340) > 0.95, "the black screen");
    assert!(black(m, 80, 80, 440, 120) < 0.2, "its message box");
    // The app writes the disks back (as on quit): the copy is in the file.
    a.flush_media();
    let file = std::fs::read(tmp.join("20MB_Test.hda")).unwrap();
    let v = mac_core::hfs_read::Volume::open(&file).expect("the file's volume");
    let n = v
        .entries()
        .iter()
        .filter(|e| v.path(e).first().map(String::as_str) == Some("System Folder"))
        .count();
    assert_eq!(n, 11, "the System Folder in the 20 MB disk's file");
    eprintln!("M03: the Finder at frame {at}, again {again} frames after the restart");
    let _ = std::fs::remove_dir_all(&tmp);
}
