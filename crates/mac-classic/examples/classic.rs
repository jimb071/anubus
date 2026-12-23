//! Boot the Classic ROM headlessly and save a screenshot.
//! env: DISK=floppy image, RAM_KB=n (default 1024), FRAMES=n (default 2500),
//!      OUT=png path (default target/classic.png)
use mac_classic::Mac68k;
use mac_core::image::framebuffer_png;
use mac_core::Machine;

fn main() {
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacClassic_A49F9914.rom"
    ))
    .unwrap();
    let env_num = |k: &str, d: usize| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let mut m = Mac68k::new_classic(rom, env_num("RAM_KB", 1024) * 1024);
    if let Ok(d) = std::env::var("DISK") {
        // `force` lets a raw HFS volume go through the floppy path too.
        m.mount_floppy(std::fs::read(d).unwrap(), true);
    }
    for f in 1..=env_num("FRAMES", 2500) {
        m.step_frame();
        if f % 500 == 0 {
            println!(
                "frame {f}: pc={:06X} sony reads={}",
                m.cpu.pc,
                m.sony_log.len()
            );
        }
    }
    let out = std::env::var("OUT").unwrap_or_else(|_| "target/classic.png".into());
    std::fs::write(out, framebuffer_png(&m.framebuffer())).unwrap();
}
