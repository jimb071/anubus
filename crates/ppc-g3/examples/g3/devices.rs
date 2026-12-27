//! What is printed at the end about the devices: sound, SCSI, video,
//! Ethernet, the floppy, the interrupt controller, the host bridge, Cuda.

use ppc_g3::BeigeG3;

/// The sound cell and its DBDMA channels (`SNDLOG=n`: the output
/// channel's trace), the serial ports' channels and Heathrow.
pub fn sound(m: &BeigeG3) {
    {
        let s = &m.bus.screamer;
        println!(
            "sound: rate {} Hz, little-endian {}, {} frames played, {} codec writes, codec registers {:03x?}, gain {:?}, output channel descriptors {}",
            s.rate(),
            s.little_endian(),
            s.frames_played,
            s.codec_writes,
            s.regs,
            s.gain(),
            m.bus.sound_dma[0].descriptors
        );
        if s.burgundy {
            // The Burgundy's registers that are not zero, four bytes each.
            let set: Vec<String> = (0..=255u8)
                .filter_map(|r| {
                    let b: Vec<u8> = (0..4).map(|k| s.burgundy_reg(r, k)).collect();
                    b.iter().any(|&v| v != 0).then(|| {
                        format!("{r:02x}={:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3])
                    })
                })
                .collect();
            println!("burgundy registers (byte 0 first): {}", set.join(" "));
        }
    }
    for (name, ch) in ["output", "input"].iter().zip(&m.bus.sound_dma) {
        let at = ch.command_ptr as usize;
        let d: Vec<String> = (at.saturating_sub(32)..at + 48)
            .step_by(16)
            .filter_map(|a| m.bus.ram.get(a..a + 16))
            .map(|d| {
                d.iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<Vec<_>>()
                    .join("")
            })
            .collect();
        println!(
            "sound {name} channel: status {:04x} command pointer {:08x} branch select {:08x} wait select {:08x} interrupt select {:08x}; descriptors from 2 before: {}",
            ch.raw_status(),
            ch.command_ptr,
            ch.branch_select,
            ch.wait_select,
            ch.interrupt_select,
            d.join(" ")
        );
    }
    // SNDLOG=n: the first n entries of the output channel's trace
    // (descriptors and ChannelControl writes since the run or the state
    // was loaded), in order.
    if let (Some(n), Some(t)) = (
        std::env::var("SNDLOG")
            .ok()
            .and_then(|s| s.parse::<usize>().ok()),
        m.bus.sound_dma[0].trace.as_ref(),
    ) {
        for e in t.iter().take(n) {
            if e[0] == 0xFFFF_FFFF {
                println!("  control {:08x} (command pointer {:08x})", e[1], e[2]);
            } else {
                println!(
                    "  {:08x}: command {:04x} count {:04x} address {:08x} cmdDep {:08x}",
                    e[0],
                    e[1] >> 16,
                    e[1] & 0xFFFF,
                    e[2],
                    e[3]
                );
            }
        }
    }
    for (i, ch) in m.bus.scc_dma.iter().enumerate() {
        if ch.descriptors > 0 || ch.raw_status() != 0 {
            println!(
                "serial DBDMA channel {i}: status {:04x} command pointer {:08x} descriptors {}",
                ch.raw_status(),
                ch.command_ptr,
                ch.descriptors
            );
        }
    }
    println!("heathrow: {}", m.bus.irq_debug());
}

/// `WAV=file`: what was played during the whole run (44,100 Hz, 16-bit
/// stereo).
pub fn wav(m: &mut BeigeG3) {
    if let Ok(path) = std::env::var("WAV") {
        let mut pcm = Vec::new();
        m.drain_audio(&mut pcm);
        let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        println!("WAV: {} frames, peak {peak}", pcm.len() / 2);
        let data: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut wav = Vec::with_capacity(44 + data.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&44_100u32.to_le_bytes());
        wav.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::write(path, wav).expect("write the WAV file");
    }
}

/// The ATA drives' traffic.
pub fn ata(m: &BeigeG3) {
    for cell in 0..4 {
        let Some(ata) = m.bus.ata_bus(cell) else {
            continue;
        };
        for (unit, d) in ata.drives.iter().enumerate() {
            if let Some(d) = d {
                println!(
                    "ata {cell}.{unit}: {} blocks read, {} written",
                    d.blocks_read, d.blocks_written
                );
            }
        }
    }
}

/// The ATA drives' traffic, and MESH (`MESHLOG`: its last register accesses
/// and SCSI commands).
pub fn mesh(m: &mut BeigeG3) {
    ata(m);
    for slot in ["A1", "B1", "C1"] {
        if let Some(s) = m.pci_card(slot).and_then(|c| c.scsi()) {
            println!(
                "scsi card {slot}: commands {} blocks read {} written {}",
                s.commands, s.targets.blocks_read, s.targets.blocks_written
            );
        }
    }
    println!(
        "mesh: commands {} time-outs {:?} scsi commands {:?}",
        m.bus.mesh.commands, m.bus.mesh.timeouts, m.bus.mesh.scsi_commands
    );
    if std::env::var("MESHLOG").is_ok() {
        let l: Vec<String> = m
            .bus
            .mesh
            .log
            .iter()
            .map(|(r, v)| {
                if r & 0x80 != 0 {
                    format!("r{:x}:{v:02x}", r & 15)
                } else {
                    format!("{r:x}={v:02x}")
                }
            })
            .collect();
        println!("mesh log: {}", l.join(" "));
        for (id, cdb, st) in m.bus.scsi.host_log.iter().rev().take(30).rev() {
            println!("scsi {id}: {cdb:02x?} -> {st:02x}");
        }
    }
}

/// `IOEND`, `VRAMDUMP` and `SAVESTATE`.
pub fn end_files(m: &BeigeG3) {
    // IOEND=1 (with IOCOUNT): the I/O counts again at the very end, after
    // LOADSTATE and ACT (the first listing comes before them).
    if std::env::var("IOEND").is_ok() {
        let mut v: Vec<_> = m.bus.io_counts.iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for ((pa, w), n) in v.iter().take(4000) {
            println!("ioend {} {pa:08x} x{n}", if *w { "W" } else { "R" });
        }
    }
    // VRAMDUMP=file: the ATI chip's video RAM at the end of the run.
    if let (Ok(path), Some(a)) = (std::env::var("VRAMDUMP"), m.bus.ati.as_ref()) {
        std::fs::write(&path, &a.vram).expect("write the video RAM");
    }
    if let Ok(path) = std::env::var("SAVESTATE") {
        std::fs::write(&path, m.save_state()).expect("write the state");
    }
}

/// With the on-board video chip: its logs and registers, BMAC and the
/// NAT, the floppy controller, and `PPM=file`.
pub fn video_and_network(m: &BeigeG3) {
    if let Some(a) = &m.bus.ati {
        if std::env::var("ATILOG").is_ok() {
            for (off, w, v) in &a.log {
                println!("ati reg {off:03x} {} {v:02x}", if *w { "<-" } else { "->" });
            }
            for (w, v) in &a.gpio_log {
                println!("ati gpio {} {v:08x}", if *w { "<-" } else { "->" });
            }
        }
        println!("ddc: {} EDID bytes read", a.ddc.bytes_read);
    }
    {
        let b = &m.bus.bmac;
        {
            let ch = &m.bus.bmac_dma[1];
            println!(
                "bmac rxcfg {:04x} txcfg {:04x} intdisable {:04x}; rx channel status {:04x} command pointer {:08x}",
                m.bus.bmac.peek(ppc_g3::bmac::reg::RXCFG),
                m.bus.bmac.peek(ppc_g3::bmac::reg::TXCFG),
                m.bus.bmac.peek(ppc_g3::bmac::reg::INTDISABLE),
                ch.raw_status(),
                ch.command_ptr
            );
            let base = (ch.command_ptr as usize).saturating_sub(64);
            for k in 0..8 {
                let a = base + 16 * k;
                if let Some(d) = m.bus.ram.get(a..a + 16) {
                    let le16 = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
                    let le32 = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
                    let buf = le32(4) as usize;
                    let head = m
                        .bus
                        .ram
                        .get(buf..buf + 48)
                        .map(|b| format!("{b:02x?}"))
                        .unwrap_or_default();
                    println!(
                        "rx desc {a:08x}: req {} cmd {:04x} addr {:08x} dep {:08x} res {} status {:04x} {head}",
                        le16(0), le16(2), le32(4), le32(8), le16(12), le16(14)
                    );
                }
            }
        }
        println!(
            "bmac channel interrupts (tx, rx): {:?}; {}",
            m.bus.bmac_irqs,
            m.bus.irq_debug()
        );
        if let Some(n) = &m.nat {
            println!("nat: {:?}", n.stats);
            for l in n.log.iter().flatten().take(80) {
                println!("nat log {l}");
            }
        }
        println!(
            "bmac: {} frames sent, {} received, {} dropped; tx dma {} descriptors, rx dma {} descriptors",
            b.frames_sent,
            b.frames_received,
            b.frames_dropped,
            m.bus.bmac_dma[0].descriptors,
            m.bus.bmac_dma[1].descriptors
        );
        for f in m.bus.bmac.sent_frames().iter().take(12) {
            println!(
                "enet frame: dst {:02x?} type {:02x}{:02x} len {} {:02x?}",
                &f[..6],
                f[12],
                f[13],
                f.len(),
                &f[14..f.len().min(60)]
            );
        }
        let ch = &m.bus.fdc_dma;
        println!(
            "fdc dma: status {:04x} command pointer {:08x} descriptors {}",
            ch.raw_status(),
            ch.command_ptr,
            ch.descriptors
        );
        if let Some(t) = &ch.trace {
            for e in t.iter().take(60) {
                println!(
                    "fdc dma trace {:08x} {:08x} {:08x} {:08x}",
                    e[0], e[1], e[2], e[3]
                );
            }
        }
        println!(
            "fdc: {} commands, {} sectors read, {} written; last commands {:02x?}",
            m.bus.fdc.log.len(),
            m.bus.fdc.sectors_read,
            m.bus.fdc.sectors_written,
            &m.bus.fdc.log[m.bus.fdc.log.len().saturating_sub(
                std::env::var("FDCLOG")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(12)
            )..]
        );
    }
    if let Some(a) = &m.bus.ati {
        println!(
            "ati: bars {:08x} {:08x} {:08x} mode {:?}",
            a.bar(0),
            a.bar(1),
            a.bar(2),
            a.mode()
        );
        println!(
            "ati cursor: clr {:08x} {:08x} offset {:08x} posn {:08x} off {:08x} gen_test {:08x} int {:08x} vblanks {}",
            a.reg32(0x60),
            a.reg32(0x64),
            a.reg32(0x68),
            a.reg32(0x6C),
            a.reg32(0x70),
            a.reg32(0xD0),
            a.reg32(0x18),
            a.vblanks
        );
        if let (Ok(path), Some(f)) = (std::env::var("PPM"), a.frame()) {
            std::fs::write(path, f.to_ppm()).expect("write PPM");
        }
    }
}

/// SLOTPPM=file: the picture of the display card in a PCI slot (the
/// Blue and White G3's only display).
pub fn slot_picture(m: &mut BeigeG3) {
    if let Ok(path) = std::env::var("SLOTPPM") {
        slot_ppm(m, &path);
    }
}

/// Write the display card's picture to `path`.
pub fn slot_ppm(m: &mut BeigeG3, path: &str) {
    {
        m.bus.slots.sync_displays();
        let mut px = Vec::new();
        match m.bus.slots.second_screen(&mut px) {
            Some(Some((w, h))) => {
                let mut out = format!(
                    "P6
{w} {h}
255
"
                )
                .into_bytes();
                for p in &px {
                    out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
                }
                std::fs::write(path, out).expect("write the slot card's picture");
                println!("slot display: {w}x{h} -> {path}");
            }
            other => println!("slot display: no picture ({other:?})"),
        }
    }
}

/// `IRQLOG`, `SCREEN`, `GRACKLE`, `CUDATRACE`, `CUDA`, `IOLOG`.
pub fn controllers(m: &BeigeG3) {
    // IRQLOG=1 (with IOCOUNT): the last writes to the interrupt controller.
    if std::env::var("IRQLOG").is_ok() {
        for (off, v, event, level) in &m.bus.irq_log {
            println!("irq write +{off:02x} <- {v:08x} (event {event:08x} level {level:08x})");
        }
    }
    if std::env::var("SCREEN").is_ok() {
        match m.screen_text() {
            Some(t) => println!("--- screen ---\n{t}\n---"),
            None => println!("(no screen text)"),
        }
    }
    if std::env::var("GRACKLE").is_ok() {
        for (r, v) in &m.bus.grackle_log {
            println!("grackle write {r:02x} <- {v:08x}");
        }
        let g = m.bus.grackle_regs();
        for row in [0x40usize, 0x70, 0x80, 0x90, 0xA0, 0xB0, 0xC0, 0xE0, 0xF0] {
            println!("grackle {row:02x}: {:02x?}", &g[row..row + 16]);
        }
    }
    if std::env::var("CUDATRACE").is_ok() {
        println!(
            "{}",
            m.bus.cuda.trace.join(
                "
"
            )
        );
    }
    println!("key packets delivered: {}", m.bus.cuda.key_packets);
    if std::env::var("CUDA").is_ok() {
        for (q, a) in &m.bus.cuda.packets {
            println!(
                "cuda {q:02x?} -> {:02x?}{}",
                &a[..a.len().min(6)],
                if a.len() > 6 { "..." } else { "" }
            );
        }
    }
    if std::env::var("IOLOG").is_ok() {
        let mut v = m.bus.unmapped.clone();
        v.dedup();
        println!("unmapped={:x?}", &v[..v.len().min(40)]);
    }
}
