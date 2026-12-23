//! Diagnostics that step the processor and watch it: `IOPC`, `PCHIST`,
//! `FINDGRACKLE`, `FINDIO`, `WATCHR`, `BREAK`, `SPRHIST`, `OPHIST`,
//! `BENCH`.

use ppc_g3::BeigeG3;

/// Run the first of this file's diagnostics that the environment asks
/// for; false when it asks for none.
pub fn run(m: &mut BeigeG3, m_instr: u64) -> bool {
    io_pc(m)
        || pc_hist(m)
        || find_grackle(m, m_instr)
        || find_io(m, m_instr)
        || watch_register(m, m_instr)
        || breakpoint(m, m_instr)
        || spr_hist(m)
        || op_hist(m)
        || bench(m)
}

/// IOPC=addr (with PCHIST=skipM): the instructions that read or write
/// this I/O address during the 3 million instructions after the skip.
fn io_pc(m: &mut BeigeG3) -> bool {
    if let (Ok(addr), Ok(skip)) = (std::env::var("IOPC"), std::env::var("PCHIST")) {
        let addr = u32::from_str_radix(addr.trim_start_matches("0x"), 16).unwrap();
        m.bus.trace_io = true;
        m.run(skip.parse::<u64>().unwrap() * 1_000_000);
        let count = |m: &BeigeG3| {
            m.bus.io_counts.get(&(addr, false)).copied().unwrap_or(0)
                + m.bus.io_counts.get(&(addr, true)).copied().unwrap_or(0)
        };
        let mut h = std::collections::HashMap::new();
        for _ in 0..3_000_000u64 {
            let (pc, lr, before) = (m.cpu.pc, m.cpu.lr, count(m));
            m.run(1);
            if count(m) != before {
                *h.entry((pc, lr)).or_insert(0u64) += 1;
            }
        }
        let mut v: Vec<_> = h.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for ((pc, lr), n) in v.iter().take(20) {
            println!("io {addr:08x} at pc {pc:08x} lr {lr:08x} x{n}");
        }
        return true;
    }
    false
}

/// `PCHIST=skipM`: the busiest program counters of 3 million instructions.
fn pc_hist(m: &mut BeigeG3) -> bool {
    if let Ok(skip) = std::env::var("PCHIST") {
        m.run(skip.parse::<u64>().unwrap() * 1_000_000);
        let mut h = std::collections::HashMap::new();
        for _ in 0..3_000_000u64 {
            *h.entry(m.cpu.pc).or_insert(0u64) += 1;
            m.run(1);
        }
        let mut v: Vec<_> = h.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        println!("{} distinct pcs; top:", v.len());
        for (pc, n) in v.iter().take(40) {
            println!("{pc:08x} x{n}");
        }
        return true;
    }
    false
}

/// `FINDGRACKLE`: the instructions that write the host bridge's registers
/// (the first 40).
fn find_grackle(m: &mut BeigeG3, m_instr: u64) -> bool {
    if std::env::var("FINDGRACKLE").is_ok() {
        let mut seen = 0;
        let mut n = 0u64;
        while seen < 40 && n < m_instr * 1_000_000 {
            let before = m.bus.grackle_log.len();
            let (pc, insn_raw) = (
                m.cpu.pc,
                m.bus.rom[(m.cpu.pc.wrapping_sub(ppc_g3::ROM_BASE)) as usize..][..4].to_vec(),
            );
            m.run(1);
            n += 1;
            if m.bus.grackle_log.len() != before {
                println!(
                    "pc={pc:#x} insn={:02x?} -> {:x?}",
                    insn_raw,
                    &m.bus.grackle_log[before..]
                );
                seen += 1;
            }
        }
        return true;
    }
    false
}

/// `FINDIO`: the instructions whose access nothing answered.
fn find_io(m: &mut BeigeG3, m_instr: u64) -> bool {
    if std::env::var("FINDIO").is_ok() {
        // Print the PC of every access nothing answered (first 12).
        let mut seen = 0;
        let mut n = 0u64;
        while seen < 12 && n < m_instr * 1_000_000 {
            let before = m.bus.unmapped.len();
            let pc = m.cpu.pc;
            m.run(1);
            n += 1;
            if m.bus.unmapped.len() != before {
                println!("insn {n}: pc={pc:#x} -> {:x?}", &m.bus.unmapped[before..]);
                seen += 1;
            }
        }
        return true;
    }
    false
}

/// `WATCHR=reg:min`: stop when a register reaches a value.
fn watch_register(m: &mut BeigeG3, m_instr: u64) -> bool {
    if let Ok(w) = std::env::var("WATCHR") {
        // WATCHR=reg:minvalue: stop at the first instruction after which gpr[reg] >= minvalue.
        let (r, v) = w.split_once(':').expect("reg:min");
        let (r, v): (usize, u32) = (r.parse().unwrap(), u32::from_str_radix(v, 16).unwrap());
        let mut n = 0u64;
        let mut prev = m.cpu.pc;
        let hi = std::env::var("WATCHHI")
            .ok()
            .and_then(|s| u32::from_str_radix(&s, 16).ok())
            .unwrap_or(u32::MAX);
        while !(m.cpu.gpr[r] >= v && m.cpu.gpr[r] < hi) && n < m_instr * 1_000_000 {
            prev = m.cpu.pc;
            m.run(1);
            n += 1;
        }
        println!(
            "WATCHR after {n}: executed pc={prev:#x} now pc={:#x} lr={:#x} r{r}={:#x}",
            m.cpu.pc, m.cpu.lr, m.cpu.gpr[r]
        );
        return true;
    }
    false
}

/// `BREAK=pc`: run to an address and show the machine there.
fn breakpoint(m: &mut BeigeG3, m_instr: u64) -> bool {
    if let Some(b) = std::env::var("BREAK")
        .ok()
        .and_then(|s| u32::from_str_radix(&s, 16).ok())
    {
        // BREAKSKIP=M runs M million instructions first; BREAKREG=n:hex
        // stops only when register n holds that value.
        let cond: Option<(usize, u32)> = std::env::var("BREAKREG").ok().map(|v| {
            let (r, x) = v.split_once(':').expect("reg:hex");
            (r.parse().unwrap(), u32::from_str_radix(x, 16).unwrap())
        });
        let skip = std::env::var("BREAKSKIP")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
            * 1_000_000;
        m.run(skip);
        let mut n = skip;
        while !(m.cpu.pc == b && cond.is_none_or(|(r, x)| m.cpu.gpr[r] == x))
            && n < m_instr * 1_000_000
        {
            m.run(1);
            n += 1;
        }
        println!(
            "BREAK after {n} instructions: pc={:#x} lr={:#x}",
            m.cpu.pc, m.cpu.lr
        );
        for (r, value) in m.cpu.gpr.iter().enumerate() {
            print!(
                "r{r}={:08x}{}",
                value,
                if r % 8 == 7 {
                    "
"
                } else {
                    " "
                }
            );
        }
        println!("console={:?}", m.console_text());
        crate::dump_ram(m);
        for (c, channel) in m.bus.ata_dma.iter().enumerate().take(2) {
            println!("dbdma{c}: {:x?}", channel);
        }
        // The code around the break, read through the MMU (for
        // `scripts/disppc_words.py`-style reading: address and word).
        for k in -12i32..20 {
            let a = b.wrapping_add((k * 4) as u32);
            if let Some(pa) = m.cpu.translate(&mut m.bus, a, ppc_core::Access::Fetch) {
                use ppc_core::Bus;
                println!("code {a:08x}: {:08x}", m.bus.read32(pa));
            }
        }
        if let Ok(d) = std::env::var("DUMPREG") {
            let r: usize = d.parse().unwrap();
            let base = m.cpu.gpr[r] as usize
                + std::env::var("DUMPOFF")
                    .ok()
                    .and_then(|s| usize::from_str_radix(&s, 16).ok())
                    .unwrap_or(0);
            for k in 0..32 {
                let o = base + k * 8;
                if o + 8 <= m.bus.ram.len() {
                    println!("{o:08x}: {:02x?}", &m.bus.ram[o..o + 8]);
                }
            }
        }
        return true;
    }
    false
}

/// SPRHIST=skipM: which SPRs mtspr writes in the next 20 million
/// instructions (and how many mtsr/mtsrin/tlbie run).
fn spr_hist(m: &mut BeigeG3) -> bool {
    if let Some(skip) = std::env::var("SPRHIST")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        use ppc_core::Bus;
        m.run(skip * 1_000_000);
        let mut h = std::collections::BTreeMap::new();
        for _ in 0..20_000_000u64 {
            if let Some(pa) = m
                .cpu
                .translate(&mut m.bus, m.cpu.pc, ppc_core::Access::Fetch)
            {
                let i = m.bus.read32(pa);
                if i >> 26 == 31 {
                    let xo = (i >> 1) & 0x3FF;
                    let key = match xo {
                        467 => format!("mtspr {}", ((i >> 16) & 31) | ((i >> 11) & 31) << 5),
                        210 | 242 => "mtsr/mtsrin".to_string(),
                        306 | 370 => "tlbie/tlbia".to_string(),
                        146 => "mtmsr".to_string(),
                        _ => String::new(),
                    };
                    if !key.is_empty() {
                        *h.entry(key).or_insert(0u64) += 1;
                    }
                }
            }
            m.run(1);
        }
        for (k, n) in &h {
            println!("{k}: {n}");
        }
        return true;
    }
    false
}

/// OPHIST=skipM: the instruction mix of the next 50 million instructions
/// (primary opcode, and the extended opcode for 19 and 31).
fn op_hist(m: &mut BeigeG3) -> bool {
    if let Some(skip) = std::env::var("OPHIST")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        use ppc_core::Bus;
        m.run(skip * 1_000_000);
        let mut h = std::collections::HashMap::new();
        for _ in 0..50_000_000u64 {
            if let Some(pa) = m
                .cpu
                .translate(&mut m.bus, m.cpu.pc, ppc_core::Access::Fetch)
            {
                let i = m.bus.read32(pa);
                let op = i >> 26;
                let key = if op == 31 || op == 19 {
                    (op, (i >> 1) & 0x3FF)
                } else {
                    (op, 0)
                };
                *h.entry(key).or_insert(0u64) += 1;
            }
            m.run(1);
        }
        let mut v: Vec<_> = h.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for ((op, xo), n) in v.iter().take(40) {
            println!("op {op:2} xo {xo:4}: {:5.2}%", *n as f64 / 500_000.0);
        }
        return true;
    }
    false
}

/// BENCH=skipM: run skipM million instructions, then time 200 million
/// through the machine and 200 million through the processor alone.
fn bench(m: &mut BeigeG3) -> bool {
    if let Some(skip) = std::env::var("BENCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        m.run(skip * 1_000_000);
        let (h0, m0) = m.cpu.icache_stats();
        let (t0, e0) = (m.cpu.tlb_misses, m.cpu.exceptions);
        let t = std::time::Instant::now();
        m.run(200_000_000);
        let a = t.elapsed().as_secs_f64();
        let (h1, m1) = m.cpu.icache_stats();
        println!(
            "translation misses {}, exceptions {}",
            m.cpu.tlb_misses - t0,
            m.cpu.exceptions - e0
        );
        println!(
            "instruction cache: {} hits, {} misses ({:.1} % hits)",
            h1 - h0,
            m1 - m0,
            100.0 * (h1 - h0) as f64 / ((h1 - h0) + (m1 - m0)).max(1) as f64
        );
        let t = std::time::Instant::now();
        for _ in 0..200_000_000u64 {
            m.cpu.step(&mut m.bus);
        }
        let b = t.elapsed().as_secs_f64();
        println!(
            "machine {:.1} MIPS, processor alone {:.1} MIPS",
            200.0 / a,
            200.0 / b
        );
        // BENCHSAME=1: both from the same point (a state saved after the
        // skip and loaded again), so the two figures see the same code.
        if std::env::var("BENCHSAME").is_ok() {
            m.run(50_000_000);
            let state = m.save_state();
            let t = std::time::Instant::now();
            m.run(200_000_000);
            let a = t.elapsed().as_secs_f64();
            m.load_state(&state).expect("reload");
            m.run(0);
            let t = std::time::Instant::now();
            for _ in 0..200_000_000u64 {
                m.cpu.step(&mut m.bus);
            }
            let b = t.elapsed().as_secs_f64();
            println!(
                "same start: machine {:.1} MIPS, processor alone {:.1} MIPS",
                200.0 / a,
                200.0 / b
            );
            // The machine's loop written out here (devices every 200).
            m.load_state(&state).expect("reload");
            m.run(0);
            let t = std::time::Instant::now();
            for _ in 0..1_000_000u64 {
                for _ in 0..200 {
                    m.cpu.step(&mut m.bus);
                }
                m.bus.advance(200);
                m.cpu.ext_irq = m.bus.irq_pending();
            }
            let c = t.elapsed().as_secs_f64();
            println!(
                "same start: the machine's loop in this crate {:.1} MIPS",
                200.0 / c
            );
        }
        return true;
    }
    false
}
