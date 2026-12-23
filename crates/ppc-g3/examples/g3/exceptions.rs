//! Diagnostics that follow memory writes, storage exceptions, interrupts
//! and exception entries: `WATCHW`, `FAULTFIND`, `FAULTS`, `STALL`,
//! `EXCLOG`, `STOPAT`, `EXCHIST`.

use ppc_g3::BeigeG3;

/// Run the first of this file's diagnostics that the environment asks
/// for; false when it asks for none.
pub fn run(m: &mut BeigeG3, m_instr: u64) -> bool {
    watch_writes(m, m_instr)
        || fault_find(m, m_instr)
        || faults(m, m_instr)
        || stall(m, m_instr)
        || exc_log(m)
        || stop_at(m)
        || exc_hist(m)
}

/// `WATCHW=lo-hi`: the instructions that change RAM in that range.
fn watch_writes(m: &mut BeigeG3, m_instr: u64) -> bool {
    if let Ok(w) = std::env::var("WATCHW") {
        // WATCHW=lo-hi (hex physical): print the PC of every instruction that changes RAM there (first 40).
        let (lo, hi) = w.split_once('-').expect("lo-hi");
        let (lo, hi) = (
            usize::from_str_radix(lo, 16).unwrap(),
            usize::from_str_radix(hi, 16).unwrap(),
        );
        // WATCHSKIP=M runs M million instructions first; WATCHMAX=n
        // changes are shown (default 40).
        let skip = std::env::var("WATCHSKIP")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
            * 1_000_000;
        let max = std::env::var("WATCHMAX")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(40);
        m.run(skip);
        let mut prev = m.bus.ram[lo..hi].to_vec();
        let mut shown = 0;
        let mut n = skip;
        while shown < max && n < m_instr * 1_000_000 {
            let pc = m.cpu.pc;
            m.run(1);
            n += 1;
            if m.bus.ram[lo..hi] != prev[..] {
                let at = (0..hi - lo)
                    .find(|i| m.bus.ram[lo + i] != prev[*i])
                    .unwrap();
                println!(
                    "insn {n}: pc={pc:#x} lr={:#x} r24={:#x} wrote {:#x}: {:02x} -> {:02x}",
                    m.cpu.lr,
                    m.cpu.gpr[24],
                    lo + at,
                    prev[at],
                    m.bus.ram[lo + at]
                );
                prev.copy_from_slice(&m.bus.ram[lo..hi]);
                shown += 1;
            }
        }
        return true;
    }
    false
}

/// FAULTFIND=dar (hex): run at full speed a million instructions at a
/// time and print the million in which a data storage exception with
/// that DAR first comes up (then `FAULTS=<that> FAULTAT=dar` steps to
/// it).
fn fault_find(m: &mut BeigeG3, m_instr: u64) -> bool {
    if let Some(at) = std::env::var("FAULTFIND")
        .ok()
        .and_then(|v| u32::from_str_radix(&v, 16).ok())
    {
        m.cpu.fault_log = Some(std::collections::VecDeque::new());
        for million in 0..m_instr {
            m.run(1_000_000);
            let log = m.cpu.fault_log.as_mut().unwrap();
            if let Some(e) = log.iter().find(|e| e[0] == 0x300 && e[2] == at) {
                println!(
                    "FAULTFIND: DAR {at:x} from {:08x} (dsisr {:08x}) in million {million}",
                    e[1], e[3]
                );
                return true;
            }
            log.clear();
        }
        println!("FAULTFIND: no data storage exception with DAR {at:x}");
        return true;
    }
    false
}

/// FAULTS=skipM: after skipM million instructions, step to the end of
/// the run and print the last 16 data and instruction storage
/// exceptions and machine checks (where from, DAR, DSISR, the
/// 68k program counter in r24), with the instruction count.
fn faults(m: &mut BeigeG3, m_instr: u64) -> bool {
    if let Ok(skip) = std::env::var("FAULTS") {
        // (A million at a time, as FAULTFIND counts them.)
        let millions = skip.parse::<u64>().unwrap();
        let skip = millions * 1_000_000;
        for _ in 0..millions {
            m.run(1_000_000);
        }
        let mut last = std::collections::VecDeque::new();
        // NOTLB=1: without the translation cache (every access walks).
        let no_tlb = std::env::var("NOTLB").is_ok();
        let mut n = skip;
        while n < m_instr * 1_000_000 {
            let (lr, r24) = (m.cpu.lr, m.cpu.gpr[24]);
            if no_tlb {
                m.cpu.flush_tlb();
            }
            m.run(1);
            n += 1;
            let pc = m.cpu.pc & 0x000F_FFFF;
            if matches!(pc, 0x200 | 0x300 | 0x400) && m.cpu.srr0 != m.cpu.pc {
                if last.len() >= 16 {
                    last.pop_front();
                }
                last.push_back(format!(
                    "{n}: vector {pc:03x} from {:08x} lr {lr:08x} dar {:08x} dsisr {:08x} srr1 {:08x} 68k {r24:08x}",
                    m.cpu.srr0, m.cpu.dar, m.cpu.dsisr, m.cpu.srr1
                ));
                // FAULTAT=dar (hex): at the first data fault with that DAR,
                // print the jumps of the next FAULTTRAIL instructions (the
                // kernel's handling), dump RAM (DUMPRAM) and stop.
                if let Some(at) = std::env::var("FAULTAT")
                    .ok()
                    .and_then(|v| u32::from_str_radix(&v, 16).ok())
                {
                    if pc == 0x300 && m.cpu.dar == at {
                        println!("{}", last.back().unwrap());
                        println!("gpr {:08x?}", m.cpu.gpr);
                        println!(
                            "lr {lr:08x} ctr {:08x} cr {:08x} xer {:08x} srr0 {:08x} srr1 {:08x} dar {:08x} dsisr {:08x}",
                            m.cpu.ctr, m.cpu.cr, m.cpu.xer, m.cpu.srr0, m.cpu.srr1, m.cpu.dar, m.cpu.dsisr
                        );
                        // The callers, from the chain of stack frames
                        // (the saved link register is at 8 in the
                        // caller's frame), read as the faulting code saw
                        // memory.
                        {
                            use ppc_core::Bus;
                            let msr = m.cpu.msr;
                            m.cpu.msr = m.cpu.srr1 & 0xFFFF;
                            let peek = |m: &mut BeigeG3, ea: u32| {
                                m.cpu
                                    .translate(&mut m.bus, ea, ppc_core::Access::Read)
                                    .map(|pa| m.bus.read32(pa))
                            };
                            let mut sp = m.cpu.gpr[1];
                            let mut frames = Vec::new();
                            for _ in 0..24 {
                                let Some(next) = peek(m, sp) else { break };
                                if next == 0 {
                                    break;
                                }
                                let Some(ret) = peek(m, next.wrapping_add(8)) else {
                                    break;
                                };
                                frames.push(format!("{ret:08x}"));
                                sp = next;
                            }
                            println!("callers: {}", frames.join(" "));
                            m.cpu.msr = msr;
                        }
                        let steps: u64 = std::env::var("FAULTTRAIL")
                            .ok()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(2000);
                        let mut prev = m.cpu.pc;
                        let mut out = vec![format!("{prev:08x}")];
                        // In the 68k emulator only the 68k program counter
                        // (r24) is shown, as `m:address`.
                        let mut last68k = 0;
                        for _ in 0..steps {
                            m.run(1);
                            if m.cpu.pc >> 24 == 0x68 {
                                let r24 = m.cpu.gpr[24];
                                if r24.abs_diff(last68k) > 8 {
                                    out.push(format!("m:{r24:x}"));
                                }
                                last68k = r24;
                            } else if m.cpu.pc != prev.wrapping_add(4) && m.cpu.pc >> 24 != 0x69 {
                                out.push(format!("{:08x}", m.cpu.pc));
                            }
                            prev = m.cpu.pc;
                        }
                        println!("trail: {}", out.join(" "));
                        println!("gpr {:08x?}", m.cpu.gpr);
                        crate::dump_ram(m);
                        return true;
                    }
                }
                // FAULTSTOP=1: stop at the first data fault beyond RAM and
                // show the translation state (FAULTPEEK="ea,ea.." adds
                // 64 bytes at each address, read through the MMU as the
                // faulting code was running).
                if std::env::var("FAULTSTOP").is_ok()
                    && pc == 0x300
                    && m.cpu.dar as usize >= m.bus.ram.len()
                    && m.cpu.dar < 0x4000_0000
                {
                    use ppc_core::Bus;
                    println!("{}", last.back().unwrap());
                    println!("gpr {:08x?}", m.cpu.gpr);
                    println!("sr {:08x?}", m.cpu.sr);
                    println!(
                        "ibat {:08x?} dbat {:08x?} sdr1 {:08x} sprg {:08x?}",
                        m.cpu.ibat, m.cpu.dbat, m.cpu.sdr1, m.cpu.sprg
                    );
                    let msr = m.cpu.msr;
                    m.cpu.msr = m.cpu.srr1 & 0xFFFF;
                    if let Ok(list) = std::env::var("FAULTPEEK") {
                        for a in list.split(',') {
                            let ea = u32::from_str_radix(a.trim(), 16).unwrap();
                            let words: Vec<String> = (0..16)
                                .map(|k| {
                                    let e = ea + 4 * k;
                                    match m.cpu.translate(&mut m.bus, e, ppc_core::Access::Read) {
                                        Some(pa) => format!("{:08x}", m.bus.read32(pa)),
                                        None => "--------".into(),
                                    }
                                })
                                .collect();
                            println!("{ea:08x}: {}", words.join(" "));
                        }
                    }
                    m.cpu.msr = msr;
                    crate::dump_ram(m);
                    return true;
                }
            }
        }
        for l in &last {
            println!("{l}");
        }
        return true;
    }
    false
}

/// STALL=skipM: after skipM million instructions, step until the
/// processor sits on one instruction for a million steps, then print
/// the last 50 events before that: external interrupts taken (with
/// Heathrow's registers and the VIA's flags), changes of the VIA's
/// interrupt line and returns from interrupt into the idle loop.
fn stall(m: &mut BeigeG3, m_instr: u64) -> bool {
    if let Ok(skip) = std::env::var("STALL") {
        m.run(skip.parse::<u64>().unwrap() * 1_000_000);
        let mut ring = std::collections::VecDeque::new();
        let (mut same, mut n) = (0u64, 0u64);
        let mut line = m.bus.via.irq();
        let push = |ring: &mut std::collections::VecDeque<String>, s: String| {
            if ring.len() >= 50 {
                ring.pop_front();
            }
            ring.push_back(s);
        };
        while same < 1_000_000 && n < m_instr * 1_000_000 {
            let (pc, msr, r24) = (m.cpu.pc, m.cpu.msr, m.cpu.gpr[24]);
            m.run(1);
            n += 1;
            same = if m.cpu.pc == pc { same + 1 } else { 0 };
            if m.cpu.pc & 0xFFFFF == 0x500 && pc & 0xFFFFF != 0x4FC {
                push(
                    &mut ring,
                    format!(
                        "{n}: external interrupt from {pc:08x} (msr {msr:08x}, 68k {r24:08x}); {}; via ifr {:02x} ier {:02x}",
                        m.bus.irq_debug(),
                        m.bus.via.ifr,
                        m.bus.via.ier
                    ),
                );
            }
            if m.bus.via.irq() != line {
                line = !line;
                push(
                    &mut ring,
                    format!(
                        "{n}: via line {} at {pc:08x} (68k {r24:08x}), ifr {:02x} ier {:02x}, msr {msr:08x}",
                        if line { "up" } else { "down" },
                        m.bus.via.ifr,
                        m.bus.via.ier
                    ),
                );
            }
        }
        for l in &ring {
            println!("{l}");
        }
        println!(
            "stalled at {:08x} after {n} steps; {}",
            m.cpu.pc,
            m.bus.irq_debug()
        );
        return true;
    }
    false
}

/// EXCLOG=from-to (instruction counts): every exception entry in that
/// stretch (vector, where from, MSR before, DAR, the 68k program
/// counter) except the program exceptions the 68k emulator uses to
/// call the kernel (`EXCALL=1` shows those too).
fn exc_log(m: &mut BeigeG3) -> bool {
    if let Ok(range) = std::env::var("EXCLOG") {
        let (from, to) = range.split_once('-').expect("from-to");
        let (from, to): (u64, u64) = (from.parse().unwrap(), to.parse().unwrap());
        let all = std::env::var("EXCALL").is_ok();
        m.run(from);
        for n in from..to {
            let (pc, msr, r24) = (m.cpu.pc, m.cpu.msr, m.cpu.gpr[24]);
            m.run(1);
            let v = m.cpu.pc & 0x000F_FFFF;
            if m.cpu.pc >> 20 == 0xFFF && v & 0xFF == 0 && v <= 0x1000 && pc >> 20 != 0xFFF {
                if v == 0x700 && !all {
                    continue;
                }
                println!(
                    "{n}: vector {v:03x} from {pc:08x} msr {msr:08x} srr1 {:08x} dar {:08x} dec {:08x} 68k {r24:08x} r3 {:08x}",
                    m.cpu.srr1, m.cpu.dar, m.cpu.dec, m.cpu.gpr[3]
                );
            }
        }
        return true;
    }
    false
}

/// STOPAT=n,n,..: at each of these instruction counts print the 68k
/// registers (D0-D7 = r8-r15, A0-A6 = r16-r22, A7 = r1, PC = r24) and
/// 24 longs of the 68k stack; DUMPRAM writes RAM at the last one.
fn stop_at(m: &mut BeigeG3) -> bool {
    if let Ok(list) = std::env::var("STOPAT") {
        use ppc_core::Bus;
        let mut done = 0u64;
        for at in list.split(',') {
            let at: u64 = at.trim().parse().unwrap();
            m.run(at - done);
            done = at;
            let g = &m.cpu.gpr;
            println!(
                "{at}: pc {:08x} 68k pc {:08x} D {:08x?} A {:08x?} A7 {:08x}",
                m.cpu.pc,
                g[24],
                &g[8..16],
                &g[16..23],
                g[1]
            );
            let sp = g[1];
            let stack: Vec<String> = (0..24)
                .map(|i| format!("{:08x}", m.bus.read32(sp.wrapping_add(i * 4))))
                .collect();
            println!("  stack {}", stack.join(" "));
        }
        crate::dump_ram(m);
        return true;
    }
    false
}

/// `EXCHIST=skipM`: the exception entries of 20 million instructions.
fn exc_hist(m: &mut BeigeG3) -> bool {
    if let Ok(skip) = std::env::var("EXCHIST") {
        // Skip N million instructions, then count exception entries over the next 20M.
        m.run(skip.parse::<u64>().unwrap() * 1_000_000);
        let mut h = std::collections::BTreeMap::new();
        let mut last_srr = Vec::new();
        for _ in 0..20_000_000u64 {
            m.run(1);
            let pc = m.cpu.pc;
            if matches!(
                pc,
                0x100
                    | 0x200
                    | 0x300
                    | 0x400
                    | 0x500
                    | 0x600
                    | 0x700
                    | 0x800
                    | 0x900
                    | 0xC00
                    | 0xD00
                    | 0xFFF0_0100..=0xFFF0_0D00
            ) && pc & 0xFF == 0
            {
                *h.entry(pc).or_insert(0u64) += 1;
                if last_srr.len() < 8 {
                    last_srr.push((pc, m.cpu.srr0, m.cpu.dar, m.cpu.dsisr));
                }
            }
        }
        println!("exception entries in 20M instructions: {h:x?}");
        println!("first: {last_srr:x?}");
        return true;
    }
    false
}
