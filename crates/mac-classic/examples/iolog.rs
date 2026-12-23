//! Log device accesses (pc, addr, value) from boot.
use mac_classic::Mac68k;

fn main() {
    let skip: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let n: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(150);
    let steps: usize = std::env::args()
        .nth(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(3_000_000);
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, 0x40_0000);
    if let Ok(path) = std::env::var("DISK") {
        use mac_core::Machine;
        m.insert_floppy(0, std::fs::read(path).unwrap());
    }
    if std::env::var("SCSI").is_ok() {
        m.attach_scsi_disk(0, {
            let mut i = vec![0u8; 4 << 20];
            i[0] = 0x45;
            i[1] = 0x52;
            i[2] = 2;
            i
        });
    }
    m.bus.io_log_limit = skip + n;
    for _ in 0..steps {
        m.step();
        if m.bus.io_log.len() >= skip + n {
            break;
        }
    }
    let mut last = String::new();
    let mut rep = 0;
    for (pc, a, v, w) in m.bus.io_log.iter().skip(skip) {
        let line = format!("{pc:06X} {} {a:06X} {v:02X}", if *w { "W" } else { "R" });
        if line == last {
            rep += 1;
            continue;
        }
        if rep > 0 {
            println!("   (x{rep} more)");
            rep = 0;
        }
        println!("{line}");
        last = line;
    }
    if rep > 0 {
        println!("   (x{rep} more)");
    }
}
