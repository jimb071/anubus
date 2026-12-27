//! F5 and F9 on every Power Mac the app offers, from its seeded profile
//! with a start-up disk and a disc: a state saved in the middle of the
//! start-up chime plays the rest of it in a new machine, and one saved in
//! the Finder brings back the picture, the disc and the disks, on which
//! the Mac then does the same work again. Idle, nearly all it runs must be
//! compiled code.

use crate::*;

const DISC: &str = "disks/System_6.0.8_Mac_OS.toast";
const SYSTEM_7: &str = "disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv";

/// The picture as `00RRGGBB` words.
fn picture(mac: &Mac) -> Vec<u32> {
    let f = mac.framebuffer();
    f.data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b) & 0xFF_FFFF)
        .collect()
}

/// The seeded profile of `model` on a scratch copy of `disk`, with a disc;
/// `None` (said so) without a file it needs.
fn profile(model: &str, disk: &str, dir: &mac_core::fixtures::ScratchDir) -> Option<Profile> {
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == format!("{model}.toml"))
        .expect("seeded")
        .1;
    let (disk, disc) = (config::resolve(disk), config::resolve(DISC));
    let driver = config::resolve("disks/apple_scsi_driver.bin");
    if ![&p.rom_path(), &disk, &disc, &driver]
        .iter()
        .all(mac_core::fixtures::exists)
    {
        return None;
    }
    let found = |f: &Path| {
        let f = mac_core::fixtures::locate(f);
        Some(f.to_string_lossy().into_owned())
    };
    let copy = dir.join("start-up.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk");
    p.rom = found(&p.rom_path());
    p.scsi_driver = found(&driver);
    p.scsi_hd = found(&copy);
    p.scsi_hd2 = None;
    // (The seeded profiles are the user's to change: only the board's own
    // parts and the display card count here.)
    p.slots.pci.retain(|_, card| card == "rage128-pci");
    p.slots.pci_scsi.clear();
    p.scsi_cd.clear();
    p.set_scsi_cd(3, found(&disc));
    if !(p.is_g3() || p.is_g4()) {
        p.startup_scsi_id = Some(0);
    }
    p.name = format!("test-sweep-{model}-{}", std::process::id());
    if let Err(e) = build_machine(&p) {
        mac_core::fixtures::skip(&format!("missing file for {model}: {e}"));
        return None;
    }
    Some(p)
}

fn app(p: &Profile) -> App {
    let (mac, media, warn) = build_machine(p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    App::new(mac, media, p.clone(), None, false, "software".into(), None)
}

/// A disc is in the CD-ROM drive.
fn has_disc(mac: &Mac) -> bool {
    match mac {
        Mac::G3(m) => m.has_disc(),
        Mac::G4(m) => m.has_disc(),
        m => m.cd_present(3),
    }
}

/// `frames` frames' sound.
fn sound(mac: &mut Mac, frames: u32) -> Vec<i16> {
    let mut pcm = Vec::new();
    for _ in 0..frames {
        mac.step_frame();
        mac.drain_audio(&mut pcm);
    }
    pcm
}

fn loud(pcm: &[i16]) -> usize {
    pcm.iter().filter(|s| s.unsigned_abs() > 1000).count()
}

/// Command-N in the Finder (a new folder) and what the Mac makes of it:
/// the picture, and the blocks it wrote meanwhile.
fn new_folder(a: &mut App) -> (Vec<u32>, u64) {
    let written = a.mac.disk_io().0 .1;
    for (code, down) in [(0x37, true), (0x2D, true), (0x2D, false), (0x37, false)] {
        a.mac.key_event(code, down);
        a.run_frames(6);
    }
    a.run_frames(420);
    (picture(&a.mac), a.mac.disk_io().0 .1 - written)
}

fn sweep(model: &str, disk: &str) {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new(&format!("sweep-{model}"));
    let Some(p) = profile(model, disk, &dir) else {
        return;
    };
    let mut a = app(&p);

    // In the middle of the chime (the 8500's peaks at 2,920).
    let mut at = 0;
    while loud(&sound(&mut a.mac, 1)) < 200 {
        at += 1;
        assert!(at < 2000, "{model}: no chime");
    }
    sound(&mut a.mac, 10);
    let state = dir.join("chime.state");
    a.write_state(&state);
    let rest = sound(&mut a.mac, 60);
    assert!(loud(&rest) > 10_000, "{model}: {} loud", loud(&rest));
    let mut b = app(&p);
    b.read_state(&state);
    assert!(sound(&mut b.mac, 60) == rest, "{model}: another chime");
    drop(b);

    // In the Finder.
    while !a.mac.finder_running() {
        a.mac.step_frame();
        at += 1;
        assert!(at < 20_000, "{model}: no Finder");
    }
    a.run_frames(1500);
    assert!(has_disc(&a.mac), "{model}: the disc");
    let before = picture(&a.mac);
    a.quick_save();
    let (first, wrote) = new_folder(&mut a);
    a.quick_load();
    let _ = std::fs::remove_file(a.quick_path());
    assert!(a.stopped.is_none(), "{model}: {:?}", a.stopped);
    a.mac.step_frame();
    assert!(picture(&a.mac) == before, "{model}: the picture after F9");
    assert!(has_disc(&a.mac), "{model}: the disc after F9");
    let (second, again) = new_folder(&mut a);
    assert!(first != before, "{model}: a new folder");
    assert!(first == second, "{model}: the new folder after F9");
    assert!(wrote > 0 && again > 0, "{model}: {wrote}, {again} blocks");
    let (jit0, t) = (a.mac.jit_stats(), Instant::now());
    a.run_frames(600);
    let fps = 600.0 / t.elapsed().as_secs_f64();
    assert!(a.mac.finder_running() && a.mac.fault().is_none());
    // The Mac OS runs from declared memory: a ROM or RAM window the
    // processor's code cache was not told of would be interpreted, and
    // cost the machine most of its speed (docs/power-mac-pdm.md).
    let (Some((jit0, _)), Some((jit, _))) = (jit0, a.mac.jit_stats()) else {
        return; // A host without the JIT.
    };
    let (blocks, stepped) = (jit[2] - jit0[2], jit[3] - jit0[3]);
    assert!(stepped < blocks / 1000, "{model}: {stepped} of {blocks}");
    eprintln!("{model}: the Finder at frame {at}, {wrote} and {again} blocks, idle {fps:.0} fps");
}

macro_rules! sweeps {
    ($($name:ident: $model:literal, $disk:expr;)*) => {
        $(#[test]
        fn $name() {
            sweep($model, $disk);
        })*
    };
}

sweeps! {
    states_on_the_6100: "pm6100", SYSTEM_7;
    states_on_the_7100: "pm7100", SYSTEM_7;
    states_on_the_8100: "pm8100", SYSTEM_7;
    states_on_the_8500: "pm8500", SYSTEM_7;
    states_on_the_beige_g3: "g3beige", "disks/G3_9.2.2_Sparse_2047MB_ID0.hda";
    states_on_the_blue_and_white_g3: "g3bw", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda";
    states_on_the_power_mac_g4_pci: "g4yikes", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda";
    states_on_the_sawtooth: "g4sawtooth", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda";
}
