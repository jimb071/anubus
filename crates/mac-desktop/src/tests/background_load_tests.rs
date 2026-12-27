use crate::*;
use std::time::{Duration, Instant};

/// A chooser with a Mac waiting (a IIci with a blank ROM), and a G4
/// profile file with an 8 GB hard disk and a large CD image.
struct Rig {
    app: App,
    dir: mac_core::fixtures::ScratchDir,
    g4: PathBuf,
}

const CD: usize = 96 << 20;

fn rig(name: &str) -> Rig {
    let dir = mac_core::fixtures::ScratchDir::new(name);
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let blank = |file: &str, len: usize| {
        let path = dir.join(file);
        std::fs::write(&path, vec![0u8; len]).unwrap();
        path.to_string_lossy().into_owned()
    };
    let mut first = config::model_profile(config::model_info("iici").unwrap());
    first.name = "The first".into();
    first.rom = Some(blank("iici.rom", 0x8_0000));
    first.scsi_hd = None;
    first.scsi_hd2 = None;
    let (mac, media, _) = build_machine(&first).expect("builds");
    let app = App::new(mac, media, first, None, true, "software".into(), None);

    let mut g4 = config::model_profile(config::model_info("g4sawtooth").unwrap());
    g4.name = "G4 with an 8 GB disk".into();
    g4.rom = Some(blank("g4.rom", ppc_g4::ROM_SIZE));
    let disk = dir.join("8GB.hda");
    mac_core::sparse::SparseImage::create(&disk, 8 << 30).unwrap();
    g4.scsi_hd = Some(text(&disk));
    g4.scsi_hd2 = None;
    g4.scsi_cd = [("3".to_string(), blank("game.toast", CD))].into();
    let file = dir.join("g4.toml");
    config::save(&file, &g4).unwrap();
    Rig { app, dir, g4: file }
}

/// The event loop's part until the machine is there.
fn wait(app: &mut App) {
    let t = Instant::now();
    while app.loading.is_some() {
        app.poll_load();
        assert!(t.elapsed() < Duration::from_secs(120), "never built");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Choosing the Power Mac G4 with an 8 GB disk and a large CD on the
/// chooser returns while its files cannot be read (held back here, as by a
/// hard disk that is asleep): the window goes on, another configuration
/// can be chosen, and Start waits for the machine.
#[test]
fn choosing_a_g4_with_large_disks_never_waits_for_them() {
    let mut r = rig("load-g4");
    let (open, gate) = std::sync::mpsc::channel();
    r.app.load_gate = Some(gate);
    // Were it built here, this would never return.
    r.app.show_profile_file(&r.g4);
    assert!(r.app.loading.is_some());
    assert_eq!(r.app.shown_path.as_ref(), Some(&r.g4));
    for _ in 0..50 {
        r.app.poll_load();
        r.app.poll_pack();
    }
    assert!(
        !matches!(r.app.mac, Mac::G4(_)),
        "the first machine is still there"
    );
    assert_eq!(r.app.profile.name, "The first");
    assert!(r.app.title().contains("Reading the disks of G4 with"));
    // The same one chosen again, then Start, still without its files.
    r.app.show_profile_file(&r.g4);
    let g4 = config::load(&r.g4).unwrap();
    assert!(r.app.take_on_chooser(g4.clone(), true));
    assert!(r.app.loading_text().unwrap().contains("The Mac starts"));
    assert!(r.app.choosing && r.app.stopped.is_some());

    open.send(()).unwrap();
    wait(&mut r.app);
    assert!(matches!(r.app.mac, Mac::G4(_)));
    assert_eq!(r.app.profile, g4);
    assert_eq!(r.app.profile_path.as_ref(), Some(&r.g4));
    assert!(!r.app.choosing && r.app.stopped.is_none(), "started");
    assert!(!r.app.dirty && r.app.shown_path.is_none());
    assert!(r.app.notices.borrow().is_empty());
}

/// Without Start the machine built waits; the last of several choices is
/// the one that counts, whatever order they would finish in.
#[test]
fn the_last_configuration_chosen_is_the_one_that_waits() {
    let mut r = rig("load-last");
    let mut other = r.app.profile.clone();
    other.name = "The last".into();
    let file = r.dir.join("last.toml");
    config::save(&file, &other).unwrap();
    let (open, gate) = std::sync::mpsc::channel();
    r.app.load_gate = Some(gate);
    r.app.show_profile_file(&r.g4);
    r.app.show_profile_file(&file);
    open.send(()).unwrap();
    wait(&mut r.app);
    assert!(!matches!(r.app.mac, Mac::G4(_)));
    assert_eq!(r.app.profile.name, "The last");
    assert_eq!(r.app.profile_path.as_ref(), Some(&file));
    assert!(r.app.choosing && r.app.stopped.is_some(), "waits for Start");
    // Changed on the chooser (a drive's Mount or Eject): built again, with
    // the change on top of what is shown.
    r.app.change(|p| p.ram_kb = 16384);
    r.app.change(|p| p.name = "Edited".into());
    wait(&mut r.app);
    assert_eq!(
        (r.app.profile.ram_kb, r.app.profile.name.as_str()),
        (16384, "Edited")
    );
    assert!(r.app.dirty);
}

/// A configuration that cannot be built says so and leaves the one before
/// it, waiting as it was.
#[test]
fn a_configuration_that_cannot_be_built_leaves_the_one_before() {
    let mut r = rig("load-fails");
    let mut bad = config::load(&r.g4).unwrap();
    bad.rom = Some(r.dir.join("missing.rom").to_string_lossy().into_owned());
    std::fs::write(r.dir.join("missing.rom"), [0u8; 512]).unwrap();
    let file = r.dir.join("bad.toml");
    config::save(&file, &bad).unwrap();
    r.app.show_profile_file(&r.g4);
    r.app.show_profile_file(&file);
    wait(&mut r.app);
    assert!(!matches!(r.app.mac, Mac::G4(_)));
    assert_eq!(r.app.profile.name, "The first");
    assert!(r.app.shown_path.is_none() && r.app.profile_path.is_none());
    assert!(r.app.choosing && r.app.stopped.is_some());
    assert!(r.app.notices.borrow()[0].contains("1 MB boot ROM"));
}

/// One of the Quickstart's own: loaded with none of the user's drives, not
/// marked changed, and with no file in `configs/` for Save to overwrite.
#[test]
fn a_quickstart_configuration_belongs_to_no_file() {
    let mut r = rig("load-builtin");
    let path = config::builtin_path("quadra-700-25.toml");
    if !config::load(&path).unwrap().rom_path().is_file() {
        mac_core::fixtures::skip("missing the Quadra 700 ROM");
        return;
    }
    r.app.show_profile_file(&path);
    wait(&mut r.app);
    assert!(r.app.notices.borrow().is_empty());
    assert_eq!(r.app.profile.model, "quadra700");
    assert!(r.app.profile.scsi_disks().is_empty() && r.app.profile.floppy1.is_none());
    assert_eq!(r.app.profile_path.as_ref(), Some(&path));
    assert!(!r.app.dirty && !path.starts_with(config::configs_dir()));
    assert!(r.app.choosing && r.app.stopped.is_some());
}

/// A model whose ROM the user does not have, chosen in the Quickstart: it
/// is shown with nothing to read and no message box, Start says what is
/// missing, and it starts once the ROM is chosen.
#[test]
fn a_configuration_without_its_rom_stays_shown_until_one_is_chosen() {
    let mut r = rig("load-no-rom");
    let g4 = config::load(&r.g4).unwrap();
    let mut p = g4.clone();
    // (A model no ROM belongs to: one in `roms/` would be used instead.)
    p.model = "no such model".into();
    p.rom = Some(r.dir.join("absent.rom").to_string_lossy().into_owned());
    let file = r.dir.join("no-rom.toml");
    config::save(&file, &p).unwrap();
    r.app.show_profile_file(&file);
    r.app.poll_load();
    assert!(r.app.notices.borrow().is_empty());
    assert_eq!(r.app.loading_text(), None, "nothing is being read");
    assert_eq!(r.app.shown_path.as_ref(), Some(&file));
    assert!(!r.app.title().contains("Reading"));
    assert_eq!(r.app.profile.name, "The first");

    // Start: a message, and the configuration is still the one shown.
    assert!(r.app.take_on_chooser(p.clone(), true));
    r.app.poll_load();
    assert!(r.app.notices.borrow()[0].contains("absent.rom"));
    assert!(r.app.choosing && r.app.stopped.is_some());
    assert_eq!(r.app.loading.as_ref().unwrap().profile, p);
    r.app.notices.borrow_mut().clear();

    // A drive mounted meanwhile goes to it, not to the first machine.
    r.app.change(|p| p.scsi_hd = None);
    p.scsi_hd = None;
    assert_eq!(r.app.loading.as_ref().unwrap().profile, p);

    // The ROM chosen in the F12 window, then Start.
    p.model = g4.model.clone();
    p.rom = g4.rom.clone();
    assert!(r.app.take_on_chooser(p, true));
    wait(&mut r.app);
    assert!(matches!(r.app.mac, Mac::G4(_)));
    assert!(!r.app.choosing && r.app.stopped.is_none(), "started");
    assert!(r.app.notices.borrow().is_empty());
}

/// The same, but the ROM file is put where the configuration looks for it.
#[test]
fn start_looks_for_the_rom_again() {
    let mut r = rig("load-rom-later");
    let mut p = config::load(&r.g4).unwrap();
    let rom = r.dir.join("later.rom");
    p.model = "no such model".into();
    p.rom = Some(rom.to_string_lossy().into_owned());
    let file = r.dir.join("later.toml");
    config::save(&file, &p).unwrap();
    r.app.show_profile_file(&file);
    std::fs::write(&rom, vec![0u8; ppc_g4::ROM_SIZE]).unwrap();
    assert_eq!(r.app.loading_text(), None);
    // It is built now (and refused, for its model).
    assert!(r.app.take_on_chooser(p, true));
    assert!(r.app.loading_text().unwrap().contains("The Mac starts"));
    wait(&mut r.app);
    assert!(r.app.choosing);
}
