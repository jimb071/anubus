//! Does the IIci guest cursor follow mouse deltas? Prints MTemp/RawMouse/CrsrPos.
use mac_classic::mac2::MacIIci;
use mac_core::Machine;
fn main() {
    let rom = std::fs::read("roms/68020-68030/MacIIci_368CADFE.rom").unwrap();
    let hda = std::fs::read("disks/System_7.0.1.hda").unwrap();
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    for _ in 0..6000 {
        m.step_frame();
    }
    let show = |m: &mut MacIIci, tag: &str| {
        let off = m.cpu.mmu.test(&mut m.bus, 0, 5, false).1.phys as usize;
        let w = |a: usize| i16::from_be_bytes([m.bus.ram[off + a], m.bus.ram[off + a + 1]]);
        println!(
            "{tag}: MTemp v,h=({},{}) RawMouse=({},{}) Mouse=({},{})",
            w(0x828),
            w(0x82A),
            w(0x82C),
            w(0x82E),
            w(0x830),
            w(0x832)
        );
    };
    show(&mut m, "before");
    for i in 0..30 {
        m.mouse_move(5, 3);
        m.step_frame();
        if i % 10 == 9 {
            show(&mut m, "moving");
        }
    }
    for _ in 0..60 {
        m.step_frame();
    }
    show(&mut m, "after");
    println!("adb: {:?}", m.bus.adb.int_level());
}
