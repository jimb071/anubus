//! What is printed after the run about the processor and memory.

use ppc_g3::BeigeG3;

/// Where the processor is, the console, and the logs asked for (`REGS`,
/// `DUMPRAM`, `NVRAM`, `VIALOG`, `ATALOG`, `IOCOUNT`, `PCILOG`).
pub fn after_run(m: &mut BeigeG3) {
    println!(
        "pc={:#010x} msr={:#x} lr={:#x} srr0={:#x} srr1={:#x}",
        m.cpu.pc, m.cpu.msr, m.cpu.lr, m.cpu.srr0, m.cpu.srr1
    );
    println!("console={:?}", m.console_text());
    {
        use ppc_core::Access;
        for (name, ea) in [("pc", m.cpu.pc), ("lr", m.cpu.lr), ("srr0", m.cpu.srr0)] {
            let pa = m.cpu.translate(&mut m.bus, ea, Access::Fetch);
            println!("{name} {ea:#x} -> {pa:x?}");
        }
        println!(
            "dar={:#x} dsisr={:#x} r24={:#x} r27={:#x} r29={:#x} r1={:#x} dec={:#x}",
            m.cpu.dar,
            m.cpu.dsisr,
            m.cpu.gpr[24],
            m.cpu.gpr[27],
            m.cpu.gpr[29],
            m.cpu.gpr[1],
            m.cpu.dec
        );
        if std::env::var("REGS").is_ok() {
            for (r, value) in m.cpu.gpr.iter().enumerate() {
                print!("r{r}={:x} ", value);
            }
            println!("ctr={:x} lr={:x}", m.cpu.ctr, m.cpu.lr);
        }
        println!(
            "ibat={:x?} dbat={:x?} sdr1={:#x}",
            m.cpu.ibat, m.cpu.dbat, m.cpu.sdr1
        );
    }
    if let Ok(path) = std::env::var("DUMPRAM") {
        std::fs::write(path, &m.bus.ram).expect("write RAM");
    }
    if let Ok(r) = std::env::var("NVRAM") {
        let (a, b) = r.split_once('-').unwrap();
        let (a, b) = (
            usize::from_str_radix(a, 16).unwrap(),
            usize::from_str_radix(b, 16).unwrap(),
        );
        for row in (a..b).step_by(16) {
            let bytes = &m.bus.nvram[row..row + 16];
            let txt: String = bytes
                .iter()
                .map(|c| {
                    if (32..127).contains(c) {
                        *c as char
                    } else {
                        '.'
                    }
                })
                .collect();
            println!("nvram {row:04x}: {bytes:02x?} {txt}");
        }
    }
    if std::env::var("VIALOG").is_ok() {
        println!("cuda: {}", m.bus.cuda.debug());
        println!(
            "via: orb={:02x} ddrb={:02x} pb_in={:02x} pins={:02x} acr={:02x} ifr={:02x} ier={:02x}",
            m.bus.via.orb,
            m.bus.via.ddrb,
            m.bus.via.pb_in,
            m.bus.via.pb_pins(),
            m.bus.via.acr,
            m.bus.via.ifr,
            m.bus.via.ier
        );
        let l = &m.bus.via_log;
        let s: Vec<String> = l[l.len().saturating_sub(120)..]
            .iter()
            .map(|(rw, r, v)| format!("{rw}{r:x}={v:02x}"))
            .collect();
        println!("via: {}", s.join(" "));
    }
    if let Some(n) = std::env::var("ATALOG")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
    {
        let log = &m.bus.ata_log;
        for (rw, off, v) in &log[log.len().saturating_sub(n)..] {
            println!("ata {rw} {off:05x} = {v:x}");
        }
        for (i, ch) in m.bus.ata.iter().enumerate() {
            println!("ata{i} commands {:02x?}", ch.log);
            println!(
                "ata{i} first commands: master {:02x?} slave {:02x?}",
                ch.first[0], ch.first[1]
            );
            for p in &ch.packets {
                println!("ata{i} packet {p:02x?}");
            }
        }
    }
    if m.bus.trace_io {
        let mut v: Vec<_> = m.bus.io_counts.iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let take: usize = std::env::var("IOTOP")
            .ok()
            .and_then(|x| x.parse().ok())
            .unwrap_or(24);
        for ((pa, w), n) in v.iter().take(take) {
            println!("io {} {pa:08x} x{n}", if *w { "W" } else { "R" });
        }
    }
    if std::env::var("PCILOG").is_ok() {
        for (dev, reg, w, v) in &m.bus.pci_log {
            if *dev != 0 {
                println!(
                    "pci dev {dev:02x} reg {reg:02x} {} {v:08x}",
                    if *w { "<-" } else { "->" }
                );
            }
        }
    }
}

/// ENGLOG=n: the drawing engine register writes since ENGLOGFROM
/// million instructions (how often each register was written, then
/// the first n writes).
/// Then the exceptions `FAULTLOG` recorded.
pub fn engine_and_faults(m: &BeigeG3) {
    if let Some(log) = m.bus.ati.as_ref().and_then(|a| a.engine_log.as_ref()) {
        let mut count = std::collections::BTreeMap::new();
        for (r, _) in log {
            *count.entry(*r).or_insert(0u32) += 1;
        }
        println!("engine registers written: {count:x?}");
        let n: usize = std::env::var("ENGLOG")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        for (r, v) in log.iter().take(n) {
            println!("  eng {r:03x} = {v:08x}");
        }
    }
    if let Some(log) = m.cpu.fault_log.as_ref() {
        let n: usize = std::env::var("FAULTLOG")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(40);
        let mut count = std::collections::HashMap::new();
        for e in log {
            *count.entry((e[0], e[1], e[2] & !0xFFF)).or_insert(0u32) += 1;
        }
        for e in log.iter().skip(log.len().saturating_sub(n)) {
            println!(
                "fault: vector {:03x} at {:08x}: {:08x} {:08x} (x{})",
                e[0],
                e[1],
                e[2],
                e[3],
                count[&(e[0], e[1], e[2] & !0xFFF)]
            );
        }
    }
}

/// CALLERS=1: the chain of stack frames at the end of the run (the
/// saved link registers, read through the MMU), stepping first to an
/// instruction outside the exception vectors.
pub fn callers(m: &mut BeigeG3) {
    if std::env::var("CALLERS").is_ok() {
        use ppc_core::Bus;
        for _ in 0..1_000_000 {
            if m.cpu.pc >= 0x1_0000 && m.cpu.msr & 0x10 != 0 {
                break;
            }
            m.run(1);
        }
        let peek = |m: &mut BeigeG3, ea: u32| {
            m.cpu
                .translate(&mut m.bus, ea, ppc_core::Access::Read)
                .map(|pa| m.bus.read32(pa))
        };
        let mut sp = m.cpu.gpr[1];
        let mut frames = vec![format!("pc {:08x} lr {:08x}", m.cpu.pc, m.cpu.lr)];
        for _ in 0..32 {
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
    }
}

/// VDUMP=file[:hexbytes]: logical memory from 0 (default 64 MB + 1 MB)
/// at the end of the run, read through the MMU with translation on, a
/// page at a time; unmapped pages are zeros.
pub fn vdump(m: &mut BeigeG3) {
    if let Ok(v) = std::env::var("VDUMP") {
        use ppc_core::Bus;
        let (path, len) = match v.rsplit_once(':') {
            Some((p, n)) if !p.is_empty() && p.len() > 2 => {
                (p.to_string(), u32::from_str_radix(n, 16).unwrap())
            }
            _ => (v.clone(), 0x0410_0000),
        };
        let msr = m.cpu.msr;
        m.cpu.msr |= 0x30;
        let mut out = vec![0u8; len as usize];
        for page in (0..len).step_by(4096) {
            if let Some(pa) = m.cpu.translate(&mut m.bus, page, ppc_core::Access::Read) {
                for i in 0..4096u32 {
                    out[(page + i) as usize] = m.bus.read8(pa + i);
                }
            }
        }
        m.cpu.msr = msr;
        std::fs::write(&path, out).expect("write VDUMP");
    }
}

/// PEEK="ea:words,..": memory at these effective addresses at the end
/// of the run, read through the MMU with translation on (as code
/// running then sees it), for `scripts/disppc_words.py`-style reading.
pub fn peek(m: &mut BeigeG3) {
    if let Ok(list) = std::env::var("PEEK") {
        use ppc_core::Bus;
        let msr = m.cpu.msr;
        m.cpu.msr |= 0x30;
        for item in list.split(',') {
            let (ea, n) = item.split_once(':').unwrap_or((item, "16"));
            let ea = u32::from_str_radix(ea.trim(), 16).unwrap();
            for k in 0..n.trim().parse::<u32>().unwrap() {
                let e = ea + 4 * k;
                match m.cpu.translate(&mut m.bus, e, ppc_core::Access::Read) {
                    Some(pa) => println!("peek {e:08x}: {:08x}", m.bus.read32(pa)),
                    None => println!("peek {e:08x}: unmapped"),
                }
            }
        }
        m.cpu.msr = msr;
    }
}
