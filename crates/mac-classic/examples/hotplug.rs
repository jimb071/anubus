//! Hot insert/eject of floppies after boot. env: ROM=se|classic HDA=path D1=path D2=path
use mac_classic::Guest68k;
use mac_classic::{Mac68k, Model};
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;

fn vcbs(m: &mut Mac68k) -> Vec<String> {
    let mut out = Vec::new();
    let mut v = m.bus.read32(0x358);
    while v != 0 && v < 0x40_0000 && out.len() < 16 {
        let n = m.bus.read8(v + 44);
        let name: String = (0..n)
            .map(|k| m.bus.read8(v + 45 + u32::from(k)) as char)
            .collect();
        out.push(format!("{name}@drive{}", m.bus.read16(v + 72)));
        v = m.bus.read32(v);
    }
    out
}

fn raw_mouse(m: &mut Mac68k) -> (i16, i16) {
    (m.bus.read16(0x82C) as i16, m.bus.read16(0x82E) as i16)
}

fn run(m: &mut Mac68k, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

fn shot(m: &Mac68k, name: &str) {
    std::fs::write(
        format!("target/{name}.png"),
        framebuffer_png(&m.framebuffer()),
    )
    .unwrap();
}

fn main() {
    let classic = std::env::var("ROM").is_ok_and(|v| v == "classic");
    let rom = std::fs::read(format!(
        "{}/../../roms/{}",
        env!("CARGO_MANIFEST_DIR"),
        if classic {
            "MacClassic_A49F9914.rom"
        } else {
            "MacSE_B2E362A8.rom"
        }
    ))
    .unwrap();
    let mut m = Mac68k::new(
        if classic { Model::Classic } else { Model::Se },
        rom,
        4 << 20,
    );
    m.connect_external_drive();
    m.attach_scsi_disk(0, std::fs::read(std::env::var("HDA").unwrap()).unwrap());
    if let Ok(p) = std::env::var("HDA2") {
        let drv = std::fs::read("disks/apple_scsi_driver.bin").ok();
        let img =
            mac_core::hda::ensure_partitioned(&std::fs::read(p).unwrap(), drv.as_deref()).unwrap();
        m.attach_scsi_disk(1, img);
    }
    let mut n = 0;
    while !m.finder_running() || n < 200 {
        m.step_frame();
        n += 1;
        assert!(n < 9000, "no finder");
    }
    run(&mut m, 300);
    println!("finder up at frame {n}: {:?}", vcbs(&mut m));
    if std::env::var("MOUNT2").is_ok() {
        println!("unmounted fixed: {:?}", m.unmounted_fixed_drives());
        println!("mount results: {:?}", m.mount_scsi_volumes());
        run(&mut m, 300);
        println!("after scsi mount: {:?}", vcbs(&mut m));
        shot(&m, "hp_s");
    }
    if let Ok(p) = std::env::var("D2") {
        assert!(m.insert_floppy_now(2, std::fs::read(p).unwrap()));
        run(&mut m, 300);
        println!("after insert 2: {:?}", vcbs(&mut m));
        shot(&m, "hp_a");
        if std::env::var("INIT").is_ok() {
            // Click "Initialize" (about 346,148), then type a name and press Return.
            for _ in 0..80 {
                let (v, h) = raw_mouse(&mut m);
                let (dx, dy) = (346 - i32::from(h), 148 - i32::from(v));
                if dx.abs() <= 3 && dy.abs() <= 3 {
                    break;
                }
                m.mouse_move(
                    (dx / 2).clamp(-20, 20) as i16,
                    (dy / 2).clamp(-20, 20) as i16,
                );
                run(&mut m, 6);
            }
            run(&mut m, 20);
            m.mouse_button(true);
            run(&mut m, 8);
            m.mouse_button(false);
            run(&mut m, 600);
            println!("after click: {:?}", vcbs(&mut m));
            shot(&m, "hp_i1");
            m.mouse_button(true);
            run(&mut m, 8);
            m.mouse_button(false);
            run(&mut m, 1200);
            // Name dialog: click OK (about 255,148).
            for _ in 0..80 {
                let (v, h) = raw_mouse(&mut m);
                let (dx, dy) = (255 - i32::from(h), 148 - i32::from(v));
                if dx.abs() <= 3 && dy.abs() <= 3 {
                    break;
                }
                m.mouse_move(
                    (dx / 2).clamp(-20, 20) as i16,
                    (dy / 2).clamp(-20, 20) as i16,
                );
                run(&mut m, 6);
            }
            m.mouse_button(true);
            run(&mut m, 8);
            m.mouse_button(false);
            run(&mut m, 1500);
            println!("after name: {:?}", vcbs(&mut m));
            println!(
                "control calls: {:?}; sony log tail {:?}",
                m.control_log,
                &m.sony_log[m.sony_log.len().saturating_sub(8)..]
            );
            shot(&m, "hp_i2");
        }
    }
    if let Ok(p) = std::env::var("D1") {
        assert!(m.insert_floppy_now(1, std::fs::read(p).unwrap()));
        run(&mut m, 300);
        println!("after insert 1: {:?}", vcbs(&mut m));
        shot(&m, "hp_b");
    }
    if std::env::var("D2").is_ok() {
        m.eject_floppy(2);
        run(&mut m, 300);
        println!(
            "after eject 2: {:?} result={:?} present={}",
            vcbs(&mut m),
            m.eject_result,
            m.floppy_data(2).is_some()
        );
        shot(&m, "hp_c");
    }
}
