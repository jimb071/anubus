use crate::*;
use mac_core::Machine;

fn iici(mac: &mut Mac) -> &mut mac_classic::mac2::MacIIci {
    match mac {
        Mac::Iici(m) => m,
        _ => panic!("not a 68030 board"),
    }
}

/// The share of pixels in a rectangle of the screen that `pick` takes
/// (an 0RGB pixel).
fn share(
    m: &mac_classic::mac2::MacIIci,
    (x0, y0, x1, y1): (usize, usize, usize, usize),
    pick: impl Fn(u32) -> bool,
) -> f64 {
    let f = m.color_frame().expect("the Sonora's picture");
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let w = f.width as usize;
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if pick(px[y * w + x]) {
                n += 1;
            }
        }
    }
    n as f64 / ((x1 - x0) * (y1 - y0)) as f64
}

/// The seeded `lciii.toml` profile (4 MB, the 13-inch monitor, System
/// 7.5.3 on `Quadra_2047MB_ID1.hda`, here a scratch copy) built as the
/// app builds it: to the Finder, then restarted without Shut Down (the
/// app closed, a reset), which makes System 7.5.3 post "This computer
/// may not have been shut down properly" on the next start. Its alert
/// sound used to latch: the LC III's sound was an original ASC (version
/// 0), the System drove it with that chip's interrupt handshake, and
/// the processor stayed in the level-2 sound interrupt refilling the
/// same buffer, a held tone over the alert's empty frame. Now the alert
/// draws its text, the sound stops, and Return gives the Finder.
#[test]
fn the_lc_iii_profile_starts_again_after_an_unclean_restart_without_a_stuck_alert() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some((_, mut p)) = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "lciii.toml")
    else {
        panic!("no LC III preset");
    };
    assert_eq!((p.ram_kb, p.video.width, p.video.height), (4096, 640, 480));
    let disk = config::resolve(p.scsi_hd.as_deref().expect("the profile's disk"));
    if !p.rom_path().is_file() || !disk.is_file() {
        mac_core::fixtures::skip("missing LC III ROM or Quadra_2047MB_ID1.hda");
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("lciii-profile");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk");
    p.scsi_hd = Some(copy.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let to_finder = |mac: &mut Mac| {
        for _ in 0..6000 {
            if mac.finder_running() {
                break;
            }
            mac.step_frame();
        }
        assert!(mac.finder_running(), "the Finder runs");
    };
    to_finder(&mut mac);
    for _ in 0..1200 {
        mac.step_frame();
    }
    // The Sonora's sound, not an original ASC's.
    let m = iici(&mut mac);
    assert_eq!(m.bus.asc.read(0x800), mac_devices::asc::SONORA_VERSION);
    // Restart without Shut Down; the alert comes with the Finder.
    mac.reset();
    // Low memory still names the old Finder while the ROM starts
    // again, so give the start its time (about 2300 frames from cold).
    for _ in 0..2400 {
        mac.step_frame();
    }
    to_finder(&mut mac);
    for _ in 0..600 {
        mac.step_frame();
    }
    let m = iici(&mut mac);
    // The alert's text and picture are drawn inside its frame.
    let dark = |p: u32| (p >> 16 & 0xFF) + (p >> 8 & 0xFF) + (p & 0xFF) < 3 * 128;
    assert!(
        share(m, (190, 85, 490, 330), dark) > 0.05,
        "the alert is drawn"
    );
    // Its sound has ended: nothing feeds the FIFOs, the output is quiet
    // and the processor is not held in the sound interrupt.
    let writes = m.bus.asc.fifo_writes;
    let mut pcm = Vec::new();
    mac.drain_audio(&mut pcm);
    let mut held = 0;
    for _ in 0..120 {
        mac.step_frame();
        if iici(&mut mac).cpu.sr() & 0x700 >= 0x200 {
            held += 1;
        }
    }
    // A sound interrupt now and then is ordinary; one that never ends is not.
    assert!(
        held < 60,
        "held in the sound interrupt for {held} of 120 frames"
    );
    pcm.clear();
    mac.drain_audio(&mut pcm);
    let m = iici(&mut mac);
    assert_eq!(m.bus.asc.fifo_writes, writes, "the sound is fed on");
    assert!(
        pcm.iter().all(|s| s.unsigned_abs() < 256),
        "a tone plays on"
    );
    assert!(!m.cpu.halted && m.fault().is_none());
    // Return dismisses it; the desktop is back where it was.
    m.key_event(0x24, true);
    for _ in 0..4 {
        mac.step_frame();
    }
    iici(&mut mac).key_event(0x24, false);
    for _ in 0..300 {
        mac.step_frame();
    }
    // Where the alert's white was, below the Finder's window, the
    // desktop's grey pattern.
    let m = iici(&mut mac);
    let white = |p: u32| p & 0xFF_FFFF == 0xFF_FFFF;
    assert!(
        share(m, (430, 250, 520, 370), white) < 0.2,
        "the alert is gone"
    );
    assert!(m.finder_running());
}
