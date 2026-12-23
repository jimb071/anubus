//! Find the IIci's .Sony driver after the Finder is up: unit table entry 4,
//! its DCE and the driver header, plus the drive queue.
use mac_classic::mac2::MacIIci;
use mac_core::Machine;
use mac_cpu_68k::Bus;
fn main() {
    let rom = std::fs::read("roms/68020-68030/MacIIci_368CADFE.rom").unwrap();
    let hda = std::fs::read("disks/System_7.0.1.hda").unwrap();
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    for _ in 0..6000 {
        m.step_frame();
    }
    let off = m.cpu.mmu.test(&mut m.bus, 0, 5, false).1.phys;
    let l = |m: &mut MacIIci, a: u32| m.bus.read32(off + (a & 0xFF_FFFF));
    let w = |m: &mut MacIIci, a: u32| m.bus.read16(off + (a & 0xFF_FFFF));
    let ut = l(&mut m, 0x11C);
    println!("UTableBase={ut:08X}");
    for unit in 0..8u32 {
        let h = l(&mut m, ut + 4 * unit);
        let dce = if h != 0 { l(&mut m, h) } else { 0 };
        if dce != 0 {
            let drvr = l(&mut m, dce); // dCtlDriver
            let flags = w(&mut m, dce + 4);
            println!("unit {unit}: handle {h:08X} DCE {dce:08X} dCtlDriver {drvr:08X} flags {flags:04X} refnum {:04X}", w(&mut m, dce + 0x18));
        }
    }
    println!(
        "$DD0..: {:02X} {:02X} {:02X} {:02X}",
        m.bus.read8(off + 0xDD0),
        m.bus.read8(off + 0xDD1),
        m.bus.read8(off + 0xDD2),
        m.bus.read8(off + 0xDD3)
    );
    for a in (0x242u32..=0x24C).step_by(4) {
        println!("lowmem {a:03X} = {:08X}", l(&mut m, a));
    }
    // Drive queue
    let mut q = l(&mut m, 0x30A);
    for _ in 0..8 {
        if q == 0 {
            break;
        }
        println!(
            "drive queue elem {q:08X}: drive {} refnum {:04X} fsid {} flags {:08X}",
            w(&mut m, q + 6),
            w(&mut m, q + 8),
            w(&mut m, q + 10),
            l(&mut m, q - 4)
        );
        q = l(&mut m, q);
    }
}
