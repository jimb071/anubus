//! What is done to the machine after the run: the `MOUSE` and `ACT`
//! scripts, `LOADSTATE`, and the logs that start there.

use ppc_g3::BeigeG3;

/// MOUSE="dx,dy;dx,dy;c": after the run, move the ADB mouse by each
/// step (`c` clicks) with MOUSERUN million instructions (default 60)
/// after each, before the picture is written.
pub fn mouse(m: &mut BeigeG3) {
    let mouse_script = std::env::var("MOUSE").ok();
    if let Some(script) = mouse_script {
        let per: u64 = std::env::var("MOUSERUN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60);
        // With USBMOUSE the steps go to the USB mouse on the card.
        let usb = std::env::var("USBMOUSE").ok();
        let usb_event = |m: &mut BeigeG3, dx: i32, dy: i32, b: u8| -> bool {
            let Some(slot) = usb.as_deref() else {
                return false;
            };
            let ohci = m.pci_card(slot).and_then(|c| c.ohci()).expect("a USB card");
            let mouse = ohci.devices[0].as_mut().expect("the mouse");
            mouse.move_mouse(dx, dy, b);
            true
        };
        for step in script.split(';') {
            if step == "c" {
                if !usb_event(m, 0, 0, 1) {
                    m.mouse_button(true);
                }
                m.run(per * 1_000_000);
                if !usb_event(m, 0, 0, 0) {
                    m.mouse_button(false);
                }
            } else if let Some((x, y)) = step.split_once(',') {
                let (dx, dy) = (x.trim().parse().unwrap(), y.trim().parse().unwrap());
                if !usb_event(m, dx, dy, 0) {
                    m.mouse_move(dx, dy);
                }
            }
            m.run(per * 1_000_000);
        }
        if let Some(c) = std::env::var("USBMOUSE").ok().and_then(|s| {
            m.pci_card(&s).and_then(|c| c.ohci()).map(|o| {
                (
                    o.frames,
                    o.completed,
                    o.devices[0]
                        .as_ref()
                        .map(|d| (d.address, d.configuration, d.delivered)),
                )
            })
        }) {
            println!(
                "usb card: frames {} TDs {} mouse (address, configuration, reports) {:?}",
                c.0, c.1, c.2
            );
        }
        println!(
            "after the mouse script: key packets {}",
            m.bus.cuda.key_packets
        );
    }
}

/// LOADSTATE=file restores a saved state after the run (use a run of 0
/// with the same ROM and discs); SAVESTATE=file saves one at the end.
pub fn load_state(m: &mut BeigeG3) {
    if let Ok(path) = std::env::var("LOADSTATE") {
        let mips = m.bus.mips;
        let data = std::fs::read(&path).expect("read the state");
        m.load_state(&data).expect("load the state");
        m.bus.mips = mips;
    }
}

/// The logs kept from here on: `SNDLOG`, `FAULTLOG`, `ENGLOG`.
pub fn start_logs(m: &mut BeigeG3) {
    if std::env::var("SNDLOG").is_ok() {
        m.bus.sound_dma[0].trace = Some(Vec::new());
    }
    // FAULTLOG=n: record the storage, alignment and program (not trap)
    // exceptions from here on (after LOADSTATE, through ACT) and print the
    // last n at the end, with how often each (instruction, address) pair
    // came up.
    if std::env::var("FAULTLOG").is_ok() {
        m.cpu.fault_log = Some(std::collections::VecDeque::new());
    }
    if std::env::var("ENGLOG").is_ok() {
        if let Some(a) = m.bus.ati.as_mut() {
            a.engine_log = Some(Vec::new());
        }
    }
}

/// ACT="c:x,y;m:x,y;d;u;w:frames;k:code;s:file.ppm": after the run,
/// click at / point at a screen position, press / release the button,
/// wait, tap a key (ADB code, hex), save a screenshot (the display card's
/// on a board without a video chip); also `y:text`, `r:n` and `p` below.
pub fn act(m: &mut BeigeG3) {
    if let Ok(script) = std::env::var("ACT") {
        for step in script.split(';') {
            let (op, arg) = step.split_once(':').unwrap_or((step, ""));
            let xy = || {
                let (x, y) = arg.split_once(',').expect("x,y");
                (
                    x.trim().parse::<i32>().unwrap(),
                    y.trim().parse::<i32>().unwrap(),
                )
            };
            match op {
                "c" => {
                    let (x, y) = xy();
                    if !m.click_at(x, y) {
                        println!("ACT: the pointer did not reach {x},{y}: {:?}", m.pointer());
                    }
                }
                "m" => {
                    let (x, y) = xy();
                    m.point_at(x, y, 1200);
                }
                // A double click.
                "dc" => {
                    let (x, y) = xy();
                    m.point_at(x, y, 1200);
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
                }
                // bp:pc,reg,value (hex, hex): run (at most 400 M
                // instructions) until the processor is at pc with that
                // value in the register, then print the registers.
                "bp" => {
                    let v: Vec<u32> = arg
                        .split(',')
                        .map(|x| u32::from_str_radix(x.trim(), 16).unwrap())
                        .collect();
                    let mut n = 0u64;
                    // A register number of 100 + n means "register n above the value".
                    let hit = |m: &BeigeG3| {
                        m.cpu.pc == v[0]
                            && if v[1] >= 100 {
                                m.cpu.gpr[v[1] as usize - 100] > v[2]
                            } else {
                                m.cpu.gpr[v[1] as usize] == v[2]
                            }
                    };
                    while !hit(m) && n < 400_000_000 {
                        m.run(1);
                        n += 1;
                    }
                    println!(
                        "bp after {n}: pc {:08x} lr {:08x} ctr {:08x} gpr {:08x?}",
                        m.cpu.pc, m.cpu.lr, m.cpu.ctr, m.cpu.gpr
                    );
                }
                // tr:M,pc,pc,...: step M million instructions; at every
                // arrival at one of the addresses (hex) print the object r3
                // points to, and the text its words point to.
                "tr" => {
                    let (n, pcs) = arg.split_once(',').expect("M,pc,...");
                    let pcs: Vec<u32> = pcs
                        .split(',')
                        .map(|x| u32::from_str_radix(x, 16).unwrap())
                        .collect();
                    for _ in 0..n.parse::<u64>().unwrap() * 1_000_000 {
                        m.run(1);
                        if pcs.contains(&m.cpu.pc) {
                            let (pc, lr, r3) = (m.cpu.pc, m.cpu.lr, m.cpu.gpr[3]);
                            println!("tr {pc:08x} from {lr:08x}: r3 {r3:08x}");
                            for k in 0..24 {
                                let w = peek(m, r3.wrapping_add(4 * k), 4);
                                let Ok(w) = <[u8; 4]>::try_from(w) else { break };
                                let w = u32::from_be_bytes(w);
                                let text: String = peek(m, w, 48)
                                    .into_iter()
                                    .map(|b| if b.is_ascii_graphic() { b as char } else { '.' })
                                    .collect();
                                println!("   +{:02x} {w:08x} {text}", 4 * k);
                            }
                        }
                    }
                }
                // kd:code / ku:code hold and release a key (for chords).
                "kd" => m.key_event(u8::from_str_radix(arg, 16).unwrap(), true),
                "ku" => m.key_event(u8::from_str_radix(arg, 16).unwrap(), false),
                // y:text types it; r:n runs n million instructions; p:
                // prints the pointer and the disks' traffic.
                "y" => {
                    for c in arg.chars() {
                        m.type_text(&c.to_string());
                        for _ in 0..10 {
                            m.step_frame();
                        }
                    }
                }
                "r" => m.run(arg.parse::<u64>().unwrap() * 1_000_000),
                // pcs:n samples the program counter n times, 50,000
                // instructions apart: the busiest addresses with the MSR.
                "pcs" => {
                    let mut seen = std::collections::HashMap::new();
                    for _ in 0..arg.parse::<u32>().unwrap() {
                        m.run(50_000);
                        *seen.entry((m.cpu.pc, m.cpu.msr)).or_insert(0u32) += 1;
                    }
                    let mut seen: Vec<_> = seen.into_iter().collect();
                    seen.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
                    for ((pc, msr), n) in seen.iter().take(24) {
                        println!("pc {pc:08x} msr {msr:08x} x{n}");
                    }
                }
                // pk: the ATAPI packets taken so far (the last 2048 to 4096).
                "pk" => {
                    // (And with ATALOG=n the last n register accesses, and
                    // the cells' DBDMA programs as they stand.)
                    let n = std::env::var("ATALOG").map_or(0, |n| n.parse().expect("number"));
                    let log = &m.bus.ata_log;
                    for (rw, off, v) in &log[log.len().saturating_sub(n)..] {
                        println!("ata {rw} {off:05x} = {v:x}");
                    }
                    for (i, ch) in m.bus.ata_dma.iter().enumerate() {
                        let at = ch.command_ptr as usize;
                        println!("ata{i} dma: status {:08x} at {at:08x}", ch.raw_status());
                        for d in at.saturating_sub(16 * 60) / 16..at / 16 + 2 {
                            if let Some(d) = m.bus.ram.get(d * 16..d * 16 + 16) {
                                println!("ata{i} dma: {d:02x?}");
                            }
                        }
                    }
                    if let Some(c) = m.bus.ultra_ata() {
                        println!(
                            "cmd646: {:02x?}, {} transfers, {} bytes",
                            &c.cfg.cfg[0x50..0x80],
                            c.dma_starts,
                            c.dma_bytes
                        );
                    }
                    for (i, ch) in (0..4).filter_map(|i| Some((i, m.bus.ata_bus(i)?))) {
                        println!("ata{i}: {}", ch.describe());
                        println!("ata{i} commands {:02x?}", ch.log);
                        for p in &ch.packets {
                            println!("ata{i} packet {p:02x?}");
                        }
                    }
                }
                "p" => {
                    println!("pointer {:?}", m.pointer());
                    crate::devices::ata(m);
                }
                "d" => m.mouse_button(true),
                "u" => m.mouse_button(false),
                "w" => {
                    for _ in 0..arg.parse::<u32>().unwrap() {
                        m.step_frame();
                        if std::env::var("NATTRACE").is_ok() && m.bus.frames.is_multiple_of(60) {
                            if let Some(n) = &m.nat {
                                println!("frame {}: {:?}", m.bus.frames, n.stats);
                            }
                        }
                    }
                }
                // t:frames waits like w, printing when the sound output
                // channel starts and stops, raises its interrupt, and when
                // the processor takes an external interrupt (instruction
                // counts from the start of the wait; the first 60 events).
                "t" => {
                    let until = m.bus.frames + arg.parse::<u64>().unwrap();
                    let (mut n, mut shown) = (0u64, 0);
                    let mut was = (false, false, 0u32);
                    while m.bus.frames < until {
                        let pc = m.cpu.pc;
                        m.run(1);
                        n += 1;
                        let now = (
                            m.bus.sound_dma[0].raw_status() & 0x8400 == 0x8400,
                            m.bus.irq_debug().contains("level=00000100"),
                            m.bus.sound_dma[0].command_ptr,
                        );
                        if shown < 60 {
                            if now.0 != was.0 {
                                println!("t {n}: output channel active {}", now.0);
                                shown += 1;
                            }
                            if now.1 && !was.1 {
                                println!(
                                    "t {n}: interrupt line 8 up at {:08x}, msr {:08x}",
                                    now.2, m.cpu.msr
                                );
                                shown += 1;
                            }
                            if now.0 && (m.cpu.pc == 0x500 || m.cpu.pc == 0xFFF0_0500) {
                                println!("t {n}: external interrupt taken from {pc:08x}");
                                shown += 1;
                            }
                        }
                        was = now;
                    }
                }
                "cd" => {
                    let image = std::fs::read(arg).expect("read the disc");
                    let drive = m.bus.ata[0].drives[0]
                        .as_mut()
                        .expect("a drive on CDCELL=0");
                    println!("disc changed: {}", drive.change_disc(Some(image)));
                }
                "k" => {
                    let code = u8::from_str_radix(arg, 16).unwrap();
                    m.key_event(code, true);
                    for _ in 0..6 {
                        m.step_frame();
                    }
                    m.key_event(code, false);
                }
                "s" => {
                    if let Some(f) = m.bus.ati.as_ref().and_then(|a| a.frame()) {
                        std::fs::write(arg, f.to_ppm()).expect("write PPM");
                    } else {
                        crate::devices::slot_ppm(m, arg);
                    }
                }
                _ => println!("ACT: unknown step {step:?}"),
            }
            for _ in 0..4 {
                m.step_frame();
            }
        }
        println!("ACT done: pointer {:?}", m.pointer());
    }
}

/// `n` bytes at the logical address `a` (fewer where nothing is mapped).
fn peek(m: &mut BeigeG3, a: u32, n: u32) -> Vec<u8> {
    use ppc_core::Bus;
    (0..n)
        .map_while(|k| {
            let pa = m
                .cpu
                .translate(&mut m.bus, a.wrapping_add(k), ppc_core::Access::Read)?;
            (pa < 0x4000_0000).then(|| m.bus.read8(pa))
        })
        .collect()
}
