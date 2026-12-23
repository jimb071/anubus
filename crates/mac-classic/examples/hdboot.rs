//! Boot from a SCSI disk image. env: ROM=se|classic HDA=path DISK2=floppy HDA2=path FRAMES=n RAM_KB=n OUT=png
use mac_classic::Mac68k;
use mac_core::image::framebuffer_png;
use mac_core::Machine;

fn main() {
    let classic = std::env::var("ROM").is_ok_and(|v| v == "classic");
    let rom_name = if classic {
        "MacClassic_A49F9914.rom"
    } else {
        "MacSE_B2E362A8.rom"
    };
    let rom = std::fs::read(format!(
        "{}/../../roms/{rom_name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let ram = std::env::var("RAM_KB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(4096)
        * 1024;
    let mut m = Mac68k::new(
        if classic {
            mac_classic::Model::Classic
        } else {
            mac_classic::Model::Se
        },
        rom,
        ram,
    );
    m.attach_scsi_disk(0, std::fs::read(std::env::var("HDA").unwrap()).unwrap());
    if let Ok(p) = std::env::var("DISK2") {
        assert!(m.queue_floppy2(std::fs::read(p).unwrap()));
    }
    if let Ok(p) = std::env::var("HDA2") {
        let drv = std::fs::read(format!(
            "{}/../../disks/apple_scsi_driver.bin",
            env!("CARGO_MANIFEST_DIR")
        ))
        .ok();
        let img =
            mac_core::hda::ensure_partitioned(&std::fs::read(p).unwrap(), drv.as_deref()).unwrap();
        m.attach_scsi_disk(1, img);
    }
    let frames: u32 = std::env::var("FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    for f in 1..=frames {
        m.step_frame();
        if f % 500 == 0 {
            println!(
                "frame {f}: pc={:06X} scsi cmds={} last={:02X?}",
                m.cpu.pc,
                m.bus.scsi.commands.len(),
                m.bus.scsi.commands.last()
            );
        }
    }
    {
        let c = &m.bus.adb.commands;
        println!(
            "ADB commands {}: tail {:02X?}",
            c.len(),
            &c[c.len().saturating_sub(24)..]
        );
        println!(
            "distinct tail cmds {:?}",
            c.iter()
                .rev()
                .take(2000)
                .collect::<std::collections::BTreeSet<_>>()
        );
    }
    if std::env::var("DCLICK").is_ok() {
        // Double-click the second desktop icon (right edge, below the boot disk).
        for _ in 0..40 {
            m.mouse_move(-60, -60);
            m.step_frame();
        }
        for _ in 0..8 {
            m.mouse_move(60, 0);
            m.step_frame();
        }
        for _ in 0..2 {
            m.mouse_move(0, 50);
            m.step_frame();
        }
        for _ in 0..2 {
            m.mouse_button(true);
            for _ in 0..4 {
                m.step_frame();
            }
            m.mouse_button(false);
            for _ in 0..4 {
                m.step_frame();
            }
        }
        for _ in 0..30 {
            m.step_frame();
        }
        // Command-<key> on the selected icon.
        let key: u8 = if std::env::var("KEY").is_ok() {
            0x0E
        } else {
            0x1F
        };
        m.key_event(0x37, true);
        for _ in 0..15 {
            m.step_frame();
        }
        m.bus.iwm.drive_commands.clear();
        m.key_event(key, true);
        for _ in 0..15 {
            m.step_frame();
        }
        m.key_event(key, false);
        for _ in 0..5 {
            m.step_frame();
        }
        m.key_event(0x37, false);
        for _ in 0..500 {
            m.step_frame();
        }
    }
    std::fs::write(
        std::env::var("OUT").unwrap_or("target/hdboot.png".into()),
        framebuffer_png(&m.framebuffer()),
    )
    .unwrap();
    println!(
        "installed probes (internal_sel, line5): {:?}",
        m.bus.iwm.installed_probes
    );
    println!("sense counts: {:?}", m.bus.iwm.sense_count);
    println!("drive cmds: {:?}", {
        let v = &m.bus.iwm.drive_commands;
        &v[v.len().saturating_sub(40)..]
    });
    println!("sense log: {:02X?}", m.bus.iwm.sense_log);
    println!(
        "sony log: {:?}",
        (
            m.sony_log.len(),
            &m.sony_log[m.sony_log.len().saturating_sub(12)..]
        )
    );
    use mac_cpu_68k::Bus;
    let name: Vec<u8> = (0..12).map(|i| m.bus.read8(0x910 + i)).collect();
    println!(
        "CurApName {name:02X?} finder_running={} ext={:?} floppy2={}",
        m.finder_running(),
        m.bus.iwm.ext,
        m.bus.floppy2.is_some()
    );
    println!(
        "selections: {:?}",
        m.bus.scsi.selections.iter().take(40).collect::<Vec<_>>()
    );
    println!(
        "first cmds: {:02X?}",
        m.bus.scsi.commands.iter().take(12).collect::<Vec<_>>()
    );
    let sel = &m.bus.scsi.selections;
    let mut runs: Vec<(u8, usize, usize)> = Vec::new();
    for (id, at) in sel {
        match runs.last_mut() {
            Some(r) if r.0 == *id => r.2 += 1,
            _ => runs.push((*id, *at, 1)),
        }
    }
    println!("selection runs (id, first cmd idx, count): {runs:?}");
    for (id, at, _) in runs.iter().take(8) {
        println!(
            "  id {id} at cmd {at}: {:02X?}",
            m.bus.scsi.commands.get(*at)
        );
    }
    {
        use mac_cpu_68k::Bus;
        let mut q = m.bus.read32(0x30A);
        while q != 0 && q < 0x40_0000 {
            println!(
                "DrvQ@{q:X} flags={:02X?}: drive={} refnum={} fsid={} size={}",
                (0..4).map(|k| m.bus.read8(q - 4 + k)).collect::<Vec<_>>(),
                m.bus.read16(q + 6),
                m.bus.read16(q + 8) as i16,
                m.bus.read16(q + 10),
                m.bus.read16(q + 12)
            );
            q = m.bus.read32(q);
        }
        let mut v = m.bus.read32(0x358);
        while v != 0 && v < 0x40_0000 {
            let n = m.bus.read8(v + 44);
            let name: String = (0..n)
                .map(|k| m.bus.read8(v + 45 + u32::from(k)) as char)
                .collect();
            println!(
                "VCB: {name:?} drive={} refnum={}",
                m.bus.read16(v + 72),
                m.bus.read16(v + 74) as i16
            );
            v = m.bus.read32(v);
        }
    }
}
