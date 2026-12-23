//! Boot two Classics on one simulated LocalTalk cable and print the LLAP
//! frames. env: FRAMES (default 3000), SOLO=1 (one machine, no delivery).
use mac_classic::{Mac68k, Model};
use mac_core::Machine;

fn machine(root: &str) -> Mac68k {
    let rom = std::fs::read(format!("{root}/../../roms/MacClassic_A49F9914.rom")).unwrap();
    let hda = std::fs::read(format!("{root}/../../disks/System_7.0.1.hda")).unwrap();
    let mut m = Mac68k::new(Model::Classic, rom, 4 << 20);
    m.attach_scsi_disk(0, hda);
    m
}

fn main() {
    let root = env!("CARGO_MANIFEST_DIR");
    let frames: u32 = std::env::var("FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let solo = std::env::var("SOLO").is_ok();
    let mut ms = vec![machine(root)];
    if !solo {
        ms.push(machine(root));
    }
    let mut counts = vec![[0u32; 2]; ms.len()];
    let delay: u32 = std::env::var("DELAY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut types = std::collections::BTreeMap::new();
    for f in 0..frames {
        for i in 0..ms.len() {
            if i == 1 && f < delay {
                continue;
            }
            ms[i].step_frame();
            for fr in ms[i].bus.scc.take_tx_frames(0) {
                counts[i][0] += 1;
                *types
                    .entry((i, fr[0], fr[1], fr.get(2).copied().unwrap_or(0)))
                    .or_insert(0u32) += 1;
                if fr.get(2) != Some(&0x81) {
                    println!("frame {f:5} m{i} tx {:02X?}", &fr[..fr.len().min(12)]);
                }
                if !solo {
                    let j = 1 - i;
                    if ms[j].bus.scc.push_rx_frame(0, &fr) {
                        counts[j][1] += 1;
                    }
                }
            }
        }
    }
    println!("(machine, dst, src, type) -> count: {types:02X?}");
    for (i, m) in ms.iter_mut().enumerate() {
        println!(
            "m{i}: tx {} rx-delivered {} finder={} rx_enabled={} sdlc={} restarts={}",
            counts[i][0],
            counts[i][1],
            m.finder_running(),
            m.bus.scc.rx_enabled(0),
            m.bus.scc.is_sdlc(0),
            m.restarts
        );
        {
            use mac_cpu_68k::Bus;
            let pc = m.cpu.pc & 0xFFFFFF;
            let base = pc.saturating_sub(0x180) & !1;
            let bytes: Vec<u8> = (base..base + 0x300).map(|a| m.bus.read8(a)).collect();
            let _ = std::fs::write(format!("target/lt_m{i}.bin"), bytes);
            println!("   dump base {base:06X}");
        }
        println!("{}", m.bus.scc.debug());
        println!(
            "   bytes_read={:?} vector_reads={:?} frames_rx={:?}",
            m.bus.scc.bytes_read, m.bus.scc.vector_reads, m.bus.scc.frames_received
        );
        println!(
            "   pc={:06X} sr={:04X} scc.irq={}",
            m.cpu.pc,
            m.cpu.sr(),
            m.bus.scc.irq()
        );
    }
}
