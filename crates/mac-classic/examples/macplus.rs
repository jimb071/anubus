//! Run a Macintosh Plus headlessly. Usage:
//!   cargo run --release -p mac-classic --example macplus -- [frames] [out.png]
//! Environment:
//! - `ROM` (default `roms/68000/MacPlus_v3_4D1F8172.rom`; any of the three
//!   Plus ROMs runs);
//! - `RAM_KB` (1024, 2048, 2560 or 4096; default 4096);
//! - `HDA` (a hard disk image for SCSI ID 0);
//! - `FD1` (the internal drive's disk: the start-up disk without `HDA`,
//!   inserted when the Finder runs with it);
//! - `KEYS` (ADB key codes in hex, comma-separated, each held for 10
//!   frames once the Finder runs; the `KeyMap` bits seen while each is
//!   down are printed).
//!
//! With the Finder running it also moves the mouse, checking the pointer,
//! and saves the machine's state and runs it on from a fresh machine.
//!
//! The disks are read into memory: the files are never written.

use mac_classic::{Guest68k, Mac68k, Model};
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;

/// The key codes whose bits are set in the Toolbox's `KeyMap` ($174).
fn keymap(m: &mut Mac68k) -> Vec<u8> {
    (0u8..128)
        .filter(|&k| m.bus.read8(0x174 + u32::from(k >> 3)) & (1 << (k & 7)) != 0)
        .collect()
}

fn main() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
    let mut args = std::env::args().skip(1);
    let frames: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let out = args.next().unwrap_or_else(|| "target/macplus.png".into());
    let rom_path = std::env::var("ROM")
        .unwrap_or_else(|_| format!("{root}roms/68000/MacPlus_v3_4D1F8172.rom"));
    let rom = std::fs::read(&rom_path).expect("read ROM");
    let ram_kb: usize = std::env::var("RAM_KB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4096);
    let mut m = Mac68k::new(Model::MacPlus, rom, ram_kb * 1024);
    m.set_clock_unix(536_457_600); // 1987-01-01
    m.connect_external_drive();
    println!(
        "ROM {:08X}, {} KB RAM, floppy hooks {}",
        mac_classic::media68k::rom_id(&m.bus.rom),
        ram_kb,
        if m.hle_active() { "on" } else { "off" }
    );
    let hda = std::env::var("HDA").ok();
    if let Some(p) = &hda {
        m.attach_scsi_disk(0, std::fs::read(p).expect("hard disk"));
    }
    if let Ok(p) = std::env::var("FD1") {
        let disk = std::fs::read(p).expect("floppy");
        if hda.is_some() {
            assert!(m.queue_floppy(1, disk), "the disk fits an 800K drive");
        } else {
            assert!(m.mount_floppy(disk, false), "the disk fits an 800K drive");
        }
    }
    let keys: Vec<u8> = std::env::var("KEYS")
        .map(|s| {
            s.split(',')
                .filter_map(|k| u8::from_str_radix(k.trim(), 16).ok())
                .collect()
        })
        .unwrap_or_default();
    let mut finder_at = None;
    for f in 0..frames {
        m.step_frame();
        if finder_at.is_none() && m.finder_running() {
            finder_at = Some(f + 1);
            println!("Finder at frame {}", f + 1);
        }
        if f % 300 == 299 || f == frames - 1 {
            let finder = m.finder_running();
            let (mem_top, scrn_base) = (m.bus.read32(0x108), m.bus.read32(0x824));
            println!(
                "frame {:5} pc={:06X} overlay={} fd-reads={} finder={} MemTop={:06X} ScrnBase={:06X} kbd={:02X?}",
                f + 1,
                m.cpu.pc,
                m.bus.overlay,
                m.sony_log.len(),
                finder,
                mem_top & 0xFF_FFFF,
                scrn_base & 0xFF_FFFF,
                &m.bus.keyboard.commands[m.bus.keyboard.commands.len().saturating_sub(4)..],
            );
        }
        if m.fault().is_some() {
            println!("halted at frame {f}");
            break;
        }
    }
    if finder_at.is_some() {
        for &k in &keys {
            m.key_event(k, true);
            let mut seen = Vec::new();
            for _ in 0..10 {
                m.step_frame();
                seen = keymap(&mut m);
            }
            m.key_event(k, false);
            for _ in 0..10 {
                m.step_frame();
            }
            println!(
                "key {k:02X}: KeyMap while down {seen:02X?}, after {:02X?}",
                keymap(&mut m)
            );
        }
        // The mouse: the Toolbox's raw position (`RawMouse`, $82C) follows
        // the quadrature counts, 60 right and 40 down.
        let before = (m.bus.read16(0x82C), m.bus.read16(0x82E));
        for _ in 0..20 {
            m.mouse_move(3, 2);
            m.step_frame();
        }
        for _ in 0..10 {
            m.step_frame();
        }
        let after = (m.bus.read16(0x82C), m.bus.read16(0x82E));
        println!("mouse: RawMouse (v,h) {before:?} -> {after:?}");
        // Save, restore into a fresh machine, and run on.
        let state = m.save_state();
        let mut r = Mac68k::new(Model::MacPlus, m.bus.rom.clone(), ram_kb * 1024);
        r.load_state(&state).expect("load state");
        for _ in 0..120 {
            r.step_frame();
        }
        let (pc, finder, fault) = (r.cpu.pc, r.finder_running(), r.fault().is_some());
        println!(
            "state: {} bytes, restored pc={pc:06X} finder={finder} fault={fault}",
            state.len()
        );
        if hda.is_some() {
            let vols = m.mounted_volumes();
            println!("volumes: {vols:?}");
        }
    }
    std::fs::write(&out, framebuffer_png(&m.framebuffer())).expect("write png");
    println!("wrote {out}");
}
