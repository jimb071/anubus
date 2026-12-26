//! Boot the Sawtooth G4 to the Open Firmware prompt and run commands on the
//! serial console: `cargo run --release -p ppc-g4 --example of_prompt --
//! [ROM] ["cmd1" "cmd2" ...]`. Env `MIPS` (default 100), `RAM_MB`,
//! `MAXM` (million instructions per command, default 3000), `PROFILE=M`
//! (type the first command and sample the PC for M million instructions
//! instead of waiting for its prompt), `HD=image` (raw or `MCSPARSE`, on
//! `ata-4` as `hd`; a sparse image is written in place), `HD2=image` (the
//! second disk on `ata-4`), `HD2FOLDER=folder` (a host folder packed as
//! that disk), `CD=image` (on
//! `ata-3@20000` as `cd`), `NVRAMFILE=path` (loaded if present, saved at
//! the end). The USB keyboard and mouse are plugged in (`NOUSB=1` unplugs
//! them); Command-Option-O-F is held from power-on until the prompt appears
//! unless `NOWAIT=M` runs a fixed number of instructions instead (then
//! Open Firmware starts the Mac OS by itself; `USBHOLD=e3,e2,12,09` holds
//! keys of one's choosing). `ACT=...` drives the mouse and keyboard and
//! saves the Rage 128's frame (see below); `ss:file` in it saves a state
//! to resume from with `STATE=file`. `OSX=1` finds the pointer where Mac OS
//! X has it (the Rage 128's cursor), `FIREWIRE=1` adds the FireWire
//! controller as the desktop does. `MIPS` given with `STATE` replaces the
//! rate saved in the state. In `ACT`, `sd:M` traces the sound output
//! channel's descriptors and `sm:M` maps its ring against where the channel
//! is (see their comments). `RADEON_3D=cpu|gpu` chooses what draws
//! the Radeon's 3D (`RAGE=5157`; the CPU when not set), and the end of the
//! run prints how many draws each took. PCI probing: `PCIDUMMY`,
//! `PCILOG` and `BOARDID`; PCI cards: `PCICARD` and `USBMOUSE` (see their
//! comments).

use std::collections::HashMap;

fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .map_or(default, |s| s.parse().expect("number"))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom".into());
    // PRESET=id: a ready-made configuration (`ppc_g4::presets`): processor
    // card, clock, RAM and the Rage 128.
    let preset = std::env::var("PRESET")
        .ok()
        .map(|id| ppc_g4::presets::preset(&id).unwrap_or_else(|| panic!("no preset {id}")));
    let mut m = match preset {
        Some(p) if std::env::var("NORAGE").is_ok() => {
            // NORAGE=1: the preset without its video card (the console
            // stays on the serial port).
            let mut m = ppc_g4::Sawtooth::new(p.ram_mb);
            m.set_cpu_model(p.cpu);
            m.set_cpu_mhz(p.mhz);
            m
        }
        Some(p) => p.build(),
        None => ppc_g4::Sawtooth::new(env_num("RAM_MB", 128) as usize),
    };
    m.bus.mips = env_num("MIPS", 100) as u32;
    if let Ok(h) = std::env::var("HID1") {
        // HID1=hex: the processor's HID1 at power-on (PLL_CFG in bits 31-28).
        m.cpu.hid1 = u32::from_str_radix(&h, 16).expect("hex");
    }
    if std::env::var("CPU750").is_ok() {
        // Diagnostic: the same machine with a 750 (no vector unit).
        m.cpu.model = ppc_core::CpuModel::Ppc750;
    }
    assert!(m.load_rom(&std::fs::read(&rom).expect("ROM")), "1 MB ROM");
    // BOARDID=hex: another raw board identity in the flash's system
    // configuration record instead of `BOARD_ID` (the product Open
    // Firmware reports, and so the slot names it gives the buses).
    if let Ok(id) = std::env::var("BOARDID") {
        let id = u16::from_str_radix(&id, 16).expect("hex");
        assert!(m.load_rom_exact(&std::fs::read(&rom).expect("ROM")));
        ppc_g4::set_board_id(&mut m.bus.rom, id);
        ppc_g4::set_mac_address(&mut m.bus.rom, &ppc_g4::gmac::DEFAULT_MAC);
        println!("board id {:04x}", m.board_id());
    }
    // PCILOG=1: keep every bridge's configuration accesses (printed at the
    // end for the devices PCIDUMMY added).
    if std::env::var("PCILOG").is_ok() {
        for b in &mut m.bus.bridges {
            b.log = Some(Vec::new());
        }
    }
    // PCIDUMMY=bridge:dev[:vendor:device:class],...: a configuration space
    // with nothing behind it (hex numbers; bridge 0 AGP, 1 PCI, 2 internal;
    // default 1234:5678, class 118000), BAR 0 of 4 KB of memory and INTA#,
    // to see what Open Firmware probes and which node it builds.
    if let Ok(list) = std::env::var("PCIDUMMY") {
        for item in list.split(',').filter(|s| !s.is_empty()) {
            let v: Vec<u32> = item
                .split(':')
                .map(|n| u32::from_str_radix(n, 16).expect("hex"))
                .collect();
            let (vendor, device, class) = match v[..] {
                [_, _, ven, dev, class] => (ven as u16, dev as u16, class),
                _ => (0x1234, 0x5678, 0x11_8000),
            };
            let mut f = mac_devices::pci::PciFunction::new(vendor, device, class, 0);
            f.set_bar(0, 0x1000, 0);
            f.set_interrupt_pin(1);
            m.bus.bridges[v[0] as usize].add(v[1] as u8, 0, f);
            println!(
                "pcidummy: bridge {} device {:#x} {vendor:04x}:{device:04x} class {class:06x}",
                v[0], v[1]
            );
        }
    }
    if let Ok(id) = std::env::var("RAGE") {
        // RAGE=1: the Rage 128 Pro (5046); RAGE=hex: that device ID.
        match u16::from_str_radix(&id, 16) {
            Ok(dev) if dev > 1 => m.bus.attach_rage128_as(dev),
            _ => m.bus.attach_rage128(),
        }
        if let Some(r) = m.bus.rage.as_mut() {
            r.log_limit = env_num("RAGELOGMAX", 4096) as usize;
        }
        // RADEON_3D=gpu: the Radeon's 3D on the host GPU.
        if m.choose_radeon_3d_from_env() {
            if let Some(r) = m.bus.rage.as_ref() {
                match (&r.gpu3d, &r.gpu3d_note) {
                    (Some(g), _) => println!("radeon 3d: {}", g.describe()),
                    (None, Some(n)) => println!("radeon 3d: on the CPU ({n})"),
                    (None, None) => println!("radeon 3d: on the CPU"),
                }
            }
        }
        // CRT=WxH: a monitor of that size (its EDID prefers it and offers
        // nothing larger), as the desktop's Desktop (CRT) scale plugs in.
        if let (Some((w, h)), Some(r)) = (
            std::env::var("CRT").ok().and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            }),
            m.bus.rage.as_mut(),
        ) {
            r.ddc = mac_devices::ddc::Eeprom::new(mac_devices::ddc::edid_for(w, h));
        }
        // MONITOR=21|17|14|vga|rgb13|rgb21|none: the monitor's sense lines.
        if let (Ok(v), Some(r)) = (std::env::var("MONITOR"), m.bus.rage.as_mut()) {
            use mac_devices::ddc::Monitor;
            r.monitor = match v.as_str() {
                "17" => Monitor::MULTISCAN_17,
                "14" => Monitor::MULTISCAN_14,
                "vga" => Monitor::VGA,
                "rgb13" => Monitor::RGB_13,
                "rgb21" => Monitor::RGB_21,
                "none" => Monitor::NONE,
                _ => Monitor::MULTISCAN_21,
            };
        }
        // EDIDFILE=path: another 128-byte EDID for the monitor (what the
        // DDC EEPROM holds and what replaces Open Firmware's iMac EDID).
        if let (Ok(path), Some(r)) = (std::env::var("EDIDFILE"), m.bus.rage.as_mut()) {
            let e = std::fs::read(&path).expect("EDIDFILE");
            assert_eq!(e.len(), 128, "an EDID block is 128 bytes");
            r.ddc.image = e;
        }
        // EDIDDUMP=path: write the monitor's EDID (to make variants from).
        if let (Ok(path), Some(r)) = (std::env::var("EDIDDUMP"), m.bus.rage.as_ref()) {
            std::fs::write(&path, &r.ddc.image).expect("EDIDDUMP");
        }
    }
    // FAULTLOG=1: keep the processor's last 4096 faults (DSI, ISI,
    // alignment, program) and print the last 40 at the end.
    // SENSE=n: the Screamer's input sense bits (CODEC_STATUS bits 3-0).
    if let Ok(v) = std::env::var("SENSE") {
        m.bus.keylargo.screamer.sense = v.parse().expect("sense");
    }
    if std::env::var("FAULTLOG").is_ok() {
        m.cpu.fault_log = Some(Default::default());
    }
    // CTS=1: both serial ports see clear-to-send (a debugger nub waits
    // for it before it prints).
    if std::env::var("CTS").is_ok() {
        for ch in 0..2 {
            m.bus.keylargo.scc.set_cts(ch, true);
        }
    }
    if std::env::var("NOUSB").is_ok() {
        for p in 0..ppc_g4::ohci::PORTS {
            m.bus.usb[0].detach(p);
        }
    }
    let nowait = std::env::var("NOWAIT").ok();
    if let Ok(keys) = std::env::var("USBHOLD") {
        // USBHOLD=e3,e2,12,09: HID usages held down from power-on.
        for k in keys.split(',') {
            m.usb_key(u8::from_str_radix(k, 16).expect("hex usage"), true);
        }
    } else if nowait.is_none() {
        m.hold_open_firmware_keys();
    }
    if let Ok(path) = std::env::var("HD") {
        let p = std::path::Path::new(&path);
        match mac_core::sparse::SparseImage::open(p) {
            Ok(s) => m.attach_sparse_disk(0, 0, s),
            Err(_) => m.attach_disk(0, 0, std::fs::read(p).expect("HD")),
        }
    }
    if std::env::var("GMAC").is_ok() {
        // GMAC=1: the GMAC Ethernet controller on the internal PCI bus;
        // NAT=1 also connects it to a user-mode NAT to the host's network.
        m.bus.attach_gmac();
        if std::env::var("NAT").is_ok() {
            let mut nat = mac_devices::slirp::Nat::new();
            // NATLOG=1: a line per frame, printed at the end.
            if std::env::var("NATLOG").is_ok() {
                nat.log = Some(Vec::new());
            }
            m.nat = Some(nat);
        }
    }
    if let Ok(path) = std::env::var("HD2") {
        // HD2=image: the second hard disk (`ata-4` slave, as the presets
        // with two disks wire it), raw or sparse like `HD`.
        let p = std::path::Path::new(&path);
        match mac_core::sparse::SparseImage::open(p) {
            Ok(s) => m.attach_sparse_disk(0, 1, s),
            Err(_) => m.attach_disk(0, 1, std::fs::read(p).expect("HD2")),
        }
    }
    if let Ok(dir) = std::env::var("HD2FOLDER") {
        // HD2FOLDER=folder: the folder packed into an HFS disk (MacBinary
        // files decoded, with their types) behind the ATA driver of the
        // boot disk `HD`, as the second disk.
        let head = mac_core::hda::ata_driver_head_of_file(std::path::Path::new(
            &std::env::var("HD").expect("HD"),
        ));
        let p = mac_core::hostpack::pack_folder_disk(
            std::path::Path::new(&dir),
            &[0; 512],
            head.as_deref(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        )
        .expect("pack");
        println!("hd2folder: {} files, volume {}", p.files, p.volume);
        m.attach_disk(0, 1, p.hda);
    }
    // OSX=1: Mac OS X: the pointer is where the Rage 128's hardware
    // cursor is (for c:, p: and dr:).
    m.pointer_from_cursor = std::env::var("OSX").is_ok();
    if std::env::var("FIREWIRE").is_ok() {
        // FIREWIRE=1: the built-in FireWire controller, as the desktop has.
        m.bus.attach_firewire();
    }
    if let Ok(path) = std::env::var("CD") {
        // CD=none: the drive with no disc in it.
        let disc = (path != "none").then(|| std::fs::read(&path).expect("CD"));
        m.attach_cdrom(1, 0, disc);
    }
    let nvfile = std::env::var("NVRAMFILE").ok();
    if let Some(img) = nvfile.as_ref().and_then(|f| std::fs::read(f).ok()) {
        assert!(m.load_nvram_image(&img), "16 KB NVRAM image");
    }
    // PCICARD=slot:card,...: cards in the PCI slots (`2`, `3`, `4`; cards
    // by their profile names, e.g. `usb`), with the `nvramrc` that has Open
    // Firmware probe the slots (and without one, taken out of the NVRAM).
    // USBMOUSE=slot moves the USB mouse to port 1 of the card in `slot`.
    if let Ok(list) = std::env::var("PCICARD") {
        for item in list.split(',').filter(|s| !s.is_empty()) {
            // slot:card or slot:card:ROM-file (the card's expansion ROM).
            let mut parts = item.splitn(3, ':');
            let (slot, name) = (parts.next().unwrap(), parts.next().expect("slot:card"));
            let rom = parts
                .next()
                .map(|f| std::fs::read(f).expect("the ROM file"));
            let mut card = mac_devices::pci::Card::by_name(name).expect("a card name");
            // PCIDISK=id:image,...: sparse disks (written in place) on a SCSI
            // card's bus.
            if let (Some(scsi), Ok(disks)) = (card.scsi(), std::env::var("PCIDISK")) {
                for d in disks.split(',').filter(|s| !s.is_empty()) {
                    let (id, path) = d.split_once(':').expect("id:image");
                    let img = mac_core::sparse::SparseImage::open(std::path::Path::new(path))
                        .expect("a sparse image");
                    let id: u8 = id.parse().expect("a SCSI ID");
                    scsi.targets
                        .attach_store(id, mac_core::sparse::DiskStore::Sparse(img));
                    println!("pcidisk: ID {id}: {path}");
                }
            }
            let with = rom.as_ref().map_or(0, Vec::len);
            assert!(
                m.insert_pci_card_with_rom(slot, card, rom),
                "no PCI slot {slot}"
            );
            println!("pcicard: slot {slot}: {name} (ROM: {with} bytes)");
        }
    }
    println!("slot probe script changed: {}", m.sync_slot_probe());
    // OFVARS="name=value;...": Open Firmware variables written into the
    // NVRAM before the start (e.g. output-device=ttya with a PCI display).
    if let Ok(list) = std::env::var("OFVARS") {
        let pairs: Vec<(&str, &str)> = list
            .split(';')
            .filter(|s| !s.is_empty())
            .map(|kv| kv.split_once('=').expect("name=value"))
            .collect();
        assert!(m.set_of_variables(&pairs), "the variables fit");
    }
    if let Ok(slot) = std::env::var("USBMOUSE") {
        let mouse = m.bus.usb[0].detach(1).expect("the mouse");
        let ohci = m
            .pci_card(&slot)
            .and_then(|c| c.ohci())
            .expect("a USB card");
        ohci.attach(0, mouse);
    }
    if let Ok(list) = std::env::var("BREAKPC") {
        // BREAKPC=pc,pc,..: single-step (for at most BREAKM million
        // instructions) and print the registers and Open Firmware's data
        // stack (top in r20, the rest from r31) at each arrival.
        let pcs: Vec<u32> = list
            .split(',')
            .map(|s| u32::from_str_radix(s, 16).expect("hex"))
            .collect();
        let limit = env_num("BREAKM", 1500) * 1_000_000;
        // BREAKFROM=M: run M million instructions at full speed first;
        // BREAKTRACE=n: after each hit print the next n instructions
        // (pc, the instruction word, r3, lr).
        m.run(env_num("BREAKFROM", 0) * 1_000_000);
        let trace = env_num("BREAKTRACE", 0);
        // BREAKWATCH=pa: also print each change of the RAM word at pa with
        // the instruction that made it.
        let bw = std::env::var("BREAKWATCH")
            .ok()
            .map(|s| u32::from_str_radix(&s, 16).expect("hex") as usize);
        let ram_word = |m: &ppc_g4::Sawtooth, i: usize| m.bus.ram.get(i..i + 4).map(|b| b.to_vec());
        let mut was = bw.and_then(|i| ram_word(&m, i));
        let mut hits = 0;
        while m.cpu.instructions < limit && hits < env_num("BREAKN", 20) {
            let pc = m.cpu.pc;
            m.run(1);
            if let Some(i) = bw {
                let now = ram_word(&m, i);
                if now != was {
                    println!(
                        "watch {i:08X}: {:02X?} -> {:02X?} at pc {pc:08X} @{} lr {:08X}",
                        was, now, m.cpu.instructions, m.cpu.lr
                    );
                    was = now;
                }
            }
            if pcs.contains(&m.cpu.pc) {
                hits += 1;
                let sp = m.cpu.gpr[31];
                let stack = m.read_logical(sp, 16);
                if std::env::var("BREAKSTR").is_ok() {
                    // ( val-addr val-len name-addr name-len ): print both.
                    let w = |k: usize| {
                        u32::from_be_bytes([stack[k], stack[k + 1], stack[k + 2], stack[k + 3]])
                    };
                    let name = m.read_logical(w(0), m.cpu.gpr[20].min(64));
                    let val = m.read_logical(w(8), w(4).min(64));
                    println!(
                        "  {:?} = {:?} (lr {:08X})",
                        String::from_utf8_lossy(&name),
                        String::from_utf8_lossy(&val),
                        m.cpu.lr
                    );
                }
                println!(
                    "break {:08X} @{} r20(top) {:08X} stack {:02X?} lr {:08X} r3 {:08X}",
                    m.cpu.pc, m.cpu.instructions, m.cpu.gpr[20], stack, m.cpu.lr, m.cpu.gpr[3]
                );
                if std::env::var("BREAKTOC").is_ok() {
                    // The TOC from r2 - 0x40 to r2 + 0x80, and the stack
                    // frame from r1 + 0x30 to r1 + 0x60.
                    let r2 = m.cpu.gpr[2];
                    let toc = m.read_logical(r2.wrapping_sub(0x40), 0xC0);
                    for (k, row) in toc.chunks(16).enumerate() {
                        println!("  toc{:+04X}: {row:02X?}", k as i32 * 16 - 0x40);
                    }
                    let sp = m.read_logical(m.cpu.gpr[1].wrapping_add(0x30), 0x30);
                    for (k, row) in sp.chunks(16).enumerate() {
                        println!("  sp+{:02X}: {row:02X?}", 0x30 + k * 16);
                    }
                }
                for _ in 0..trace {
                    let pc = m.cpu.pc;
                    let w = m.read_logical(pc, 4);
                    println!(
                        "  trace {pc:08X} {:02X}{:02X}{:02X}{:02X} r3 {:08X} r4 {:08X} lr {:08X}",
                        w[0], w[1], w[2], w[3], m.cpu.gpr[3], m.cpu.gpr[4], m.cpu.lr
                    );
                    m.run(1);
                }
            }
        }
    }
    let t = std::time::Instant::now();
    // NOWAIT=M: run M million instructions instead of waiting for the
    // prompt on the serial port (when the console is on the screen).
    let ok = match nowait.map(|s| s.parse::<u64>().unwrap()) {
        Some(n) if std::env::var("PPCFIND").is_ok() => {
            ppcfind(&mut m, env_num("PPCFINDFROM", 0) * 1_000_000, n * 1_000_000);
            true
        }
        Some(n) => {
            m.run(n * 1_000_000);
            true
        }
        None => {
            let ok = m.run_until_console(0, "0 > ", 6_000_000_000);
            if std::env::var("USBHOLD").is_err() {
                m.release_open_firmware_keys();
            }
            ok
        }
    };
    println!(
        "{}\n--- prompt {} after {} M instructions, {:.1} s",
        m.console_text(),
        if ok { "reached" } else { "NOT reached" },
        m.cpu.instructions / 1_000_000,
        t.elapsed().as_secs_f64()
    );
    // (PCILOG: the accesses to the dummies, once the prompt is there.)
    let dummies: Vec<(usize, u8)> = std::env::var("PCIDUMMY")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|i| {
            let v: Vec<&str> = i.split(':').collect();
            (
                v[0].parse().expect("bridge"),
                u8::from_str_radix(v[1], 16).expect("dev"),
            )
        })
        .collect();
    let cards: Vec<(usize, u8)> = m.bus.bridges[1]
        .slots
        .cards
        .iter()
        .map(|p| (1, p.dev))
        .collect();
    for p in &m.bus.bridges[1].slots.cards {
        println!(
            "pcicard: dev {:#04x} {}: ROM bytes read {} (highest offset {:#x})",
            p.dev,
            p.card.name(),
            p.rom_reads,
            p.rom_top
        );
        if let mac_devices::pci::Card::Rage128(r) = &p.card {
            println!(
                "  registers: {} reads, {} writes; the last:",
                r.reads, r.writes
            );
            for (o, v, w) in r.log.iter().rev().take(24).rev() {
                println!("    {} {o:04x} {v:08x}", if *w { "W" } else { "R" });
            }
            // CARDPPM=file: the card's picture (8 bits a pixel as grey).
            if let (Ok(f), Some((w, h, px))) = (std::env::var("CARDPPM"), r.picture()) {
                let mut out = format!("P6 {w} {h} 255 ").into_bytes();
                out.extend(
                    px.iter()
                        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]),
                );
                std::fs::write(&f, out).expect("CARDPPM");
                println!(
                    "  picture {w}x{h} at {} bits a pixel written to {f}",
                    r.depth()
                );
            }
        }
    }
    write_pci_log(&m);
    for (n, b) in m.bus.bridges.iter().enumerate() {
        for &(dev, reg, v, write) in b.log.iter().flatten() {
            if dummies.contains(&(n, dev)) || cards.contains(&(n, dev)) {
                let rw = if write { "W" } else { "R" };
                println!("pcilog: bridge {n} dev {dev:#04x} reg {reg:02x} {rw} {v:08x}");
            }
        }
    }
    if let Some(s) = m.cpu.jit_stats() {
        println!(
            "jit: compiled {} entered {} in blocks {} stepped {}",
            s[0], s[1], s[2], s[3]
        );
    }
    if let Ok(text) = std::env::var("USBTYPE") {
        // USBTYPE=text: typed on the USB keyboard (a literal \r for
        // Return), then USBRUN million instructions run.
        let text = text.replace("\\r", "\r");
        assert!(m.usb_type(&text), "USBTYPE needs USB=1");
        m.run(env_num("USBRUN", 500) * 1_000_000);
        println!("--- after typing {text:?} on USB:\n{}", m.console_text());
    }
    // STATE=file: a save state (the desktop's File > Save State) loaded
    // here, before ACT; give the same HD (sparse, in place) and CD.
    if let Ok(path) = std::env::var("STATE") {
        let data = std::fs::read(&path).expect("STATE file");
        m.load_state(&data).expect("the state loads");
        println!(
            "state: loaded {path}, pc {:08X}, saved at {} MIPS",
            m.cpu.pc, m.bus.mips
        );
        // The rate is part of the state: `MIPS`, when given, wins.
        if std::env::var("MIPS").is_ok() {
            let n = m.set_mips(env_num("MIPS", 100) as u32);
            println!("state: running at {n} MIPS");
        }
    }
    if let Ok(script) = std::env::var("ACT") {
        // ACT="m:dx,dy;d;u;t:text;kd:usage;ku:usage;w:M;s:file.ppm": move
        // the USB mouse, press/release its button, type, hold/release a
        // key (hex HID usage), wait M million instructions, save the
        // Rage 128's frame.
        let mut buttons = 0u8;
        // The sound played meanwhile (the codec keeps only two seconds).
        let mut pcm: Vec<i16> = Vec::new();
        let mut jit_mark = (std::time::Instant::now(), m.cpu.instructions);
        for step in script.split(';').filter(|s| !s.is_empty()) {
            let (op, arg) = step.split_once(':').unwrap_or((step, ""));
            match op {
                "m" => {
                    let (x, y) = arg.split_once(',').expect("dx,dy");
                    m.usb_mouse_event(x.parse().unwrap(), y.parse().unwrap(), buttons);
                }
                "d" | "u" => {
                    buttons = u8::from(op == "d");
                    m.usb_mouse_event(0, 0, buttons);
                }
                "t" => {
                    m.usb_type(&arg.replace("\\r", "\r"));
                }
                "kd" | "ku" => {
                    m.usb_key(u8::from_str_radix(arg, 16).unwrap(), op == "kd");
                }
                // ws:M waits M million instructions a million at a time,
                // printing changes of the sound output's state.
                // sd:M traces the sound output channel for M million
                // instructions: the descriptors it ran (address, count,
                // command, interrupt), when it interrupted (time base), and
                // how much of each buffer is not silence.
                // sm:M: every million instructions for M million, a map of
                // the sound output ring (each character 8 descriptors: '#'
                // holds sound, '.' silence, '^' where the channel is), with
                // `SMSTATUS=hex` the Mac OS X audio engine's status block
                // there (loop count, last loop time, erase head); at the
                // end, the time base at each pass and the places in RAM
                // that look like that block.
                "sm" => {
                    let (mut wraps, mut last_here) = (Vec::new(), 0usize);
                    let rd = |ram: &[u8], a: u32| {
                        let a = a as usize;
                        u32::from_le_bytes([ram[a], ram[a + 1], ram[a + 2], ram[a + 3]])
                    };
                    for k in 0..arg.parse::<u64>().unwrap() {
                        m.run(1_000_000);
                        m.bus.keylargo.screamer.drain(&mut pcm);
                        let ch = &m.bus.keylargo.sound_dma[0];
                        if !ch.running() {
                            continue;
                        }
                        let ram = &m.bus.ram;
                        // The ring in order, from the descriptor the channel is at.
                        let mut ring = Vec::new();
                        let mut at = ch.command_ptr;
                        while ring.len() < 4096 && !ring.contains(&at) {
                            ring.push(at);
                            let cmd = rd(ram, at) >> 16;
                            at = if cmd & 0xC == 0xC {
                                rd(ram, at + 8) & !0xF
                            } else {
                                at + 16
                            };
                        }
                        ring.sort_unstable();
                        let here = ring.iter().position(|&a| a == ch.command_ptr).unwrap_or(0);
                        let mut line = String::new();
                        for (g, group) in ring.chunks(8).enumerate() {
                            let loud = group.iter().any(|&d| {
                                let (count, addr) = (rd(ram, d) & 0xFFFF, rd(ram, d + 4) as usize);
                                ram.get(addr..addr + count as usize).is_some_and(|b| {
                                    b.as_chunks::<2>().0.iter().any(|w| {
                                        i16::from_be_bytes([w[0], w[1]]).unsigned_abs() > 300
                                    })
                                })
                            });
                            line.push(if here / 8 == g {
                                '^'
                            } else if loud {
                                '#'
                            } else {
                                '.'
                            });
                        }
                        let status = std::env::var("SMSTATUS")
                            .ok()
                            .map(|v| {
                                let a = usize::from_str_radix(&v, 16).unwrap();
                                let be = |a: usize| {
                                    u32::from_be_bytes([ram[a], ram[a + 1], ram[a + 2], ram[a + 3]])
                                };
                                format!(
                                    " loops {} time {} erase {}",
                                    be(a - 4),
                                    u64::from(be(a)) << 32 | u64::from(be(a + 4)),
                                    be(a + 8)
                                )
                            })
                            .unwrap_or_default();
                        println!("sm: +{k}M {line} at {here} tb {}{status}", m.cpu.tb);
                        if here < last_here {
                            wraps.push(m.cpu.tb);
                        }
                        last_here = here;
                    }
                    println!("sm: wraps at tb {wraps:?}");
                    println!(
                        "sm: sound DMA sources level-sensitive: out {} in {}",
                        m.bus.keylargo.mpic.is_level_sensitive(9),
                        m.bus.keylargo.mpic.is_level_sensitive(10)
                    );
                    // The engine's status block (version, loop count, last
                    // loop time, erase head): a big-endian time within a
                    // poll of the last wrap.
                    if let Some(&w) = wraps.last() {
                        let ram = &m.bus.ram;
                        let be = |a: usize| {
                            u32::from_be_bytes([ram[a], ram[a + 1], ram[a + 2], ram[a + 3]])
                        };
                        for a in (8..ram.len() - 16).step_by(4) {
                            let t = u64::from(be(a)) << 32 | u64::from(be(a + 4));
                            if t + 1_000_000 > w && t < w + 1_000_000 && be(a - 8) < 16 {
                                println!(
                                    "sm: status? {a:08X}: version {} loops {} time {t} erase {}",
                                    be(a - 8),
                                    be(a - 4),
                                    be(a + 8)
                                );
                            }
                        }
                    }
                }
                "sd" => {
                    m.bus.keylargo.sound_dma[0].trace = Some(Vec::new());
                    let mut irqs = Vec::new();
                    let mut last = m.bus.keylargo.sound_dma[0].descriptors;
                    for _ in 0..arg.parse::<u64>().unwrap() * 10 {
                        m.run(100_000);
                        m.bus.keylargo.screamer.drain(&mut pcm);
                        let t = m.bus.keylargo.sound_dma[0].trace.as_ref().unwrap();
                        if let Some(d) = t.last() {
                            if (d[1] >> 16) & 0x30 == 0x30
                                && m.bus.keylargo.sound_dma[0].descriptors != last
                            {
                                irqs.push((m.cpu.tb, d[0]));
                            }
                        }
                        last = m.bus.keylargo.sound_dma[0].descriptors;
                    }
                    let t = m.bus.keylargo.sound_dma[0].trace.take().unwrap();
                    let mut seen = std::collections::BTreeMap::new();
                    for d in &t {
                        seen.entry(d[0]).or_insert((0u32, *d)).0 += 1;
                    }
                    println!("sd: {} descriptors run, {} distinct", t.len(), seen.len());
                    for (at, (n, d)) in &seen {
                        let (count, command) = (d[1] & 0xFFFF, d[1] >> 16);
                        let (addr, len) = (d[2] as usize, count as usize);
                        let (mut nz, mut peak) = (0, 0u16);
                        if command >> 12 <= 1 {
                            if let Some(b) = m.bus.ram.get(addr..addr + len) {
                                for w in b.as_chunks::<2>().0 {
                                    let v = i16::from_be_bytes([w[0], w[1]]).unsigned_abs();
                                    peak = peak.max(v);
                                    if v > 300 {
                                        nz += 1;
                                    }
                                }
                            }
                        }
                        println!("sd: {at:08X} x{n} cmd {command:04X} count {count} addr {addr:08X} dep {:08X} buffer: {nz} of {} above 300, peak {peak}", d[3], len / 2);
                    }
                    let gaps: Vec<u64> = irqs.windows(2).map(|w| w[1].0 - w[0].0).collect();
                    println!(
                        "sd: interrupts seen at {} polls; tb gaps {:?}",
                        irqs.len(),
                        &gaps[..gaps.len().min(40)]
                    );
                }
                "ws" => {
                    let mut last = None;
                    for k in 0..arg.parse::<u64>().unwrap() {
                        m.run(1_000_000);
                        let had = pcm.len();
                        m.bus.keylargo.screamer.drain(&mut pcm);
                        let peak = pcm[had..]
                            .iter()
                            .map(|v| v.unsigned_abs())
                            .max()
                            .unwrap_or(0);
                        let kl = &m.bus.keylargo;
                        let now = (
                            kl.sound_dma[0].running(),
                            kl.screamer.regs[1],
                            kl.screamer.gain(),
                        );
                        if last != Some(now) || peak > 0 {
                            println!("act: +{k}M out running {} reg1 {:03X} gain {:?} frames {} desc {} peak {peak}", now.0, now.1, now.2, kl.screamer.frames_played, kl.sound_dma[0].descriptors);
                            last = Some(now);
                        }
                    }
                }
                // jit prints the JIT's counters so far, the wall time and
                // the instructions run since the last one.
                "jit" => {
                    let (now, run) = (std::time::Instant::now(), m.cpu.instructions);
                    println!(
                        "act: jit {:?}, {:.2} s and {} M instructions ({}) since the last",
                        m.cpu.jit_stats(),
                        (now - jit_mark.0).as_secs_f64(),
                        (run - jit_mark.1) / 1_000_000,
                        run - jit_mark.1
                    );
                    for (group, name, count) in m.cpu.jit_counts() {
                        if count > 0 {
                            println!("act: jit {group} {name} {count}");
                        }
                    }
                    jit_mark = (now, run);
                }
                // jitmap:file writes the compiled blocks (host address of
                // the code in hex, guest address, MSR mode, instructions,
                // dead), for a host profiler's samples of compiled code.
                "jitmap" => {
                    let t: String = m
                        .cpu
                        .jit_blocks()
                        .iter()
                        .map(|(pc, mode, len, addr, dead)| {
                            format!("{addr:x} {pc:08X} {mode:X} {len} {}\n", u8::from(*dead))
                        })
                        .collect();
                    std::fs::write(arg, t).expect("jitmap");
                }
                "w" => {
                    for _ in 0..arg.parse::<u64>().unwrap() / 10 {
                        m.run(10_000_000);
                        m.bus.keylargo.screamer.drain(&mut pcm);
                    }
                    m.run(arg.parse::<u64>().unwrap() % 10 * 1_000_000);
                }
                // c:x,y clicks at a screen position, dr:x,y,x2,y2 drags
                // (pressed at the first, released at the second), p:x,y
                // only points.
                "c" | "p" => {
                    let (x, y) = arg.split_once(',').expect("x,y");
                    let (x, y) = (x.parse().unwrap(), y.parse().unwrap());
                    let ok = if op == "c" {
                        m.click_at(x, y)
                    } else {
                        m.point_at(x, y, 1200)
                    };
                    println!("act: {op} {x},{y}: {ok}, pointer {:?}", m.pointer());
                }
                // vram:file writes the video RAM.
                // pf:M follows the PPCFIND fragments for M million
                // instructions.
                // brk:pc[,n] single-steps (at most 50 million
                // instructions) to the next n arrivals at pc and prints the
                // general registers there.
                "brk" => {
                    let (pc, n) = arg.split_once(',').unwrap_or((arg, "1"));
                    let pc = u32::from_str_radix(pc, 16).expect("hex");
                    let mut left = n.parse::<u32>().unwrap();
                    let mut budget = 50_000_000u32;
                    while left > 0 && budget > 0 {
                        m.run(1);
                        budget -= 1;
                        if m.cpu.pc == pc {
                            left -= 1;
                            let g: Vec<String> =
                                m.cpu.gpr.iter().map(|v| format!("{v:08X}")).collect();
                            println!(
                                "act: brk {pc:08X} lr {:08X} r0-r31 {}",
                                m.cpu.lr,
                                g.join(" ")
                            );
                        }
                    }
                }
                // hits:M:pc,pc,... single-steps M million instructions and
                // prints how often each pc was arrived at (an entry point's
                // calls), most first.
                "hits" => {
                    let (n, pcs) = arg.split_once(':').expect("M:pc,...");
                    let mut count: std::collections::BTreeMap<u32, u64> = pcs
                        .split(',')
                        .map(|p| (u32::from_str_radix(p, 16).expect("hex"), 0))
                        .collect();
                    for _ in 0..n.parse::<u64>().unwrap() * 1_000_000 {
                        m.run(1);
                        if let Some(c) = count.get_mut(&m.cpu.pc) {
                            *c += 1;
                        }
                    }
                    let mut v: Vec<_> = count.into_iter().filter(|e| e.1 > 0).collect();
                    v.sort_by_key(|e| std::cmp::Reverse(e.1));
                    for (pc, c) in v {
                        println!("act: hits {pc:08X} {c}");
                    }
                }
                "pf" => ppcfind(&mut m, 0, arg.parse::<u64>().unwrap() * 1_000_000),
                "rlog" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        let t: String = r
                            .log
                            .iter()
                            .map(|(o, v)| {
                                format!(
                                    "{o:04X} {v:08X}
"
                                )
                            })
                            .collect();
                        std::fs::write(arg, t).expect("rlog");
                    }
                }
                // pcs:N samples the processor N times, a million
                // instructions apart (pc, msr, lr).
                "pcs" => {
                    for _ in 0..arg.parse::<u32>().unwrap() {
                        m.run(1_000_000);
                        println!(
                            "act: pc {:08X} msr {:08X} lr {:08X} r3 {:08X} r28 {:08X} r29 {:08X} r31 {:08X} ext_irq {} unmapped {} pmu packets {}",
                            m.cpu.pc,
                            m.cpu.msr,
                            m.cpu.lr,
                            m.cpu.gpr[3],
                            m.cpu.gpr[28],
                            m.cpu.gpr[29],
                            m.cpu.gpr[31],
                            m.cpu.ext_irq,
                            m.bus.unmapped.len(),
                            m.bus.keylargo.pmu.history.len()
                        );
                    }
                    for a in m.bus.unmapped.iter().rev().take(6) {
                        println!("act: unmapped {a:?}");
                    }
                }
                // bt:N samples the processor N times, a million
                // instructions apart (bt:0 once, where it is now), with the return addresses of the
                // stack's frames (the PowerPC back chain from r1).
                "bt" => {
                    // (bt:0: once, where the processor is now.)
                    let n = arg.parse::<u32>().unwrap();
                    for _ in 0..n.max(1) {
                        if n > 0 {
                            m.run(1_000_000);
                        }
                        let mut line = format!("act: bt {:08X} {:08X}", m.cpu.pc, m.cpu.lr);
                        let mut sp = m.cpu.gpr[1];
                        for _ in 0..12 {
                            let f = m.read_logical(sp, 12);
                            if f.len() < 12 {
                                break;
                            }
                            let back = u32::from_be_bytes([f[0], f[1], f[2], f[3]]);
                            if back <= sp || back - sp > 0x10_0000 {
                                break;
                            }
                            let b = m.read_logical(back + 8, 4);
                            if b.len() < 4 {
                                break;
                            }
                            line +=
                                &format!(" {:08X}", u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                            sp = back;
                        }
                        println!("{line}");
                    }
                }
                // regs:o1,o2,... prints the Rage 128's registers at those
                // offsets (hex) as they stand; curimg prints its cursor
                // image (64 rows of AND then XOR mask at CUR_OFFSET).
                "regs" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        for o in arg.split(',') {
                            let o = u32::from_str_radix(o, 16).expect("hex");
                            println!("act: reg {o:04X} = {:08X}", r.reg(o));
                        }
                    }
                }
                "curimg" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        let base = (r.reg(0x260) & 0x03FF_FFFF) as usize;
                        for row in 0..64 {
                            let l = &r.vram[base + row * 16..base + row * 16 + 16];
                            let hex: String = l.iter().map(|b| format!("{b:02X}")).collect();
                            println!("act: cur {row:2} {} {}", &hex[..16], &hex[16..]);
                        }
                    }
                }
                // chain:va,n,len follows a linked list whose head pointer
                // is at va and whose elements point to the next with their
                // first word, printing up to n elements' first len bytes
                // (a kernel's process list, for one).
                "chain" => {
                    let v: Vec<u32> = arg
                        .split(',')
                        .map(|s| u32::from_str_radix(s, 16).expect("hex"))
                        .collect();
                    let word = |m: &mut ppc_g4::Sawtooth, a: u32| {
                        let b = m.read_logical(a, 4);
                        (b.len() == 4).then(|| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                    };
                    let mut p = word(&mut m, v[0]).unwrap_or(0);
                    for _ in 0..v[1] {
                        if p == 0 {
                            break;
                        }
                        let bytes = m.read_logical(p, v[2]);
                        let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
                        println!("act: chain {p:08X} {hex}");
                        p = word(&mut m, p).unwrap_or(0);
                    }
                }
                // io: starts logging device accesses; iodump: prints
                // them in order (address, value, size, write), repeats of
                // the same access folded.
                // ss:file saves the machine's state to file and, with a
                // sparse HD (written in place), a copy of the disk as it
                // stands to file.hda: resume with STATE=file HD=<a copy of
                // file.hda>.
                "ss" => {
                    m.sync_rasterisers();
                    std::fs::write(arg, m.save_state()).expect("ss");
                    if let Ok(hd) = std::env::var("HD") {
                        std::fs::copy(&hd, format!("{arg}.hda")).expect("ss: copy HD");
                    }
                    println!("act: state saved to {arg}");
                }
                // ld:file loads a state here, as the desktop's Load State
                // does: the drives keep the sparse HD file as it stands
                // now (not the copy `ss` made).
                "ld" => {
                    let data = std::fs::read(arg).expect("ld: the state file");
                    m.load_state(&data).expect("ld: the state loads");
                    println!("act: state loaded from {arg}, pc {:08X}", m.cpu.pc);
                }
                // reset: the desktop's Reset (a hardware reset).
                "reset" => {
                    m.reset();
                    println!("act: reset, resets {}", m.resets);
                }
                // vw: read back every ATA write from here
                // (ANUBUS_VERIFY_WRITES); wlog: the writes recorded on
                // the hd cell and those that did not read back.
                "vw" => m.bus.keylargo.ata[0].ata.verify_writes = true,
                "wlog" => {
                    let a = &m.bus.keylargo.ata[0].ata;
                    let last: Vec<String> = a
                        .write_log
                        .iter()
                        .rev()
                        .take(4)
                        .map(|(d, s, n)| format!("{d}:{s}+{n}"))
                        .collect();
                    println!(
                        "act: wlog verify {} writes {} mismatches {} last [{}]",
                        a.verify_writes,
                        a.write_log.len(),
                        a.write_mismatches,
                        last.join(" ")
                    );
                }
                // info: restarts so far, whether the PMU powered off, the
                // screen's mode, the drives, the Rage 128's vertical blanks
                // and those acknowledged.
                "info" => {
                    let drives: Vec<String> = m
                        .bus
                        .keylargo
                        .ata
                        .iter()
                        .enumerate()
                        .flat_map(|(c, cell)| {
                            (0..2).filter_map(move |u| {
                                cell.drive(u).map(|d| {
                                    format!(
                                        "{c}.{u} {:?} {} blocks{}",
                                        d.kind,
                                        d.blocks(),
                                        if d.present() { "" } else { " (empty)" }
                                    )
                                })
                            })
                        })
                        .collect();
                    println!(
                        "act: resets {} off {} mode {:?} drives [{}] pc {:08X} vblanks {:?}",
                        m.resets,
                        m.bus.keylargo.pmu.shutdown,
                        m.bus.rage.as_ref().and_then(|r| r.mode()),
                        drives.join(", "),
                        m.cpu.pc,
                        m.bus.rage.as_ref().map(|r| (r.frames, r.vblank_acks))
                    );
                }
                // rclr empties the Rage 128's register-write log (it keeps
                // the first 4096); rsum prints each register written since,
                // how often and its last value, and the packets it refused.
                "rclr" => {
                    if let Some(r) = m.bus.rage.as_mut() {
                        r.log.clear();
                        r.cce_unknown.clear();
                    }
                }
                // tcl: the Radeon TCL unit's matrices (the first 16) and
                // its selection registers.
                "tcl" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        for o in [
                            0x1C4C, 0x1C50, 0x2254, 0x2258, 0x225C, 0x2260, 0x2264, 0x2268, 0x226C,
                            0x2270, 0x2274, 0x2278, 0x227C, 0x2210, 0x2214, 0x2218, 0x221C, 0x2220,
                            0x2224, 0x2228, 0x222C, 0x2230, 0x2234, 0x2238, 0x223C, 0x2240, 0x2244,
                            0x2248, 0x224C, 0x2250, 0x2208, 0x1C38, 0x1C60, 0x1C64, 0x1C78, 0x1C7C,
                            0x2284, 0x2288,
                        ] {
                            println!("act: tcl reg {o:04X} = {:08X}", r.reg(o));
                        }
                        for k in 0..6u32 {
                            println!(
                                "act: tcl vport {k} {}",
                                f32::from_bits(r.reg(0x1D98 + 4 * k))
                            );
                        }
                        for n in 0..32 {
                            let mt = r.tcl_matrix(n);
                            if mt.iter().flatten().any(|v| *v != 0.0) {
                                println!("act: tcl matrix {n}: {mt:?}");
                            }
                        }
                    }
                }
                // cp: the Radeon command processor's counters.
                "cp" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        let c = &r.cp;
                        println!(
                            "act: cp ring {} runs {} ib {} 3d prims {} pixels {} skipped {} writebacks {:X?}",
                            c.ring_dwords,
                            c.ring_runs,
                            c.ib_dwords,
                            c.prims_3d,
                            c.pixels_3d,
                            c.draws_skipped,
                            c.writebacks
                        );
                        for ((u, o, f), n) in c.textures_missing.iter().take(30) {
                            println!("act: cp texture missing unit {u} offset {o:08X} format {f:08X}: {n} draws");
                        }
                        println!(
                            "act: cp fb location {:08X} agp location {:08X}",
                            r.reg(0x148),
                            r.reg(0x14C)
                        );
                        let fbw: Vec<String> = r
                            .fb_writes
                            .iter()
                            .enumerate()
                            .filter(|(_, n)| **n > 0)
                            .map(|(k, n)| format!("{k}MB:{n}"))
                            .collect();
                        println!(
                            "act: cp fb writes {} blits {} copies {} fills {} scales {}",
                            fbw.join(" "),
                            r.register_blits,
                            r.register_copies,
                            r.register_fills,
                            r.register_scales
                        );
                        println!("act: cp type-3 ops {:X?}", r.cce_ops);
                        for (po, hw) in &c.uploads {
                            println!("act: cp upload {po:08X} {hw:08X}");
                        }
                        for (o, f, sz, p) in &c.textures_used {
                            println!("act: cp texture {o:08X} {f:08X} {sz:08X} {p:08X}");
                        }
                        for ((op, f, ctl, arrays, regs), n) in &c.draw_kinds {
                            println!("act: cp draw op {op:02X} fmt {f:08X} ctl {ctl:04X} arrays {arrays:X?} pp/outfmt/light {regs:08X?}: {n}");
                        }
                        for ((o, p), n) in &c.targets_3d {
                            println!("act: cp target {o:#x} pitch {p}: {n} pixels");
                        }
                        println!(
                            "act: crtc offset {:08X} pitch {:08X} gen {:08X} cursor offset {:08X} display base {:08X}",
                            r.reg(0x224),
                            r.reg(0x22C),
                            r.reg(0x50),
                            r.reg(0x260),
                            r.reg(0x23C)
                        );
                    }
                }
                "rsum" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        let mut seen: std::collections::BTreeMap<u32, (u32, u32)> =
                            std::collections::BTreeMap::new();
                        for &(o, v) in r.log.iter().filter(|(o, _)| o & 0x8000_0000 == 0) {
                            let e = seen.entry(o).or_insert((0, 0));
                            e.0 += 1;
                            e.1 = v;
                        }
                        println!("act: rsum {} writes logged", r.log.len());
                        for (o, (n, v)) in seen {
                            println!("act: rsum {o:04X} x{n} last {v:08X}");
                        }
                        for p in &r.cce_unknown {
                            println!("act: rsum refused {p:08X?}");
                        }
                    }
                }
                // edid prints the monitor's EDID (what its DDC EEPROM holds).
                "edid" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        for (k, row) in r.ddc.image.chunks(16).enumerate() {
                            let t: Vec<String> = row.iter().map(|b| format!("{b:02X}")).collect();
                            println!("act: edid {:3}: {}", k * 16, t.join(" "));
                        }
                    }
                }
                // pal prints the Rage 128's colour table (index: RRGGBB).
                "pal" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        for (k, row) in r.palette.chunks(8).enumerate() {
                            let t: Vec<String> = row
                                .iter()
                                .map(|c| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
                                .collect();
                            println!("act: pal {:3}: {}", k * 8, t.join(" "));
                        }
                    }
                }
                // ptr prints where the pointer is (Mac OS X: its picture).
                "ptr" => println!("act: pointer {:?}", m.pointer()),
                // ata: each ATA cell's state.
                // packets: the ATAPI packets each cell has taken (the last
                // 2048 to 4096).
                "packets" => {
                    for (c, cell) in m.bus.keylargo.ata.iter().enumerate() {
                        for p in &cell.ata.packets {
                            println!("ata{c} packet {p:02x?}");
                        }
                    }
                }
                "ata" => {
                    for (c, cell) in m.bus.keylargo.ata.iter_mut().enumerate() {
                        println!("act: ata {c}: {}", cell.describe());
                    }
                    println!("act: mpic {}", m.bus.keylargo.mpic.describe());
                }
                "io" => {
                    m.bus.log.clear();
                    m.bus.log_io = true;
                }
                "iodump" => {
                    let mut last: Option<(u32, u32, u8, bool)> = None;
                    let mut n = 0;
                    for a in &m.bus.log {
                        let k = (a.pa, a.value, a.size, a.write);
                        if Some(k) == last {
                            n += 1;
                            continue;
                        }
                        if let Some(l) = last {
                            println!(
                                "act: io {:08X} {:08X} {} {} x{}",
                                l.0,
                                l.1,
                                l.2,
                                if l.3 { "W" } else { "R" },
                                n
                            );
                        }
                        last = Some(k);
                        n = 1;
                    }
                    if let Some(l) = last {
                        println!(
                            "act: io {:08X} {:08X} {} {} x{}",
                            l.0,
                            l.1,
                            l.2,
                            if l.3 { "W" } else { "R" },
                            n
                        );
                    }
                    m.bus.log_io = false;
                }
                // wr:r,off,n prints n words of logical memory from general
                // register r plus off (hex, may be negative).
                "wr" => {
                    let a: Vec<&str> = arg.split(',').collect();
                    let r: usize = a[0].parse().unwrap();
                    let off = i64::from_str_radix(a[1].trim_start_matches('-'), 16).unwrap()
                        * if a[1].starts_with('-') { -1 } else { 1 };
                    let n: u32 = a[2].parse().unwrap();
                    let va = (i64::from(m.cpu.gpr[r]) + off) as u32;
                    let msr = m.cpu.msr;
                    m.cpu.msr |= 0x10;
                    let b = m.read_logical(va, 4 * n);
                    m.cpu.msr = msr;
                    for (k, w) in b.chunks(4).enumerate() {
                        println!(
                            "act: r{r}{:+X}: {:08X}: {:08X}",
                            off + 4 * k as i64,
                            va + 4 * k as u32,
                            u32::from_be_bytes([w[0], w[1], w[2], w[3]])
                        );
                    }
                }
                // words:va,n prints n words of logical memory from va.
                "words" => {
                    let (a, n) = arg.split_once(',').expect("va,n");
                    let a = u32::from_str_radix(a, 16).unwrap();
                    // (Through the data translation, on whatever the
                    // processor has at the moment.)
                    let msr = m.cpu.msr;
                    m.cpu.msr |= 0x10;
                    let b = m.read_logical(a, 4 * n.parse::<u32>().unwrap());
                    m.cpu.msr = msr;
                    for (k, w) in b.chunks(4).enumerate() {
                        println!(
                            "act: {:08X}: {:08X}",
                            a + 4 * k as u32,
                            u32::from_be_bytes([w[0], w[1], w[2], w[3]])
                        );
                    }
                }
                // pk starts keeping the Rage 128's command packets;
                // pkdump:file writes them, one a line in hex, and stops.
                "pk" => {
                    if let Some(r) = m.bus.rage.as_mut() {
                        r.packets = Some(Vec::new());
                    }
                }
                "pkdump" => {
                    if let Some(t) = m.bus.rage.as_mut().and_then(|r| r.packets.take()) {
                        let lines: Vec<String> = t
                            .iter()
                            .map(|p| {
                                let w: Vec<String> = p.iter().map(|v| format!("{v:08X}")).collect();
                                w.join(" ")
                            })
                            .collect();
                        std::fs::write(arg, lines.join("\n")).expect("pkdump");
                        println!("act: {} packets written to {arg}", t.len());
                    }
                }
                "vram" => {
                    if let Some(r) = m.bus.rage.as_ref() {
                        std::fs::write(arg, &r.vram).expect("vram");
                        println!("act: vram written, mode {:?}", r.mode());
                    }
                }
                "dr" => {
                    let v: Vec<i32> = arg.split(',').map(|n| n.parse().unwrap()).collect();
                    let ok = m.drag(v[0], v[1], v[2], v[3]);
                    println!("act: drag {v:?}: {ok}, pointer {:?}", m.pointer());
                }
                "s" => {
                    // The picture as the app makes it (on the GPU while it
                    // holds part of the frame), checked against the host's.
                    let mut shown = Vec::new();
                    let gpu_before = m
                        .bus
                        .rage
                        .as_ref()
                        .and_then(|r| r.gpu3d.as_ref())
                        .map(|g| g.presents);
                    // (The GPU's queued drawing finished first, so that the
                    // two timings below are of the picture alone.)
                    if let Some(r) = m.bus.rage.as_mut() {
                        if let Some(words) = r.present_words() {
                            if let Some(g) = r.gpu3d.as_mut() {
                                g.present(&r.vram, &words, &mut shown);
                                g.presents -= 1;
                            }
                        }
                    }
                    let t0 = std::time::Instant::now();
                    let size = m.bus.rage.as_mut().and_then(|r| r.present_xrgb(&mut shown));
                    let t_present = t0.elapsed();
                    let gpu_after = m
                        .bus
                        .rage
                        .as_ref()
                        .and_then(|r| r.gpu3d.as_ref())
                        .map(|g| g.presents);
                    let t0 = std::time::Instant::now();
                    if let Some(r) = m.bus.rage.as_mut() {
                        r.sync_display();
                    }
                    let host = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb());
                    let t_host = t0.elapsed();
                    if let (Some(_), Some((_, _, host))) = (size, host) {
                        let differ = host.iter().zip(&shown).filter(|(a, b)| a != b).count();
                        println!(
                            "act: picture made on the {} in {:.2} ms; {differ} pixels differ from the host's (brought down and made there: {:.2} ms)",
                            if gpu_after != gpu_before { "GPU" } else { "host" },
                            t_present.as_secs_f64() * 1e3,
                            t_host.as_secs_f64() * 1e3
                        );
                    }
                    if let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) {
                        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                        for p in px {
                            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
                        }
                        std::fs::write(arg, out).expect("PPM");
                        println!("act: frame {w}x{h} written to {arg}");
                    }
                }
                _ => panic!("ACT step {step:?}"),
            }
        }
        m.bus.keylargo.screamer.drain(&mut pcm);
        if let Some(g) = m.bus.gmac.as_ref() {
            use ppc_g4::gmac::reg;
            println!(
                "act: GMAC accesses {} station {:02X?} sent {} received {} dropped {} pending {} txcfg {:08X} rxcfg {:08X} mac tx/rx {:08X}/{:08X} imask {:08X} status {:08X} tx done/kick {}/{} rx done/kick {}/{}",
                g.accesses, g.station(), g.frames_sent, g.frames_received, g.frames_dropped, g.pending(),
                g.peek(reg::TX_CFG), g.peek(reg::RX_CFG), g.peek(reg::MAC_TXCFG), g.peek(reg::MAC_RXCFG),
                g.peek(reg::IMASK), g.peek(reg::STATUS2), g.peek(reg::TX_DONE), g.peek(reg::TX_KICK),
                g.peek(reg::RX_DONE), g.peek(reg::RX_KICK)
            );
        }
        if let Some(g) = m
            .bus
            .gmac
            .as_ref()
            .filter(|_| std::env::var("GMACRING").is_ok())
        {
            // GMACRING=1: the first 24 transmit and 4 receive descriptors.
            use ppc_g4::gmac::reg;
            let w = |a: u32| {
                let i = a as usize;
                u32::from_le_bytes([
                    m.bus.ram[i],
                    m.bus.ram[i + 1],
                    m.bus.ram[i + 2],
                    m.bus.ram[i + 3],
                ])
            };
            for (name, base, n) in [
                ("tx", g.peek(reg::TX_BASE_LO), 24),
                ("rx", g.peek(reg::RX_BASE_LO), 4),
            ] {
                for k in 0..n {
                    let d = base + 16 * k;
                    println!(
                        "act: {name}[{k}] ctl {:08X} hi {:08X} addr {:08X} {:08X}",
                        w(d),
                        w(d + 4),
                        w(d + 8),
                        w(d + 12)
                    );
                }
            }
        }
        if let Some(g) = m
            .bus
            .gmac
            .as_ref()
            .filter(|_| std::env::var("GMACLOG").is_ok())
        {
            let l: Vec<String> = g
                .log
                .iter()
                .map(|(o, v, w)| format!("{}{o:04X}={v:08X}", if *w { "W" } else { "R" }))
                .collect();
            println!("act: GMAC log {}", l.join(" "));
        }
        if let Some(log) = m.nat.as_ref().and_then(|n| n.log.as_ref()) {
            for l in log.iter().take(60) {
                println!("act: nat {l}");
            }
            println!("act: nat {} lines", log.len());
        }
        let pmu = &m.bus.keylargo.pmu;
        println!(
            "act: PMU shutdown {} reset {}, last commands {:02X?}",
            pmu.shutdown,
            pmu.reset_requested,
            pmu.history
                .iter()
                .rev()
                .take(8)
                .map(|(c, _)| c.first().copied().unwrap_or(0))
                .collect::<Vec<_>>()
        );
        if std::env::var("PMULOG").is_ok() {
            // PMULOG=1: the PMU's last 40 packets and replies, in order.
            let h = &m.bus.keylargo.pmu.history;
            for (k, (c, r)) in h.iter().enumerate().skip(h.len().saturating_sub(40)) {
                println!("act: pmu #{k}: {c:02X?} -> {r:02X?}");
            }
            let raw: Vec<u8> = m.bus.keylargo.pmu.raw.iter().copied().collect();
            println!("act: pmu raw {raw:02X?}");
        }
        let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        let loud = pcm.iter().filter(|v| v.unsigned_abs() > 300).count();
        println!(
            "act: sound {} frames, peak {peak}, {loud} samples above 300",
            pcm.len() / 2
        );
        // WAV=file: what was played, 44,100 Hz stereo.
        if let Ok(path) = std::env::var("WAV") {
            let mut w = Vec::new();
            let n = (pcm.len() * 2) as u32;
            w.extend_from_slice(b"RIFF");
            w.extend_from_slice(&(36 + n).to_le_bytes());
            w.extend_from_slice(b"WAVEfmt ");
            for v in [16u32, 0x0002_0001, 44_100, 44_100 * 4, 0x0010_0004] {
                w.extend_from_slice(&v.to_le_bytes());
            }
            w.extend_from_slice(b"data");
            w.extend_from_slice(&n.to_le_bytes());
            for v in &pcm {
                w.extend_from_slice(&v.to_le_bytes());
            }
            std::fs::write(path, w).expect("WAV");
        }
    }
    let mut cmds = args.get(2..).unwrap_or_default().iter();
    if let Some(profile) = std::env::var("PROFILE")
        .ok()
        .map(|s| s.parse::<u64>().unwrap())
    {
        let cmd = cmds.next().expect("a command to profile");
        m.serial_send(cmd);
        m.serial_send("\r");
        let mut hist: HashMap<u32, u64> = HashMap::new();
        let mut io: HashMap<(u32, bool), (u64, u32, u32)> = HashMap::new();
        m.bus.log_io = true;
        // TRAIL68K=addr: once the nanokernel runs (PC in 0x68xxxxxx),
        // single-step and keep the 68k PCs (r24) seen, stopping when r24
        // reaches addr; the trail and the PowerPC PCs are printed.
        let trail_stop = std::env::var("TRAIL68K")
            .ok()
            .map(|s| u32::from_str_radix(&s, 16).expect("hex"));
        let mut trail: std::collections::VecDeque<(u32, u32)> = Default::default();
        let ppc_n: usize = env_num("PPCTRAIL", 0) as usize;
        let mut ppc: std::collections::VecDeque<(u32, u32, u32, u32)> = Default::default();
        // POKE=ea:value8 (hex): once the 68k start-up has run past
        // `$2408` (r24 beyond 0xFFC00172), OR value into the byte at
        // logical ea (a diagnostic, not hardware).
        let poke = std::env::var("POKE").ok().map(|s| {
            let (a, v) = s.split_once(':').expect("ea:value");
            (
                u32::from_str_radix(a, 16).unwrap(),
                u8::from_str_radix(v, 16).unwrap(),
            )
        });
        let mut poked = false;
        // WATCHPA=pa: report each change of the RAM word at pa (checked
        // every 1000 instructions, or every instruction from WATCHFROM).
        let watch = std::env::var("WATCHPA")
            .ok()
            .map(|s| u32::from_str_radix(&s, 16).unwrap());
        let watch_from = env_num("WATCHFROM", u64::MAX);
        let word = |m: &ppc_g4::Sawtooth, pa: u32| {
            let i = pa as usize;
            u32::from_be_bytes([
                m.bus.ram[i],
                m.bus.ram[i + 1],
                m.bus.ram[i + 2],
                m.bus.ram[i + 3],
            ])
        };
        let mut last_word = watch.map(|pa| word(&m, pa));
        // SAMPLE=M: every M million instructions print Ticks, Time, the
        // MSR, the decrementer, the interrupt controller and the VIA.
        let sample = env_num("SAMPLE", 0) * 1_000_000;
        // IOSEQ=lo-hi: print each device access in that range, in order.
        let ioseq: Option<(u32, u32)> = std::env::var("IOSEQ").ok().map(|s| {
            let (a, b) = s.split_once('-').expect("lo-hi");
            (
                u32::from_str_radix(a, 16).unwrap(),
                u32::from_str_radix(b, 16).unwrap(),
            )
        });
        let mut next_sample = m.cpu.instructions + sample;
        'outer: for _ in 0..profile * 1000 {
            if sample > 0 && m.cpu.instructions >= next_sample {
                next_sample += sample;
                let low = m.read_logical(0x16A, 4);
                let t = m.read_logical(0x20C, 4);
                let via = &m.bus.keylargo.via;
                println!(
                    "sample @{}M ticks {} time {} tb {} exc {} msr {:08X} dec {:08X} pc {:08X} ext {} mpic-irq {} via ifr {:02X} ier {:02X} acr {:02X} pmu-int {}",
                    m.cpu.instructions / 1_000_000,
                    u32::from_be_bytes([low[0], low[1], low[2], low[3]]),
                    u32::from_be_bytes([t[0], t[1], t[2], t[3]]), m.cpu.tb, m.cpu.exceptions,
                    m.cpu.msr,
                    m.cpu.dec,
                    m.cpu.pc,
                    m.cpu.ext_irq,
                    m.bus.keylargo.mpic.irq(),
                    via.ifr,
                    via.ier,
                    via.acr,
                    m.bus.keylargo.pmu.history.len(),
                );
            }
            if let (Some((ea, v)), false) = (poke, poked) {
                if m.cpu.pc >> 24 == 0x68 {
                    for _ in 0..200_000 {
                        let r24 = m.cpu.gpr[24];
                        if (0xFFC0_0180..0xFFC0_0200).contains(&r24) {
                            if let Some(a) =
                                m.cpu.translate(&mut m.bus, ea, ppc_core::Access::Write)
                            {
                                let old = ppc_core::Bus::read8(&mut m.bus, a);
                                ppc_core::Bus::write8(&mut m.bus, a, old | v);
                                println!(
                                    "poked {ea:08X} (pa {a:08X}) {old:02X} -> {:02X}",
                                    old | v
                                );
                            }
                            poked = true;
                            break;
                        }
                        m.run(1);
                    }
                }
            }
            if let Some(stop) = trail_stop {
                if m.cpu.pc >> 24 == 0x68 || !trail.is_empty() {
                    for _ in 0..1000 {
                        let r24 = m.cpu.gpr[24];
                        if ppc_n > 0 {
                            ppc.push_back((m.cpu.pc, r24, m.cpu.gpr[3], m.cpu.gpr[5]));
                            if ppc.len() > ppc_n {
                                ppc.pop_front();
                            }
                        }
                        if trail.back().is_none_or(|&(v, _)| v != r24) {
                            trail.push_back((r24, m.cpu.pc));
                            if trail.len() > 400 {
                                trail.pop_front();
                            }
                        }
                        if r24 & !1 == stop & !1 || (r24 >= stop && r24 < stop + 8) {
                            println!("trail stop at 68k {r24:08X}, instr {}", m.cpu.instructions);
                            for (v, ppc) in &trail {
                                println!("  68k {v:08X} ppc {ppc:08X}");
                            }
                            for (pc, r24, r3, r5) in &ppc {
                                println!("  ppc {pc:08X} r24 {r24:08X} r3 {r3:08X} r5 {r5:08X}");
                            }
                            break 'outer;
                        }
                        m.run(1);
                    }
                    continue;
                }
            }
            if let Some(pa) = watch {
                let fine = m.cpu.instructions + 1000 >= watch_from;
                let n = if fine { 1000 } else { 1 };
                for _ in 0..n {
                    let pc = m.cpu.pc;
                    m.run(if fine { 1 } else { 1000 });
                    let w = word(&m, pa);
                    if Some(w) != last_word {
                        println!(
                            "watch {pa:08X}: {:08X?} -> {w:08X} at instr {} pc {pc:08X} lr {:08X} r24 {:08X}",
                            last_word, m.cpu.instructions, m.cpu.lr, m.cpu.gpr[24]
                        );
                        last_word = Some(w);
                    }
                }
                *hist.entry(m.cpu.pc).or_insert(0) += 1;
                continue;
            }
            m.run(1000);
            *hist.entry(m.cpu.pc).or_insert(0) += 1;
            for a in m.bus.log.drain(..) {
                if ioseq.is_some_and(|(lo, hi)| (lo..=hi).contains(&a.pa)) {
                    println!(
                        "ioseq {}{} {:08X} = {:08X} near pc {:08X} lr {:08X} @{}",
                        if a.write { "W" } else { "R" },
                        a.size,
                        a.pa,
                        a.value,
                        m.cpu.pc,
                        m.cpu.lr,
                        m.cpu.instructions
                    );
                }
                let e = io.entry((a.pa, a.write)).or_insert((0, 0, 0));
                e.0 += 1;
                e.1 = a.value;
                e.2 = m.cpu.pc;
            }
        }
        m.bus.log_io = false;
        let pc = m.cpu.pc;
        let pa = m.cpu.translate(&mut m.bus, pc, ppc_core::Access::Fetch);
        println!(
            "final pc {pc:08X} (pa {pa:08X?}) msr {:08X} lr {:08X} ctr {:08X} srr0 {:08X} srr1 {:08X} dec {:08X}",
            m.cpu.msr, m.cpu.lr, m.cpu.ctr, m.cpu.srr0, m.cpu.srr1, m.cpu.dec
        );
        for (i, r) in m.cpu.gpr.iter().enumerate() {
            print!("r{i}={r:08X} ");
            if i % 8 == 7 {
                println!();
            }
        }
        dump_va(&mut m);
        let r24 = m.cpu.gpr[24];
        println!("mpic: {}", m.bus.keylargo.mpic.describe());
        print!("68k code at r24-32:");
        for k in 0..32u32 {
            let ea = (r24 & !1).wrapping_sub(32).wrapping_add(2 * k);
            match m.cpu.translate(&mut m.bus, ea, ppc_core::Access::Read) {
                Some(a) => print!(" {:04X}", ppc_core::Bus::read16(&mut m.bus, a)),
                None => print!(" ????"),
            }
        }
        println!();
        for (label, at) in [("pc", pc), ("lr", m.cpu.lr)] {
            print!("code at {label}:");
            for k in 0..24u32 {
                let ea = (at & !3).wrapping_sub(48).wrapping_add(4 * k);
                match m.cpu.translate(&mut m.bus, ea, ppc_core::Access::Fetch) {
                    Some(a) => print!(" {:08X}", ppc_core::Bus::read32(&mut m.bus, a)),
                    None => print!(" ????????"),
                }
            }
            println!();
        }
        let mut v: Vec<_> = io.into_iter().collect();
        v.sort();
        for ((pa, w), (n, val, _)) in v {
            println!(
                "io {} {pa:08X} x{n} last {val:X}",
                if w { "W" } else { "R" }
            );
        }
        let mut v: Vec<_> = hist.into_iter().collect();
        v.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        for (pc, n) in v.iter().take(25) {
            println!("pc {pc:08X} x{n}");
        }
    }
    let max = env_num("MAXM", 3000) * 1_000_000;
    for cmd in cmds {
        let before = m.cpu.instructions;
        match m.of_command(cmd, max) {
            Some(out) => println!(
                "{out}\n[{} M instructions]",
                (m.cpu.instructions - before) / 1_000_000
            ),
            None => println!("[no prompt after {cmd:?}]"),
        }
    }
    if let Some(f) = &nvfile {
        std::fs::write(f, m.nvram_image()).expect("NVRAM file");
    }
    if let Some(r) = m.bus.rage.as_mut() {
        r.sync_display();
        if let Some(g) = &r.gpu3d {
            let (runs, unpacked, packed) = g.counts();
            println!(
                "radeon 3d: {} draws on the GPU, {} on the CPU; {runs} runs, {unpacked} rectangles unpacked, {packed} packed; {} 2D packets and {} pictures on the GPU",
                g.draws.0, g.draws.1, g.engine_ops, g.presents
            );
        }
    }
    if let (Some(r), Ok(path)) = (&m.bus.rage, std::env::var("PPM")) {
        if let Some((w, h, px)) = r.frame_xrgb() {
            let mut out = format!(
                "P6
{w} {h}
255
"
            )
            .into_bytes();
            for p in px {
                out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
            std::fs::write(&path, out).expect("PPM");
            println!("frame {w}x{h} written to {path}");
        }
    }
    if let Some(r) = &m.bus.rage {
        println!(
            "rage128 register writes: {}, mode {:?}",
            r.log.len(),
            r.mode()
        );
        for (o, v) in r.log.iter().take(env_num("RAGELOG", 0) as usize) {
            println!("  rage W {o:04X} = {v:08X}");
        }
        // RAGELOGFILE=file: the whole write log (RAGELOGMAX sets its size).
        if let Ok(f) = std::env::var("RAGELOGFILE") {
            let t: String = r
                .log
                .iter()
                .map(|(o, v)| {
                    format!(
                        "{o:08X} {v:08X}
"
                    )
                })
                .collect();
            std::fs::write(f, t).expect("RAGELOGFILE");
        }
    }
    for (n, u) in m.bus.usb.iter().enumerate() {
        println!(
            "usb{n}: control {:08X} frames {} completed {} irq {} ports {:08X} {:08X}",
            u.read(4),
            u.frames,
            u.completed,
            u.irq(),
            u.read(0x54),
            u.read(0x58)
        );
        for d in u.devices.iter().flatten() {
            println!(
                "  {:?} address {} config {} protocol {} leds {:02X} delivered {} queued {} requests {:02X?}",
                d.kind,
                d.address,
                d.configuration,
                d.protocol,
                d.leds,
                d.delivered,
                d.reports.len(),
                d.requests
            );
        }
        let n_log = env_num("USBLOG", 0) as usize;
        for t in u.log.iter().rev().take(n_log).rev() {
            println!("  {t:?}");
        }
    }
    println!("flash writes: {}", m.bus.rom_writes.len());
    {
        // The sound cell and its channels.
        let kl = &m.bus.keylargo;
        let sc = &kl.screamer;
        println!(
            "sound: rate {} frames played {} codec writes {} regs {:03X?} gain {:?} pending {}",
            sc.rate(),
            sc.frames_played,
            sc.codec_writes,
            sc.regs,
            sc.gain(),
            sc.pending_frames()
        );
        for (n, ch) in kl.sound_dma.iter().enumerate() {
            println!("sound dma {n}: running {}", ch.running());
        }
    }
    {
        let pmu = &m.bus.keylargo.pmu;
        let xp: Vec<_> = pmu
            .history
            .iter()
            .filter(|(c, _)| matches!(c.first(), Some(0x32 | 0x3A)))
            .map(|(c, r)| (c.clone(), r.len()))
            .collect();
        println!(
            "pmu: XPRAM commands {}: first {:02X?}",
            xp.len(),
            &xp[..xp.len().min(12)]
        );
        println!("pmu: XPRAM {:02X?}", &pmu.pram[..0x20]);
    }
    // DUMPPA=addr,len (hex): write physical RAM to dumppa.bin.
    if let Ok(spec) = std::env::var("DUMPPA") {
        let (a, n) = spec.split_once(',').expect("addr,len");
        let (a, n) = (
            usize::from_str_radix(a, 16).unwrap(),
            usize::from_str_radix(n, 16).unwrap(),
        );
        std::fs::write("dumppa.bin", &m.bus.ram[a..a + n]).expect("dump");
    }
    // FINDSTR=a,b,..: where those strings are in RAM (physical).
    if let Ok(list) = std::env::var("FINDSTR") {
        for w in list.split(',') {
            let at: Vec<String> = m
                .bus
                .ram
                .windows(w.len())
                .enumerate()
                .filter(|(_, x)| *x == w.as_bytes())
                .take(12)
                .map(|(a, _)| format!("{a:08X}"))
                .collect();
            println!("findstr {w:?}: {}", at.join(" "));
        }
    }
    if let Some(r) = m.bus.rage.as_ref() {
        println!("rage: mode {:?}", r.mode());
        let w: Vec<String> = r
            .fb_writes
            .iter()
            .enumerate()
            .filter(|e| *e.1 > 0)
            .map(|(k, n)| format!("{k}MB:{n}"))
            .collect();
        println!("rage: frame-buffer writes {}", w.join(" "));
        for o in [
            0x08u32, 0x40, 0x44, 0x50, 0x54, 0x58, 0xE0, 0xE4, 0x14, 0x1C, 0x200, 0x204, 0x208,
            0x20C, 0x224, 0x228, 0x22C, 0x1404, 0x1408, 0x142C, 0x146C, 0x16C4, 0x260, 0x264,
            0x268, 0x26C, 0x270,
        ] {
            println!("rage: reg {o:04X} = {:08X}", r.reg(o));
        }
        // RAGEREGS=hex,hex: more registers' stored values.
        for o in std::env::var("RAGEREGS").unwrap_or_default().split(',') {
            if let Ok(o) = u32::from_str_radix(o.trim(), 16) {
                println!("rage: reg {o:04X} = {:08X}", r.reg(o));
            }
        }
        println!("rage: {} register writes logged (first 4096)", r.log.len());
        let cur = (r.reg(0x260) & 0x00FF_FFFF) as usize;
        for row in 0..12 {
            let b = r
                .vram
                .get(cur + row * 16..cur + row * 16 + 16)
                .unwrap_or(&[]);
            println!("rage: cursor row {row:2}: {b:02X?}");
        }
        println!("rage: reads {:X?}", r.reads);
        println!("rage: frames {} irq {}", r.frames, r.irq());
        {
            let hdr = [0u8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
            let found: Vec<String> = m
                .bus
                .ram
                .windows(8)
                .enumerate()
                .filter(|(a, w)| *w == hdr && m.bus.ram.get(a + 18) == Some(&1))
                .take(16)
                .map(|(a, _)| format!("{a:08X}:{:02X?}", &m.bus.ram[a + 8..a + 20]))
                .collect();
            println!("rage: EDID blocks in RAM: {found:?}");
        }
        println!(
            "rage: GPIO accesses {} (first: {:X?})",
            r.gpio_log.len(),
            &r.gpio_log[..r.gpio_log.len().min(24)]
        );
        // GPIOLOG=file: the whole GPIO log, one access a line (W/R, the
        // port in the top nibble, the value).
        if let Ok(f) = std::env::var("GPIOLOG") {
            let t: String = r
                .gpio_log
                .iter()
                .map(|(w, v)| {
                    format!(
                        "{} {v:08X}
",
                        if *w { 'W' } else { 'R' }
                    )
                })
                .collect();
            std::fs::write(f, t).expect("GPIOLOG");
        }
        {
            let gart = (r.reg(0x17C) & !0xFFF) as usize;
            let w = |a: usize| {
                m.bus
                    .ram
                    .get(a..a + 4)
                    .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                    .unwrap_or(0)
            };
            let entries: Vec<String> = (0..12)
                .map(|k| format!("{:08X}", w(gart + 4 * k)))
                .collect();
            println!("rage: gart at {gart:X}: {}", entries.join(" "));
            let (off, size) = (r.reg(0x738), r.reg(0x73C));
            let e = w(gart + 4 * (off as usize >> 12));
            let pa = (e.swap_bytes() & !0xFFF) as usize | (off as usize & 0xFFF);
            let pb = (e & !0xFFF) as usize | (off as usize & 0xFFF);
            let ib = |pa: usize| -> Vec<String> {
                (0..size.min(40) as usize)
                    .map(|k| format!("{:08X}", w(pa + 4 * k)))
                    .collect()
            };
            println!("rage: last indirect buffer {off:X} size {size} entry {e:08X}");
            println!("rage:  as LE entry -> {pa:X}: {}", ib(pa).join(" "));
            println!("rage:  as BE entry -> {pb:X}: {}", ib(pb).join(" "));
        }
        println!(
            "rage: indirect buffers {}, engine pixels {}, register copies {} scales {}; crtc offset {:X} pitch {:X} gen {:X}",
            r.indirect_buffers,
            r.engine_pixels,
            r.register_copies,
            r.register_scales,
            r.reg(0x224),
            r.reg(0x22C),
            r.reg(0x50)
        );
        for o in [
            0x1404u32, 0x1408, 0x142C, 0x15C0, 0x1654, 0x165C, 0x1660, 0x16C0, 0x16C4, 0x16D0,
            0x16E0, 0x16E4, 0x16E8, 0x16EC, 0x16F0, 0x146C, 0x1478, 0x147C, 0x15D8, 0x15DC,
        ] {
            print!("{o:04X}={:08X} ", r.reg(o));
        }
        println!();
        println!("rage: cce ops {:X?}", r.cce_ops);
        println!(
            "rage: cp ring runs {} ring dwords {} ib dwords {} rptr {:X} wptr {:X} me words {}",
            r.cp.ring_runs,
            r.cp.ring_dwords,
            r.cp.ib_dwords,
            r.reg(0x710),
            r.reg(0x714),
            r.cp.me_ram.len()
        );
        for ((brush, a, b), n) in &r.brushes {
            println!("rage: brush type {brush:2} pattern {a:08X} {b:08X}: {n} packets");
        }
        println!("rage: engine writes {:X?}", r.engine_writes);
        for p in r.cce_unknown.iter().take(40) {
            println!(
                "rage: packet ({} dwords) {:08X?}",
                p.len(),
                &p[..p.len().min(20)]
            );
        }
    }
    if let Some(log) = m.cpu.fault_log.as_ref() {
        println!("faults ({}): [vector, pc, dar/srr1, dsisr]", log.len());
        for f in log.iter().rev().take(40).rev() {
            println!("  {:04X} pc {:08X} {:08X} {:08X}", f[0], f[1], f[2], f[3]);
        }
    }
    {
        let kl = &m.bus.keylargo;
        let tail =
            |v: &[u8]| String::from_utf8_lossy(&v[v.len().saturating_sub(3000)..]).replace(' ', "");
        println!(
            "serial A ({} bytes) tail:
{}",
            kl.console.len(),
            tail(&kl.console)
        );
        println!(
            "serial B ({} bytes) tail:
{}",
            kl.console_b.len(),
            tail(&kl.console_b)
        );
    }
    for a in m.bus.rom_writes.iter().take(60) {
        println!("  W{} {:08X} = {:X}", a.size, a.pa, a.value);
    }
    let c = &m.bus.keylargo.console;
    println!(
        "pc {:08X}, console tail: {:?}",
        m.cpu.pc,
        String::from_utf8_lossy(&c[c.len().saturating_sub(200)..])
    );
    dump_va(&mut m);
    write_pci_log(&m);
}

/// PCILOGFILE=file: every logged configuration access of every bridge
/// (written at the prompt, and again with the whole run at the end).
/// DUMPRAM=file: all of RAM; DUMPVA="addr:len:file": logical memory
/// through the MMU (DUMPFETCH=1: as instruction fetches).
fn dump_va(m: &mut ppc_g4::Sawtooth) {
    if let Ok(path) = std::env::var("DUMPRAM") {
        std::fs::write(&path, &m.bus.ram).expect("RAM dump");
    }
    if let Ok(spec) = std::env::var("DUMPVA") {
        // "addr:len:file" in hex: logical memory through the MMU.
        let parts: Vec<&str> = spec.splitn(3, ':').collect();
        let at = u32::from_str_radix(parts[0], 16).expect("addr");
        let len = u32::from_str_radix(parts[1], 16).expect("len");
        let mut out = Vec::new();
        // DUMPFETCH=1: translate as instruction fetches (code).
        let kind = if std::env::var("DUMPFETCH").is_ok() {
            ppc_core::Access::Fetch
        } else {
            ppc_core::Access::Read
        };
        for k in 0..len {
            out.push(
                m.cpu
                    .translate(&mut m.bus, at.wrapping_add(k), kind)
                    .map_or(0, |a| ppc_core::Bus::read8(&mut m.bus, a)),
            );
        }
        std::fs::write(parts[2], out).expect("dump");
    }
}

fn write_pci_log(m: &ppc_g4::Sawtooth) {
    if let Ok(f) = std::env::var("PCILOGFILE") {
        let mut t = String::new();
        for (n, b) in m.bus.bridges.iter().enumerate() {
            for &(dev, reg, v, write) in b.log.iter().flatten() {
                let rw = if write { "W" } else { "R" };
                t += &format!(
                    "{n} {dev:02x} {reg:02x} {rw} {v:08x}
"
                );
            }
        }
        std::fs::write(f, t).expect("PCILOGFILE");
    }
}

/// PPCFIND=file (with NOWAIT): follow native code fragments, as the `g3`
/// example's option of that name does (the file is `scripts/pefdis.py`'s
/// lines: name, first code bytes in hex, code length in hex). The program
/// counter is translated to a physical address before it is matched, since
/// the Mac OS maps some memory elsewhere on the G4. `PPCFINDCOARSE=1` only
/// reports when each fragment first appears (every 20 M instructions);
/// otherwise the first `PPCFINDFROM` million instructions run, then every
/// call into a fragment from outside (`name+offset(r3,r4,r5)`) and return
/// to it (`name<offset=r3`) is printed until the NOWAIT total.
fn ppcfind(m: &mut ppc_g4::Sawtooth, from: u64, total: u64) {
    let file = std::env::var("PPCFIND").unwrap();
    let frags: Vec<(String, Vec<u8>, u32)> = std::fs::read_to_string(file)
        .expect("the fragment list")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut w = l.split_whitespace();
            let name = w.next().unwrap().to_string();
            let h = w.next().unwrap();
            let sig = (0..h.len() / 2)
                .map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap())
                .collect();
            (
                name,
                sig,
                u32::from_str_radix(w.next().unwrap(), 16).unwrap(),
            )
        })
        .collect();
    let scan = |ram: &[u8]| {
        let mut found: Vec<(u32, u32, usize)> = Vec::new();
        for (i, w) in ram.as_chunks::<4>().0.iter().enumerate() {
            for (k, (_, sig, len)) in frags.iter().enumerate() {
                if w[..] == sig[..4] && ram[i * 4..].starts_with(sig) {
                    found.push((i as u32 * 4, *len, k));
                }
            }
        }
        found
    };
    if std::env::var("PPCFINDCOARSE").is_ok() {
        let mut seen = vec![false; frags.len()];
        let mut n = 0u64;
        while n < total {
            for (base, _, k) in scan(&m.bus.ram) {
                if !std::mem::replace(&mut seen[k], true) {
                    println!(
                        "{} at {base:08x} after {} M instructions",
                        frags[k].0,
                        n / 1_000_000
                    );
                }
            }
            m.run(20_000_000);
            n += 20_000_000;
        }
        return;
    }
    m.run(from);
    let mut bases = scan(&m.bus.ram);
    let mut was: Option<usize> = None;
    let find = |bases: &[(u32, u32, usize)], pa: u32| {
        bases
            .iter()
            .find(|(b, len, _)| pa >= *b && pa < b + len)
            .map(|(b, _, k)| (*k, pa - b))
    };
    for n in 0..total.saturating_sub(from) {
        if n % 2_000_000 == 0 {
            bases = scan(&m.bus.ram);
        }
        let pc = m.cpu.pc;
        let pa = m.cpu.translate(&mut m.bus, pc, ppc_core::Access::Fetch);
        let now = pa.and_then(|pa| find(&bases, pa));
        if let Some((k, off)) = now {
            if was != Some(k) {
                let g = m.cpu.gpr;
                let lr = m.cpu.lr;
                let lr_in = m
                    .cpu
                    .translate(&mut m.bus, lr, ppc_core::Access::Fetch)
                    .and_then(|a| find(&bases, a))
                    .is_some_and(|(kk, _)| kk == k);
                if !lr_in || lr != pc {
                    if lr != pc && !lr_in {
                        println!(
                            "{}+{off:x}({:x},{:x},{:x}) lr={lr:x} n={n}",
                            frags[k].0, g[3], g[4], g[5]
                        );
                    } else {
                        println!("  {}<{off:x}={:x}", frags[k].0, g[3]);
                    }
                }
            }
        }
        was = now.map(|(k, _)| k);
        m.run(1);
    }
}
