//! Attach a synthetic SCSI disk and show what the ROM asks of it.
use mac_classic::Mac68k;
use mac_core::Machine;

fn main() {
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    let mut img = vec![0u8; 4 * 1024 * 1024];
    img[0] = 0x45; // 'ER' driver descriptor map signature
    img[1] = 0x52;
    img[2] = 0x02; // block size 512
    m.attach_scsi_disk(0, img);
    for f in 0..1500 {
        m.step_frame();
        if f % 300 == 299 {
            println!(
                "frame {}: {} SCSI commands, pc={:06X}",
                f + 1,
                m.bus.scsi.commands.len(),
                m.cpu.pc
            );
        }
    }
    for c in m.bus.scsi.commands.iter().take(12) {
        println!("  {:02X?}", c);
    }
}
