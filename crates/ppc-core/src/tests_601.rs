//! The PowerPC 601: its PVR, the POWER instructions and MQ, the real-time
//! clock, the unified BATs, and states.

use super::*;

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
}

fn d(op: u32, rd: u32, ra: u32, imm: i32) -> u32 {
    op << 26 | rd << 21 | ra << 16 | (imm as u32 & 0xFFFF)
}
fn x(rd: u32, ra: u32, rb: u32, xo: u32, rc: u32) -> u32 {
    31 << 26 | rd << 21 | ra << 16 | rb << 11 | xo << 1 | rc
}
fn mtspr(n: u32, rs: u32) -> u32 {
    x(rs, n & 31, n >> 5, 467, 0)
}
fn mfspr(rd: u32, n: u32) -> u32 {
    x(rd, n & 31, n >> 5, 339, 0)
}

/// A 601 (or `model`) in real mode with registers `regs` set and the
/// program at 0x1000, run to its end.
fn run_on(model: CpuModel, regs: &[(usize, u32)], prog: &[u32]) -> (Cpu, Ram) {
    let mut ram = Ram(vec![0; 1 << 20]);
    for (k, w) in prog.iter().enumerate() {
        ram.write32(0x1000 + 4 * k as u32, *w);
    }
    let mut c = Cpu::with_model(model);
    c.use_jit = false;
    c.msr = 0;
    c.pc = 0x1000;
    for &(r, v) in regs {
        c.gpr[r] = v;
    }
    c.run(&mut ram, prog.len() as u64);
    (c, ram)
}

fn run601(regs: &[(usize, u32)], prog: &[u32]) -> Cpu {
    run_on(CpuModel::Ppc601, regs, prog).0
}

#[test]
fn the_601_reads_its_pvr() {
    let c = Cpu::with_model(CpuModel::Ppc601);
    assert_eq!(c.read_spr(spr::PVR) >> 16, 1);
    assert!(!c.model.has_altivec());
}

#[test]
fn mul_and_div_go_through_mq() {
    let c = run601(
        &[(3, 0x1234_5678), (4, 0x100)],
        &[
            x(5, 3, 4, 107, 0),          // mul r5,r3,r4
            mfspr(6, spr::MQ),           // the low word
            x(7, 5, 4, 331, 0),          // div r7,r5,r4: (r5 || MQ) / r4
            mfspr(8, spr::MQ),           // the remainder
            x(9, 3, 4, 363, 0),          // divs r9,r3,r4
            mfspr(10, spr::MQ),          // its remainder
            x(11, 3, 4, 107 | 0x200, 1), // mulo. (overflows)
        ],
    );
    assert_eq!((c.gpr[5], c.gpr[6]), (0x12, 0x3456_7800));
    assert_eq!((c.gpr[7], c.gpr[8]), (0x1234_5678, 0));
    assert_eq!((c.gpr[9], c.gpr[10]), (0x12_3456, 0x78));
    assert_ne!(c.xer & 0xC000_0000, 0, "OV and SO");
    // CR0 describes the low word (MQ): positive.
    assert_eq!(c.cr >> 28 & 0xE, 4);
}

#[test]
fn division_by_zero_and_overflow_set_ov() {
    let c = run601(
        &[(3, 7), (4, 0)],
        &[
            x(5, 3, 4, 363 | 0x200, 0), // divso r5,r3,0
            mfspr(6, spr::MQ),
        ],
    );
    assert_eq!((c.gpr[5], c.gpr[6]), (u32::MAX, 7));
    assert_ne!(c.xer & 0x4000_0000, 0);
    let c = run601(
        &[(3, 0x8000_0000), (4, u32::MAX)],
        &[mtspr(spr::MQ, 0), x(5, 3, 4, 331 | 0x200, 0)], // MQ = r0 = 0
    );
    // (0x8000_0000 << 32 | 0) / -1 overflows.
    assert_eq!(c.gpr[5], 0x8000_0000);
    assert_ne!(c.xer & 0x4000_0000, 0);
}

#[test]
fn abs_nabs_doz_and_dozi() {
    let c = run601(
        &[(3, -9i32 as u32), (4, 5), (12, 0x8000_0000)],
        &[
            x(5, 3, 0, 360, 0),           // abs r5,r3
            x(6, 4, 0, 488, 0),           // nabs r6,r4
            x(7, 4, 3, 264, 0),           // doz r7,r4,r3: r4 > r3, 0
            x(8, 3, 4, 264, 0),           // doz r8,r3,r4: 5 - (-9)
            d(9, 9, 4, 20),               // dozi r9,r4,20
            d(9, 10, 4, 2),               // dozi r10,r4,2: 0
            x(11, 12, 0, 360 | 0x200, 0), // abso of the most negative
        ],
    );
    assert_eq!(c.gpr[5], 9);
    assert_eq!(c.gpr[6], -5i32 as u32);
    assert_eq!((c.gpr[7], c.gpr[8]), (0, 14));
    assert_eq!((c.gpr[9], c.gpr[10]), (15, 0));
    assert_eq!(c.gpr[11], 0x8000_0000);
    assert_ne!(c.xer & 0x4000_0000, 0);
}

#[test]
fn shifts_with_mq() {
    let c = run601(
        &[(3, 0x8000_00F1), (4, 4), (20, 0xFFFF_FFFF)],
        &[
            // (The X forms: rS first, then rA, the destination.)
            x(3, 5, 4, 153, 0), // sle r5,r3,r4: MQ = rotl 4
            mfspr(6, spr::MQ),
            x(3, 7, 4, 665, 0),  // sre r7,r3,r4
            mfspr(8, spr::MQ),   // rotr 4
            x(3, 9, 4, 921, 0),  // srea r9,r3,r4 (CA: one bits lost)
            mtspr(spr::MQ, 20),  // MQ = all ones
            x(3, 10, 4, 729, 0), // sreq r10: rotr under the mask, MQ above
            mtspr(spr::MQ, 20),
            x(3, 11, 4, 216, 0), // sllq
            x(3, 12, 2, 184, 0), // sliq r12,r3,2
            x(3, 13, 1, 952, 0), // sraiq r13,r3,1
        ],
    );
    assert_eq!(c.gpr[5], 0x0000_0F10);
    assert_eq!(c.gpr[6], 0x0000_0F18);
    assert_eq!(c.gpr[7], 0x0800_000F);
    assert_eq!(c.gpr[8], 0x1800_000F);
    assert_eq!(c.gpr[9], 0xF800_000F);
    assert_eq!(c.gpr[10], 0xF800_000F);
    assert_eq!(c.gpr[11], 0x0000_0F1F);
    assert_eq!(c.gpr[12], 0x0000_03C4);
    assert_eq!(c.gpr[13], 0xC000_0078);
    assert_ne!(c.xer & 0x2000_0000, 0, "sraiq lost a one bit");
}

#[test]
fn masks_rlmi_rrib_and_clcs() {
    let c = run601(
        &[
            (3, 4),
            (4, 11),
            (5, 0xFFFF_0000),
            (6, 0x1234_5678),
            (7, 0),
            (8, 8),
        ],
        &[
            x(3, 9, 4, 29, 0),                                           // maskg r9,r3,r4
            x(6, 7, 5, 541, 0),                                          // maskir r7,r6,r5
            22 << 26 | 6 << 21 | 10 << 16 | 8 << 11 | 24 << 6 | 31 << 1, // rlmi r10,r6,r8,24,31
            x(5, 11, 3, 537, 0),                                         // rrib r11,r5,r3
            x(12, 12, 0, 531, 0), // clcs r12,12 (the cache line)
        ],
    );
    assert_eq!(c.gpr[9], 0x0FF0_0000);
    assert_eq!(c.gpr[7], 0x1234_0000);
    assert_eq!(c.gpr[10] & 0xFF, 0x12);
    assert_eq!(c.gpr[11], 0x0800_0000);
    assert_eq!(c.gpr[12], 64);
}

#[test]
fn lscbx_stops_at_the_byte_it_looks_for() {
    let mut ram = Ram(vec![0; 1 << 20]);
    for (k, b) in b"Mac OS\0zz".iter().enumerate() {
        ram.0[0x2000 + k] = *b;
    }
    let prog = [x(5, 0, 3, 277, 1)]; // lscbx. r5,0,r3
    for (k, w) in prog.iter().enumerate() {
        ram.write32(0x1000 + 4 * k as u32, *w);
    }
    let mut c = Cpu::with_model(CpuModel::Ppc601);
    c.msr = 0;
    c.pc = 0x1000;
    c.gpr[3] = 0x2000;
    c.xer = 20; // up to 20 bytes, looking for 0
    c.run(&mut ram, 1);
    assert_eq!(c.gpr[5], u32::from_be_bytes(*b"Mac "));
    assert_eq!(c.gpr[6], u32::from_be_bytes([b'O', b'S', 0, 0]));
    assert_eq!(c.xer & 0x7F, 7);
    assert_eq!(c.cr >> 28 & 2, 2, "found");
}

#[test]
fn the_power_instructions_are_illegal_on_the_750() {
    let mut ram = Ram(vec![0; 1 << 20]);
    ram.write32(0x1000, x(5, 3, 4, 107, 0));
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = 0x1000;
    c.run(&mut ram, 1);
    assert_eq!(c.pc, vector::PROGRAM);
}

#[test]
fn the_real_time_clock_counts_seconds_and_nanoseconds() {
    let mut c = Cpu::with_model(CpuModel::Ppc601);
    c.write_spr(spr::RTCU_W, 100);
    c.write_spr(spr::RTCL_W, 500_000_000);
    assert_eq!(c.read_spr(spr::RTCU_R), 100);
    assert_eq!(c.read_spr(spr::RTCL_R), 500_000_000);
    // A second of ticks later: 101 s, the same nanoseconds.
    c.tb += RTC_601_HZ;
    assert_eq!(c.rtc_601(), (101, 500_000_000));
    // RTCL wraps into RTCU, in steps of 128 ns.
    c.tb += RTC_601_HZ / 2 + 1;
    assert_eq!(c.rtc_601(), (102, 128));
    // The decrementer reads at 6 as well as 22.
    c.dec = 1234;
    assert_eq!(c.read_spr(spr::DEC_R), 1234);
    // Written in supervisor mode, read in user mode (SPRs 4 and 5 are not
    // privileged).
    let (c, _) = run_on(
        CpuModel::Ppc601,
        &[],
        &[d(14, 3, 0, 7), mtspr(spr::RTCU_W, 3)],
    );
    assert_eq!(c.rtc_601().0, 7);
    let mut ram = Ram(vec![0; 1 << 20]);
    ram.write32(0x1000, mfspr(4, spr::RTCU_R));
    ram.write32(0x1004, mfspr(5, spr::RTCL_R));
    let mut c = Cpu::with_model(CpuModel::Ppc601);
    c.use_jit = false;
    c.msr = msr::PR;
    c.pc = 0x1000;
    c.tb = 3 * RTC_601_HZ + 10;
    c.tb_div = 1_000_000; // (no tick while it runs)
    c.run(&mut ram, 2);
    assert_eq!((c.gpr[4], c.gpr[5], c.pc), (3, 1280, 0x1008));
}

/// The 601's decrementer counts nanoseconds: 128 for each tick of the
/// real-time clock, with no low seven bits. The PDM ROM's clock
/// measurement depends on it. The 750's counts ticks. Both the
/// interpreter and compiled code.
#[test]
fn the_601s_decrementer_counts_nanoseconds() {
    for jit in [false, true] {
        // 0x1000: sixteen `addi r5,r5,1`, then a branch to itself.
        let mut ram = Ram(vec![0; 1 << 20]);
        for k in 0..16 {
            ram.write32(0x1000 + 4 * k, d(14, 5, 5, 1));
        }
        ram.write32(0x1040, 0x4800_0000);
        let mut c = Cpu::with_model(CpuModel::Ppc601);
        c.use_jit = jit;
        c.pc = 0x1000;
        c.tb_div = 4;
        // The low seven bits are not kept.
        c.write_spr(spr::DEC, 1000);
        assert_eq!(c.read_spr(spr::DEC_R), 896, "jit {jit}");
        c.write_spr(spr::DEC, 128 * 10);
        c.run(&mut ram, 12);
        assert_eq!(c.read_spr(spr::DEC_R), 128 * 7, "three ticks, jit {jit}");
        assert!(!c.dec_pending);
        // Through zero: the interrupt is asked for at the eleventh tick.
        c.run(&mut ram, 28);
        assert_eq!(c.read_spr(spr::DEC_R), 0, "jit {jit}");
        assert!(!c.dec_pending, "jit {jit}");
        c.run(&mut ram, 4);
        assert_eq!(c.read_spr(spr::DEC_R), 0u32.wrapping_sub(128), "jit {jit}");
        assert!(c.dec_pending, "jit {jit}");

        let mut c = Cpu::with_model(CpuModel::Ppc750);
        c.use_jit = jit;
        c.pc = 0x1000;
        c.tb_div = 4;
        c.write_spr(spr::DEC, 1000);
        c.run(&mut ram, 12);
        assert_eq!(c.read_spr(spr::DEC), 997, "jit {jit}");
    }
}

/// A divider that is a fraction: 8.64 instructions a tick (the PDM's 601
/// at 60 MHz) are 100 ticks in 864 instructions, each tick after 8 or 9,
/// and waiting for memory (`Cpu::stall`) counts in the same units. The
/// interpreter and compiled code.
#[test]
fn the_time_base_can_tick_at_a_fraction_of_an_instruction() {
    for jit in [false, true] {
        let mut ram = Ram(vec![0; 1 << 20]);
        for k in 0..16 {
            ram.write32(0x1000 + 4 * k, d(14, 5, 5, 1));
        }
        ram.write32(0x1040, 0x4BFF_FFC0); // b 0x1000
        let mut c = Cpu::with_model(CpuModel::Ppc601);
        c.use_jit = jit;
        c.pc = 0x1000;
        (c.tb_div, c.tb_step) = (8640, 1000);
        c.write_spr(spr::DEC, 128 * 1000);
        let mut last = 0;
        for n in 1..=864u64 {
            c.run(&mut ram, 1);
            if c.tb > last {
                assert_eq!(c.tb, last + 1);
                assert_eq!(n, (c.tb * 864).div_ceil(100), "tick {} jit {jit}", c.tb);
                last = c.tb;
            }
        }
        assert_eq!(c.tb, 100, "jit {jit}");
        c.run(&mut ram, 86_400);
        assert_eq!(c.tb, 10_100, "jit {jit}");
        assert!(c.dec_pending, "jit {jit}");
        // Ten ticks and a half of waiting, then the half.
        c.stall(90_720);
        assert_eq!(c.tb, 10_110);
        c.stall(4_320);
        assert_eq!(c.tb, 10_111);
        assert_eq!(c.instructions, 864 + 86_400);
    }
}

#[test]
fn a_601_bat_translates_fetches_and_data_with_its_keys() {
    let mut c = Cpu::with_model(CpuModel::Ppc601);
    c.use_jit = false;
    let mut ram = Ram(vec![0; 4 << 20]);
    // BAT 0: effective 0x4000_0000 (1 MB block: mask 0b111) to physical
    // 0x0010_0000; Ks = 0 (supervisor key 0: read/write whatever PP),
    // Ku = 1 with PP = 1 (user: read only).
    c.write_spr(528, 0x4000_0000 | 4 | 1);
    c.write_spr(529, 0x0010_0000 | 0x40 | 0x07);
    c.msr = msr::IR | msr::DR;
    let pa = c.translate(&mut ram, 0x400F_FFFC, Access::Read);
    assert_eq!(pa, Some(0x001F_FFFC));
    assert_eq!(
        c.translate(&mut ram, 0x4000_1000, Access::Fetch),
        Some(0x0010_1000),
        "fetches too: the 601's BATs are unified"
    );
    assert_eq!(
        c.translate(&mut ram, 0x4000_1000, Access::Write),
        Some(0x0010_1000)
    );
    assert_eq!(
        c.translate(&mut ram, 0x4010_0000, Access::Read),
        None,
        "past the block"
    );
    c.msr |= msr::PR;
    assert_eq!(
        c.translate(&mut ram, 0x4000_1000, Access::Read),
        Some(0x0010_1000)
    );
    assert_eq!(
        c.translate(&mut ram, 0x4000_1000, Access::Write),
        None,
        "the user key with PP 1 is read-only"
    );
    // Invalid (V clear): no translation.
    c.msr &= !msr::PR;
    c.write_spr(529, 0x0010_0000 | 0x07);
    assert_eq!(c.translate(&mut ram, 0x4000_1000, Access::Read), None);
    // The data BATs do not exist on the 601.
    c.write_spr(536, 0xFFFF_FFFF);
    assert_eq!(c.read_spr(536), 0);
}

#[test]
fn a_memory_forced_io_segment_comes_before_the_bats() {
    let mut c = Cpu::with_model(CpuModel::Ppc601);
    c.use_jit = false;
    let mut ram = Ram(vec![0; 1 << 20]);
    // A BAT over segment 5 that the segment must win against.
    c.write_spr(528, 0x5000_0000);
    c.write_spr(529, 0x0010_0000 | 0x40 | 0x3F);
    // T set, bus unit ID 0x7F: memory-forced I/O, as the PDM ROM sets
    // segments 0, 1 and 5.
    c.sr[5] = 0x87F0_0005;
    c.sr[6] = 0x87F0_0004;
    c.msr = msr::IR | msr::DR;
    c.flush_tlb();
    for kind in [Access::Read, Access::Write, Access::Fetch] {
        assert_eq!(c.translate(&mut ram, 0x50F3_2028, kind), Some(0x50F3_2028));
    }
    // The segment's low four bits make the top of the address.
    assert_eq!(
        c.translate(&mut ram, 0x6000_1234, Access::Read),
        Some(0x4000_1234)
    );
    // Another bus unit ID is a direct-store segment: a fault.
    c.sr[7] = 0x8000_0007;
    assert_eq!(c.translate(&mut ram, 0x7000_0000, Access::Read), None);
}

#[test]
fn a_601_state_round_trips() {
    let (mut c, _) = run_on(
        CpuModel::Ppc601,
        &[(3, 6), (4, 7)],
        &[x(5, 3, 4, 107, 0), mtspr(528, 3)],
    );
    c.tb = 12_345_678;
    let bytes = postcard::to_stdvec(&c).unwrap();
    let back: Cpu = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back.model, CpuModel::Ppc601);
    assert_eq!(back.mq(), 42);
    assert_eq!(back.ibat[0][0], 6);
    assert_eq!(back.rtc_601(), c.rtc_601());
}
