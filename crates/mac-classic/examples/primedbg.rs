//! Report calls into the Classic .Sony driver's Prime routine.
use mac_classic::Mac68k;
use mac_cpu_68k::Bus;

fn main() {
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacClassic_A49F9914.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_classic(rom, 0x10_0000);
    {
        use mac_core::Machine;
        m.insert_floppy(0, std::fs::read(std::env::var("DISK").unwrap()).unwrap());
    }
    let mut acc = 0u32;
    let mut n = 0;
    for _ in 0..400_000_000u64 {
        if m.cpu.pc == 0x434B7C {
            let a0 = m.cpu.a[0];
            println!(
                "Prime: a0={a0:08X} trap={:04X} vref={} buf={:08X} count={} pos={}",
                m.bus.read16(a0 + 6),
                m.bus.read16(a0 + 22),
                m.bus.read32(a0 + 32),
                m.bus.read32(a0 + 36),
                m.bus.read32(a0 + 46)
            );
            n += 1;
            if n > 5 {
                break;
            }
        }
        acc += m.step();
        if acc >= 130_240 {
            acc -= 130_240;
            m.vblank();
        }
    }
    println!("iwm sense counts {:?}", m.bus.iwm.sense_count);
}
