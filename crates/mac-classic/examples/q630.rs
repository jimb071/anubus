//! Boot the Quadra 630-family ROM (LC 580 / Performa 580CD) headless and
//! report how far it gets.
//!   cargo run --release -p mac-classic --example q630 -- [ROM] [frames]
//! Env: RAM_MB (default 8), HDA=path (ATA unit 0), SCSI=path (SCSI ID 0),
//! CD=path (a CD-ROM drive at SCSI ID 3), CD2=path (another at ID 4),
//! IOLOG=N prints the first N I/O accesses, LOGAFTER=frame logs from that
//! frame, TRACE=N prints the PC of the first N instructions, EVERY=N prints
//! the state every N frames (30), Q630=1 reads the
//! Quadra 630's machine ID instead of the LC 580's, PPM=path saves the screen,
//! STATE=path resumes a saved state (RESET=1 then resets it), CD_AT=n puts the CD in an empty drive at frame n, STOP=lo-hi (hex) stops where the PC enters a range (after SKIP=n frames).
//!
//! SCRIPT=path drives the machine instead, one command per line, after the
//! disks are attached (pictures, states and disk images go to OUTDIR, the
//! current folder by default):
//!
//! ```text
//! run N                 N frames
//! finder N              run until the Finder is the application (at most N frames)
//! shot NAME             OUTDIR/NAME.png
//! save NAME / load NAME OUTDIR/NAME.state
//! point X Y             move the pointer there (closed loop, through ADB)
//! click X Y / dclick X Y
//! drag X0 Y0 X1 Y1      press, move, release (a menu choice)
//! key CODE              an ADB key (hex) pressed and released; `cmd CODE` with Command
//! type TEXT             the text, typed on the ADB keyboard
//! cdin PATH / cdout     a disc into the drive at ID 3 / out of it (forced)
//! ata NAME              the ATA disk's contents to OUTDIR/NAME
//! reset                 the reset line
//! info                  frame, PC, the application, the volumes
//! atalog                the ATA commands, errors and writes since the start or load
//! ```
use mac_classic::q630::{Quadra630, ID_LC_580, ID_QUADRA_630};
use mac_classic::Guest68k;
use mac_core::Machine;

fn env_n(k: &str) -> Option<usize> {
    std::env::var(k).ok().and_then(|s| s.parse().ok())
}

fn main() {
    let mut a = std::env::args().skip(1);
    let rom_path = a
        .next()
        .unwrap_or_else(|| "roms/68040/MacLC630-Quadra630-Performa630_06684214.rom".into());
    let frames: u32 = a.next().and_then(|s| s.parse().ok()).unwrap_or(120);
    let ram_mb = env_n("RAM_MB").unwrap_or(8);
    let rom = std::fs::read(&rom_path).expect("ROM");
    let id = if std::env::var("Q630").is_ok() {
        ID_QUADRA_630
    } else {
        ID_LC_580
    };
    let mut m = Quadra630::with_id(rom, ram_mb << 20, id);
    if let Ok(p) = std::env::var("STATE") {
        let data = std::fs::read(p).expect("STATE");
        m.load_state(&data).expect("the state loads");
        // RESET=1: the app's Reset after the load.
        if std::env::var("RESET").is_ok() {
            Machine::reset(&mut m);
        }
    }
    if let Ok(p) = std::env::var("HDA") {
        m.attach_ata_disk(0, std::fs::read(p).expect("HDA"));
    }
    if let Ok(p) = std::env::var("SCSI") {
        m.attach_scsi_disk(0, std::fs::read(p).expect("SCSI"));
    }
    // CD_AT=n: the drive at ID 3 starts empty and the CD goes in at frame n.
    let cd_at = env_n("CD_AT").map(|n| n as u32);
    let mut late_cd = None;
    if let Ok(p) = std::env::var("CD") {
        let disc = std::fs::read(p).expect("CD");
        if cd_at.is_some() {
            m.bus.scsi.attach_empty_cdrom(3);
            late_cd = Some(disc);
        } else {
            m.bus.scsi.attach_cdrom(3, disc);
        }
    }
    // CD2=path: a second CD-ROM drive, at SCSI ID 4.
    if let Ok(p) = std::env::var("CD2") {
        m.bus.scsi.attach_cdrom(4, std::fs::read(p).expect("CD2"));
    }
    if let Ok(script) = std::env::var("SCRIPT") {
        let text = std::fs::read_to_string(&script).expect("SCRIPT");
        let out = std::path::PathBuf::from(std::env::var("OUTDIR").unwrap_or_else(|_| ".".into()));
        run_script(&mut m, &text, &out);
        return;
    }
    let trace = env_n("TRACE").unwrap_or(0);
    for i in 0..trace {
        println!("{i:6} pc={:08X}", m.cpu.pc);
        m.step();
    }
    // STOP=lo-hi (hex): run until the PC enters that range, then print the
    // last instructions before it.
    if let Some((lo, hi)) = std::env::var("STOP").ok().and_then(|s| {
        let (l, h) = s.split_once('-')?;
        Some((
            u32::from_str_radix(l, 16).ok()?,
            u32::from_str_radix(h, 16).ok()?,
        ))
    }) {
        // SKIP=n frames run first.
        for _ in 0..env_n("SKIP").unwrap_or(0) {
            m.step_frame();
        }
        let mut ring = std::collections::VecDeque::new();
        for _ in 0..500_000_000u64 {
            if (lo..=hi).contains(&m.cpu.pc) {
                println!("reached {:08X} at frame {}; before:", m.cpu.pc, m.frames);
                for (pc, d, a) in &ring {
                    println!("  {pc:08X} d={d:08X?} a={a:08X?}");
                }
                break;
            }
            if ring.len() >= 60_000 {
                ring.pop_front();
            }
            ring.push_back((m.cpu.pc, m.cpu.d, m.cpu.a));
            m.step();
        }
    }
    let log_after = env_n("LOGAFTER").unwrap_or(0) as u64;
    let io_log = env_n("IOLOG").unwrap_or(0);
    if log_after == 0 {
        m.bus.io_log_limit = io_log;
    }
    let mut pcs = std::collections::BTreeMap::<u32, u32>::new();
    let mut audio = Vec::new();
    let mut loud = Vec::new();
    for f in 0..frames {
        if f as u64 == log_after && log_after > 0 {
            m.bus.io_log_limit = io_log;
        }
        if Some(f) == cd_at {
            if let Some(disc) = late_cd.take() {
                println!("frame {f}: CD in: {}", m.insert_cd(3, disc));
            }
        }
        m.step_frame();
        audio.clear();
        m.drain_audio(&mut audio);
        if audio.iter().any(|&s| s.unsigned_abs() > 256) {
            loud.push(f);
        }
        *pcs.entry(m.cpu.pc & !0xFF).or_default() += 1;
        if (f as usize).is_multiple_of(env_n("EVERY").unwrap_or(30)) {
            println!(
                "frame {f}: pc={:08X} sr={:04X} overlay={} video={:?}",
                m.cpu.pc,
                m.cpu.sr(),
                m.bus.overlay(),
                m.bus.video.size()
            );
        }
    }
    println!("ata: {}", m.bus.ata.describe());
    println!("finder running: {}", m.finder_running());
    println!(
        "via2 ifr={:02X} ier={:02X} via1 ifr={:02X} ier={:02X} sr={:04X} ipl={} esp irq={} drq={}",
        m.bus.via2.ifr,
        m.bus.via2.ier,
        m.bus.via.ifr,
        m.bus.via.ier,
        m.cpu.sr(),
        m.bus.ipl(),
        m.bus.esp.irq(),
        m.bus.esp.drq()
    );
    println!("esp: {}", m.bus.esp.describe());
    println!("cuda: {} restarts {}", m.bus.cuda.debug(), m.restarts);
    if std::env::var("CUDATRACE").is_ok() {
        let t = &m.bus.cuda.trace;
        for l in &t[t.len().saturating_sub(40)..] {
            println!("  {l}");
        }
        for (q, r) in m.bus.cuda.packets.iter().rev().take(12) {
            println!("  packet {q:02x?} -> {r:02x?}");
        }
    }
    println!(
        "frames with sound: {} (first {:?}, last {:?})",
        loud.len(),
        loud.first(),
        loud.last()
    );
    println!("final pc={:08X} a7={:08X}", m.cpu.pc, m.cpu.a[7]);
    println!("d={:08X?}", m.cpu.d);
    println!("a={:08X?}", m.cpu.a);
    let mut top: Vec<_> = pcs.into_iter().collect();
    top.sort_by_key(|e| std::cmp::Reverse(e.1));
    println!("frame-end pages: {:08X?}", &top[..top.len().min(8)]);
    let mut misses = std::collections::BTreeMap::<(u32, bool), (u32, u32)>::new();
    for &(a, pc, _, w) in &m.bus.io_misses {
        misses.entry((a, w)).or_insert((pc, 0)).1 += 1;
    }
    for ((a, w), (pc, n)) in misses {
        println!(
            "io miss {} {a:08X} pc={pc:08X} x{n}",
            if w { "W" } else { "R" }
        );
    }
    let mut un = std::collections::BTreeMap::<u32, u32>::new();
    for &(a, pc) in &m.bus.unmapped {
        un.entry(a).or_insert(pc);
    }
    for (a, pc) in un.iter().take(40) {
        println!("unmapped {a:08X} pc={pc:08X}");
    }
    for (pc, a, v, w) in &m.bus.io_log {
        println!("{pc:08X} {} {a:08X} {v:02X}", if *w { "W" } else { "R" });
    }
    if let Some(f) = m.color_frame() {
        println!("screen {}x{} {:?}", f.width, f.height, f.depth);
        if let Ok(path) = std::env::var("PPM") {
            let mut px = Vec::new();
            f.to_xrgb(&mut px);
            let mut ppm = format!("P6\n{} {}\n255\n", f.width, f.height).into_bytes();
            for p in &px {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(path, ppm).expect("ppm");
        }
    }
}

fn run(m: &mut Quadra630, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// The pointer (`RawMouse`, low memory) to (x, y), closed loop.
fn point(m: &mut Quadra630, x: i32, y: i32) {
    for _ in 0..200 {
        let (h, v) = (
            i32::from(m.g16(0x82E) as i16),
            i32::from(m.g16(0x82C) as i16),
        );
        let (dx, dy) = (x - h, y - v);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            return;
        }
        m.mouse_move(
            (dx / 2 + dx.signum()).clamp(-20, 20) as i16,
            (dy / 2 + dy.signum()).clamp(-20, 20) as i16,
        );
        run(m, 2);
    }
}

fn shot(m: &Quadra630, path: &std::path::Path) {
    let Some(f) = m.color_frame() else {
        return;
    };
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let rgba: Vec<[u8; 4]> = px
        .iter()
        .map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255])
        .collect();
    let png =
        mac_core::image::encode_rgba_png(f.width, (px.len() / f.width as usize) as u32, &rgba);
    std::fs::write(path, png).expect("picture");
}

fn key(m: &mut Quadra630, code: u8) {
    m.key_event(code, true);
    run(m, 4);
    m.key_event(code, false);
    run(m, 4);
}

fn run_script(m: &mut Quadra630, text: &str, out: &std::path::Path) {
    let n = |w: Option<&str>| -> i32 { w.and_then(|s| s.parse().ok()).expect("a number") };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        let mut w = rest.split_whitespace();
        match cmd {
            "run" => run(m, n(w.next()) as u32),
            "finder" => {
                let max = n(w.next());
                let mut f = 0;
                while !m.finder_running() && f < max {
                    m.step_frame();
                    f += 1;
                }
                println!("finder: {} after {f} frames", m.finder_running());
            }
            "shot" => shot(m, &out.join(format!("{rest}.png"))),
            "save" => std::fs::write(out.join(format!("{rest}.state")), m.save_state())
                .expect("state written"),
            "load" => {
                let data = std::fs::read(out.join(format!("{rest}.state"))).expect("state");
                m.load_state(&data).expect("the state loads");
            }
            "point" => point(m, n(w.next()), n(w.next())),
            "click" | "dclick" => {
                point(m, n(w.next()), n(w.next()));
                for _ in 0..if cmd == "click" { 1 } else { 2 } {
                    m.mouse_button(true);
                    run(m, 3);
                    m.mouse_button(false);
                    run(m, 3);
                }
                run(m, 6);
            }
            "drag" => {
                let (x0, y0, x1, y1) = (n(w.next()), n(w.next()), n(w.next()), n(w.next()));
                point(m, x0, y0);
                m.mouse_button(true);
                run(m, 30);
                point(m, x1, y1);
                run(m, 10);
                m.mouse_button(false);
                run(m, 6);
            }
            "key" => key(m, u8::from_str_radix(rest, 16).expect("hex key code")),
            "cmd" => {
                m.key_event(0x37, true);
                run(m, 2);
                key(m, u8::from_str_radix(rest, 16).expect("hex key code"));
                m.key_event(0x37, false);
                run(m, 4);
            }
            "type" => {
                m.bus.cuda.type_text(rest);
                run(m, 4 + 8 * rest.len() as u32);
            }
            "cdin" => {
                let disc = std::fs::read(rest).expect("disc");
                m.bus.scsi.attach_cdrom(3, disc);
            }
            "cdout" => {
                m.bus.scsi.eject_cdrom(3);
            }
            "ata" => {
                let disk = m.ata_disk(0).expect("an ATA disk in memory");
                std::fs::write(out.join(rest), disk).expect("disk written");
            }
            "reset" => Machine::reset(m),
            "atalog" => {
                let a = &m.bus.ata;
                println!("ata commands {:02X?}", a.log);
                println!("ata errors {} {:02X?}", a.error_count, a.errors);
                println!("ata writes {:?}", a.write_log);
            }
            "info" => {
                let app: String = (0..m.g8(0x910).min(31))
                    .map(|i| m.g8(0x911 + u32::from(i)) as char)
                    .collect();
                let volumes = m.mounted_volumes();
                println!(
                    "frame {} pc={:08X} app={app:?} volumes={volumes:?} ata: {}",
                    m.frames,
                    m.cpu.pc,
                    m.bus.ata.describe()
                );
                println!(
                    "  cuda {} restarts {} resets {}",
                    m.bus.cuda.debug(),
                    m.restarts,
                    m.bus.resets
                );
            }
            other => panic!("unknown command {other:?}"),
        }
    }
}
