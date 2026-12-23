//! Boot the IIci with the virtual colour video card in a NuBus slot.
//!   SLOT=C VRAM=4096 cargo run --release -p mac-classic --example iici_card
use mac_classic::mac2::MacIIci;
use mac_core::Machine;
fn main() {
    let rom = std::fs::read("roms/68020-68030/MacIIci_368CADFE.rom").unwrap();
    let hda = std::fs::read("disks/System_7.0.1.hda").unwrap();
    let slot = std::env::var("SLOT").unwrap_or_else(|_| "C".into());
    let vram: usize = std::env::var("VRAM")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4096);
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    println!("install: {}", m.install_card(&slot, "anubus-gfx", vram));
    let frames: u32 = std::env::var("FRAMES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(6000);
    for f in 0..frames {
        m.step_frame();
        if f % 2000 == 0 {
            println!(
                "frame {f}: pc={:08X} berr={} blocks={}",
                m.cpu.pc, m.bus.bus_errors, m.bus.scsi.blocks_read
            );
        }
    }
    {
        let l = &m.bus.nubus_log;
        println!(
            "slot reads {} min {:08X?} max {:08X?}",
            l.len(),
            l.iter().map(|x| x.0).min(),
            l.iter().map(|x| x.0).max()
        );
        let mut seen = std::collections::BTreeSet::new();
        for (a, pc) in l {
            if seen.insert(*a & 0xFFFF_FFC0) {
                println!("  read {a:08X} from {pc:08X}");
            }
            if seen.len() > 30 {
                break;
            }
        }
    }
    {
        let name = b".Display_Video_Anubus_GFX";
        match m.bus.ram.windows(name.len()).position(|w| w == name) {
            Some(i) => println!("driver name in RAM at phys {i:X}"),
            None => println!("driver not found in RAM"),
        }
    }
    println!("faults {:08X?}", m.bus.fault_log);
    println!(
        "fault pcs {:08X?}",
        &m.bus.fault_pcs[13..m.bus.fault_pcs.len().min(24)]
    );
    println!(
        "Finder {} blocks {} pc {:08X}",
        m.finder_running(),
        m.bus.scsi.blocks_read,
        m.cpu.pc
    );
    if let Some(c) = m
        .bus
        .nubus
        .card(slot.chars().next().and_then(|c| c.to_digit(16)).unwrap() as u8)
    {
        if let Some(v) = c.as_any().downcast_ref::<mac_devices::nubus::VideoCard>() {
            println!(
                "card writes: regs {} vram {} size {:?} depth {:?}",
                v.reg_writes,
                v.vram_writes,
                v.size(),
                v.depth()
            );
            println!("reg log {:02X?}", v.reg_log);
        }
    }
    {
        let l = |a: u32| m.bus.l32(a);
        let w = |a: u32| m.bus.l16(a);
        let gd = l(0x8A4);
        let p = l(gd & 0xFFFFFF) & 0xFFFFFF;
        let pm = l(l(p + 22) & 0xFFFFFF) & 0xFFFFFF;
        println!("ScrnBase {:08X} ScreenRow {} MainDevice {:08X} PixMap base {:08X} rowBytes {:04X} bounds {:?} pixelSize {}", l(0x824), w(0x106), gd, l(pm), w(pm + 4), [w(pm + 6), w(pm + 8), w(pm + 10), w(pm + 12)], w(pm + 32));
    }
    if let Some(f) = m.color_frame() {
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        let mut distinct = std::collections::BTreeSet::new();
        for p in &px {
            distinct.insert(*p);
        }
        if let Ok(path) = std::env::var("PPM") {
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
            std::fs::write(path, ppm).unwrap();
        }
        println!(
            "frame {}x{} depth {:?} distinct colours {} first {:08X}",
            f.width,
            f.height,
            f.depth,
            distinct.len(),
            px[0]
        );
    }
}
