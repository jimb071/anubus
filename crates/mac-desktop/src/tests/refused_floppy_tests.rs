use crate::debug::{Peek, Space};
use crate::*;
use mac_classic::Guest68k;

fn volumes(mac: &mut Mac) -> Vec<String> {
    let Mac::Compact(m) = mac else {
        panic!("not a compact Mac");
    };
    m.mounted_volumes().into_iter().map(|(n, _)| n).collect()
}

/// The pointer, from low memory (`Mouse`, `$830`: v then h).
fn pointer(mac: &Mac) -> (i32, i32) {
    let w = |a: u32| {
        let b = |a: u32| i32::from(mac.peek8(a, Space::Physical).unwrap_or(0));
        b(a) << 8 | b(a + 1)
    };
    (w(0x832), w(0x830))
}

/// Whether a dialog is up on the 1-bit screen: a row with a black run
/// of 400 pixels (its frame; the grey desktop has none).
fn dialog_up(mac: &Mac) -> bool {
    let fb = mac.framebuffer();
    (0..fb.height).any(|y| {
        let row = &fb.data[(y * fb.stride) as usize..];
        let mut run = 0;
        (0..fb.width).any(|x| {
            let black = row[(x / 8) as usize] >> (7 - x % 8) & 1 != 0;
            run = if black { run + 1 } else { 0 };
            run >= 400
        })
    })
}

/// A frame of the app: the Mac, then what the event loop does about
/// its drives.
fn frame(a: &mut App) {
    a.mac.step_frame();
    a.notice_guest_ejects();
    a.collect_ejected();
}

/// The Linux report (TESTING.md on `linux-testing`, 2026-12-07): a
/// Classic whose configuration has the "Minimal" System 7.0.1 floppy in
/// FD1 and System 7.0.1 on its hard disk. The ROM starts the floppy,
/// which refuses this model ("This startup disk was created with
/// "Minimal" software and will not work on this Macintosh model") with
/// a Restart button; Restart ejects the floppy and the Mac comes up
/// from the hard disk. The floppy must leave the configuration then,
/// marked as a change to save, so the next start does not refuse again.
/// (`App::notice_guest_ejects`.)
#[test]
fn a_start_up_floppy_the_mac_refuses_leaves_the_configuration() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("classic").unwrap());
    let (fd_src, hd_src) = (
        config::resolve("disks/System_7.0.1.dsk"),
        config::resolve("disks/System_7.0.1.hda"),
    );
    if !p.rom_path().is_file() || !fd_src.is_file() || !hd_src.is_file() {
        mac_core::fixtures::skip(
            "missing the Classic ROM, disks/System_7.0.1.dsk or disks/System_7.0.1.hda",
        );
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("refused-floppy");
    let tmp = tmp_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let (fd, hd) = (tmp.join("System_7.0.1.dsk"), tmp.join("System_7.0.1.hda"));
    mac_core::fixtures::copy(&fd_src, &fd).unwrap();
    mac_core::fixtures::copy(&hd_src, &hd).unwrap();
    p.ram_kb = 4096;
    p.floppy1 = Some(fd.to_string_lossy().into_owned());
    p.scsi_hd = Some(hd.to_string_lossy().into_owned());
    let (mut mac, media, _) = build_machine(&p).expect("builds");
    // The PRAM and clock a new Classic starts with, whatever another
    // test of this program saved: the tests share one PRAM folder
    // (`config::pram_dir`), and a Classic another test dropped leaves
    // its PRAM there for the next build to load.
    mac.set_pram(&mac_devices::rtc::Rtc::with_default_pram().pram);
    mac.set_clock_unix(1_700_000_000);
    let mut a = App::new(mac, media, p.clone(), None, false, "software".into(), None);

    // The refusal, with the floppy still in its drive and the
    // configuration.
    let mut frames = 0;
    while !dialog_up(&a.mac) {
        assert!(frames < 6000, "no refusal after {frames} frames");
        for _ in 0..60 {
            frame(&mut a);
        }
        frames += 60;
    }
    for _ in 0..60 {
        frame(&mut a);
    }
    assert!(a.mac.floppy_data(1).is_some());
    assert!(a.profile.floppy1.is_some() && !a.dirty);

    // Restart, at (433,163) on the 512x342 screen.
    for _ in 0..600 {
        let (x, y) = pointer(&a.mac);
        let (dx, dy) = (433 - x, 163 - y);
        if dx == 0 && dy == 0 {
            break;
        }
        let step = |d: i32| {
            (if d.abs() > 8 {
                d.signum() * 4
            } else {
                d.signum()
            }) as i16
        };
        a.mac.mouse_move(step(dx), step(dy));
        frame(&mut a);
        frame(&mut a);
    }
    assert_eq!(pointer(&a.mac), (433, 163));
    a.mac.mouse_button(true);
    for _ in 0..10 {
        frame(&mut a);
    }
    a.mac.mouse_button(false);
    for _ in 0..3000 {
        frame(&mut a);
        if a.mac.floppy_data(1).is_none() {
            break;
        }
    }
    for _ in 0..60 {
        frame(&mut a);
    }
    assert!(a.mac.floppy_data(1).is_none(), "the Mac ejected the floppy");
    assert!(
        a.profile.floppy1.is_none(),
        "FD1 is free in the configuration"
    );
    assert!(a.media.floppy[0].is_none());
    assert!(a.dirty, "a change to save");
    let saved = toml::to_string_pretty(&a.profile).unwrap();
    assert!(!saved.contains("floppy1"), "{saved}");
    assert!(a.profile.scsi_hd.is_some(), "the hard disk stays");

    // The Mac comes up from the hard disk.
    let mut up = Vec::new();
    for _ in 0..100 {
        for _ in 0..60 {
            frame(&mut a);
        }
        up = volumes(&mut a.mac);
        if !up.is_empty() {
            break;
        }
    }
    eprintln!("after Restart: {up:?}");
    assert!(!up.is_empty(), "no volume after the restart");
    assert!(a.mac.floppy_data(1).is_none());
    let _ = std::fs::remove_dir_all(&tmp);
}
