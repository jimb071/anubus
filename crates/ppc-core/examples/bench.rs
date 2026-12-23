//! Interpreter speed on a plain RAM bus: `cargo run --release -p ppc-core
//! --example bench [Minstr]`. Runs a loop shaped like the Mac OS ROM's 68k
//! emulator (halfword loads with update, rotates and inserts, a computed
//! branch through CTR, conditional branches) and prints million
//! instructions a second with the instruction cache off and on.

use ppc_core::{Bus, Cpu};

struct Ram(Vec<u8>);

impl Bus for Ram {
    fn read8(&mut self, pa: u32) -> u8 {
        self.0.get(pa as usize).copied().unwrap_or(0xFF)
    }
    fn write8(&mut self, pa: u32, v: u8) {
        if let Some(b) = self.0.get_mut(pa as usize) {
            *b = v;
        }
    }
    fn read32(&mut self, pa: u32) -> u32 {
        let i = pa as usize;
        match self.0.get(i..i + 4) {
            Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            None => 0xFFFF_FFFF,
        }
    }
    fn write32(&mut self, pa: u32, v: u32) {
        let i = pa as usize;
        if let Some(b) = self.0.get_mut(i..i + 4) {
            b.copy_from_slice(&v.to_be_bytes());
        }
    }
}

/// The loop at 0x1000 (real mode, external interrupts off).
fn program() -> Vec<u32> {
    vec![
        0x3860_0000, // li r3,0          (counter)
        0x3C80_0002, // lis r4,2         (r4 = 0x20000: "68k code" stream)
        0x3CA0_0001, // lis r5,1         (r5 = 0x10000: dispatch table)
        // loop (0x100C):
        0xA4C4_0002, // lhzu r6,2(r4)    (next "opcode")
        0x54C7_2EB4, // rlwinm r7,r6,5,26,26
        0x50C7_442E, // rlwimi r7,r6,8,16,23
        0x7D05_382E, // lwzx r8,r5,r7
        0x7D09_03A6, // mtctr r8
        0x4E80_0420, // bctr             (to 0x1028)
        0x6000_0000, // nop
        // handler (0x1028):
        0x3863_0001, // addi r3,r3,1
        0x7C03_2000, // cmpw r3,r4
        0x9061_0100, // stw r3,256(r1)
        0x5463_043E, // rlwinm r3,r3,0,16,31
        0x2C03_7FFF, // cmpwi r3,0x7FFF
        0x4180_0008, // blt +8
        0x3880_0000, // li r4,0 -> lis r4,2 below keeps it in range
        0x3C80_0002, // lis r4,2
        0x4BFF_FFC4, // b loop (0x100C)
    ]
}

fn main() {
    let millions: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    let mut ram = Ram(vec![0; 1 << 20]);
    for (k, w) in program().iter().enumerate() {
        let a = 0x1000 + 4 * k;
        ram.0[a..a + 4].copy_from_slice(&w.to_be_bytes());
    }
    // Dispatch table: every entry points at the handler.
    for k in 0..0x4000 {
        let a = 0x10000 + 4 * k;
        ram.0[a..a + 4].copy_from_slice(&0x1028u32.to_be_bytes());
    }
    for (cache, mmu) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut cpu = Cpu::new();
        cpu.msr = 0;
        if mmu {
            // Translation on through BAT0 (256 MB at 0, supervisor, read
            // and write), as the Mac OS runs.
            let bat = [0x0000_1FFE, 0x0000_0002];
            cpu.ibat[0] = bat;
            cpu.dbat[0] = bat;
            cpu.msr = 0x30;
        }
        cpu.pc = 0x1000;
        cpu.gpr[1] = 0x8000;
        if cache {
            cpu.set_code_memory(1 << 20, 0, 0);
        }
        let t = std::time::Instant::now();
        cpu.run(&mut ram, millions * 1_000_000);
        let s = t.elapsed().as_secs_f64();
        println!(
            "translation {}, instruction cache {}: {:.1} MIPS (pc {:08x}) cache {:?} tlb misses {}",
            if mmu { "on " } else { "off" },
            if cache { "on " } else { "off" },
            millions as f64 / s,
            cpu.pc,
            cpu.icache_stats(),
            cpu.tlb_misses
        );
    }
}
