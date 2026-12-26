//! Run a Beige G3 ROM and report where it is: `cargo run --release -p ppc-g3 --example g3 -- ROM [Minstr]`.
//!
//! Console: `KEYS=of` holds Command-Option-O-F (stop in Open Firmware),
//! `SCREEN=1` prints the text on the ATI screen, `PPM=file` writes the
//! picture (`SLOTPPM=file`: that of a display card in a PCI slot),
//! `NOVIDEO=1` removes the video chip (the firmware then uses the
//! serial port), `SERIAL_OF=1` selects the serial console through NVRAM
//! (`input-device`/`output-device` = `ttya`, `auto-boot?` = false),
//! `SETENV="name=value;..."` sets other Open Firmware variables,
//! `SEND="dev / ls\r"` types lines on the serial console once the prompt is
//! there and prints the answers (`SENDRUN` = million instructions allowed per
//! line), `TYPE="ttya io\r"` types on the ADB keyboard (`TYPERUN`).
//!
//! Diagnostics: `TRACE=n` last n PCs, `BREAK=pc` (+`DUMPREG`, `DUMPOFF`),
//! `WATCHR=reg:min`, `WATCHW=lo-hi`, `FINDIO`, `FINDGRACKLE`, `EXCHIST`,
//! `PCHIST`, `IOCOUNT` (+`IOTOP`), `IOLOG`, `PCILOG` (configuration cycles), `IRQLOG`,
//! `PCIDUMMY=dev,...` (functions with nothing behind them, for probing),
//! `PCICARD=slot:card,...` and `USBMOUSE=slot` (PCI cards, see below),
//! `ATILOG` (first access to each video register), `VIALOG`, `CUDA`,
//! `CUDATRACE`, `GRACKLE`, `NVRAM=lo-hi`, `DUMPRAM=file` (for
//! `scripts/disppc_ram.py` and `scripts/ofsym.py`), `REGS`, `RAM_MB`.
//!
//! Mac OS: `CD=image` (with `HD`, `CDCELL`, `CDUNIT`, `ATALOG`), `MIPS=n`
//! (instructions per guest second, default 266), `MOUSE="dx,dy;c;.."`
//! (+`MOUSERUN`) moves and clicks the ADB mouse after the run. The 68k code
//! the nanokernel's emulator runs (its program counter is r24, a little
//! ahead of the instruction): `M68KHIST=skipM` (busiest 16-byte buckets),
//! `M68KBREAK=addr` (+`M68KN`, `M68KTRAIL`, `M68KRING`, `M68KPEEK`, `M68KDUMP=n` for the memory at
//! An, `M68KFIND=hexbytes` + `M68KFINDLEN` to trail only the jumps inside
//! code found in RAM by its first bytes, `PPCTRAIL=n` for the native code
//! the next n instructions reach, `DUMPRAM`), `ATABREAK=op` (stop at an
//! ATAPI packet), `RAMPOKE`, `RAMFILL`. `SYSREG=hex` sets the board's system
//! register. Sound: the last lines report the codec, `WAV=file` writes
//! what was played. `PPCFIND=file` follows native code fragments loaded
//! from a disc (see the option's comment).
//!
//! Faults, interrupts and the kernel (each described at its option):
//! `FAULTS=skipM` (+`FAULTSTOP`, `FAULTPEEK`, `FAULTAT`, `FAULTTRAIL`,
//! `NOTLB`), `FAULTLOG=n`, `EXCLOG=from-to` (+`EXCALL`), `STALL=skipM`,
//! `STOPAT=n,..`, `BREAKSKIP`/`BREAKREG` with `BREAK`, `WATCHSKIP`/
//! `WATCHMAX` with `WATCHW`, `PEEK="ea:words"`. The drawing engine:
//! `ENGLOG=n`. `ACT` also takes `kd:`/`ku:` (hold and release a key),
//! `bp:pc,reg,value`, `t:frames`, `cd:image` (another disc in the drive at
//! `CDCELL=0`), `pk` (the ATAPI packets with `ATALOG`,
//! the DBDMA channels, their programs and the CMD646), `pcs:n` (where the
//! processor is, sampled) and `tr:Minstr,pc,..` (what r3 points to at
//! those addresses). `STARTUP=hex` sets the Beige G3's start-up disk
//! record, `CARDDISK="slot:id=image;.."` puts sparse disks on a SCSI card,
//! `HDNEW=MB` makes `HD` as a blank sparse disk. `HD` takes a sparse image (used in
//! place: work on a copy).

mod act;
mod devices;
mod exceptions;
mod m68k;
mod ppcfind;
mod probes;
mod report;
mod setup;

use ppc_g3::BeigeG3;

fn main() {
    let mut a = std::env::args().skip(1);
    let rom = a.next().expect("ROM path");
    let m_instr: u64 = a.next().and_then(|s| s.parse().ok()).unwrap_or(100);
    let (mut m, nvram_file) = setup::machine(&rom);
    // The diagnostics that run the machine their own way and end the
    // program, in the order they are looked for.
    if exceptions::run(&mut m, m_instr)
        || m68k::breakpoint(&mut m, m_instr)
        || ppcfind::run(&mut m, m_instr)
        || m68k::histogram(&mut m)
        || probes::run(&mut m, m_instr)
    {
        return;
    }
    let ring = run(&mut m, m_instr);
    report::after_run(&mut m);
    act::mouse(&mut m);
    act::load_state(&mut m);
    act::start_logs(&mut m);
    act::act(&mut m);
    report::engine_and_faults(&m);
    report::callers(&mut m);
    report::vdump(&mut m);
    report::peek(&mut m);
    devices::sound(&m);
    devices::wav(&mut m);
    devices::mesh(&mut m);
    devices::end_files(&m);
    devices::video_and_network(&m);
    devices::slot_picture(&mut m);
    devices::controllers(&m);
    if !ring.is_empty() {
        println!("last pcs: {:x?}", ring);
    }
    if let Some(f) = &nvram_file {
        std::fs::write(f, m.nvram_image()).expect("write the NVRAM image");
    }
    // HDSAVE=1 writes a changed hard disk image back to its file.
    if std::env::var("HDSAVE").is_ok() {
        if let (Ok(f), Some(d)) = (std::env::var("HD"), m.bus.ata[0].drives[0].as_ref()) {
            if let (true, Some(image)) = (d.dirty, d.image.as_ref()) {
                std::fs::write(f, image).expect("write the disk image");
            }
        }
    }
}

/// The run itself: the instructions asked for (`TRACE=n` keeps the last n
/// program counters, which are returned), then `TYPE` and `SEND`.
fn run(m: &mut BeigeG3, m_instr: u64) -> Vec<u32> {
    let trace: usize = std::env::var("TRACE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut ring: Vec<u32> = Vec::new();
    let total = m_instr * 1_000_000;
    let mut done = 0;
    while done < total {
        if trace > 0 && total - done <= 4096 {
            ring.push(m.cpu.pc);
            if ring.len() > trace {
                ring.remove(0);
            }
            m.run(1);
            done += 1;
        } else {
            let n = 4096.min(total - done);
            m.run(n);
            done += n;
        }
    }
    if let Ok(t) = std::env::var("TYPE") {
        // TYPE=text: after the run so far, type it on the ADB keyboard and run on.
        m.release_keys(&ppc_g3::ADB_OPEN_FIRMWARE);
        m.type_text(&t.replace("\\r", "\r"));
        m.run(
            std::env::var("TYPERUN")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(m_instr.min(200))
                * 1_000_000,
        );
    }
    if let Ok(t) = std::env::var("SEND") {
        // SEND=text: type it on the serial console (\r for Return) and run
        // SENDRUN million instructions more.
        // Each line is sent once the prompt has come back.
        if !m.run_until_console(0, "0 > ", 400_000_000) {
            println!("(no Open Firmware prompt on the serial console)");
        }
        // Show the output from the start of the prompt line.
        let from = m
            .bus
            .console
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |i| i + 1);
        let per_line = std::env::var("SENDRUN")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(400)
            * 1_000_000;
        for line in t.replace("\\r", "\r").split_inclusive('\r') {
            let at = m.bus.console.len();
            m.serial_send(line);
            m.run_until_console(at, " ok\r\n", per_line);
            m.run(2_000_000);
        }
        println!(
            "--- serial output ---\n{}\n---",
            ppc_g3::plain_text(&m.bus.console[from..])
        );
    }
    ring
}

/// `DUMPRAM=file`: write RAM to the file.
fn dump_ram(m: &BeigeG3) {
    if let Ok(path) = std::env::var("DUMPRAM") {
        std::fs::write(&path, &m.bus.ram).expect("write the RAM dump");
    }
}
