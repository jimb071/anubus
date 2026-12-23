//! Boot the Macintosh Quadra 700 ROM headless and report how far it gets.
//!   cargo run --release -p mac-classic --example quadra700 -- [ROM] [frames]
//! Env: RAM_MB (default 8), WOMBAT=650|800|c650|c610|610 (a Wombat-board Mac), HDA=path (SCSI ID 0), IOLOG=N prints the first N
//! I/O accesses, LOGAFTER=frame LOGN=N logs N accesses from that frame, TRACE=N prints the PC of the first N instructions,
//! DAFBLOG=1 prints the first DAFB register accesses, SENSE=hex sets the
//! DAFB monitor-sense value.
use mac_classic::quadra700::Quadra700;
use mac_classic::Guest68k;
use mac_core::Machine;

fn main() {
    let mut a = std::env::args().skip(1);
    let rom_path = a
        .next()
        .unwrap_or_else(|| "roms/68040/Quadra700-900_420DBFF3.rom".into());
    let frames: u32 = a.next().and_then(|s| s.parse().ok()).unwrap_or(120);
    let ram_mb: usize = std::env::var("RAM_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8);
    let rom = std::fs::read(&rom_path).expect("ROM");
    // Q900=1 runs the Quadra 900 model; WOMBAT=650 or 800 the Quadra 650 or
    // 800, c650, c610 or 610 the Centris 650, Centris 610 or Quadra 610 (with
    // their ROM, `MacQuadra650_F1ACAD13.rom`).
    let wombat = {
        use mac_classic::quadra700::Wombat;
        match std::env::var("WOMBAT").as_deref() {
            Ok("650") => Some(Wombat::Quadra650),
            Ok("800") => Some(Wombat::Quadra800),
            Ok("c650") => Some(Wombat::Centris650),
            Ok("c610") => Some(Wombat::Centris610),
            Ok("610") => Some(Wombat::Quadra610),
            _ => None,
        }
    };
    let mut m = if let Some(model) = wombat {
        Quadra700::new_wombat(rom, ram_mb << 20, model)
    } else if std::env::var("Q900").is_ok() {
        Quadra700::new_quadra900(rom, ram_mb << 20)
    } else {
        Quadra700::new(rom, ram_mb << 20)
    };
    if let Some(v) = std::env::var("SENSE")
        .ok()
        .and_then(|s| u8::from_str_radix(&s, 16).ok())
    {
        m.bus.dafb.monitor_code = v;
    }
    if let Ok(list) = std::env::var("FAULT_TOPS") {
        for t in list.split(',') {
            if let Ok(v) = usize::from_str_radix(t.trim(), 16) {
                m.bus.fault_tops[v & 0xFF] = true;
            }
        }
    }
    if let Some(v) = std::env::var("VIA_PA")
        .ok()
        .and_then(|s| u8::from_str_radix(&s, 16).ok())
    {
        m.bus.via.pa_in = v;
    }
    if let Some(v) = std::env::var("VIA2_PB")
        .ok()
        .and_then(|s| u8::from_str_radix(&s, 16).ok())
    {
        m.bus.via2.pb_in = v;
    }
    // IOFILTER=lo-hi (hex offsets in the I/O space) keeps only those accesses, as a ring.
    if let Ok(r) = std::env::var("IOFILTER") {
        let (lo, hi) = r.split_once('-').expect("lo-hi");
        m.bus.io_log_filter = Some((
            u32::from_str_radix(lo, 16).expect("lo"),
            u32::from_str_radix(hi, 16).expect("hi"),
        ));
    }
    if let Some(n) = std::env::var("IOLOG").ok().and_then(|s| s.parse().ok()) {
        m.bus.io_log_limit = n;
    }
    // CARD=D puts the colour video card in a slot; CARDSIZE=5120x1440 gives it
    // a monitor of that size (CARDVRAM=kb overrides the video RAM).
    if let Ok(slot) = std::env::var("CARD") {
        let size = std::env::var("CARDSIZE").ok().and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        });
        let vram = std::env::var("CARDVRAM")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| {
                size.map_or(4096, |(w, h)| {
                    mac_core::colorfb::native_vram_kb(w, h) as usize
                })
            });
        println!(
            "install card in {slot} ({vram} KB, {size:?}): {}",
            m.install_card_sized(&slot, "anubus-gfx", vram, size)
        );
    }
    if let Ok(h) = std::env::var("CD") {
        // CD=none is a drive without a disc.
        if h == "none" {
            m.bus.scsi.attach_empty_cdrom(3);
        } else {
            m.bus.scsi.attach_cdrom(3, std::fs::read(h).expect("CD"));
        }
    }
    if let Ok(h) = std::env::var("HDA2") {
        m.bus.scsi.attach_disk(1, std::fs::read(h).expect("HDA2"));
    }
    if let Ok(h) = std::env::var("HDA") {
        let path = std::path::Path::new(&h);
        // A sparse image (MCSPARSE) is used in place, like the desktop does.
        let sparse = std::fs::read(path)
            .map(|b| b.starts_with(b"MCSPARSE"))
            .unwrap_or(false);
        if sparse {
            let img = mac_core::sparse::SparseImage::open(path).expect("sparse image");
            m.bus
                .scsi
                .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
        } else {
            m.bus.scsi.attach_disk(0, std::fs::read(path).expect("HDA"));
        }
    }
    // PRAM="8A=05,10=A8" presets parameter RAM bytes (hex) before the boot;
    // PRAMFILE=path loads all 256 bytes; PRAMDUMP=1 prints them at the end.
    if let Ok(path) = std::env::var("PRAMFILE") {
        if let Ok(p) = <[u8; 256]>::try_from(std::fs::read(path).expect("PRAMFILE")) {
            m.set_pram(&p);
        }
    }
    if let Ok(list) = std::env::var("PRAM") {
        for tok in list.split(',') {
            if let Some((a, v)) = tok.split_once('=') {
                let a = usize::from_str_radix(a.trim(), 16).expect("PRAM address");
                m.bus.rtc.pram[a & 0xFF] = u8::from_str_radix(v.trim(), 16).expect("PRAM value");
            }
        }
    }
    if std::env::var("ACCEL").as_deref() == Ok("0") {
        m.accel = false;
    }
    // BOOST=n runs the 68040 n times faster than 25 MHz.
    if let Some(n) = std::env::var("BOOST").ok().and_then(|s| s.parse().ok()) {
        m.cpu_boost = n;
    }
    // FLOPPY=image puts a disk in the internal drive; CLOCK=unix seconds sets the clock.
    if let Ok(f) = std::env::var("FLOPPY") {
        println!(
            "floppy mounted: {}",
            m.mount_floppy(std::fs::read(f).expect("FLOPPY"), false)
        );
    }
    if let Some(t) = std::env::var("CLOCK").ok().and_then(|s| s.parse().ok()) {
        m.set_clock_unix(t);
    }
    if let Some(n) = std::env::var("TRACE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
    {
        for _ in 0..n {
            let pc = m.cpu.pc;
            let sr = m.cpu.sr();
            m.step();
            println!(
                "{pc:08X} sr={sr:04X} d0={:08X} d7={:08X} a7={:08X} berr={}",
                m.cpu.d[0], m.cpu.d[7], m.cpu.a[7], m.bus.bus_errors
            );
        }
        return;
    }
    if let Some(bp) = std::env::var("BREAK")
        .ok()
        .and_then(|s| u32::from_str_radix(&s, 16).ok())
    {
        // Run until the PC first reaches `bp`, then show the last 80 PCs.
        let mut ring = std::collections::VecDeque::new();
        // BREAKN=k stops at the k-th arrival.
        let skip_hits: u32 = std::env::var("BREAKN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let mut hits = 0u32;
        for n in 0..400_000_000u64 {
            if m.cpu.pc == bp {
                hits += 1;
                if hits < skip_hits {
                    m.step();
                    continue;
                }
                println!("reached {bp:08X} after {n} instructions");
                {
                    use mac_cpu_68k::Bus;
                    let sp = m.cpu.a[7];
                    let at = |m: &mut Quadra700, a: u32| m.bus.read32(a);
                    println!(
                        "a7={sp:08X}: {:08X?}",
                        (0..6).map(|i| at(&mut m, sp + 4 * i)).collect::<Vec<_>>()
                    );
                    let t = at(&mut m, sp);
                    println!(
                        "*(a7)={t:08X}: {:08X?}",
                        (0..12)
                            .map(|i| at(&mut m, t.wrapping_add(4 * i)))
                            .collect::<Vec<_>>()
                    );
                    println!("d={:08X?} a={:08X?}", m.cpu.d, m.cpu.a);
                    if let Ok(list) = std::env::var("XL") {
                        // XL=addr,addr: translate logical addresses (supervisor data).
                        for tok in list.split(',') {
                            if let Ok(addr) = u32::from_str_radix(tok, 16) {
                                let (sr, w) = m.cpu.mmu.test(&mut m.bus, addr, 5, false);
                                println!("XL {addr:08X} -> mmusr={sr:04X} phys={:08X}", w.phys);
                            }
                        }
                    }
                    if let Ok(reg) = std::env::var("LMA") {
                        // LMA=n: dump 8 long words at address register An.
                        let n: usize = reg.parse().unwrap_or(0);
                        let base = m.cpu.a[n];
                        let words: Vec<u32> = (0..8).map(|i| m.bus.read32(base + 4 * i)).collect();
                        println!("LMA a{n}={base:08X}: {words:08X?}");
                    }
                    if let Ok(list) = std::env::var("LM") {
                        for tok in list.split(',') {
                            if let Ok(addr) = u32::from_str_radix(tok, 16) {
                                println!("LM {addr:08X} = {:08X}", m.bus.read32(addr));
                            }
                        }
                    }
                    if let Some(n) = std::env::var("AFTER")
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        for _ in 0..n {
                            println!(
                                "  next pc={:08X} sr={:04X} a7={:08X} vbr={:08X}",
                                m.cpu.pc,
                                m.cpu.sr(),
                                m.cpu.a[7],
                                m.cpu.vbr
                            );
                            m.step();
                        }
                        use mac_cpu_68k::Bus;
                        let sp = m.cpu.a[7];
                        let w = |m: &mut Quadra700, o: u32| m.bus.read16(sp + o);
                        println!("  frame sr={:04X} pc={:04X}{:04X} fmt/vec={:04X} ea={:04X}{:04X} ssw={:04X} fa={:04X}{:04X}", w(&mut m,0), w(&mut m,2), w(&mut m,4), w(&mut m,6), w(&mut m,8), w(&mut m,10), w(&mut m,12), w(&mut m,20), w(&mut m,22));
                    }
                    {
                        let a7 = m.cpu.a[7];
                        for (n, addr) in [("a7", a7), ("a7-4", a7.wrapping_sub(4))] {
                            let (sr, w) = m.cpu.mmu.test(&mut m.bus, addr, 5, true);
                            println!(
                                "write test {n} {addr:08X}: mmusr={sr:04X} phys={:08X}",
                                w.phys
                            );
                            println!(
                                "   translate(write) = {:?}",
                                m.cpu.mmu.translate(&mut m.bus, addr, 5, true)
                            );
                        }
                    }
                    let mm = &m.cpu.mmu;
                    println!(
                        "mmu tc={:04X} urp={:08X} srp={:08X} itt0={:08X} itt1={:08X} dtt0={:08X} dtt1={:08X} walks={}",
                        mm.tc, mm.urp, mm.srp, mm.itt0, mm.itt1, mm.dtt0, mm.dtt1, mm.walks
                    );
                }
                for (pc, d0, a0, a6) in &ring {
                    println!("  {pc:08X} d7={d0:08X} a0={a0:08X} a6={a6:08X}");
                }
                return;
            }
            if ring.len() == 80 {
                ring.pop_front();
            }
            ring.push_back((m.cpu.pc, m.cpu.d[7], m.cpu.a[0], m.cpu.a[6]));
            m.step();
        }
        println!("never reached");
        return;
    }
    if let Some(n) = std::env::var("PCSET")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    {
        // After `n` frames, list the distinct PCs of the next 200000 instructions.
        for _ in 0..n {
            m.step_frame();
        }
        let mut set = std::collections::BTreeSet::new();
        for _ in 0..200_000 {
            set.insert(m.cpu.pc);
            m.step();
        }
        for pc in set {
            print!("{pc:08X} ");
        }
        println!();
        return;
    }
    if let Ok(r) = std::env::var("WATCHW") {
        // WATCHW=lo-hi (hex): report the first writes into that RAM range.
        let (lo, hi) = r.split_once('-').expect("lo-hi");
        let (lo, hi) = (
            u32::from_str_radix(lo, 16).unwrap(),
            u32::from_str_radix(hi, 16).unwrap(),
        );
        m.bus.watch = Some((lo, hi));
        let limit: u64 = std::env::var("WATCHN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(30_000_000);
        for _ in 0..limit {
            m.step();
        }
        let mut last = (0u32, 0u32);
        for (pc, a, v) in &m.bus.watch_log {
            if (*pc, *a >> 8) != last {
                println!("write pc={pc:08X} addr={a:08X} val={v:02X}");
                last = (*pc, *a >> 8);
            }
        }
        return;
    }
    if let Some(pc) = std::env::var("WATCHPC")
        .ok()
        .and_then(|s| u32::from_str_radix(&s, 16).ok())
    {
        // Print the registers every time the PC reaches `pc` (first 40 times).
        let mut n = 0;
        for i in 0..400_000_000u64 {
            if m.cpu.pc == pc {
                println!(
                    "#{i} d0={:08X} d1={:08X} d2={:08X} a0={:08X} a1={:08X} d7={:08X}",
                    m.cpu.d[0], m.cpu.d[1], m.cpu.d[2], m.cpu.a[0], m.cpu.a[1], m.cpu.d[7]
                );
                let mm = &m.cpu.mmu;
                println!(
                    "     sr={:04X} vbr={:08X} mmu tc={:04X} urp={:08X} srp={:08X} itt0={:08X} itt1={:08X} dtt0={:08X} dtt1={:08X}",
                    m.cpu.sr(), m.cpu.vbr, mm.tc, mm.urp, mm.srp, mm.itt0, mm.itt1, mm.dtt0, mm.dtt1
                );
                if let Ok(a) = std::env::var("PROBE") {
                    let a = u32::from_str_radix(&a, 16).unwrap_or(0);
                    let (sr, w) = m.cpu.mmu.test(&mut m.bus, a, 5, false);
                    println!(
                        "     test {a:08X}: mmusr={sr:04X} phys={:08X} levels={} last_desc={:08X}",
                        w.phys, w.levels, w.last_desc
                    );
                }
                if i > 20_000_000 {
                    if let Ok(path) = std::env::var("DUMP") {
                        std::fs::write(path, &m.bus.ram).expect("dump");
                        return;
                    }
                }
                n += 1;
                if n >= 40000 {
                    return;
                }
            }
            m.step();
        }
        return;
    }
    if let Some(v) = std::env::var("WATCHA7")
        .ok()
        .and_then(|s| u32::from_str_radix(&s, 16).ok())
    {
        // Report the instruction that first makes A7 equal `v`.
        for n in 0..400_000_000u64 {
            let pc = m.cpu.pc;
            let before = m.cpu.a[7];
            m.step();
            if m.cpu.a[7] == v && before != v {
                println!("A7 became {v:08X} at {pc:08X} (instruction {n}), was {before:08X}");
                return;
            }
        }
        return;
    }
    // FIRSTHITS=lo-hi (hex) prints each PC of the range the first time it runs,
    // for up to FRAMES frames.
    if let Ok(r) = std::env::var("FIRSTHITS") {
        let (lo, hi) = r.split_once('-').expect("lo-hi");
        let lo = u32::from_str_radix(lo, 16).expect("lo");
        let hi = u32::from_str_radix(hi, 16).expect("hi");
        let mut seen = std::collections::BTreeSet::new();
        let mut n = 0u64;
        while m.frames < u64::from(frames) {
            let pc = m.cpu.pc;
            if (lo..hi).contains(&pc) && seen.insert(pc) {
                println!("HIT {pc:08X} #{n} frame {}", m.frames);
            }
            m.step();
            n += 1;
        }
        return;
    }
    let log_after: u32 = std::env::var("LOGAFTER")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let log_n: usize = std::env::var("LOGN")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    // WAV=file writes the audio of the run as 16-bit mono PCM.
    let wav = std::env::var("WAV").ok();
    let mut pcm: Vec<i16> = Vec::new();
    let bench_start = std::time::Instant::now();
    for f in 0..frames {
        if log_n > 0 && f == log_after {
            m.bus.io_log.clear();
            m.bus.io_log_limit = log_n;
        }
        m.step_frame();
        if wav.is_some() {
            use mac_core::Machine;
            m.drain_audio(&mut pcm);
        }
        if f % 60 == 0 {
            println!(
                "frame {f}: pc={:08X} sr={:04X} berr={} blocks={} halted={}",
                m.cpu.pc,
                m.cpu.sr(),
                m.bus.bus_errors,
                m.bus.scsi.blocks_read,
                m.cpu.halted
            );
        }
        if m.cpu.halted {
            break;
        }
    }
    // REDRAW=1: the guest's own QuickDraw paints, erases, pattern-fills and
    // inverts most of the screen (instructions per call; with ACCEL=0 they
    // are QuickDraw's own loops).
    if std::env::var("REDRAW").is_ok() {
        use mac_classic::quadra700::RectOp;
        let (w, h) = m.screen_size();
        let top: i16 = std::env::var("REDRAWTOP")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(40);
        let r = [top, 0, h as i16, w as i16];
        let t = std::time::Instant::now();
        let mut total = 0u64;
        for (name, op, pat) in [
            ("EraseRect", RectOp::Erase, [0u8; 8]),
            ("PaintRect", RectOp::Paint, [0; 8]),
            (
                "FillRect grey",
                RectOp::Fill,
                [0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55],
            ),
            ("InvertRect", RectOp::Invert, [0; 8]),
            ("FillRect white", RectOp::Fill, [0; 8]),
        ] {
            let f0 = m.frames;
            let n = m.guest_rect_call(op, r, pat, 40_000_000);
            total += n.unwrap_or(0);
            println!(
                "REDRAW {name}: {n:?} instructions, {} emulated frames",
                m.frames - f0
            );
        }
        // Scrolls of the whole screen below the menu bar, and screen-to-screen
        // copies of a large window-sized area.
        let area = [40i16, 0, h as i16, w as i16];
        for (name, dh, dv) in [
            ("up 16", 0i16, -16i16),
            ("down 16", 0, 16),
            ("left 8", -8, 0),
            ("right 300", 300, 0),
        ] {
            let f0 = m.frames;
            let r = m.guest_scroll_call(area, area, dh, dv, 40_000_000);
            total += r.as_ref().map_or(0, |r| r.0);
            println!(
                "REDRAW ScrollRect {name}: {:?} instructions, {} emulated frames, update region {:?}",
                r.as_ref().map(|r| r.0),
                m.frames - f0,
                r.map(|r| r.1[..5].to_vec())
            );
        }
        let (cw, ch) = ((w / 2) as i16, (h / 2) as i16);
        for (name, dx, dy) in [
            ("right/down 37,21", 37i16, 21i16),
            ("left/up 50,60", -50, -60),
        ] {
            let src = [100i16, 100, 100 + ch, 100 + cw];
            let dst = [100 + dy, 100 + dx, 100 + ch + dy, 100 + cw + dx];
            let f0 = m.frames;
            let n = m.guest_copy_call(src, dst, area, 40_000_000);
            total += n.unwrap_or(0);
            println!(
                "REDRAW CopyBits {name}: {n:?} instructions, {} emulated frames",
                m.frames - f0
            );
        }
        println!(
            "REDRAW total {total} instructions, {:.2} s of host time",
            t.elapsed().as_secs_f64()
        );
        // Let the cursor and anything else timed settle before the frame is
        // hashed (the slow path takes many more frames than the fast one).
        for _ in 0..180 {
            m.step_frame();
        }
    }
    // The rectangle fast path (ACCEL=0 before the run switches it off) and a
    // hash of the visible frame's bytes, to compare runs.
    if let Some((_, v)) = m.bus.nubus.video_card() {
        let f = mac_devices::nubus::NubusCard::color_frame(v).expect("frame");
        let n = f.stride * f.height as usize;
        let hash = f.vram[..n].iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        if std::env::var("RAWPIX").is_ok() {
            for y in [5usize, 60, 300] {
                let o = y * f.stride + 400 * 4;
                println!("RAW row {y}: {:02X?}", &f.vram[o..o + 16]);
            }
        }
        println!(
            "ACCEL on={} {:?} frame hash {hash:016X} ({}x{} {:?})",
            m.accel, m.accel_stats, f.width, f.height, f.depth
        );
    }
    // BENCH=1: host speed of the run (60.15 emulated frames are one second).
    if std::env::var("BENCH").is_ok() {
        let secs = bench_start.elapsed().as_secs_f64();
        let vram = m.bus.nubus.video_card().map_or(0, |(_, v)| v.vram_writes);
        // Instructions of 600 more frames, and their host time.
        let t = std::time::Instant::now();
        let (mut n, f0) = (0u64, m.frames);
        while m.frames < f0 + 600 {
            m.step();
            n += 1;
        }
        let dt = t.elapsed().as_secs_f64();
        // The processor alone (no device clocks, no interrupts) for comparison.
        if std::env::var("BENCHCPU").is_ok() {
            let t = std::time::Instant::now();
            for _ in 0..5_000_000 {
                m.cpu.step(&mut m.bus);
            }
            println!(
                "BENCH cpu only: {:.1} M instructions/s",
                5.0 / t.elapsed().as_secs_f64()
            );
        }
        println!(
            "BENCH idle: {:.0} instructions/frame, {:.1} M instructions/s, mmu walks {}",
            n as f64 / 600.0,
            n as f64 / dt / 1e6,
            m.cpu.mmu.walks
        );
        println!(
            "BENCH {frames} frames in {secs:.2} s = {:.0} fps ({:.1}x real time), card VRAM writes {vram}",
            f64::from(frames) / secs,
            f64::from(frames) / secs / 60.15
        );
    }
    if std::env::var("ADBSTATE").is_ok() {
        println!(
            "EGRET {:02X?} treq_high={}",
            m.bus.egret.packets,
            m.bus.egret.treq_high()
        );
        println!("EGRETSTATE {}", m.bus.egret.debug_state());
        for l in m.bus.egret.trace.iter().rev().take(50).rev() {
            println!("  egret: {l}");
        }
        println!(
            "EGRETHIST {} first {:02X?}",
            m.bus.egret.history.len(),
            m.bus
                .egret
                .history
                .iter()
                .filter(|h| h.0.len() == 4 && h.0[1] == 7)
                .map(|h| h.0[3])
                .collect::<Vec<_>>()
        );
        println!("ADB {}", m.bus.adb.debug_state());
        for l in m.bus.adb.log.iter().rev().take(40).rev() {
            println!("  adb: {l}");
        }
        println!(
            "VIA1 ora={:02X} orb={:02X} ddra={:02X} ddrb={:02X} acr={:02X} pcr={:02X} ifr={:02X} ier={:02X}",
            m.bus.via.ora, m.bus.via.orb, m.bus.via.ddra, m.bus.via.ddrb, m.bus.via.acr, m.bus.via.pcr, m.bus.via.ifr, m.bus.via.ier
        );
    }
    if std::env::var("PCHIST").is_ok() {
        // The most frequent PCs over the next 300000 instructions.
        let mut h = std::collections::BTreeMap::new();
        for _ in 0..300_000 {
            *h.entry(m.cpu.pc).or_insert(0u32) += 1;
            m.step();
        }
        let mut v: Vec<_> = h.into_iter().collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.1));
        println!("PCHIST {:08X?}", &v[..v.len().min(24)]);
    }
    if let Some(path) = &wav {
        let mut b = Vec::new();
        for v in &pcm {
            b.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, b).expect("write pcm");
    }
    if std::env::var("ASC").is_ok() {
        println!(
            "ASC regs(mode,ctl,vol,rate)={:02X?} samples={} underruns={} fifo_writes={}",
            m.bus.asc.registers(),
            m.bus.asc.samples,
            m.bus.asc.underruns,
            m.bus.asc.fifo_writes
        );
    }
    if std::env::var("MISSES").is_ok() {
        let mut seen = std::collections::BTreeSet::new();
        for (a, pc, v, w) in &m.bus.io_misses {
            if seen.insert((a, *w)) {
                println!(
                    "MISS {} {a:08X} pc={pc:08X} v={v:02X}",
                    if *w { 'W' } else { 'R' }
                );
            }
        }
    }
    if let Ok(p) = std::env::var("DUMP") {
        std::fs::write(p, &m.bus.ram).expect("dump");
    }
    if std::env::var("TRAPS").is_ok() {
        // Where the QuickDraw rectangle traps point (toolbox table at $E00).
        use mac_cpu_68k::Bus;
        for (name, t) in [
            ("PaintRect", 0xA8A2u32),
            ("EraseRect", 0xA8A3),
            ("InvertRect", 0xA8A4),
            ("FillRect", 0xA8A5),
            ("ScrollRect", 0xA8EF),
            ("CopyBits", 0xA8EC),
            ("StdRect", 0xA8A0),
        ] {
            let at = 0xE00 + 4 * (t & 0x3FF);
            let (_, w) = m.cpu.mmu.test(&mut m.bus, at, 5, false);
            println!("TRAP {name} {t:04X} -> {:08X}", m.bus.read32(w.phys));
        }
    }
    if std::env::var("GDEV").is_ok() {
        println!("main screen {:X?}", m.main_screen());

        // Slot device drivers (unit table $11C, count $1D2: DCEs with a slot
        // number) and the main screen as QuickDraw sees it (MainDevice $8A4
        // -> GDevice -> gdPMap at +22 -> baseAddr, rowBytes, pixelSize).
        use mac_cpu_68k::Bus;
        let rd = |m: &mut Quadra700, a: u32| {
            let a = if m.addressing_32bit() {
                a
            } else {
                a & 0xFF_FFFF
            };
            let (sr, w) = m.cpu.mmu.test(&mut m.bus, a, 5, false);
            let p = if sr & 1 != 0 { w.phys } else { a };
            m.bus.read32(p)
        };
        let table = rd(&mut m, 0x11C);
        let count = rd(&mut m, 0x1D2) >> 16;
        for i in 0..count.min(64) {
            let h = rd(&mut m, table + 4 * i);
            if h == 0 {
                continue;
            }
            let dce = rd(&mut m, h);
            let slot = rd(&mut m, dce + 40) >> 24;
            if slot != 0 {
                let base = rd(&mut m, dce + 42);
                let storage = rd(&mut m, dce + 20);
                println!(
                    "DCE unit {i}: slot {slot:X} dCtlDevBase={base:08X} dCtlStorage={storage:08X}"
                );
            }
        }
        let h = rd(&mut m, 0x8A4);
        let gd = rd(&mut m, h);
        let refnum = rd(&mut m, gd) >> 16;
        let mode = rd(&mut m, gd + 2);
        let pmh = rd(&mut m, gd + 22);
        let pm = rd(&mut m, pmh);
        let base = rd(&mut m, pm);
        let rb = rd(&mut m, pm + 4) >> 16;
        let px = rd(&mut m, pm + 32) >> 16;
        println!(
            "GDEV h={h:08X} gd={gd:08X} refnum={refnum:04X} gdMode={mode:08X} pm={pm:08X} baseAddr={base:08X} rowBytes={rb:04X} pixelSize={px}"
        );
    }
    if let Ok(path) = std::env::var("PRAMSAVE") {
        std::fs::write(path, m.pram()).expect("PRAMSAVE");
    }
    if std::env::var("PRAMDUMP").is_ok() {
        for (i, row) in m.pram().chunks(16).enumerate() {
            println!("PRAM {:02X}: {row:02X?}", i * 16);
        }
        // MMU32Bit ($CB2), SystemZone/ApplZone, MemTop, BufPtr.
        let lm = [0xCB2u32, 0x2A6, 0x2AA, 0x108, 0x10C, 0x114];
        let v: Vec<String> = lm
            .iter()
            .map(|&a| {
                use mac_cpu_68k::Bus;
                let (_, w) = m.cpu.mmu.test(&mut m.bus, a, 5, false);
                format!("${a:X}={:08X}", m.bus.read32(w.phys))
            })
            .collect();
        println!("LOWMEM {}", v.join(" "));
    }
    println!("faults (addr, pc): {:08X?}", m.bus.fault_log);
    if std::env::var("DAFBLOG").is_ok() {
        {
            let mut last = (0, 0, true);
            for e in &m.bus.dafb.log {
                if *e != last {
                    println!(
                        "DAFB {} {:03X} = {:08X}",
                        if e.2 { "W" } else { "R" },
                        e.0,
                        e.1
                    );
                    last = *e;
                }
            }
        }
    }
    for (pc, a, v, w) in &m.bus.io_log {
        println!("{pc:08X} {} {a:08X} = {v:02X}", if *w { "W" } else { "R" });
    }
    {
        let nz: Vec<(usize, [u8; 3])> = m
            .bus
            .dafb
            .palette
            .iter()
            .enumerate()
            .filter(|(_, c)| **c != [0, 0, 0])
            .map(|(i, c)| (i, *c))
            .collect();
        println!(
            "palette entries set: {} first {:X?}",
            nz.len(),
            &nz[..nz.len().min(8)]
        );
    }
    if let Ok(path) = std::env::var("PPM") {
        if let Some(f) = m.color_frame() {
            let mut px = Vec::new();
            f.to_xrgb(&mut px);
            let mut ppm = format!(
                "P6
{} {}
255
",
                f.width, f.height
            )
            .into_bytes();
            for p in &px {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(path, ppm).expect("ppm");
        } else {
            println!("no colour frame");
        }
    }
    {
        use mac_cpu_68k::Bus;
        let (_, w) = m.cpu.mmu.test(&mut m.bus, 0x16A, 5, false);
        let ticks = m.bus.read32(w.phys);
        println!("Ticks (logical $16A -> {:08X}) = {ticks}", w.phys);
    }
    println!(
        "volumes {:?} finder {} mounts {:?}",
        m.mounted_volumes(),
        m.finder_running(),
        m.mount_log
    );
    if std::env::var("SCSILOG").is_ok() {
        for (id, cdb, st) in m.bus.scsi.host_log.iter().filter(|e| e.0 == 3).take(40) {
            println!("ID{id} {cdb:02X?} -> status {st}");
        }
        let c = &m.bus.scsi.commands;
        let mut hist = std::collections::BTreeMap::new();
        for cdb in c {
            *hist
                .entry(format!("{:02X?}", &cdb[..cdb.len().min(10)]))
                .or_insert(0u32) += 1;
        }
        for (k, n) in hist.iter().take(60) {
            println!("cdb {k} x{n}");
        }
    }
    println!(
        "mount state {:?} recent unmapped {:X?}",
        m.scsi_mount_state(),
        m.bus.last_unmapped
    );
    if let Some(c) = m.bus.nubus.card(0xD) {
        if let Some(v) = c.as_any().downcast_ref::<mac_devices::nubus::VideoCard>() {
            println!(
                "card D: regs {} vram {} size {:?} depth {:?} log {:X?}",
                v.reg_writes,
                v.vram_writes,
                v.size(),
                v.depth(),
                &v.reg_log[..v.reg_log.len().min(30)]
            );
        }
    }
    println!("esp: {}", m.bus.esp.describe());
    println!(
        "esp commands {} dafb regs seen {} asc samples {} vram base {:X} mode {} blocks {} stride {}",
        m.bus.esp.commands,
        m.bus.dafb.log.len(),
        m.bus.asc.samples,
        m.bus.dafb.base,
        m.bus.dafb.mode,
        m.bus.scsi.blocks_read,
        m.bus.dafb.stride
    );
    println!(
        "pc={:08X} sr={:04X} a7={:08X} frames={} mmu_active={} berr={}",
        m.cpu.pc,
        m.cpu.sr(),
        m.cpu.a[7],
        m.frames,
        m.cpu.mmu.active,
        m.bus.bus_errors
    );
}
