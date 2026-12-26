//! The machine as the environment describes it: board, memory, video,
//! cards, disks, NVRAM and the ROM.

use ppc_g3::BeigeG3;

/// Build the machine and load the ROM at `rom`. Also returns `NVRAMFILE`,
/// where NVRAM and PRAM are saved at the end.
pub fn machine(rom: &str) -> (BeigeG3, Option<String>) {
    let ram: usize = std::env::var("RAM_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(64);
    // BOARD=yosemite: the Blue and White G3's board (a 1 MB boot ROM).
    // BOARD=yikes: the same with a 7400, the Power Mac G4 (PCI Graphics).
    let mut m = match std::env::var("BOARD").as_deref() {
        Ok("yosemite") => BeigeG3::blue_and_white(ram),
        Ok("yikes") => BeigeG3::power_mac_g4_pci(ram),
        _ => BeigeG3::new(ram),
    };
    if let Ok(h) = std::env::var("HID1") {
        // HID1=hex: HID1 at power-on (PLL_CFG in bits 31-28).
        m.cpu.hid1 = u32::from_str_radix(&h, 16).expect("hex");
    }
    scsi(&mut m);
    video(&mut m);
    options(&mut m);
    cards(&mut m);
    memory(&mut m);
    // NVRAMFILE=path keeps the 8 KB of NVRAM and the PRAM between runs
    // (`setenv` and the like persist): loaded now if it exists, saved at
    // the end.
    let nvram_file = std::env::var("NVRAMFILE").ok();
    if let Some(bytes) = nvram_file.as_ref().and_then(|f| std::fs::read(f).ok()) {
        println!("NVRAM image loaded: {}", m.load_nvram_image(&bytes));
    }
    // STARTUP=hex: the start-up disk's record (`nvram::STARTUP_RECORD`),
    // put into the extended PRAM when the ROM reads it.
    if let Ok(h) = std::env::var("STARTUP") {
        let r = u32::from_str_radix(&h, 16).expect("eight hex digits");
        m.bus.startup_record = Some(r.to_be_bytes());
    }
    ata(&mut m);
    m.bus.trace_io = std::env::var("IOCOUNT").is_ok()
        || std::env::var("PCILOG").is_ok()
        || std::env::var("ATALOG").is_ok();
    let image = std::fs::read(rom).expect("read");
    assert!(if m.is_g4() {
        m.load_g4_rom(&image)
    } else {
        m.load_rom(&image)
    });
    (m, nvram_file)
}

/// SCSI="id=image;id=image": hard disk images on the MESH SCSI bus
/// (`MESHLOG=1` prints the cell's last register writes at the end).
fn scsi(m: &mut BeigeG3) {
    if let Ok(list) = std::env::var("SCSI") {
        for item in list.split(';') {
            let (id, path) = item.split_once('=').expect("id=image");
            let id: u8 = id.parse().expect("a SCSI ID");
            // A sparse image (MCSPARSE) is used in place: work on a copy.
            let mut head = [0u8; 8];
            let sparse = std::fs::File::open(path)
                .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
                .is_ok()
                && &head == b"MCSPARSE";
            if sparse {
                let img = mac_core::sparse::SparseImage::open(std::path::Path::new(path))
                    .expect("sparse image");
                m.bus
                    .scsi
                    .attach_store(id, mac_core::sparse::DiskStore::Sparse(img));
            } else {
                let image = std::fs::read(path).expect("read the SCSI image");
                m.bus.attach_scsi_disk(id, image);
            }
        }
    }
    m.bus.mesh.trace_reads = std::env::var("MESHLOG").is_ok();
}

/// The on-board video chip and its monitor.
fn video(m: &mut BeigeG3) {
    // VRAM_MB=n: the ATI chip's video RAM (default 2).
    // ATIDEV=hex: the chip's PCI device ID (default 4754, Rage II+).
    let vram: usize = std::env::var("VRAM_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let dev = std::env::var("ATIDEV")
        .ok()
        .and_then(|s| u16::from_str_radix(&s, 16).ok())
        .unwrap_or(0x4754);
    // (The Blue and White G3's board has no video chip: only a card.)
    if m.bus.ati.is_some() {
        m.bus.ati = Some(ppc_g3::ati::AtiRage::with_device(dev, vram));
    }
    // NODDC=1: a monitor without DDC (no EDID).
    if std::env::var("NODDC").is_ok() {
        if let Some(a) = m.bus.ati.as_mut() {
            a.ddc.image.clear();
        }
    }
    // MONITOR=g,a,b,c (hex): the monitor's sense wiring: grounded lines
    // and what A, B and C pull low (masks: 4 = A, 2 = B, 1 = C).
    if let Ok(v) = std::env::var("MONITOR") {
        let n: Vec<u8> = v
            .split(',')
            .map(|x| u8::from_str_radix(x, 16).unwrap())
            .collect();
        if let Some(a) = m.bus.ati.as_mut() {
            a.monitor = ppc_g3::ati::Monitor {
                grounded: n[0],
                pulls: [n[1], n[2], n[3]],
            };
        }
    }
}

/// The board's switches, the floppy, the network, the keys held and Open
/// Firmware's variables.
fn options(m: &mut BeigeG3) {
    // SYSREG=hex: the board's system register (halfword at 0xFF000004).
    if let Some(n) = std::env::var("SYSREG")
        .ok()
        .and_then(|s| u16::from_str_radix(&s, 16).ok())
    {
        m.bus.sysreg = n;
    }
    // MIPS=n: instructions per guest second in millions (default 266).
    // FDCDMALOG=1: trace the floppy DBDMA channel (printed at the end).
    if std::env::var("FDCDMALOG").is_ok() {
        m.bus.fdc_dma.trace = Some(Vec::new());
    }
    // FLOPPY=image: a 1.44 MB or 720 KB MFM image in the floppy drive (unit
    // 1: the drive the Mac OS driver uses).
    if let Ok(f) = std::env::var("FLOPPY") {
        let data = std::fs::read(&f).expect("read the floppy image");
        assert!(m.insert_floppy(data, false), "a 1.44 MB or 720 KB image");
    }
    // NAT=1: a user-mode NAT to the host's network behind the Ethernet port.
    if std::env::var("NAT").is_ok() {
        let mut nat = mac_devices::slirp::Nat::new();
        if std::env::var("NATLOG").is_ok() {
            nat.log = Some(Vec::new());
        }
        m.nat = Some(nat);
    }
    // NOICACHE=1: fetch every instruction through translation and the bus.
    m.icache = std::env::var("NOICACHE").is_err();
    if let Some(n) = std::env::var("MIPS").ok().and_then(|s| s.parse().ok()) {
        m.bus.mips = n;
    }
    if let Ok(k) = std::env::var("KEYS") {
        let codes: Vec<u8> = if k == "of" {
            ppc_g3::ADB_OPEN_FIRMWARE.to_vec()
        } else {
            k.split(',')
                .map(|x| u8::from_str_radix(x, 16).unwrap())
                .collect()
        };
        m.hold_keys(&codes);
    }
    if std::env::var("SERIAL_OF").is_ok() {
        // The serial port as console and no automatic boot, through NVRAM.
        assert!(m.set_of_variables(&[
            ("input-device", "ttya"),
            ("output-device", "ttya"),
            ("auto-boot?", "false"),
        ]));
    }
    if let Ok(v) = std::env::var("SETENV") {
        // SETENV="name=value;name=value": Open Firmware variables in NVRAM.
        for kv in v.split(';') {
            let (k, val) = kv.split_once('=').expect("name=value");
            assert!(m.set_of_variables(&[(k, val)]), "bad variable {kv}");
        }
    }
}

/// What is in the PCI slots, and whether the board has its video chip.
fn cards(m: &mut BeigeG3) {
    // PCIDUMMY=dev[:vendor:device:class],...: a configuration space with
    // nothing behind it (hex; default 1234:5678, class 118000), BAR 0 of
    // 4 KB of memory and INTA#, to see what Open Firmware probes.
    if let Ok(list) = std::env::var("PCIDUMMY") {
        for item in list.split(',').filter(|s| !s.is_empty()) {
            let v: Vec<u32> = item
                .split(':')
                .map(|n| u32::from_str_radix(n, 16).expect("hex"))
                .collect();
            let (vendor, device, class) = match v[..] {
                [_, ven, dev, class] => (ven as u16, dev as u16, class),
                _ => (0x1234, 0x5678, 0x11_8000),
            };
            let mut f = ppc_g3::pci::PciFunction::new(vendor, device, class, 0);
            f.set_bar(0, 0x1000, 0);
            f.set_interrupt_pin(1);
            m.bus.probe_funcs.push((v[0], f));
            println!(
                "pcidummy: device {:#x} {vendor:04x}:{device:04x} class {class:06x}",
                v[0]
            );
        }
    }
    // PCICARD=slot:card,...: cards in the PCI slots (`A1`, `B1`, `C1`;
    // cards by their profile names, e.g. `usb`). USBMOUSE=slot plugs a USB
    // mouse into port 1 of the card in `slot` (MOUSE then moves it).
    if let Ok(list) = std::env::var("PCICARD") {
        for item in list.split(',').filter(|s| !s.is_empty()) {
            // slot:card or slot:card:ROM-file (the card's expansion ROM).
            let mut parts = item.splitn(3, ':');
            let (slot, name) = (parts.next().unwrap(), parts.next().expect("slot:card"));
            let rom = parts
                .next()
                .map(|f| std::fs::read(f).expect("the ROM file"));
            let card = ppc_g3::pci::Card::by_name(name).expect("a card name");
            let with = rom.as_ref().map_or(0, Vec::len);
            assert!(
                m.insert_pci_card_with_rom(slot, card, rom),
                "no PCI slot {slot}"
            );
            println!("pcicard: slot {slot}: {name} (ROM: {with} bytes)");
        }
    }
    // CARDDISK="slot:id=image;...": sparse disk images on the SCSI cards,
    // used in place.
    if let Ok(list) = std::env::var("CARDDISK") {
        for item in list.split(';') {
            let (at, path) = item.split_once('=').expect("slot:id=image");
            let (slot, id) = at.split_once(':').expect("slot:id");
            let img = mac_core::sparse::SparseImage::open(std::path::Path::new(path))
                .expect("sparse image");
            let scsi = m.pci_card(slot).and_then(|c| c.scsi());
            scsi.expect("a SCSI card").targets.attach_store(
                id.parse().expect("a SCSI ID"),
                mac_core::sparse::DiskStore::Sparse(img),
            );
        }
    }
    if let Ok(slot) = std::env::var("USBMOUSE") {
        let ohci = m
            .pci_card(&slot)
            .and_then(|c| c.ohci())
            .expect("a USB card");
        ohci.attach(0, ppc_g3::hid::HidDevice::mouse());
    }
    if std::env::var("NOVIDEO").is_ok() {
        m.bus.ati = None;
    }
    if std::env::var("ENGLOG").is_ok() {
        if let Some(a) = m.bus.ati.as_mut() {
            a.engine_log = Some(Vec::new());
        }
    }
}

/// RAMPOKE="804=ff,..." presets RAM bytes (hex address = hex value);
/// RAMFILL=xx fills all of RAM first (real DRAM does not power up as zeros).
fn memory(m: &mut BeigeG3) {
    if let Some(v) = std::env::var("RAMFILL")
        .ok()
        .and_then(|s| u8::from_str_radix(&s, 16).ok())
    {
        m.bus.ram.fill(v);
    }
    if let Ok(list) = std::env::var("RAMPOKE") {
        for tok in list.split(',') {
            if let Some((a, v)) = tok.split_once('=') {
                let a = usize::from_str_radix(a.trim(), 16).expect("address");
                m.bus.ram[a] = u8::from_str_radix(v.trim(), 16).expect("value");
            }
        }
    }
}

/// HD=image: a hard disk on ide0; CD=image: a disc in the CD-ROM drive on
/// ide1 (CD=none: an empty drive); ATALOG=n prints the last n accesses.
fn ata(m: &mut BeigeG3) {
    if let Ok(f) = std::env::var("HD") {
        // A sparse image is used in place (the run writes to the file).
        // HDNEW=MB: a blank sparse image, made if the file is not there.
        if let (Ok(mb), false) = (std::env::var("HDNEW"), std::path::Path::new(&f).exists()) {
            let size = mb.parse::<u64>().expect("megabytes") << 20;
            mac_core::sparse::SparseImage::create(std::path::Path::new(&f), size)
                .expect("a blank disk image");
        }
        // HDCELL=2: on the Blue and White G3's Ultra ATA controller.
        let cell = std::env::var("HDCELL")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        match mac_core::sparse::SparseImage::open(std::path::Path::new(&f)) {
            Ok(image) => m.bus.attach_sparse_disk(cell, 0, image),
            Err(_) => m
                .bus
                .attach_disk(cell, 0, std::fs::read(f).expect("HD image")),
        }
    }
    // HD2=image: a second ATA disk, the slave on the first cell
    // (HD2CELL/HD2UNIT move it).
    if let Ok(f) = std::env::var("HD2") {
        let num = |k: &str, d: usize| {
            std::env::var(k)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(d)
        };
        let (cell, unit) = (num("HD2CELL", 0), num("HD2UNIT", 1));
        match mac_core::sparse::SparseImage::open(std::path::Path::new(&f)) {
            Ok(image) => m.bus.attach_sparse_disk(cell, unit, image),
            Err(_) => m
                .bus
                .attach_disk(cell, unit, std::fs::read(f).expect("HD2 image")),
        }
    }
    if let Ok(f) = std::env::var("CD") {
        let disc = (f != "none").then(|| std::fs::read(&f).expect("CD image"));
        // CDCELL=0 puts the drive on ide0 instead (CDUNIT=1: as the slave).
        let cell = std::env::var("CDCELL")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let unit = std::env::var("CDUNIT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        m.bus.attach_cdrom(cell, unit, disc);
    }
}
