//! The Quadras: the 700 (M05) and the 950's and 900's default profiles.

use super::*;

fn quadra(a: &mut App) -> &mut mac_classic::quadra700::Quadra700 {
    match &mut a.mac {
        Mac::Quadra(m) => m,
        _ => panic!("not a Quadra"),
    }
}

fn gclick<M: mac_core::Machine + mac_classic::media68k::Guest68k>(m: &mut M, x: i32, y: i32) {
    gpoint(m, x, y);
    m.mouse_button(true);
    grun(m, 6);
    m.mouse_button(false);
    grun(m, 6);
}

fn gshot(m: &impl mac_core::Machine, name: &str) {
    let (px, w) = gpicture(m);
    png(name, w as u32, (px.len() / w) as u32, &px);
}

/// Run until the picture has not changed for `still` frames (a copy or
/// a redraw has finished), at most `max` frames.
fn gsettle(m: &mut impl mac_core::Machine, still: u32, max: u32) {
    let mut last = gpicture(m).0;
    let (mut quiet, mut f) = (0, 0);
    while quiet < still {
        grun(m, 30);
        f += 30;
        assert!(f < max, "the screen never settled");
        let now = gpicture(m).0;
        quiet = if now == last { quiet + 30 } else { 0 };
        last = now;
    }
}

/// Special > Restart (or Shut Down's neighbour) and back to the Finder:
/// the frames the restart took to leave and to come back.
fn grestart(m: &mut mac_classic::quadra700::Quadra700) -> (u32, u32) {
    gdrag(m, (230, 9), (250, 123));
    let mut gone = 0;
    while m.finder_running() {
        m.step_frame();
        gone += 1;
        assert!(gone < 3000, "no restart");
    }
    let mut back = 0;
    while !m.finder_running() {
        m.step_frame();
        back += 1;
        assert!(back < 20_000, "no Finder after the restart");
    }
    grun(m, 900);
    (gone, back)
}

/// Apple menu > Control Panels > the panel at `y` in the submenu.
fn control_panel(m: &mut mac_classic::quadra700::Quadra700, y: i32) {
    gpoint(m, 22, 9);
    m.mouse_button(true);
    grun(m, 30);
    gpoint(m, 100, 132);
    grun(m, 60);
    // Across to the submenu at the item's own height, then down.
    gpoint(m, 230, 132);
    grun(m, 60);
    gpoint(m, 240, y);
    grun(m, 20);
    m.mouse_button(false);
    grun(m, 600);
}

/// M05: the Quadra 700 under System 7.5.3 from
/// `matrix-05-quadra700-7.5.3`, on copies, with the 20 MB disk added at
/// ID 0 and the profile's start-up SCSI ID set to 1 (the 20 MB disk's
/// Disk Tools System would otherwise be chosen). The chime; the Finder
/// from ID 1 with both disks; the Memory control panel's 32-bit
/// addressing turned on; Disk Tools copied from ID 0 to ID 1 (fork by
/// fork); Restart: both disks, 32-bit addressing, About This Macintosh
/// with 68 MB; Monitors at 256 colours and millions (the DAFB has no
/// thousands); a window dragged; Restart again; Shut Down.
#[test]
fn m05_quadra_700_system_7_5_3_32_bit_monitors_scsi_restart_and_shut_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-05-quadra700-7.5.3.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let hd = config::resolve(p.scsi_hd2.as_deref().expect("ID 1"));
    let data = config::resolve("disks/20MB_Test.hda");
    for f in [&hd, &data] {
        if !mac_core::fixtures::exists(f) {
            return;
        }
    }
    if !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    // The Quadra's chime is played from this recording (not shipped;
    // builder.rs): without it the machine starts silently.
    if !mac_core::fixtures::exists(config::repo_root().join("sounds/quadra_chime.wav")) {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m05");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let system = tmp.join("Quadra_2047MB_ID1.hda");
    mac_core::fixtures::copy(&hd, &system).unwrap();
    let second = tmp.join("20MB_Test.hda");
    mac_core::fixtures::copy(&data, &second).unwrap();
    p.scsi_hd = Some(second.to_string_lossy().into_owned());
    p.scsi_hd2 = Some(system.to_string_lossy().into_owned());
    p.startup_scsi_id = Some(1);
    p.localtalk = false;
    p.name = format!("test-matrix-m05-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    let m = quadra(&mut a);
    // 1. The chime (the EASC), then the Finder from ID 1 with both disks.
    let mut pcm = Vec::new();
    for _ in 0..240 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(peak > 3000, "no start-up chime: peak {peak}");
    let mut at = 240;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 20_000, "no Finder");
    }
    grun(m, 900);
    gshot(m, "m05-finder");
    let both = [("Untitled".to_string(), -1), ("20MB_Data".to_string(), -2)];
    assert_eq!(m.mounted_volumes(), both, "started from ID 1");
    assert_eq!(&m.bus.rtc.pram[0x78..0x7C], &[0xFF, 0xFF, 0xFF, 0xDE]);
    assert!(!m.addressing_32bit());
    // 2. Memory: 32-bit addressing on ("will be on after restart").
    control_panel(m, 267);
    gshot(m, "m05-memory");
    gclick(m, 173, 238);
    grun(m, 120);
    gshot(m, "m05-memory-32");
    gclick(m, 114, 51);
    grun(m, 300);
    // The 20 MB disk's Disk Tools folder dragged onto the start-up disk's
    // icon: the Finder copies it from ID 0 to ID 1.
    gdrag(m, (30, 95), (600, 52));
    grun(m, 120);
    gsettle(m, 300, 30_000);
    gshot(m, "m05-copied");
    let from = files_under(&m.bus.scsi.disk_at(0).expect("ID 0"), &["Disk Tools"]);
    assert!(!from.is_empty());
    let copied = |m: &mac_classic::quadra700::Quadra700| {
        files_under(
            m.bus.scsi.sparse_at(1).expect("ID 1, sparse"),
            &["Disk Tools"],
        )
    };
    assert!(copied(m) == from, "the copy on ID 1");
    let (_, again) = grestart(m);
    gshot(m, "m05-restarted");
    assert_eq!(m.mounted_volumes(), both, "both disks after the restart");
    assert!(m.addressing_32bit(), "32-bit addressing after the restart");
    assert!(m.g32(0x10C) > 64 << 20, "BufPtr above 64 MB");
    assert!(copied(m) == from, "the copy after the restart");
    // About This Macintosh (straight down from the Apple: across the
    // bar the File menu would take over): "Total Memory: 69,632K",
    // checked by eye in `matrix-m05-about.png`. It names the machine
    // "Macintosh" though `BoxFlag` is the Quadra 700's (open).
    gdrag(m, (22, 9), (22, 27));
    grun(m, 300);
    gshot(m, "m05-about");
    assert_eq!(m.g8(0xCB3), 0x10, "BoxFlag: Quadra 700");
    gclick(m, 142, 215);
    grun(m, 120);
    // 3. Monitors (its window starts mostly off the screen, so it is
    // dragged in): 256 colours, then millions. The Quadra 700's DAFB
    // offers no thousands, as on the real machine.
    control_panel(m, 283);
    gdrag(m, (570, 110), (270, 110));
    grun(m, 120);
    gshot(m, "m05-monitors");
    gclick(m, 300, 178);
    grun(m, 300);
    assert_eq!(m.main_screen().3, 8, "256 colours");
    gclick(m, 310, 189);
    grun(m, 300);
    gshot(m, "m05-millions");
    assert_eq!(m.main_screen().3, 32, "millions");
    // 4. A window dragged by its title. The fast path is on, but it
    // draws only on the Anubus NuBus card, which this profile has not:
    // nothing on the DAFB is taken.
    assert!(m.accel, "the QuickDraw fast path is on");
    let picture = gpicture(m).0;
    gdrag(m, (330, 110), (330, 300));
    grun(m, 120);
    gshot(m, "m05-dragged");
    assert!(gpicture(m).0 != picture, "the window moved");
    assert_eq!(m.accel_stats.fills + m.accel_stats.copies, 0);
    // 5. Restart: the depth, the addressing and both disks kept; then
    // Shut Down.
    grestart(m);
    gshot(m, "m05-restarted-2");
    assert_eq!(m.mounted_volumes(), both, "after the second restart");
    assert!(m.addressing_32bit());
    assert_eq!(m.main_screen().3, 32, "millions kept");
    gdrag(m, (230, 9), (250, 139));
    grun(m, 900);
    gshot(m, "m05-shut-down");
    // No soft power: "It is now safe to switch off your Macintosh."
    let (px, w) = gpicture(m);
    let dark = |x0: usize, y0: usize, x1: usize, y1: usize| {
        let n = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| px[y * w + x] & 0xFF < 0x80)
            .count();
        n as f64 / ((x1 - x0) * (y1 - y0)) as f64
    };
    assert!(dark(0, 260, 640, 480) > 0.95, "the black screen");
    assert!(dark(110, 100, 460, 180) < 0.2, "its message box");
    // The sparse disk holds the copy in its file.
    a.flush_media();
    let image = mac_core::sparse::SparseImage::open(&system).expect("the sparse file");
    assert!(
        files_under(&image, &["Disk Tools"]) == from,
        "the copy in the file"
    );
    eprintln!(
        "M05: the Finder at frame {at}, again {again} frames after the restart; {} files copied",
        from.len()
    );
    drop(image);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The Quadra 950 from its default profile, through the app's builder,
/// on a copy of the System 7.0.1 disk: the window title, the 900's board
/// at 33 MHz with the 950's board ID, the Finder with Egret's clock and
/// the IOPs' ADB, and the box flag of the Quadra 950. With the 700/900
/// ROM instead, the builder refuses the profile.
#[test]
fn the_quadra_950_default_profile_boots_7_0_1_as_a_quadra_950() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "quadra950.toml")
        .expect("seeded")
        .1;
    assert!(p.fpu && p.is_quadra900() && p.is_quadra950());
    let hd = config::resolve("disks/System_7.0.1.hda");
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("q950-desktop");
    let system = tmp.join("System_7.0.1.hda");
    mac_core::fixtures::copy(&hd, &system).unwrap();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.localtalk = false;
    p.name = format!("test-quadra950-{}", std::process::id());
    let mut wrong = p.clone();
    wrong.rom = Some("roms/68040/Quadra700-900_420DBFF3.rom".into());
    if wrong.rom_path().is_file() {
        let err = build_machine(&wrong).err().expect("refused");
        assert!(err.contains("3DC27823"), "{err}");
    }
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(
        a.title().contains(" — Macintosh Quadra 950 — "),
        "{}",
        a.title()
    );
    let m = quadra(&mut a);
    assert!(m.is_quadra950());
    assert_eq!(m.hz(), 33_000_000);
    let mut at = 0;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 3000, "no Finder");
    }
    grun(m, 300);
    assert_eq!(m.g8(0xCB3), 20, "the Quadra 950's box flag");
    assert_eq!(m.bus.egret.one_second_mode, 3, "Egret sends the time");
    assert_ne!(
        m.bus.swim_fw.autopoll_map, 0,
        "ADB autopoll through the IOP"
    );
}

/// The Quadra 900 from its default profile (Quickstart's), through the
/// app's builder, on a copy of the System 7.5.3 disk: the window title,
/// the Finder over SCSI with Egret's clock and the IOPs' ADB, then
/// Special > Shut Down: Egret switches the machine off and the app stops
/// with its disks saved.
#[test]
fn the_quadra_900_default_profile_boots_7_5_3_and_shuts_down_through_egret() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "quadra900.toml")
        .expect("seeded")
        .1;
    let hd = config::resolve("disks/Quadra_2047MB_ID1.hda");
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("q900-desktop");
    let system = tmp.join("Quadra_2047MB_ID1.hda");
    mac_core::fixtures::copy(&hd, &system).unwrap();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.ram_kb = 32768;
    p.localtalk = false;
    p.name = format!("test-quadra900-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(
        a.title().contains(" — Macintosh Quadra 900 — "),
        "{}",
        a.title()
    );
    let m = quadra(&mut a);
    assert!(m.is_quadra900());
    let mut at = 0;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 3000, "no Finder");
    }
    grun(m, 300);
    assert_eq!(m.bus.egret.one_second_mode, 3, "Egret sends the time");
    assert_ne!(
        m.bus.swim_fw.autopoll_map, 0,
        "ADB autopoll through the IOP"
    );
    // Special (the fifth menu) > Shut Down (its last item).
    gdrag(m, (230, 9), (240, 141));
    let mut frames = 0;
    while a.stopped.is_none() && frames < 1800 {
        a.run_frames(1);
        frames += 1;
    }
    assert!(a.mac.powered_off(), "Egret's power-down");
    assert!(
        a.stopped
            .as_deref()
            .is_some_and(|s| s.contains("shut down")),
        "{:?}",
        a.stopped
    );
    assert!(a.title().contains("[shut down: safe to quit]"));
    // The app says so once, in a message box (recorded here).
    let notices = a.notices.borrow();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].starts_with("The Mac has shut down"),
        "{notices:?}"
    );
    drop(notices);
    eprintln!("Quadra 900: the Finder at frame {at}, off {frames} frames after Shut Down");
}
