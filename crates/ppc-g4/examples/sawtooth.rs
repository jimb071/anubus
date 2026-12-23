//! Diagnostics runner for the Sawtooth G4: `cargo run --release -p ppc-g4
//! --example sawtooth -- [ROM] [Minstr]`.

use std::collections::HashMap;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn hex(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches("0x"), 16).expect("hex")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom".into());
    let minstr: f64 = args.get(2).map_or(10.0, |s| s.parse().expect("number"));
    let image = std::fs::read(&rom).expect("ROM");
    let ram: usize = env("RAM_MB").map_or(128, |s| s.parse().unwrap());
    let mut m = ppc_g4::Sawtooth::new(ram);
    assert!(m.load_rom(&image), "1 MB ROM");
    let total = (minstr * 1e6) as u64;
    let trace = env("TRACE").map(|s| s.parse::<u64>().unwrap());
    let brk = env("BREAK").map(|s| hex(&s));
    let mut hist: HashMap<u32, u64> = HashMap::new();
    let pchist = env("PCHIST").is_some();
    let mut last = std::collections::VecDeque::new();
    let iolog: Option<usize> = env("IOLOG").map(|s| s.parse().unwrap());
    m.bus.log_io = true;
    let mut printed = 0usize;
    let iocount = env("IOCOUNT").is_some();
    let filt: Option<(u32, u32)> = env("IOFILTER").map(|s| {
        let (a, b) = s.split_once('-').expect("lo-hi");
        (hex(a), hex(b))
    });
    let mut counts: HashMap<(u32, bool), u64> = HashMap::new();
    let mut last_val: HashMap<(u32, bool), (u32, u32)> = HashMap::new();
    let iofrom: u64 = env("IOFROM").map_or(0, |s| (s.parse::<f64>().unwrap() * 1e6) as u64);
    let skip_pc: Vec<u32> = env("IOSKIP").map_or(Vec::new(), |s| s.split(',').map(hex).collect());
    for i in 0..total {
        let pc = m.cpu.pc;
        if pchist {
            *hist.entry(pc).or_insert(0) += 1;
        }
        last.push_back(pc);
        if last.len() > 64 {
            last.pop_front();
        }
        if trace.is_some_and(|t| i < t) {
            println!(
                "{pc:08X} msr {:08X} lr {:08X} r3 {:08X}",
                m.cpu.msr, m.cpu.lr, m.cpu.gpr[3]
            );
        }
        if brk == Some(pc) {
            println!("break at {pc:08X} after {i}");
            break;
        }
        let n = m.bus.log.len();
        m.cpu.step(&mut m.bus);
        m.bus.advance(1);
        m.cpu.ext_irq = m.bus.keylargo.mpic.irq();
        if iolog.is_some_and(|max| printed < max) && !skip_pc.contains(&pc) && i >= iofrom {
            for a in &m.bus.log[n..] {
                if filt.is_some_and(|(lo, hi)| a.pa < lo || a.pa > hi) {
                    continue;
                }
                printed += 1;
                println!(
                    "io {}{} {:08X} = {:0w$X} pc {pc:08X} lr {:08X} @{i}",
                    if a.write { "W" } else { "R" },
                    a.size,
                    a.pa,
                    a.value,
                    m.cpu.lr,
                    w = 2 * a.size as usize
                );
            }
        }
        if iocount && i >= iofrom {
            for a in &m.bus.log[n..] {
                *counts.entry((a.pa, a.write)).or_insert(0u64) += 1;
                last_val.insert((a.pa, a.write), (a.value, pc));
            }
        }
        if m.bus.log.len() > 500_000 {
            m.bus.log.clear();
        }
    }
    println!(
        "pc {:08X} msr {:08X} lr {:08X} ctr {:08X} instr {}",
        m.cpu.pc, m.cpu.msr, m.cpu.lr, m.cpu.ctr, m.cpu.instructions
    );
    for (i, r) in m.cpu.gpr.iter().enumerate() {
        print!("r{i}={r:08X} ");
        if i % 8 == 7 {
            println!();
        }
    }
    println!(
        "last pcs: {}",
        last.iter()
            .map(|p| format!("{p:08X}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    if let Some(path) = env("DUMPRAM") {
        std::fs::write(&path, &m.bus.ram).expect("dump");
        println!("RAM written to {path}");
    }
    let kl = &m.bus.keylargo;
    println!("console A: {:?}", String::from_utf8_lossy(&kl.console));
    println!("console B: {:?}", String::from_utf8_lossy(&kl.console_b));
    println!("pmu packets: {}", kl.pmu.history.len());
    for (p, r) in kl
        .pmu
        .history
        .iter()
        .take(env("PMUN").map_or(40, |s| s.parse().unwrap()))
    {
        println!("  pmu {:02X?} -> {:02X?}", p, r);
    }
    println!("uni-n i2c transfers: {}", m.bus.uni_n_i2c.log.len());
    for t in m
        .bus
        .uni_n_i2c
        .log
        .iter()
        .take(env("I2CN").map_or(20, |s| s.parse().unwrap()))
    {
        println!("  i2c port {} addr {:02X} sub {:02X}", t.0, t.1, t.2);
    }
    println!("keylargo i2c transfers: {}", m.bus.keylargo.i2c.log.len());
    for t in m
        .bus
        .keylargo
        .i2c
        .log
        .iter()
        .take(env("I2CN").map_or(20, |s| s.parse().unwrap()))
    {
        println!("  kl i2c port {} addr {:02X} sub {:02X}", t.0, t.1, t.2);
    }
    println!("rom writes: {}", m.bus.rom_writes.len());
    for a in m
        .bus
        .rom_writes
        .iter()
        .take(env("ROMWN").map_or(40, |s| s.parse().unwrap()))
    {
        println!("  romw{} {:08X} = {:X}", a.size, a.pa, a.value);
    }
    println!("unmapped (first {}):", m.bus.unmapped.len().min(40));
    for a in m.bus.unmapped.iter().take(40) {
        println!(
            "  {}{} {:08X} = {:X}",
            if a.write { "W" } else { "R" },
            a.size,
            a.pa,
            a.value
        );
    }
    if iocount {
        let mut v: Vec<_> = counts.into_iter().collect();
        v.sort();
        for ((pa, w), n) in v {
            let (val, pc) = last_val[&(pa, w)];
            println!(
                "count {} {pa:08X} x{n} last {val:08X} pc {pc:08X}",
                if w { "W" } else { "R" }
            );
        }
    }
    if pchist {
        let mut v: Vec<_> = hist.into_iter().collect();
        v.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        for (pc, n) in v.iter().take(30) {
            println!("{pc:08X} {n}");
        }
    }
}
