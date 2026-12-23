//! Boot the Macintosh IIci ROM and report what it does.
//!   cargo run --release -p mac-classic --example iici -- [ROM] [frames]
//! Env: RAM_MB (default 8), HDA=path (SCSI ID 0), IOLOG=N prints the first N I/O
//! accesses, LOGAFTER=frame LOGN=N logs N accesses from that frame, DUMP=file
//! writes the RAM, RBV10=hex sets the monitor-sense register.
use mac_classic::mac2::MacIIci;
use mac_core::Machine;

fn main() {
    let mut a = std::env::args().skip(1);
    let rom_path = a
        .next()
        .unwrap_or_else(|| "roms/68020-68030/MacIIci_368CADFE.rom".into());
    let frames: u32 = a.next().and_then(|s| s.parse().ok()).unwrap_or(120);
    let ram_mb: usize = std::env::var("RAM_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8);
    let rom = std::fs::read(&rom_path).expect("rom");
    let mut m = MacIIci::new(rom, ram_mb << 20);
    if let Some(v) = std::env::var("RBV10")
        .ok()
        .and_then(|s| u8::from_str_radix(&s, 16).ok())
    {
        m.bus.rbv.monitor_sense = v;
    }
    if let Some(n) = std::env::var("IOLOG").ok().and_then(|s| s.parse().ok()) {
        m.bus.io_log_limit = n;
    }
    if let Ok(h) = std::env::var("HDA") {
        m.bus.scsi.attach_disk(0, std::fs::read(h).expect("hda"));
    }
    let log_after: u32 = std::env::var("LOGAFTER")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let log_n: usize = std::env::var("LOGN")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    for f in 0..frames {
        if log_n > 0 && f == log_after {
            m.bus.io_log.clear();
            m.bus.io_log_limit = log_n;
        }
        m.step_frame();
        if f % 5000 == 0 {
            println!(
                "frame {f}: pc={:08X} sr={:04X} berr={}",
                m.cpu.pc,
                m.cpu.sr(),
                m.bus.bus_errors
            );
        }
    }
    println!(
        "rbv regs nonzero: {:02X?}",
        m.bus
            .rbv
            .regs
            .iter()
            .enumerate()
            .filter(|(_, v)| **v != 0)
            .map(|(i, v)| (i, *v))
            .collect::<Vec<_>>()
    );
    let nz = m.bus.vram.iter().filter(|b| **b != 0).count();
    println!(
        "vram nonzero bytes={nz} first={:?}",
        m.bus.vram.iter().position(|b| *b != 0)
    );
    for blk in 0..(m.bus.ram.len() >> 16) {
        let b = &m.bus.ram[blk << 16..(blk + 1) << 16];
        let nz = b.iter().filter(|x| **x != 0).count();
        let mut seen = [false; 256];
        for x in b {
            seen[*x as usize] = true;
        }
        println!(
            "ram blk {blk:02X}: nonzero={nz} distinct={}",
            seen.iter().filter(|x| **x).count()
        );
    }
    if let Ok(path) = std::env::var("DUMP") {
        std::fs::write(path, &m.bus.ram).unwrap();
    }
    {
        let off = if m.cpu.mmu.active {
            m.cpu.mmu.test(&mut m.bus, 0, 5, false).1.phys as usize
        } else {
            0
        };
        let l = |a: usize| u32::from_be_bytes(m.bus.ram[off + a..off + a + 4].try_into().unwrap());
        println!(
            "lowmem at phys {off:X}: ScrnBase={:08X} MainDevice={:08X} Ticks={} MemTop={:08X} ScreenRow={:04X}",
            l(0x824),
            l(0x8A4),
            l(0x16A),
            l(0x108),
            u16::from_be_bytes([m.bus.ram[off + 0x106], m.bus.ram[off + 0x107]])
        );
    }
    if std::env::var_os("VDAC").is_some() {
        let v = &m.bus.rbv.vdac;
        println!(
            "vdac distinct: {:?}",
            v.iter()
                .enumerate()
                .fold(Vec::<(usize, [u8; 3])>::new(), |mut a, (i, c)| {
                    if a.last().map(|x| x.1) != Some(*c) {
                        a.push((i, *c));
                    }
                    a
                })
        );
    }
    if std::env::var_os("MMU").is_some() {
        let mm = &m.cpu.mmu;
        println!(
            "tc={:08X} crp={:016X} srp={:016X} tt0={:08X} tt1={:08X}",
            mm.tc, mm.crp, mm.srp, mm.tt0, mm.tt1
        );
        for a in [
            0u32,
            0x7B_0000,
            0x7F_F000,
            0xB0_0000,
            0xB0_8000,
            0xB1_0000,
            0xB8_0000,
            0xFBB0_8000,
            0xD0_0000,
        ] {
            let (sr, w) = m.cpu.mmu.test(&mut m.bus, a, 5, false);
            println!(
                "logical {a:08X} -> phys {:08X} mmusr={sr:04X} shift={} levels={} last_desc={:08X}",
                w.phys, w.shift, w.levels, w.last_desc
            );
        }
    }
    if std::env::var_os("CODE").is_some() {
        use mac_cpu_68k::Bus;
        let (_, w) = m.cpu.mmu.test(&mut m.bus, m.cpu.pc & !0xF, 6, false);
        let v: Vec<u8> = (0..24u32)
            .map(|i| m.bus.read8(w.phys.wrapping_add(i)))
            .collect();
        println!(
            "code at logical {:08X} (phys {:08X}): {}",
            m.cpu.pc & !0xF,
            w.phys,
            v.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
    }
    if std::env::var_os("DIAG").is_some() {
        use mac_cpu_68k::Bus;
        let mut h = std::collections::HashMap::<u32, u32>::new();
        for _ in 0..3000 {
            *h.entry(m.cpu.pc & !0xFF).or_default() += 1;
            for _ in 0..200 {
                m.step();
            }
        }
        let mut traps = std::collections::HashMap::<u16, u32>::new();
        let mut callers = std::collections::HashMap::<u32, u32>::new();
        for _ in 0..20_000_000u32 {
            if m.cpu.pc == 0x4080_99B0 {
                let sp = m.cpu.a[7];
                let pa = m.cpu.mmu.test(&mut m.bus, sp + 2, 5, false).1.phys;
                let ret = m.bus.read32(pa);
                let pw = m.cpu.mmu.test(&mut m.bus, ret, 5, false).1.phys;
                *traps.entry(m.bus.read16(pw)).or_default() += 1;
                *callers.entry(ret).or_default() += 1;
            }
            m.step();
        }
        let mut t: Vec<_> = traps.into_iter().collect();
        t.sort_by_key(|x| std::cmp::Reverse(x.1));
        println!("traps: {:04X?}", &t[..t.len().min(8)]);
        println!("callers: {:08X?}", callers);
        let mut v: Vec<_> = h.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        println!("pc pages: {:08X?}", &v[..v.len().min(8)]);
        let sp = m.cpu.a[7];
        let st: Vec<u32> = (0..8).map(|i| m.bus.read32(sp + 4 * i)).collect();
        println!(
            "pc={:08X} sr={:04X} sp={sp:08X} stack={st:08X?}",
            m.cpu.pc,
            m.cpu.sr()
        );
    }
    println!(
        "scsi: blocks_read={} selections={} cmds(first 40)={:02X?}",
        m.bus.scsi.blocks_read,
        m.bus.scsi.selections.len(),
        m.bus
            .scsi
            .commands
            .iter()
            .take(40)
            .map(|c| c.iter().take(6).copied().collect::<Vec<_>>())
            .collect::<Vec<_>>()
    );
    println!(
        "a7={:08X} last_fault={:08X} d0-d3={:08X?} a0-a3={:08X?}",
        m.cpu.a[7],
        m.bus.last_fault,
        &m.cpu.d[..4],
        &m.cpu.a[..4]
    );
    println!(
        "pc={:08X} berr={} faults={:08X?}",
        m.cpu.pc, m.bus.bus_errors, m.bus.fault_log
    );
    for (pc, a, v, w) in &m.bus.io_log {
        println!("{pc:08X} {} {a:08X} {v:02X}", if *w { "W" } else { "R" });
    }
}
