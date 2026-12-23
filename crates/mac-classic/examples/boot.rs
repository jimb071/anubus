//! Boot the SE ROM headlessly and report progress. Usage:
//!   cargo run --release -p mac-classic --example boot -- [frames] [out.png]
//! Environment: ROM=<path> overrides the default roms/MacSE_B2E362A8.rom.

use mac_classic::Mac68k;
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use std::collections::HashMap;

fn main() {
    let mut args = std::env::args().skip(1);
    let frames: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(180);
    let out = args.next().unwrap_or_else(|| "target/se_boot.png".into());
    let rom_path = std::env::var("ROM").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../roms/MacSE_B2E362A8.rom").into()
    });
    let rom = std::fs::read(&rom_path).expect("read ROM");
    let ram: usize = std::env::var("RAM_KB")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(4096)
        * 1024;
    let mut m = Mac68k::new_se(rom, ram);

    for f in 0..frames {
        m.step_frame();
        if f % 30 == 29 || f == frames - 1 {
            println!(
                "frame {:4} pc={:06X} sr={:04X} ipl={} overlay={} bus_errors={} cycles={}",
                f + 1,
                m.cpu.pc,
                m.cpu.sr(),
                m.cpu.ipl(),
                m.bus.overlay,
                m.bus.bus_errors,
                m.cpu.cycles
            );
        }
    }
    // Where is the CPU spending its time right now?
    let mut hist: HashMap<u32, u32> = HashMap::new();
    for _ in 0..200_000 {
        *hist.entry(m.cpu.pc & 0xFFFFF0).or_default() += 1;
        m.step();
    }
    let mut top: Vec<_> = hist.into_iter().collect();
    top.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    println!("hot PCs: {:06X?}", &top[..top.len().min(8)]);
    {
        use mac_cpu_68k::Bus;
        let h = m.bus.read32(0x64);
        println!(
            "level-1 vector -> {h:06X}; a3={:08X} flag byte {:02X}",
            m.cpu.a[3],
            m.bus.read8(m.cpu.a[3] + 0x15D)
        );
        let tbl: Vec<String> = (0..8)
            .map(|i| format!("{:06X}", m.bus.read32(0x18E + 4 * i)))
            .collect();
        println!("via dispatch table @18E: {}", tbl.join(" "));
        let words: Vec<String> = (0..24)
            .map(|i| format!("{:04X}", m.bus.read16(h + 2 * i)))
            .collect();
        println!("handler: {}", words.join(" "));
    }
    let v = &m.bus.via;
    println!(
        "VIA ifr={:02X} ier={:02X} acr={:02X} pcr={:02X} ora={:02X} ddra={:02X} orb={:02X} ddrb={:02X} sr={:02X}",
        v.ifr, v.ier, v.acr, v.pcr, v.ora, v.ddra, v.orb, v.ddrb, v.sr
    );
    let ones: u32 = m.framebuffer().data.iter().map(|b| b.count_ones()).sum();
    println!("framebuffer black pixels: {ones}");
    std::fs::write(&out, framebuffer_png(&m.framebuffer())).expect("write png");
    println!("wrote {out}");
}
