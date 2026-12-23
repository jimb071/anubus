//! Mac OS 9.2.2 installed on the Sawtooth's ATA disk, on the Rage 128:
//! the card's vertical-blank interrupt paces the system (each one taken
//! and acknowledged, 60 a second), the Monitors control panel offers the
//! attached monitor's modes (its EDID replaces the iMac's that Open
//! Firmware's driver makes up), the window is dragged (the 2D engine's XOR
//! outline and screen-to-screen blit), the guest switches between 1024x768,
//! 1280x1024 and 800x600 in thousands, millions and 256 colours with the
//! frame keeping up, and the Sound control panel plays an alert sound
//! through the Screamer. With the Radeon 7500 instead, ATI's extensions
//! get an AGP aperture and draw the Finder with the 2D engine.
//!
//! Needs the boot ROM (`G4_ROM`) and a disk with Mac OS 9.2.2 installed
//! (`G4_MACOS922_HD`, default `disks/G4_9.2.2_Sparse_2047MB_ID0.hda`,
//! sparse or raw); the test works on a copy in the temporary directory.
//! Control panels are opened by name (Apple menu > Control Panels, the
//! sixth item, opens the folder; the name is typed and Command-O opens
//! it), and the Monitors window is found on the screen, so the test works
//! whatever resolution the disk starts in. Skipped without the files and
//! in debug builds (about 25 billion instructions).

use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn path(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join(default))
}

fn frame(m: &ppc_g4::Sawtooth) -> (u32, u32, Vec<u32>) {
    m.bus
        .rage
        .as_ref()
        .expect("card")
        .frame_xrgb()
        .expect("the CRTC is on")
}

fn mode(m: &ppc_g4::Sawtooth) -> (u32, u32, u32) {
    let (w, h, bpp, _, _) = m.bus.rage.as_ref().and_then(|r| r.mode()).expect("mode");
    (w, h, bpp)
}

/// The menu bar's bottom rule (row 19) is drawn across the screen, under
/// its light grey background (row 2, above the text): a wrong pitch,
/// pixel format or palette breaks one or the other.
fn menu_bar(m: &ppc_g4::Sawtooth) -> bool {
    let (w, _, px) = frame(m);
    let row = |y: u32| &px[(y * w) as usize..((y + 1) * w) as usize];
    let light = |p: u32| (0..3).all(|k| (p >> (8 * k)) & 0xFF > 0xA0);
    row(19)
        .iter()
        .filter(|&&p| p & 0xFF_FFFF < 0x30_3030)
        .count()
        > (w as usize) * 95 / 100
        && row(2).iter().filter(|&&p| light(p)).count() > (w as usize) * 90 / 100
}

fn wait(m: &mut ppc_g4::Sawtooth, millions: u64) {
    m.run(millions * 1_000_000);
}

/// Apple menu > Control Panels (opens the folder), the panel's name typed
/// to select it, Command-O.
fn open_control_panel(m: &mut ppc_g4::Sawtooth, name: &str) {
    assert!(m.click_at(22, 9), "{:?}", m.pointer());
    wait(m, 30);
    assert!(m.click_at(95, 104));
    wait(m, 1_500);
    m.usb_type(name);
    wait(m, 300);
    command_key(m, 0x1F); // O
    wait(m, 1_500);
}

/// The longest run of indexes whose count is above `min`.
fn longest_run(counts: &[usize], min: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut start = None;
    for (i, &c) in counts.iter().chain(std::iter::once(&0)).enumerate() {
        match (c > min, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if best.is_none_or(|(a, b)| i - s > b - a + 1) {
                    best = Some((s, i - 1));
                }
                start = None;
            }
            _ => {}
        }
    }
    best
}

/// Where a window that appeared between two frames is: the longest run of
/// columns with many changed pixels, then within them the rows more than
/// half changed. (left, top, right, bottom), inclusive.
fn new_window(w: u32, h: u32, before: &[u32], after: &[u32]) -> (u32, u32, u32, u32) {
    let changed = |x: u32, y: u32| before[(y * w + x) as usize] != after[(y * w + x) as usize];
    let cols: Vec<usize> = (0..w)
        .map(|x| (0..h).filter(|&y| changed(x, y)).count())
        .collect();
    let (x0, x1) = longest_run(&cols, 150).expect("a new window");
    let rows: Vec<usize> = (0..h)
        .map(|y| (x0 as u32..=x1 as u32).filter(|&x| changed(x, y)).count())
        .collect();
    let (y0, y1) = longest_run(&rows, (x1 - x0) / 2).expect("a new window");
    (x0 as u32, y0 as u32, x1 as u32, y1 as u32)
}

/// Where the test puts the Monitors window (its top-left corner): inside
/// every mode it switches to.
const PANEL: (i32, i32) = (40, 60);
/// Within the Monitors window (from its top-left corner): a point on the
/// title bar, the depth list's lines, and the resolution list's first line
/// and line spacing. The list, for the emulated monitor (Recommended):
/// 640x480 at 60 Hz, 800x600 at 60 and 95, 1024x768 at 60, 1152x870 at 75,
/// 1280x1024 at 60; six lines, all shown.
const TITLE: (i32, i32) = (100, 9);
const DEPTH_256: (i32, i32) = (133, 126);
const DEPTH_THOUSANDS: (i32, i32) = (133, 139);
const DEPTH_MILLIONS: (i32, i32) = (133, 152);
const RES_X: i32 = 318;
const RES_FIRST: i32 = 162;
const RES_STEP: i32 = 13;

fn click_panel(m: &mut ppc_g4::Sawtooth, (x, y): (i32, i32)) {
    assert!(m.click_at(PANEL.0 + x, PANEL.1 + y), "{:?}", m.pointer());
}

fn click_resolution(m: &mut ppc_g4::Sawtooth, line: i32) {
    click_panel(m, (RES_X, RES_FIRST + RES_STEP * line));
}

#[test]
fn monitors_switches_the_rage_128_between_modes_and_depths() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = path("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom");
    let disk = path("G4_MACOS922_HD", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda");
    if !mac_core::fixtures::exists(&rom) || !mac_core::fixtures::exists(&disk) {
        return;
    }
    // A copy: starting the system writes to its disk.
    let dir = mac_core::fixtures::ScratchDir::new("g4hd");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");

    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&mac_core::fixtures::read(&rom).unwrap()));
    m.bus.attach_rage128_as(0x524C);
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    // The start-up; Return dismisses Disk First Aid's notice when the copy
    // was not shut down cleanly.
    wait(&mut m, 7_000);
    let mut tries = 0;
    while !menu_bar(&m) {
        assert!(tries < 12, "no desktop");
        m.usb_type("\r");
        wait(&mut m, 1_000);
        tries += 1;
    }
    wait(&mut m, 4_000);
    let start = mode(&m);
    eprintln!("the disk starts up at {start:?}");

    // The vertical blank: 60 a second of guest time (100 million
    // instructions a second here), each one taken by the driver's
    // interrupt handler through the OpenPIC and acknowledged; Ticks keeps
    // the same pace.
    // (Low memory cannot be read at an instant when the processor is in
    // the nanokernel's own address space: the read gives zeros then, and
    // a frame later it does not.)
    let ticks = |m: &mut ppc_g4::Sawtooth| loop {
        let t = m.read_logical(0x16A, 4);
        let t = u32::from_be_bytes([t[0], t[1], t[2], t[3]]);
        if t != 0 {
            return t;
        }
        wait(m, 1);
    };
    let r = m.bus.rage.as_ref().unwrap();
    let (f0, a0) = (r.frames, r.vblank_acks);
    let t0 = ticks(&mut m);
    wait(&mut m, 300);
    let r = m.bus.rage.as_ref().unwrap();
    let (frames, acks) = (r.frames - f0, r.vblank_acks - a0);
    let tick = ticks(&mut m) - t0;
    eprintln!("in 3 guest seconds: {frames} vertical blanks, {acks} acknowledged, {tick} ticks");
    assert!((175..=185).contains(&frames), "{frames} vertical blanks");
    assert!(acks * 100 >= frames * 95, "{acks} of {frames} acknowledged");
    assert!((170..=190).contains(&tick), "{tick} ticks");

    // The Mac OS carries the monitor's EDID, not the iMac's.
    let edid = m.bus.rage.as_ref().unwrap().ddc.image.clone();
    let imac = [
        0u8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x06, 0x10, 0x03, 0x9D,
    ];
    assert!(
        !m.bus.ram.windows(12).any(|w| w == imac),
        "an iMac EDID is left"
    );
    let copies = m
        .bus
        .ram
        .windows(128)
        .filter(|w| *w == &edid[..128])
        .count();
    assert!(copies >= 3, "{copies} copies of the monitor's EDID");

    // Monitors, found where it opens on the screen.
    let (w, h, before) = frame(&m);
    open_control_panel(&mut m, "Monitors");
    let (_, _, after) = frame(&m);
    let (x0, y0, x1, y1) = new_window(w, h, &before, &after);
    eprintln!("the Monitors window: ({x0}, {y0}) to ({x1}, {y1})");
    assert!(
        (480..=530).contains(&(x1 - x0)) && (240..=280).contains(&(y1 - y0)),
        "the Monitors window's size"
    );

    // Drag it by its title bar to where the clicks below are placed: the
    // engine draws the grey outline with XOR (twice, so it leaves nothing)
    // and moves the window with a blit.
    let (dx, dy) = (PANEL.0 - x0 as i32, PANEL.1 - y0 as i32);
    assert!(dx.abs() + dy.abs() > 100, "the window opened where it goes");
    let (sx, sy) = (x0 as i32 + TITLE.0, y0 as i32 + TITLE.1);
    assert!(m.drag(sx, sy, sx + dx, sy + dy));
    wait(&mut m, 600);
    let (_, _, moved) = frame(&m);
    let (mut same, mut total) = (0, 0);
    for y in y0 + 4..y1 - 4 {
        for x in x0 + 4..x1 - 4 {
            let (nx, ny) = ((x as i32 + dx) as u32, (y as i32 + dy) as u32);
            total += 1;
            same += usize::from(after[(y * w + x) as usize] == moved[(ny * w + nx) as usize]);
        }
    }
    assert!(
        same * 100 >= total * 97,
        "the moved window: {same} of {total} pixels"
    );

    // Thousands, then 1024x768: the CRTC follows, and so does the frame.
    click_panel(&mut m, DEPTH_THOUSANDS);
    wait(&mut m, 600);
    let (_, _, bpp) = mode(&m);
    assert!(bpp == 15 || bpp == 16, "thousands: {:?}", mode(&m));
    click_resolution(&mut m, 3);
    wait(&mut m, 1_500);
    assert_eq!(mode(&m), (1024, 768, bpp));
    let (fw, fh, _) = frame(&m);
    assert_eq!((fw, fh), (1024, 768));
    assert!(menu_bar(&m), "the menu bar spans the new width");

    // Millions, then 1280x1024.
    click_panel(&mut m, DEPTH_MILLIONS);
    wait(&mut m, 600);
    assert_eq!(mode(&m), (1024, 768, 32));
    click_resolution(&mut m, 5);
    wait(&mut m, 1_500);
    assert_eq!(mode(&m), (1280, 1024, 32));
    assert!(menu_bar(&m), "the menu bar at 1280x1024");

    // 256 colours (through the palette), then 800x600.
    click_panel(&mut m, DEPTH_256);
    wait(&mut m, 600);
    assert_eq!(mode(&m), (1280, 1024, 8));
    assert!(menu_bar(&m), "the menu bar in 256 colours");
    click_resolution(&mut m, 1);
    wait(&mut m, 1_500);
    assert_eq!(mode(&m), (800, 600, 8));
    assert!(menu_bar(&m), "the menu bar at 800x600");

    let r = m.bus.rage.as_ref().unwrap();
    assert!(
        r.engine_pixels > 1_000_000,
        "the engine drew {}",
        r.engine_pixels
    );
    // Every brush the driver sent is one the engine models (8x8 one-bit
    // patterns, solid, none); the patterns it used are printed.
    for ((brush, a, b), n) in &r.brushes {
        eprintln!("brush type {brush} pattern {a:08X} {b:08X}: {n} packets");
        assert!(matches!(brush, 0 | 1 | 13 | 15), "brush type {brush}");
    }
    for p in &r.cce_unknown {
        eprintln!("packet not drawn: {p:08X?}");
    }

    // Sound: the installed system programmed the codec once Disk First
    // Aid's notice was gone (the same sequence as from the CD), and the
    // Sound control panel plays an alert sound when another is chosen in
    // its list (the up arrow; the list has the keyboard).
    let codec = m.bus.keylargo.screamer.codec_writes;
    assert!(codec > 50, "codec commands: {codec}");
    open_control_panel(&mut m, "Sound");
    let mut pcm = Vec::new();
    m.bus.keylargo.screamer.drain(&mut pcm);
    pcm.clear();
    let before = (
        m.bus.keylargo.screamer.frames_played,
        m.bus.keylargo.sound_dma[0].descriptors,
    );
    m.key_event(0x3E, true); // up arrow
    wait(&mut m, 50);
    m.key_event(0x3E, false);
    for _ in 0..20 {
        wait(&mut m, 10);
        m.bus.keylargo.screamer.drain(&mut pcm);
    }
    let played = m.bus.keylargo.screamer.frames_played - before.0;
    let descriptors = m.bus.keylargo.sound_dma[0].descriptors - before.1;
    let peak = |c: usize| {
        pcm.chunks(2)
            .map(|f| f[c].unsigned_abs())
            .max()
            .unwrap_or(0)
    };
    eprintln!(
        "alert sound: {played} frames, {descriptors} descriptors, peaks {} {}",
        peak(0),
        peak(1)
    );
    assert!(played >= 5_000, "frames played: {played}");
    assert!(descriptors >= 20, "descriptors: {descriptors}");
    assert!(
        peak(0) > 2_000 && peak(1) > 2_000,
        "peaks {} {}",
        peak(0),
        peak(1)
    );
}

/// The built-in GMAC Ethernet with a host-only NAT: the installed system's
/// AppleTalk comes up on Ethernet (it is set to it), and Internet Explorer,
/// opened from the desktop's "Browse the Internet", gets a DHCP lease and
/// fetches a page from a server on the host (10.0.2.2) over TCP. Works at
/// whatever resolution the disk starts in (it clicks near the bottom-right
/// corner and types).
/// Special > Restart: the PMU's reset command restarts the machine, Open
/// Firmware starts the same disk again (its `boot-device` in the NVRAM)
/// and Mac OS 9.2.2 comes back to its desktop in the mode it left, with
/// the vertical blank's interrupt taken again through the OpenPIC (reset
/// with the machine, no edge carried over). The menu positions are the
/// Finder's at any resolution.
#[test]
fn mac_os_9_2_2_restarts_from_its_special_menu_to_the_same_desktop() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = path("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom");
    let disk = path("G4_MACOS922_HD", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda");
    if !mac_core::fixtures::exists(&rom) || !mac_core::fixtures::exists(&disk) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g4restart");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&mac_core::fixtures::read(&rom).unwrap()));
    m.bus.attach_rage128_as(0x524C);
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    let desktop = |m: &mut ppc_g4::Sawtooth| {
        let mut tries = 0;
        while !menu_bar(m) {
            assert!(tries < 20, "no desktop (restarts: {})", m.resets);
            m.usb_type("\r");
            wait(m, 1_000);
            tries += 1;
        }
        wait(m, 4_000);
    };
    wait(&mut m, 7_000);
    desktop(&mut m);
    let before = mode(&m);
    let resets = m.resets;
    assert!(m.click_at(245, 9), "Special: {:?}", m.pointer());
    wait(&mut m, 300);
    assert!(m.click_at(262, 119), "Restart: {:?}", m.pointer());
    let mut waited = 0;
    while m.resets == resets {
        assert!(waited < 10_000, "no restart");
        wait(&mut m, 250);
        waited += 250;
    }
    eprintln!("restarted {waited} M instructions after Restart");
    assert!(m.bus.keylargo.ata[0].drive(0).is_some(), "the disk");
    wait(&mut m, 7_000);
    desktop(&mut m);
    assert_eq!(mode(&m), before, "the mode it left");
    let acks = m.bus.rage.as_ref().unwrap().vblank_acks;
    wait(&mut m, 100);
    let acks = m.bus.rage.as_ref().unwrap().vblank_acks - acks;
    assert!(acks >= 50, "{acks} vertical blanks taken in a guest second");
}

#[test]
fn mac_os_9_2_2_fetches_a_page_from_the_host_over_ethernet() {
    use std::io::{Read, Write};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = path("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom");
    let disk = path("G4_MACOS922_HD", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda");
    if !mac_core::fixtures::exists(&rom) || !mac_core::fixtures::exists(&disk) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g4enet");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("a connection from the guest");
        s.set_read_timeout(Some(std::time::Duration::from_secs(30)))
            .unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 2048];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            match s.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
            }
        }
        let body = "<html><body><h1>Hello from the host</h1></body></html>";
        let reply = format!(
            "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let _ = s.write_all(reply.as_bytes());
        String::from_utf8_lossy(&got).into_owned()
    });

    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&mac_core::fixtures::read(&rom).unwrap()));
    m.bus.attach_rage128_as(0x524C);
    m.bus.attach_gmac();
    // The FireWire controller too, as the desktop builds the machine.
    m.bus.attach_firewire();
    let mut nat = mac_devices::slirp::Nat::new();
    nat.host_only = true;
    m.nat = Some(nat);
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    wait(&mut m, 7_000);
    let mut tries = 0;
    while !menu_bar(&m) {
        assert!(tries < 16, "no desktop");
        m.usb_type("\r");
        wait(&mut m, 1_000);
        tries += 1;
    }
    wait(&mut m, 3_000);
    let g = m.bus.gmac.as_ref().unwrap();
    eprintln!(
        "GMAC at the desktop: sent {} received {}",
        g.frames_sent, g.frames_received
    );
    assert!(g.frames_sent > 0, "AppleTalk on Ethernet sent nothing");

    // "Browse the Internet": select it by name on the desktop, Command-O.
    let (w, h, _) = mode(&m);
    assert!(m.click_at(w as i32 - 40, h as i32 - 20));
    wait(&mut m, 300);
    m.usb_type("Browse");
    wait(&mut m, 500);
    command_key(&mut m, 0x1F); // O
    wait(&mut m, 20_000);
    let stats = m.nat.as_ref().unwrap().stats.clone();
    eprintln!("after the browser started: {stats:?}");
    assert!(stats.dhcp_acks >= 1, "a DHCP lease: {stats:?}");
    // The start page fails (no outside network): dismiss the alert, then
    // Command-L and the host's address.
    m.usb_type("\r");
    wait(&mut m, 2_000);
    command_key(&mut m, 0x25); // L
    wait(&mut m, 500);
    m.usb_type(&format!("http://10.0.2.2:{port}/\r"));
    let mut done = false;
    for _ in 0..40 {
        wait(&mut m, 1_000);
        if server.is_finished() {
            done = true;
            break;
        }
    }
    let stats = m.nat.as_ref().unwrap().stats.clone();
    assert!(done, "the host's server got no request: {stats:?}");
    let request = server.join().unwrap();
    eprintln!("request: {request:?}");
    assert!(request.starts_with("GET / HTTP/1."), "{request:?}");
    wait(&mut m, 3_000);
    let stats = m.nat.as_ref().unwrap().stats.clone();
    assert!(stats.tcp_bytes_in > 50, "the page went back: {stats:?}");
    // The Mac OS's FireWire driver took the controller on the way: it
    // reset the bus after Open Firmware had, and left the interrupts on
    // (`IntMask`'s master enable) with nothing pending.
    let fw = m.bus.firewire.as_ref().unwrap();
    assert!(fw.resets >= 2, "{} bus resets", fw.resets);
    assert_eq!(fw.peek(0x088) >> 31, 1, "{:08X}", fw.peek(0x088));
    assert!(!fw.irq());
}

/// Press `key` (an ADB key code) with Command (0x37) held.
fn command_key(m: &mut ppc_g4::Sawtooth, key: u8) {
    m.key_event(0x37, true);
    wait(m, 50);
    m.key_event(key, true);
    wait(m, 50);
    m.key_event(key, false);
    wait(m, 50);
    m.key_event(0x37, false);
    wait(m, 50);
}

/// Mac OS 9.2.2 with ATI's extensions on the Radeon 7500: the
/// `uni-north-agp` driver sizes a GART from the card's
/// `AGP_Address_Block` and gives it to UniNorth, ATI's driver switches the
/// screen to millions of colours, and the Finder is drawn by the 2D engine
/// from indirect buffers (the menu bar light grey, not yellow: the
/// host-data pixels come byte-swapped by `DP_SRC_ENDIAN`).
#[test]
fn mac_os_9_2_2_draws_its_desktop_with_the_radeons_2d_engine() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = path("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom");
    let disk = path("G4_MACOS922_HD", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda");
    if !mac_core::fixtures::exists(&rom) || !mac_core::fixtures::exists(&disk) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g4radeon9");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    assert!(m.load_rom(&mac_core::fixtures::read(&rom).unwrap()));
    m.bus.attach_rage128_as(0x5157);
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    wait(&mut m, 7_000);
    let mut tries = 0;
    // The desktop in millions (Return dismisses a Disk First Aid notice).
    while !(menu_bar(&m) && mode(&m).2 == 32) {
        assert!(tries < 20, "no desktop in millions: mode {:?}", mode(&m));
        m.usb_type("\r");
        wait(&mut m, 1_000);
        tries += 1;
    }
    wait(&mut m, 2_000);
    assert!(menu_bar(&m), "the menu bar's colours");
    let host = m.bus.bridges[0]
        .function(ppc_g4::DEV_HOST, 0)
        .expect("the AGP bridge");
    assert_ne!(
        host.read(ppc_g4::agp::GART_BASE.into()),
        0,
        "a GART was set up"
    );
    assert_ne!(
        host.read(ppc_g4::agp::GART_CTRL.into()) & ppc_g4::agp::GART_ENABLE,
        0,
        "the GART is on"
    );
    let r = m.bus.rage.as_ref().expect("card");
    eprintln!(
        "desktop at {} M instructions: {} indirect-buffer dwords, type-3 packets {:X?}",
        m.cpu.instructions / 1_000_000,
        r.cp.ib_dwords,
        r.cce_ops
    );
    assert!(r.cp.ib_dwords > 0, "the command processor ran");
    assert!(r.cce_unknown.is_empty(), "refused: {:X?}", r.cce_unknown);
}
