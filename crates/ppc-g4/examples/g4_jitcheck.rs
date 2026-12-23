//! The JIT against the interpreter on a real start-up: two Sawtooths, one
//! compiled and one interpreted, run side by side from the Mac OS 9.2.2 CD
//! (`CD=image`, optional), compared every `STEP` instructions (default
//! 4096); at the first difference both states are printed. `cargo run
//! --release -p ppc-g4 --example g4_jitcheck -- [ROM]`, env `MAXM` (millions,
//! default 3000), `FROM` (millions to run before comparing).

fn machine(rom: &[u8], jit: bool) -> ppc_g4::Sawtooth {
    let mut m = ppc_g4::Sawtooth::new(128);
    m.bus.mips = 100;
    m.cpu.use_jit = jit;
    assert!(m.load_rom(rom));
    m.bus.attach_rage128_as(0x524C);
    if let Ok(path) = std::env::var("CD") {
        m.attach_cdrom(1, 0, Some(std::fs::read(path).expect("CD")));
    }
    m
}

fn main() {
    let rom_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom".into());
    let rom = std::fs::read(rom_path).expect("ROM");
    let num = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let step = num("STEP", 4096);
    let max = num("MAXM", 3000) * 1_000_000;
    let from = num("FROM", 0) * 1_000_000;
    let (mut a, mut b) = (machine(&rom, true), machine(&rom, false));
    a.run(from);
    b.run(from);
    let t = std::time::Instant::now();
    let mut done = from;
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
                    "{name}: pc {:08X} lr {:08X} ctr {:08X} cr {:08X} xer {:08X} msr {:08X} srr0 {:08X} srr1 {:08X} dec {:08X} tb {}",
                    c.pc, c.lr, c.ctr, c.cr, c.xer, c.msr, c.srr0, c.srr1, c.dec, c.tb
                );
                println!("{name}: gpr {:08X?}", c.gpr);
            }
            return;
        }
        if done % 100_000_000 == 0 {
            let ram_same = a.bus.ram == b.bus.ram;
            println!(
                "{} M: same (RAM same {ram_same}) {:.1} s",
                done / 1_000_000,
                t.elapsed().as_secs_f64()
            );
            if !ram_same {
                let first = a
                    .bus
                    .ram
                    .iter()
                    .zip(&b.bus.ram)
                    .position(|(x, y)| x != y)
                    .unwrap();
                println!(
                    "first RAM difference at {first:08X}: jit {:02X?} int {:02X?}",
                    &a.bus.ram[first..first + 8],
                    &b.bus.ram[first..first + 8]
                );
                return;
            }
        }
    }
    println!("no difference in {} M", max / 1_000_000);
}
