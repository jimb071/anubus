//! Print the first N executed instructions (pc, opcode) and bus faults.
use mac_classic::Mac68k;
use mac_cpu_68k::Bus;

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    let skip: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, 0x40_0000);
    let mut left_loop = false;
    for i in 0..skip + n {
        if i < skip && !left_loop {
            // fast-forward: run until pc leaves the checksum loop
            m.step();
            if m.cpu.pc == 0x4026E2 {
                left_loop = true;
            }
            continue;
        }
        let pc = m.cpu.pc;
        let op = m.bus.read16(pc);
        let before = m.bus.bus_errors;
        let c = m.step();
        if i >= skip {
            println!(
                "{i:6} {pc:06X}: {op:04X} d0={:08X} d1={:08X} a0={:08X} a1={:08X} a7={:08X} sr={:04X} d5={:08X} d6={:08X} d7={:08X} a6={:08X} {c}{}",
                m.cpu.d[0], m.cpu.d[1], m.cpu.a[0], m.cpu.a[1], m.cpu.a[7], m.cpu.sr(), m.cpu.d[5], m.cpu.d[6], m.cpu.d[7], m.cpu.a[6],
                if m.bus.bus_errors != before { " BUSERR" } else { "" }
            );
        }
    }
    println!("faults: {:06X?}", m.bus.fault_log);
}
