//! Drive the guest with scripted clicks. env: FLOPPY (boot floppy), ACTIONS: `;`-separated steps: `c:X,Y` click, `d:X,Y` double-click,
//! `w:N` wait N frames, `s:name` screenshot to `target/hs_<name>.png`,
//! `t:text` type text, `r` press Return.
use mac_classic::{Mac68k, Model};
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;

fn raw_mouse(m: &mut Mac68k) -> (i16, i16) {
    (m.bus.read16(0x82C) as i16, m.bus.read16(0x82E) as i16)
}

fn run(m: &mut Mac68k, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

fn point(m: &mut Mac68k, x: i32, y: i32) {
    for _ in 0..100 {
        let (v, h) = raw_mouse(m);
        let (dx, dy) = (x - i32::from(h), y - i32::from(v));
        if dx.abs() <= 2 && dy.abs() <= 2 {
            break;
        }
        m.mouse_move(
            (dx / 2).clamp(-20, 20) as i16,
            (dy / 2).clamp(-20, 20) as i16,
        );
        run(m, 5);
    }
    run(m, 10);
}

fn click(m: &mut Mac68k) {
    m.mouse_button(true);
    run(m, 6);
    m.mouse_button(false);
    run(m, 10);
}

fn shot(m: &Mac68k, name: &str) {
    std::fs::write(
        format!("target/dr_{name}.png"),
        framebuffer_png(&m.framebuffer()),
    )
    .unwrap();
}

/// ADB key codes for the characters used when naming a disk.
fn key_for(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        'a' => 0x00,
        's' => 0x01,
        'd' => 0x02,
        'f' => 0x03,
        'h' => 0x04,
        'g' => 0x05,
        'z' => 0x06,
        'x' => 0x07,
        'c' => 0x08,
        'v' => 0x09,
        'b' => 0x0B,
        'q' => 0x0C,
        'w' => 0x0D,
        'e' => 0x0E,
        'r' => 0x0F,
        'y' => 0x10,
        't' => 0x11,
        'o' => 0x1F,
        'u' => 0x20,
        'i' => 0x22,
        'p' => 0x23,
        'l' => 0x25,
        'j' => 0x26,
        'k' => 0x28,
        'n' => 0x2D,
        'm' => 0x2E,
        ' ' => 0x31,
        _ => return None,
    })
}

fn main() {
    let rom = std::fs::read(format!(
        "{}/../../roms/MacClassic_A49F9914.rom",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let floppy = std::fs::read(std::env::var("FLOPPY").expect("FLOPPY=path")).unwrap();
    let mut m = Mac68k::new(Model::Classic, rom, 4 << 20);
    m.connect_external_drive();
    assert!(m.mount_floppy(floppy, false));
    let mut n = 0;
    while !m.finder_running() || n < 300 {
        m.step_frame();
        n += 1;
        assert!(n < 9000, "no finder");
    }
    run(&mut m, 300);
    shot(&m, "boot");
    let mut printed: Vec<u8> = Vec::new();
    let actions = std::env::var("ACTIONS").unwrap_or_default();
    for a in actions.split(';').filter(|a| !a.is_empty()) {
        let (op, arg) = a.split_once(':').unwrap_or((a, ""));
        let xy = |arg: &str| -> (i32, i32) {
            let (x, y) = arg.split_once(',').unwrap();
            (x.parse().unwrap(), y.parse().unwrap())
        };
        match op {
            "c" => {
                let (x, y) = xy(arg);
                point(&mut m, x, y);
                click(&mut m);
            }
            "d" => {
                let (x, y) = xy(arg);
                point(&mut m, x, y);
                click(&mut m);
                run(&mut m, 4);
                click(&mut m);
            }
            "w" => {
                for _ in 0..arg.parse::<u32>().unwrap() {
                    m.step_frame();
                    printed.extend(m.bus.scc.take_tx_bytes(1));
                    printed.extend(m.bus.scc.take_tx_bytes(0));
                    m.bus.scc.set_cts(1, true);
                }
            }
            "down" => {
                let (x, y) = xy(arg);
                point(&mut m, x, y);
                m.mouse_button(true);
                run(&mut m, 12);
            }
            "mv" => {
                let (x, y) = xy(arg);
                point(&mut m, x, y);
                run(&mut m, 8);
            }
            "up" => {
                m.mouse_button(false);
                run(&mut m, 20);
            }
            "s" => shot(&m, arg),
            "r" => {
                m.key_event(0x24, true);
                run(&mut m, 4);
                m.key_event(0x24, false);
                run(&mut m, 10);
            }
            "k" => {
                // k:CODE tap an ADB key, k:37+0F command-R style chords
                let codes: Vec<u8> = arg
                    .split('+')
                    .map(|c| u8::from_str_radix(c, 16).unwrap())
                    .collect();
                for &c in &codes {
                    m.key_event(c, true);
                    run(&mut m, 3);
                }
                for &c in codes.iter().rev() {
                    m.key_event(c, false);
                    run(&mut m, 3);
                }
                run(&mut m, 10);
            }
            "t" => {
                for ch in arg.chars() {
                    if let Some(k) = key_for(ch) {
                        m.key_event(k, true);
                        run(&mut m, 3);
                        m.key_event(k, false);
                        run(&mut m, 3);
                    }
                }
            }
            _ => panic!("unknown action {a}"),
        }
    }
    println!("printer-port bytes: {}", printed.len());
    if !printed.is_empty() {
        let _ = std::fs::write("target/drive_print.imagewriter", &printed);
        println!("first bytes: {:02X?}", &printed[..printed.len().min(48)]);
    }
    println!(
        "scc: bytes_sent {:?} frames_sent {:?} irq={}",
        m.bus.scc.bytes_sent,
        m.bus.scc.frames_sent,
        m.bus.scc.irq()
    );
}
