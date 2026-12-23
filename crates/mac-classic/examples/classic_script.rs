//! Drive a 4 MB Classic from a script, to look into what a program does to
//! the screen. The disk images are read into memory: no file is written
//! but those the script names.
//!
//! env: `SCRIPT` (the script), `OUTDIR` (pictures and states go here),
//! `HDA` (SCSI disk 0), `FD1` (internal drive: the boot disk without `HDA`,
//! otherwise inserted at the Finder), `FD2` (external drive, at the Finder).
//!
//! One command per line (numbers decimal, addresses and key codes hex):
//!
//! ```text
//! run N               N frames
//! shot NAME           OUTDIR/NAME.png
//! save NAME           OUTDIR/NAME.state; `load NAME` brings it back
//! pos X Y             put the pointer there
//! click X Y           also `dclick X Y`
//! down / up           the mouse button
//! key CODE N          an ADB key held for N frames; `kdown CODE`, `kup CODE`
//! info                frame, PC, VIA port A, ScrnBase, MemTop, BufPtr
//! wins                the current layer's windows
//! rgn ADDR            the visible region of the port at ADDR
//! watch X Y N         for N frames, who changes the screen byte at (X, Y)
//! watch mem ADDR N    the same for a byte of memory
//! traps N             for N frames, Window Manager traps called from RAM
//! ```
use mac_classic::{Mac68k, CYCLES_PER_FRAME};
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;

/// The running application's name (`CurApName`).
fn app(m: &mut Mac68k) -> String {
    (0..m.bus.read8(0x910).min(31))
        .map(|i| m.bus.read8(0x911 + u32::from(i)) as char)
        .collect()
}

/// A region's bounding box (top, left, bottom, right) and size.
fn region(m: &mut Mac68k, handle: u32) -> ([i16; 4], u16) {
    let p = m.bus.read32(handle) & 0xFF_FFFF;
    (
        [2u32, 4, 6, 8].map(|o| m.bus.read16(p + o) as i16),
        m.bus.read16(p),
    )
}

/// Put the pointer at (x, y): the mouse globals, as the cursor task reads them.
fn pos(m: &mut Mac68k, x: u16, y: u16) {
    for a in [0x828u32, 0x82C] {
        m.bus.write16(a, y);
        m.bus.write16(a + 2, x);
    }
    m.bus.write8(0x8CE, 0xFF);
}

fn run(m: &mut Mac68k, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// Run `frames` frames an instruction at a time, calling `each` with the
/// address of the instruction just run.
fn trace(m: &mut Mac68k, frames: u32, mut each: impl FnMut(&mut Mac68k, u32)) {
    for _ in 0..frames {
        let mut done = 0;
        while done < CYCLES_PER_FRAME {
            let pc = m.cpu.pc;
            done += m.step();
            each(m, pc);
        }
        m.vblank();
    }
}

fn main() {
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacClassic_A49F9914.rom"
    ))
    .expect("roms/MacClassic_A49F9914.rom");
    let var = |k: &str| std::env::var(k).ok();
    let out = var("OUTDIR").expect("OUTDIR");
    let mut m = Mac68k::new_classic(rom, 4096 * 1024);
    let hda = var("HDA");
    if let Some(p) = &hda {
        m.attach_scsi_disk(0, std::fs::read(p).expect("HDA"));
    }
    if let Some(p) = var("FD1") {
        let disk = std::fs::read(p).expect("FD1");
        if hda.is_some() {
            assert!(m.queue_floppy(1, disk));
        } else {
            m.mount_floppy(disk, true);
        }
    }
    if let Some(p) = var("FD2") {
        assert!(m.queue_floppy2(std::fs::read(p).expect("FD2")));
    }
    let script = std::fs::read_to_string(var("SCRIPT").expect("SCRIPT")).expect("the script");
    for line in script.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let n = |i: usize| w[i].parse::<u32>().expect("a number");
        let hex = |i: usize| u32::from_str_radix(w[i], 16).expect("a hex number");
        match w.first().copied() {
            Some("run") => run(&mut m, n(1)),
            Some("shot") => {
                let png = framebuffer_png(&m.framebuffer());
                std::fs::write(format!("{out}/{}.png", w[1]), png).expect("the picture");
            }
            Some("save") => {
                std::fs::write(format!("{out}/{}.state", w[1]), m.save_state()).expect("the state");
            }
            Some("load") => {
                let state = std::fs::read(format!("{out}/{}.state", w[1])).expect("the state");
                m.load_state(&state).expect("the state loads");
            }
            Some("pos") => pos(&mut m, n(1) as u16, n(2) as u16),
            Some(c @ ("click" | "dclick")) => {
                pos(&mut m, n(1) as u16, n(2) as u16);
                run(&mut m, 3);
                for _ in 0..if c == "dclick" { 2 } else { 1 } {
                    m.mouse_button(true);
                    run(&mut m, 4);
                    m.mouse_button(false);
                    run(&mut m, 4);
                }
            }
            Some("down") => m.mouse_button(true),
            Some("up") => m.mouse_button(false),
            Some("kdown") => m.key_event(hex(1) as u8, true),
            Some("kup") => m.key_event(hex(1) as u8, false),
            Some("key") => {
                m.key_event(hex(1) as u8, true);
                run(&mut m, n(2));
                m.key_event(hex(1) as u8, false);
                run(&mut m, 4);
            }
            Some("info") => {
                let (name, frame) = (app(&mut m), m.frames);
                println!(
                    "frame {frame} pc={:06X} pa={:02X} ScrnBase={:06X} MemTop={:06X} BufPtr={:06X} app={name:?}",
                    m.cpu.pc,
                    m.bus.via.pa_pins(),
                    m.bus.read32(0x824),
                    m.bus.read32(0x108),
                    m.bus.read32(0x10C),
                );
            }
            Some("wins") => {
                let mut win = m.bus.read32(0x9D6);
                println!("WindowList={win:06X} app={:?}", app(&mut m));
                while win != 0 && win < 0x40_0000 {
                    let (struc, vis) = (m.bus.read32(win + 0x72), m.bus.read32(win + 0x18));
                    println!(
                        "  window {win:06X} kind={} visible={} structure={:?} visRgn={:?}",
                        m.bus.read16(win + 0x6C) as i16,
                        m.bus.read8(win + 0x6E),
                        region(&mut m, struc).0,
                        region(&mut m, vis).0,
                    );
                    win = m.bus.read32(win + 0x90);
                }
            }
            Some("rgn") => {
                let vis = m.bus.read32(hex(1) + 0x18);
                let (bbox, size) = region(&mut m, vis);
                println!("port {:06X}: visRgn {bbox:?}, {size} bytes", hex(1));
            }
            Some("watch") => {
                let (addr, frames) = if w[1] == "mem" {
                    (hex(2), n(3))
                } else {
                    (m.bus.read32(0x824) + n(2) * 64 + n(1) / 8, n(3))
                };
                let mut last = m.bus.read8(addr);
                trace(&mut m, frames, |m, pc| {
                    let v = m.bus.read8(addr);
                    if v != last {
                        let (name, frame) = (app(m), m.frames);
                        println!(
                            "frame {frame} pc={pc:06X} {addr:06X}: {last:02X} -> {v:02X} app={name:?}"
                        );
                        last = v;
                    }
                });
            }
            Some("traps") => {
                let mut last = 0;
                trace(&mut m, n(1), |m, pc| {
                    let op = m.bus.read16(pc);
                    if pc < 0x40_0000 && (0xA900..0xA930).contains(&op) && op != last {
                        last = op;
                        // (The trap has run: its arguments are no longer on the stack.)
                        let (name, frame) = (app(m), m.frames);
                        println!("frame {frame} pc={pc:06X} {op:04X} app={name:?}");
                    }
                });
            }
            Some(other) => panic!("unknown command {other:?}"),
            None => {}
        }
    }
}
