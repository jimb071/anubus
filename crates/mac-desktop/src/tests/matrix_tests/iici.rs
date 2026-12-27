//! The IIci with two screens (M04).

use super::*;

/// The pointer (`RawMouse`) to (x, y) in global coordinates, closed loop.
fn ipoint(m: &mut mac_classic::mac2::MacIIci, x: i32, y: i32) {
    for _ in 0..100 {
        let (h, v) = (
            i32::from(m.g16(0x82E) as i16),
            i32::from(m.g16(0x82C) as i16),
        );
        let (dx, dy) = (x - h, y - v);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            return;
        }
        m.mouse_move(
            (dx / 2 + dx.signum()).clamp(-20, 20) as i16,
            (dy / 2 + dy.signum()).clamp(-20, 20) as i16,
        );
        grun(m, 4);
    }
    panic!("the pointer did not reach {x},{y}");
}

fn iclick(m: &mut mac_classic::mac2::MacIIci, x: i32, y: i32) {
    ipoint(m, x, y);
    m.mouse_button(true);
    grun(m, 6);
    m.mouse_button(false);
    grun(m, 6);
}

/// Each screen's `gdFlags` (bit 15: active).
fn gd_flags(m: &mac_classic::mac2::MacIIci) -> Vec<u16> {
    let b = &m.bus;
    let mut out = Vec::new();
    let mut h = b.l32(0x8A8) & 0xFF_FFFF;
    while h != 0 && out.len() < 8 {
        let gd = b.l32(h) & 0xFF_FFFF;
        out.push(b.l16(gd + 20));
        h = b.l32(gd + 30) & 0xFF_FFFF;
    }
    out
}

/// Both screens: `matrix-NAME.png` and `matrix-NAME-2.png`.
fn iici_shot(a: &App, name: &str) {
    let Mac::Iici(m) = &a.mac else { return };
    let (px, w) = gpicture(&**m);
    png(name, w as u32, (px.len() / w) as u32, &px);
    let mut px = Vec::new();
    if let Some(Some((w, h))) = a.mac.second_screen(&mut px) {
        png(&format!("{name}-2"), w, h, &px);
    }
}

/// Copy items into a disk image (saved through the disk manager's
/// library): `(source image, path there, folder path here, icon
/// position)`. `None` when a source image is missing.
/// One item for [`add_items`]: the image it comes from, its path there,
/// the folder it goes into, and where its icon goes (v, h).
type Item<'a> = (&'a str, &'a [&'a str], &'a [&'a str], Option<(i16, i16)>);

fn add_items(to: &std::path::Path, items: &[Item]) -> Option<()> {
    for (src, ..) in items {
        if !mac_core::fixtures::exists(mac_core::fixtures::locate(config::resolve(src))) {
            return None;
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut dst = mac_files::document::Document::open(to, None).expect("the copy");
    let mut sources = Vec::new();
    for (src, ..) in items {
        sources.push(
            mac_files::document::Document::open(
                &mac_core::fixtures::locate(config::resolve(src)),
                None,
            )
            .expect("a source disk"),
        );
    }
    for ((_, from, into, at), src) in items.iter().zip(&sources) {
        let id = src
            .model
            .lookup(from)
            .unwrap_or_else(|| panic!("{from:?}"))
            .cnid;
        let folder = dst
            .model
            .lookup(into)
            .unwrap_or_else(|| panic!("{into:?}"))
            .cnid;
        let new = mac_files::transfer::copy_between(
            src,
            &[id],
            &mut dst.model,
            folder,
            (now + 2_082_844_800) as u32,
        )
        .expect("copied");
        if let Some((v, h)) = at {
            dst.model
                .edit(new[0], |n| {
                    n.finder_info[10..12].copy_from_slice(&v.to_be_bytes());
                    n.finder_info[12..14].copy_from_slice(&h.to_be_bytes());
                })
                .expect("placed");
        }
    }
    dst.save(now).expect("saved");
    Some(())
}

/// M04: the IIci under System 7.0.1 from `matrix-04-iici-7.0.1-nubus`,
/// with the RBV's screen and the Anubus NuBus card. On scratch copies:
/// the chime; the Finder from ID 0 (the profile's start-up SCSI ID) with
/// the 20 MB disk at ID 1; Monitors sets 256 colours and thousands; a
/// Restart keeps both disks and both depths; the Network Access floppy
/// mounts and is copied onto ID 1 (checked fork by fork, in the machine
/// and in the disk's file); the Chooser with LaserWriter 8 lists the virtual LaserWriter;
/// Shut Down. The profile's own floppy (it would boot first) is put in
/// after the Finder, and the RBV's video is switched on. Step 3 (a window
/// across the screens) is blocked: after the restart the card is left
/// out of the desktop (docs/test-matrix.md, M04).
#[test]
fn m04_iici_system_7_0_1_two_screens_monitors_floppy_restart_and_shut_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-04-iici-7.0.1-nubus.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let hd = config::resolve(p.scsi_hd.as_deref().expect("ID 0"));
    let fd = config::resolve(p.floppy1.as_deref().expect("floppy 1"));
    let data = config::resolve("disks/20MB_Test.hda");
    for f in [&hd, &fd, &data] {
        if !mac_core::fixtures::exists(f) {
            return;
        }
    }
    if !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m04");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let system = tmp.join("System_7.0.1.hda");
    // The disk has no Monitors, Chooser or printer driver: System 6.0.8's
    // Monitors 4.3 (7.5.3's Monitors 7.5.5 says it "cannot be used with
    // this Macintosh" under 7.0.1), and 7.5.3's Chooser and LaserWriter 8.
    mac_core::fixtures::copy(&hd, &system).unwrap();
    let q = "disks/Quadra_2047MB_ID1.hda";
    let added = add_items(
        &system,
        &[
            (
                "disks/System_6.0.8.dsk",
                &["System Folder", "Monitors"],
                &["System Folder", "Control Panels"],
                Some((10, 20)),
            ),
            (
                q,
                &["System Folder", "Apple Menu Items", "Chooser"],
                &["System Folder", "Apple Menu Items"],
                None,
            ),
            (
                q,
                &["System Folder", "Extensions", "LaserWriter 8"],
                &["System Folder", "Extensions"],
                None,
            ),
        ],
    );
    if added.is_none() {
        return;
    }
    let second = tmp.join("20MB_Test.hda");
    mac_core::fixtures::copy(&data, &second).unwrap();
    let floppy = std::fs::read(&fd).unwrap();
    let floppy_image = floppy.clone();
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.scsi_hd2 = Some(second.to_string_lossy().into_owned());
    p.floppy1 = None;
    p.slots.onboard_video = Some(true);
    p.startup_scsi_id = Some(0);
    // No UDP bridge from a test (the virtual LaserWriter is on the
    // Mac's own cable either way).
    p.localtalk = false;
    p.name = format!("test-matrix-m04-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    let m = iici(&mut a);
    // 1. The chime, then the Finder from ID 0 with both SCSI disks, and
    // two screens: the RBV's 640x480 (the menu bar) and the card's.
    // The IIci's ROM plays its chime as a four-voice chord in the ASC's
    // wavetable mode and fades it by scaling the waves down: a tone
    // (many zero crossings, centred) whose level falls by half or more
    // over about 0.4 s. A DC level would pass a bare peak check.
    let mut pcm = Vec::new();
    for _ in 0..240 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    let start = pcm.iter().position(|s| s.unsigned_abs() > 1000);
    let Some(start) = start else {
        panic!("no start-up chime: {} samples, all quiet", pcm.len());
    };
    let blocks: Vec<(u16, usize)> = pcm[start..]
        .chunks(2225)
        .map(|c| {
            let peak = c.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            let rising = c.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
            (peak, rising)
        })
        .collect();
    assert!(blocks.len() >= 4, "chime too short: {blocks:?}");
    assert!(
        blocks[..3].iter().all(|&(p, r)| p > 3000 && r > 20),
        "not a tone: {blocks:?}"
    );
    let last = blocks.last().unwrap().0;
    assert!(
        last < blocks[0].0 / 2,
        "the chime does not fade: {blocks:?}"
    );
    let chime = &pcm[start..(start + 8_900).min(pcm.len())];
    let mean = chime.iter().map(|s| i64::from(*s)).sum::<i64>() / chime.len() as i64;
    assert!(mean.abs() < 1000, "the chime has a DC offset of {mean}");
    let mut at = 240;
    while !m.finder_running() {
        m.step_frame();
        at += 1;
        assert!(at < 20_000, "no Finder");
    }
    grun(m, 900);
    iici_shot(&a, "m04-finder");
    let m = iici(&mut a);
    let both = [
        ("Syatem 7.0.1".to_string(), -1),
        ("20MB_Data".to_string(), -2),
    ];
    assert_eq!(m.mounted_volumes(), both);
    let screens = m.screens();
    assert_eq!(screens.len(), 2, "{screens:x?}");
    assert_eq!(screens[0].1, [0, 0, 480, 640], "the RBV's screen first");
    assert_eq!(screens[1].0 .1, 0xC000_0000, "the card's, in slot C");
    assert_eq!(
        gd_flags(m)[1] & 0x8000,
        0,
        "the card starts inactive (no 'scrn' yet)"
    );
    // 2. Apple menu > Control Panels > Monitors: 256 colours on the RBV,
    // thousands on the card, the menu bar dragged onto the card.
    ipoint(m, 22, 9);
    m.mouse_button(true);
    grun(m, 30);
    ipoint(m, 22, 78);
    grun(m, 10);
    m.mouse_button(false);
    grun(m, 400);
    iici_shot(&a, "m04-panels");
    let m = iici(&mut a);
    iclick(m, 58, 100);
    iclick(m, 58, 100);
    grun(m, 600);
    iici_shot(&a, "m04-monitors");
    let m = iici(&mut a);
    iclick(m, 116, 104);
    grun(m, 60);
    iclick(m, 175, 119);
    grun(m, 300);
    iclick(m, 237, 218);
    grun(m, 120);
    iclick(m, 116, 104);
    grun(m, 60);
    iclick(m, 190, 130);
    grun(m, 300);
    let depths: Vec<u16> = m.screens().iter().map(|s| s.0 .3).collect();
    assert_eq!(depths, [8, 16], "256 colours and thousands");
    ipoint(m, 200, 208);
    m.mouse_button(true);
    grun(m, 10);
    ipoint(m, 238, 208);
    grun(m, 10);
    m.mouse_button(false);
    grun(m, 120);
    iici_shot(&a, "m04-monitors-set");
    // Close Monitors (the Finder's zoom takes a moment), then Special >
    // Restart.
    let m = iici(&mut a);
    iclick(m, 114, 51);
    grun(m, 300);
    ipoint(m, 230, 9);
    m.mouse_button(true);
    grun(m, 30);
    ipoint(m, 250, 123);
    grun(m, 10);
    m.mouse_button(false);
    let mut f = 0;
    while m.finder_running() {
        m.step_frame();
        f += 1;
        assert!(f < 3000, "no restart");
    }
    let mut again = 0;
    while !m.finder_running() {
        m.step_frame();
        again += 1;
        assert!(again < 20_000, "no Finder after the restart");
    }
    grun(m, 900);
    iici_shot(&a, "m04-restarted");
    let m = iici(&mut a);
    // Both disks again (the second was gone after a restart).
    assert_eq!(m.mounted_volumes(), both, "after the restart");
    // The depths are kept, and the card is placed to the right.
    let screens = m.screens();
    let depths: Vec<u16> = screens.iter().map(|s| s.0 .3).collect();
    assert_eq!(depths, [8, 16], "kept: {screens:x?}");
    assert_eq!(screens[1].1, [0, 640, 480, 1280], "{screens:x?}");
    // Not kept (open, not asserted): the menu bar stays on the RBV and
    // the card is left inactive, out of the desktop. Monitors 4.3 saved
    // the card as 512x384, the card's first video sResource; see
    // nubus-video.md, "2026-12-11: M04".
    eprintln!(
        "M04 (open): after the restart the screens' flags are {:04x?}",
        gd_flags(m)
    );
    // 3. A window dragged across the screens: blocked by the above.
    // 4. The floppy goes into the internal drive.
    assert!(m.insert_floppy_now(1, floppy));
    grun(m, 600);
    iici_shot(&a, "m04-floppy");
    let m = iici(&mut a);
    assert!(
        m.mounted_volumes().iter().any(|v| v.0 == "Network Access"),
        "the floppy"
    );
    // The floppy dragged into the 20 MB disk's window (open since the
    // boot): the Finder copies it into a folder there, from the floppy
    // to SCSI ID 1.
    ipoint(m, 600, 200);
    m.mouse_button(true);
    grun(m, 10);
    ipoint(m, 200, 150);
    grun(m, 10);
    m.mouse_button(false);
    grun(m, 120);
    iici_shot(&a, "m04-copying");
    let m = iici(&mut a);
    let mut last = gpicture(m).0;
    let (mut still, mut f) = (0, 0);
    while still < 300 {
        grun(m, 30);
        f += 30;
        assert!(f < 30_000, "the copy did not finish");
        let now = gpicture(m).0;
        still = if now == last { still + 30 } else { 0 };
        last = now;
    }
    iici_shot(&a, "m04-copied");
    let m = iici(&mut a);
    let on_floppy = files_under(&floppy_image, &[]);
    assert!(!on_floppy.is_empty());
    let copied = |image: &dyn mac_core::hfs_read::Disk| files_under(image, &["Network Access"]);
    let id1 = m.scsi().disk_at(1).expect("ID 1").to_vec();
    assert!(copied(&id1) == on_floppy, "the copy on ID 1");
    // 5. The Chooser: AppleTalk on, LaserWriter 8, and the virtual
    // LaserWriter on the cable answers (the app's I/O after every frame).
    a.setup_io();
    assert!(a.laser.is_some(), "the virtual LaserWriter");
    let at_xy = |a: &mut App, x, y| ipoint(iici(a), x, y);
    let wait = |a: &mut App, n| {
        for _ in 0..n {
            iici(a).step_frame();
            a.pump_io();
        }
    };
    let press = |a: &mut App, down| iici(a).mouse_button(down);
    let click_at = |a: &mut App, x, y| {
        at_xy(a, x, y);
        press(a, true);
        wait(a, 6);
        press(a, false);
        wait(a, 6);
    };
    at_xy(&mut a, 22, 9);
    press(&mut a, true);
    wait(&mut a, 30);
    at_xy(&mut a, 22, 60);
    wait(&mut a, 10);
    press(&mut a, false);
    wait(&mut a, 600);
    iici_shot(&a, "m04-chooser");
    // "Please make sure that you are connected to an AppleTalk network."
    click_at(&mut a, 413, 338);
    wait(&mut a, 300);
    click_at(&mut a, 438, 261);
    wait(&mut a, 300);
    let dark = |a: &mut App| {
        let (px, w) = gpicture(iici(a));
        (104..118)
            .flat_map(|y| (340..520).map(move |x| (x, y)))
            .filter(|&(x, y)| px[y * w + x] & 0xFF < 0x80)
            .count()
    };
    let empty = dark(&mut a);
    click_at(&mut a, 148, 105);
    wait(&mut a, 900);
    iici_shot(&a, "m04-laserwriter");
    let named = dark(&mut a);
    let lw = a.laser.as_ref().expect("the LaserWriter");
    assert!(
        lw.frames_in > 0 && lw.frames_out > 0,
        "no LocalTalk traffic"
    );
    assert!(
        named > empty + 100,
        "\"Virtual LaserWriter\" not listed: {empty} -> {named} dark pixels"
    );
    // 6. Close the Chooser ("You have changed your current printer"),
    // then Special > Shut Down.
    click_at(&mut a, 101, 67);
    wait(&mut a, 120);
    click_at(&mut a, 438, 261);
    wait(&mut a, 300);
    at_xy(&mut a, 230, 9);
    press(&mut a, true);
    wait(&mut a, 30);
    at_xy(&mut a, 250, 139);
    wait(&mut a, 10);
    press(&mut a, false);
    wait(&mut a, 900);
    iici_shot(&a, "m04-shut-down");
    // The IIci's power-off is not modelled: the System says it may be
    // switched off.
    let (px, w) = gpicture(iici(&mut a));
    let share = |x0: usize, y0: usize, x1: usize, y1: usize| {
        let n = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| px[y * w + x] & 0xFF < 0x80)
            .count();
        n as f64 / ((x1 - x0) * (y1 - y0)) as f64
    };
    assert!(share(0, 260, 640, 480) > 0.95, "the black screen");
    assert!(share(110, 140, 460, 180) < 0.2, "its message box");
    // The app writes the disks back (as on quit): the copy is in the
    // 20 MB disk's file.
    a.flush_media();
    let file = std::fs::read(&second).unwrap();
    assert!(
        copied(&file) == on_floppy,
        "the copy in the 20 MB disk's file"
    );
    eprintln!(
        "M04: the Finder at frame {at}, again {again} frames after the restart; {} files copied",
        on_floppy.len()
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
