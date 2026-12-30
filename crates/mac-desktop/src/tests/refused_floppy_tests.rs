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

/// The message for a disk a drive does not take says what the disk is and
/// what this machine reads (a 512K was told what an SE reads).
#[test]
fn a_refused_floppy_is_told_for_the_machine_it_was_put_in() {
    let path = Path::new("a.dsk");
    let said = |model: &str, len: usize| {
        let p = config::model_profile(config::model_info(model).unwrap());
        crate::builder::floppy_refused(&p, path, len)
    };
    let hd = said("mac512k", 16 << 20);
    assert!(hd.contains("hard disk image (16 MB)"), "{hd}");
    assert!(hd.contains("no SCSI port"), "{hd}");
    assert!(said("se", 16 << 20).contains("Drives page"));
    let fd = said("mac512k", 800 * 1024);
    assert!(
        fd.contains("an 800K disk") && fd.contains("read 400K disks"),
        "{fd}"
    );
    assert!(said("se", 1440 * 1024).contains("800K at most"));
    assert!(said("lc580", 800 * 1024).contains("not emulated"));
}

/// An HFS disk fits the 512K's drive but not its ROM: it goes in, with a
/// warning that Initialize would erase it. An MFS one, as Create makes for
/// it, goes in without a word.
#[test]
fn an_hfs_floppy_in_a_512k_is_warned_about() {
    let of = |model: &str| config::model_profile(config::model_info(model).unwrap());
    let path = Path::new("a.dsk");
    let hfs = mac_core::hfs_write::build_empty_volume("New", 400 * 1024, 0).unwrap();
    let mfs = mac_core::mfs_build::blank(b"Old", 0).unwrap();
    let said = crate::builder::unread_format(&of("mac512k"), path, &hfs).unwrap();
    assert!(
        said.contains("Choose Eject") && said.contains("MFS"),
        "{said}"
    );
    assert_eq!(
        crate::builder::unread_format(&of("mac512k"), path, &mfs),
        None
    );
    assert_eq!(crate::builder::unread_format(&of("se"), path, &hfs), None);
}

/// With a 512K running and the Plus chosen in the F12 window, an 800K disk
/// inserted there is the Plus's: it was tried in the 512K and refused. It
/// waits in the configuration, through Apply, for the cold reboot.
#[test]
fn a_floppy_for_the_model_shown_is_not_put_in_the_mac_running() {
    let dir = mac_core::fixtures::ScratchDir::new("shown-floppy");
    let of = |model: &str| config::model_profile(config::model_info(model).unwrap());
    let p = of("mac512k");
    let mac = Mac::Compact(Box::new(mac_classic::Mac68k::new(
        mac_classic::Model::Mac128K,
        vec![0u8; 64 * 1024],
        512 * 1024,
    )));
    let mut a = App::new(
        mac,
        Media::default(),
        p.clone(),
        None,
        false,
        "software".into(),
        None,
    );
    a.ui = Some(ui::Ui::detached());
    let disk = |name: &str, kb: usize| {
        let path = dir.join(name);
        std::fs::write(&path, vec![0u8; kb * 1024]).unwrap();
        path
    };
    let (dd, hd) = (disk("dd.dsk", 800), disk("hd.dsk", 1440));
    let mut plus = p.clone();
    plus.model = "macplus".into();
    plus.ram_kb = 4096;
    let panel = &mut a.ui.as_mut().unwrap().panel;
    panel.open_with(&plus);
    panel.draft = Some(plus);
    panel.open = true;

    a.insert_shown(0, &dd);
    assert!(a.notices.borrow().is_empty(), "{:?}", a.notices.borrow());
    let draft = a.other_mac().cloned().unwrap();
    assert_eq!(draft.floppy1, Some(config::store_path(&dd)));
    assert!(a.profile.floppy1.is_none() && a.mac.floppy_data(1).is_none());
    // What the Plus cannot read is refused in the Plus's name.
    a.insert_shown(1, &hd);
    let said = a.notices.borrow_mut().pop().unwrap();
    assert!(said.contains("800K at most"), "{said}");
    // A hard disk mounted there is the Plus's too.
    a.change_shown(|p| p.set_scsi_disk(0, Some("disks/none.hda".into())));
    assert!(a.shown_mac().scsi_disk(0).is_some() && a.loaded.is_none());
    a.change_shown(|p| p.set_scsi_disk(0, None));
    // Apply keeps the disk for the cold reboot.
    a.take(draft.clone());
    assert!(a.notices.borrow().is_empty(), "{:?}", a.notices.borrow());
    assert_eq!(a.loaded.as_ref().unwrap().floppy1, draft.floppy1);
    assert!(a.mac.floppy_data(1).is_none());
    // The 512K's own configuration shown: the drive is the running Mac's.
    a.ui.as_mut().unwrap().panel.draft = Some(a.profile.clone());
    a.insert_shown(0, &dd);
    let said = a.notices.borrow_mut().pop().unwrap();
    assert!(said.contains("400K disks"), "{said}");
}

/// A disk that is no start-up disk, inserted on the chooser with a hard
/// disk attached, is held back until the Finder runs, as one already in the
/// configuration is. It went into the drive, where the ROM ejected it.
#[test]
fn a_data_floppy_inserted_before_start_is_kept_for_the_finder() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("macplus").unwrap());
    let boot = config::resolve("disks/System_7.0.1.hda");
    if !p.rom_path().is_file() || !boot.is_file() {
        mac_core::fixtures::skip("missing Plus ROM or disks/System_7.0.1.hda");
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("chooser-floppy");
    let hda = dir.join("hd.hda");
    std::fs::copy(&boot, &hda).unwrap();
    let blank = |name: &str| {
        let path = dir.join(name);
        let img = mac_core::hfs_write::build_empty_volume("Data", 800 * 1024, 0).unwrap();
        std::fs::write(&path, img).unwrap();
        path
    };
    let (first, second) = (blank("first.dsk"), blank("second.dsk"));
    p.scsi_hd = Some(hda.to_string_lossy().into_owned());
    p.floppy1 = None;
    let (mac, media, _) = build_machine(&p).unwrap();
    let mut a = App::new(mac, media, p.clone(), None, true, "software".into(), None);
    a.ui = Some(ui::Ui::detached());
    let panel = &mut a.ui.as_mut().unwrap().panel;
    panel.open_with(&p);
    panel.open = true;
    fn built(a: &mut App) {
        while a.loading.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            a.poll_load();
        }
    }
    a.insert_shown(0, &first);
    a.eject_shown(0);
    built(&mut a);
    assert!(a.profile.floppy1.is_none() && !a.mac.floppy_held(1));
    // One disk after another, the first still being read.
    a.insert_shown(0, &first);
    a.insert_shown(0, &second);
    a.apply_draft(true);
    built(&mut a);
    let want = Some(config::store_path(&second));
    assert_eq!(a.profile.floppy1, want);
    assert!(a.mac.floppy_held(1) && !a.choosing);
    let mounted = (0..6000).any(|_| {
        a.mac.step_frame();
        a.notice_guest_ejects();
        let Mac::Compact(m) = &mut a.mac else {
            panic!("not the Plus");
        };
        m.mounted_volumes().iter().any(|(n, _)| n == "Data")
    });
    assert!(mounted, "the Finder mounts it");
    assert_eq!(a.profile.floppy1, want, "still in the drive");
}
