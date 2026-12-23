//! Boot with a floppy inserted and report IWM/Sony activity.
use mac_classic::Mac68k;
use mac_core::Machine;

fn main() {
    let path = std::env::args().nth(1).expect("disk image");
    let frames: u32 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(900);
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    m.insert_floppy(0, std::fs::read(path).unwrap());
    for _ in 0..frames {
        m.step_frame();
    }
    println!(
        "pc={:06X} iwm sense counts {:?}",
        m.cpu.pc, m.bus.iwm.sense_count
    );
    println!("sony requests: {}", m.sony_log.len());
    for r in m.sony_log.iter().take(20) {
        println!(
            "  trap={:04X} drive={} pos={} count={} buf={:06X}",
            r.0, r.1, r.2, r.3, r.4
        );
    }
}
