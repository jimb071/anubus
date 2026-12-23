//! The JIT against the interpreter on a real start-up: two Beige G3s, one
//! compiled and one interpreted, run side by side (`CD=image` optional, on
//! the second ATA cell), compared every `STEP` instructions (default 4096);
//! at the first difference both states are printed. `cargo run --release
//! -p ppc-g3 --example g3_jitcheck -- [ROM]`, env `MAXM` (millions, default
//! 3000).

use ppc_g3::BeigeG3;

fn machine(rom: &[u8], jit: bool) -> BeigeG3 {
    let mut m = BeigeG3::new(64);
    m.cpu.use_jit = jit;
    if let Ok(path) = std::env::var("CD") {
        m.bus
            .attach_cdrom(1, 0, Some(std::fs::read(path).expect("CD")));
    }
    assert!(m.load_rom(rom));
    m
}

fn main() {
    let rom_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "roms/PowerPC/PowerMacG3_78F57389.rom".into());
    let rom = std::fs::read(rom_path).expect("ROM");
    let num = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let step = num("STEP", 4096);
    let max = num("MAXM", 3000) * 1_000_000;
    let (mut a, mut b) = (machine(&rom, true), machine(&rom, false));
    let mut done = 0;
    while done < max {
        a.run(step);
        b.run(step);
        done += step;
        let s = |c: &ppc_core::Cpu| {
            (
                c.pc, c.gpr, c.cr, c.xer, c.lr, c.ctr, c.msr, c.srr0, c.srr1, c.dec, c.tb,
            )
        };
        if s(&a.cpu) != s(&b.cpu) {
            println!("differ after {done} instructions");
            for (name, m) in [("jit", &a), ("int", &b)] {
                let c = &m.cpu;
                println!(
                    "{name}: pc {:08X} lr {:08X} ctr {:08X} cr {:08X} msr {:08X} srr0 {:08X} dec {:08X} tb {}",
                    c.pc, c.lr, c.ctr, c.cr, c.msr, c.srr0, c.dec, c.tb
                );
                println!("{name}: gpr {:08X?}", c.gpr);
            }
            return;
        }
        if done % (1 << 28) == 0 {
            let same = a.bus.ram == b.bus.ram;
            println!("{} M: same (RAM same {same})", done / 1_000_000);
            if !same {
                return;
            }
        }
    }
    println!("no difference in {} M", max / 1_000_000);
}
