//! Run a Macintosh 128K or 512K headlessly. Usage:
//!   cargo run --release -p mac-classic --example mac128k -- [frames] [out.png]
//! Environment:
//! - `ROM` (default `roms/68000/Mac128-512_28BA61CE.rom`);
//! - `RAM_KB` (128 or 512, default 512);
//! - `DISK` (the internal drive's disk: raw, Disk Copy 4.2, or either in
//!   MacBinary; default `disks/New folder/System Disk.image.bin`);
//! - `DISK2` (the external drive's disk, inserted when the Finder is up).
//!
//! The disks are read into memory: the files are never written.

use mac_classic::{Mac68k, Model};
use mac_core::image::framebuffer_png;
use mac_core::Machine;

fn main() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
    let mut args = std::env::args().skip(1);
    let frames: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1200);
    let out = args.next().unwrap_or_else(|| "target/mac128k.png".into());
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| format!("{root}{d}"));
    let rom = std::fs::read(env("ROM", "roms/68000/Mac128-512_28BA61CE.rom")).expect("read ROM");
    let ram_kb: usize = std::env::var("RAM_KB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(512);
    let mut m = Mac68k::new(Model::Mac128K, rom, ram_kb * 1024);
    m.set_clock_unix(457_920_000); // 1984-07-07
    let disk = std::fs::read(env("DISK", "disks/New folder/System Disk.image.bin")).expect("disk");
    assert!(m.mount_floppy(disk, false), "the disk fits a 400K drive");
    if let Ok(p) = std::env::var("DISK2") {
        m.connect_external_drive();
        assert!(m.queue_floppy2(std::fs::read(p).expect("disk 2")));
    }
    for f in 0..frames {
        m.step_frame();
        if f % 60 == 59 || f == frames - 1 {
            let finder = m.finder_running();
            println!(
                "frame {:4} pc={:06X} sr={:04X} overlay={} reads={} finder={} kbd={:02X?}",
                f + 1,
                m.cpu.pc,
                m.cpu.sr(),
                m.bus.overlay,
                m.sony_log.len(),
                finder,
                &m.bus.keyboard.commands[m.bus.keyboard.commands.len().saturating_sub(4)..],
            );
        }
        if m.fault().is_some() {
            println!("halted at frame {f}");
            break;
        }
    }
    std::fs::write(&out, framebuffer_png(&m.framebuffer())).expect("write png");
    println!("wrote {out}");
}
