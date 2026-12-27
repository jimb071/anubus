//! Headless runner for the PDM Power Macintoshes:
//! `cargo run --release -p ppc-pdm --example pdm -- ROM [Minstr]`.
//!
//! Runs the ROM for `Minstr` million instructions (default 200) and prints
//! the end state, the first and the most frequent accesses to addresses
//! nothing models, and the processor's exceptions. Environment variables:
//! `MODEL` (6100, 7100 or 8100; default 7100), `SIMM_MB` (bank A, default
//! 8), `UNMAPPED=n` (how many of each list), `BREAK=pc` (stop there),
//! `TRACE=n` (the first n instructions, words and registers), `PCHIST=m` (m million more instructions one at a time: histograms of
//! the program counter and of the 68k emulator's, `r24`; `GRAN` and
//! `GRAN68` their granularity), `DUMPVA=addr:len` (hex: logical memory at the end, as
//! data), `DISK=0=a.hda,...` (SCSI disks, read into
//! memory; `INTDISK` the same on the 8100's internal bus), `SCSI_DRIVER=driver.bin` (wraps bare HFS volumes given to `DISK`
//! in a partition map with that driver), `CDROM=3=disc.iso` (a CD-ROM
//! drive; on the 8100's internal bus), `SCSILOG=n` (the first n accesses to the
//! 53C94 and its DMA channel), `SCSIWHO=m` (m million more instructions one at
//! a time, printing the 68k PC at writes to the 53C94's configuration and
//! destination ID), `WATCH68=from-to` (hex; single-step `WATCHN` million more
//! instructions and print the first times the 68k PC is in the range),
//! `PRAM=1` (Cuda's PRAM at the end), `CUDA=1` (resets, and Cuda's last
//! packets and port B changes), `SCREEN=file.ppm`, `AUDIO=file.wav` (what
//! the codec played, 44,100 Hz stereo), `NOJIT=1`.

use ppc_pdm::{Model, Pdm};

fn env_num(name: &str) -> Option<u64> {
    let v = std::env::var(name).ok()?;
    let v = v.trim();
    match v.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => v.parse().ok(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(rom_path) = args.get(1) else {
        eprintln!("usage: pdm ROM [Minstr]");
        std::process::exit(2);
    };
    let millions: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(200);
    let model = match std::env::var("MODEL").as_deref() {
        Ok("6100") => Model::Pm6100,
        Ok("8100") => Model::Pm8100,
        _ => Model::Pm7100,
    };
    let simm = env_num("SIMM_MB").unwrap_or(8) as usize;
    let rom = std::fs::read(rom_path).expect("read the ROM");
    let mut m = Pdm::new(model, simm);
    if !m.load_rom(&rom) {
        eprintln!("the ROM is not 4 MB");
        std::process::exit(2);
    }
    // A SCSI driver to wrap bare HFS volumes with (Apple's, from a disk).
    let driver = std::env::var("SCSI_DRIVER")
        .ok()
        .map(|p| std::fs::read(p).expect("SCSI driver"));
    if let Ok(v) = std::env::var("CDROM") {
        // `id=image`: a CD-ROM drive with a disc.
        let (id, path) = v.split_once('=').expect("id=image");
        let image = std::fs::read(path).expect("disc image");
        let bus = match model {
            Model::Pm8100 => &mut m.bus.targets2,
            _ => &mut m.bus.targets,
        };
        bus.attach_cdrom(id.parse().unwrap(), image);
    }
    for (var, internal) in [("DISK", false), ("INTDISK", true)] {
        // `id=image[,id=image...]`, read into memory (the file is not
        // written).
        let Ok(list) = std::env::var(var) else {
            continue;
        };
        for item in list.split(',') {
            let (id, path) = item.split_once('=').expect("id=image");
            let image = std::fs::read(path).expect("disk image");
            let image = mac_core::hda::ensure_partitioned(&image, driver.as_deref())
                .expect("a partitioned disk, or SCSI_DRIVER for a bare volume");
            let id = id.parse().expect("a SCSI ID");
            if internal {
                m.attach_internal_disk(id, image);
            } else {
                m.attach_disk(id, image);
            }
        }
    }
    m.bus.scsi_log_max = env_num("SCSILOG").unwrap_or(0) as usize;
    if std::env::var_os("NOJIT").is_some() {
        m.cpu.use_jit = false;
    }
    m.cpu.fault_log = Some(Default::default());
    if let Some(n) = env_num("TRACE") {
        m.cpu.use_jit = false;
        for _ in 0..n {
            let pc = m.cpu.pc;
            let w = m
                .cpu
                .translate(&mut m.bus, pc, ppc_core::Access::Fetch)
                .and_then(|pa| m.bus.peek8(pa).map(|_| pa));
            let word = w.map_or(0, |pa| {
                u32::from_be_bytes([0, 1, 2, 3].map(|k| m.bus.peek8(pa + k).unwrap_or(0)))
            });
            println!(
                "{pc:08X} {word:08X}  r3 {:08X} r4 {:08X} lr {:08X} ctr {:08X}",
                m.cpu.gpr[3], m.cpu.gpr[4], m.cpu.lr, m.cpu.ctr
            );
            m.run(1);
        }
    }
    let start = std::time::Instant::now();
    let total = millions * 1_000_000;
    if let Some(bp) = env_num("BREAK") {
        m.cpu.use_jit = false;
        let mut n = 0;
        while n < total && u64::from(m.cpu.pc) != bp {
            m.run(1);
            n += 1;
        }
        println!("break at {:08X} after {n} instructions", m.cpu.pc);
    } else if let Ok(path) = std::env::var("AUDIO") {
        // Run in steps, collecting what the codec played.
        let mut pcm = Vec::new();
        let mut left = total;
        while left > 0 {
            let n = left.min(1_000_000);
            m.run(n);
            m.bus.sound.awacs.drain(&mut pcm);
            left -= n;
        }
        let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        write_wav(&path, &pcm);
        println!(
            "audio: {} frames written to {path}, peak {peak}",
            pcm.len() / 2
        );
    } else {
        m.run(total);
    }
    if let Some(more) = env_num("SCSIWHO") {
        // m million more instructions one at a time: who writes the chip's
        // configuration and destination ID (the 68k PC, r24).
        m.cpu.use_jit = false;
        m.bus.scsi_log_max = usize::MAX;
        for _ in 0..more * 1_000_000 {
            let before = m.bus.scsi_log.len();
            let (pc, r24) = (m.cpu.pc, m.cpu.gpr[24]);
            m.run(1);
            for &(w, off, v) in &m.bus.scsi_log[before..] {
                if w && matches!(off, 0x1_0040 | 0x1_0080 | 0x1_00B0) {
                    println!("  write {off:05X} = {v:02X} at pc {pc:08X}, 68k {r24:08X}");
                }
            }
        }
    }
    if let Ok(spec) = std::env::var("WATCH68") {
        // from-to (hex), then m million instructions (WATCHN, default 300)
        // one at a time: the first times the 68k PC is in the range.
        let (lo, hi) = spec.split_once('-').expect("from-to");
        let lo = u32::from_str_radix(lo, 16).expect("hex");
        let hi = u32::from_str_radix(hi, 16).expect("hex");
        m.cpu.use_jit = false;
        let mut seen = 0;
        let mut last = 0;
        for n in 0..env_num("WATCHN").unwrap_or(300) * 1_000_000 {
            let r24 = m.cpu.gpr[24];
            if m.cpu.pc >> 24 == 0x68 && (lo..hi).contains(&r24) && r24 != last {
                println!(
                    "  68k {r24:08X} after {n} more; d0 {:08X} a0 {:08X}",
                    m.cpu.gpr[8], m.cpu.gpr[16]
                );
                seen += 1;
                if seen > 40 {
                    break;
                }
            }
            last = r24;
            m.run(1);
        }
    }
    let secs = start.elapsed().as_secs_f64();
    if let Some(more) = env_num("PCHIST") {
        let gran = env_num("GRAN").unwrap_or(16) as u32;
        let gran68 = env_num("GRAN68").unwrap_or(16) as u32;
        let mut hist = std::collections::BTreeMap::<u32, u64>::new();
        let mut hist68 = std::collections::BTreeMap::<u32, u64>::new();
        m.cpu.use_jit = false;
        for _ in 0..more * 1_000_000 {
            *hist.entry(m.cpu.pc / gran * gran).or_insert(0) += 1;
            if m.cpu.pc >> 24 == 0x68 {
                *hist68.entry(m.cpu.gpr[24] / gran68 * gran68).or_insert(0) += 1;
            }
            m.run(1);
        }
        let mut v68: Vec<_> = hist68.into_iter().collect();
        v68.sort_by_key(|a| std::cmp::Reverse(a.1));
        println!("68k program counter (r24) histogram (granularity {gran68}):");
        for (pc, n) in v68.iter().take(20) {
            println!("  {pc:08X} {n}");
        }
        let mut v: Vec<_> = hist.into_iter().collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1));
        println!("program counter histogram (granularity {gran}):");
        for (pc, n) in v.iter().take(30) {
            println!("  {pc:08X} {n}");
        }
    }
    let c = &m.cpu;
    println!(
        "{} instructions in {secs:.1} s; pc {:08X} lr {:08X} msr {:08X} srr0 {:08X} srr1 {:08X}",
        c.instructions, c.pc, c.lr, c.msr, c.srr0, c.srr1
    );
    for r in 0..8 {
        let k = r * 4;
        println!(
            "  r{k:<2} {:08X} {:08X} {:08X} {:08X}",
            c.gpr[k],
            c.gpr[k + 1],
            c.gpr[k + 2],
            c.gpr[k + 3]
        );
    }
    println!(
        "  hmc {:09X}  int_ctrl {:02X}  via2 ifr {:02X} ier {:02X}  frames {}",
        m.bus.hmc, m.bus.int_ctrl, m.bus.via2_ifr, m.bus.via2_ier, m.bus.frames
    );
    let long =
        |a: u32| u32::from_be_bytes([0, 1, 2, 3].map(|k| m.peek_logical(a + k).unwrap_or(0)));
    println!(
        "  via1 ifr {:02X} ier {:02X}  irq lines {:02X}  Ticks {:08X}",
        m.bus.via.ifr,
        m.bus.via.ier,
        m.bus.irq_lines,
        long(0x16A)
    );
    // The clocks the ROM measured, in the nanokernel's block.
    let info = long(0x5FFF_EFD8);
    println!(
        "  measured clock {} Hz, bus {} Hz (block {info:08X})  BoxFlag {:?}  HMC {:09X}",
        long(info.wrapping_add(4)),
        long(info.wrapping_add(8)),
        m.peek_logical(0xCB3),
        m.bus.hmc
    );
    if let Some(log) = &c.fault_log {
        println!("exceptions ({}):", log.len());
        for e in log.iter().take(10) {
            println!(
                "  vector {:04X} at {:08X} ({:08X} {:08X})",
                e[0], e[1], e[2], e[3]
            );
        }
        // How many of each, and the first few of each kind but the data
        // faults (a program exception is an instruction the 601 lacks).
        let mut by_vector = std::collections::BTreeMap::<u32, u32>::new();
        for e in log.iter() {
            *by_vector.entry(e[0]).or_default() += 1;
        }
        println!("  by vector: {by_vector:04X?}");
        for (&v, _) in by_vector.iter().filter(|&(&v, _)| v != 0x300) {
            for e in log.iter().filter(|e| e[0] == v).take(5) {
                println!(
                    "  vector {:04X} at {:08X} ({:08X} {:08X})",
                    e[0], e[1], e[2], e[3]
                );
            }
        }
    }
    if let Ok(spec) = std::env::var("DUMPVA") {
        // addr:len (hex): logical memory through the data translation.
        let mut it = spec.split(':');
        let at = u32::from_str_radix(it.next().unwrap_or("0"), 16).unwrap_or(0);
        let len = u32::from_str_radix(it.next().unwrap_or("40"), 16).unwrap_or(0x40);
        let bus = &m.bus;
        let read32 =
            |pa: u32| u32::from_be_bytes([0, 1, 2, 3].map(|k| bus.peek8(pa + k).unwrap_or(0)));
        for row in (0..len).step_by(16) {
            print!("  {:08X}", at + row);
            for k in (0..16).step_by(2) {
                let ea = at + row + k;
                match m.cpu.translate_peek(ea, ppc_core::Access::Read, read32) {
                    Some(pa) => {
                        let hi = bus.peek8(pa).unwrap_or(0);
                        let lo = bus.peek8(pa + 1).unwrap_or(0);
                        print!(" {hi:02X}{lo:02X}");
                    }
                    None => print!(" ----"),
                }
            }
            println!();
        }
    }
    println!(
        "  Finder running: {}  SCSI commands {}  DMA bytes {}",
        m.finder_running(),
        m.bus.scsi.chip.commands,
        m.bus.scsi.dma.moved
    );
    if !m.bus.scsi_log.is_empty() {
        println!(
            "SCSI accesses ({}): {}",
            m.bus.scsi_log.len(),
            m.bus.scsi.chip.describe()
        );
        let names = [
            "tc0", "tc1", "fifo", "cmd", "stat/id", "intr/tmo", "step", "flags", "cfg1", "clk",
            "test", "cfg2", "cfg3", "D", "tc2", "F",
        ];
        for &(w, off, v) in &m.bus.scsi_log {
            let what = if (0x1_0000..0x1_2000).contains(&off) {
                let chip = if off >= 0x1_1000 { "2:" } else { "" };
                if off & 0x100 != 0 {
                    format!("{chip}pdma")
                } else {
                    format!("{chip}{}", names[((off >> 4) & 15) as usize])
                }
            } else {
                format!("dma+{:X}", off - 0x3_2000)
            };
            println!("  {} {what} {v:02X}", if w { 'W' } else { 'R' });
        }
    }
    if std::env::var_os("CUDA").is_some() {
        let c = &m.bus.cuda;
        println!("resets {}, Cuda {}", m.resets, c.debug());
        for (q, a) in c.packets.iter().rev().take(12).rev() {
            println!("  {q:02X?} -> {a:02X?}");
        }
        for t in c.trace.iter().rev().take(40).rev() {
            println!("  {t}");
        }
    }
    if std::env::var_os("PRAM").is_some() {
        println!("PRAM:");
        for (row, chunk) in m.bus.cuda.pram.chunks(32).enumerate() {
            println!("  {:02X}: {:02X?}", row * 32, chunk);
        }
    }
    let snd = &m.bus.sound;
    println!(
        "  sound: out ctrl {:02X} dma {:02X} frames/buffer {} buffers {} rate {} playing {}",
        snd.out_ctrl,
        snd.dma_ctrl,
        snd.buf_frames,
        snd.buffers,
        snd.rate(),
        snd.playing
    );
    let v = &m.bus.video;
    println!(
        "  video mode {:02X} depth {:02X} sense {:02X} ariel {:02X}  frame buffer {:X}",
        v.mode,
        v.depth,
        v.sense,
        v.ariel_config,
        m.bus.frame_base()
    );
    if let Ok(path) = std::env::var("SCREEN") {
        let mut px = Vec::new();
        match m.bus.render(&mut px) {
            Some((w, h)) => {
                let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
                for p in px {
                    ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
                }
                std::fs::write(&path, ppm).expect("write the screen");
                println!("screen {w}x{h} written to {path}");
            }
            None => println!("the display is off"),
        }
    }
    let show = env_num("UNMAPPED").unwrap_or(24) as usize;
    println!("first unmapped accesses:");
    for ((pa, size, write), v) in m.bus.unmapped_log.iter().take(show) {
        let rw = if *write { 'W' } else { 'R' };
        println!("  {rw} {pa:08X}/{size} {v:X}");
    }
    let mut most: Vec<_> = m.bus.unmapped.iter().collect();
    most.sort_by(|a, b| b.1.cmp(a.1));
    println!("most frequent unmapped accesses:");
    for ((pa, size, write), n) in most.iter().take(show) {
        let rw = if *write { 'W' } else { 'R' };
        println!("  {rw} {pa:08X}/{size} x{n}");
    }
}

/// 44,100 Hz 16-bit stereo samples as a WAV file.
fn write_wav(path: &str, pcm: &[i16]) {
    let data = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, 44_100, 44_100 * 4, 0x0010_0004] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for v in pcm {
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out).expect("write the audio");
}
