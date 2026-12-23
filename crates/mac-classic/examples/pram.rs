//! Boot with blank PRAM and print the PRAM the ROM initialises.
use mac_classic::Mac68k;
use mac_core::Machine;

fn main() {
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    for _ in 0..600 {
        m.step_frame();
    }
    let p = &m.bus.rtc.pram;
    println!("{:02X?}", &p[..0x20]);
    let extra: Vec<_> = p
        .iter()
        .enumerate()
        .skip(0x20)
        .filter(|(_, b)| **b != 0)
        .collect();
    println!("nonzero beyond 0x20: {extra:02X?}");
}
