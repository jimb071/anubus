//! The JIT against the interpreter: random blocks run both ways must leave
//! the processor and memory exactly alike.

use crate::{msr, Bus, Cpu};

/// RAM with its plain view (so compiled loads and stores reach it inline);
/// outside it, reads answer `FF` and writes are dropped.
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
    fn ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.0)
    }
}

const CODE: u32 = 0x4000;
const RAM: usize = 0x1_0000;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as u32
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.next() as usize % from.len()]
    }
}

/// A random instruction: mostly the pre-decoded operations (the ones the
/// JIT emits inline), some others (the interpreter runs those inside the
/// block), loads and stores with bases in RAM.
fn instruction(r: &mut Rng) -> u32 {
    let primaries = [
        7, 8, 10, 11, 12, 13, 14, 15, 20, 21, 23, 24, 25, 26, 27, 28, 29, 31, 32, 33, 34, 35, 36,
        37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 59, 59, 63, 63,
        63,
    ];
    let xo31 = [
        0, 32, 266, 778, 10, 522, 138, 650, 40, 552, 8, 520, 136, 648, 104, 616, 235, 747, 28, 60,
        124, 316, 444, 24, 536, 824, 26, 922, 954, 23, 151, 87, 279, 144, 19, 467, 339, 75, 11,
        459, 491, 284, 476, 412, 792, 215, 247, 407, 439, 55, 119, 183, 311, 343, 375, 534, 662,
        790, 918, 371, 371, 1014, 1014, 54, 86, 246, 278, 758, 982, 598, 854, 83, 339, 467, 535,
        567, 599, 631, 663, 695, 727, 759, 983, 146, 146, 146, 200, 202, 232, 234, 712, 714, 744,
        746, 523, 587, 971, 1003, 792, 792, 6, 38, 103, 103, 359, 231, 231, 487, 342, 7, 135, 167,
        199, 20, 150, 150,
    ];
    if r.next().is_multiple_of(16) {
        // A condition register logical operation.
        let xo = r.pick(&[33u32, 129, 193, 225, 257, 289, 417, 449]);
        return 19 << 26 | (r.next() & 0x03FF_F800) | xo << 1;
    }
    if r.next().is_multiple_of(6) {
        // AltiVec: the operations compiled inline, a few that saturate or
        // record (the interpreter's), and now and then anything.
        let vx = [
            0u32, 64, 128, 1024, 1088, 1152, 2, 514, 322, 834, 1026, 1090, 1028, 1092, 1156, 1220,
            1284, 12, 268, 76, 332, 140, 396, 524, 588, 652, 780, 844, 908, 14, 78, 526, 654, 590,
            718, 10, 74, 6, 70, 134, 774, 838, 902, 512, 576, 1536, 142, 1030, 518, 198, 1540,
            1604, 454, 710, 388, 644, 900, 462, 1672, 1928, 398, 1608, 266, 330, 966, 1990, 1094,
            1158, 1798, 1862, 1926, 1222, 1478, 1734, 1540, 1604, 778, 842,
        ];
        let va = [34u32, 42, 43, 46, 47, 32, 44, 41, 41, 40];
        let w = 4 << 26 | (r.next() & 0x03FF_FFFF);
        return match r.next() % 8 {
            0 => w,
            1 | 2 => (w & !0x3F) | r.pick(&va),
            _ => (w & !0x7FF) | r.pick(&vx),
        };
    }
    let p = if r.next() & 1 == 0 {
        31
    } else {
        r.pick(&primaries)
    };
    let mut w = p << 26 | (r.next() & 0x03FF_FFFF);
    if p == 59 || p == 63 {
        // The floating-point operations: the A forms (the low five bits
        // of the extended opcode), the others of opcode 63, and now and
        // then whatever the random bits say (an illegal one, a record
        // form).
        let a_form = [18u32, 20, 21, 25, 28, 29, 30, 31, 23, 24, 26];
        let others = [
            0u32, 32, 12, 14, 15, 40, 72, 136, 264, 583, 711, 134, 38, 70, 64,
        ];
        if !r.next().is_multiple_of(16) {
            if p == 59 || r.next() & 1 == 0 {
                w = (w & !0x3E) | r.pick(&a_form) << 1;
            } else {
                w = (w & !0x7FE) | r.pick(&others) << 1;
            }
            if !r.next().is_multiple_of(8) {
                w &= !1;
            }
        }
    }
    if p == 31 {
        let xo = r.pick(&xo31);
        w = (w & !0x7FE) | xo << 1;
        if matches!(xo, 467 | 339 | 371) {
            // XER, LR, CTR; the registers compiled as plain reads and
            // writes; one the interpreter does (HID0); the time base.
            let n = if xo == 371 {
                r.pick(&[268u32, 269])
            } else {
                r.pick(&[1u32, 8, 9, 18, 19, 26, 27, 256, 272, 273, 274, 275, 1008])
            };
            w = (w & !0x001F_F800) | (n & 31) << 16 | (n >> 5) << 11;
        }
    }
    w
}

/// A branch to end a block: b, bc, bclr or bcctr, with random options.
fn branch(r: &mut Rng) -> u32 {
    match r.next() % 4 {
        0 => 18 << 26 | (r.next() & 0x0000_FFFC) | (r.next() & 1),
        1 => 16 << 26 | (r.next() & 0x03FF_FFFF & !2),
        2 => 19 << 26 | (r.next() & 0x03FF_F801) | 16 << 1,
        _ => 19 << 26 | (r.next() & 0x03FF_F801 & !(4 << 21)) | 528 << 1,
    }
}

fn state(c: &Cpu) -> impl PartialEq + std::fmt::Debug {
    (
        (c.gpr, c.fpr, c.cr, c.xer, c.lr, c.ctr, c.pc, c.msr),
        (c.srr0, c.srr1, c.dar, c.dsisr, c.tb, c.dec, c.instructions),
        (c.reservation, c.sprg, c.vrsave, c.hid0, c.fpscr),
        (c.vr, c.vscr),
    )
}

/// One random block run through both: (instructions in the block, its
/// last word).
fn one(r: &mut Rng, memory: &[u8], blocks: &mut u64) {
    use crate::CpuModel;
    let len = 1 + r.next() as usize % 24;
    let mut mem = memory.to_vec();
    let mut words = Vec::with_capacity(len);
    for k in 0..len {
        let w = if k + 1 == len && r.next() & 1 == 0 {
            branch(r)
        } else {
            instruction(r)
        };
        words.push(w);
        let a = CODE as usize + 4 * k;
        mem[a..a + 4].copy_from_slice(&w.to_be_bytes());
    }
    // A 7400 (with the vector unit) three times in four.
    let mut c = if r.next().is_multiple_of(4) {
        Cpu::new()
    } else {
        Cpu::with_model(CpuModel::Ppc7400)
    };
    // Vector registers: any bits, small integers, ordinary singles and
    // the awkward ones (denormals, infinities, not numbers).
    for v in c.vr.iter_mut() {
        let w: [u32; 4] = core::array::from_fn(|_| {
            let x = r.next();
            match r.next() % 6 {
                0 => x,
                1 => x & 0x1F1F_1F1F,
                2 => (x as i32 as f32 / 256.0).to_bits(),
                3 => ((x % 2000) as f32 - 1000.0).to_bits(),
                4 => r.pick(&[
                    0u32,
                    0x8000_0000,
                    0x7F80_0000,
                    0x0000_0001,
                    0x7FC0_0001,
                    0x3F80_0000,
                ]),
                _ => x & 0x00FF_00FF,
            }
        });
        *v = u128::from(w[0]) << 96
            | u128::from(w[1]) << 64
            | u128::from(w[2]) << 32
            | u128::from(w[3]);
    }
    if r.next() & 1 == 0 {
        c.vscr = 0;
    }
    for (k, g) in c.gpr.iter_mut().enumerate() {
        let v = r.next();
        *g = match k % 4 {
            0 => v,
            1 => v & 0xFFFF,
            2 => v & 0xFFFC,
            _ => (v & 0xFF) | (v & 0x8000_0000),
        };
    }
    // The values divisions and shifts turn on, in a few registers.
    for _ in 0..3 {
        let k = r.next() as usize % 32;
        c.gpr[k] = r.pick(&[0u32, u32::MAX, 0x8000_0000, 1, 31, 32, 33, 63]);
    }
    // Floating-point registers: any bits (often not a number, or tiny),
    // ordinary values of every size and sign, zeros, infinities, and the
    // edges of the 32-bit integers.
    for f in c.fpr.iter_mut() {
        let (x, y) = (r.next(), r.next());
        *f = match r.next() % 8 {
            0 => u64::from(x) << 32 | u64::from(y),
            1 => (f64::from(x as i32) / 65536.0).to_bits(),
            2 => (f64::from(x as i32) * f64::from(y % 1000)).to_bits(),
            3 => f64::from(f32::from_bits(x)).to_bits(),
            4 => r
                .pick(&[
                    0.0f64,
                    -0.0,
                    f64::INFINITY,
                    -f64::INFINITY,
                    1.0,
                    -1.0,
                    0.5,
                    1e300,
                    1e-300,
                ])
                .to_bits(),
            5 => r
                .pick(&[
                    2_147_483_647.5f64,
                    2_147_483_648.0,
                    -2_147_483_648.0,
                    -2_147_483_649.0,
                    0.5,
                    1.5,
                    2.5,
                    -0.5,
                ])
                .to_bits(),
            6 => u64::from(y) | u64::from(x & 0x800F_FFFF) << 32,
            _ => (f64::from(x) * 1e-3).to_bits(),
        };
    }
    c.fpscr = match r.next() % 3 {
        0 => 0,
        1 => r.next() & 3,
        _ => r.next(),
    };
    c.cr = r.next();
    c.xer = r.next() & 0xE000_007F;
    c.lr = if r.next() & 1 == 0 {
        CODE + 4 * (r.next() % 64)
    } else {
        r.next()
    };
    c.ctr = match r.next() & 3 {
        0 => 1,
        1 => 0,
        _ => r.next(),
    };
    // (A whole number of instructions a tick half the time, else a fraction.)
    c.tb_div = 1 + r.next() % 7;
    if r.next() & 1 == 0 {
        c.tb_step = 1 + r.next() % c.tb_div;
    }
    // The decrementer near zero, with interrupts on half the time: the
    // interrupt must be taken before the same instruction both ways.
    c.dec = r.next() % 64;
    // Real mode, translation on through BAT0 (identity, read and write,
    // supervisor or user), or user mode.
    let bat = [0x0000_1FFF, 0x0000_0002];
    c.ibat[0] = bat;
    c.dbat[0] = bat;
    c.msr = match r.next() % 4 {
        0 => 0,
        1 => msr::IR | msr::DR,
        2 => msr::IR | msr::DR | msr::PR,
        _ => msr::DR,
    } | if r.next() & 1 == 0 { msr::EE } else { 0 }
        | if !r.next().is_multiple_of(4) {
            msr::FP
        } else {
            0
        }
        | if !r.next().is_multiple_of(4) {
            msr::VEC
        } else {
            0
        };
    // Values an mtmsr may write without changing what a block is compiled
    // for: the MSR with some of EE, FP, RI, FE0 and FE1 the other way. (The
    // other registers' random values change the rest.)
    for k in [5, 9, 13, 21] {
        let flip = r.next() & (msr::EE | msr::FP | msr::RI | msr::FE0 | msr::FE1);
        c.gpr[k] = c.msr ^ flip;
    }
    // An interrupt waiting on the external line now and then: taken at
    // once with EE set, and by the instruction after an mtmsr that sets it.
    c.ext_irq = r.next().is_multiple_of(8);
    c.pc = CODE;
    c.set_code_memory(RAM as u32, 0, 0);
    let steps = len as u64 + u64::from(r.next() % 4);
    let (mut jit, mut int) = (c.clone(), c);
    jit.use_jit = true;
    jit.jit_warm = 0;
    int.use_jit = false;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    jit.run(&mut m1, steps);
    int.run(&mut m2, steps);
    let sj = state(&jit);
    let si = state(&int);
    assert!(
        sj == si && m1.0 == m2.0,
        "block {words:08X?} (msr {:08X}): jit {sj:?}\ninterpreter {si:?}\nmemory equal {}",
        jit.msr,
        m1.0 == m2.0
    );
    *blocks += jit.jit.0.as_ref().map_or(0, |j| j.entered);
}

#[test]
fn random_blocks_run_the_same_compiled_and_interpreted() {
    let mut r = Rng(0x2545_F491_4F6C_DD1D);
    let memory: Vec<u8> = (0..RAM).map(|_| r.next() as u8).collect();
    let mut entered = 0;
    for _ in 0..20_000 {
        one(&mut r, &memory, &mut entered);
    }
    assert!(entered > 10_000, "blocks entered: {entered}");
}

/// A value an instruction has just stored is still in a host register for
/// the next one, which then does not load it again (`Emitter::keep`,
/// `Emitter::eax`): blocks of integer instructions that all work on three
/// registers, so that nearly every one reads what the one before wrote,
/// run whole and in slices that end inside the block (the counted copy,
/// where nothing is carried over) exactly as the interpreter runs them.
#[test]
fn a_register_carried_from_one_instruction_to_the_next_is_the_stored_value() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let reg = |r: &mut Rng| 3 + r.next() % 3;
    let x31 = |d: u32, a: u32, b: u32, xo: u32, rc: u32| {
        31 << 26 | d << 21 | a << 16 | b << 11 | xo << 1 | rc
    };
    let one = |r: &mut Rng| {
        let (d, a, b) = (reg(r), reg(r), reg(r));
        let imm = r.next() & 0xFFFF;
        let rc = r.next() & 1;
        let oe = (r.next() & 1) << 10;
        match r.next() % 30 {
            0 => 14 << 26 | d << 21 | a << 16 | imm,
            1 => 15 << 26 | d << 21 | a << 16 | imm,
            2 => r.pick(&[24u32, 25, 26, 27, 28, 29]) << 26 | d << 21 | a << 16 | imm,
            3 => 7 << 26 | d << 21 | a << 16 | imm,
            4 => 8 << 26 | d << 21 | a << 16 | imm,
            5 => r.pick(&[12u32, 13]) << 26 | d << 21 | a << 16 | imm,
            6 => r.pick(&[10u32, 11]) << 26 | (r.next() % 8) << 23 | a << 16 | imm,
            7 => x31((r.next() % 8) << 2, a, b, r.pick(&[0, 32]), 0),
            8 => r.pick(&[20u32, 21, 23]) << 26 | d << 21 | a << 16 | (r.next() & 0xFFFE) | rc,
            9 => x31(d, a, b, r.pick(&[28, 60, 124, 316, 444]), rc),
            10 => x31(d, a, b, r.pick(&[24, 536, 792]), rc),
            11 => x31(d, a, r.next() % 32, 824, rc),
            12 => x31(d, a, 0, r.pick(&[26, 922, 954]), rc),
            13..=15 => x31(d, a, b, r.pick(&[266, 10, 138, 40, 8, 136, 235]), rc) | oe,
            16 => x31(d, a, 0, r.pick(&[104, 200, 202, 232, 234]), rc) | oe,
            17 => x31(d, a, b, r.pick(&[491, 459]), rc) | oe,
            18 => 31 << 26 | d << 21 | (r.next() & 0xFF) << 12 | 144 << 1,
            19 => x31(d, 0, 0, 19, 0),
            // mtspr and mfspr: XER (1), LR (8), CTR (9).
            20 | 21 => x31(d, r.pick(&[1, 8, 9]), 0, 467, 0),
            22 | 23 => x31(d, r.pick(&[1, 8, 9]), 0, 339, 0),
            // Loads and stores off r6 (never written), plain and indexed
            // by r7 (never written).
            24 => 32 << 26 | d << 21 | 6 << 16 | (imm & 0xFFC),
            25 => 36 << 26 | d << 21 | 6 << 16 | (imm & 0xFFC),
            26 => x31(d, 6, 7, r.pick(&[23, 151]), 0),
            27 => r.pick(&[34u32, 40, 42, 38, 44]) << 26 | d << 21 | 6 << 16 | (imm & 0xFFC),
            _ => 14 << 26 | d << 21 | d << 16 | 1,
        }
    };
    let mut entered = 0;
    for round in 0..3000 {
        let len = 2 + r.next() as usize % 20;
        let mut mem = vec![0u8; RAM];
        for k in 0..len {
            let w = one(&mut r);
            mem[CODE as usize + 4 * k..][..4].copy_from_slice(&w.to_be_bytes());
        }
        // Back to the start: b CODE.
        let back = 18 << 26 | ((-(4 * len as i32)) as u32 & 0x03FF_FFFC);
        mem[CODE as usize + 4 * len..][..4].copy_from_slice(&back.to_be_bytes());
        let mut c = Cpu::new();
        c.pc = CODE;
        for g in &mut c.gpr[3..6] {
            *g = r.next();
        }
        c.gpr[6] = 0x8000;
        c.gpr[7] = 0x40;
        c.xer = r.next() & 0xE000_007F;
        c.set_code_memory(RAM as u32, 0, 0);
        let mut int = c.clone();
        int.use_jit = false;
        c.use_jit = true;
        c.jit_warm = 0;
        let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
        // Whole passes on even rounds, slices of every length on odd ones.
        let slices: Vec<u64> = if round % 2 == 0 {
            vec![3 * (len as u64 + 1)]
        } else {
            (1..=len as u64 + 1).collect()
        };
        for slice in slices {
            c.run(&mut m1, slice);
            int.run(&mut m2, slice);
            assert_eq!(state(&c), state(&int), "round {round}, a slice of {slice}");
            assert!(m1.0 == m2.0, "memory, round {round}");
        }
        entered += c.jit.0.as_ref().map_or(0, |j| j.entered);
    }
    assert!(entered > 5000, "blocks entered: {entered}");
}

/// Self-modifying code: a loop compiled into a block stores a new
/// instruction over one of its own words; the next pass must run the new
/// instruction (the store drops the compiled word, the block goes stale and
/// is compiled again), as with the interpreter.
#[test]
fn a_block_that_rewrites_itself_runs_the_new_code() {
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    let stw = |rs: u32, ra: u32, d: u32| 36 << 26 | rs << 21 | ra << 16 | d;
    // 0x4000: addi r3,r3,1 ; stw r5,0(r6) ; bdnz 0x4000 (CTR = 4)
    let prog = [
        addi(3, 3, 1),
        stw(5, 6, 0),
        16 << 26 | 16 << 21 | (0xFFF8 & 0xFFFF),
    ];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = CODE;
    c.ctr = 4;
    c.dec = 1_000_000;
    // The store puts "addi r3,r3,100" over the loop's first word.
    c.gpr[5] = addi(3, 3, 100);
    c.gpr[6] = CODE;
    c.set_code_memory(RAM as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    c.run(&mut m1, 12);
    int.run(&mut m2, 12);
    // Pass 1 adds 1, passes 2-4 add 100.
    assert_eq!(int.gpr[3], 301);
    assert_eq!((c.gpr[3], c.pc, c.ctr), (int.gpr[3], int.pc, int.ctr));
    let j = c.jit.0.as_ref().unwrap();
    assert!(
        j.compiled >= 2,
        "compiled again after the store ({})",
        j.compiled
    );
}

/// Code rewritten on every pass is not compiled again every time: after a
/// few kills in a row its start has to be wanted more and more often before
/// it is compiled, and is interpreted meanwhile; the result is the
/// interpreter's.
#[test]
fn code_that_keeps_changing_is_interpreted_not_compiled_again_and_again() {
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    let stw = |rs: u32, ra: u32, d: u32| 36 << 26 | rs << 21 | ra << 16 | d;
    // 0x4000: addi r3,r3,1 ; stw r5,0(r6) ; bdnz 0x4000, the store putting
    // the same first word back (still a change to compiled code).
    let prog = [
        addi(3, 3, 1),
        stw(5, 6, 0),
        16 << 26 | 16 << 21 | (0xFFF8 & 0xFFFF),
    ];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = CODE;
    c.ctr = 20_000;
    c.dec = u32::MAX;
    c.gpr[5] = prog[0];
    c.gpr[6] = CODE;
    c.set_code_memory(RAM as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    c.run(&mut m1, 60_000);
    int.run(&mut m2, 60_000);
    assert_eq!(int.gpr[3], 20_000);
    assert_eq!(state(&c), state(&int));
    let j = c.jit.0.as_ref().unwrap();
    assert!(j.compiled < 20, "compiled {} times", j.compiled);
    assert!(j.cold > 50_000, "interpreted {}", j.cold);
}

/// A store into compiled code makes only the blocks it overlaps stale: a
/// loop on one page calls a routine on each of 64 other pages in turn and
/// then stores over the routine's first word (192 changes to compiled code,
/// three a routine, which is not yet churn). The loop's own blocks are never
/// sent back to Rust to be validated again; only a changed routine is, when
/// it is next called.
#[test]
fn changed_code_makes_only_its_own_pages_blocks_stale() {
    const SIZE: usize = 0x8_0000;
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    let blr = 19 << 26 | 20 << 21 | 16 << 1;
    let prog = [
        31 << 26 | 7 << 21 | 9 << 16 | 467 << 1, // mtctr r7
        19 << 26 | 20 << 21 | 528 << 1 | 1,      // bctrl
        36 << 26 | 5 << 21 | 7 << 16,            // stw r5,0(r7)
        addi(8, 8, 0x1000),
        21 << 26 | 8 << 21 | 8 << 16 | 14 << 6 | 19 << 1, // rlwinm r8,r8,0,14,19
        15 << 26 | 7 << 21 | 8 << 16 | 1,                 // addis r7,r8,1
        13 << 26 | 9 << 21 | 9 << 16 | 0xFFFF,            // addic. r9,r9,-1
        16 << 26 | 4 << 21 | 2 << 16 | 0xFFE4,            // bne 0x4000
    ];
    let mut mem = vec![0u8; SIZE];
    let mut put = |at: usize, w: u32| mem[at..at + 4].copy_from_slice(&w.to_be_bytes());
    for (k, w) in prog.iter().enumerate() {
        put(CODE as usize + 4 * k, *w);
    }
    for page in 0..64 {
        put(0x1_0000 + page * 0x1000, addi(4, 4, 1));
        put(0x1_0000 + page * 0x1000 + 4, blr);
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = CODE;
    c.dec = u32::MAX;
    c.gpr[5] = addi(4, 4, 1);
    c.gpr[7] = 0x1_0000;
    c.gpr[9] = 192;
    c.set_code_memory(SIZE as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    c.run(&mut m1, 192 * 10);
    int.run(&mut m2, 192 * 10);
    assert_eq!((int.gpr[4], int.gpr[9], int.pc), (192, 0, CODE + 32));
    assert_eq!(state(&c), state(&int));
    let count = |name: &str| {
        let all = c.jit_counts();
        all.iter().find(|r| r.0 == "exit" && r.1 == name).unwrap().2
    };
    assert_eq!(count("translation"), 0, "no block validated again");
    let stale = count("code-changed");
    assert!((64..=192).contains(&stale), "changed routines: {stale}");
    let j = c.jit.0.as_ref().unwrap();
    assert!(j.compiled >= 128, "routines compiled again: {}", j.compiled);
}

/// `mftb` and `mftbu` compiled in blocks read what the interpreter reads,
/// wherever the run's slices end: a loop of two linked blocks reads the
/// time base in each, with a divider of 3 and the time base about to carry
/// into its upper half, run 7 instructions at a time.
#[test]
fn the_time_base_read_in_a_block_is_the_interpreters() {
    let mftb = |rd: u32, n: u32| 31 << 26 | rd << 21 | (n & 31) << 16 | (n >> 5) << 11 | 371 << 1;
    let add = |rd: u32, ra: u32, rb: u32| 31 << 26 | rd << 21 | ra << 16 | rb << 11 | 266 << 1;
    let prog = [
        mftb(3, 268),
        add(4, 4, 3),
        18 << 26 | 8, // b +8 (a second block)
        0,
        mftb(5, 269),
        add(6, 6, 5),
        mftb(7, 268),
        add(4, 4, 7),
        16 << 26 | 16 << 21 | 0xFFE0, // bdnz 0x4000
    ];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = CODE;
    c.ctr = 1000;
    c.dec = u32::MAX;
    c.tb = 0xFFFF_FF00;
    c.tb_div = 3;
    c.set_code_memory(RAM as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    for _ in 0..1000 {
        c.run(&mut m1, 7);
        int.run(&mut m2, 7);
        assert_eq!(state(&c), state(&int));
    }
    assert!(int.gpr[6] > 0, "the time base carried: {}", int.gpr[6]);
    let j = c.jit.0.as_ref().unwrap();
    assert!(j.in_blocks > 5000, "ran compiled: {}", j.in_blocks);
    let counts = c.jit_counts();
    let uncompilable = counts.iter().find(|r| r.1 == "uncompilable").unwrap().2;
    assert_eq!(uncompilable, 0, "mftb no longer starts a block of none");
}

/// `dcbz` compiled inline zeroes its 32-byte line of RAM as the
/// interpreter does, real mode and translated, also a line on the page the
/// code is on that holds no instruction the cache has (a line that does
/// goes to the interpreter: the random-block test stores over its own
/// code).
#[test]
fn dcbz_in_a_block_zeroes_the_line() {
    let dcbz = |ra: u32, rb: u32| 31 << 26 | ra << 16 | rb << 11 | 1014 << 1;
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    // Lines at 0x8010 (-> 0x8000), 0x8040 + r4, and one on the code's page.
    let prog = [
        dcbz(0, 3),
        addi(4, 4, 0x40),
        dcbz(3, 4),
        dcbz(0, 5),
        16 << 26 | 16 << 21 | 0xFFF4, // bdnz 0x4000
    ];
    for translated in [false, true] {
        let mut mem = vec![0xEEu8; RAM];
        for (k, w) in prog.iter().enumerate() {
            mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
        }
        let mut c = Cpu::new();
        c.msr = if translated { msr::IR | msr::DR } else { 0 };
        let bat = [0x0000_1FFF, 0x0000_0002];
        c.ibat[0] = bat;
        c.dbat[0] = bat;
        c.pc = CODE;
        c.ctr = 20;
        c.dec = u32::MAX;
        c.gpr[3] = 0x8010;
        c.gpr[5] = CODE + 0x100;
        c.set_code_memory(RAM as u32, 0, 0);
        let mut int = c.clone();
        int.use_jit = false;
        c.use_jit = true;
        c.jit_warm = 0;
        let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
        c.run(&mut m1, 100);
        int.run(&mut m2, 100);
        assert_eq!(state(&c), state(&int));
        assert!(m1.0 == m2.0, "memory (translated {translated})");
        assert!(m2.0[0x8000..0x8020].iter().all(|&b| b == 0) && m2.0[0x8020] == 0xEE);
        // None went to the interpreter but the first through each page
        // (which fills the translation cache).
        let slow = c.jit_counts().iter().find(|r| r.1 == "dcbz").unwrap().2;
        assert!(slow <= 3, "interpreted dcbz: {slow}");
        assert!(
            m2.0[0x4100..0x4120].iter().all(|&b| b == 0),
            "the code page's line"
        );
    }
}

/// Floating-point code on ordinary values runs compiled, not through the
/// interpreter, and gives the interpreter's registers, FPSCR, CR and
/// memory: 3,000 random blocks of loads, stores (immediate, indexed, with
/// update), arithmetic in both precisions, the multiply-add family, moves,
/// compares, `frsp` and the conversions to integer.
#[test]
fn floating_point_blocks_run_compiled_and_match_the_interpreter() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let memory: Vec<u8> = {
        // Doubles and singles at 0x8000-0x8FFF.
        let mut m = vec![0u8; RAM];
        for k in 0..0x200 {
            let v = f64::from(r.next() as i32) / 4096.0;
            m[0x8000 + 8 * k..0x8008 + 8 * k].copy_from_slice(&v.to_bits().to_be_bytes());
        }
        m
    };
    let (mut ran, mut interpreted) = (0u64, 0u64);
    for _ in 0..3000 {
        let len = 4 + r.next() as usize % 20;
        let mut mem = memory.clone();
        for k in 0..len {
            let (d, a, b, c) = (r.next() % 32, r.next() % 32, r.next() % 32, r.next() % 32);
            let disp = (r.next() % 0x1F0) * 8;
            let w = match r.next() % 12 {
                // lfs, lfd, stfs, stfd from r1 (0x8000), and with update
                // from r2.
                0 => r.pick(&[48u32, 50, 52, 54]) << 26 | d << 21 | 1 << 16 | disp,
                1 => r.pick(&[49u32, 51, 53, 55]) << 26 | d << 21 | 2 << 16 | 8,
                // Indexed: r1 + r3 (0x100).
                2 => {
                    let xo = r.pick(&[535u32, 599, 663, 727]);
                    31 << 26 | d << 21 | 1 << 16 | 3 << 11 | xo << 1
                }
                3 | 4 => {
                    let p = r.pick(&[59u32, 63]);
                    p << 26
                        | d << 21
                        | a << 16
                        | b << 11
                        | c << 6
                        | r.pick(&[18u32, 20, 21, 25]) << 1
                }
                5 | 6 => {
                    let p = r.pick(&[59u32, 63]);
                    p << 26
                        | d << 21
                        | a << 16
                        | b << 11
                        | c << 6
                        | r.pick(&[28u32, 29, 30, 31]) << 1
                }
                7 | 8 => 63 << 26 | d << 21 | b << 11 | r.pick(&[40u32, 72, 136, 264, 12]) << 1,
                9 => 63 << 26 | (d & 0x1C) << 21 | a << 16 | b << 11 | r.pick(&[0u32, 32]) << 1,
                _ => 63 << 26 | d << 21 | b << 11 | r.pick(&[14u32, 15]) << 1,
            };
            let at = CODE as usize + 4 * k;
            mem[at..at + 4].copy_from_slice(&w.to_be_bytes());
        }
        let mut c = Cpu::new();
        for f in c.fpr.iter_mut() {
            *f = (f64::from(r.next() as i32) / f64::from(1 + r.next() % 100_000)).to_bits();
        }
        c.gpr[1] = 0x8000;
        c.gpr[2] = 0x8800;
        c.gpr[3] = 0x100;
        let bat = [0x0000_1FFF, 0x0000_0002];
        c.ibat[0] = bat;
        c.dbat[0] = bat;
        c.msr = msr::FP
            | if r.next() & 1 == 0 {
                msr::IR | msr::DR
            } else {
                0
            };
        c.pc = CODE;
        c.dec = u32::MAX;
        c.set_code_memory(RAM as u32, 0, 0);
        let mut int = c.clone();
        int.use_jit = false;
        c.use_jit = true;
        c.jit_warm = 0;
        let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
        c.run(&mut m1, len as u64);
        int.run(&mut m2, len as u64);
        assert_eq!(state(&c), state(&int));
        assert!(m1.0 == m2.0, "memory");
        ran += len as u64;
        interpreted += c
            .jit_counts()
            .iter()
            .filter(|row| row.0 == "interp")
            .map(|row| row.2)
            .sum::<u64>();
    }
    // (A first load or store through a page fills the translation cache;
    // a conversion now and then is out of range.)
    assert!(
        interpreted * 5 < ran,
        "{interpreted} of {ran} went to the interpreter"
    );
}

/// `mtmsr` that only turns interrupts, the floating-point unit or
/// recoverability on and off runs compiled; the interpreter takes it when
/// it lets in a waiting interrupt (taken before the next instruction, as
/// when interpreted) or changes the translation.
#[test]
fn mtmsr_in_a_block_matches_the_interpreter() {
    let mtmsr = |rs: u32| 31 << 26 | rs << 21 | 146 << 1;
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    // r4: EE and FP on; r5: both off; r6: translation on (never reached
    // inline).
    let prog = [
        mtmsr(4),
        addi(3, 3, 1),
        mtmsr(5),
        addi(3, 3, 1),
        16 << 26 | 16 << 21 | 0xFFF0, // bdnz 0x4000
        mtmsr(6),
        addi(3, 3, 1),
    ];
    for irq_at in [None, Some(50u64)] {
        let mut mem = vec![0u8; RAM];
        for (k, w) in prog.iter().enumerate() {
            mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
        }
        // The external interrupt's vector: count it and return.
        let handler = [addi(7, 7, 1), 19 << 26 | 50 << 1];
        for (k, w) in handler.iter().enumerate() {
            mem[0x500 + 4 * k..0x504 + 4 * k].copy_from_slice(&w.to_be_bytes());
        }
        let mut c = Cpu::new();
        c.msr = 0;
        c.pc = CODE;
        c.ctr = 100;
        c.dec = u32::MAX;
        c.gpr[4] = msr::EE | msr::FP | msr::RI;
        c.gpr[5] = 0;
        c.gpr[6] = msr::IR | msr::DR;
        let bat = [0x0000_1FFF, 0x0000_0002];
        c.ibat[0] = bat;
        c.dbat[0] = bat;
        c.set_code_memory(RAM as u32, 0, 0);
        let mut int = c.clone();
        int.use_jit = false;
        c.use_jit = true;
        c.jit_warm = 0;
        let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
        let mut done = 0;
        // (The loop is 500 instructions; the last mtmsr and one more.)
        while done < 502 {
            // The line goes up at one point and down again 30 later.
            let line = irq_at.is_some_and(|at| (at..at + 30).contains(&done));
            c.ext_irq = line;
            int.ext_irq = line;
            let n = 10.min(502 - done);
            c.run(&mut m1, n);
            int.run(&mut m2, n);
            done += n;
            assert_eq!(state(&c), state(&int), "after {done}");
        }
        assert_eq!(int.gpr[7] > 0, irq_at.is_some(), "interrupts taken");
        if irq_at.is_none() {
            // (With interrupts the loop has not finished by then.)
            assert_eq!(
                int.msr & (msr::IR | msr::DR),
                msr::IR | msr::DR,
                "the last mtmsr"
            );
        }
        let slow = c.jit_counts().iter().find(|r| r.1 == "msr").unwrap().2;
        assert!(slow < 20, "mtmsr through the interpreter: {slow}");
    }
}

/// Address-space switches keep compiled blocks. A loop (in segment 0,
/// through a BAT) switches segment 1 between two address spaces and calls
/// code that each space's page table maps (at its own address), and
/// switches an instruction BAT of segment 2 between two blocks of memory,
/// calling the code there under one of them: every call runs the code of
/// the space it is in, as interpreted, and after the first passes no block
/// has to be found again, although its segment's translation changed and
/// changed back in between (the blocks of a context are current again
/// when it returns). Then the page table entry of one space is changed
/// and `tlbie`d: its calls run the new code.
#[test]
fn blocks_stay_valid_across_address_space_switches() {
    const SIZE: usize = 0x8_0000;
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    let blr = 19 << 26 | 20 << 21 | 16 << 1;
    let mtsr = |sr: u32, rs: u32| 31 << 26 | rs << 21 | sr << 16 | 210 << 1;
    let mtspr = |n: u32, rs: u32| 31 << 26 | rs << 21 | (n & 31) << 16 | (n >> 5) << 11 | 467 << 1;
    let bctrl = 19 << 26 | 20 << 21 | 528 << 1 | 1;
    let prog = [
        mtsr(1, 20),
        mtspr(9, 7), // mtctr r7: 0x10000000
        bctrl,
        mtsr(1, 21),
        mtspr(9, 10), // 0x10001000
        bctrl,
        mtspr(531, 22), // IBAT1L
        mtspr(9, 8),    // 0x20000000
        bctrl,
        mtspr(531, 23),
        13 << 26 | 9 << 21 | 9 << 16 | 0xFFFF, // addic. r9,r9,-1
        16 << 26 | 4 << 21 | 2 << 16 | 0xFFD4, // bne 0x4000
    ];
    let mut mem = vec![0u8; SIZE];
    let put =
        |mem: &mut Vec<u8>, at: usize, w: u32| mem[at..at + 4].copy_from_slice(&w.to_be_bytes());
    for (k, w) in prog.iter().enumerate() {
        put(&mut mem, CODE as usize + 4 * k, *w);
    }
    // The code: at 0x10000000 in space 0x111 (physical 0x20000: r3 +1)
    // and, later, there again (0x22000: +10000); at 0x10001000 in space
    // 0x222 (0x21000: +100); at 0x20000000 through IBAT1 (0x40000: r4 +1;
    // the other block of memory, 0x60000, is switched to but not called).
    for (at, reg, v) in [
        (0x2_0000, 3, 1),
        (0x2_1000, 3, 100),
        (0x2_2000, 3, 10_000),
        (0x4_0000, 4, 1),
    ] {
        put(&mut mem, at, addi(reg, reg, v));
        put(&mut mem, at + 4, blr);
    }
    // The page table at 0x10000 (64 KB): page 0 of segment 1 in space
    // 0x111 and page 1 in space 0x222 (the hash is the VSID with the page
    // number; the entry's first word has the VSID, the second the physical
    // page, read and write).
    let pte = |vsid: u32, page: u32| 0x1_0000 + (((vsid ^ page) << 6) & 0xFFFF) as usize;
    for (vsid, page, to) in [(0x111u32, 0u32, 0x2_0000u32), (0x222, 1, 0x2_1000)] {
        put(&mut mem, pte(vsid, page), 0x8000_0000 | vsid << 7);
        put(&mut mem, pte(vsid, page) + 4, to | 2);
    }
    let mut c = Cpu::new();
    c.sdr1 = 0x0001_0000;
    // Segment 0 as it is (256 MB), for code and data; IBAT1: 128 KB at
    // 0x20000000.
    c.ibat[0] = [0x0000_1FFF, 0x0000_0002];
    c.dbat[0] = [0x0000_1FFF, 0x0000_0002];
    c.ibat[1] = [0x2000_0003, 0x0004_0002];
    c.flush_tlb();
    c.msr = msr::IR | msr::DR;
    c.pc = CODE;
    c.dec = u32::MAX;
    c.gpr[7] = 0x1000_0000;
    c.gpr[8] = 0x2000_0000;
    c.gpr[9] = 100;
    c.gpr[10] = 0x1000_1000;
    c.gpr[20] = 0x111;
    c.gpr[21] = 0x222;
    c.gpr[22] = 0x0004_0002;
    c.gpr[23] = 0x0006_0002;
    c.set_code_memory(SIZE as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    // Passes of 18 instructions, in slices of 13.
    let passes = |c: &mut Cpu, int: &mut Cpu, m1: &mut Ram, m2: &mut Ram, n: u64| {
        let mut left = n * 18;
        while left > 0 {
            let n = left.min(13);
            c.run(m1, n);
            int.run(m2, n);
            left -= n;
            assert_eq!(state(c), state(int));
        }
    };
    passes(&mut c, &mut int, &mut m1, &mut m2, 50);
    assert_eq!((int.gpr[3], int.gpr[4], int.gpr[9]), (50 * 101, 50, 50));
    let exits = |c: &Cpu, name: &str| c.jit_counts().iter().find(|r| r.1 == name).unwrap().2;
    let (stale, compiled) = (exits(&c, "translation"), c.jit.0.as_ref().unwrap().compiled);
    assert!(stale < 30, "blocks found again: {stale} (200 switches)");
    assert!(compiled < 30, "blocks compiled: {compiled}");
    assert!(c.jit.0.as_ref().unwrap().in_blocks > 400, "ran compiled");
    // Space 0x111's page moves; tlbie of its address, on both machines.
    for (cpu, m) in [(&mut c, &mut m1), (&mut int, &mut m2)] {
        put(&mut m.0, pte(0x111, 0) + 4, 0x2_2000 | 2);
        cpu.tlbie(0x1000_0000);
    }
    passes(&mut c, &mut int, &mut m1, &mut m2, 50);
    assert_eq!(
        (int.gpr[3], int.gpr[4], int.gpr[9]),
        (50 * 101 + 50 * 10_100, 100, 0)
    );
    assert_eq!((c.gpr[3], c.gpr[4]), (int.gpr[3], int.gpr[4]));
    let stale = exits(&c, "translation") - stale;
    assert!(stale < 30, "blocks found again after the tlbie: {stale}");
}

/// A segment register write drops its segment's data translations
/// (through `Cpu::tlb_fills`): a loop switches segment 1 among 40 address
/// spaces, each of which maps the same effective page to a page of its
/// own, and loads from and stores to it after each switch. Compiled and
/// interpreted give the same registers and memory after every slice, and
/// the sum is the one the spaces' pages hold.
#[test]
fn segment_register_writes_drop_their_data_translations() {
    const SIZE: usize = 0x8_0000;
    const SPACES: u32 = 40;
    const SWITCHES: u32 = 600;
    let mtsr = |sr: u32, rs: u32| 31 << 26 | rs << 21 | sr << 16 | 210 << 1;
    let prog = [
        33 << 26 | 20 << 21 | 6 << 16 | 4, // lwzu r20,4(r6): next VSID
        mtsr(1, 20),                       // mtsr 1,r20
        32 << 26 | 3 << 21 | 5 << 16,      // lwz r3,0(r5)
        31 << 26 | 4 << 21 | 4 << 16 | 3 << 11 | 266 << 1, // add r4,r4,r3
        36 << 26 | 4 << 21 | 5 << 16 | 4,  // stw r4,4(r5)
        13 << 26 | 9 << 21 | 9 << 16 | 0xFFFF, // addic. r9,r9,-1
        16 << 26 | 4 << 21 | 2 << 16 | 0xFFE8, // bne 0x4000
    ];
    let mut mem = vec![0u8; SIZE];
    let put =
        |mem: &mut Vec<u8>, at: usize, w: u32| mem[at..at + 4].copy_from_slice(&w.to_be_bytes());
    for (k, w) in prog.iter().enumerate() {
        put(&mut mem, CODE as usize + 4 * k, *w);
    }
    // Space k (VSID 0x100 + 3k) maps page 0 of segment 1 to physical
    // 0x30000 + 0x1000k, whose first word is 7(k + 1). The page table is
    // at 0x10000 (64 KB; an entry's hash is the VSID, page 0).
    let vsid = |k: u32| 0x100 + 3 * k;
    for k in 0..SPACES {
        let pte = 0x1_0000 + ((vsid(k) << 6) & 0xFFFF) as usize;
        put(&mut mem, pte, 0x8000_0000 | vsid(k) << 7);
        put(&mut mem, pte + 4, (0x3_0000 + 0x1000 * k) | 2);
        put(&mut mem, 0x3_0000 + 0x1000 * k as usize, 7 * (k + 1));
    }
    // The order of the switches (from 0x8004 on): mostly a few spaces,
    // now and then any of them.
    let mut r = Rng(0x5EED_0FC0_FFEE);
    let mut sum = 0u32;
    for n in 0..SWITCHES {
        let k = if r.next().is_multiple_of(4) {
            r.next() % SPACES
        } else {
            r.next() % 3
        };
        put(&mut mem, 0x8004 + 4 * n as usize, vsid(k));
        sum = sum.wrapping_add(7 * (k + 1));
    }
    let mut c = Cpu::new();
    c.sdr1 = 0x0001_0000;
    c.ibat[0] = [0x0000_1FFF, 0x0000_0002];
    c.dbat[0] = [0x0000_1FFF, 0x0000_0002];
    c.flush_tlb();
    c.msr = msr::IR | msr::DR;
    c.pc = CODE;
    c.dec = u32::MAX;
    c.gpr[5] = 0x1000_0000;
    c.gpr[6] = 0x8000;
    c.gpr[9] = SWITCHES;
    c.set_code_memory(SIZE as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    let mut left = u64::from(SWITCHES) * 7;
    while left > 0 {
        let n = left.min(11);
        c.run(&mut m1, n);
        int.run(&mut m2, n);
        left -= n;
        assert_eq!(state(&c), state(&int));
    }
    assert_eq!((int.gpr[4], int.gpr[9]), (sum, 0));
    assert!(m1.0 == m2.0, "memory");
    assert!(
        c.jit.0.as_ref().unwrap().in_blocks > u64::from(SWITCHES),
        "ran compiled"
    );
}

/// AltiVec code runs compiled, not through the interpreter, and gives the
/// interpreter's registers and memory: 3,000 random blocks of vector
/// loads and stores (at aligned and unaligned addresses), `lvsl`/`lvsr`,
/// the logical operations, `vsel`, `vperm`, splats, merges, packs,
/// unpacks, modulo arithmetic, averages, minima and maxima, compares,
/// `vmladduhm` and the single-precision operations on ordinary values.
/// With MSR[VEC] clear every one of them raises the unavailable exception
/// instead, as interpreted.
#[test]
fn altivec_blocks_run_compiled_and_match_the_interpreter() {
    use crate::CpuModel;
    let mut r = Rng(0xD1B5_4A32_D192_ED03);
    let memory: Vec<u8> = (0..RAM).map(|_| r.next() as u8).collect();
    let vx = [
        0u32, 64, 128, 1024, 1088, 1152, 2, 514, 322, 834, 1026, 1090, 1028, 1092, 1156, 1220,
        1284, 12, 268, 76, 332, 140, 396, 524, 588, 652, 780, 844, 908, 14, 78, 526, 654, 590, 718,
        10, 74, 6, 70, 134, 774, 838, 902, 198, 454, 710, 388, 644, 900, 462, 1672, 1928, 266, 330,
        966, 1990, 1030, 1094, 1158, 1798, 1862, 1926, 1222, 1478, 1734, 1540, 1604, 778, 842,
    ];
    let (mut ran, mut interpreted) = (0u64, 0u64);
    for pass in 0..3000 {
        let on = pass % 10 != 9;
        let len = 4 + r.next() as usize % 20;
        let mut mem = memory.clone();
        for k in 0..len {
            let (d, a, b, c) = (r.next() % 32, r.next() % 32, r.next() % 32, r.next() % 32);
            let w = match r.next() % 10 {
                // lvx, lvxl, stvx, stvxl, lvsl, lvsr at r1 (0x8000) + r2
                // or r3 (any offset under 0xF00).
                0..=2 => {
                    let xo = r.pick(&[103u32, 359, 231, 487, 6, 38, 135, 167, 199]);
                    31 << 26 | d << 21 | 1 << 16 | (2 + r.next() % 2) << 11 | xo << 1
                }
                3 | 4 => {
                    4 << 26
                        | d << 21
                        | a << 16
                        | b << 11
                        | c << 6
                        | r.pick(&[34u32, 42, 43, 46, 47, 41, 44])
                }
                _ => 4 << 26 | d << 21 | a << 16 | b << 11 | r.pick(&vx),
            };
            let at = CODE as usize + 4 * k;
            mem[at..at + 4].copy_from_slice(&w.to_be_bytes());
        }
        let mut c = Cpu::with_model(CpuModel::Ppc7400);
        for v in c.vr.iter_mut() {
            let w: [u32; 4] = core::array::from_fn(|_| match r.next() % 3 {
                0 => r.next(),
                1 => r.next() & 0x1F1F_1F1F,
                _ => ((r.next() % 20_000) as f32 / 8.0 - 1000.0).to_bits(),
            });
            *v = u128::from(w[0]) << 96
                | u128::from(w[1]) << 64
                | u128::from(w[2]) << 32
                | u128::from(w[3]);
        }
        c.gpr[1] = 0x8000;
        c.gpr[2] = r.next() % 0xF00;
        c.gpr[3] = (r.next() % 0xF0) * 16;
        let bat = [0x0000_1FFF, 0x0000_0002];
        c.ibat[0] = bat;
        c.dbat[0] = bat;
        c.msr = if on { msr::VEC } else { 0 }
            | if r.next() & 1 == 0 {
                msr::IR | msr::DR
            } else {
                0
            };
        c.pc = CODE;
        c.dec = u32::MAX;
        c.set_code_memory(RAM as u32, 0, 0);
        let mut int = c.clone();
        int.use_jit = false;
        c.use_jit = true;
        c.jit_warm = 0;
        let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
        c.run(&mut m1, len as u64);
        int.run(&mut m2, len as u64);
        assert_eq!(state(&c), state(&int));
        assert!(m1.0 == m2.0, "memory");
        if on {
            ran += len as u64;
            interpreted += c
                .jit_counts()
                .iter()
                .filter(|row| row.0 == "interp")
                .map(|row| row.2)
                .sum::<u64>();
        } else {
            // The unavailable exception (and whatever its vector's
            // random memory then does, the same both ways).
            assert!(int.exceptions > 0 && c.exceptions == int.exceptions);
        }
    }
    // (A first load or store through a page fills the translation cache;
    // a single that is a denormal or not a number is the interpreter's.)
    assert!(
        interpreted * 5 < ran,
        "{interpreted} of {ran} went to the interpreter"
    );
}

/// A store compiled inline to a page that holds code is done inline while
/// the words it touches are not cached instructions, and by the
/// interpreter (which drops the instruction and its block) when they are:
/// a loop stores a counter next to its own code a thousand times, then
/// over its own first instruction.
#[test]
fn stores_beside_code_are_inline_and_stores_over_it_are_not() {
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    let stw = |rs: u32, ra: u32, d: u32| 36 << 26 | rs << 21 | ra << 16 | d;
    // 0x4000: addi r3,r3,1 ; stw r3,0x40(r6) ; sth r3,0x46(r6) ;
    // stb r3,0x4B(r6) ; bdnz 0x4000 ; stw r5,0(r6) ; b 0x4000
    let prog = [
        addi(3, 3, 1),
        stw(3, 6, 0x40),
        44 << 26 | 3 << 21 | 6 << 16 | 0x46,
        38 << 26 | 3 << 21 | 6 << 16 | 0x4B,
        16 << 26 | 16 << 21 | 0xFFF0,
        stw(5, 6, 0),
        18 << 26 | (0x03FF_FFE8 & 0x03FF_FFFC),
    ];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = CODE;
    c.ctr = 1000;
    c.dec = u32::MAX;
    c.gpr[5] = addi(3, 3, 7);
    c.gpr[6] = CODE;
    c.set_code_memory(RAM as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    // The loop (5,000 instructions), the store over its first word, the
    // branch back, and one more pass with the new instruction.
    let n = 5000 + 2 + 5;
    c.run(&mut m1, n);
    int.run(&mut m2, n);
    assert_eq!(int.gpr[3], 1000 + 7, "the new first instruction ran");
    assert_eq!(state(&c), state(&int));
    assert!(m1.0 == m2.0, "memory");
    let count = |name: &str| c.jit_counts().iter().find(|r| r.1 == name).unwrap().2;
    assert!(
        count("memory-slow-path") <= 2,
        "stores through the interpreter: {}",
        count("memory-slow-path")
    );
    assert_eq!(count("code-words"), 1, "the store over the instruction");
}

/// A store to one place on a page kills the block that holds that word and
/// no other: a loop, the routine A it calls and the routine B it calls are
/// all on one page; the guest stores a new instruction over A's first word.
/// A is compiled again; the loop's blocks and B keep running the code they
/// had, without being compiled again or sent back to Rust.
#[test]
fn a_store_kills_only_the_blocks_that_hold_the_word() {
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    let bl = |from: u32, to: u32| 18 << 26 | (to.wrapping_sub(from) & 0x03FF_FFFC) | 1;
    let blr = 19 << 26 | 20 << 21 | 16 << 1;
    const A: u32 = CODE + 0x100;
    const B: u32 = CODE + 0x800;
    let prog = [
        bl(CODE, A),
        bl(CODE + 4, B),
        13 << 26 | 9 << 21 | 9 << 16 | 0xFFFF, // addic. r9,r9,-1
        16 << 26 | 4 << 21 | 2 << 16 | 0xFFF4, // bne CODE
        36 << 26 | 5 << 21 | 6 << 16,          // stw r5,0(r6): over A
        36 << 26 | 5 << 21 | 7 << 16,          // stw r5,0(r7): a word no block holds
        addi(9, 0, 10),
        18 << 26 | (CODE.wrapping_sub(CODE + 28) & 0x03FF_FFFC), // b CODE
    ];
    let mut mem = vec![0u8; RAM];
    let mut put = |at: u32, w: u32| {
        mem[at as usize..at as usize + 4].copy_from_slice(&w.to_be_bytes());
    };
    for (k, w) in prog.iter().enumerate() {
        put(CODE + 4 * k as u32, *w);
    }
    put(A, addi(4, 4, 1));
    put(A + 4, blr);
    put(B, addi(3, 3, 1));
    put(B + 4, blr);
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = CODE;
    c.dec = u32::MAX;
    c.gpr[5] = addi(4, 4, 2);
    c.gpr[6] = A;
    c.gpr[7] = CODE + 0xF00;
    c.gpr[9] = 10;
    c.set_code_memory(RAM as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    let count = |c: &Cpu, group: &str, name: &str| {
        let all = c.jit_counts();
        all.iter().find(|r| r.0 == group && r.1 == name).unwrap().2
    };
    let compiled = |c: &Cpu| c.jit.0.as_ref().unwrap().compiled;
    // Ten times round (eight instructions each): everything is compiled.
    c.run(&mut m1, 80);
    int.run(&mut m2, 80);
    assert_eq!((c.gpr[3], c.gpr[4], c.pc), (10, 10, CODE + 16));
    assert_eq!(state(&c), state(&int));
    let first = compiled(&c);
    assert_eq!(count(&c, "code", "blocks-killed"), 0);
    // The two stores, and ten more times round with the new A.
    c.run(&mut m1, 4 + 80);
    int.run(&mut m2, 4 + 80);
    assert_eq!((c.gpr[3], c.gpr[4], c.pc), (20, 30, CODE + 16));
    assert_eq!(state(&c), state(&int));
    // One block died (A); the loop's three and B were spared.
    assert_eq!(count(&c, "code", "blocks-killed"), 1);
    assert!(count(&c, "code", "blocks-spared") >= 4);
    // The link to A was emptied with it: its caller came back to Rust
    // through that link, once, and no block was sent back as stale.
    assert_eq!(count(&c, "exit", "code-changed"), 0);
    assert_eq!(count(&c, "exit", "translation"), 0);
    // Compiled since: the stores' stretch (two starts: a block stops after
    // a store over compiled code; the store to the unused word is inline)
    // and A again. Had the store made the whole page stale, the loop's
    // three blocks and B would be here too.
    let second = compiled(&c);
    assert_eq!(second - first, 3, "compiled {first}, then {second}");
    // The same again: the second store over A kills the new A only.
    c.run(&mut m1, 4 + 80);
    int.run(&mut m2, 4 + 80);
    assert_eq!((c.gpr[3], c.gpr[4]), (30, 50));
    assert_eq!(state(&c), state(&int));
    assert_eq!(count(&c, "code", "blocks-killed"), 2);
    assert_eq!(compiled(&c) - second, 1, "A only");
}

/// RAM, and above it a device that keeps every write it is sent, in
/// order (the address, the value and the size), and every read made of it
/// (the size with 0x80), which it answers with a value made from the
/// address, the size and how many accesses came before.
/// At `ROM_AT` it may have read-only memory, whose reads are plain and not
/// logged.
struct Device {
    ram: Vec<u8>,
    rom: Vec<u8>,
    log: Vec<(u32, u32, u8)>,
}

/// Where [`Device`]'s read-only memory is.
const ROM_AT: u32 = 0x0800_4000;

impl Device {
    fn answer(&mut self, pa: u32, size: u8) -> u32 {
        let at = pa.wrapping_sub(ROM_AT) as usize;
        if let Some(b) = self.rom.get(at..at.saturating_add(usize::from(size))) {
            return b.iter().fold(0, |v, b| v << 8 | u32::from(*b));
        }
        let v = (pa ^ 0x5A5A_5A5A)
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add((self.log.len() as u32).wrapping_mul(0x0101_0101))
            ^ u32::from(size) << 13;
        self.log.push((pa, v, size | 0x80));
        v
    }
}

impl Bus for Device {
    fn read8(&mut self, pa: u32) -> u8 {
        match self.ram.get(pa as usize) {
            Some(b) => *b,
            None => self.answer(pa, 1) as u8,
        }
    }
    fn read16(&mut self, pa: u32) -> u16 {
        if pa as usize >= self.ram.len() {
            self.answer(pa, 2) as u16
        } else {
            u16::from(self.read8(pa)) << 8 | u16::from(self.read8(pa + 1))
        }
    }
    fn read32(&mut self, pa: u32) -> u32 {
        if pa as usize >= self.ram.len() {
            self.answer(pa, 4)
        } else {
            (0..4).fold(0, |v, k| v << 8 | u32::from(self.read8(pa + k)))
        }
    }
    fn write8(&mut self, pa: u32, v: u8) {
        match self.ram.get_mut(pa as usize) {
            Some(b) => *b = v,
            None => self.log.push((pa, u32::from(v), 1)),
        }
    }
    fn write16(&mut self, pa: u32, v: u16) {
        if pa as usize >= self.ram.len() {
            self.log.push((pa, u32::from(v), 2));
        } else {
            self.write8(pa, (v >> 8) as u8);
            self.write8(pa + 1, v as u8);
        }
    }
    fn write32(&mut self, pa: u32, v: u32) {
        if pa as usize >= self.ram.len() {
            self.log.push((pa, v, 4));
        } else {
            for k in 0..4 {
                self.write8(pa + k, (v >> (24 - 8 * k)) as u8);
            }
        }
    }
    fn ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.ram)
    }
    fn rom(&self) -> Option<(u32, &[u8])> {
        (!self.rom.is_empty()).then_some((ROM_AT, &self.rom[..]))
    }
}

/// Integer loads from the bus's read-only memory never leave compiled
/// code, up to its last byte; one past its end does, and `lfd` does.
#[test]
fn loads_from_rom_stay_in_compiled_code() {
    // lwz, lhz, lha and lbz r3, d(r4) or lfd f3, d(r4), and back.
    for (op, d, stays) in [
        (32u32, 0x3FF5u32, true),
        (40, 0x3FF7, true),
        (42, 0x3FF7, true),
        (34, 0x3FF8, true),
        (34, 0x3FF9, false),
        (50, 0, false),
    ] {
        let mut ram = vec![0u8; RAM];
        for (k, w) in [op << 26 | 3 << 21 | 4 << 16 | d, 0x4BFF_FFFC]
            .into_iter()
            .enumerate()
        {
            let at = CODE as usize + 4 * k;
            ram[at..at + 4].copy_from_slice(&w.to_be_bytes());
        }
        let mut c = Cpu::new();
        c.gpr[4] = ROM_AT;
        c.msr = msr::FP;
        c.dec = u32::MAX;
        c.pc = CODE;
        c.set_code_memory(RAM as u32, 0, 0);
        c.use_jit = true;
        c.jit_warm = 0;
        let mut bus = Device {
            ram,
            rom: (0..0x3FF9u32).map(|k| (k * 7) as u8).collect(),
            log: Vec::new(),
        };
        c.run(&mut bus, 2000);
        let asked = c.jit_counts().iter().find(|c| c.1 == "loads").unwrap().2;
        assert_eq!(asked == 0, stays, "opcode {op} at {d:#x}: {asked}");
    }
}

/// Loads and stores of every kind at a device (integer, byte-reversed,
/// floating point, vector; with update, indexed), in RAM, across the end
/// of RAM and across pages, in loops of random ones run compiled and
/// interpreted: the device must see the same reads and writes in the same
/// order (its answers depend on the order), and the processor and RAM end
/// alike. Compiled code takes the device's accesses to the bus itself
/// (`Cpu::jit_device_store`, `jit_device_load`) once the translation cache
/// has the page; for a store it must not when the instruction cache was
/// told of more memory than the bus's `ram` has. In half the rounds four of
/// the device's pages are read-only memory (`Bus::rom`), ending seven bytes
/// before a page does: compiled code reads integers there itself.
#[test]
fn device_loads_and_stores_from_compiled_code_are_the_interpreters() {
    use crate::CpuModel;
    const DEV: u32 = 0x0800_0000;
    let d_forms = [
        36u32, 37, 38, 39, 44, 45, 52, 53, 54, 55, 32, 33, 34, 35, 40, 41, 42, 43, 48, 49, 50, 51,
    ];
    let x_forms = [
        151u32, 183, 215, 247, 407, 439, 662, 918, 663, 695, 727, 759, 231, 487, 983, 135, 167,
        199, 23, 55, 87, 119, 279, 311, 343, 375, 534, 790, 535, 567, 599, 631, 103, 359, 7, 39,
        71,
    ];
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut handed, mut asked, mut writes) = (0, 0, 0);
    for round in 0..3000 {
        let len = 1 + r.next() as usize % 12;
        let mut mem = vec![0u8; RAM];
        for k in 0..=len {
            let at = CODE + 4 * k as u32;
            // (A load's register is seldom one of the bases or indexes.)
            let rs = if r.next().is_multiple_of(8) {
                r.next() % 32
            } else {
                13 + r.next() % 19
            };
            let (ra, rb) = (1 + r.next() % 8, 9 + r.next() % 4);
            let w = if k == len {
                // Back to the start.
                18 << 26 | (CODE.wrapping_sub(at) & 0x03FF_FFFC)
            } else if r.next() & 1 == 0 {
                let d = r.pick(&[0u32, 4, 8, 0x10, 0x7C, 0xFFFC, 0xFFF8, 1, 3]);
                r.pick(&d_forms) << 26 | rs << 21 | ra << 16 | d
            } else {
                31 << 26 | rs << 21 | ra << 16 | rb << 11 | r.pick(&x_forms) << 1
            };
            mem[at as usize..at as usize + 4].copy_from_slice(&w.to_be_bytes());
        }
        let mut c = Cpu::with_model(CpuModel::Ppc7400);
        for g in c.gpr.iter_mut() {
            *g = r.next();
        }
        // Bases: in the device (often at a page's end), at the end of RAM,
        // in RAM; small indexes.
        for base in &mut c.gpr[1..=8] {
            let low = r.pick(&[0u32, 0x10, 0x234, 0xFF0, 0xFF8, 0xFFC, 0xFFE, 0xFFF]);
            *base = match r.next() % 8 {
                0 => 0x8000 + low,
                1 => RAM as u32 - 0x1000 + low,
                2 => RAM as u32 + low,
                // (Through the second BAT the effective address is not
                // the physical one.)
                3 | 4 => 0x1000_0000 + DEV + (r.next() % 16) * 0x1000 + low,
                _ => DEV + (r.next() % 16) * 0x1000 + low,
            };
        }
        for index in &mut c.gpr[9..=12] {
            *index = r.pick(&[0u32, 4, 8, 0x40, 0xFFFF_FFFC, 2, 0x1000]);
        }
        for f in c.fpr.iter_mut() {
            *f = match r.next() % 3 {
                0 => u64::from(r.next()) << 32 | u64::from(r.next()),
                1 => (f64::from(r.next() as i32) / 4096.0).to_bits(),
                _ => f64::from(f32::from_bits(r.next())).to_bits(),
            };
        }
        for v in c.vr.iter_mut() {
            *v = u128::from(r.next()) << 96
                | u128::from(r.next()) << 64
                | u128::from(r.next()) << 32
                | u128::from(r.next());
        }
        let bat = [0x0000_1FFF, 0x0000_0002];
        c.ibat[0] = bat;
        c.dbat[0] = bat;
        c.dbat[1] = [0x1000_1FFF, 0x0000_0002];
        c.msr = r.pick(&[0, msr::IR | msr::DR, msr::DR, msr::IR | msr::DR | msr::PR])
            | if r.next().is_multiple_of(8) {
                0
            } else {
                msr::FP
            }
            | if r.next().is_multiple_of(8) {
                0
            } else {
                msr::VEC
            };
        c.dec = u32::MAX;
        c.pc = CODE;
        // Now and then the instruction cache is told of twice the RAM the
        // bus gives the JIT: stores there are the interpreter's.
        let wide = round % 5 == 0;
        c.set_code_memory(if wide { 2 * RAM as u32 } else { RAM as u32 }, 0, 0);
        let steps = 4 * (len as u64 + 1) + u64::from(r.next() % 4);
        let (mut jit, mut int) = (c.clone(), c);
        jit.use_jit = true;
        jit.jit_warm = 0;
        int.use_jit = false;
        let rom: Vec<u8> = if round % 2 == 0 {
            (0..0x3FF9).map(|_| r.next() as u8).collect()
        } else {
            Vec::new()
        };
        let bus = || Device {
            ram: mem.clone(),
            rom: rom.clone(),
            log: Vec::new(),
        };
        let (mut m1, mut m2) = (bus(), bus());
        jit.run(&mut m1, steps);
        int.run(&mut m2, steps);
        assert_eq!(
            m1.log, m2.log,
            "round {round}: the device's reads and writes"
        );
        assert_eq!(state(&jit), state(&int), "round {round}");
        assert!(m1.ram == m2.ram, "round {round}: memory");
        let count = |name: &str| {
            let all = jit.jit_counts();
            all.iter()
                .find(|c| c.0 == "device" && c.1 == name)
                .unwrap()
                .2
        };
        if wide {
            // (Each store handed over is at least one write above it.)
            let above = m1
                .log
                .iter()
                .filter(|w| w.0 >= 2 * RAM as u32 && w.2 & 0x80 == 0)
                .count();
            assert!(
                count("stores") <= above as u64,
                "round {round}: a store into declared memory was handed to the bus"
            );
        }
        handed += count("stores");
        asked += count("loads");
        writes += m1.log.len();
    }
    assert!(handed > 10_000, "stores handed to the bus: {handed}");
    assert!(asked > 10_000, "loads asked of the bus: {asked}");
    eprintln!(
        "{handed} stores handed to the bus, {asked} loads asked of it, {writes} accesses in all"
    );
}

/// `fsel` and the sums and pack that saturate, at the values random
/// registers seldom have: a zero of either sign, values that all fit (the
/// compiled case, which must not call the interpreter), the one sum of
/// products that does not fit a word, and sums and words just in and just
/// out of range (the interpreter's case: it saturates and sets VSCR[SAT]).
#[test]
fn fsel_and_the_saturating_sums_match_the_interpreter_at_their_edges() {
    use crate::CpuModel;
    let vx = |d: u32, a: u32, b: u32, xo: u32| 4 << 26 | d << 21 | a << 16 | b << 11 | xo;
    let prog = [
        // vmsumshs v10,v1,v2,v3 ; vpkswss v11,v1,v2 ; vsumsws v12,v1,v2 ;
        // vsum2sws v13,v1,v2 ; fsel f10,f1,f3,f2 (f3 when f1 >= 0)
        vx(10, 1, 2, 3 << 6 | 41),
        vx(11, 1, 2, 462),
        vx(12, 1, 2, 1928),
        vx(13, 1, 2, 1672),
        63 << 26 | 10 << 21 | 1 << 16 | 2 << 11 | 3 << 6 | 23 << 1,
        // (A branch to the next word, so the block ends where the run does.)
        18 << 26 | 4,
        // The same with the results over their operands.
        vx(3, 1, 2, 3 << 6 | 41),
        vx(2, 1, 2, 462),
        63 << 26 | 1 << 21 | 1 << 16 | 2 << 11 | 3 << 6 | 23 << 1,
        18 << 26 | 4,
    ];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let v = |w: [u32; 4]| {
        u128::from(w[0]) << 96 | u128::from(w[1]) << 64 | u128::from(w[2]) << 32 | u128::from(w[3])
    };
    let min = 0x8000_8000;
    // v1, v2, v3, and whether everything fits.
    let vectors = [
        // Products of -32768 by itself twice: 2^31, with what c adds.
        ([min; 4], [min; 4], [0, u32::MAX, 0x8000_0000, 5], false),
        ([min; 4], [min; 4], [0; 4], false),
        ([min; 4], [min; 4], [u32::MAX; 4], false),
        (
            [1, u32::MAX, 0x7FFF, 0xFFFF_8000],
            [2, 3, 0xFFFF_FFFE, 100],
            [7, 8, 0xFFFF_FFF7, 10],
            true,
        ),
        (
            [0x7FFF, 0x7FFF, 0xFFFF_8000, 0],
            [0xFFFF_8000; 4],
            [0; 4],
            true,
        ),
        // Words one past a halfword, either way.
        ([0x8000, 1, 2, 3], [0; 4], [0; 4], false),
        ([1, 2, 3, 4], [5, 6, 0xFFFF_7FFF, 7], [0; 4], false),
        // Sums one past a word, and just inside it.
        ([0x7FFF_FFFF, 1, 0, 0], [0; 4], [0; 4], false),
        ([0, 0, 0x8000_0000, u32::MAX], [0; 4], [0; 4], false),
        (
            [0x7FFF_FFFF, 0, 0x8000_0000, 0],
            [0, 0, 0, 0],
            [0; 4],
            false,
        ),
        (
            [0x7FFF_FFFE, 1, 0x8000_0001, u32::MAX],
            [0; 4],
            [0; 4],
            false,
        ),
    ];
    let chooses = [
        0.0f64,
        -0.0,
        1.0,
        -1.0,
        f64::NAN,
        f64::MIN_POSITIVE / 4.0,
        -f64::MIN_POSITIVE / 4.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut inline = 0;
    for (v1, v2, v3, fits) in vectors {
        for f1 in chooses {
            let mut c = Cpu::with_model(CpuModel::Ppc7400);
            (c.vr[1], c.vr[2], c.vr[3]) = (v(v1), v(v2), v(v3));
            (c.fpr[1], c.fpr[2], c.fpr[3]) = (f1.to_bits(), 2.5f64.to_bits(), (-7.25f64).to_bits());
            c.msr = msr::VEC | msr::FP;
            c.pc = CODE;
            c.dec = u32::MAX;
            c.set_code_memory(RAM as u32, 0, 0);
            let mut int = c.clone();
            int.use_jit = false;
            c.use_jit = true;
            c.jit_warm = 0;
            let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem.clone()));
            // The first five, then all of them.
            for n in [6, prog.len() as u64 - 6] {
                c.run(&mut m1, n);
                int.run(&mut m2, n);
                assert_eq!(state(&c), state(&int), "{v1:08X?} {v2:08X?} {v3:08X?} {f1}");
                assert!(
                    c.jit.0.as_ref().is_some_and(|j| j.entered > 0),
                    "ran compiled"
                );
                if n == 6 && fits {
                    let interpreted: u64 = c
                        .jit_counts()
                        .iter()
                        .filter(|row| row.0 == "interp")
                        .map(|row| row.2)
                        .sum();
                    assert_eq!(interpreted, 0, "{v1:08X?} {v2:08X?} {f1}: all compiled");
                    inline += 1;
                }
            }
            if !fits && v1 != [0x8000, 1, 2, 3] && v2[2] != 0xFFFF_7FFF {
                assert!(int.vscr & 1 != 0, "{v1:08X?}: something saturated");
            }
        }
    }
    assert!(inline > 0);
    // What the choices must be, whatever both did.
    let mut c = Cpu::with_model(CpuModel::Ppc7400);
    (c.fpr[1], c.fpr[2], c.fpr[3]) = ((-0.0f64).to_bits(), 2.5f64.to_bits(), (-7.25f64).to_bits());
    (c.vr[1], c.vr[2]) = (
        v([1, u32::MAX, 0x7FFF, 0xFFFF_8000]),
        v([2, 3, 0xFFFF_FFFE, 100]),
    );
    c.msr = msr::VEC | msr::FP;
    c.pc = CODE;
    c.dec = u32::MAX;
    c.set_code_memory(RAM as u32, 0, 0);
    c.use_jit = true;
    c.jit_warm = 0;
    c.run(&mut Ram(mem), 6);
    assert_eq!(c.jit.0.as_ref().map(|j| j.entered), Some(1), "ran compiled");
    assert_eq!(f64::from_bits(c.fpr[10]), -7.25, "fsel takes c for -0");
    assert_eq!(
        c.vr[11], 0x0001_FFFF_7FFF_8000_0002_0003_FFFE_0064,
        "vpkswss"
    );
    assert_eq!(
        c.vr[12],
        u128::from(1u32 + 0x7FFF + 100 - 1 - 0x8000),
        "vsumsws"
    );
    assert_eq!(
        c.vr[13],
        u128::from(3u32) << 64 | u128::from(99u32),
        "vsum2sws"
    );
}

/// `vcmpbfp` with and without its record bit, `vrefp` and the record forms
/// of two other compares at the values random registers seldom have: a
/// equal to a bound, every element within the bounds (CR6 says so),
/// zeros, infinities, a reciprocal that is a denormal, and elements that
/// are not numbers (the interpreter's).
#[test]
fn vcmpbfp_and_vrefp_match_the_interpreter_at_their_edges() {
    use crate::CpuModel;
    let vx = |d: u32, a: u32, b: u32, xo: u32| 4 << 26 | d << 21 | a << 16 | b << 11 | xo;
    // vcmpbfp. v10,v1,v2 ; vcmpbfp v11,v1,v2 ; vrefp v12,v2 ;
    // vcmpgtfp. v13,v1,v2 ; vcmpequw. v14,v1,v1 ; vcmpgtsw. v15,v1,v1
    // (A branch to the next word ends each block where a run does.)
    let next = 18 << 26 | 4;
    let prog = [
        vx(10, 1, 2, 966 | 1024),
        next,
        vx(11, 1, 2, 966),
        vx(12, 0, 2, 266),
        vx(13, 1, 2, 710 | 1024),
        vx(14, 1, 1, 134 | 1024),
        vx(15, 1, 1, 902 | 1024),
        next,
    ];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let v = |f: [f32; 4]| {
        f.iter()
            .fold(0u128, |v, x| v << 32 | u128::from(x.to_bits()))
    };
    let inf = f32::INFINITY;
    // a, b, whether every lane is plain, and CR6 after the first.
    let cases = [
        ([1.0, -1.0, 0.5, -0.5], [1.0; 4], true, Some(2)),
        ([1.0, -1.0, 0.0, -0.0], [1.0, 1.0, 0.0, 0.0], true, Some(2)),
        ([1.0, -1.0, 0.5, 1.000_000_1], [1.0; 4], true, Some(0)),
        ([-1.000_000_1, 0.0, 0.0, 0.0], [1.0; 4], true, Some(0)),
        ([0.0; 4], [-1.0, 1.0, 1.0, 1.0], true, Some(0)),
        ([3.0, -3.0, 1e30, -1e30], [inf; 4], true, Some(2)),
        ([inf, 0.0, 0.0, 0.0], [inf, 2.0, 4.0, 3.0], true, Some(2)),
        // A reciprocal under the smallest normal number.
        ([0.0; 4], [3e38, 1.0, 1.0, 1.0], false, None),
        ([f32::NAN, 0.0, 0.0, 0.0], [1.0; 4], false, None),
        ([0.0; 4], [1.0, f32::NAN, 1.0, 1.0], false, None),
        ([1e-40, 0.0, 0.0, 0.0], [1.0; 4], false, None),
    ];
    let mut inline = 0;
    for (a, b, plain, cr6) in cases {
        for nj in [true, false] {
            let mut c = Cpu::with_model(CpuModel::Ppc7400);
            (c.vr[1], c.vr[2]) = (v(a), v(b));
            c.vscr = if nj { crate::vscr::NJ } else { 0 };
            c.cr = 0x1234_5678;
            c.msr = msr::VEC;
            c.pc = CODE;
            c.dec = u32::MAX;
            c.set_code_memory(RAM as u32, 0, 0);
            let mut int = c.clone();
            int.use_jit = false;
            c.use_jit = true;
            c.jit_warm = 0;
            let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem.clone()));
            c.run(&mut m1, 2);
            int.run(&mut m2, 2);
            assert_eq!(state(&c), state(&int), "{a:?} {b:?}: vcmpbfp.");
            if let Some(f) = cr6 {
                assert_eq!(int.cr, 0x1234_5608 | f << 4, "{a:?} {b:?}: CR6");
            }
            c.run(&mut m1, 6);
            int.run(&mut m2, 6);
            assert_eq!(state(&c), state(&int), "{a:?} {b:?}");
            assert_eq!(
                c.jit.0.as_ref().map(|j| j.entered),
                Some(2),
                "both blocks ran compiled"
            );
            if plain {
                let interpreted: u64 = c
                    .jit_counts()
                    .iter()
                    .filter(|row| row.0 == "interp")
                    .map(|row| row.2)
                    .sum();
                assert_eq!(interpreted, 0, "{a:?} {b:?}: all compiled");
                inline += 1;
            }
        }
    }
    assert!(inline > 0);
}

/// `lmw` and `stmw` where the inline form must give way: words across a
/// page's end and across the end of RAM, an address that is not a multiple
/// of 4 (the alignment exception), and a `stmw` over the instructions that
/// follow it, which must then be the ones that run; and where it must not:
/// within a page.
#[test]
fn lmw_and_stmw_match_the_interpreter_at_their_edges() {
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | v;
    // stmw r26,0(r1) ; lmw r20,0(r2) ; then six words of r3 += 1.
    let mut prog = vec![47 << 26 | 26 << 21 | 1 << 16, 46 << 26 | 20 << 21 | 2 << 16];
    prog.extend([addi(3, 3, 1); 6]);
    prog.push(18 << 26 | 4);
    let mut r = Rng(0x0DDB_1A5E_5BAD_5EED);
    let mut mem: Vec<u8> = (0..RAM).map(|_| r.next() as u8).collect();
    mem[0x700..0x800].fill(0);
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let end = RAM as u32;
    // Where stmw stores (24 bytes) and where lmw loads (48).
    let places = [
        (0x8000, 0x9000, true),
        (0x8FE8, 0x8FD0, true),
        (0x8FEC, 0x9000, false),
        (0x8000, 0x8FD4, false),
        (0x8002, 0x9000, false),
        (0x8000, 0x9001, false),
        (end - 24, end - 48, true),
        (end - 20, 0x9000, false),
        (0x8000, end - 44, false),
        // Over the six words after the lmw, and over the lmw itself.
        (CODE + 8, 0x9000, false),
        (CODE + 4, 0x9000, false),
    ];
    let mut inline = 0;
    for (to, from, fits) in places {
        for translated in [false, true] {
            let mut c = Cpu::new();
            for (k, g) in c.gpr.iter_mut().enumerate() {
                *g = 0x0101_0101 * k as u32;
            }
            // What stmw stores over code: r3 += 2, six times.
            for g in &mut c.gpr[26..32] {
                *g = addi(3, 3, 2);
            }
            (c.gpr[1], c.gpr[2], c.gpr[3]) = (to, from, 0);
            let bat = [0x0000_1FFF, 0x0000_0002];
            c.ibat[0] = bat;
            c.dbat[0] = bat;
            c.msr = if translated { msr::IR | msr::DR } else { 0 };
            c.pc = CODE;
            c.dec = u32::MAX;
            c.set_code_memory(RAM as u32, 0, 0);
            let mut int = c.clone();
            int.use_jit = false;
            c.use_jit = true;
            c.jit_warm = 0;
            let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem.clone()));
            // Twice through when the translation cache had to be filled.
            for pass in 0..2 {
                c.run(&mut m1, 9);
                int.run(&mut m2, 9);
                assert_eq!(state(&c), state(&int), "{to:X} {from:X} pass {pass}");
                assert!(
                    c.jit.0.as_ref().is_some_and(|j| j.entered > 0),
                    "ran compiled"
                );
                assert!(m1.0 == m2.0, "{to:X} {from:X}: memory");
                if pass == 0 && to == CODE + 8 {
                    assert_eq!(int.gpr[3], 12, "the stored instructions ran");
                }
                (c.pc, int.pc) = (CODE, CODE);
                (c.gpr[2], int.gpr[2]) = (from, from);
            }
            if fits && !translated {
                let count = c
                    .jit_counts()
                    .iter()
                    .find(|row| row.1 == "lmw-stmw-string")
                    .unwrap()
                    .2;
                assert_eq!(count, 0, "{to:X} {from:X}: compiled");
                inline += 1;
            }
        }
    }
    assert!(inline > 0);
}

/// A budget that ends inside a block: the block's counted copy runs just
/// the instructions the budget covers, so slices of every length from 1
/// to 13 through a loop of one 12-instruction block (with a store, a
/// load, the time base, an instruction the interpreter runs and a
/// conditional branch), and the decrementer falling due inside it with
/// interrupts on, leave the processor and memory as the interpreter
/// does after each slice, and nothing is stepped outside compiled code
/// but the instruction the decrementer interrupt replaces.
#[test]
fn a_slice_that_ends_inside_a_block_runs_the_blocks_start_compiled() {
    let addi = |rd: u32, ra: u32, v: u32| 14 << 26 | rd << 21 | ra << 16 | (v & 0xFFFF);
    let mftb = 31 << 26 | 7 << 21 | 12 << 16 | 8 << 11 | 371 << 1;
    let prog = [
        addi(3, 3, 1),
        36 << 26 | 3 << 21 | 6 << 16 | 0x100, // stw r3,0x100(r6)
        32 << 26 | 4 << 21 | 6 << 16 | 0x100, // lwz r4,0x100(r6)
        mftb,                                 // mftb r7
        31 << 26 | 5 << 21 | 4 << 16 | 7 << 11 | 266 << 1, // add r5,r4,r7
        31 << 26 | 8 << 21 | 16 << 16 | 31 << 11 | 339 << 1, // mfspr r8,HID0 (interpreted)
        addi(9, 9, 3),
        31 << 26 | 9 << 21 | 10 << 16 | 3 << 11 | 316 << 1, // xor r10,r9,r3
        38 << 26 | 10 << 21 | 6 << 16 | 0x107,              // stb r10,0x107(r6)
        addi(11, 11, 0xFFFF),
        11 << 26 | 3 << 16 | 0x7FFF,           // cmpi cr0,r3,0x7FFF
        16 << 26 | 4 << 21 | 2 << 16 | 0xFFD4, // bne 0x4000
    ];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    // The decrementer's vector: rfi, back to where it struck.
    mem[0x900..0x904].copy_from_slice(&(19u32 << 26 | 50 << 1).to_be_bytes());
    for (interrupts, (div, step)) in [
        (false, (3, 1)),
        (true, (3, 1)),
        (false, (11, 3)),
        (true, (11, 3)),
    ] {
        let mut c = Cpu::new();
        c.msr = if interrupts { msr::EE } else { 0 };
        c.pc = CODE;
        c.gpr[6] = 0x8000;
        c.dec = if interrupts { 61 } else { u32::MAX };
        (c.tb_div, c.tb_step) = (div, step);
        c.set_code_memory(RAM as u32, 0, 0);
        let mut int = c.clone();
        int.use_jit = false;
        c.use_jit = true;
        c.jit_warm = 0;
        let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem.clone()));
        let mut ran = 0;
        for slice in (1..=13).cycle().take(650) {
            c.run(&mut m1, slice);
            int.run(&mut m2, slice);
            ran += slice;
            assert_eq!(state(&c), state(&int), "after {ran} (a slice of {slice})");
            assert!(m1.0 == m2.0, "memory after {ran}");
            if interrupts && c.dec > 0x8000_0000 {
                // Struck: wind it up again, at another place in the block.
                (c.dec, int.dec) = (40 + ran as u32 % 23, 40 + ran as u32 % 23);
            }
        }
        let j = c.jit.0.as_ref().unwrap();
        let taken = int.exceptions;
        assert_eq!(interrupts, taken > 20, "decrementer interrupts: {taken}");
        assert!(
            j.stepped <= taken,
            "stepped outside compiled code: {} ({taken} interrupts)",
            j.stepped
        );
        assert_eq!(j.in_blocks + j.stepped, ran, "the rest ran in blocks");
    }
}

/// `lwarx` rD,rA,rB / `stwcx.` rS,rA,rB / `cmpw` / `bc` / `addi`.
fn lwarx(d: u32, a: u32, b: u32) -> u32 {
    31 << 26 | d << 21 | a << 16 | b << 11 | 20 << 1
}
fn stwcx(s: u32, a: u32, b: u32) -> u32 {
    31 << 26 | s << 21 | a << 16 | b << 11 | 150 << 1 | 1
}

/// `prog` at `CODE` (and `handler` at the external interrupt's vector,
/// `0x500`), run `n` instructions compiled and interpreted from the state
/// `setup` makes: both must agree on the processor and memory. Returns
/// the compiled run's processor and memory.
fn reservation_run(
    prog: &[u32],
    handler: &[u32],
    n: u64,
    setup: impl Fn(&mut Cpu),
) -> (Cpu, Vec<u8>) {
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    for (k, w) in handler.iter().enumerate() {
        mem[0x500 + 4 * k..0x500 + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    mem[0x8000..0x8004].copy_from_slice(&41u32.to_be_bytes());
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = CODE;
    c.dec = u32::MAX;
    c.gpr[6] = 0x8000;
    c.gpr[7] = 0x8010;
    setup(&mut c);
    c.set_code_memory(RAM as u32, 0, 0);
    let mut int = c.clone();
    int.use_jit = false;
    c.use_jit = true;
    c.jit_warm = 0;
    let (mut m1, mut m2) = (Ram(mem.clone()), Ram(mem));
    c.run(&mut m1, n);
    int.run(&mut m2, n);
    assert_eq!(state(&c), state(&int));
    assert!(m1.0 == m2.0, "memory");
    (c, m1.0)
}

fn word_at(mem: &[u8], a: usize) -> u32 {
    u32::from_be_bytes(mem[a..a + 4].try_into().unwrap())
}

fn interpreted_lwarx_stwcx(c: &Cpu) -> u64 {
    c.jit_counts()
        .iter()
        .find(|r| r.1 == "lwarx-stwcx")
        .unwrap()
        .2
}

/// An atomic increment loop (`lwarx`, `addi`, `stwcx.`, `bne-` back,
/// `bdnz` back) a thousand times: compiled, it never goes to the
/// interpreter for the pair, and ends where the interpreter does.
#[test]
fn an_atomic_increment_loop_runs_lwarx_and_stwcx_compiled() {
    let prog = [
        lwarx(3, 0, 6),
        14 << 26 | 3 << 21 | 3 << 16 | 1, // addi r3,r3,1
        stwcx(3, 0, 6),
        16 << 26 | 4 << 21 | 2 << 16 | (0xFFF4 & 0xFFFC), // bne- the lwarx
        16 << 26 | 16 << 21 | (0xFFF0 & 0xFFFC),          // bdnz the lwarx
        18 << 26,                                         // b .
    ];
    let (c, mem) = reservation_run(&prog, &[], 5 * 1000 + 50, |c| c.ctr = 1000);
    assert_eq!(word_at(&mem, 0x8000), 41 + 1000);
    assert_eq!(c.cr >> 28, 0b0010, "the last stwcx. stored");
    assert_eq!(c.reservation.get(), None);
    assert_eq!(interpreted_lwarx_stwcx(&c), 0);
}

/// Compare and swap (`lwarx`; `cmpw` with the expected value; `bne` out;
/// `stwcx.` the new one), with the expected value right and wrong, and with
/// XER[SO] set: CR0 is EQ (stored) or not, SO copied from XER.
#[test]
fn compare_and_swap_with_lwarx_and_stwcx_sets_cr0() {
    let prog = [
        lwarx(3, 0, 6),
        31 << 26 | 3 << 16 | 4 << 11,      // cmpw r3,r4
        16 << 26 | 4 << 21 | 2 << 16 | 12, // bne +12 (past the stwcx.)
        stwcx(5, 0, 6),
        18 << 26, // b .
        18 << 26, // b .
    ];
    for (expected, so) in [(41u32, false), (41, true), (40, false)] {
        let (c, mem) = reservation_run(&prog, &[], 20, |c| {
            c.gpr[4] = expected;
            c.gpr[5] = 99;
            if so {
                c.xer |= 0x8000_0000;
            }
        });
        if expected == 41 {
            assert_eq!(word_at(&mem, 0x8000), 99);
            assert_eq!(c.cr >> 28, 0b0010 | u32::from(so));
            assert_eq!(c.reservation.get(), None, "cleared by the stwcx.");
        } else {
            assert_eq!(word_at(&mem, 0x8000), 41);
            assert_eq!(c.reservation.get(), Some(0x8000), "no stwcx. ran");
        }
        assert_eq!(interpreted_lwarx_stwcx(&c), 0);
    }
}

/// A `stwcx.` to another address than the reservation's fails, stores
/// nothing, and clears the reservation, so the next `stwcx.` to the
/// reserved address fails too; CR0 is SO alone after each.
#[test]
fn a_stwcx_elsewhere_fails_and_clears_the_reservation() {
    let prog = [
        lwarx(3, 0, 6),
        stwcx(3, 0, 7),
        31 << 26 | 8 << 21 | 19 << 1, // mfcr r8 (to keep the first CR0)
        stwcx(3, 0, 6),
        18 << 26,
    ];
    let (c, mem) = reservation_run(&prog, &[], 10, |c| c.xer |= 0x8000_0000);
    assert_eq!(c.gpr[8] >> 28, 0b0001, "the first failed (SO only)");
    assert_eq!(c.cr >> 28, 0b0001, "the second failed too");
    assert_eq!(word_at(&mem, 0x8010), 0, "nothing stored at the other word");
    assert_eq!(word_at(&mem, 0x8000), 41);
    assert_eq!(c.reservation.get(), None);
}

/// An interrupt between `lwarx` and `stwcx.` clears the reservation: the
/// external interrupt's handler's `stwcx.` fails. Misaligned addresses go
/// to the interpreter (the alignment exception) and agree too.
#[test]
fn an_interrupt_or_a_misaligned_address_leaves_no_reservation_to_store_through() {
    let prog = [lwarx(3, 0, 6), 18 << 26];
    let handler = [stwcx(3, 0, 6), 18 << 26];
    let mut mem = vec![0u8; RAM];
    for (k, w) in prog.iter().enumerate() {
        mem[CODE as usize + 4 * k..CODE as usize + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    for (k, w) in handler.iter().enumerate() {
        mem[0x500 + 4 * k..0x500 + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    let mut c = Cpu::new();
    c.msr = msr::EE;
    c.pc = CODE;
    c.dec = u32::MAX;
    c.gpr[6] = 0x8000;
    c.set_code_memory(RAM as u32, 0, 0);
    c.use_jit = true;
    c.jit_warm = 0;
    let mut m = Ram(mem);
    c.run(&mut m, 2);
    assert_eq!(
        c.reservation.get(),
        Some(0x8000),
        "set by the compiled lwarx"
    );
    c.ext_irq = true;
    c.run(&mut m, 2);
    assert_eq!(c.srr0 & !3, CODE + 4, "taken at the b .");
    assert_eq!(c.cr >> 28, 0, "the handler's stwcx. failed");
    assert_eq!(c.reservation.get(), None);

    // Misaligned, both ways: the alignment exception (vector 0x600).
    let (c, _) = reservation_run(&[lwarx(3, 0, 6), 18 << 26], &[], 1, |c| c.gpr[6] = 0x8002);
    assert_eq!(c.pc, 0x600);
    let (c, _) = reservation_run(&[stwcx(3, 0, 6), 18 << 26], &[], 1, |c| c.gpr[6] = 0x8002);
    assert_eq!(c.pc, 0x600);
}

/// The reservation is saved as it always was (an `Option<u32>`).
#[test]
fn the_reservation_saves_as_an_option() {
    let mut r = crate::Reservation::default();
    r.set(0x1234);
    let bytes = postcard::to_allocvec(&r).unwrap();
    assert_eq!(bytes, postcard::to_allocvec(&Some(0x1234u32)).unwrap());
    let back: crate::Reservation = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back.get(), Some(0x1234));
    let none: crate::Reservation =
        postcard::from_bytes(&postcard::to_allocvec(&None::<u32>).unwrap()).unwrap();
    assert_eq!(none.get(), None);
}
