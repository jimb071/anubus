//! Diagnostics for the 68k code that the Mac OS ROM's emulator runs (its
//! program counter is r24): `M68KBREAK` with `ATABREAK` and `MESHBREAK`,
//! and `M68KHIST`.

use ppc_g3::BeigeG3;

/// M68KBREAK=addr (hex, as the emulator's r24 has it, e.g. ffcc7a50): run
/// until the 68k emulator is about to execute that 68k instruction, then
/// print the 68k registers (D0-D7 = r8-r15, A0-A6 = r16-r22, A7 = r1) and
/// 96 bytes at A0. M68KN=k stops at the k-th arrival.
/// ATABREAK=op (hex) stops instead when an ATAPI packet with that
/// operation code has been given to either cell (M68KBREAK is then
/// optional); the 68k stack is printed as well.
/// MESHBREAK=rrvv (hex): stop when MESH register rr (| 0x80 for a read)
/// was accessed with value vv (use with ATABREAK=ff to enter the loop).
pub fn breakpoint(m: &mut BeigeG3, m_instr: u64) -> bool {
    let mesh_break = std::env::var("MESHBREAK")
        .ok()
        .and_then(|s| u16::from_str_radix(&s, 16).ok())
        .map(|v| ((v >> 8) as u8, v as u8));
    let ata_break = std::env::var("ATABREAK")
        .ok()
        .and_then(|s| u8::from_str_radix(&s, 16).ok());
    if let Some(at) = std::env::var("M68KBREAK")
        .ok()
        .and_then(|s| u32::from_str_radix(&s, 16).ok())
        .or(ata_break.map(|_| 0xFFFF_FFF1))
    {
        use ppc_core::Bus;
        let want: u32 = std::env::var("M68KN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let mut hits = 0;
        let mut n = 0u64;
        // The last 68k addresses the emulator's r24 took (changes only).
        let mut ring: std::collections::VecDeque<u32> = std::collections::VecDeque::new();
        // M68KFIND=hexbytes: the trail keeps only jumps inside the RAM copy
        // of the code that starts with these bytes (a driver loaded from a
        // disc), as offsets from its start; found once the bytes appear.
        let find: Option<Vec<u8>> = std::env::var("M68KFIND").ok().map(|h| {
            (0..h.len() / 2)
                .map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap())
                .collect()
        });
        let find_len: u32 = std::env::var("M68KFINDLEN")
            .ok()
            .and_then(|s| u32::from_str_radix(&s, 16).ok())
            .unwrap_or(0x10000);
        let mut base: Option<u32> = None;
        let mut last = 0u32;
        // M68KRING=n: how many addresses the trail keeps (400).
        let ring_len: usize = std::env::var("M68KRING")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(400);
        // M68KSKIP=M: run M million instructions at full speed first.
        if let Some(skip) = std::env::var("M68KSKIP")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
        {
            m.run(skip * 1_000_000);
            n = skip * 1_000_000;
        }
        while n < m_instr * 1_000_000 {
            if let Some(f) = &find {
                if base.is_none() && n.is_multiple_of(2_000_000) {
                    base = m
                        .bus
                        .ram
                        .windows(f.len())
                        .position(|w| w == &f[..])
                        .map(|p| p as u32);
                    if let Some(b) = base {
                        println!("code found at {b:08x} after {n} instructions");
                    }
                }
                if let Some(b) = base {
                    let pc = m.cpu.gpr[24];
                    if m.cpu.pc >> 20 == 0x680 && pc != last {
                        let inside = pc >= b && pc < b + find_len;
                        if inside && !(pc > last && pc - last <= 10) {
                            if ring.len() >= 6000 {
                                ring.pop_front();
                            }
                            ring.push_back(pc - b);
                        }
                        last = pc;
                    }
                }
            } else if m.cpu.pc >> 20 == 0x680 && ring.back() != Some(&m.cpu.gpr[24]) {
                if ring.len() >= ring_len {
                    ring.pop_front();
                }
                ring.push_back(m.cpu.gpr[24]);
            }
            if mesh_break.is_some() && m.bus.mesh.log.last().copied() == mesh_break {
                break;
            }
            if let Some(op) = ata_break {
                if (0..2).any(|c| m.bus.ata[c].packets.last().is_some_and(|p| p[0] == op)) {
                    break;
                }
            }
            if m.cpu.gpr[24] == at && m.cpu.pc >> 20 == 0x680 {
                hits += 1;
                if hits >= want {
                    break;
                }
                // Leave this arrival before looking for the next.
                while m.cpu.gpr[24] == at {
                    m.run(1);
                    n += 1;
                }
                continue;
            }
            m.run(1);
            n += 1;
        }
        println!("68k break at {at:08x}: hit {hits} after {n} instructions");
        if std::env::var("M68KTRAIL").is_ok() {
            let v: Vec<String> = ring.iter().map(|a| format!("{a:08x}")).collect();
            println!("trail: {}", v.join(" "));
        }
        let g = &m.cpu.gpr;
        println!(
            "D0-D7 {:08x?}
A0-A6 {:08x?} A7 {:08x}",
            &g[8..16],
            &g[16..23],
            g[1]
        );
        // M68KDUMP=n picks the address register whose memory is shown.
        let areg: usize = std::env::var("M68KDUMP")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let a0 = g[16 + areg.min(6)];
        let bytes: Vec<u8> = (0..112).map(|i| m.bus.read8(a0.wrapping_add(i))).collect();
        for (i, row) in bytes.chunks(16).enumerate() {
            println!("A{areg}+{:02x}: {row:02x?}", i * 16);
        }
        // The stack and the A6 frame chain, read through the MMU (the 68k
        // stack is in logical memory, paged when virtual memory is on).
        let sp = g[1];
        let a6 = g[22];
        let msr = m.cpu.msr;
        m.cpu.msr |= 0x30;
        let virt = |m: &mut BeigeG3, ea: u32| {
            m.cpu
                .translate(&mut m.bus, ea, ppc_core::Access::Read)
                .map(|pa| m.bus.read32(pa))
        };
        let stack: Vec<String> = (0..256)
            .map(|i| match virt(m, sp.wrapping_add(i * 4)) {
                Some(v) => format!("{v:08x}"),
                None => "--------".into(),
            })
            .collect();
        for row in stack.chunks(8) {
            println!("sp: {}", row.join(" "));
        }
        let mut frame = a6;
        for _ in 0..24 {
            let (Some(next), Some(ret)) = (virt(m, frame), virt(m, frame + 4)) else {
                break;
            };
            println!("a6 frame {frame:08x}: return {ret:08x}");
            if next <= frame {
                break;
            }
            frame = next;
        }
        // M68KPEEK="ea:words,..": logical memory at the break.
        if let Ok(list) = std::env::var("M68KPEEK") {
            for item in list.split(',') {
                let (ea, n) = item.split_once(':').unwrap_or((item, "16"));
                let ea = u32::from_str_radix(ea.trim(), 16).unwrap();
                let words: Vec<String> = (0..n.trim().parse::<u32>().unwrap())
                    .map(|k| match virt(m, ea + 4 * k) {
                        Some(v) => format!("{v:08x}"),
                        None => "--------".into(),
                    })
                    .collect();
                for (i, row) in words.chunks(8).enumerate() {
                    println!("mem {:08x}: {}", ea + 32 * i as u32, row.join(" "));
                }
            }
        }
        m.cpu.msr = msr;
        println!("ppc pc={:08x} lr={:08x}", m.cpu.pc, m.cpu.lr);
        println!("cuda: {}", m.bus.cuda.debug());
        println!("heathrow: {}", m.bus.irq_debug());
        println!(
            "via: IFR {:02x} IER {:02x} ACR {:02x} PCR {:02x}",
            m.bus.via.read(13),
            m.bus.via.read(14),
            m.bus.via.read(11),
            m.bus.via.read(12)
        );
        let t = &m.bus.cuda.trace;
        for l in &t[t.len().saturating_sub(40)..] {
            println!("  {l}");
        }
        for (q, a) in m.bus.cuda.packets.iter().rev().take(6).rev() {
            println!("cuda {q:02x?} -> {:02x?}", &a[..a.len().min(8)]);
        }
        crate::dump_ram(m);
        // With MESHBREAK: MESH's accesses up to the break (repeats counted).
        if mesh_break.is_some() {
            let mut out: Vec<String> = Vec::new();
            let mut last = None;
            let mut reps = 0;
            for &(r, v) in &m.bus.mesh.log {
                if last == Some((r, v)) {
                    reps += 1;
                    continue;
                }
                if reps > 0 {
                    out.push(format!("x{}", reps + 1));
                }
                reps = 0;
                last = Some((r, v));
                out.push(if r & 0x80 != 0 {
                    format!("r{:x}:{v:02x}", r & 15)
                } else {
                    format!("{r:x}={v:02x}")
                });
            }
            println!("mesh log: {}", out.join(" "));
            for (id, cdb, st) in &m.bus.scsi.host_log {
                println!("scsi {id}: {cdb:02x?} -> {st:02x}");
            }
        }
        // PPCTRAIL=n: step n more instructions and print the PowerPC jumps
        // outside the 68k emulator (native code called from 68k).
        if let Some(steps) = std::env::var("PPCTRAIL")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
        {
            let mut last = m.cpu.pc;
            let mut out = Vec::new();
            for _ in 0..steps {
                m.run(1);
                let pc = m.cpu.pc;
                if pc != last.wrapping_add(4) && pc >> 20 != 0x680 {
                    out.push(format!("{pc:08x}"));
                }
                last = pc;
            }
            println!("ppc trail: {}", out.join(" "));
        }
        return true;
    }
    false
}

/// M68KHIST=skipM: where the Mac OS ROM's 68k emulator is (its 68k program
/// counter is r24 while the dispatcher at 0x68xxxxxx runs): the busiest
/// 68k addresses over the next 20 M instructions, by 16-byte bucket, and
/// the interrupt state.
pub fn histogram(m: &mut BeigeG3) -> bool {
    if let Ok(skip) = std::env::var("M68KHIST") {
        m.run(skip.parse::<u64>().unwrap() * 1_000_000);
        let mut h = std::collections::HashMap::new();
        let mut in_emulator = 0u64;
        for _ in 0..20_000_000u64 {
            if m.cpu.pc >> 20 == 0x680 {
                in_emulator += 1;
                *h.entry(m.cpu.gpr[24] & !0xF).or_insert(0u64) += 1;
            }
            m.run(1);
        }
        let mut v: Vec<_> = h.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        println!(
            "{in_emulator} of 20000000 instructions in the 68k emulator; {} buckets; top:",
            v.len()
        );
        for (pc, n) in v.iter().take(30) {
            println!("m68k {pc:08x} x{n}");
        }
        println!(
            "msr={:08x} ext_irq={} dec={:08x} heathrow irq pending {}",
            m.cpu.msr,
            m.cpu.ext_irq,
            m.cpu.dec,
            m.bus.irq_pending()
        );
        println!("heathrow: {}", m.bus.irq_debug());
        println!("cuda: {}", m.bus.cuda.debug());
        println!("mesh: {:?}", m.bus.mesh);
        crate::dump_ram(m);
        return true;
    }
    false
}
