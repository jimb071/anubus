use crate::clipboard::*;
use crate::*;

/// 64 KB of Mac memory at address 0.
struct Ram(Vec<u8>);

impl Ram {
    fn new() -> Ram {
        Ram(vec![0; 0x1_0000])
    }
    fn text(&self, mask: u32) -> Result<String, ScrapError> {
        scrap_text(&mut |a| self.0.get(a as usize).copied(), mask)
    }
    fn put(&mut self, addr: usize, bytes: &[u8]) {
        self.0[addr..addr + bytes.len()].copy_from_slice(bytes);
    }
    fn long(&mut self, addr: usize, v: u32) {
        self.put(addr, &v.to_be_bytes());
    }
    /// A desk scrap of these items in memory, its handle's master
    /// pointer flagged in the top byte as in 24-bit mode.
    fn desk_scrap(&mut self, items: &[(&[u8; 4], &[u8])]) {
        let mut data = Vec::new();
        for (kind, body) in items {
            data.extend_from_slice(*kind);
            data.extend_from_slice(&(body.len() as u32).to_be_bytes());
            data.extend_from_slice(body);
            if body.len() % 2 == 1 {
                data.push(0);
            }
        }
        self.put(0x4000, &data);
        self.long(0x2000, 0x8000_4000);
        self.long(0x960, data.len() as u32);
        self.long(0x964, 0x2000);
        self.put(0x96A, &1u16.to_be_bytes());
    }
}

#[test]
fn the_macs_text_is_found_among_the_scraps_items() {
    let mut ram = Ram::new();
    assert_eq!(ram.text(!0), Err(ScrapError::Empty));
    // An odd-length item before the text, MacRoman and a return in it.
    ram.desk_scrap(&[(b"PICT", &[1, 2, 3]), (b"TEXT", b"caf\x8E\rline 2")]);
    assert_eq!(ram.text(0x00FF_FFFF).as_deref(), Ok("caf\u{e9}\nline 2"));
    // Without the 24-bit mask the flagged pointer leads nowhere.
    assert_eq!(ram.text(!0), Err(ScrapError::Unreadable));
    // No text item.
    ram.desk_scrap(&[(b"PICT", &[1, 2, 3, 4])]);
    assert_eq!(ram.text(0x00FF_FFFF), Err(ScrapError::NoText));
    // TextEdit's scrap stands in.
    ram.put(0xAB0, &5u16.to_be_bytes());
    ram.long(0xAB4, 0x2010);
    ram.long(0x2010, 0x5000);
    ram.put(0x5000, b"hello world");
    assert_eq!(ram.text(0x00FF_FFFF).as_deref(), Ok("hello"));
    // A scrap kept on disk (state 0), nothing in TextEdit's.
    ram.put(0xAB0, &0u16.to_be_bytes());
    ram.put(0x96A, &0u16.to_be_bytes());
    assert_eq!(ram.text(0x00FF_FFFF), Err(ScrapError::OnDisk));
    // An item longer than the scrap is not followed.
    ram.desk_scrap(&[(b"TEXT", b"abcd")]);
    ram.long(0x4004, 0x0100_0000);
    assert_eq!(ram.text(0x00FF_FFFF), Err(ScrapError::Unreadable));
}

#[test]
fn text_becomes_us_keyboard_keys() {
    let (k, skipped) = keys("aZ 1!\r\n/?\u{2019}\u{e9}\u{2026}");
    assert_eq!(
        k,
        vec![
            (0x00, false),
            (0x06, true),
            (0x31, false),
            (0x12, false),
            (0x12, true),
            (0x24, false),
            (0x2C, false),
            (0x2C, true),
            (0x27, false),
            (0x2F, false),
            (0x2F, false),
            (0x2F, false),
        ]
    );
    assert_eq!(skipped, 1, "the accented letter");
    // Every printable ASCII character has a key.
    let all: String = (' '..='~').collect();
    assert_eq!(keys(&all), (keys(&all).0, 0));
    assert_eq!(keys(&all).0.len(), 95);
}

#[test]
fn the_typist_presses_a_key_a_frame_and_shift_on_its_own() {
    let mut t = Typist::default();
    assert_eq!(t.paste("aB"), (2, 0));
    let mut events = Vec::new();
    let mut frames = 0;
    while t.busy() {
        let before = events.len();
        t.tick(&mut |code, down| events.push((code, down)));
        assert!(events.len() - before <= 1, "one event a frame");
        frames += 1;
        assert!(frames < 20);
    }
    assert_eq!(
        events,
        vec![
            (0x00, true),
            (0x00, false),
            (0x38, true),
            (0x0B, true),
            (0x0B, false),
            (0x38, false),
        ]
    );
    // Stopping lets go of what is held.
    t.paste("Q");
    let mut events = Vec::new();
    t.tick(&mut |c, d| events.push((c, d)));
    t.tick(&mut |c, d| events.push((c, d)));
    t.cancel(&mut |c, d| events.push((c, d)));
    assert_eq!(
        events,
        vec![(0x38, true), (0x0C, true), (0x0C, false), (0x38, false)]
    );
    assert!(!t.busy());
    // A long text is cut at the limit.
    assert_eq!(t.paste(&"x".repeat(PASTE_LIMIT + 5)).0, PASTE_LIMIT);
}

#[test]
fn the_commonest_reading_of_the_macs_clipboard_wins() {
    let mut poll = ScrapPoll::default();
    assert!(!poll.active());
    poll.start();
    let mut answer = None;
    let mut frames = 0;
    while poll.active() {
        // A background program's empty clipboard shows now and then.
        let reading = if frames % 5 == 1 {
            Err(ScrapError::Empty)
        } else {
            Ok("front".to_string())
        };
        answer = poll.sample(reading);
        frames += 1;
    }
    assert_eq!(frames, POLL_FRAMES);
    assert_eq!(answer, Some(Ok("front".to_string())));
    // Nothing but errors: the error is the answer.
    poll.start();
    let mut answer = None;
    while poll.active() {
        answer = poll.sample(Err(ScrapError::NoText));
    }
    assert_eq!(answer, Some(Err(ScrapError::NoText)));
    // Text wins a tie with an error (seven readings of each).
    poll.start();
    let mut answer = None;
    let mut n = 0;
    while poll.active() && n < POLL_FRAMES - 2 {
        let r = if n % 2 == 0 {
            Err(ScrapError::Empty)
        } else {
            Ok("t".to_string())
        };
        answer = poll.sample(r);
        n += 1;
    }
    assert_eq!(answer, None);
    assert_eq!(poll.finish(), Some(Ok("t".to_string())));
    assert!(!poll.active());
}

fn run(mac: &mut Mac, typist: &mut Typist, frames: u32) {
    for _ in 0..frames {
        typist.tick(&mut |code, down| mac.key_event(code, down));
        mac.step_frame();
    }
}

fn command(mac: &mut Mac, typist: &mut Typist, code: u8) {
    for (c, down) in [(0x37, true), (code, true), (code, false), (0x37, false)] {
        mac.key_event(c, down);
        run(mac, typist, 4);
    }
    run(mac, typist, 60);
}

/// Text typed into the Finder's name field of a IIci running System
/// 7.0.1, copied there with Command-C, comes back from the Mac's
/// clipboard as it was typed (skipped without the files and in debug
/// builds).
#[test]
fn typed_text_comes_back_from_the_iicis_clipboard() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    let boot = config::resolve("disks/System_7.0.1.hda");
    if !p.rom_path().is_file() || !boot.is_file() {
        mac_core::fixtures::skip("missing IIci ROM or disks/System_7.0.1.hda");
        return;
    }
    p.scsi_hd = Some(boot.to_string_lossy().into_owned());
    let (mut mac, _media, _) = build_machine(&p).expect("builds");
    let mut typist = Typist::default();
    let mut frames = 0;
    while !mac.finder_running() {
        assert!(frames < 9000, "no desktop after {frames} frames");
        mac.step_frame();
        frames += 1;
    }
    run(&mut mac, &mut typist, 900);
    // Tab selects an icon, Return opens its name for editing.
    for code in [0x30, 0x24] {
        mac.key_event(code, true);
        run(&mut mac, &mut typist, 4);
        mac.key_event(code, false);
        run(&mut mac, &mut typist, 90);
    }
    let text = "Notes 1+2=3 (ok?) ~A_z";
    assert_eq!(typist.paste(text), (text.len(), 0));
    while typist.busy() {
        run(&mut mac, &mut typist, 1);
    }
    run(&mut mac, &mut typist, 60);
    command(&mut mac, &mut typist, 0x00);
    command(&mut mac, &mut typist, 0x08);
    assert_eq!(mac.scrap_text().as_deref(), Ok(text));
}

/// The same on the G4 under Mac OS 9.2.2 from its CD: the Finder's
/// Command-C on a selected icon puts its name on the clipboard.
#[test]
fn an_icons_name_comes_back_from_the_g4s_clipboard() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    let cd = mac_core::fixtures::locate(config::resolve(
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ));
    if !p.rom_path().is_file() || !cd.is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM or Mac OS 9.2.2 CD image");
        return;
    }
    p.set_scsi_cd(3, Some(cd.to_string_lossy().into_owned()));
    let (mut mac, _media, _) = build_machine(&p).expect("builds");
    let mut typist = Typist::default();
    let mut frames = 0;
    while !mac.finder_running() {
        assert!(frames < 6000, "no desktop after {frames} frames");
        mac.step_frame();
        frames += 1;
    }
    run(&mut mac, &mut typist, 300);
    typist.paste("ut");
    while typist.busy() {
        run(&mut mac, &mut typist, 1);
    }
    run(&mut mac, &mut typist, 90);
    command(&mut mac, &mut typist, 0x08);
    assert_eq!(mac.scrap_text().as_deref(), Ok("Utilities"));
}

/// A Beige G3 without its on-board ATI (`[slots] onboard_video =
/// false`) and the Anubus Virtual Display in slot B1, built from the
/// profile: Mac OS 9.2.2 from a copy of the hard disk reaches the
/// Finder on the card at the start-up size, in the main window, and
/// there is no second window; the card has its 3D engine, and with the
/// engine's video on its picture is the main window's. Skipped without
/// the ROM or the disk.
#[test]
fn a_g3_without_onboard_video_starts_on_the_anubus_display() {
    use mac_devices::pci::{Card, PciCard};
    use mac_devices::voodoo2::reg;
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::model_profile(config::model_info("g3beige").expect("the G3"));
    let disk = config::resolve("disks/G3_9.2.2_Sparse_2047MB_ID0.hda");
    if !p.rom_path().is_file() || !disk.is_file() {
        mac_core::fixtures::skip("missing Beige G3 ROM or Mac OS 9.2.2 hard disk image");
        return;
    }
    // A copy: the image is used in place and a start writes to it.
    let dir_scratch = mac_core::fixtures::ScratchDir::new("anubus-g3-alone");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");
    p.ram_kb = 65536;
    p.scsi_hd = Some(copy.to_string_lossy().into_owned());
    p.slots.onboard_video = Some(false);
    p.slots.pci.insert("B1".into(), "anubus-gfx".into());
    p.slots.anubus_size = "1024x768".into();
    assert!(!crate::validate::blocked(&p));
    let (mut mac, _media, _) = build_machine(&p).expect("builds");
    fn card(mac: &mut Mac) -> &mut mac_devices::anubus_gfx::AnubusGfx {
        let Mac::G3(g3) = mac else {
            panic!("a G3");
        };
        match g3.g3.pci_card("B1") {
            Some(Card::Anubus(c)) => c,
            _ => panic!("the card"),
        }
    }
    {
        let Mac::G3(g3) = &mac else {
            panic!("a G3");
        };
        assert!(g3.g3.bus.ati.is_none(), "no on-board ATI");
    }
    assert!(card(&mut mac).engine().is_some(), "the 3D engine");
    let mut frames = 0;
    while !mac.finder_running() {
        assert!(frames < 12_000, "no desktop after {frames} frames");
        mac.step_frame();
        frames += 1;
    }
    assert!(!mac.has_second_screen(), "one card, one window");
    assert_eq!(mac.screen_size(), (1024, 768));
    assert!(card(&mut mac).driver.open, "the Mac OS opened the driver");
    // The engine's video on: its picture is the main window's.
    let c = card(&mut mac);
    c.function_mut(1).expect("the 3D function").write(0x40, 1);
    c.write(8, (reg::FBI_INIT0 * 4) as u32, 1, !0, &mut []);
    c.write(
        8,
        (reg::VIDEO_DIMENSIONS * 4) as u32,
        480 << 16 | 640,
        !0,
        &mut [],
    );
    mac.step_frame();
    assert_eq!(mac.screen_size(), (640, 480));
    card(&mut mac).write(8, (reg::FBI_INIT0 * 4) as u32, 0, !0, &mut []);
    mac.step_frame();
    assert_eq!(mac.screen_size(), (1024, 768));
    drop(mac);
    let _ = std::fs::remove_dir_all(dir);
}

/// A G4 without its AGP Rage 128 (`[slots] agp_video = false`) and a
/// Rage 128 PCI card in slot 4: the card is the only screen, Mac OS
/// 9.2.2 from its CD reaches the Finder on it in the main window, and
/// there is no second window. Skipped without the boot ROM, the CD or
/// the card's ROM.
#[test]
fn a_g4_without_agp_video_starts_on_its_pci_card() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    let cd = mac_core::fixtures::locate(config::resolve(
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ));
    if !p.rom_path().is_file() || !cd.is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM or Mac OS 9.2.2 CD image");
        return;
    }
    let dir = config::repo_root()
        .join("roms")
        .join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").expect("a card");
    if info.find_rom(&dir).is_none() {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
        return;
    }
    p.set_scsi_cd(3, Some(cd.to_string_lossy().into_owned()));
    p.slots.pci.insert("4".into(), "rage128-pci".into());
    p.slots.agp_video = false;
    let (mut mac, _media, _) = build_machine(&p).expect("builds");
    let Mac::G4(g4) = &mac else {
        panic!("a G4");
    };
    assert!(g4.g4.bus.rage.is_none(), "no AGP Rage 128");
    let mut frames = 0;
    while !mac.finder_running() {
        assert!(frames < 6000, "no desktop after {frames} frames");
        mac.step_frame();
        frames += 1;
    }
    assert_eq!(mac.second_screen(&mut Vec::new()), None, "no second window");
    let fb = mac.framebuffer();
    assert!(
        fb.width >= 640 && fb.height >= 480,
        "{}x{}",
        fb.width,
        fb.height
    );
}
