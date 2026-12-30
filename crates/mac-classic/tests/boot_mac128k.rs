//! The Macintosh 128K and 512K with the 1984 disks (System 1.1, Finder
//! 1.1g; the Guided Tour with Finder 1.0), from `disks/New folder/` (400K
//! MFS, Disk Copy 4.2 in MacBinary). The disks are read into memory, never
//! written. Release builds only.
//!
//! Input goes in as the hardware: key transitions through the keyboard's
//! shift-register protocol, mouse counts as quadrature edges on the SCC's
//! DCD lines (`mac_devices::direct_input`).

use mac_classic::{Mac68k, Model};
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;
use std::path::PathBuf;

fn repo(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(p)
}

fn disk(name: &str) -> Option<Vec<u8>> {
    mac_core::fixtures::read(repo(&format!("disks/New folder/{name}.image.bin"))).ok()
}

/// A Macintosh with `ram_kb` of memory and `boot` in the internal drive.
fn mac(ram_kb: usize, boot: &str) -> Option<Mac68k> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("the 128K boot tests run in release builds");
        return None;
    }
    let rom = mac_core::fixtures::read(repo("roms/68000/Mac128-512_28BA61CE.rom")).ok()?;
    let boot = disk(boot)?;
    let mut m = Mac68k::new(Model::Mac128K, rom, ram_kb * 1024);
    m.set_clock_unix(457_920_000);
    assert!(m.mount_floppy(boot, false), "a 400K disk fits the drive");
    Some(m)
}

fn frames(m: &mut Mac68k, n: u32) {
    for _ in 0..n {
        m.step_frame();
        assert!(m.fault().is_none(), "the processor halted");
    }
}

fn shot(m: &Mac68k, name: &str) {
    let _ = std::fs::write(
        repo(&format!("target/{name}.png")),
        framebuffer_png(&m.framebuffer()),
    );
}

/// The Finder (or `app`) is the running application (`CurApName`).
fn running(m: &mut Mac68k, app: &str) -> bool {
    let n = usize::from(m.bus.read8(0x910));
    n == app.len() && (0..n).all(|i| m.bus.read8(0x911 + i as u32) == app.as_bytes()[i])
}

fn until(m: &mut Mac68k, limit: u32, what: &str, mut done: impl FnMut(&mut Mac68k) -> bool) -> u32 {
    for f in 0..limit {
        if done(m) {
            return f;
        }
        frames(m, 1);
    }
    shot(m, "mac128k_fail");
    panic!("{what}: not within {limit} frames (target/mac128k_fail.png)");
}

/// The pointer (low-memory `Mouse`, $830: v, h).
fn pointer(m: &mut Mac68k) -> (i32, i32) {
    let v = m.bus.read16(0x830) as i16;
    let h = m.bus.read16(0x832) as i16;
    (i32::from(h), i32::from(v))
}

/// Move the pointer to (x, y) by mouse counts, as a hand would.
fn point(m: &mut Mac68k, x: i32, y: i32) {
    for _ in 0..400 {
        let (px, py) = pointer(m);
        if (px, py) == (x, y) {
            return;
        }
        // Close to the target, one count at a time: the ROM doubles a
        // frame's move once its counts reach the threshold (`CrsrThresh`).
        let step = |d: i32| {
            if d.abs() > 12 {
                d.clamp(-6, 6)
            } else {
                d.signum()
            }
        };
        m.mouse_move(step(x - px) as i16, step(y - py) as i16);
        // The counts go out through the frame and the pointer follows at
        // the next vertical blanking: look again once it has.
        frames(m, 1);
        while m.bus.mouse.dx != 0 || m.bus.mouse.dy != 0 {
            frames(m, 1);
        }
        frames(m, 1);
    }
    panic!("the pointer did not reach ({x}, {y}): {:?}", pointer(m));
}

fn click(m: &mut Mac68k, x: i32, y: i32) {
    point(m, x, y);
    m.mouse_button(true);
    frames(m, 3);
    m.mouse_button(false);
    frames(m, 3);
}

fn double_click(m: &mut Mac68k, x: i32, y: i32) {
    point(m, x, y);
    for _ in 0..2 {
        m.mouse_button(true);
        frames(m, 4);
        m.mouse_button(false);
        frames(m, 5);
    }
}

/// Press the mouse at (x, y), move to (x2, y2) and let go (menus, drags).
fn drag(m: &mut Mac68k, (x, y): (i32, i32), (x2, y2): (i32, i32)) {
    point(m, x, y);
    m.mouse_button(true);
    frames(m, 4);
    point(m, x2, y2);
    frames(m, 4);
    m.mouse_button(false);
    frames(m, 10);
}

fn key(m: &mut Mac68k, code: u8) {
    m.key_event(code, true);
    frames(m, 4);
    m.key_event(code, false);
    frames(m, 4);
}

/// Command and a key, as the Mac sees them: Command down, the key, Command up.
fn command(m: &mut Mac68k, code: u8) {
    m.key_event(0x37, true);
    frames(m, 4);
    key(m, code);
    m.key_event(0x37, false);
    frames(m, 4);
}

/// Black pixels in a rectangle of the screen.
fn ink(m: &Mac68k, x0: u32, y0: u32, x1: u32, y1: u32) -> u32 {
    let fb = m.framebuffer();
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let b = fb.data[(y * fb.stride + x / 8) as usize];
            n += u32::from(b >> (7 - x % 8) & 1);
        }
    }
    n
}

/// Mounted volume names (the VCB queue, `VCBQHdr` $356; name at +44).
fn volumes(m: &mut Mac68k) -> Vec<String> {
    let mut out = Vec::new();
    let mut q = m.bus.read32(0x358) & 0xFF_FFFF;
    while q != 0 && out.len() < 8 {
        let n = u32::from(m.bus.read8(q + 44));
        out.push((0..n).map(|i| m.bus.read8(q + 45 + i) as char).collect());
        q = m.bus.read32(q) & 0xFF_FFFF;
    }
    out
}

#[test]
fn the_mouse_moves_the_pointer_the_way_it_is_moved() {
    let Some(mut m) = mac(512, "System Disk") else {
        return;
    };
    until(&mut m, 1200, "the Finder", |m| running(m, "Finder"));
    frames(&mut m, 60);
    let start = pointer(&mut m);
    m.mouse_move(40, 30);
    frames(&mut m, 20);
    let moved = pointer(&mut m);
    assert!(
        moved.0 > start.0 && moved.1 > start.1,
        "right and down: {start:?} to {moved:?}"
    );
    m.mouse_move(-20, -20);
    frames(&mut m, 20);
    let back = pointer(&mut m);
    assert!(
        back.0 < moved.0 && back.1 < moved.1,
        "left and up: {moved:?} to {back:?}"
    );
    point(&mut m, 100, 120);
    point(&mut m, 20, 10);
}

/// Two 400K drives: the second disk mounts, ejects with File > Eject's
/// Command-E (typed through the keyboard), another goes in and mounts; a
/// reset (the programmer's switch) starts the Finder again.
#[test]
fn system_1_1_on_a_512k_two_drives_eject_swap_and_restart() {
    let Some(mut m) = mac(512, "System Disk") else {
        return;
    };
    let (Some(write), Some(paint)) = (disk("Write"), disk("Paint")) else {
        return;
    };
    m.connect_external_drive();
    assert!(m.queue_floppy2(write));
    let f = until(&mut m, 1200, "the Finder", |m| running(m, "Finder"));
    println!("the Finder at frame {f}");
    until(&mut m, 600, "Write in the external drive", |m| {
        volumes(m).iter().any(|v| v == "Write")
    });
    frames(&mut m, 120);
    shot(&m, "mac128k_two_disks");
    // The menu bar and its File menu.
    assert!(ink(&m, 0, 0, 512, 20) > 300, "the menu bar");
    let closed = ink(&m, 33, 20, 145, 180);
    point(&mut m, 55, 9);
    m.mouse_button(true);
    frames(&mut m, 10);
    let open = ink(&m, 33, 20, 145, 180);
    m.mouse_button(false);
    frames(&mut m, 10);
    // The white menu over the grey desktop.
    assert!(
        open + 3000 < closed,
        "the File menu drew: {closed} to {open}"
    );
    // Select Write's icon (under the start-up disk's) and eject it.
    click(&mut m, 472, 105);
    command(&mut m, 0x0E);
    until(&mut m, 600, "Write ejected", |m| m.floppy_data(2).is_none());
    assert!(
        m.take_ejected(2).is_some(),
        "the ejected disk comes back to the host"
    );
    frames(&mut m, 120);
    assert!(m.insert_floppy_now(2, paint));
    until(&mut m, 600, "Paint mounted", |m| {
        volumes(m).iter().any(|v| v.trim_end() == "Paint") // "Paint "
    });
    frames(&mut m, 60);
    shot(&m, "mac128k_swapped");
    let reads = m.sony_log.iter().filter(|e| e.1 == 2).count();
    assert!(reads > 0, "the external drive was read");
    // Restart: the 128K has no Restart in its menus; the programmer's switch.
    m.reset();
    frames(&mut m, 30);
    assert!(
        !running(&mut m, "Finder") || m.bus.read32(0x16A) < 60,
        "restarted"
    );
    let f = until(&mut m, 1200, "the Finder after the reset", |m| {
        running(m, "Finder")
    });
    frames(&mut m, 120);
    double_click(&mut m, 472, 45);
    frames(&mut m, 200);
    shot(&m, "mac128k_restarted");
    println!("the Finder again {f} frames after the reset");
    assert!(m.fault().is_none());
}

/// A 128K (128 KB of memory) starts System 1.1 and opens its disk.
#[test]
fn system_1_1_on_a_128k_reaches_the_finder() {
    let Some(mut m) = mac(128, "System Disk") else {
        return;
    };
    until(&mut m, 1200, "the Finder on a 128K", |m| {
        running(m, "Finder")
    });
    frames(&mut m, 120);
    let before = ink(&m, 0, 20, 440, 330);
    double_click(&mut m, 472, 45);
    frames(&mut m, 200);
    shot(&m, "mac128k_128k");
    assert!(
        ink(&m, 0, 20, 440, 330) != before,
        "the disk's window opened"
    );
    assert_eq!(m.bus.ram.len(), 128 * 1024);
}

/// MacWrite (from Backup Disk) takes typing, Shift included, and quits
/// through its own File menu and save question.
#[test]
fn macwrite_takes_typing_and_quits() {
    let Some(mut m) = mac(512, "Backup Disk") else {
        return;
    };
    until(&mut m, 1200, "the Finder", |m| running(m, "Finder"));
    frames(&mut m, 120);
    double_click(&mut m, 472, 45);
    frames(&mut m, 200);
    double_click(&mut m, 143, 92);
    until(&mut m, 2000, "MacWrite", |m| running(m, "MacWrite"));
    frames(&mut m, 300);
    let before = ink(&m, 8, 92, 200, 110);
    for c in [0x04u8, 0x0E, 0x25, 0x25, 0x1F, 0x31] {
        key(&mut m, c); // "hello "
    }
    m.key_event(0x38, true);
    frames(&mut m, 3);
    key(&mut m, 0x01); // "S"
    m.key_event(0x38, false);
    frames(&mut m, 30);
    shot(&m, "mac128k_macwrite");
    let after = ink(&m, 8, 92, 200, 110);
    assert!(after > before + 60, "the text drew: {before} to {after}");
    drag(&mut m, (55, 9), (60, 139)); // File > Quit
    frames(&mut m, 200);
    click(&mut m, 116, 195); // "Save changes before quitting?" No
    until(&mut m, 2000, "the Finder after MacWrite", |m| {
        running(m, "Finder")
    });
}

/// MacPaint (from the Paint disk) draws with the brush as the mouse drags.
#[test]
fn macpaint_draws_with_the_mouse() {
    let Some(mut m) = mac(512, "Paint") else {
        return;
    };
    until(&mut m, 1200, "the Finder", |m| running(m, "Finder"));
    frames(&mut m, 120);
    double_click(&mut m, 472, 45);
    frames(&mut m, 200);
    double_click(&mut m, 68, 92);
    until(&mut m, 2000, "MacPaint", |m| running(m, "MacPaint"));
    frames(&mut m, 400);
    let before = ink(&m, 100, 60, 490, 280);
    drag(&mut m, (200, 150), (350, 250));
    frames(&mut m, 30);
    shot(&m, "mac128k_macpaint");
    let after = ink(&m, 100, 60, 490, 280);
    assert!(after > before + 300, "the brush drew: {before} to {after}");
}

/// The Guided Tour (its own Finder 1.0 start-up) shows its lessons, and
/// "Let Me Use my Macintosh!" goes on to the real Finder.
#[test]
fn the_guided_tour_starts_and_hands_over_to_the_finder() {
    let Some(mut m) = mac(512, "Macintosh Guided Tour") else {
        return;
    };
    until(&mut m, 1200, "the tour", |m| running(m, "Finder"));
    frames(&mut m, 600);
    shot(&m, "mac128k_tour");
    assert!(ink(&m, 150, 5, 400, 50) > 500, "the tour's title");
    click(&mut m, 355, 207);
    frames(&mut m, 600);
    shot(&m, "mac128k_tour_finder");
    let n = usize::from(m.bus.read8(0x910)).min(31);
    let app: String = (0..n)
        .map(|i| m.bus.read8(0x911 + i as u32) as char)
        .collect();
    // The tour's start-up application is named "Finder"; the real Finder
    // 1.0 on the disk is "RealFinder".
    assert_eq!(app, "RealFinder");
    assert!(ink(&m, 0, 0, 512, 20) > 300, "its menu bar");
}

/// Systems 3.1 and 4.0 keep their own start-up disk: the driver's drive
/// poll must not announce it again once the ROM has read it (their Finders
/// answered by ejecting it: "Please insert the disk").
#[test]
fn systems_3_1_and_4_0_keep_their_startup_disk_on_a_512k() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("the 128K boot tests run in release builds");
        return;
    }
    let Ok(rom) = mac_core::fixtures::read(repo("roms/68000/Mac128-512_28BA61CE.rom")) else {
        return;
    };
    for name in ["System 3.1 _ Finder 5.2", "System 4.0 _ Finder 5.4"] {
        let path =
            format!("disks/Macintosh/System Software (extracted)/Older Systems/Dist/{name}.dsk");
        let Ok(boot) = mac_core::fixtures::read(repo(&path)) else {
            continue;
        };
        let mut m = Mac68k::new(Model::Mac128K, rom.clone(), 512 * 1024);
        m.set_clock_unix(536_457_600);
        assert!(m.mount_floppy(boot, false));
        until(&mut m, 1200, name, |m| running(m, "Finder"));
        frames(&mut m, 600);
        shot(&m, "mac512k_system_3_4");
        assert!(m.floppy_data(1).is_some(), "{name}: still in the drive");
        let vcb = m.bus.read32(0x358) & 0xFF_FFFF;
        assert_eq!(m.bus.read16(vcb + 72), 1, "{name}: its volume is online");
    }
}

/// The disk manager's MFS on a real 512K ROM: the System 4.0 disk with a
/// file added starts it, and a new 400K disk holding a copy of its files
/// mounts in the external drive, neither one to be initialized or repaired.
#[test]
fn mfs_disks_the_disk_manager_wrote_start_and_mount_on_a_512k() {
    use mac_files::blank::{create, FloppyFormat, Kind, Spec};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("the 128K boot tests run in release builds");
        return;
    }
    let Ok(rom) = mac_core::fixtures::read(repo("roms/68000/Mac128-512_28BA61CE.rom")) else {
        return;
    };
    let original = repo(
        "disks/Macintosh/System Software (extracted)/Older Systems/Dist/System 4.0 _ Finder 5.4.dsk",
    );
    if !mac_core::fixtures::exists(&original) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("mfs-512k");
    let boot = dir.join("boot.dsk");
    mac_core::fixtures::copy(mac_core::fixtures::locate(&original), &boot).unwrap();
    let mut sys = mac_files::Document::open(&boot, None).expect("opens");
    assert_eq!(sys.read_only, None);
    let note = mac_files::model::NewFile {
        name: "A Note".into(),
        file_type: *b"TEXT",
        creator: *b"ttxt",
        data: b"written on the host".to_vec(),
        ..Default::default()
    };
    sys.model.add_file(2, note, 2_600_000_000).unwrap();
    sys.save(536_457_600).expect("saves");

    let spec = Spec {
        name: "Made Here".into(),
        kind: Kind::Floppy400,
        floppy: FloppyFormat::Raw,
        driver: None,
    };
    let made = dir.join("made.dsk");
    let mut new = create(&made, &spec, 536_457_600).unwrap();
    let ids: Vec<u32> = sys.model.children(2).iter().map(|n| n.cnid).collect();
    let stamp = sys.stamp();
    new.model
        .copy_from(&sys.model, &ids, 2, 2_600_000_000, &|f| {
            f.elsewhere(&boot, stamp)
        })
        .unwrap();
    new.save(536_457_600).expect("saves");

    let mut m = Mac68k::new(Model::Mac128K, rom, 512 * 1024);
    m.set_clock_unix(536_457_600);
    m.connect_external_drive();
    assert!(m.mount_floppy(std::fs::read(&boot).unwrap(), false));
    assert!(m.queue_floppy2(std::fs::read(&made).unwrap()));
    until(&mut m, 1200, "the Finder", |m| running(m, "Finder"));
    until(&mut m, 900, "the new disk", |m| {
        volumes(m).iter().any(|v| v == "Made Here")
    });
    frames(&mut m, 300);
    // Open its window: the Finder lists the files.
    double_click(&mut m, 480, 95);
    frames(&mut m, 400);
    shot(&m, "mac512k_mfs_made");
    assert!(m.floppy_data(1).is_some() && m.floppy_data(2).is_some());
    assert!(ink(&m, 20, 40, 440, 60) > 0);
}
