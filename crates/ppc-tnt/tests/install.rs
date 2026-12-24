//! System 7.5.3 installed on the Power Macintosh 8500 from Apple's CD onto
//! a blank disk, and the disk started on its own (docs/power-mac-8500.md,
//! "Installing System 7.5.3 from the CD"). Needs the ROM
//! (`roms/PowerPC/PowerMac7300-7500-8500-9500_96CD923D.rom` or the later
//! `9630C68B`), `disks/apple_scsi_driver.bin` and the System 7.5 Version
//! 7.5.3 CD (`System753.iso`); release only, about 40 billion instructions.

use mac_core::fixtures;
use mac_core::sysver::{boot_system, BootSystem, Version};
use ppc_tnt::Pm8500;

fn rom() -> Option<Vec<u8>> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/PowerPC");
    let rom = fixtures::read_any(&[
        dir.join("PowerMac7300-7500-8500-9500_96CD923D.rom"),
        dir.join("PowerMac7500-8500-9500_9630C68B.rom"),
    ])?;
    if cfg!(debug_assertions) {
        fixtures::skip("debug build (run with --release)");
        return None;
    }
    Some(rom)
}

fn frames(m: &mut Pm8500, n: u32) {
    for _ in 0..n {
        m.step_frame();
    }
}

/// The current application's name (CurApName, `$910`).
fn current_app(m: &Pm8500) -> String {
    let n = usize::from(m.bus.ram[0x910]).min(31);
    String::from_utf8_lossy(&m.bus.ram[0x911..0x911 + n]).into_owned()
}

/// DSErrCode (`$AF0`): the last system error's number.
fn system_error(m: &Pm8500) -> i16 {
    i16::from_be_bytes([m.bus.ram[0xAF0], m.bus.ram[0xAF1]])
}

fn double_click(m: &mut Pm8500, x: i32, y: i32) {
    assert!(m.point_at(x, y, 1200), "the pointer at ({x}, {y})");
    for _ in 0..2 {
        m.mouse_button(true);
        frames(m, 4);
        m.mouse_button(false);
        frames(m, 4);
    }
}

/// Press and release a key (ADB key code).
fn key(m: &mut Pm8500, code: u8) {
    m.key_event(code, true);
    frames(m, 4);
    m.key_event(code, false);
    frames(m, 4);
}

const RETURN: u8 = 0x24;

/// Run until the Finder is the current application and 20 seconds on (the
/// extensions' windows come after it); false if it never is.
fn to_the_finder(m: &mut Pm8500) -> bool {
    let mut ran = 0u64;
    while !m.finder_running() && ran < 12_000_000_000 {
        m.run(250_000_000);
        ran += 250_000_000;
    }
    let there = m.finder_running();
    frames(m, 1200);
    there
}

/// Special > Shut Down in the Finder, to the "safe to switch off" alert
/// (system error 42, `dsShutDownOrRestart`: the model has no power to cut).
fn shut_down(m: &mut Pm8500) {
    assert!(m.point_at(232, 9, 1200), "the Special menu");
    m.mouse_button(true);
    frames(m, 10);
    assert!(m.point_at(250, 139, 1200), "Shut Down");
    m.mouse_button(false);
    frames(m, 900);
    assert_eq!(system_error(m), 42, "the shut-down alert");
    assert!(m.bus.cuda.power_off, "Cuda was not asked to cut the power");
}

/// The 8500 starts from the System 7.5 Version 7.5.3 CD at ID 3 with a
/// blank 160 MB disk at ID 0 of the internal bus, runs Apple's Installer
/// (4.0.3, Easy Install) onto the disk and shuts down. The disk then starts
/// the machine twice without the CD, each time with the NVRAM the session
/// before left (the second and third start-ups run the ROM's DR emulator),
/// to the Finder with no system error.
#[test]
fn system_7_5_3_installs_from_its_cd_and_the_disk_starts_the_8500() {
    let Some(rom) = rom() else { return };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Ok(driver), Ok(cd)) = (
        fixtures::read(root.join("disks/apple_scsi_driver.bin")),
        fixtures::read(
            root.join("disks/Macintosh/System Software/Apple Mac OS 7.5.3/System753.iso"),
        ),
    ) else {
        return;
    };
    // (Its driver partition carries Apple's mark, `hda::DRIVER_MARK`:
    // without it this machine never mounted a disk beside the start-up
    // disk.)
    let disk = mac_core::hda::blank_hda(&driver, 160);
    assert_eq!(boot_system(&disk), None, "the disk starts blank");

    let mut m = Pm8500::new(64);
    assert!(m.load_rom(&rom));
    m.attach_internal_disk(0, disk);
    m.bus.internal.attach_cdrom(3, cd);
    assert!(to_the_finder(&mut m), "no Finder from the CD");
    // The Finder writes to a disk it mounts (its desktop file).
    assert!(
        m.bus.internal.blocks_written > 0,
        "the blank disk did not mount"
    );

    // The CD's window is open: the folder System Software Installers, then
    // Install System Software in its window.
    double_click(&mut m, 79, 90);
    frames(&mut m, 400);
    double_click(&mut m, 93, 213);
    let mut waited = 0;
    while current_app(&m) != "Installer" && waited < 3000 {
        frames(&mut m, 100);
        waited += 100;
    }
    assert_eq!(current_app(&m), "Installer", "after {waited} frames");
    // "Welcome to System 7.5": Continue. Then Easy Install with the blank
    // disk, the only one, as the destination: Install.
    frames(&mut m, 600);
    key(&mut m, RETURN);
    frames(&mut m, 600);
    key(&mut m, RETURN);
    // It reads about 100,000 blocks from the CD and writes about 89,000;
    // done when neither bus has moved a block for 20 seconds.
    let (mut moved, mut quiet, mut waited) = (0, 0, 0);
    while quiet < 1200 && waited < 40_000 {
        frames(&mut m, 300);
        waited += 300;
        let now = m.bus.internal.blocks_read + m.bus.internal.blocks_written;
        quiet = if now == moved { quiet + 300 } else { 0 };
        moved = now;
    }
    let written = m.bus.internal.blocks_written;
    assert!(
        written > 60_000,
        "{written} blocks written in {waited} frames"
    );
    assert_eq!(current_app(&m), "Installer");
    assert_eq!(system_error(&m), 0, "a system error while installing");
    // "Installation was successful": Quit, back to the Finder.
    key(&mut m, RETURN);
    let mut waited = 0;
    while !m.finder_running() && waited < 1800 {
        frames(&mut m, 100);
        waited += 100;
    }
    assert!(m.finder_running(), "the Installer did not quit");
    frames(&mut m, 300);
    shut_down(&mut m);
    let mut disk = m.bus.internal.disk_at(0).expect("the disk").to_vec();
    let mut nvram = m.bus.nvram.clone();
    drop(m);
    assert_eq!(
        boot_system(&disk),
        Some(BootSystem::Hfs(Version::new(7, 5, 3)))
    );

    for start in 1..=2 {
        let mut m = Pm8500::new(64);
        assert!(m.load_rom(&rom));
        m.bus.nvram.copy_from_slice(&nvram);
        assert_ne!(m.bus.nvram[0x13B1] >> 4, 0, "the DR emulator is on");
        m.attach_internal_disk(0, disk);
        assert!(to_the_finder(&mut m), "start {start}: no Finder");
        assert_eq!(system_error(&m), 0, "start {start}: a system error");
        // Energy Saver's first message is in front; Return closes it.
        assert_eq!(current_app(&m), "Energy Saver", "start {start}");
        key(&mut m, RETURN);
        frames(&mut m, 300);
        assert!(m.finder_running(), "start {start}: the Finder in front");
        shut_down(&mut m);
        disk = m.bus.internal.disk_at(0).expect("the disk").to_vec();
        nvram = m.bus.nvram.clone();
    }
}
