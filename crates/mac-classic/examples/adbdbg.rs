//! Boot the Finder, move the mouse and show the ADB conversation.
use mac_classic::Mac68k;
use mac_core::Machine;

fn main() {
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let disk = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../disks/System_6.0.3.dsk"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    m.insert_floppy(0, disk);
    for _ in 0..1700 {
        m.step_frame();
    }
    m.bus.adb.log.clear();
    let n0: usize = 0;
    for l in m.bus.adb.log.iter().skip(n0.saturating_sub(14)) {
        println!("tail: {l}");
    }
    println!("commands so far: {:02X?}", m.bus.adb.commands);
    m.key_event(0x00, true);
    let mut posts = 0;
    let mut a0f: Vec<(u32, u32)> = Vec::new();
    {
        use mac_cpu_68k::Bus;
        for _ in 0..40 * 130_240 / 8 {
            let pc = m.cpu.pc;
            if pc == 0x403AC0 {
                println!(
                    "keyboard handler: a2={:08X} a0={:08X} d0={:08X}",
                    m.cpu.a[2], m.cpu.a[0], m.cpu.d[0]
                );
            }
            if m.bus.read16(pc) == 0xA02F {
                posts += 1;
                a0f.push((m.cpu.d[0], m.cpu.a[0]));
            }
            m.step();
        }
    }
    println!("PostEvent calls after key: {posts} {a0f:X?}");
    for f in 0..8 {
        m.step_frame();
        println!(
            "frame+{f}: log={} ifr={:02X} acr={:02X} orb={:02X} pc={:06X} sr={:04X} ipl={}",
            m.bus.adb.log.len(),
            m.bus.via.ifr,
            m.bus.via.acr,
            m.bus.via.orb,
            m.cpu.pc,
            m.cpu.sr(),
            m.cpu.ipl()
        );
    }
    for l in &m.bus.adb.log[n0..] {
        println!("{l}");
    }
    {
        let mut hist = std::collections::HashMap::new();
        for _ in 0..300_000 {
            *hist.entry(m.cpu.pc & !0xF).or_insert(0u32) += 1;
            m.step();
        }
        let mut v: Vec<_> = hist.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        println!("hot: {:06X?}", &v[..v.len().min(6)]);
    }
    println!(
        "iwm sense counts {:?} tail {:X?}",
        m.bus.iwm.sense_count,
        &m.bus.iwm.sense_log[m.bus.iwm.sense_log.len().saturating_sub(8)..]
    );
    println!(
        "iwm trace (n,val,sel): {:?}",
        &m.bus.iwm.trace[m.bus.iwm.trace.len().saturating_sub(30)..]
    );
    println!("installed probes: {:?}", m.bus.iwm.installed_probes);
    println!("drive cmds: {:?}", m.bus.iwm.drive_commands);
    println!(
        "cpu pc={:06X} sr={:04X} ipl={} halted={} stopped={}",
        m.cpu.pc,
        m.cpu.sr(),
        m.cpu.ipl(),
        m.cpu.halted,
        m.cpu.stopped
    );
    println!(
        "VIA acr={:02X} ifr={:02X} ier={:02X} orb={:02X} ddrb={:02X}",
        m.bus.via.acr, m.bus.via.ifr, m.bus.via.ier, m.bus.via.orb, m.bus.via.ddrb
    );
}
