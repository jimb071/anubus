//! The Power Macs: the Beige G3 (M06) and the G4 (M07) under Mac OS 9.2.2.

use super::*;

/// The app's picture of any machine (`00RRGGBB` words), as a PNG.
fn mac_shot(mac: &Mac, name: &str) -> (Vec<u32>, usize) {
    let fb = mac.framebuffer();
    let px: Vec<u32> = fb
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect();
    let (w, h) = mac.screen_size();
    png(name, w, h, &px);
    (px, w as usize)
}

fn g3(a: &mut App) -> &mut ppc_g3::BeigeG3 {
    match &mut a.mac {
        Mac::G3(m) => &mut m.g3,
        _ => panic!("not the G3"),
    }
}

/// Command and an ADB key on the G3's keyboard.
fn g3_command(a: &mut App, key: u8) {
    for (code, down) in [(0x37, true), (key, true), (key, false), (0x37, false)] {
        g3(a).key_event(code, down);
        for _ in 0..6 {
            a.mac.step_frame();
        }
    }
}

/// M06: the Beige G3 under Mac OS 9.2.2 from `matrix-06-g3-9.2.2`, on a
/// copy of its disk, through the app's builder (the DDC monitor, the
/// NAT): the chime; the Finder at 1024x768; Monitors to 256 colours,
/// 800x600 and millions; Internet Explorer fetching a page from a
/// server on the host through the NAT (host only); Special > Restart
/// to the same desktop; Special > Shut Down to Cuda's power-off.
#[test]
fn m06_beige_g3_mac_os_9_2_2_monitors_chime_web_page_restart_and_shut_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-06-g3-9.2.2.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let hd = config::resolve(p.scsi_hd.as_deref().expect("the disk"));
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m06");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let disk = tmp.join("G3_9.2.2.hda");
    mac_core::fixtures::copy(&hd, &disk).unwrap();
    p.scsi_hd = Some(disk.to_string_lossy().into_owned());
    p.name = format!("test-matrix-m06-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    let mut pcm = Vec::new();
    let mut at = 0;
    while !a.mac.finder_running() {
        a.mac.step_frame();
        if at < 1200 {
            a.mac.drain_audio(&mut pcm);
        }
        at += 1;
        assert!(at < 20_000, "no Finder");
    }
    for _ in 0..600 {
        a.mac.step_frame();
    }
    mac_shot(&a.mac, "m06-finder");
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    let clipped = pcm.iter().filter(|s| s.unsigned_abs() >= 32767).count();
    let left: Vec<i16> = pcm.iter().step_by(2).copied().collect();
    let blocks: Vec<(u16, usize)> = left
        .chunks(4410)
        .map(|c| {
            (
                c.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0),
                c.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count(),
            )
        })
        .filter(|b| b.0 > 0)
        .take(30)
        .collect();
    // 3. The start-up chime: a loud tone that fades over about two
    // seconds (a few samples at full scale).
    assert!(peak > 20_000, "no start-up chime: peak {peak}");
    assert!(
        blocks.len() >= 15 && blocks[..5].iter().all(|&(p, r)| p > 20_000 && r > 10),
        "not a tone: {blocks:?}"
    );
    assert!(
        blocks.last().unwrap().0 < blocks[0].0 / 4,
        "no fade: {blocks:?}"
    );
    assert!(clipped < 2000, "{clipped} samples at full scale");
    // 1. The Finder, at the DDC monitor's 1024x768 in thousands.
    assert_eq!(a.mac.screen_size(), (1024, 768));
    // 2. Monitors (Apple menu > Control Panels, its name typed,
    // Command-O): 256 colours, 800x600, millions.
    for _ in 0..1200 {
        a.mac.step_frame();
    }
    assert!(g3(&mut a).click_at(22, 9));
    for _ in 0..60 {
        a.mac.step_frame();
    }
    mac_shot(&a.mac, "m06-apple");
    assert!(g3(&mut a).click_at(95, 104));
    for _ in 0..1500 {
        a.mac.step_frame();
    }
    g3(&mut a).type_text("Monitors");
    for _ in 0..300 {
        a.mac.step_frame();
    }
    g3_command(&mut a, 0x1F);
    for _ in 0..1500 {
        a.mac.step_frame();
    }
    mac_shot(&a.mac, "m06-monitors");
    let ati_mode = |a: &mut App| g3(a).bus.ati.as_ref().and_then(|t| t.mode());
    assert_eq!(
        ati_mode(&mut a).map(|m| (m.0, m.1, m.2)),
        Some((1024, 768, 15))
    );
    assert!(g3(&mut a).click_at(373, 352));
    for _ in 0..600 {
        a.mac.step_frame();
    }
    mac_shot(&a.mac, "m06-256");
    assert_eq!(
        ati_mode(&mut a).map(|m| (m.0, m.1, m.2)),
        Some((1024, 768, 8)),
        "256 colours"
    );
    assert!(g3(&mut a).click_at(560, 401));
    for _ in 0..900 {
        a.mac.step_frame();
    }
    mac_shot(&a.mac, "m06-800");
    assert_eq!(
        ati_mode(&mut a).map(|m| (m.0, m.1, m.2)),
        Some((800, 600, 8)),
        "800x600"
    );
    assert!(g3(&mut a).click_at(380, 378));
    for _ in 0..600 {
        a.mac.step_frame();
    }
    assert_eq!(
        ati_mode(&mut a).map(|m| (m.0, m.1, m.2)),
        Some((800, 600, 32)),
        "millions"
    );
    // Close Monitors and the Control Panels folder (Command-W twice).
    g3_command(&mut a, 0x0D);
    for _ in 0..300 {
        a.mac.step_frame();
    }
    g3_command(&mut a, 0x0D);
    for _ in 0..300 {
        a.mac.step_frame();
    }
    // 4. A page from a server on the host, through the NAT (only to the
    // host: nothing leaves the machine); "Hello from the host" is
    // checked by eye in `matrix-m06-page.png`.
    web_page(&mut a, "m06");
    g3_command(&mut a, 0x0C); // Q
    for _ in 0..900 {
        a.mac.step_frame();
    }
    assert!(g3(&mut a).click_at(245, 9));
    for _ in 0..60 {
        a.mac.step_frame();
    }
    mac_shot(&a.mac, "m06-special");
    assert!(g3(&mut a).click_at(260, 119));
    let mut gone = 0;
    while a.mac.finder_running() {
        a.mac.step_frame();
        gone += 1;
        assert!(gone < 3000, "no restart");
    }
    let mut back = 0;
    while !a.mac.finder_running() {
        a.mac.step_frame();
        back += 1;
        assert!(back < 20_000, "no Finder after the restart");
    }
    for _ in 0..1500 {
        a.mac.step_frame();
    }
    mac_shot(&a.mac, "m06-restarted");
    assert_eq!(
        ati_mode(&mut a).map(|m| (m.0, m.1, m.2)),
        Some((800, 600, 32)),
        "kept"
    );
    assert!(g3(&mut a).click_at(245, 9));
    for _ in 0..60 {
        a.mac.step_frame();
    }
    assert!(g3(&mut a).click_at(270, 135));
    let mut off = 0;
    while !g3(&mut a).powered_off() && off < 3000 {
        a.mac.step_frame();
        off += 1;
    }
    assert!(g3(&mut a).powered_off(), "Cuda's power-off");
    eprintln!("M06: the Finder at frame {at}; Restart {gone} + {back} frames; off {off} frames after Shut Down");
    let _ = std::fs::remove_dir_all(&tmp);
}

fn sawtooth(a: &mut App) -> &mut ppc_g4::Sawtooth {
    match &mut a.mac {
        Mac::G4(m) => &mut m.g4,
        _ => panic!("not the G4"),
    }
}

fn frames(a: &mut App, n: u32) {
    for _ in 0..n {
        a.mac.step_frame();
    }
}

/// Command and an ADB key on the G4's keyboard (USB, by its ADB code).
fn g4_command(a: &mut App, key: u8) {
    for (code, down) in [(0x37, true), (key, true), (key, false), (0x37, false)] {
        sawtooth(a).key_event(code, down);
        frames(a, 6);
    }
}

/// On a Power Mac (G3 or G4) in the app: click at (x, y).
fn pc_click(a: &mut App, x: i32, y: i32) -> bool {
    match &mut a.mac {
        Mac::G3(m) => m.g3.click_at(x, y),
        Mac::G4(m) => m.g4.click_at(x, y),
        _ => panic!("not a Power Mac"),
    }
}

fn pc_type(a: &mut App, text: &str) {
    match &mut a.mac {
        Mac::G3(m) => m.g3.type_text(text),
        Mac::G4(m) => {
            m.g4.usb_type(text);
        }
        _ => panic!("not a Power Mac"),
    }
}

fn pc_command(a: &mut App, key: u8) {
    for (code, down) in [(0x37, true), (key, true), (key, false), (0x37, false)] {
        match &mut a.mac {
            Mac::G3(m) => m.g3.key_event(code, down),
            Mac::G4(m) => {
                m.g4.key_event(code, down);
            }
            _ => panic!("not a Power Mac"),
        }
        frames(a, 6);
    }
}

fn pc_nat(a: &mut App) -> &mut mac_devices::slirp::Nat {
    match &mut a.mac {
        Mac::G3(m) => m.g3.nat.as_mut(),
        Mac::G4(m) => m.g4.nat.as_mut(),
        _ => None,
    }
    .expect("the NAT")
}

/// Internet Explorer from the desktop's "Browse the Internet" (an empty
/// spot near the bottom right clicked, its name typed, Command-O): a
/// DHCP lease, then a page from a server on the host (10.0.2.2) over
/// TCP. The NAT reaches only the host. Leaves the browser open; the
/// page in `matrix-{tag}-page.png`.
fn web_page(a: &mut App, tag: &str) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("a connection from the guest");
        s.set_read_timeout(Some(std::time::Duration::from_secs(30)))
            .unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 2048];
        while !got.windows(4).any(|w| {
            w == b"\r
\r
"
        }) {
            match s.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
            }
        }
        let body = "<html><head><title>Matrix</title></head><body><h1>Hello from the host</h1></body></html>";
        let reply = format!(
            "HTTP/1.0 200 OK\r
Content-Type: text/html\r
Content-Length: {}\r
\r
{body}",
            body.len()
        );
        let _ = s.write_all(reply.as_bytes());
        String::from_utf8_lossy(&got).into_owned()
    });
    pc_nat(a).host_only = true;
    let (w, h) = a.mac.screen_size();
    assert!(pc_click(a, w as i32 - 40, h as i32 - 20));
    frames(a, 30);
    pc_type(a, "Browse");
    frames(a, 60);
    pc_command(a, 0x1F); // O
    frames(a, 1200);
    let stats = pc_nat(a).stats.clone();
    assert!(stats.dhcp_acks >= 1, "a DHCP lease: {stats:?}");
    // The start page fails (no outside network): dismiss the alert,
    // then the address (Command-L selects the field).
    pc_type(a, "\r");
    frames(a, 120);
    pc_command(a, 0x25); // L
    frames(a, 30);
    pc_type(a, &format!("http://10.0.2.2:{port}/\r"));
    let mut done = false;
    for _ in 0..40 {
        frames(a, 60);
        if server.is_finished() {
            done = true;
            break;
        }
    }
    frames(a, 300);
    mac_shot(&a.mac, &format!("{tag}-page"));
    let stats = pc_nat(a).stats.clone();
    assert!(done, "the host's server got no request: {stats:?}");
    let request = server.join().unwrap();
    assert!(request.starts_with("GET / HTTP/1."), "{request:?}");
    assert!(stats.tcp_bytes_in > 100, "the page went back: {stats:?}");
}

/// M07: the G4 under Mac OS 9.2.2 from `matrix-07-g4-9.2.2` (7400 at
/// 450 MHz, 256 MB, Rage 128), on a copy of its disk, through the app:
/// the Finder; Monitors to thousands, 256 colours, millions and
/// 1024x768; Special > Restart to the same desktop; a page from a
/// server on the host through the NAT; a state saved, the app and its
/// machine dropped, the profile built again and the state loaded: the
/// same picture, and the Mac runs on.
#[test]
fn m07_g4_mac_os_9_2_2_monitors_restart_web_page_and_state() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let path = config::resolve("configs/matrix/matrix-07-g4-9.2.2.toml");
    if !mac_core::fixtures::exists(&path) {
        return;
    }
    let mut p = config::load(&path).expect("the profile loads");
    let hd = config::resolve(p.scsi_hd.as_deref().expect("the disk"));
    if !mac_core::fixtures::exists(&hd) || !mac_core::fixtures::exists(p.rom_path()) {
        return;
    }
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("matrix-m07");
    let tmp = tmp_scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();
    let disk = tmp.join("G4_9.2.2.hda");
    mac_core::fixtures::copy(&hd, &disk).unwrap();
    p.scsi_hd = Some(disk.to_string_lossy().into_owned());
    p.name = format!("test-matrix-m07-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p.clone(), None, false, "software".into(), None);
    let mut at = 0;
    while !a.mac.finder_running() {
        a.mac.step_frame();
        at += 1;
        assert!(at < 20_000, "no Finder");
    }
    frames(&mut a, 1500);
    mac_shot(&a.mac, "m07-finder");
    let rage_mode = |a: &mut App| {
        sawtooth(a)
            .bus
            .rage
            .as_ref()
            .and_then(|r| r.mode())
            .map(|m| (m.0, m.1, m.2))
    };
    // 1. The Finder, in the mode the disk keeps (1280x1024, millions).
    assert_eq!(rage_mode(&mut a), Some((1280, 1024, 32)));
    // 2. Monitors (Apple menu > Control Panels, its name typed,
    // Command-O; it opens at (381, 393)): thousands, 256 colours,
    // millions, then 1024x768.
    assert!(sawtooth(&mut a).click_at(22, 9));
    frames(&mut a, 30);
    assert!(sawtooth(&mut a).click_at(95, 104));
    frames(&mut a, 1500);
    sawtooth(&mut a).usb_type("Monitors");
    frames(&mut a, 300);
    g4_command(&mut a, 0x1F);
    frames(&mut a, 1500);
    mac_shot(&a.mac, "m07-monitors");
    let mut seen = Vec::new();
    for (x, y) in [(515, 531), (501, 518), (510, 544), (690, 593)] {
        assert!(sawtooth(&mut a).click_at(x, y));
        frames(&mut a, 900);
        seen.push(rage_mode(&mut a));
    }
    mac_shot(&a.mac, "m07-1024");
    assert_eq!(
        seen,
        [
            Some((1280, 1024, 15)),
            Some((1280, 1024, 8)),
            Some((1280, 1024, 32)),
            Some((1024, 768, 32))
        ]
    );
    // 3. Special > Restart: the same desktop, in the mode it left, with
    // no Disk First Aid notice (`matrix-m07-restarted.png`).
    g4_command(&mut a, 0x0C); // Q: Monitors
    frames(&mut a, 600);
    assert!(sawtooth(&mut a).click_at(245, 9));
    frames(&mut a, 60);
    mac_shot(&a.mac, "m07-special");
    assert!(sawtooth(&mut a).click_at(260, 119));
    let mut gone = 0;
    while a.mac.finder_running() {
        a.mac.step_frame();
        gone += 1;
        assert!(gone < 3000, "no restart");
    }
    let mut back = 0;
    while !a.mac.finder_running() {
        a.mac.step_frame();
        back += 1;
        assert!(back < 20_000, "no Finder after the restart");
    }
    frames(&mut a, 1500);
    mac_shot(&a.mac, "m07-restarted");
    assert_eq!(rage_mode(&mut a), Some((1024, 768, 32)), "kept");
    // 4. A page from a server on the host.
    web_page(&mut a, "m07");
    // 5. Save a state, quit (the app and its machine go), start the
    // profile again and load it.
    let state = tmp.join("m07.state");
    a.write_state(&state);
    let saved = std::fs::metadata(&state).map(|m| m.len()).unwrap_or(0);
    assert!(saved > 256 << 20, "the state holds the 256 MB: {saved}");
    let before = mac_shot(&a.mac, "m07-saved").0;
    drop(a);
    let (mac, media, warn) = build_machine(&p).expect("builds again");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    frames(&mut a, 60);
    a.read_state(&state);
    frames(&mut a, 1);
    let loaded = mac_shot(&a.mac, "m07-loaded").0;
    assert!(loaded == before, "the picture saved is the one loaded");
    assert_eq!(rage_mode(&mut a), Some((1024, 768, 32)));
    frames(&mut a, 600);
    mac_shot(&a.mac, "m07-loaded-later");
    assert!(a.mac.finder_running(), "the loaded Mac runs on");
    assert!(a.mac.fault().is_none());
    eprintln!(
        "M07: the Finder at frame {at}; Restart {gone} + {back} frames; state {} MB",
        saved >> 20
    );
    drop(a);
    let _ = std::fs::remove_dir_all(&tmp);
}
