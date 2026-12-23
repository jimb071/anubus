//! The Sawtooth G4 starts the Mac OS X 10.2 install CD (Build 6C115) by
//! itself and reaches the Installer's "Select Language" window. Open
//! Firmware auto-boots BootX from the CD, the kernel finds its root device
//! on `ata-3@20000` and `init` runs. Two things stood in the way: the KeyLargo
//! ATA cell's interrupt register at `+0x300` (the 10.2 driver takes a drive
//! interrupt only when its bit 30 is set; without it the kernel printed
//! "Still waiting for root device" for ever), and `dcba`, which libSystem
//! runs when it times its bcopy (a program exception killed `init`). See
//! docs/ppc-g4.md. Needs the boot ROM (`G4_ROM`) and the CD's first disc
//! (`G4_OSX_CD`, default `disks/Apple Mac OS X 10.2.0 (Build 6C115)/
//! disk1.iso`); skipped without them and in debug builds.
//!
//! The system installed from both discs starts from the ATA disk and its
//! Setup Assistant draws its Welcome page without safe mode (`-x`): the
//! `ATIRage128` driver and the WindowServer put every window on the screen
//! with the 2D engine, copies and scaled copies the registers start. Needs
//! the disk as the Installer left it, before the Setup Assistant ran
//! (`G4_OSX_HD`, default `disks/G4_OSX_10.2_Setup.hda`, sparse or raw); the
//! test works on a copy in the temporary directory.

use std::path::PathBuf;

fn file(var: &str, default: &str) -> Option<Vec<u8>> {
    let path = std::env::var(var).map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(default)
    });
    match mac_core::fixtures::read(&path) {
        Ok(b) => Some(b),
        Err(_) => {
            mac_core::fixtures::skip(&format!(
                "the environment variable {var} can name another copy of that file"
            ));
            None
        }
    }
}

/// Where this CD's kernel keeps the text it writes when `init` takes an
/// exception (`init_task_failure_data`, from `mach_kernel`'s symbols; the
/// kernel's addresses are physical ones).
const INIT_FAILURE: usize = 0x30_AC00;

/// The Installer's screen: 1280 by 1024, the light menu bar and the blue
/// desktop around the window.
fn installer(m: &ppc_g4::Sawtooth) -> bool {
    let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) else {
        return false;
    };
    let at = |x: u32, y: u32| px[(y * w + x) as usize] & 0xFF_FFFF;
    (w, h) == (1280, 1024)
        && at(600, 5) == 0xFA_FAFA
        && at(100, 500) == 0x42_6BAD
        && at(1200, 900) == 0x42_6BAD
}

#[test]
fn mac_os_x_10_2_starts_its_installer_from_the_cd() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let Some(cd) = file(
        "G4_OSX_CD",
        "disks/Apple Mac OS X 10.2.0 (Build 6C115)/disk1.iso",
    ) else {
        return;
    };
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    m.bus.attach_rage128_as(0x524C);
    m.bus.attach_firewire();
    m.attach_cdrom(1, 0, Some(cd));
    let mut at = 0;
    while !installer(&m) {
        let failure = &m.bus.ram[INIT_FAILURE..INIT_FAILURE + 200];
        // (Before the kernel is loaded the firmware's data is there.)
        assert!(
            !failure.starts_with(b"Exception Code"),
            "init failed: {}",
            String::from_utf8_lossy(failure)
        );
        assert!(at < 40_000, "no Installer after {at} M instructions");
        m.run(250_000_000);
        at += 250;
    }
    eprintln!("the Installer after {at} M instructions");
}

/// The Setup Assistant's Welcome page: the white page right of the
/// animated blue film (drawn by the scaler) with the title's black text.
fn welcome(m: &ppc_g4::Sawtooth) -> bool {
    let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) else {
        return false;
    };
    let at = |x: u32, y: u32| px[(y * w + x) as usize] & 0xFF_FFFF;
    let count = |xs: std::ops::Range<u32>, ys: std::ops::Range<u32>, f: &dyn Fn(u32) -> bool| {
        ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| f(at(x, y)))
            .count() as u32
    };
    let (r, b) = (|p: u32| p >> 16 & 0xFF, |p: u32| p & 0xFF);
    // Below the list, across the page: white.
    let page = count(w / 4..w * 49 / 50, h * 7 / 10..h * 9 / 10, &|p| {
        p == 0xFF_FFFF
    });
    // The strip on the left: blue.
    let film = count(0..w * 3 / 16, 0..h, &|p| b(p) > r(p) + 60);
    // The title: black text.
    let title = count(w / 4..w / 2, h / 24..h / 8, &|p| p < 0x30_3030);
    page * 100 > (w * 73 / 100) * (h / 5) * 99 && film * 10 > (w * 3 / 16) * h * 8 && title > 300
}

#[test]
fn mac_os_x_10_2_installed_draws_its_setup_assistant_with_the_2d_engine() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let disk = std::env::var_os("G4_OSX_HD").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks/G4_OSX_10.2_Setup.hda"),
        PathBuf::from,
    );
    if !mac_core::fixtures::exists(&disk) {
        return;
    }
    // A copy: starting the system writes to its disk.
    let dir = mac_core::fixtures::ScratchDir::new("g4osx");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");
    let mut m = ppc_g4::Sawtooth::new(512);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    m.bus.attach_rage128_as(0x524C);
    m.bus.attach_firewire();
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    m.attach_cdrom(1, 0, None);
    let mut at = 0;
    while !welcome(&m) {
        assert!(at < 40_000, "no Setup Assistant after {at} M instructions");
        m.run(250_000_000);
        at += 250;
    }
    let r = m.bus.rage.as_ref().expect("card");
    eprintln!(
        "the Setup Assistant after {at} M instructions, mode {:?}: {} copies and {} scaled copies started by the registers",
        r.mode(),
        r.register_copies,
        r.register_scales
    );
    assert!(r.register_copies > 0 && r.register_scales > 0);
}

/// Run `million` million instructions, a frame at a time.
fn wait(m: &mut ppc_g4::Sawtooth, million: u64) {
    m.run(million * 1_000_000);
}

/// Press and release a key (a HID usage), `with` held around it. Held
/// for a tenth of a guest second: much longer and it repeats.
fn key(m: &mut ppc_g4::Sawtooth, with: Option<u8>, usage: u8) {
    if let Some(k) = with {
        m.usb_key(k, true);
        wait(m, 50);
    }
    m.usb_key(usage, true);
    wait(m, 30);
    m.usb_key(usage, false);
    wait(m, 200);
    if let Some(k) = with {
        m.usb_key(k, false);
    }
}

/// The Finder's desktop at 800 by 600: the light menu bar, the blue
/// desktop right of the window the Finder opens, and that window's white
/// inside at (`x`, `y`) with the desktop's blue at (`bx`, `by`).
fn finder(m: &ppc_g4::Sawtooth, (x, y): (u32, u32), (bx, by): (u32, u32)) -> bool {
    let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) else {
        return false;
    };
    let at = |x: u32, y: u32| px[(y * w + x) as usize] & 0xFF_FFFF;
    let blue = |p: u32| (p & 0xFF) > (p >> 16 & 0xFF) + 60;
    let light = |p: u32| (p >> 16 & 0xFF) > 0xE0 && (p & 0xFF) > 0xE0;
    (w, h) == (800, 600)
        && light(at(500, 5))
        && light(at(300, 5))
        && blue(at(785, 300))
        && blue(at(bx, by))
        && at(x, y) == 0xFF_FFFF
}

/// The installed system's Setup Assistant walked through to the Finder,
/// headless: the pages' buttons clicked where they are at 800x600, a name
/// and password typed, registration skipped (Command-Q, then Skip). Then a
/// menu opened, the Finder's window dragged by its title, and the system
/// restarted from its Apple menu, back to the Finder with the window where
/// it was left; then shut down from it: the volume unmounted cleanly and
/// the PMU powered off. Everything is
/// drawn by `ATIRage128`'s copies, which the registers start; the I-beam
/// over a text field is the WindowServer's own pointer (a 32x32 `ARGB4444`
/// picture the scaler blends in, the hardware cursor off), which
/// `Sawtooth::pointer` follows. Same fixture as the test above; a few
/// minutes.
#[test]
fn mac_os_x_10_2_setup_assistant_reaches_the_finder_a_window_drags_it_restarts_and_shuts_down() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let disk = std::env::var_os("G4_OSX_HD").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks/G4_OSX_10.2_Setup.hda"),
        PathBuf::from,
    );
    if !mac_core::fixtures::exists(&disk) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g4osxfinder");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");
    let mut m = ppc_g4::Sawtooth::new(512);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    m.bus.attach_rage128_as(0x524C);
    m.bus.attach_firewire();
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    m.attach_cdrom(1, 0, None);
    m.pointer_from_cursor = true;
    let mut at = 0;
    while !welcome(&m) {
        assert!(at < 40_000, "no Setup Assistant after {at} M instructions");
        m.run(250_000_000);
        at += 250;
    }
    let shot = |m: &ppc_g4::Sawtooth, what: &str| {
        let p = std::env::temp_dir().join(format!("g4osx-{what}.ppm"));
        if let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) {
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in px {
                out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
            let _ = std::fs::write(&p, out);
        }
        p.display().to_string()
    };
    let continue_at = (706, 562);
    let click = |m: &mut ppc_g4::Sawtooth, (x, y): (i32, i32), then: u64, what: &str| {
        let ok = m.click_at(x, y);
        assert!(
            ok,
            "{what}: the pointer did not reach {x},{y}: {:?}",
            m.pointer()
        );
        wait(m, then);
    };
    // Country, keyboard, then the registration page.
    click(&mut m, continue_at, 4000, "Welcome's Continue");
    click(&mut m, continue_at, 4000, "the keyboard's Continue");
    m.usb_type("Test");
    wait(&mut m, 300);
    // Continue with the form unfilled: a sheet says so; OK, then
    // Command-Q offers to skip registration.
    click(&mut m, continue_at, 4000, "registration's Continue");
    click(&mut m, (549, 107), 1500, "the sheet's OK");
    key(&mut m, Some(0xE3), 0x14);
    wait(&mut m, 3000);
    click(&mut m, (317, 248), 4000, "Skip");
    // The account: the name is "Test"; a password, twice.
    m.usb_type("mac");
    wait(&mut m, 200);
    key(&mut m, None, 0x2B);
    m.usb_type("mac");
    wait(&mut m, 300);
    click(&mut m, continue_at, 5000, "the account's Continue");
    // Time zone, date and time, then Done.
    click(&mut m, continue_at, 4000, "the time zone's Continue");
    click(&mut m, continue_at, 4000, "the date's Continue");
    let done = shot(&m, "done");
    click(&mut m, (472, 325), 0, "Done");
    let mut waited = 0;
    while !finder(&m, (400, 300), (40, 300)) {
        assert!(
            waited < 30_000,
            "no Finder after {waited} M instructions (screens: {done}, {})",
            shot(&m, "finder")
        );
        wait(&mut m, 500);
        waited += 500;
    }
    let r = m.bus.rage.as_ref().expect("card");
    eprintln!(
        "the Finder {waited} M instructions after Done: {} copies started by the registers",
        r.register_copies
    );
    // The File menu, held open: most of where it drops (x 112-316, y
    // 24-338) changes.
    let frame = |m: &ppc_g4::Sawtooth| m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()).unwrap();
    assert!(m.point_at(130, 11, 1200));
    let (w, _, before) = frame(&m);
    m.usb_mouse_event(0, 0, 1);
    wait(&mut m, 1500);
    let (_, _, after) = frame(&m);
    let changed = (24..338)
        .flat_map(|y| (112..316).map(move |x| (y * w + x) as usize))
        .filter(|&k| before[k] != after[k])
        .count();
    assert!(
        changed > 204 * 314 / 2,
        "no File menu: {changed} pixels changed ({})",
        shot(&m, "menu")
    );
    m.usb_mouse_event(0, 0, 0);
    wait(&mut m, 500);
    key(&mut m, None, 0x29);
    wait(&mut m, 500);
    // The window, dragged by its title 70 right and 152 down: the desktop
    // where it was, its white where it went.
    assert!(m.drag(400, 48, 470, 200));
    let mut waited = 0;
    while !finder(&m, (700, 400), (120, 300)) {
        assert!(
            waited < 4000,
            "the window did not move ({})",
            shot(&m, "drag")
        );
        wait(&mut m, 250);
        waited += 250;
    }
    // Apple menu > Restart..., confirmed with Return: the PMU's reset
    // command, Open Firmware, and the system starts from the same disk
    // (its `boot-device` in the NVRAM) back to the Finder, logged in.
    let resets = m.resets;
    click(&mut m, (27, 11), 800, "the Apple menu");
    click(&mut m, (70, 235), 2000, "Restart...");
    key(&mut m, None, 0x28);
    let mut waited = 0;
    while m.resets == resets {
        assert!(waited < 15_000, "no restart ({})", shot(&m, "restart"));
        wait(&mut m, 250);
        waited += 250;
    }
    assert!(m.bus.keylargo.ata[0].drive(0).is_some(), "the disk");
    let mut waited = 0;
    while !finder(&m, (700, 400), (120, 300)) {
        assert!(
            waited < 40_000,
            "no Finder after the restart ({})",
            shot(&m, "restarted")
        );
        wait(&mut m, 500);
        waited += 500;
    }
    eprintln!("the Finder again {waited} M instructions after the restart");
    // Apple menu > Shut Down..., confirmed with Return: the volume is
    // unmounted (its header's "unmounted cleanly" bit, 8, which the
    // mounted volume clears), every write of it read back the same, and
    // the PMU gets its power-off ('MATT').
    let unmounted = |copy: &std::path::Path| {
        let disk = mac_core::hfs_read::open_file(copy).expect("the disk opens");
        let v = mac_core::hfs_read::Volume::open(&*disk).expect("its volume");
        v.info.attributes & 1 << 8 != 0
    };
    assert!(!unmounted(&copy), "the volume in use says it was unmounted");
    // Every write from here read back and compared (ANUBUS_VERIFY_WRITES).
    m.bus.keylargo.ata[0].ata.verify_writes = true;
    m.bus.keylargo.ata[0].ata.write_log.clear();
    click(&mut m, (27, 11), 800, "the Apple menu");
    click(&mut m, (73, 254), 2000, "Shut Down...");
    key(&mut m, None, 0x28);
    let mut waited = 0;
    while !m.bus.keylargo.pmu.shutdown {
        assert!(waited < 15_000, "no power-off ({})", shot(&m, "shutdown"));
        wait(&mut m, 250);
        waited += 250;
    }
    assert_eq!(m.resets, resets + 1, "it powered off, not restarted");
    assert!(unmounted(&copy), "the volume was not unmounted cleanly");
    let ata = &m.bus.keylargo.ata[0].ata;
    assert!(!ata.write_log.is_empty(), "the unmount wrote nothing");
    assert_eq!(ata.write_mismatches, 0, "writes that did not read back");
    eprintln!(
        "powered off {waited} M instructions after Shut Down; {} writes (the log keeps 256), none mismatched",
        ata.write_log.len()
    );
}

/// The installed system (past its Setup Assistant) on the ATI Radeon 7500
/// with ATI's kernel driver: `ATIRadeon` and `IOATIR6Accelerator` set up
/// UniNorth's AGP GART, run the command processor from indirect buffers in
/// AGP memory, upload the windows' pictures with copies from AGP memory,
/// and the WindowServer composites the desktop with the 3D engine through
/// the TCL unit (Quartz Extreme). The Aqua desktop at 1600x1200: the light
/// menu bar, the blue desktop, the Finder's windows. When the disk stops at
/// the login window (automatic login off) the test logs in: one user, no
/// password, so a click on the user and Return. Needs the installed
/// disk (`G4_OSX_FINDER_HD`, default `disks/G4_OSX_8GB_ID0.hda`); works
/// on a copy. A few minutes.
#[test]
fn mac_os_x_10_2_composites_its_desktop_on_the_radeon_with_quartz_extreme() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = file("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom") else {
        return;
    };
    let disk = std::env::var_os("G4_OSX_FINDER_HD").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks/G4_OSX_8GB_ID0.hda"),
        PathBuf::from,
    );
    if !mac_core::fixtures::exists(&disk) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g4osxradeon");
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk image");
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    m.bus.attach_rage128_as(0x5157);
    m.bus.attach_firewire();
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    m.attach_cdrom(1, 0, None);
    m.pointer_from_cursor = true;
    // The login window: a light panel in the middle of the blue desktop,
    // no menu bar.
    let login = |m: &ppc_g4::Sawtooth| {
        let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) else {
            return false;
        };
        let at = |x: u32, y: u32| px[(y * w + x) as usize] & 0xFF_FFFF;
        let blue = |p: u32| (p & 0xFF) > (p >> 16 & 0xFF) + 60;
        let light = |p: u32| (p >> 16 & 0xFF) > 0xE0 && (p & 0xFF) > 0xE0;
        (w, h) == (1600, 1200)
            && light(at(600, 600))
            && light(at(1000, 600))
            && blue(at(800, 5))
            && blue(at(100, 150))
    };
    let aqua = |m: &ppc_g4::Sawtooth| {
        let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) else {
            return false;
        };
        let at = |x: u32, y: u32| px[(y * w + x) as usize] & 0xFF_FFFF;
        let blue = |p: u32| (p & 0xFF) > (p >> 16 & 0xFF) + 60;
        let light = |p: u32| (p >> 16 & 0xFF) > 0xE0 && (p & 0xFF) > 0xE0;
        (w, h) == (1600, 1200)
            && light(at(800, 5))
            && light(at(1300, 5))
            && blue(at(1200, 300))
            && blue(at(100, 150))
    };
    let mut at = 0;
    let mut logged_in = false;
    while !aqua(&m) {
        assert!(at < 40_000, "no Aqua desktop after {at} M instructions");
        if !logged_in && login(&m) {
            // Let it settle, then the user's picture (the one in the list,
            // left of the middle) and Return for the empty password.
            m.run(1_000_000_000);
            assert!(m.click_at(769, 647), "the pointer reached the user");
            m.run(500_000_000);
            m.usb_type("\r");
            logged_in = true;
            eprintln!("logged in at the login window, {at} M instructions in");
        }
        m.run(250_000_000);
        at += 250;
    }
    // A little longer for the Finder's windows.
    m.run(2_000_000_000);
    let r = m.bus.rage.as_ref().expect("card");
    eprintln!(
        "the desktop after {at} M instructions: {} indirect-buffer dwords, {} triangles, {} pixels drawn in 3D, {} uploads from AGP memory",
        r.cp.ib_dwords,
        r.cp.prims_3d,
        r.cp.pixels_3d,
        r.cp.uploads.len()
    );
    assert!(r.cp.ib_dwords > 0, "the command processor ran");
    assert!(r.cp.prims_3d > 0 && r.cp.pixels_3d > 0, "drawn in 3D");
    assert!(!r.cp.uploads.is_empty(), "pictures copied from AGP memory");
    // The GART UniNorth was given.
    let host = m.bus.bridges[0]
        .function(ppc_g4::DEV_HOST, 0)
        .expect("the AGP bridge");
    assert_ne!(
        host.read(0x94) & ppc_g4::agp::GART_ENABLE,
        0,
        "the GART is on"
    );
}
