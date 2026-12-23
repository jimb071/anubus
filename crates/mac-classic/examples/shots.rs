//! Save PNG snapshots of the screen at the given frame numbers.
//! Usage: shots <ram_kb> <out_prefix> <frame>...
use mac_classic::Mac68k;
use mac_core::image::framebuffer_png;
use mac_core::Machine;

fn main() {
    let mut args = std::env::args().skip(1);
    let ram_kb: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(1024);
    let prefix = args.next().unwrap_or_else(|| "target/shot".into());
    let frames: Vec<u64> = args.filter_map(|s| s.parse().ok()).collect();
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, ram_kb * 1024);
    if let Ok(path) = std::env::var("DISK") {
        m.insert_floppy(0, std::fs::read(path).expect("read disk"));
    }
    let last = *frames.iter().max().unwrap_or(&0);
    for f in 1..=last {
        m.step_frame();
        if frames.contains(&f) {
            let ones: u32 = m.framebuffer().data.iter().map(|b| b.count_ones()).sum();
            println!("frame {f}: pc={:06X} black={ones} ticks={}", m.cpu.pc, {
                use mac_cpu_68k::Bus;
                m.bus.read32(0x16A)
            });
            std::fs::write(
                format!("{prefix}_{f}.png"),
                framebuffer_png(&m.framebuffer()),
            )
            .unwrap();
        }
    }
}
