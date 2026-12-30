use crate::viewport::DESKTOP_SETTLE;
use crate::*;

#[test]
fn a_window_is_not_scaled_past_the_monitor() {
    let ultrawide = Some((5120, 1440));
    // 640x480 doubles; a guest screen of the monitor's own size does not.
    assert_eq!(window_factor(2, (640, 480), ultrawide), 2);
    assert_eq!(window_factor(2, (5120, 1440), ultrawide), 1);
    assert_eq!(window_factor(2, (3440, 1440), ultrawide), 1);
    assert_eq!(window_factor(2, (2560, 720), ultrawide), 2);
    assert_eq!(window_factor(1, (640, 480), ultrawide), 1);
    assert_eq!(window_factor(2, (5120, 1440), None), 2, "no monitor known");
    assert_eq!(window_factor(0, (640, 480), ultrawide), 1);
    // The menu bar and status strip may still push it over: clamp.
    assert_eq!(clamp_to_monitor((5120, 1500), ultrawide), (5120, 1440));
    assert_eq!(clamp_to_monitor((1280, 990), ultrawide), (1280, 990));
    assert_eq!(clamp_to_monitor((9000, 9000), None), (9000, 9000));
}

/// A guest's change of screen mode lays the window out again at 1x and
/// 2x; with Fit the window keeps its size (the picture is scaled).
#[test]
fn fit_keeps_the_window_when_the_guest_changes_mode() {
    assert!(Scale::X1.resizes_window());
    assert!(Scale::X2.resizes_window());
    assert!(!Scale::Fit.resizes_window());
    assert!(!Scale::Integer.resizes_window());
    assert!(!Scale::Stretch.resizes_window());
    assert!(!Scale::Desktop.resizes_window(), "only the desktop's");
    // A menu bar seen for a moment (a game switching modes) is not the
    // desktop; three seconds of it is.
    assert!(!desktop_settled(1000, 1030));
    assert!(desktop_settled(1000, 1000 + DESKTOP_SETTLE));
    use viewport::Placement;
    assert_eq!(
        Scale::Desktop.placement(1920, 1080, 640, 480),
        Placement::Stretch,
        "a CRT fills its screen with every mode"
    );
    assert_eq!(Scale::Fit.placement(1920, 1080, 640, 480), Placement::Fit);
    assert_eq!(Scale::X2.placement(1920, 1080, 640, 480), Placement::Whole);
    assert_eq!(
        Scale::Integer.placement(1920, 1080, 640, 480),
        Placement::Whole
    );
    assert_eq!(
        Scale::Stretch.placement(1920, 1080, 640, 480),
        Placement::Stretch
    );
    // Too big for the window: shrunk to fit, never cropped.
    assert_eq!(
        Scale::Integer.placement(800, 600, 1024, 768),
        Placement::Fit
    );
}

#[test]
fn exclusive_fullscreen_takes_the_native_mode_at_the_best_refresh() {
    let modes = [
        (1920, 1080, 60_000, 32),
        (5120, 1440, 60_000, 32),
        (5120, 1440, 240_000, 32),
        (5120, 1440, 240_000, 16),
        (3840, 1080, 240_000, 32),
    ];
    assert_eq!(best_video_mode(&modes, (5120, 1440)), Some(2));
    // The native size is not offered: the largest mode.
    assert_eq!(best_video_mode(&modes[..1], (5120, 1440)), Some(0));
    assert_eq!(best_video_mode(&modes, (800, 600)), Some(2));
    assert_eq!(best_video_mode(&[], (5120, 1440)), None);
}

/// A profile with a colour card and a 5120x1440 `[video]` size builds a
/// Quadra whose screen is that size, with video RAM for thousands of
/// colours; the window mode is kept in the profile.
#[test]
fn a_profile_gives_the_video_card_a_5120x1440_screen() {
    let Some((_, mut p)) = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "quadra700.toml")
    else {
        panic!("no Quadra 700 preset");
    };
    p.slots.nubus.insert("D".into(), "color-video".into());
    p.video.width = 5120;
    p.video.height = 1440;
    p.video.vram_kb = 0;
    p.window_mode = "borderless".into();
    assert_eq!(config::card_size(&p.video), Some((5120, 1440)));
    assert_eq!(config::card_vram_kb(&p.video), 32 * 1024);
    let text = toml::to_string(&p).expect("serializes");
    let back: Profile = toml::from_str(&text).expect("parses");
    assert_eq!(back.window_mode, "borderless");
    assert_eq!((back.video.width, back.video.height), (5120, 1440));
    // An older profile has no window mode: windowed.
    let old: Profile = toml::from_str("model = \"se\"").expect("parses");
    assert_eq!(
        WindowMode::from_name(&old.window_mode),
        WindowMode::Windowed
    );
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing Quadra 700 ROM (the machine part)");
        return;
    }
    p.scsi_hd = None;
    p.floppy1 = None;
    let (mac, _media, warn) = build_machine(&p).expect("builds");
    assert_eq!(mac.screen_size(), (5120, 1440), "{warn:?}");
    let f = mac.color_frame().expect("a picture");
    assert_eq!((f.width, f.height), (5120, 1440));
    // The size the card starts with next time: what the profile says,
    // until the guest picks another monitor setting.
    assert_eq!(mac.card_selected_size(), Some((5120, 1440)));
    // 2D acceleration is on unless the profile asks for the strict mode,
    // and the default profile does not mention it at all.
    assert!(matches!(&mac, Mac::Quadra(m) if m.accel && m.cpu_boost == 1));
    assert!(!text.contains("no_accel") && !text.contains("cpu_boost"));
    p.cpu_boost = 2;
    let fast: Profile = toml::from_str(&toml::to_string(&p).expect("serializes")).expect("parses");
    assert_eq!(fast.cpu_boost, 2);
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    assert!(matches!(&mac, Mac::Quadra(m) if m.cpu_boost == 2));
    p.video.no_accel = true;
    let strict: Profile =
        toml::from_str(&toml::to_string(&p).expect("serializes")).expect("parses");
    assert!(strict.video.no_accel);
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    assert!(matches!(&mac, Mac::Quadra(m) if !m.accel));
}

/// The Anubus display in a NuBus slot of the Quadra 700 and the IIci:
/// the card is the machine's picture and there is no second window;
/// with `[slots] onboard_video = true` the on-board video keeps the main
/// window and the card's picture is the second window's.
#[test]
fn the_nubus_anubus_display_is_the_main_window_unless_the_onboard_video_is_kept() {
    for (file, slot) in [("quadra700.toml", "D"), ("iici.toml", "D")] {
        let Some((_, mut p)) = config::default_profiles()
            .into_iter()
            .find(|(f, _)| *f == file)
        else {
            panic!("no {file} preset");
        };
        p.slots.nubus.insert(slot.into(), "anubus-gfx".into());
        p.video.width = 1024;
        p.video.height = 768;
        p.video.vram_kb = 0;
        p.scsi_hd = None;
        p.floppy1 = None;
        let text = toml::to_string(&p).expect("serializes");
        assert!(text.contains("anubus-gfx") && !text.contains("onboard_video"));
        if !p.rom_path().is_file() {
            mac_core::fixtures::skip(&format!("missing the ROM of {file}"));
            continue;
        }
        let (mut mac, _media, warn) = build_machine(&p).expect("builds");
        assert_eq!(mac.screen_size(), (1024, 768), "{file}: {warn:?}");
        assert!(!mac.has_second_screen(), "{file}: one window");
        let (mut out, mut seen) = (Vec::new(), u64::MAX);
        assert!(mac.second_screen_update(&mut out, &mut seen).is_none());
        // Kept: two screens.
        p.slots.onboard_video = Some(true);
        let back: Profile =
            toml::from_str(&toml::to_string(&p).expect("serializes")).expect("parses");
        assert_eq!(back.slots.onboard_video, Some(true));
        let (mut mac, _media, warn) = build_machine(&p).expect("builds");
        assert_ne!(mac.screen_size(), (1024, 768), "{file}: {warn:?}");
        assert!(mac.has_second_screen(), "{file}: the card has a window");
        let got = mac
            .second_screen_update(&mut out, &mut seen)
            .expect("a second screen")
            .expect("a picture");
        assert_eq!(got.0, (1024, 768));
        assert_eq!(out.len(), 1024 * 768);
    }
}

/// The seeded Quadra 700 profile builds a live machine in the window's
/// terms (the ROM and the System disk are needed; skipped without them),
/// runs it and survives a quick save and load.
#[test]
fn the_quadra_700_profile_builds_runs_and_saves_state() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some((_, mut p)) = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "quadra700.toml")
    else {
        panic!("no Quadra 700 preset");
    };
    if !p.rom_path().is_file() || !config::resolve("disks/System_7.0.1.hda").is_file() {
        mac_core::fixtures::skip("missing Quadra 700 ROM or System_7.0.1.hda");
        return;
    }
    // (The presets name no disk.)
    p.scsi_hd = Some("disks/System_7.0.1.hda".into());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(matches!(mac, Mac::Quadra(_)), "{warn:?}");
    assert_eq!(mac.screen_size(), (640, 480));
    for _ in 0..1700 {
        mac.step_frame();
    }
    assert!(mac.finder_running(), "the Finder runs");
    let frame = |m: &Mac| {
        let f = m.color_frame().expect("a picture");
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        px
    };
    let before = frame(&mac);
    let state = mac.save_state();
    for _ in 0..120 {
        mac.step_frame();
    }
    mac.load_state(&state).expect("loads");
    assert_eq!(frame(&mac), before, "the saved picture is back");
    assert!(mac.fault().is_none());
}

/// The Wombat board's presets (the Quadra 650 and 800, the Centris 650
/// and 610, the Quadra 610) build it through the app's builder (a
/// stand-in ROM is enough to build): the model, its clock and FPU, the
/// Ethernet's NAT, the SIMM rule for memory, and a state that loads back.
#[test]
fn the_wombat_presets_build_the_wombat_board() {
    use mac_classic::quadra700::Wombat;
    let dir = mac_core::fixtures::ScratchDir::new("wombat-build");
    let rom = dir.join("wombat.rom");
    let mut image = vec![0u8; 0x10_0000];
    image[..4].copy_from_slice(&0xF1AC_AD13u32.to_be_bytes());
    std::fs::write(&rom, &image).unwrap();
    // (preset, model, a size one SIMM too many would make, another size
    // and its banks)
    type Row = (&'static str, Wombat, usize, usize, [u32; 2]);
    let rows: [Row; 5] = [
        (
            "quadra-650-33",
            Wombat::Quadra650,
            100,
            40,
            [8 << 20, 32 << 20],
        ),
        (
            "quadra-800-33",
            Wombat::Quadra800,
            100,
            40,
            [8 << 20, 32 << 20],
        ),
        (
            "centris-650-25",
            Wombat::Centris650,
            100,
            40,
            [8 << 20, 32 << 20],
        ),
        (
            "centris-610-20",
            Wombat::Centris610,
            72,
            36,
            [4 << 20, 32 << 20],
        ),
        (
            "quadra-610-25",
            Wombat::Quadra610,
            72,
            36,
            [4 << 20, 32 << 20],
        ),
    ];
    for (id, model, too_much, mb, banks) in rows {
        let mut p = crate::presets::preset(id).unwrap().profile();
        p.rom = Some(config::store_path(&rom));
        p.scsi_hd = None;
        p.localtalk = false;
        let (mut mac, _media, _warn) = build_machine(&p).expect("builds");
        let Mac::Quadra(m) = &mut mac else {
            panic!("{id}: not a Quadra");
        };
        assert_eq!(m.wombat(), Some(model), "{id}");
        assert_eq!(m.hz(), model.hz(), "{id}");
        assert_eq!(m.cpu.fpu.present, model.has_fpu(), "{id}");
        assert!(m.nat.is_some(), "{id}: Ethernet joined to the NAT");
        assert_eq!(m.bus.ram.len(), 8 << 20);
        let state = mac.save_state();
        mac.step_frame();
        mac.load_state(&state).expect("its own state loads");
        assert_eq!(mac.save_state(), state);
        // One SIMM more than the slots hold.
        p.ram_kb = too_much * 1024;
        let err = build_machine(&p).err().expect("refused");
        let slots = format!("up to {} SIMMs", model.simm_slots());
        assert!(err.contains(&slots), "{id}: {err}");
        p.ram_kb = mb * 1024;
        p.network.ethernet = false;
        let (mac, _, _) = build_machine(&p).expect("builds with SIMMs");
        let Mac::Quadra(m) = &mac else { panic!() };
        assert_eq!(m.bus.wombat.banks, banks, "{id}");
        assert!(m.nat.is_none());
    }
}

/// The Quadra 800 preset on a copy of the System 7.5.3 disk, through the
/// app: the window title, the Finder, and a quick save and load at the
/// desktop.
#[test]
fn the_quadra_800_preset_boots_7_5_3_and_saves_state() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = crate::presets::preset("quadra-800-33").unwrap().profile();
    let disk = config::resolve(
            "disks/Macintosh/System Software (extracted)/Installed Base Images/System 7.5.3 - IIci 80MB.hda",
        );
    if !mac_core::fixtures::exists(&disk) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("q800-desktop");
    let system = tmp.join("System753.hda");
    mac_core::fixtures::copy(&disk, &system).unwrap();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.ram_kb = 16384;
    p.localtalk = false;
    p.name = format!("test-quadra800-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(
        a.title().contains(" — Macintosh Quadra 800 — "),
        "{}",
        a.title()
    );
    let mut at = 0;
    while !a.mac.finder_running() {
        a.mac.step_frame();
        at += 1;
        assert!(at < 4000, "no Finder");
    }
    for _ in 0..200 {
        a.mac.step_frame();
    }
    let frame = |m: &Mac| {
        let f = m.color_frame().expect("a picture");
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        px
    };
    let before = frame(&a.mac);
    let state = a.mac.save_state();
    for _ in 0..120 {
        a.mac.step_frame();
    }
    a.mac.load_state(&state).expect("loads");
    assert_eq!(frame(&a.mac), before, "the saved picture is back");
    assert!(a.mac.fault().is_none());
}
