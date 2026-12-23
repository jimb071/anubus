//! Boot with a blank partitioned disk and count ROM reset-vector entries.
//! env: ROM=se|classic ID0=blank|hda ID1=blank
use mac_classic::{Mac68k, Model};
use mac_core::Machine;
use mac_cpu_68k::Bus;

fn main() {
    let classic = std::env::var("ROM").is_ok_and(|v| v == "classic");
    let root = env!("CARGO_MANIFEST_DIR");
    let rom = std::fs::read(format!(
        "{root}/../../roms/{}",
        if classic {
            "MacClassic_A49F9914.rom"
        } else {
            "MacSE_B2E362A8.rom"
        }
    ))
    .unwrap();
    let drv = std::fs::read(format!("{root}/../../disks/apple_scsi_driver.bin")).unwrap();
    let mut m = Mac68k::new(
        if classic { Model::Classic } else { Model::Se },
        rom,
        4 << 20,
    );
    if std::env::var("EXT").is_ok() {
        m.connect_external_drive();
    }
    if let Ok(v) = std::env::var("CLOCK") {
        m.set_clock_unix(v.parse().unwrap());
    }
    for (id, var) in [(0u8, "ID0"), (1, "ID1")] {
        match std::env::var(var).as_deref() {
            Ok("blank") => m.attach_scsi_disk(id, mac_core::hda::blank_hda_unformatted(&drv, 20)),
            Ok("hda") => m.attach_scsi_disk(
                id,
                std::fs::read(format!("{root}/../../disks/System_7.0.1.hda")).unwrap(),
            ),
            Ok(path) if path.starts_with("file:") => {
                m.attach_scsi_disk(id, std::fs::read(&path[5..]).unwrap());
            }
            _ => {}
        }
    }
    if let Ok(f) = std::env::var("FLOPPY1") {
        assert!(m.mount_floppy(std::fs::read(f).unwrap(), false));
    }
    if let Ok(f) = std::env::var("FLOPPY2") {
        assert!(m.queue_floppy2(std::fs::read(f).unwrap()));
    }
    let entry = m.bus.read32(0x40_0004) & 0x00FF_FFFF;
    let mut resets = 0;
    let mut last = 0;
    let frames: u32 = std::env::var("FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000);
    for f in 0..frames {
        let mut cycles = 0u32;
        while cycles < 130_000 {
            if m.cpu.pc == entry && last != f + 1 {
                resets += 1;
                last = f + 1;
                println!("reset entry at frame {f}");
            }
            cycles += m.step();
        }
        m.vblank();
        if [1500, 3000, 6000, 9000].contains(&f) {
            let _ = std::fs::write(
                format!("target/bb_{f}.png"),
                mac_core::image::framebuffer_png(&m.framebuffer()),
            );
            println!("frame {f}: pc={:06X} sr={:04X}", m.cpu.pc, m.cpu.sr());
        }
    }
    println!(
        "entry {entry:06X}: {resets} entries; finder={}",
        m.finder_running()
    );
    println!("PRAM {:02X?}", &m.pram()[..20]);
}
