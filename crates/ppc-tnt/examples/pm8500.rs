//! Run the Power Macintosh 8500's ROM headless and report what it touched:
//! `cargo run --release -p ppc-tnt --example pm8500 -- ROM [Minstr]`.
//!
//! Environment: `UNMAPPED=n` prints the first n accesses to addresses no
//! device answers (default 60); `PCILOG=n` the first n configuration
//! cycles; `RAM_MB` (default 64); `CONTROL=1` Control's and the RaDACal's
//! registers at the end; `SCREEN=file.ppm` the screen; `VRAM_MB` (2 or
//! 4); `MONITOR=6,2B` the monitor's sense codes (standard, extended);
//! `SOUND=1` the AWACS's state and the sound stream's level at the end,
//! `AUDIO=file.wav` the stream as a WAV file (both in the plain run);
//! `DISK=0=a.hda,...` disks on the internal SCSI bus (MESH), `EXTDISK`
//! the external one (53C94), `CDROM=3=disc.iso` a CD-ROM drive on the
//! internal bus; `SCSI_DRIVER=driver.bin` wraps bare HFS volumes given to
//! `DISK`/`EXTDISK` in a partition map with that driver; `SCSI=1` both
//! chips' counts at the end; `MESHTRACE=1` MESH's register accesses from
//! the first command to a disk on. `SPYIO=lo-hi` (with `SPYFROM`
//! million instructions first, `SPYMAX` lines) prints every access to
//! physical addresses in the range; `SPY68=from-to` every access outside
//! RAM and ROM while the 68k program counter goes through the range;
//! `BREAK68=from-to` the 68k registers there (`BREAKN` times,
//! `BREAKMEM=addr` with 48 bytes of RAM).

use ppc_tnt::Pm8500;

fn env_num(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("ROM");
    let millions: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let mut m = Pm8500::with_vram(env_num("RAM_MB", 64), env_num("VRAM_MB", 2));
    // The host sound stream (44,100 Hz stereo), drained in the plain run.
    let mut pcm: Vec<i16> = Vec::new();
    // A SCSI driver to wrap bare HFS volumes with (Apple's, from a disk).
    let driver = std::env::var("SCSI_DRIVER")
        .ok()
        .map(|p| std::fs::read(p).expect("SCSI driver"));
    for (var, external) in [("DISK", false), ("EXTDISK", true)] {
        // `id=image[,id=image...]`: disks on the internal (MESH) or external
        // (53C94) bus, read into memory (the file is not written).
        if let Ok(list) = std::env::var(var) {
            for item in list.split(',') {
                let (id, path) = item.split_once('=').expect("id=image");
                let image = std::fs::read(path).expect("disk image");
                let image = mac_core::hda::ensure_partitioned(&image, driver.as_deref())
                    .expect("a partitioned disk, or SCSI_DRIVER for a bare volume");
                let id: u8 = id.parse().unwrap();
                if external {
                    m.attach_external_disk(id, image);
                } else {
                    m.attach_internal_disk(id, image);
                }
            }
        }
    }
    if let Ok(v) = std::env::var("CDROM") {
        // `id=image`: a CD-ROM drive with a disc on the internal bus.
        let (id, path) = v.split_once('=').expect("id=image");
        let image = std::fs::read(path).expect("disc image");
        m.bus.internal.attach_cdrom(id.parse().unwrap(), image);
    }
    if let Ok(v) = std::env::var("MONITOR") {
        // The monitor's sense codes, `standard,extended` in hex.
        let (a, b) = v.split_once(',').expect("standard,extended");
        m.bus.control.set_monitor(ppc_tnt::control::Monitor {
            standard: u8::from_str_radix(a, 16).unwrap(),
            extended: u8::from_str_radix(b, 16).unwrap(),
        });
    }
    assert!(m.load_rom(&rom), "a 4 MB ROM");
    if let Ok(list) = std::env::var("SETENV") {
        // Open Firmware variables, `name=value;...`, written into NVRAM
        // before the start (the Beige G3's Old World block).
        let mut of = ppc_g3::nvram::OfConfig::default();
        for kv in list.split(';').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').expect("name=value");
            assert!(of.set(k, v), "unknown variable {k}");
        }
        assert!(of.write(&mut m.bus.nvram));
    }
    m.bus.watch_value = std::env::var("WATCH")
        .ok()
        .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok());
    let t = std::time::Instant::now();
    if let Ok(lim) = std::env::var("RUNAWAY68") {
        // Follow the 68k emulator's program counter (r24, while the
        // PowerPC runs the emulator at 0x68xxxxxx) and print its last
        // jumps when it first reaches an address at or above `lim`.
        let lim = u32::from_str_radix(lim.trim_start_matches("0x"), 16).unwrap();
        let mut ring = std::collections::VecDeque::new();
        let mut prev = 0u32;
        let mut shown = false;
        for i in 0..millions * 1_000_000 {
            if m.cpu.pc >> 24 == 0x68 && m.cpu.msr & 0x4000 != 0 {
                let p = m.cpu.gpr[24];
                if p.wrapping_sub(prev) > 16 {
                    match ring.back_mut() {
                        Some((_, a, b, n)) if *a == prev && *b == p => *n += 1,
                        _ => {
                            if ring.len() == 160 {
                                ring.pop_front();
                            }
                            ring.push_back((i, prev, p, 1u64));
                        }
                    }
                }
                prev = p;
                if p == 0xFFCC_F160 && !shown {
                    shown = true;
                    println!(
                        "at {p:08X}: d0-d7 {:08X?}\n  a0-a7 {:08X?}",
                        &m.cpu.gpr[8..16],
                        &m.cpu.gpr[16..24]
                    );
                }
                if p >= lim && p < 0x6000_0000 {
                    println!("68k pc {p:08X} at instruction {i}; jumps (instr, from, to):");
                    for (i, a, b, n) in &ring {
                        println!("  {i:>10} {a:08X} -> {b:08X} x{n}");
                    }
                    break;
                }
            }
            m.cpu.step(&mut m.bus);
            if i % 256 == 255 {
                m.bus.advance(256);
                m.cpu.ext_irq = m.bus.irq_pending();
            }
        }
        if std::env::var("JUMPS").is_ok() {
            for (i, a, b, n) in &ring {
                println!("  {i:>10} {a:08X} -> {b:08X} x{n}");
            }
        }
    } else if let Some(b) = std::env::var("BREAK")
        .ok()
        .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
    {
        // One instruction at a time until the PC reaches `b`.
        let mut last = Vec::new();
        for i in 0..millions * 1_000_000 {
            if m.cpu.pc == b {
                println!(
                    "BREAK at {b:08X} after {i} instructions; srr0 {:08X} srr1 {:08X}",
                    m.cpu.srr0, m.cpu.srr1
                );
                for (n, r) in m.cpu.gpr.iter().enumerate() {
                    print!("r{n}={r:08X}{}", if n % 8 == 7 { "\n" } else { " " });
                }
                println!("last pcs: {last:08X?}");
                break;
            }
            if last.len() == 24 {
                last.remove(0);
            }
            last.push(m.cpu.pc);
            m.cpu.step(&mut m.bus);
            if i % 256 == 255 {
                m.bus.advance(256);
                m.cpu.ext_irq = m.bus.irq_pending();
            }
        }
    } else if let Ok(v) = std::env::var("SPYIO") {
        // `lo-hi` (hex, physical): run normally for SPYFROM million
        // instructions, then print every access in [lo, hi) for the rest,
        // at most SPYMAX lines.
        let (a, b) = v.split_once('-').expect("lo-hi");
        let a = u32::from_str_radix(a, 16).unwrap();
        let b = u32::from_str_radix(b, 16).unwrap();
        let from = env_num("SPYFROM", 0) as u64 * 1_000_000;
        let mut left = env_num("SPYMAX", 2000);
        m.run(from);
        for i in from..millions * 1_000_000 {
            let pc = m.cpu.pc;
            let mut spy = Spy {
                bus: &mut m.bus,
                log: Vec::new(),
            };
            m.cpu.step(&mut spy);
            for (w, pa, n, v) in spy.log {
                if (a..b).contains(&pa) && left > 0 {
                    left -= 1;
                    let rw = if w { "W" } else { "R" };
                    println!("  {i} {pc:08X} {rw} {pa:08X}/{n} {v:08X}");
                }
            }
            if i % 256 == 255 {
                m.bus.advance(256);
                m.cpu.ext_irq = m.bus.irq_pending();
            }
            if left == 0 {
                break;
            }
        }
    } else if let Ok(v) = std::env::var("SPY68") {
        // `from-to` (hex): once the 68k program counter (r24) enters
        // [from, to), print every access outside RAM and ROM until it
        // leaves for an address at or past `to`.
        let (a, b) = v.split_once('-').expect("from-to");
        let a = u32::from_str_radix(a, 16).unwrap();
        let b = u32::from_str_radix(b, 16).unwrap();
        let mut spying = false;
        for i in 0..millions * 1_000_000 {
            let p = m.cpu.gpr[24];
            let emu = m.cpu.pc >> 24 == 0x68;
            if emu && (a..b).contains(&p) && !spying {
                println!("spy from {p:08X} at {i}");
                spying = true;
            }
            if spying && emu && p >= b && p < b + 0x40 {
                println!("spy ends at {p:08X}, {i}");
                break;
            }
            if spying {
                let pc = m.cpu.pc;
                let mut spy = Spy {
                    bus: &mut m.bus,
                    log: Vec::new(),
                };
                m.cpu.step(&mut spy);
                for (w, pa, n, v) in spy.log {
                    println!(
                        "  {pc:08X} r24 {:08X} {} {pa:08X}/{n} {v:08X}",
                        m.cpu.gpr[24],
                        if w { "W" } else { "R" }
                    );
                }
            } else {
                m.cpu.step(&mut m.bus);
            }
            if i % 256 == 255 {
                m.bus.advance(256);
                m.cpu.ext_irq = m.bus.irq_pending();
            }
        }
    } else if let Ok(v) = std::env::var("BREAK68") {
        // `from-to` (hex): print the 68k registers each time the 68k
        // emulator's program counter (r24) is in [from, to), at most 20
        // times.
        let (a, b) = v.split_once('-').expect("from-to");
        let a = u32::from_str_radix(a, 16).unwrap();
        let b = u32::from_str_radix(b, 16).unwrap();
        let mut hits = 0;
        let mut was_in = false;
        for i in 0..millions * 1_000_000 {
            let p = m.cpu.gpr[24];
            let inside = m.cpu.pc >> 24 == 0x68 && (a..b).contains(&p);
            if inside && !was_in {
                println!(
                    "68k {p:08X} at {i}: d0-d7 {:08X?}\n  a0-a6 {:08X?} a7 {:08X}",
                    &m.cpu.gpr[8..16],
                    &m.cpu.gpr[16..23],
                    m.cpu.gpr[1]
                );
                if let Ok(at) = std::env::var("BREAKMEM") {
                    // Bytes of RAM (physical) at a hex address.
                    let at = u32::from_str_radix(&at, 16).unwrap() as usize;
                    println!("  mem {at:08X}: {:02X?}", &m.bus.ram[at..at + 48]);
                }
                hits += 1;
                if hits == env_num("BREAKN", 20) {
                    break;
                }
            }
            was_in = inside;
            m.cpu.step(&mut m.bus);
            if i % 256 == 255 {
                m.bus.advance(256);
                m.cpu.ext_irq = m.bus.irq_pending();
            }
        }
    } else if std::env::var("MESHTRACE").is_ok() {
        // MESH's register reads and writes from the first selection of a
        // disk on, for a few million instructions.
        m.bus.scsi.mesh.trace_reads = true;
        let mut after = None;
        for i in 0..millions {
            m.run(1_000_000);
            if after.is_none() && m.bus.scsi.mesh.scsi_commands.iter().any(|n| *n > 0) {
                after = Some(i);
            }
            if after.is_some_and(|a| i >= a + 3) {
                break;
            }
        }
        for (r, v) in &m.bus.scsi.mesh.log {
            print!(
                "{}{:X}={v:02X} ",
                if r & 0x80 != 0 { 'r' } else { 'w' },
                r & 15
            );
        }
        println!();
    } else {
        for _ in 0..millions {
            m.run(1_000_000);
            m.drain_audio(&mut pcm);
        }
    }
    if let Some(k) = std::env::var("PCHIST")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        // k million more instructions one at a time: where the time goes,
        // and which exception vectors are entered.
        let mut hist = std::collections::HashMap::<u32, u64>::new();
        let hist_gran: u32 = std::env::var("GRAN")
            .ok()
            .and_then(|v| u32::from_str_radix(&v, 16).ok())
            .unwrap_or(0);
        let mut vectors = std::collections::BTreeMap::<u32, u64>::new();
        let mut samples = Vec::new();
        let mut hist68 = std::collections::HashMap::<u32, u64>::new();
        let gran: u32 = std::env::var("GRAN68")
            .ok()
            .and_then(|v| u32::from_str_radix(&v, 16).ok())
            .unwrap_or(0xF);
        let mut dars = std::collections::BTreeMap::<(u32, u32, u32), u64>::new();
        for i in 0..k * 1_000_000 {
            let pc = m.cpu.pc;
            *hist.entry(pc & !hist_gran).or_insert(0) += 1;
            if pc >> 24 == 0x68 && m.cpu.msr & 0x4000 != 0 {
                *hist68.entry(m.cpu.gpr[24] & !gran).or_insert(0) += 1;
            }
            if pc & 0xFFFF_F0FF == 0xFFF0_0000 || pc & 0xFFFF_F0FF == 0 {
                *vectors.entry(pc).or_insert(0) += 1;
                if pc & 0xFFF == 0x300 && samples.len() < 12 {
                    // The 68k emulator's registers: r24 is the 68k PC.
                    let pc68 = m.cpu.gpr[24];
                    let op = m
                        .cpu
                        .ram_index(&m.bus.ram, pc68.wrapping_sub(2), ppc_core::Access::Read)
                        .map(|i| u16::from_be_bytes([m.bus.ram[i], m.bus.ram[i + 1]]));
                    samples.push((m.cpu.dar, m.cpu.srr0, pc68, op, m.cpu.gpr[8..16].to_vec()));
                }
                if pc & 0xFFF == 0x300 {
                    *dars
                        .entry((m.cpu.dar, m.cpu.dsisr, m.cpu.srr0))
                        .or_insert(0) += 1;
                }
            }
            m.cpu.step(&mut m.bus);
            if i % 256 == 255 {
                m.bus.advance(256);
                m.cpu.ext_irq = m.bus.irq_pending();
            }
        }
        let mut h: Vec<_> = hist.into_iter().collect();
        h.sort_by_key(|a| std::cmp::Reverse(a.1));
        let mut h68: Vec<_> = hist68.into_iter().collect();
        h68.sort_by_key(|a| std::cmp::Reverse(a.1));
        println!(
            "68k pc histogram (16-byte lines): {:08X?}",
            &h68[..h68.len().min(40)]
        );
        println!("pc histogram: {:08X?}", &h[..h.len().min(24)]);
        for x in &samples {
            println!(
                "  DSI dar {:08X} srr0 {:08X} 68k pc {:08X} op {:04X?} r8-r15 {:08X?}",
                x.0, x.1, x.2, x.3, x.4
            );
        }
        println!(
            "DSI (dar, dsisr, srr0): {:08X?}",
            dars.iter().take(20).collect::<Vec<_>>()
        );
        println!(
            "vectors: {vectors:08X?}; srr0 {:08X} srr1 {:08X}",
            m.cpu.srr0, m.cpu.srr1
        );
    }
    println!(
        "{} M instructions in {:.1} s; pc {:08X} msr {:08X} lr {:08X} frames {}",
        millions,
        t.elapsed().as_secs_f64(),
        m.cpu.pc,
        m.cpu.msr,
        m.cpu.lr,
        m.bus.frames
    );
    if let Ok(cmds) = std::env::var("OF") {
        // Lines for the Open Firmware prompt, `;`-separated.
        for line in cmds.split(';') {
            match m.of_command(line, 2_000_000_000) {
                Some(out) => println!("{out}"),
                None => println!("(no prompt after {line:?})"),
            }
        }
    }
    let n = env_num("UNMAPPED", 60);
    println!("first unmapped accesses:");
    for ((a, size, w), v) in m.bus.unmapped_log.iter().take(n) {
        println!("  {} {a:08X}/{size} {v:08X}", if *w { 'W' } else { 'R' });
    }
    println!("unmapped addresses by count:");
    let mut all: Vec<_> = m.bus.unmapped.iter().collect();
    all.sort_by_key(|a| std::cmp::Reverse(*a.1));
    for ((a, size, w), c) in all.iter().take(n) {
        println!("  {} {a:08X}/{size} x{c}", if *w { 'W' } else { 'R' });
    }
    for (b, addr, v, w) in m.bus.pci_log.iter().take(env_num("PCILOG", 40)) {
        println!(
            "  pci {b} {} {addr:08X} {v:08X}",
            if *w { 'W' } else { 'R' }
        );
    }
    println!(
        "gc int event {:08X} enable {:08X} level {:08X}; via ifr {:02X} ier {:02X}; ticks {:08X}",
        m.bus.int_event,
        m.bus.int_enable,
        m.bus.int_level,
        m.bus.via.ifr,
        m.bus.via.ier,
        u32::from_be_bytes(m.bus.ram[0x16A..0x16E].try_into().unwrap())
    );
    if let Ok(list) = std::env::var("LOWMEM") {
        // Low-memory longs (68k addresses) and where they point.
        for a in list.split(',') {
            let a = u32::from_str_radix(a, 16).unwrap();
            let pa = m.cpu.ram_index(&m.bus.ram, a, ppc_core::Access::Read);
            let v = pa.map(|i| u32::from_be_bytes(m.bus.ram[i..i + 4].try_into().unwrap()));
            let to = v.and_then(|v| {
                m.cpu.translate_peek(v, ppc_core::Access::Read, |p| {
                    m.bus
                        .ram
                        .get(p as usize..p as usize + 4)
                        .map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()))
                })
            });
            println!("  [{a:08X}] (phys {pa:X?}) = {v:08X?} -> phys {to:08X?}");
        }
    }
    if let Ok(path) = std::env::var("DUMPRAM") {
        std::fs::write(path, &m.bus.ram).unwrap();
    }
    if let Ok(path) = std::env::var("DUMPNVRAM") {
        std::fs::write(path, &m.bus.nvram).unwrap();
    }
    if std::env::var("INTLOG").is_ok() {
        println!("interrupt register log: {:08X?}", m.bus.int_log);
    }
    if m.bus.watch_value.is_some() {
        println!("watched stores: {:08X?}", m.bus.watched);
    }
    if std::env::var("HH").is_ok() {
        println!("hammerhead: {:X?}", m.bus.hammerhead);
    }
    println!("Finder running: {}", m.finder_running());
    if std::env::var("SOUND").is_ok() {
        let a = &m.bus.sound.awacs;
        let loud = pcm.iter().filter(|s| s.unsigned_abs() > 64).count();
        println!(
            "awacs: control {:08X}, rate {} Hz, codec regs {:03X?}, gain {:?}, {} codec writes, {} frames played; output channel {} descriptors, status {:08X}; host stream {} frames, {} samples above 64, peak {}",
            a.read(0),
            a.rate(),
            a.regs,
            a.gain(),
            a.codec_writes,
            a.frames_played,
            m.bus.sound.out_dma.descriptors,
            m.bus.sound.out_dma.raw_status(),
            pcm.len() / 2,
            loud,
            pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0)
        );
    }
    if let Ok(path) = std::env::var("AUDIO") {
        // 44,100 Hz 16-bit stereo WAV.
        let data: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 0x0002_0001, 44_100, 44_100 * 4, 0x0010_0004] {
            wav.extend_from_slice(&v.to_le_bytes());
        }
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::write(&path, wav).expect("write the WAV");
        println!("{} frames of sound written to {path}", pcm.len() / 2);
    }
    if std::env::var("SCSI").is_ok() {
        let s = &m.bus.scsi;
        println!(
            "mesh: {} sequence commands, selection time-outs by ID {:?}, SCSI commands by ID {:?}; 53C94: {} commands, {}",
            s.mesh.commands,
            s.mesh.timeouts,
            s.mesh.scsi_commands,
            s.curio.commands,
            s.curio.describe()
        );
        println!(
            "  mesh DMA descriptors {}, 53C94 DMA descriptors {}; last MESH writes {:02X?}",
            s.mesh_dma.descriptors,
            s.curio_dma.descriptors,
            &s.mesh.log[s.mesh.log.len().saturating_sub(40)..]
        );
    }
    if std::env::var("CONTROL").is_ok() {
        let c = &m.bus.control;
        println!(
            "control regs {:X?}\n  mode {:?} enabled {} frames {}; radacal addr {:02X} regs 10-2F {:02X?}",
            c.regs,
            c.mode(),
            c.enabled(),
            c.frames,
            c.dac.addr,
            &c.dac.regs[0x10..0x30]
        );
        println!(
            "  clut 0-15 {:02X?} cursor {:02X?}; writes (LE, BE) by size 1/2/4 {:?}",
            &c.dac.clut[..16],
            c.dac.cursor_clut,
            c.aperture_writes
        );
        for (vram, off, size, v, w) in &m.bus.control_log {
            println!(
                "  {} {} {off:06X}/{size} {v:08X}",
                if *vram { "vram" } else { "reg " },
                if *w { 'W' } else { 'R' }
            );
        }
    }
    if let Ok(v) = std::env::var("VRAM") {
        // VRAM bytes: `offset,length` in hex.
        let (o, n) = v.split_once(',').unwrap();
        let o = usize::from_str_radix(o, 16).unwrap();
        let n = usize::from_str_radix(n, 16).unwrap();
        for (i, row) in m.bus.control.vram[o..o + n].chunks(32).enumerate() {
            println!("  vram {:06X}: {row:02X?}", o + 32 * i);
        }
    }
    if let Ok(path) = std::env::var("SCREEN") {
        // The screen as a binary PPM.
        let mut px = Vec::new();
        match m.render_xrgb(&mut px) {
            Some((w, h)) => {
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                for p in &px {
                    out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
                }
                std::fs::write(&path, out).unwrap();
                println!("screen {w}x{h} written to {path}");
            }
            None => println!("no screen: Control's display is off"),
        }
    }
    let text = ppc_tnt::plain_text(&m.bus.console);
    if !text.is_empty() {
        println!("serial:\n{text}");
    }
}

/// The board, with every access outside RAM and ROM noted.
struct Spy<'a> {
    bus: &'a mut ppc_tnt::TntBus,
    log: Vec<(bool, u32, u8, u32)>,
}

impl Spy<'_> {
    fn note(&mut self, w: bool, pa: u32, n: u8, v: u32) {
        if pa as usize >= self.bus.ram.len() && pa < 0xFFC0_0000 {
            self.log.push((w, pa, n, v));
        }
    }
}

impl ppc_core::Bus for Spy<'_> {
    fn read8(&mut self, pa: u32) -> u8 {
        let v = self.bus.read8(pa);
        self.note(false, pa, 1, v.into());
        v
    }
    fn write8(&mut self, pa: u32, v: u8) {
        self.note(true, pa, 1, v.into());
        self.bus.write8(pa, v);
    }
    fn read16(&mut self, pa: u32) -> u16 {
        let v = self.bus.read16(pa);
        self.note(false, pa, 2, v.into());
        v
    }
    fn read32(&mut self, pa: u32) -> u32 {
        let v = self.bus.read32(pa);
        self.note(false, pa, 4, v);
        v
    }
    fn write16(&mut self, pa: u32, v: u16) {
        self.note(true, pa, 2, v.into());
        self.bus.write16(pa, v);
    }
    fn write32(&mut self, pa: u32, v: u32) {
        self.note(true, pa, 4, v);
        self.bus.write32(pa, v);
    }
    fn fetch32(&mut self, pa: u32) -> u32 {
        self.bus.fetch32(pa)
    }
    fn external_interrupt(&mut self) -> bool {
        self.bus.external_interrupt()
    }
}
