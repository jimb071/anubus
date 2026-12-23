//! The default profiles of the IIsi, Classic II, LC II, LC III and LC 580.

use super::*;

/// The IIsi from its default profile, through the app's builder, on a
/// copy of the System 7.0.1 disk: the window title, the Finder over
/// SCSI with Egret polling the keyboard and the mouse, then Special >
/// Shut Down: Egret switches the machine off and the app stops with its
/// disks saved, no dialog in the way.
#[test]
fn the_iisi_default_profile_boots_7_0_1_and_shuts_down_through_egret() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "iisi.toml")
        .expect("seeded")
        .1;
    assert!(!p.fpu, "no FPU on the IIsi's board");
    let hd = config::resolve("disks/System_7.0.1.hda");
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("iisi-desktop");
    let system = tmp.join("System_7.0.1.hda");
    mac_core::fixtures::copy(&hd, &system).unwrap();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.localtalk = false;
    p.name = format!("test-iisi-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(a.title().contains(" — Macintosh IIsi — "), "{}", a.title());
    let m = iici(&mut a);
    assert_eq!(m.board(), mac_classic::mac2::Board::Iisi);
    let mut at = 0;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 3000, "no Finder");
    }
    grun(m, 300);
    assert!(m.bus.egret.autopoll, "Egret polls the Apple Desktop Bus");
    assert_eq!(m.bus.egret.one_second_mode, 3, "and sends the time");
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
    let notices = a.notices.borrow();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].starts_with("The Mac has shut down"),
        "{notices:?}"
    );
    drop(notices);
    eprintln!("IIsi: the Finder at frame {at}, off {frames} frames after Shut Down");
}

/// The Classic II from its default profile, through the app's builder,
/// on a copy of the System 7.0.1 disk: the window title, the Finder
/// over SCSI on the built-in 512x342 1-bit screen with Egret polling
/// the keyboard and the mouse, then Special > Shut Down: Egret switches
/// the machine off and the app stops, no dialog in the way.
#[test]
fn the_classicii_default_profile_boots_7_0_1_and_shuts_down_through_egret() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "classicii.toml")
        .expect("seeded")
        .1;
    assert!(!p.fpu, "an empty FPU socket on the Classic II");
    assert_eq!(p.ram_kb, 4096);
    assert_eq!(p.video, config::VideoCfg::default(), "its built-in screen");
    let hd = config::resolve("disks/System_7.0.1.hda");
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("classicii-desktop");
    let system = tmp.join("System_7.0.1.hda");
    mac_core::fixtures::copy(&hd, &system).unwrap();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.localtalk = false;
    p.name = format!("test-classicii-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(
        a.title().contains(" — Macintosh Classic II — "),
        "{}",
        a.title()
    );
    assert_eq!(a.mac.screen_size(), (512, 342));
    let m = iici(&mut a);
    assert_eq!(m.board(), mac_classic::mac2::Board::ClassicII);
    let mut at = 0;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 3000, "no Finder");
    }
    grun(m, 300);
    assert!(m.bus.egret.autopoll, "Egret polls the Apple Desktop Bus");
    let fb = m.framebuffer();
    assert_eq!(
        (fb.width, fb.height, fb.format),
        (512, 342, mac_core::PixelFormat::Mono1)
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
    let notices = a.notices.borrow();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].starts_with("The Mac has shut down"),
        "{notices:?}"
    );
    drop(notices);
    eprintln!("Classic II: the Finder at frame {at}, off {frames} frames after Shut Down");
}

/// The LC II from its default profile, through the app's builder, on a
/// copy of the System 7.0.1 disk: the window title, the Finder over SCSI
/// on the 13-inch monitor (640x480, the V8's own video RAM) with Egret
/// polling the keyboard and the mouse. The profile's 512x384 is the
/// 12-inch monitor, which the ROM finds by its sense lines.
#[test]
fn the_lcii_default_profile_boots_7_0_1_on_its_monitors() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let base = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "lcii.toml")
        .expect("seeded")
        .1;
    assert!(!base.fpu, "an empty FPU socket on the LC II");
    assert_eq!(base.ram_kb, 4096);
    assert_eq!((base.video.width, base.video.height), (640, 480));
    let hd = config::resolve("disks/System_7.0.1.hda");
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(base.rom_path()) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("lcii-desktop");
    let system = tmp.join("System_7.0.1.hda");
    for size in [(640, 480), (512, 384)] {
        mac_core::fixtures::copy(&hd, &system).unwrap();
        let mut p = base.clone();
        p.video.width = size.0;
        p.video.height = size.1;
        p.scsi_hd = Some(system.to_string_lossy().into_owned());
        p.localtalk = false;
        p.name = format!("test-lcii-{}", std::process::id());
        assert!(
            validate::check(&p)
                .iter()
                .all(|i| i.severity != validate::Severity::Block),
            "{:?}",
            validate::check(&p)
        );
        let (mac, media, warn) = build_machine(&p).expect("builds");
        assert!(warn.is_empty(), "{warn:?}");
        let mut a = App::new(mac, media, p, None, false, "software".into(), None);
        assert!(a.title().contains(" — Macintosh LC II — "), "{}", a.title());
        assert_eq!(a.mac.screen_size(), size);
        let m = iici(&mut a);
        assert_eq!(m.board(), mac_classic::mac2::Board::LcII);
        let mut at = 0;
        while !m.finder_running() {
            m.step_frame();
            at += 1;
            assert!(at < 3000, "no Finder at {size:?}");
        }
        grun(m, 300);
        assert!(m.bus.egret.autopoll, "Egret polls the Apple Desktop Bus");
        let f = m.color_frame().expect("the V8's picture");
        assert_eq!((f.width, f.height), size);
        eprintln!("LC II at {size:?}: the Finder at frame {at}");
    }
}

/// The LC III from its default profile, through the app's builder, on a
/// copy of the sparse System 7.5.3 disk: the window title, the Finder
/// over SCSI on the 13-inch monitor (640x480) with Egret polling the
/// keyboard and the mouse, then Special > Shut Down: no soft power, so
/// the Mac OS ends at "It is now safe to switch off your Macintosh." on
/// a black screen and the app keeps running; that message's Restart
/// button starts the machine again.
#[test]
fn the_lciii_default_profile_boots_7_5_3_and_shuts_down_to_the_switch_off_message() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "lciii.toml")
        .expect("seeded")
        .1;
    assert!(!p.fpu, "an empty FPU socket on the LC III");
    assert_eq!(p.ram_kb, 4096);
    assert_eq!((p.video.width, p.video.height), (640, 480));
    let hd = config::resolve("disks/Quadra_2047MB_ID1.hda");
    assert_eq!(p.scsi_hd.as_deref(), Some("disks/Quadra_2047MB_ID1.hda"));
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let rom = std::fs::read(mac_core::fixtures::locate(p.rom_path())).unwrap();
    if rom.get(..4) != Some(&[0xEC, 0xBB, 0xC4, 0x1C][..]) {
        mac_core::fixtures::skip("the LC III ROM file is not ECBBC41C");
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("lciii-desktop");
    let system = tmp.join("Quadra_2047MB_ID1.hda");
    mac_core::fixtures::copy(&hd, &system).unwrap();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.localtalk = false;
    p.name = format!("test-lciii-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(
        a.title().contains(" — Macintosh LC III — "),
        "{}",
        a.title()
    );
    let m = iici(&mut a);
    assert_eq!(m.board(), mac_classic::mac2::Board::LcIII);
    let mut at = 0;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 8000, "no Finder");
    }
    // The Finder opens its windows first: a click before is lost.
    grun(m, 600);
    assert!(m.bus.egret.autopoll, "Egret polls the Apple Desktop Bus");
    assert_eq!(m.screen_size(), (640, 480));
    // The share of dark pixels in a rectangle of the screen.
    let dark = |m: &mac_classic::mac2::MacIIci, x0: usize, y0: usize, x1: usize, y1: usize| {
        let (px, w) = gpicture(m);
        let n = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| px[y * w + x] & 0xFF < 0x80)
            .count();
        n as f64 / ((x1 - x0) * (y1 - y0)) as f64
    };
    // Special (the fifth menu) > Shut Down (its last item), again if
    // the Finder was still busy and the menu did not open.
    let mut frames = 0;
    for _ in 0..4 {
        gdrag(iici(&mut a), (230, 9), (240, 139));
        let mut waited = 0;
        while dark(iici(&mut a), 0, 260, 640, 480) < 0.95 && waited < 1200 {
            a.run_frames(30);
            waited += 30;
        }
        frames += waited;
        if dark(iici(&mut a), 0, 260, 640, 480) > 0.95 {
            break;
        }
    }
    assert!(
        dark(iici(&mut a), 0, 260, 640, 480) > 0.95,
        "the black screen after {frames} frames"
    );
    a.run_frames(60);
    assert!(
        dark(iici(&mut a), 110, 100, 460, 180) < 0.2,
        "the message box"
    );
    // No soft power: the machine stays on and the app keeps running.
    assert!(!a.mac.powered_off(), "no soft power on the LC III");
    assert!(a.stopped.is_none(), "{:?}", a.stopped);
    // The message's Restart button starts the machine again.
    let m = iici(&mut a);
    let resets = m.bus.resets;
    gpoint(m, 497, 188);
    m.mouse_button(true);
    grun(m, 5);
    m.mouse_button(false);
    grun(m, 120);
    assert!(m.bus.resets > resets, "restarted");
    assert!(!m.cpu.halted && m.fault().is_none());
    eprintln!(
        "LC III: the Finder at frame {at}, the switch-off message {frames} frames after Shut Down"
    );
}

fn lc580(a: &mut App) -> &mut mac_classic::q630::Quadra630 {
    match &mut a.mac {
        Mac::Lc580(m) => m,
        _ => panic!("not an LC 580"),
    }
}

/// The LC 580's default profile with its ROM (06684214) and a scratch
/// copy of the sparse System 7.5.3 disk: the window title, the Finder
/// over SCSI at 640x480 in colour with Cuda polling the keyboard and
/// the mouse, then Special > Shut Down: Cuda's soft power switches the
/// machine off.
#[test]
fn the_lc580_default_profile_boots_7_5_3_and_switches_itself_off() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "lc580.toml")
        .expect("seeded")
        .1;
    assert!(!p.fpu, "a 68LC040");
    assert_eq!(p.ram_kb, 8192);
    assert_eq!((p.video.width, p.video.height), (640, 480));
    let hd = config::resolve("disks/Quadra_2047MB_ID1.hda");
    assert_eq!(p.scsi_hd.as_deref(), Some("disks/Quadra_2047MB_ID1.hda"));
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("lc580-desktop");
    let system = tmp.join("Quadra_2047MB_ID1.hda");
    mac_core::fixtures::copy(&hd, &system).unwrap();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.localtalk = false;
    p.name = format!("test-lc580-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(
        a.title()
            .contains(" — Macintosh LC 580 / Performa 580CD — "),
        "{}",
        a.title()
    );
    let m = lc580(&mut a);
    let mut at = 0;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 8000, "no Finder");
    }
    // The Finder opens its windows first: a click before is lost.
    grun(m, 600);
    assert!(m.bus.cuda.autopoll, "Cuda polls the Apple Desktop Bus");
    assert_eq!(m.screen_size(), (640, 480));
    // Special (the fifth menu) > Shut Down (its last item), again if
    // the Finder was still busy and the menu did not open.
    let mut frames = 0;
    for _ in 0..4 {
        gdrag(lc580(&mut a), (230, 9), (240, 139));
        let mut waited = 0;
        while !a.mac.powered_off() && waited < 1200 {
            a.run_frames(30);
            waited += 30;
        }
        frames += waited;
        if a.mac.powered_off() {
            break;
        }
    }
    assert!(a.mac.powered_off(), "switched off after {frames} frames");
    let m = lc580(&mut a);
    assert!(!m.cpu.halted && m.fault().is_none());
    eprintln!("LC 580: the Finder at frame {at}, off {frames} frames after Shut Down");
}

/// The LC 580's internal ATA disk from the profile (`ata_hd`): a raw
/// image goes on the ATA channel and what the Mac writes goes back to
/// the file; a sparse one is used in place; the setting survives the
/// profile's TOML; another model is told it has no ATA bus.
#[test]
fn the_lc580_takes_its_internal_ata_disk_from_the_profile() {
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "lc580.toml")
        .expect("seeded")
        .1;
    if !mac_core::fixtures::exists(p.rom_path()) {
        mac_core::fixtures::skip("missing LC 580 ROM");
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("lc580-ata");
    let raw = tmp.join("ata.img");
    std::fs::write(&raw, vec![0u8; 4 << 20]).unwrap();
    p.scsi_hd = None;
    p.localtalk = false;
    p.ata_hd = Some(raw.to_string_lossy().into_owned());
    let text = toml::to_string(&p).unwrap();
    assert!(text.contains("ata_hd"), "{text}");
    let back: Profile = toml::from_str(&text).unwrap();
    assert_eq!(back.ata_hd, p.ata_hd);
    assert!(crate::validate::check(&p)
        .iter()
        .all(|i| !i.text.contains("ATA bus")));

    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert!(media.hd.iter().any(|(id, _)| *id == builder::ATA_HD_ID));
    assert_eq!(
        mac.hd_data(builder::ATA_HD_ID).map(<[u8]>::len),
        Some(4 << 20)
    );
    let mut a = App::new(mac, media, p.clone(), None, false, "software".into(), None);
    let m = lc580(&mut a);
    m.bus.ata.drives[0]
        .as_mut()
        .unwrap()
        .image
        .as_mut()
        .unwrap()[1024] = 0x5A;
    a.flush_media();
    assert_eq!(std::fs::read(&raw).unwrap()[1024], 0x5A, "written back");

    // A sparse image: attached in place, nothing to write back.
    let sparse = tmp.join("ata.hda");
    drop(mac_core::sparse::SparseImage::create(&sparse, 8 << 20).unwrap());
    p.ata_hd = Some(sparse.to_string_lossy().into_owned());
    let (mut mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert!(media.hd.iter().all(|(id, _)| *id != builder::ATA_HD_ID));
    let Mac::Lc580(m) = &mut mac else {
        unreachable!()
    };
    assert!(m.bus.ata.drives[0]
        .as_ref()
        .is_some_and(|d| d.kind == mac_devices::ata::Kind::Disk && d.blocks() == 16384));

    // Another model: no ATA bus.
    let mut q = config::model_profile(config::model_info("quadra700").unwrap());
    q.ata_hd = p.ata_hd.clone();
    assert!(crate::validate::check(&q)
        .iter()
        .any(|i| i.text.contains("no internal ATA bus")));
}

/// The LC 580 with no start-up disk shows the flashing question mark;
/// the Performa CD mounted then (the app's Mount CD-ROM Image) goes into
/// the empty drive at once, though no CD-ROM driver runs yet, and the
/// ROM starts the Mac from it.
#[test]
fn a_disc_put_in_at_the_lc580s_question_mark_starts_it() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "lc580.toml")
        .expect("seeded")
        .1;
    let cd = config::resolve(
        "disks/Macintosh/System Software (extracted)/Performa 580CD/Performa CD.toast",
    );
    if !mac_core::fixtures::exists(&cd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let cd = mac_core::fixtures::locate(&cd);
    p.scsi_hd = None;
    p.localtalk = false;
    p.name = format!("test-lc580-cd-{}", std::process::id());
    let (mac, media, _) = build_machine(&p).expect("builds");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    a.run_frames(900);
    assert!(!lc580(&mut a).finder_running());
    assert!(!a.mac.cd_present(3), "the drive is empty");
    assert!(a.mac.cd_hot(3), "an empty drive takes a disc");
    assert!(a.m68k_change_cd(3, Some(cd.to_string_lossy().into_owned())));
    assert!(a.mac.cd_present(3), "the disc went in");
    assert!(a.profile.scsi_cd.contains_key("3"));
    let m = lc580(&mut a);
    let mut at = 0;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 6000, "no Finder");
    }
    grun(m, 300);
    let volumes = m.mounted_volumes();
    assert!(
        volumes.iter().any(|(n, _)| n == "Performa CD"),
        "{volumes:?}"
    );
}
