//! Run a Macintosh SE/30 (or IIx, IIcx) headlessly and report what the
//! ROM and the system set up (`BoxFlag`, `ScrnBase`, the drive queue, the
//! display card, bus faults); the screen is saved as a PNG. Usage:
//!   cargo run --release -p mac-classic --example se30 -- [frames] [out.png]
//! Environment:
//! - `ROM` (default `roms/68020-68030/MacIIcx_97221136.rom`);
//! - `BOARD` (`se30`, `iix`, `iicx`, `iici` with the IIci's ROM, or
//!   `iisi` with the IIsi's, `classic2` with the Classic II's, `lc3` with the LC III's, `lc2` with the LC II's; default
//!   `se30`);
//! - `RAM_MB` (default 8);
//! - `MONITOR` (the LC III's monitor sense code in hex, as
//!   `mac2::sonora_monitor`: `6D` the 16-inch 832x624; the LC II's, as
//!   `mac2::v8_monitor`: `2` the 12-inch 512x384);
//! - `HDA` (a hard disk image for SCSI ID 0);
//! - `HDA_SPARSE` (a sparse disk image for SCSI ID 0, used in place and so
//!   written to: name a copy);
//! - `FD1` (a disk for the internal floppy drive);
//! - `CARD` (a slot, `9` to `E`: an Anubus Virtual Display there);
//! - `FDLATE` (a disk put in the internal drive once the Finder runs);
//! - `PEEK` (low-memory addresses in hex, comma-separated: their longs
//!   are printed at the end);
//! - `IOLOG` (log this many I/O accesses and print them with the faults).
//!
//! The disks other than `HDA_SPARSE` are read into memory: those files are
//! never written.

use mac_classic::mac2::{Board, MacIIci};
use mac_core::image::framebuffer_png;
use mac_core::Machine;

fn main() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
    let mut args = std::env::args().skip(1);
    let frames: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1500);
    let out = args.next().unwrap_or_else(|| "target/se30.png".into());
    let rom_path = std::env::var("ROM")
        .unwrap_or_else(|_| format!("{root}roms/68020-68030/MacIIcx_97221136.rom"));
    let rom = std::fs::read(&rom_path).expect("read ROM");
    let board = match std::env::var("BOARD").as_deref() {
        Ok("iix") => Board::Iix,
        Ok("iicx") => Board::Iicx,
        Ok("iici") => Board::Iici,
        Ok("iisi") => Board::Iisi,
        Ok("classic2") => Board::ClassicII,
        Ok("lc3") => Board::LcIII,
        Ok("lc2") => Board::LcII,
        _ => Board::Se30,
    };
    let ram_mb: usize = std::env::var("RAM_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8);
    let mut m = MacIIci::new_board(board, rom, ram_mb << 20);
    m.set_clock_unix(631_152_000); // 1990-01-01
    if let Some(code) = std::env::var("MONITOR")
        .ok()
        .and_then(|s| u8::from_str_radix(&s, 16).ok())
    {
        m.set_sonora_monitor(code);
        m.set_v8_monitor(code);
    }
    println!(
        "{board:?}, {ram_mb} MB, floppy hooks {}",
        if m.hle_active() { "on" } else { "off" }
    );
    if let Ok(n) = std::env::var("IOLOG") {
        m.bus.io_log_limit = n.parse().unwrap_or(2000);
    }
    if let Some(slot) = std::env::var("CARD").ok().filter(|s| !s.is_empty()) {
        assert!(m.install_card(&slot, "anubus-gfx", 1024), "no slot {slot}");
    }
    if let Ok(p) = std::env::var("HDA") {
        m.attach_scsi_disk(0, std::fs::read(p).expect("hard disk"));
    }
    if let Ok(p) = std::env::var("HDA_SPARSE") {
        // A sparse image is used in place: give this a copy.
        let img =
            mac_core::sparse::SparseImage::open(std::path::Path::new(&p)).expect("sparse image");
        m.bus
            .scsi
            .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    }
    if let Ok(p) = std::env::var("FD1") {
        assert!(m.mount_floppy(std::fs::read(p).expect("floppy"), false));
    }
    let mut finder_at = None;
    for f in 0..frames {
        m.step_frame();
        if finder_at.is_none() && m.finder_running() {
            finder_at = Some(f + 1);
            println!("Finder at frame {}", f + 1);
            if let Ok(p) = std::env::var("FDLATE") {
                assert!(m.insert_floppy_now(1, std::fs::read(p).expect("floppy")));
            }
        }
        if f % 100 == 99 || f == frames - 1 {
            println!(
                "frame {:5} pc={:08X} sr={:04X} d6={:08X} d7={:08X} overlay={} faults={} scsi blocks={} fd={:?}",
                f + 1,
                m.cpu.pc,
                m.cpu.sr(),
                m.cpu.d[6],
                m.cpu.d[7],
                m.bus.overlay(),
                m.bus.bus_errors,
                m.bus.scsi.blocks_read,
                m.fd_io,
            );
        }
        if m.fault().is_some() {
            println!("halted at frame {f}");
            break;
        }
    }
    println!(
        "BoxFlag {} SysEvtMask {:04X} B0E {:04X} ScrnBase {:08X} MMU32 {:02X}",
        m.bus.l8(0xCB3),
        m.bus.l16(0x144),
        m.bus.l16(0xB0E),
        m.bus.l32(0x824),
        m.bus.l8(0xCB2)
    );
    let mut q = m.bus.l32(0x30A) & 0xFF_FFFF;
    while q != 0 && q < 0x80_0000 {
        let fl: Vec<u8> = (0..4).map(|i| m.bus.l8(q - 4 + i)).collect();
        println!(
            "drive {} refnum {} fsid {:04X} flags {:02X?}",
            m.bus.l16(q + 6) as i16,
            m.bus.l16(q + 8) as i16,
            m.bus.l16(q + 10),
            fl
        );
        q = m.bus.l32(q) & 0xFF_FFFF;
    }
    if let Ok(list) = std::env::var("PEEK") {
        for a in list
            .split(',')
            .filter_map(|a| u32::from_str_radix(a.trim(), 16).ok())
        {
            println!("${a:X}: {:08X}", m.bus.l32(a));
        }
    }
    println!("Sony control calls {:?}", m.control_log);
    if let Some((slot, c)) = m.bus.nubus.video_card() {
        println!(
            "card in {slot:X}: opens {} reg writes {} vram writes {} calls {:?}",
            c.opens,
            c.reg_writes,
            c.vram_writes,
            &c.calls[..c.calls.len().min(20)]
        );
    }
    println!("pram 80/81 {:02X} {:02X}", m.pram()[0x80], m.pram()[0x81]);
    let mut fa: Vec<(u32, u32)> = m
        .bus
        .fault_log
        .iter()
        .copied()
        .zip(m.bus.fault_pcs.iter().copied())
        .collect();
    fa.sort();
    fa.dedup();
    println!("fault addresses+pcs {:08X?}", fa);
    let mut hist = std::collections::BTreeMap::new();
    for e in &m.bus.io_log {
        *hist.entry((e.1 & 0xFFFF_E000, e.3)).or_insert(0u32) += 1;
    }
    println!("I/O by 8K page (page, write): {hist:08X?}");
    if std::env::var("IOLOG").is_ok() {
        for (pc, a, v, w) in m.bus.io_log.iter().take(400) {
            println!("  {pc:08X} {} {a:08X} {v:02X}", if *w { "W" } else { "R" });
        }
    }
    if let Some(f) = m.color_frame() {
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        let rgba: Vec<[u8; 4]> = px
            .iter()
            .map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255])
            .collect();
        let png = mac_core::image::encode_rgba_png(f.width, f.height, &rgba);
        std::fs::write(&out, png).expect("write png");
    } else {
        std::fs::write(&out, framebuffer_png(&m.framebuffer())).expect("write png");
    }
    println!("wrote {out}");
}
