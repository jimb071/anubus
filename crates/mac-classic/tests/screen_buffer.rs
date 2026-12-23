//! The Classic's screen buffer under System 6.0.8 and System 7.0.1: both
//! draw in the main buffer at the top of RAM and never select the alternate
//! one (skipped without the ROM or the disks; see docs/compact-macs.md,
//! "Cap'n Magneto under System 7.0.1").

use mac_classic::{Mac68k, SCREEN_H, SCREEN_W};
use mac_core::Machine;
use mac_cpu_68k::Bus;
use std::path::PathBuf;

const RAM: usize = 0x40_0000;
/// The main screen buffer of a 4 MB machine.
const MAIN: u32 = RAM as u32 - 0x5900;

fn repo(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(p)
}

fn classic() -> Option<Mac68k> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let rom = mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")).ok()?;
    Some(Mac68k::new_classic(rom, RAM))
}

/// Run to the Finder and a little beyond, checking on every frame that the
/// picture shown is the main buffer, then check where the system draws.
fn draws_in_the_main_buffer(m: &mut Mac68k) {
    let mut settle = 0;
    for frame in 1..=9000u32 {
        m.step_frame();
        assert_eq!(
            m.bus.screen_offset(),
            MAIN as usize,
            "the alternate buffer was selected at frame {frame}"
        );
        if m.finder_running() {
            settle += 1;
            if settle > 600 {
                break;
            }
        }
    }
    assert!(settle > 600, "the Finder should start");
    // ScrnBase, and the bitmap of the Window Manager's port: where
    // QuickDraw draws is what the machine shows.
    assert_eq!(m.bus.read32(0x824), MAIN, "ScrnBase");
    let wmgr = m.bus.read32(0x9DE);
    assert_eq!(m.bus.read32(wmgr + 2), MAIN, "the screen port's baseAddr");
    assert_eq!(m.bus.read16(wmgr + 6), (SCREEN_W / 8) as u16, "rowBytes");
    assert_eq!(m.bus.read16(wmgr + 12), SCREEN_H as u16, "bounds.bottom");
    assert_eq!(m.bus.read16(wmgr + 14), SCREEN_W as u16, "bounds.right");
    // Nothing of the system lies in the picture: BufPtr is at or below it.
    assert!(m.bus.read32(0x10C) <= MAIN, "BufPtr");
    // The menu bar: white, with a black line under it.
    let fb = m.framebuffer();
    let row = |y: usize| &fb.data[y * 64..(y + 1) * 64];
    let black: u32 = (0..19).flat_map(row).map(|b| b.count_ones()).sum();
    assert!(black < 19 * 512 / 5, "a white menu bar, {black} black");
    // (Away from the left end, where the pointer rests.)
    assert!(row(19)[8..56].iter().all(|&b| b == 0xFF), "its lower edge");
}

#[test]
fn system_608_draws_in_the_main_screen_buffer() {
    let Some(mut m) = classic() else { return };
    let Ok(disk) = mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")) else {
        return;
    };
    m.mount_floppy(disk, true);
    draws_in_the_main_buffer(&mut m);
}

#[test]
fn system_701_draws_in_the_main_screen_buffer() {
    let Some(mut m) = classic() else { return };
    let Ok(disk) = mac_core::fixtures::read(repo("disks/System_7.0.1.hda")) else {
        return;
    };
    // The image is read into memory: the file is not written.
    m.attach_scsi_disk(0, disk);
    draws_in_the_main_buffer(&mut m);
}
