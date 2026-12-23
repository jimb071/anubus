//! Mac OS 9.2.2 installed on the ATA hard disk starts with its extensions
//! on, with virtual memory on (the installer's default) and off.
//!
//! Needs a Beige G3 ROM (`G3_ROM`, or `roms/PowerPC/*79D68D63*`) and a hard
//! disk image with Mac OS 9.2.2 installed from the CD onto a disk that
//! Drive Setup initialized (`G3_MACOS922_HD`, or
//! `disks/G3_9.2.2_Sparse_2047MB_ID0.hda`; a sparse or a raw image). The
//! tests work on a copy in the temporary directory. Skipped without the
//! files and in debug builds.
//!
//! Both starts used to fail. With virtual memory on, "Welcome to Mac OS"
//! ended in a bus error: the drive model finished every command on the
//! spot, the pager's bookkeeping of its page-ins went wrong, and a later
//! page fault was refused. With it off, the start-up stopped at the first
//! extension: the kernel writes a negative count to the decrementer when a
//! timer is already due, and the interrupt that a real processor raises at
//! once never came.

use mac_devices::pci::Card;
use ppc_g3::BeigeG3;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn find_rom() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("G3_ROM") {
        return Some(PathBuf::from(p));
    }
    std::fs::read_dir(root().join("roms/PowerPC"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains("79D68D63"))
}

fn find_disk() -> Option<PathBuf> {
    let p = std::env::var_os("G3_MACOS922_HD")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("disks/G3_9.2.2_Sparse_2047MB_ID0.hda"));
    p.is_file().then_some(p)
}

/// The files, or `None` with a message: the ROM, a copy of the disk and
/// the folder the copy is in, which is removed when dropped (keep it until
/// the machine is gone).
fn assets(test: &str) -> Option<(Vec<u8>, PathBuf, mac_core::fixtures::ScratchDir)> {
    let (Some(rom), Some(disk)) = (find_rom(), find_disk()) else {
        mac_core::fixtures::skip(
            "missing Beige G3 ROM or Mac OS 9.2.2 hard disk image (G3_ROM, G3_MACOS922_HD)",
        );
        return None;
    };
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    // A copy: starting the system writes to its disk.
    let dir = mac_core::fixtures::ScratchDir::new(&format!("g3hd-{test}"));
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(disk, &copy).expect("copy the disk image");
    mark_clean(&copy);
    Some((mac_core::fixtures::read(rom).expect("read ROM"), copy, dir))
}

/// What a clean Special > Shut Down leaves on the copy's volume: Mac OS 9
/// creates an invisible file `Shutdown Check` at the root of the start-up
/// volume when it starts and deletes it when it shuts down; if the file is
/// there at the next start, the system runs Disk First Aid, whose dialog
/// waits two minutes on this emulator (see docs/ppc-g3.md). An image left by
/// closing the emulator with the system running has it. This removes the
/// file's catalog records and sets the volume's cleanly-unmounted bit.
fn mark_clean(path: &std::path::Path) {
    let mut disk = Image::open(path);
    // The Apple_HFS partition and the HFS+ volume inside its HFS wrapper.
    let Some(part) = (1..64u64).find_map(|n| {
        let e = disk.read(n * 512, 512);
        (&e[0..2] == b"PM" && e[48..80].starts_with(b"Apple_HFS\0"))
            .then(|| u64::from(be32(&e, 8)) * 512)
    }) else {
        return;
    };
    let mdb = disk.read(part + 1024, 512);
    let volume = if &mdb[0..2] == b"BD" && &mdb[0x7C..0x7E] == b"H+" {
        part + u64::from(be16(&mdb, 0x1C)) * 512
            + u64::from(be16(&mdb, 0x7E)) * u64::from(be32(&mdb, 0x14))
    } else {
        part
    };
    let mut vh = disk.read(volume + 1024, 512);
    if &vh[0..2] != b"H+" {
        return;
    }
    let block = u64::from(be32(&vh, 0x28));
    // The catalog file's extents (the eight in the volume header).
    let extents: Vec<(u64, u64)> = (0..8)
        .map(|i| {
            let o = 0x110 + 16 + 8 * i;
            (u64::from(be32(&vh, o)), u64::from(be32(&vh, o + 4)))
        })
        .filter(|e| e.1 > 0)
        .collect();
    let at = |offset: u64| -> u64 {
        let mut skip = offset;
        for (start, count) in &extents {
            if skip < count * block {
                return volume + start * block + skip;
            }
            skip -= count * block;
        }
        panic!("catalog offset {offset:#x} beyond its extents");
    };
    let header = disk.read(at(0), 512);
    let node_size = usize::from(be16(&header, 32));
    let nodes = be32(&header, 36);
    let leaves: Vec<(u64, Vec<u8>)> = (1..nodes)
        .map(|n| {
            let off = at(u64::from(n) * node_size as u64);
            (off, disk.read(off, node_size))
        })
        .filter(|(_, node)| node[8] == 0xFF)
        .collect();
    let name: Vec<u8> = "Shutdown Check"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let rec = |node: &[u8], k: usize| usize::from(be16(node, node_size - 2 - 2 * k));
    // The file's record: key (parent 2, "Shutdown Check").
    let find = |want: &dyn Fn(&[u8], usize) -> bool| {
        leaves.iter().enumerate().find_map(|(i, (_, node))| {
            (0..usize::from(be16(node, 10)))
                .find(|&k| want(node, rec(node, k)))
                .map(|k| (i, k))
        })
    };
    let Some((i, k)) = find(&|node, r| {
        let len = usize::from(be16(node, r + 6));
        be32(node, r + 2) == 2 && node[r + 8..r + 8 + 2 * len] == name[..]
    }) else {
        // Shut down cleanly: nothing to do.
        return;
    };
    let node = &leaves[i].1;
    let r = rec(node, k);
    let body = r + 2 + usize::from(be16(node, r));
    let file_id = be32(node, body + 8);
    let has_thread = be16(node, body + 2) & 2 != 0;
    let mut doomed = vec![(i, k)];
    if has_thread {
        if let Some(t) = find(&|node, r| be32(node, r + 2) == file_id && be16(node, r + 6) == 0) {
            doomed.push(t);
        }
    }
    // The root folder's record (folder ID 2): its valence goes down by one.
    let root = find(&|node, r| {
        let body = r + 2 + usize::from(be16(node, r));
        be16(node, body) == 1 && be32(node, body + 8) == 2
    });
    let mut leaves = leaves;
    if let Some((i, k)) = root {
        let node = &mut leaves[i].1;
        let r = rec(node, k);
        let body = r + 2 + usize::from(be16(node, r));
        let valence = be32(node, body + 4) - 1;
        node[body + 4..body + 8].copy_from_slice(&valence.to_be_bytes());
    }
    // Delete the records, the higher index first within a node.
    doomed.sort_by(|a, b| b.cmp(a));
    for &(i, k) in &doomed {
        let node = &mut leaves[i].1;
        let count = usize::from(be16(node, 10));
        let (start, end) = (rec(node, k), rec(node, k + 1));
        let free = rec(node, count);
        node.copy_within(end..free, start);
        for j in k + 1..=count {
            let v = rec(node, j) - (end - start);
            let o = node_size - 2 - 2 * (j - 1);
            node[o..o + 2].copy_from_slice(&(v as u16).to_be_bytes());
        }
        let o = node_size - 2 - 2 * count;
        node[o..o + 2].fill(0);
        node[10..12].copy_from_slice(&((count - 1) as u16).to_be_bytes());
    }
    let touched: std::collections::BTreeSet<usize> = doomed
        .iter()
        .map(|d| d.0)
        .chain(root.map(|r| r.0))
        .collect();
    for i in touched {
        let (off, node) = &leaves[i];
        disk.write(*off, node);
    }
    let mut header = disk.read(at(0), 512);
    let count = be32(&header, 20) - doomed.len() as u32;
    header[20..24].copy_from_slice(&count.to_be_bytes());
    disk.write(at(0), &header);
    let files = be32(&vh, 0x20) - 1;
    vh[0x20..0x24].copy_from_slice(&files.to_be_bytes());
    let attr = be32(&vh, 4) | 0x100;
    vh[4..8].copy_from_slice(&attr.to_be_bytes());
    disk.write(volume + 1024, &vh);
    disk.close();
}

fn be16(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}

fn be32(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// A disk image file, sparse or raw, for `mark_clean`.
enum Image {
    Sparse(mac_core::sparse::SparseImage),
    Raw(PathBuf, Vec<u8>),
}

impl Image {
    fn open(path: &std::path::Path) -> Image {
        match mac_core::sparse::SparseImage::open(path) {
            Ok(s) => Image::Sparse(s),
            Err(_) => Image::Raw(
                path.into(),
                mac_core::fixtures::read(path).expect("read the disk"),
            ),
        }
    }
    fn read(&self, off: u64, len: usize) -> Vec<u8> {
        let mut b = vec![0; len];
        match self {
            Image::Sparse(s) => s.read_at(off, &mut b).expect("read"),
            Image::Raw(_, r) => b.copy_from_slice(&r[off as usize..off as usize + len]),
        }
        b
    }
    fn write(&mut self, off: u64, data: &[u8]) {
        match self {
            Image::Sparse(s) => s.write_at(off, data).expect("write"),
            Image::Raw(_, r) => r[off as usize..off as usize + data.len()].copy_from_slice(data),
        }
    }
    fn close(self) {
        match self {
            Image::Sparse(mut s) => s.flush().expect("flush"),
            Image::Raw(path, r) => std::fs::write(path, r).expect("write the disk"),
        }
    }
}

/// A machine with the disk (sparse images in place, others in memory).
fn machine(rom: &[u8], disk: &PathBuf) -> BeigeG3 {
    let mut m = BeigeG3::new(64);
    assert!(m.load_rom(rom));
    match mac_core::sparse::SparseImage::open(disk) {
        Ok(image) => m.bus.attach_sparse_disk(0, 0, image),
        Err(_) => m
            .bus
            .attach_disk(0, 0, mac_core::fixtures::read(disk).expect("read the disk")),
    }
    m.bus.mips = 100;
    m.cpu.fault_log = Some(Default::default());
    // A monitor without DDC: the installation keeps the screen size it was
    // set to (a DDC monitor is new to it, and 9.2.2 would switch to
    // 1600x1200 and leave the Control Strip where it was).
    m.bus.ati.as_mut().unwrap().ddc.image.clear();
    m
}

/// What a start-up came to.
struct Outcome {
    frames: u32,
    /// Data faults on addresses above the machine's RAM: only the pager's
    /// logical memory is there.
    faults_above_ram: u64,
    /// The system error box is up (a white box with a black frame across
    /// the top third of a screen that is otherwise the start-up picture).
    px: Vec<u32>,
    /// The screen's size (the guest's own setting on the disk: the
    /// installation has been used at 640x480 and at 1024x768).
    size: (usize, usize),
    /// The line 4 pixels above the Control Strip's bottom edge (it stays
    /// where it was when the screen grows: 476 after a change from 640x480
    /// to 1024x768).
    strip_y: usize,
    /// The Control Strip was seen (its user can hide it or take it away).
    strip_seen: bool,
}

/// Run until the Finder's desktop is up (the pointer is on, the menu bar
/// is light), with the extensions running when `extensions` (the Control
/// Strip is on the bottom line, or the sound component has programmed the
/// codec: the installation's user may hide the strip), or for `limit`
/// frames.
fn start(m: &mut BeigeG3, limit: u32, extensions: bool) -> Outcome {
    let ram = m.bus.ram.len() as u32;
    let mut out = Outcome {
        frames: 0,
        faults_above_ram: 0,
        px: Vec::new(),
        size: (0, 0),
        strip_y: 0,
        strip_seen: false,
    };
    let mut up = 0;
    while out.frames < limit && up < 5 {
        for _ in 0..60 {
            m.step_frame();
            if let Some(log) = m.cpu.fault_log.as_mut() {
                out.faults_above_ram += log
                    .drain(..)
                    .filter(|e| e[0] == 0x300 && e[2] >= ram && e[2] < 0x1000_0000)
                    .count() as u64;
            }
        }
        out.frames += 60;
        let ati = m.bus.ati.as_ref().unwrap();
        let cursor = ati.reg32(ppc_g3::ati::reg::GEN_TEST_CNTL) & 0x80 != 0;
        if !cursor {
            continue;
        }
        let Some((w, h)) = ati.render_xrgb(&mut out.px) else {
            continue;
        };
        if w < 640 || h < 480 {
            continue;
        }
        out.size = (w, h);
        let light = |y: usize, x0: usize, x1: usize| {
            (x0..x1)
                .filter(|x| out.px[y * w + x] & 0xFF >= 0xC0)
                .count()
        };
        let menu_bar = light(10, 0, w) > w * 5 / 8;
        let strip_y = (h / 2..h).rev().find(|&y| light(y, 2, 400) > 250);
        out.strip_y = strip_y.unwrap_or(h - 4);
        let control_strip = strip_y.is_some();
        out.strip_seen = control_strip;
        let loaded = control_strip || m.bus.screamer.codec_writes > 50;
        // The desktop stays up for five seconds: not a start-up screen.
        up = if menu_bar && (loaded || !extensions) {
            up + 1
        } else {
            0
        };
    }
    out
}

fn desktop(o: &Outcome) -> bool {
    let w = o.size.0;
    w != 0 && (0..w).filter(|x| o.px[10 * w + x] & 0xFF >= 0xC0).count() > w * 5 / 8
}

/// Virtual memory on, as installed: the pager serves page faults above
/// the 64 MB of RAM and the system comes up with its extensions (the
/// Control Strip, the sound component, the ATI accelerator drawing).
#[test]
fn mac_os_9_2_2_starts_from_the_hard_disk_with_virtual_memory_on() {
    let Some((rom, disk, _scratch)) = assets("vm-on") else {
        return;
    };
    let mut m = machine(&rom, &disk);
    // The clock: 2026-12-01 12:00:00 (seconds since 1904).
    const NOON: u32 = 3_847_867_200;
    m.bus.cuda.seconds = NOON;
    let o = start(&mut m, 9000, true);
    eprintln!(
        "virtual memory on: desktop after {} frames, {} faults above RAM, {} engine draws",
        o.frames,
        o.faults_above_ram,
        m.bus.ati.as_ref().unwrap().engine_draws
    );
    shot(&m);
    assert!(desktop(&o), "no desktop after {} frames", o.frames);
    assert!(o.frames < 9000, "the extensions never came up");
    assert!(
        o.faults_above_ram > 50,
        "virtual memory is on: {} page faults above RAM",
        o.faults_above_ram
    );
    // Extensions are on: the sound component has programmed the codec and
    // the accelerator draws through the engine.
    assert!(m.bus.screamer.codec_writes > 50);
    assert!(m.bus.ati.as_ref().unwrap().engine_draws > 1000);
    // The Mac OS keeps `Time` ($20C) from Cuda's one-second packets: it
    // is the clock Cuda was started with plus the time that has passed.
    let time = u32::from_be_bytes(m.bus.ram[0x20C..0x210].try_into().unwrap());
    let elapsed = u64::from(o.frames) / 60;
    eprintln!(
        "Time {time} (Cuda {}, {} one-second packets)",
        m.bus.cuda.seconds, m.bus.cuda.tick_packets
    );
    assert!(m.bus.cuda.tick_packets > elapsed / 2);
    assert!(m.bus.cuda.seconds.abs_diff(time) <= 2);
    let expect = NOON + elapsed as u32;
    assert!(
        (expect - 5..=expect + 5).contains(&time),
        "{time} after {elapsed} s"
    );
    if o.strip_seen {
        alert_sound(&mut m, o.strip_y as i32 + 4);
    } else {
        eprintln!("no Control Strip on this installation's desktop: alert sound not played");
    }
    drop(m);
}

/// The `'awgc'` output component is bound (the codec is programmed for
/// 44,100 Hz with an output unmuted) and an alert sound goes out through
/// the DAVBus cell and DBDMA channel 8: the Control Strip's volume slider
/// is moved, and the Mac OS plays the alert sound at the new volume.
fn alert_sound(m: &mut BeigeG3, strip_bottom: i32) {
    let wait = |m: &mut BeigeG3, n: u32| {
        for _ in 0..n {
            m.step_frame();
        }
    };
    wait(m, 600);
    let s = &m.bus.screamer;
    assert_eq!(s.rate(), 44_100);
    let gain = s.gain();
    assert!(gain[0] > 0 && gain[1] > 0, "not muted: {gain:?}");
    let before = (s.frames_played, m.bus.sound_dma[0].descriptors);
    let mut pcm = Vec::new();
    m.drain_audio(&mut pcm);
    pcm.clear();
    let (x, y) = (VOLUME_X, strip_bottom - 13);
    assert!(m.point_at(x, y, 1200), "{:?}", m.pointer());
    m.mouse_button(true);
    wait(m, 40);
    assert!(m.point_at(x, y - 42, 1200));
    wait(m, 20);
    m.mouse_button(false);
    for _ in 0..180 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    shot(m);
    let s = &m.bus.screamer;
    let played = s.frames_played - before.0;
    let descriptors = m.bus.sound_dma[0].descriptors - before.1;
    let peak = pcm.iter().map(|v| i32::from(*v).abs()).max().unwrap_or(0);
    eprintln!("alert sound: {played} frames, {descriptors} descriptors, peak {peak}");
    assert!(played >= 6_000, "frames played: {played}");
    assert!(descriptors >= 150, "descriptors: {descriptors}");
    assert!(!m.bus.sound_dma[0].running(), "the channel was stopped");
    assert!(peak > 2_000, "peak {peak}");
}

/// `G3_SHOT=file.ppm` writes the screen (for finding one's way).
fn shot(m: &BeigeG3) {
    let Ok(path) = std::env::var("G3_SHOT") else {
        return;
    };
    let mut px = Vec::new();
    if let Some((w, h)) = m.bus.ati.as_ref().unwrap().render_xrgb(&mut px) {
        let mut out = format!(
            "P6 {w} {h} 255
"
        )
        .into_bytes();
        for p in &px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        let _ = std::fs::write(path, out);
    }
}

/// The Control Strip's volume module on this installation's desktop (the
/// strip lies along the left edge, at the bottom of a 640x480 screen).
const VOLUME_X: i32 = 316;

/// Virtual memory off: the test switches it off itself (a start with
/// Shift held, the Memory control panel), then starts the system again
/// with extensions on. The kernel's timers have to fire.
#[test]
fn mac_os_9_2_2_starts_from_the_hard_disk_with_virtual_memory_off() {
    let Some((rom, disk, _scratch)) = assets("vm-off") else {
        return;
    };
    // Extensions off (Shift held from power-on): no pager, no Control
    // Strip. Release the key at the desktop.
    let mut m = machine(&rom, &disk);
    m.hold_keys(&[0x38]);
    let o = start(&mut m, 9000, false);
    assert!(desktop(&o), "no desktop with extensions off");
    assert_eq!(o.faults_above_ram, 0, "Shift switches virtual memory off");
    m.release_keys(&[0x38]);
    let wait = |m: &mut BeigeG3, n: u32| {
        for _ in 0..n {
            m.step_frame();
        }
    };
    let key = |m: &mut BeigeG3, code: u8| {
        m.key_event(code, true);
        wait(m, 6);
        m.key_event(code, false);
        wait(m, 6);
    };
    let command = |m: &mut BeigeG3, code: u8| {
        m.key_event(0x37, true);
        key(m, code);
        m.key_event(0x37, false);
        wait(m, 6);
    };
    wait(&mut m, 300);
    // Apple menu > Control Panels (the folder opens: no submenus without
    // extensions); type "mem" to select Memory; Command-O; the Off button
    // of Virtual Memory; Command-W.
    assert!(m.point_at(22, 9, 1200));
    m.mouse_button(true);
    wait(&mut m, 60);
    assert!(m.point_at(90, 104, 1200));
    wait(&mut m, 20);
    m.mouse_button(false);
    wait(&mut m, 400);
    for code in [0x2E, 0x0E, 0x2E] {
        key(&mut m, code);
    }
    wait(&mut m, 90);
    command(&mut m, 0x1F);
    wait(&mut m, 500);
    assert!(m.click_at(151, 210), "{:?}", m.pointer());
    wait(&mut m, 120);
    command(&mut m, 0x0D);
    wait(&mut m, 300);
    drop(m);

    // The same disk, a new machine, no keys: extensions on.
    let mut m = machine(&rom, &disk);
    let o = start(&mut m, 9000, true);
    eprintln!(
        "virtual memory off: desktop after {} frames, {} faults above RAM",
        o.frames, o.faults_above_ram
    );
    assert!(desktop(&o), "no desktop after {} frames", o.frames);
    assert!(
        o.frames < 9000,
        "the extensions never came up (a start-up that stalls)"
    );
    assert_eq!(o.faults_above_ram, 0, "virtual memory is off");
    assert!(m.bus.screamer.codec_writes > 50);
    drop(m);
}

/// Built-in Ethernet on Mac OS 9.2.2 through the user-mode NAT: Internet
/// Explorer starts, Open Transport loads TCP/IP, the DHCP server gives the
/// guest 10.0.2.15, and a page typed into the address bar,
/// `http://10.0.2.2:<port>/`, comes from an HTTP server on the host's
/// loopback interface. The NAT is host-only: nothing leaves this computer.
#[test]
fn mac_os_9_2_2_fetches_a_page_from_the_host_over_ethernet() {
    use std::io::{Read, Write};
    let Some((rom, disk, _scratch)) = assets("enet") else {
        return;
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        listener.set_nonblocking(false).unwrap();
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
        let body = "<html><head><title>Hello</title></head><body><h1>Hello from the host</h1></body></html>";
        let reply = format!(
            "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let _ = s.write_all(reply.as_bytes());
        String::from_utf8_lossy(&got).into_owned()
    });
    let mut m = machine(&rom, &disk);
    let mut nat = mac_devices::slirp::Nat::new();
    nat.host_only = true;
    m.nat = Some(nat);
    let o = start(&mut m, 9000, true);
    assert!(desktop(&o), "no desktop after {} frames", o.frames);
    let wait = |m: &mut BeigeG3, n: u32| {
        for _ in 0..n {
            m.step_frame();
        }
    };
    wait(&mut m, 300);
    // Open "Browse the Internet" wherever it is on the desktop: click an
    // empty spot near the bottom right corner (the Finder's desktop is
    // active), select the icon by typing its name, Command-O.
    let (w, h) = (o.size.0 as i32, o.size.1 as i32);
    assert!(m.click_at(w - 40, h - 20), "{:?}", m.pointer());
    wait(&mut m, 30);
    m.type_text("Browse");
    wait(&mut m, 60);
    command_key(&mut m, 0x1F); // O
                               // TCP/IP loads (DHCP) and the start page fails (no outside network):
                               // dismiss the alert, then type the address.
    wait(&mut m, 1200);
    let stats = m.nat.as_ref().unwrap().stats.clone();
    eprintln!("after the browser started: {stats:?}");
    assert!(stats.dhcp_acks >= 1, "a DHCP lease: {stats:?}");
    m.type_text("\r");
    wait(&mut m, 120);
    // The address field: Command-L selects it.
    command_key(&mut m, 0x25); // L
    wait(&mut m, 30);
    m.type_text(&format!("http://10.0.2.2:{port}/\r"));
    let mut done = false;
    for _ in 0..40 {
        wait(&mut m, 60);
        if server.is_finished() {
            done = true;
            break;
        }
    }
    let stats = m.nat.as_ref().unwrap().stats.clone();
    eprintln!("after the page: {stats:?}");
    assert!(done, "the host's server got no request: {stats:?}");
    let request = server.join().unwrap();
    eprintln!("request: {request:?}");
    assert!(request.starts_with("GET / HTTP/1."), "{request:?}");
    assert!(
        request.contains("Mozilla"),
        "a browser's request: {request:?}"
    );
    wait(&mut m, 300);
    shot(&m);
    let stats = m.nat.as_ref().unwrap().stats.clone();
    assert!(stats.tcp_bytes_in > 100, "the page went back: {stats:?}");
    drop(m);
}

/// Press `key` (an ADB key code) with Command held.
fn command_key(m: &mut BeigeG3, key: u8) {
    let wait = |m: &mut BeigeG3, n: u32| {
        for _ in 0..n {
            m.step_frame();
        }
    };
    m.key_event(0x37, true);
    wait(m, 6);
    m.key_event(key, true);
    wait(m, 6);
    m.key_event(key, false);
    wait(m, 6);
    m.key_event(0x37, false);
    wait(m, 6);
}

/// `G3_CARD_SHOT=file.ppm` writes the PCI Rage 128's screen.
fn card_shot(m: &mut BeigeG3, slot: &str) {
    let Ok(path) = std::env::var("G3_CARD_SHOT") else {
        return;
    };
    let Some(Card::Rage128(r)) = m.pci_card(slot) else {
        return;
    };
    if let Some((w, h, px)) = r.picture() {
        let mut out = format!(
            "P6 {w} {h} 255
"
        )
        .into_bytes();
        for p in &px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        let _ = std::fs::write(path, out);
    }
}

/// The PCI Rage 128's mode as (width, height, pixel clock in kHz) from
/// the 29.5 MHz reference.
fn card_mode(m: &mut BeigeG3) -> Option<(u32, u32, u32)> {
    let Some(Card::Rage128(r)) = m.pci_card("B1") else {
        return None;
    };
    let (w, h, ..) = r.chip.mode()?;
    Some((w, h, r.chip.pixel_clock(29_500)?))
}

/// Where the pointer is on the desktop of two screens: the on-board one
/// (1024x768) and the PCI Rage 128's to its right, top-aligned (where
/// the Mac OS puts a screen it has not seen; Monitors' Arrange shows it).
/// On the card the on-board chip's cursor is parked off its screen and
/// the card's hardware cursor shows the pointer.
fn pointer_on_two_screens(m: &mut BeigeG3) -> Option<(i32, i32)> {
    if let Some(p) = m.pointer().filter(|p| p.0 < 2047) {
        return Some(p);
    }
    let Some(Card::Rage128(r)) = m.pci_card("B1") else {
        return None;
    };
    let posn = r.chip.reg(mac_devices::rage128::reg::CUR_HORZ_VERT_POSN);
    let off = r.chip.reg(mac_devices::rage128::reg::CUR_HORZ_VERT_OFF);
    Some((
        1024 + (posn >> 16 & 0x7FF) as i32 - (off >> 16 & 0x3F) as i32,
        (posn & 0xFFF) as i32 - (off & 0x3F) as i32,
    ))
}

/// `BeigeG3::point_at` across both screens.
fn point_on_two_screens(m: &mut BeigeG3, x: i32, y: i32) -> bool {
    let mut near = 0;
    for _ in 0..1200 {
        let Some((cx, cy)) = pointer_on_two_screens(m) else {
            m.step_frame();
            continue;
        };
        let (dx, dy) = (x - cx, y - cy);
        if dx == 0 && dy == 0 {
            return true;
        }
        if dx.abs() <= 1 && dy.abs() <= 1 {
            near += 1;
            if near > 8 {
                return true;
            }
        }
        let step = |d: i32| {
            if d.abs() > 24 {
                d.signum() * 6
            } else {
                d.signum()
            }
        };
        m.mouse_move(step(dx), step(dy));
        m.step_frame();
        m.step_frame();
    }
    false
}

/// ATI's PCI Rage 128 for the Mac (`ATY,Rage128y`) in slot B1 beside the
/// on-board ATI: Open Firmware leaves the card alone on this machine, and
/// the driver from the Extensions folder (ATI Driver Update) starts it
/// cold. It finds the monitor with the DAC's load comparator, reads the
/// EDID on the card's own DDC pins (the whole block: see
/// `mac_devices::ddc::Eeprom::header_restart`), programs the monitor's
/// largest 4:3 mode, 1600x1200 at 60 Hz, extends the desktop onto the
/// card and draws there with the engine through indirect buffers.
/// Monitors then switches the card's mode from its list, which holds the
/// monitor's eight modes.
#[test]
fn mac_os_9_2_2_drives_a_pci_rage_128_and_switches_its_modes() {
    let Some((rom, disk, _scratch)) = assets("pci-rage128") else {
        return;
    };
    let dir = root().join("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = Card::info("rage128-pci").expect("a card");
    let Some((_, card_rom)) = info.find_rom(&dir) else {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
        return;
    };
    let mut m = machine(&rom, &disk);
    let card = Card::by_name("rage128-pci").expect("the card");
    assert!(m.insert_pci_card_with_rom("B1", card, Some(card_rom)));
    let o = start(&mut m, 9000, true);
    assert!(desktop(&o), "no desktop after {} frames", o.frames);
    let wait = |m: &mut BeigeG3, n: u32| {
        for _ in 0..n {
            m.step_frame();
        }
    };
    // (Until the Finder settles the Apple menu does not open.)
    wait(&mut m, 2000);
    {
        let Some(Card::Rage128(r)) = m.pci_card("B1") else {
            panic!("no card in B1");
        };
        eprintln!(
            "PCI Rage 128: {} writes, {} indirect buffers, {} pixels by the engine, mode {:?}",
            r.writes,
            r.chip.indirect_buffers,
            r.chip.engine_pixels,
            r.chip.mode()
        );
        assert!(r.writes > 1000, "the driver never programmed the card");
        assert!(r.chip.ddc.bytes_read >= 128, "the EDID was not read");
        assert!(r.chip.indirect_buffers > 0, "the engine was not used");
        let (w, h, px) = r.picture().expect("the card shows a picture");
        assert_eq!((w, h), (1600, 1200));
        let colours: std::collections::BTreeSet<u32> = px.iter().copied().collect();
        assert!(colours.len() > 8, "the desktop is not drawn on the card");
    }
    assert_eq!(card_mode(&mut m), Some((1600, 1200, 162_000)));
    // Apple menu > Control Panels > Monitors.
    assert!(m.point_at(22, 9, 1200));
    m.mouse_button(true);
    wait(&mut m, 60);
    assert!(m.point_at(90, 104, 1200));
    wait(&mut m, 120);
    assert!(m.point_at(250, 104, 1200));
    wait(&mut m, 30);
    assert!(m.point_at(250, 407, 1200));
    wait(&mut m, 30);
    m.mouse_button(false);
    wait(&mut m, 1200);
    let click = |m: &mut BeigeG3, x: i32, y: i32| {
        assert!(
            point_on_two_screens(m, x, y),
            "{:?}",
            pointer_on_two_screens(m)
        );
        m.mouse_button(true);
        wait(m, 8);
        m.mouse_button(false);
    };
    // The card's Monitors window to the front (its title bar, in the
    // middle of the card's 1600x1200 screen), then rows of its Resolution
    // list.
    click(&mut m, 1024 + 700, 480);
    wait(&mut m, 300);
    // Every row is drawn: the driver draws the Appearance Manager's
    // pictures (list rows, icons, the pop-up) as blits from host data
    // through its second copy of the registers. In the card's picture:
    // dark text on white in the Resolution list's rows (the last six of
    // the monitor's eight modes, 1024x768 first and 1920x1080 last) and
    // Color Depth's "256", the pop-up's "Recommended".
    {
        let Some(Card::Rage128(r)) = m.pci_card("B1") else {
            panic!("no card in B1");
        };
        assert!(r.chip.register_blits > 0, "no blit through the registers");
        let (w, _, px) = r.picture().expect("the card shows a picture");
        let count = |x0: usize, y0: usize, x1: usize, y1: usize, f: &dyn Fn(u32) -> bool| {
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| f(px[y * w as usize + x]))
                .count()
        };
        let dark = |p: u32| (0..3).all(|k| (p >> (8 * k)) & 0xFF < 0x60);
        let white = |p: u32| p & 0xFF_FFFF == 0xFF_FFFF;
        for (what, (x0, y0, x1, y1)) in [
            ("the first row", (810, 627, 1000, 639)),
            ("the second row", (810, 640, 1000, 652)),
            ("the sixth row", (810, 692, 1000, 704)),
            ("256 in Color Depth", (651, 591, 760, 603)),
            ("the pop-up's item", (856, 593, 976, 608)),
        ] {
            let n = count(x0, y0, x1, y1, &dark);
            assert!(n > 20, "{what} has no text: {n}");
        }
        let n = count(810, 640, 1000, 652, &white);
        assert!(n > 1000, "the second row is not white: {n}");
    }
    // The fourth row is 1280x1024 at 60 Hz; the list then shows the
    // monitor's first six modes, and its second row is 800x600 at 60 Hz.
    // (The window stays where it is while the screen still holds it.)
    for (y, want) in [(671, (1280, 1024, 108_000)), (645, (800, 600, 40_000))] {
        click(&mut m, 1024 + 900, y);
        wait(&mut m, 600);
        card_shot(&mut m, "B1");
        assert_eq!(card_mode(&mut m), Some(want));
    }
    let Some(Card::Rage128(r)) = m.pci_card("B1") else {
        panic!("no card in B1");
    };
    eprintln!(
        "after Monitors: {} indirect buffers, {} pixels by the engine",
        r.chip.indirect_buffers, r.chip.engine_pixels
    );
    assert!(
        r.chip.indirect_buffers > 1000,
        "Monitors drew without the engine"
    );
    assert!(
        r.chip.cce_unknown.is_empty(),
        "packets not drawn: {:x?}",
        r.chip.cce_unknown
    );
    shot(&m);
    card_shot(&mut m, "B1");
}

/// The Anubus Virtual Display in a slot, beside the on-board ATI: Open
/// Firmware 2.4 runs the card's FCode, the Mac OS loads the driver from
/// the node, opens it, installs its interrupt handler and draws the
/// desktop pattern in the card's memory. `G3_CARD_SHOT=file.ppm` writes
/// the card's screen.
#[test]
fn mac_os_9_2_2_opens_the_anubus_display() {
    let Some((rom, disk, _scratch)) = assets("anubus") else {
        return;
    };
    let mut m = machine(&rom, &disk);
    // (With its 3D engine, as the application builds it: Open Firmware
    // 2.4 probes the second function and gives it its window.)
    let mut card = Card::by_name("anubus-gfx").expect("the card");
    if let Card::Anubus(c) = &mut card {
        c.set_3d(true);
    }
    assert!(m.insert_pci_card("B1", card));
    let o = start(&mut m, 9000, true);
    assert!(desktop(&o), "no desktop after {} frames", o.frames);
    {
        use mac_devices::pci::PciCard;
        let Some(Card::Anubus(c)) = m.pci_card("B1") else {
            panic!("the card");
        };
        let f = c.function(1).expect("the 3D function");
        assert!(
            f.memory_window(0).is_some_and(|w| w.1 == 16 << 20),
            "the engine's window was assigned"
        );
    }
    for _ in 0..2000 {
        m.step_frame();
    }
    let mut px = Vec::new();
    let shot = m.bus.slots.second_screen(&mut px);
    let Some(Card::Anubus(c)) = m.pci_card("B1") else {
        panic!("no card in B1");
    };
    eprintln!(
        "Anubus display: picture {shot:?}, mode {:?}, {} driver calls, handler {} (set-up {:?}), {} blanks",
        c.mode(),
        c.driver.calls,
        c.driver.handler,
        c.driver.setup,
        c.driver.blanks
    );
    if let (Ok(path), Some(Some((w, h)))) = (std::env::var("G3_CARD_SHOT"), shot) {
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for p in &px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        let _ = std::fs::write(path, out);
    }
    assert!(c.driver.open, "the Mac OS opened the driver");
    assert!(c.driver.handler, "the interrupt handler installed");
    assert!(c.driver.blanks > 500, "blanks handed to the Mac OS");
    assert!(matches!(shot, Some(Some(_))), "the card shows a picture");
    let colours: std::collections::BTreeSet<u32> = px.iter().copied().collect();
    assert!(colours.len() > 8, "the desktop is not drawn on the card");
}

/// The Anubus Virtual Display as the G3's only screen: the on-board ATI
/// left out (`G3Bus::ati` is `None`), the card in slot B1 with its 3D
/// engine. Open Firmware 2.4 has no display of its own and still starts
/// the Mac OS, which opens the card's driver and puts the Finder's menu
/// bar on the card at the start-up size; the pointer moves with the ADB
/// mouse; and the engine, driven through the window the firmware gave it,
/// draws a picture that takes the monitor. `G3_CARD_SHOT=file.ppm` writes
/// the card's screen.
#[test]
fn mac_os_9_2_2_starts_on_the_anubus_display_alone() {
    use mac_devices::pci::PciCard;
    use mac_devices::voodoo2::reg;
    use ppc_core::Bus;
    let Some((rom, disk, _scratch)) = assets("anubus-alone") else {
        return;
    };
    let mut m = machine(&rom, &disk);
    m.bus.ati = None;
    let mut card = Card::by_name("anubus-gfx").expect("the card");
    if let Card::Anubus(c) = &mut card {
        c.set_3d(true);
        assert!(c.start_at(1024, 768));
    }
    assert!(m.insert_pci_card("B1", card));
    // The Finder's menu bar on the card: a light row near the top, a
    // dark line under it.
    let menu_bar = |w: u32, px: &[u32]| {
        let w = w as usize;
        let light = |y: usize| {
            px[y * w + 40..(y + 1) * w]
                .iter()
                .filter(|p| *p & 0xFF >= 0xC0)
                .count()
        };
        px.len() >= 40 * w && light(10) > w * 5 / 8 && light(19) < w / 8
    };
    let mut px = Vec::new();
    let (mut frames, mut up) = (0, 0);
    while frames < 12_000 && up < 5 {
        for _ in 0..60 {
            m.step_frame();
        }
        frames += 60;
        match m.bus.slots.second_screen(&mut px) {
            Some(Some((w, _))) if menu_bar(w, &px) => up += 1,
            _ => up = 0,
        }
    }
    let shot = m.bus.slots.second_screen(&mut px);
    let Some(Card::Anubus(c)) = m.pci_card("B1") else {
        panic!("no card in B1");
    };
    eprintln!(
        "Anubus display alone: desktop after {frames} frames, picture {shot:?}, mode {:?}, {} driver calls, handler {} (set-up {:?}), {} blanks",
        c.mode(),
        c.driver.calls,
        c.driver.handler,
        c.driver.setup,
        c.driver.blanks
    );
    if let (Ok(path), Some(Some((w, h)))) = (std::env::var("G3_CARD_SHOT"), shot) {
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for p in &px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        let _ = std::fs::write(path, out);
    }
    assert!(up >= 5, "no desktop on the card after {frames} frames");
    assert!(c.driver.open && c.driver.handler, "the driver is open");
    assert_eq!(shot, Some(Some((1024, 768))), "the start-up size");
    let window = c
        .function(1)
        .expect("the 3D function")
        .memory_window(0)
        .expect("the engine's window was assigned");
    assert_eq!(window.1, 16 << 20);

    // The pointer follows the mouse: the picture changes where it was.
    let before = px.clone();
    for _ in 0..40 {
        m.mouse_move(6, 5);
        m.step_frame();
        m.step_frame();
    }
    for _ in 0..30 {
        m.step_frame();
    }
    m.bus.slots.second_screen(&mut px);
    assert!(px != before, "the pointer did not move on the card");

    // The 3D engine through the machine's bus, at the address Open
    // Firmware gave its window: video on at 640x480, a green screen.
    let Some(Card::Anubus(c)) = m.pci_card("B1") else {
        panic!("no card in B1");
    };
    c.function_mut(1).expect("the 3D function").write(0x40, 1);
    let base = window.0;
    let mut w = |i: usize, v: u32| m.bus.write32(base + 4 * i as u32, v.swap_bytes());
    w(reg::FBI_INIT0, 1);
    w(reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
    w(reg::CLIP_LEFT_RIGHT, 640);
    w(reg::CLIP_LOWY_HIGHY, 480);
    w(reg::COLOR1, 0x0000_FF00);
    w(reg::FBZ_MODE, 1 << 14 | 0x200 | 0x400);
    w(reg::FASTFILL_CMD, 0);
    w(reg::SWAPBUFFER_CMD, 1);
    m.step_frame();
    let mut shown = Vec::new();
    assert_eq!(
        m.bus.slots.passthrough(&mut shown),
        Some((640, 480)),
        "the engine has the monitor"
    );
    assert_eq!(shown[640 * 240 + 320], 0x00_FF00);
    // Video off: the desktop is back.
    m.bus.write32(base + 4 * reg::FBI_INIT0 as u32, 0);
    assert_eq!(m.bus.slots.passthrough(&mut shown), None);
    assert_eq!(m.bus.slots.second_screen(&mut px), Some(Some((1024, 768))));
}
