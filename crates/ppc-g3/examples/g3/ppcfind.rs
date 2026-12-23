//! `PPCFIND`: follow native code fragments loaded into RAM from a disc.

use ppc_g3::BeigeG3;

/// PPCFIND=file: follow native code loaded into RAM (code fragments
/// from a disc). Each line of the file is `name hexbytes length`: the
/// fragment's first bytes (found at a 4-byte boundary; logical =
/// physical is assumed; every copy in RAM counts) and its code length
/// in hex. After `PPCFINDFROM` million instructions the next
/// `PPCFINDRUN` million are stepped: every entry into a fragment from
/// outside is printed as `name+offset(r3,r4,r5)` and every return to it
/// as `name<offset=r3`. `PPCFINDCOARSE=1` only reports when each
/// fragment first appears (checked every 20 M instructions).
pub fn run(m: &mut BeigeG3, m_instr: u64) -> bool {
    if let Ok(file) = std::env::var("PPCFIND") {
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
        let env_n = |k: &str, d: u64| {
            std::env::var(k)
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(d)
        };
        // Every copy of every fragment in RAM: (base, length, fragment).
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
            while n < m_instr * 1_000_000 && seen.iter().any(|s| !s) {
                for (base, _, k) in scan(&m.bus.ram) {
                    if !std::mem::replace(&mut seen[k], true) {
                        println!("{} at {base:08x} after {n} instructions", frags[k].0);
                    }
                }
                m.run(20_000_000);
                n += 20_000_000;
            }
            return true;
        }
        // With LOADSTATE: start from that state, then PPCFINDACT steps
        // (`m:x,y` point, `d` press, `u` release, `w:frames`) before the
        // trace, so a guest action can be followed.
        if let Ok(path) = std::env::var("LOADSTATE") {
            let mips = m.bus.mips;
            let data = std::fs::read(&path).expect("read the state");
            m.load_state(&data).expect("load the state");
            m.bus.mips = mips;
        }
        if let Ok(script) = std::env::var("PPCFINDACT") {
            for step in script.split(';') {
                let (op, arg) = step.split_once(':').unwrap_or((step, ""));
                match op {
                    "m" => {
                        let (x, y) = arg.split_once(',').expect("x,y");
                        m.point_at(x.parse().unwrap(), y.parse().unwrap(), 1200);
                    }
                    "d" => m.mouse_button(true),
                    "u" => m.mouse_button(false),
                    "w" => {
                        for _ in 0..arg.parse::<u32>().unwrap() {
                            m.step_frame();
                        }
                    }
                    _ => println!("PPCFINDACT: unknown step {step:?}"),
                }
            }
        }
        m.run(env_n("PPCFINDFROM", 0) * 1_000_000);
        let mut bases = scan(&m.bus.ram);
        let mut was: Option<usize> = None;
        let mut last = 0u32;
        let quiet = std::env::var("PPCFINDQUIET").is_ok();
        for n in 0..env_n("PPCFINDRUN", 50) * 1_000_000 {
            if n % 200_000 == 0 {
                bases = scan(&m.bus.ram);
            }
            let pc = m.cpu.pc;
            let now = if pc < 0x4000_0000 {
                bases
                    .iter()
                    .find(|(b, len, _)| pc >= *b && pc < b + len)
                    .map(|(b, _, k)| (*k, pc - b))
            } else {
                None
            };
            if let Some((k, off)) = now {
                let g = &m.cpu.gpr;
                if was != Some(k) {
                    // From outside: a call in (the link register points
                    // outside) or a return from a call out.
                    let lr = m.cpu.lr;
                    let call = !bases
                        .iter()
                        .any(|(b, len, kk)| *kk == k && lr >= *b && lr < b + len)
                        || lr != pc;
                    if call && lr != pc {
                        println!(
                            "{}+{off:x}({:x},{:x},{:x}) lr={lr:x} n={n}",
                            frags[k].0, g[3], g[4], g[5]
                        );
                    } else if !quiet {
                        println!("  {}<{off:x}={:x}", frags[k].0, g[3]);
                    }
                } else if pc != last.wrapping_add(4) && std::env::var("PPCFINDJUMPS").is_ok() {
                    println!("    {off:x}");
                }
            }
            was = now.map(|(k, _)| k);
            last = pc;
            m.run(1);
        }
        crate::dump_ram(m);
        return true;
    }
    false
}
