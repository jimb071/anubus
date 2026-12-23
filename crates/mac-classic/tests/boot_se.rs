//! Headless boot of the Macintosh SE ROM (skipped if the ROM is absent).
//!
//! Expected timeline (the CPU is cycle-accurate, so this is hardware-like):
//! RAM test (~2.5 s per MB of RAM), ADB/RTC/SCSI init, grey desktop with a
//! cursor, a ~15 s wait for a SCSI boot disk, then the flashing floppy icon.

use mac_classic::Mac68k;
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;
use std::path::PathBuf;

fn rom() -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/MacSE_B2E362A8.rom");
    mac_core::fixtures::read(p).ok()
}

/// Screen bytes around the disk icon (centred on the 512x342 screen).
fn icon_region(m: &Mac68k) -> Vec<u8> {
    let fb = m.framebuffer();
    let mut out = Vec::new();
    for y in 140..180 {
        let row = &fb.data[(y * fb.stride) as usize..];
        out.extend_from_slice(&row[240 / 8..272 / 8]);
    }
    out
}

fn dump(m: &Mac68k, name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let _ = std::fs::write(dir.join(name), framebuffer_png(&m.framebuffer()));
}

#[test]
fn se_boots_to_flashing_disk_icon() {
    let Some(rom) = rom() else {
        return;
    };
    // 1 MB keeps the ROM's RAM test short (4 MB works too, ~3x longer).
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    assert!(m.bus.overlay, "overlay is on at reset");

    let mut baseline: Option<Vec<u8>> = None;
    let mut icon_samples = 0;
    for frame in 1..=1700u32 {
        m.step_frame();
        if frame == 400 {
            // Past the RAM test: the overlay is gone, the VBlank interrupt is
            // ticking the OS clock, and QuickDraw has painted the grey pattern.
            assert!(!m.bus.overlay, "ROM space access clears the boot overlay");
            let ticks = m.bus.read32(0x16A);
            assert!(ticks > 20, "Ticks should advance with VBlank, got {ticks}");
            let black: u32 = m.framebuffer().data.iter().map(|b| b.count_ones()).sum();
            assert!(
                black > 80_000,
                "grey desktop pattern expected, black={black}"
            );
            baseline = Some(icon_region(&m));
            dump(&m, "se_desktop.png");
        }
        if frame > 400 && frame % 10 == 0 && baseline.as_ref() != Some(&icon_region(&m)) {
            icon_samples += 1;
            dump(&m, &format!("se_icon_{}.png", icon_samples.min(3)));
        }
    }
    assert!(baseline.is_some());
    assert!(
        icon_samples >= 2,
        "the flashing disk icon should appear (saw {icon_samples} changed samples)"
    );
    assert_eq!(
        m.bus.adb.commands.first().copied(),
        Some(0x00),
        "ADB reset is sent first"
    );
    assert!(m.bus.adb.commands.len() > 10, "the ADB bus scan ran");
}

#[test]
fn memory_test_passes_without_sad_mac() {
    let Some(rom) = rom() else {
        return;
    };
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    for _ in 0..350 {
        m.step_frame();
    }
    let pc = m.cpu.pc;
    assert!(
        (0x40_0000..0x44_0000).contains(&pc),
        "running in ROM, pc={pc:06X}"
    );
    assert_ne!(m.cpu.d[7] & 0xFFFF, 0xF, "no Sad Mac error code");
}

#[test]
fn startup_chime_comes_out_of_the_sound_buffer() {
    let Some(rom) = rom() else {
        return;
    };
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    let mut pcm = Vec::new();
    for _ in 0..150 {
        m.step_frame();
        m.drain_audio(&mut pcm);
    }
    // 370 samples per frame at 22,254.5 Hz.
    assert_eq!(pcm.len(), 150 * 370);
    let peak = pcm.iter().map(|s| i32::from(*s).abs()).max().unwrap();
    assert!(
        peak > 1000,
        "the SE startup tone should be audible, peak={peak}"
    );
    // A tone, not noise: a few hundred Hz means ~hundreds of zero crossings
    // in the loudest 0.18 s window.
    let win = 4000;
    let start = (0..pcm.len() - win)
        .step_by(370)
        .max_by_key(|&i| {
            pcm[i..i + win]
                .iter()
                .map(|s| i32::from(*s).abs())
                .sum::<i32>()
        })
        .unwrap();
    let crossings = pcm[start..start + win]
        .windows(2)
        .filter(|w| (w[0] < 0) != (w[1] < 0))
        .count();
    assert!(
        (100..600).contains(&crossings),
        "zero crossings {crossings}"
    );
}
