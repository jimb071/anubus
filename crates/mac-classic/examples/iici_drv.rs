//! Log every call of the card's video driver (entry, csCode, params).
use mac_classic::mac2::MacIIci;
use mac_core::Machine;
fn main() {
    let rom = std::fs::read("roms/68020-68030/MacIIci_368CADFE.rom").unwrap();
    let hda = std::fs::read("disks/System_7.0.1.hda").unwrap();
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    m.install_card("C", "anubus-gfx", 4096);
    let name = b".Display_Video_Anubus_GFX";
    let mut f = 0;
    let mut base = None;
    while base.is_none() && f < 3000 {
        m.step_frame();
        f += 1;
        base = m
            .bus
            .ram
            .windows(name.len())
            .position(|w| w == name)
            .map(|i| i as u32 - 19);
    }
    let b = base.expect("driver loaded");
    let ent: Vec<u32> = (4..9)
        .map(|i| {
            b + u32::from(u16::from_be_bytes([
                m.bus.ram[b as usize + 2 * i],
                m.bus.ram[b as usize + 2 * i + 1],
            ]))
        })
        .collect();
    println!("driver at {b:X} after {f} frames; entries open/prime/ctl/status/close = {ent:X?}");
    let names = ["open", "prime", "ctl", "status", "close"];
    let mut cyc = 0u64;
    for _ in 0..(1200u64 * 416_666) {
        let pc = m.cpu.pc & 0xFF_FFFF;
        if let Some(i) = ent.iter().position(|&e| e == pc) {
            let a0 = m.cpu.a[0];
            let cs = m.bus.l16(a0 + 26);
            let p = m.bus.l32(a0 + 28) & 0xFF_FFFF;
            let words: Vec<u16> = (0..6).map(|k| m.bus.l16(p + 2 * k)).collect();
            println!(
                "frame ~{}: {} csCode {} csParam {:06X} words {:04X?}",
                f, names[i], cs, p, words
            );
        }
        cyc += u64::from(m.step());
        if cyc >= 416_666 {
            cyc -= 416_666;
            m.vblank();
            f += 1;
        }
    }
}
