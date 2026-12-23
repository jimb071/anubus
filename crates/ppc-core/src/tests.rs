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

// Instruction encoders.
fn d(op: u32, rd: u32, ra: u32, imm: i32) -> u32 {
    op << 26 | rd << 21 | ra << 16 | (imm as u32 & 0xFFFF)
}
fn x(op: u32, rd: u32, ra: u32, rb: u32, xo: u32, rc: u32) -> u32 {
    op << 26 | rd << 21 | ra << 16 | rb << 11 | xo << 1 | rc
}
fn li(rd: u32, v: i32) -> u32 {
    d(14, rd, 0, v)
}
fn lis(rd: u32, v: i32) -> u32 {
    d(15, rd, 0, v)
}
fn mtspr(n: u32, rs: u32) -> u32 {
    x(31, rs, n & 31, n >> 5, 467, 0)
}
fn mfspr(rd: u32, n: u32) -> u32 {
    x(31, rd, n & 31, n >> 5, 339, 0)
}
fn rlwinm(ra: u32, rs: u32, sh: u32, mb: u32, me: u32, rc: u32) -> u32 {
    21 << 26 | rs << 21 | ra << 16 | sh << 11 | mb << 6 | me << 1 | rc
}
const BLR: u32 = 19 << 26 | 0x14 << 21 | 16 << 1;
const RFI: u32 = 19 << 26 | 50 << 1;

/// A CPU in real mode with the program at `base` and 1 MB of RAM.
fn machine(prog: &[u32]) -> (Cpu, Ram) {
    let mut ram = Ram(vec![0; 1 << 20]);
    for (k, w) in prog.iter().enumerate() {
        ram.write32(0x1000 + 4 * k as u32, *w);
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = 0x1000;
    (c, ram)
}

fn run(prog: &[u32]) -> Cpu {
    let (mut c, mut r) = machine(prog);
    c.run(&mut r, prog.len() as u64);
    c
}

#[test]
fn reset_state_is_the_750_power_on_state() {
    let c = Cpu::new();
    assert_eq!(c.pc, 0xFFF0_0100);
    assert_eq!(c.msr, msr::IP);
    assert_eq!(c.read_spr(spr::PVR), 0x0008_0202);
}

#[test]
fn integer_immediates_and_logic() {
    let c = run(&[
        li(3, -5),
        lis(4, 0x1234),
        d(24, 4, 4, 0x5678),    // ori r4,r4,0x5678
        d(28, 4, 5, 0x00FF),    // andi. r5,r4,0xFF
        d(12, 6, 3, 10),        // addic r6,r3,10
        x(31, 4, 7, 3, 316, 0), // xor r7,r4,r3
        d(7, 8, 3, 3),          // mulli r8,r3,3
    ]);
    assert_eq!(c.gpr[3], 0xFFFF_FFFB);
    assert_eq!(c.gpr[4], 0x1234_5678);
    assert_eq!(c.gpr[5], 0x78);
    assert_eq!(c.gpr[6], 5);
    assert_eq!(c.xer & 0x2000_0000, 0x2000_0000, "addic -5+10 carries");
    assert_eq!(c.gpr[7], 0x1234_5678 ^ 0xFFFF_FFFB);
    assert_eq!(c.gpr[8], (-15i32) as u32);
    assert_eq!(c.cr_field(0), 4, "andi. of a positive result: GT");
}

#[test]
fn add_subtract_carry_and_overflow() {
    let c = run(&[
        lis(3, 0x7FFF),
        d(24, 3, 3, 0xFFFF), // r3 = 0x7FFFFFFF
        li(4, 1),
        x(31, 5, 3, 4, 266 | 0x200, 1), // addo. r5,r3,r4
        li(6, 0),
        x(31, 7, 6, 4, 8, 0),   // subfc r7,r6,r4  (r4 - r6)
        x(31, 8, 4, 4, 136, 0), // subfe r8,r4,r4 -> !1 + 1 + CA
        x(31, 9, 3, 0, 104, 0), // neg r9,r3
    ]);
    assert_eq!(c.gpr[5], 0x8000_0000);
    assert_eq!(c.xer & 0xC000_0000, 0xC000_0000, "OV and SO");
    assert_eq!(c.cr_field(0), 8 | 1, "LT and SO");
    assert_eq!(c.gpr[7], 1);
    assert_eq!(c.gpr[9], 0x8000_0001);
}

#[test]
fn multiply_divide_and_shifts() {
    let c = run(&[
        lis(3, 0x8000), // 0x80000000
        li(4, 2),
        x(31, 5, 3, 4, 235, 0), // mullw
        x(31, 6, 3, 4, 75, 0),  // mulhw  = -1
        x(31, 7, 3, 4, 11, 0),  // mulhwu = 1
        li(8, -7),
        x(31, 9, 8, 4, 491, 0),  // divw -7/2 = -3
        x(31, 10, 8, 4, 459, 0), // divwu
        x(31, 8, 11, 4, 792, 0), // sraw -7>>2 = -2, CA
        x(31, 3, 12, 4, 536, 0), // srw 0x80000000 >> 2
        x(31, 3, 13, 4, 24, 0),  // slw -> 0
        x(31, 8, 14, 0, 26, 0),  // cntlzw -7 = 0
        x(31, 3, 15, 0, 26, 0),  // cntlzw 0x80000000 = 0
    ]);
    assert_eq!(c.gpr[5], 0);
    assert_eq!(c.gpr[6], 0xFFFF_FFFF);
    assert_eq!(c.gpr[7], 1);
    assert_eq!(c.gpr[9] as i32, -3);
    assert_eq!(c.gpr[10], 0xFFFF_FFF9 / 2);
    assert_eq!(c.gpr[11] as i32, -2);
    assert_eq!(c.xer & 0x2000_0000, 0x2000_0000);
    assert_eq!(c.gpr[12], 0x2000_0000);
    assert_eq!(c.gpr[13], 0);
}

#[test]
fn rotate_and_mask_instructions() {
    let c = run(&[
        lis(3, 0x1234),
        d(24, 3, 3, 0x5678),
        rlwinm(4, 3, 8, 24, 31, 0), // (x rotl 8) & 0xFF = 0x12
        rlwinm(5, 3, 0, 0, 15, 0),  // high half
        rlwinm(6, 3, 4, 28, 3, 0),  // wrapping mask 0xF000000F
        li(7, 0),
        21 << 26 | 3 << 21 | 7 << 16 | 16 << 11 | 16 << 6 | 31 << 1, // rlwinm r7,r3,16,16,31
        20 << 26 | 3 << 21 | 7 << 16 | 8 << 11 | 24 << 6 | 31 << 1,  // rlwimi r7,r3,8,24,31
    ]);
    assert_eq!(c.gpr[4], 0x12);
    assert_eq!(c.gpr[5], 0x1234_0000);
    assert_eq!(c.gpr[6], 0x2000_0001);
    assert_eq!(c.gpr[7] & 0xFF, 0x12);
    assert_eq!(rot_mask_for_test(28, 3), 0xF000_000F);
}

fn rot_mask_for_test(mb: u32, me: u32) -> u32 {
    crate::exec::rot_mask(mb, me)
}

#[test]
fn compares_set_the_condition_register() {
    let c = run(&[
        li(3, -1),
        li(4, 1),
        x(31, 0, 3, 4, 0, 0),       // cmp cr0,r3,r4: signed LT
        x(31, 2 << 2, 3, 4, 32, 0), // cmpl cr2,r3,r4: unsigned GT
        d(11, 1 << 2, 4, 1),        // cmpi cr1,r4,1: EQ
    ]);
    assert_eq!(c.cr_field(0), 8);
    assert_eq!(c.cr_field(2), 4);
    assert_eq!(c.cr_field(1), 2);
}

#[test]
fn branches_link_and_counter_loops() {
    // r3 = 0; ctr = 5; loop: r3 += 2; bdnz loop; blr-less end
    let prog = [
        li(3, 0),
        li(4, 5),
        mtspr(9, 4),
        d(14, 3, 3, 2),                                // addi r3,r3,2
        16 << 26 | 16 << 21 | (-4i32 as u32 & 0xFFFC), // bdnz -4
        18 << 26 | 8 | 1,                              // bl +8
        li(9, 99),                                     // skipped
        li(10, 7),
    ];
    let (mut c, mut r) = machine(&prog);
    c.run(&mut r, 3 + 10 + 2);
    assert_eq!(c.gpr[3], 10);
    assert_eq!(c.ctr, 0);
    assert_eq!(c.lr, 0x1000 + 6 * 4);
    assert_eq!(c.gpr[9], 0);
    assert_eq!(c.gpr[10], 7);
}

#[test]
fn conditional_branch_and_blr() {
    let prog = [
        li(3, 0),
        d(11, 0, 3, 0),                    // cmpi cr0,r3,0 -> EQ
        16 << 26 | 12 << 21 | 2 << 16 | 8, // beq +8 (BO=12, BI=2)
        li(4, 1),                          // skipped
        li(5, 2),
        18 << 26 | 8 | 1, // bl +8
        li(6, 3),         // after return? no: skipped by the callee's blr
        BLR,
    ];
    let (mut c, mut r) = machine(&prog);
    c.run(&mut r, 6);
    assert_eq!(c.gpr[4], 0);
    assert_eq!(c.gpr[5], 2);
    assert_eq!(
        c.pc,
        0x1000 + 6 * 4,
        "blr returned to the instruction after bl"
    );
}

#[test]
fn condition_register_logic_and_moves() {
    let c = run(&[
        lis(3, 0x0200),
        d(24, 3, 3, 0x1234),
        31 << 26 | 3 << 21 | 0xFF << 12 | 144 << 1, // mtcrf 0xFF,r3
        x(31, 4, 0, 0, 19, 0),                      // mfcr r4
        19 << 26 | 6 << 21 | 6 << 16 | 6 << 11 | 193 << 1, // crxor 6,6,6 (clear bit)
        x(31, 5, 0, 0, 19, 0),                      // mfcr r5
    ]);
    assert_eq!(c.gpr[4], 0x0200_1234);
    assert_eq!(c.gpr[5], 0x0000_1234);
}

#[test]
fn loads_and_stores_including_byte_reversed() {
    let c = {
        let prog = [
            lis(3, 0x0001), // r3 = 0x10000
            lis(4, 0x1122),
            d(24, 4, 4, 0x3344),    // r4 = 0x11223344
            d(36, 4, 3, 0),         // stw r4,0(r3)
            d(32, 5, 3, 0),         // lwz r5
            d(34, 6, 3, 0),         // lbz r6 = 0x11
            d(40, 7, 3, 2),         // lhz r7 = 0x3344
            d(42, 8, 3, 2),         // lha r8
            x(31, 9, 0, 3, 534, 0), // lwbrx r9,0,r3 = 0x44332211
            x(31, 9, 0, 3, 534, 0),
            d(37, 4, 3, 8),          // stwu r4,8(r3)
            x(31, 10, 0, 3, 790, 0), // lhbrx r10,0,r3 (after update r3=0x10008)
            d(46, 28, 3, 0),         // lmw r28,0(r3): r28..r31 from 0x10008
        ];
        let (mut c, mut r) = machine(&prog);
        r.write32(0x10008 + 4, 0xAABB_CCDD);
        c.run(&mut r, prog.len() as u64);
        c
    };
    assert_eq!(c.gpr[5], 0x1122_3344);
    assert_eq!(c.gpr[6], 0x11);
    assert_eq!(c.gpr[7], 0x3344);
    assert_eq!(c.gpr[8], 0x3344);
    assert_eq!(c.gpr[9], 0x4433_2211);
    assert_eq!(c.gpr[3], 0x10008);
    assert_eq!(c.gpr[10], 0x2211);
    assert_eq!(c.gpr[28], 0x1122_3344);
    assert_eq!(c.gpr[29], 0xAABB_CCDD);
}

#[test]
fn lwarx_stwcx_and_string_moves() {
    let prog = [
        lis(3, 0x0001),
        li(4, 0x55),
        x(31, 5, 0, 3, 20, 0),  // lwarx r5,0,r3
        x(31, 4, 0, 3, 150, 1), // stwcx. r4,0,r3 succeeds
        x(31, 4, 0, 3, 150, 1), // stwcx. again fails (reservation gone)
        // stswi r4,r3,3 would store from r4's bytes; load them back with lswi
        x(31, 8, 3, 3, 597, 0), // lswi r8,r3,3 (NB=3)
    ];
    let (mut c, mut r) = machine(&prog);
    c.run(&mut r, 4);
    assert_eq!(c.cr_field(0), 2, "first stwcx. succeeded");
    c.run(&mut r, 1);
    assert_eq!(c.cr_field(0), 0, "second one failed");
    c.run(&mut r, 1);
    assert_eq!(c.gpr[8], 0x0000_0000, "00 00 00 of the stored 0x55 word");
    assert_eq!(r.read32(0x10000), 0x55);
}

#[test]
fn page_crossing_accesses_work_byte_by_byte() {
    let prog = [
        lis(3, 0x0001),
        d(24, 3, 3, 0x0FFE),
        li(4, 0x7A),
        d(44, 4, 3, 0),
        d(32, 5, 3, 0),
    ];
    let (mut c, mut r) = machine(&prog);
    c.run(&mut r, 5);
    assert_eq!(r.read8(0x10FFE), 0x00);
    assert_eq!(r.read8(0x10FFF), 0x7A);
    assert_eq!(c.gpr[5] >> 16, 0x007A);
}

#[test]
fn spr_moves_and_the_time_base() {
    let (mut c, mut r) = machine(&[
        li(3, 0x1234),
        mtspr(spr::SPRG0 + 1, 3),
        mfspr(4, spr::SPRG0 + 1),
        mfspr(5, spr::PVR),
        mtspr(spr::HID0, 3),
        mfspr(6, spr::HID0),
        x(31, 7, 12, 8, 371, 0), // mftb r7 (TBL = 268: low 5 bits 12, high 8)
    ]);
    c.tb_div = 1;
    c.run(&mut r, 7);
    assert_eq!(c.gpr[4], 0x1234);
    assert_eq!(c.gpr[5], 0x0008_0202);
    assert_eq!(c.gpr[6], 0x1234);
    assert_eq!(c.gpr[7], 7, "TBL was read by the seventh instruction");
}

#[test]
fn system_call_and_rfi_round_trip() {
    let (mut c, mut r) = machine(&[17 << 26 | 2, li(3, 1)]);
    // The handler at 0xC00 returns with rfi.
    r.write32(0xC00, RFI);
    c.msr = msr::EE | msr::FP | msr::ME;
    c.step(&mut r);
    assert_eq!(c.pc, 0xC00);
    assert_eq!(c.srr0, 0x1004);
    assert_eq!(c.msr, msr::ME, "everything but ME cleared");
    assert_eq!(c.srr1 & msr::EE, msr::EE);
    c.step(&mut r); // rfi
    assert_eq!(c.pc, 0x1004);
    assert_eq!(c.msr, msr::EE | msr::FP | msr::ME);
}

#[test]
fn program_exceptions_trap_illegal_and_privileged() {
    // tweq r3,r3
    let (mut c, mut r) = machine(&[x(31, 4, 3, 3, 4, 0)]);
    c.step(&mut r);
    assert_eq!(
        (c.pc, c.srr0, c.srr1 & program::TRAP),
        (0x700, 0x1000, program::TRAP)
    );
    // illegal opcode 0
    let (mut c, mut r) = machine(&[0]);
    c.step(&mut r);
    assert_eq!(c.pc, 0x700);
    assert_eq!(c.srr1 & program::ILLEGAL, program::ILLEGAL);
    // mtmsr in user mode
    let (mut c, mut r) = machine(&[x(31, 3, 0, 0, 146, 0)]);
    c.msr = msr::PR;
    c.step(&mut r);
    assert_eq!(c.pc, 0x700);
    assert_eq!(c.srr1 & program::PRIVILEGED, program::PRIVILEGED);
}

#[test]
fn fp_unavailable_until_msr_fp_is_set_and_ip_moves_the_vectors() {
    let (mut c, mut r) = machine(&[d(50, 1, 3, 0)]); // lfd f1,0(r3)
    c.step(&mut r);
    assert_eq!(c.pc, 0x800);
    let (mut c, mut r) = machine(&[0]);
    c.msr = msr::IP;
    c.step(&mut r);
    assert_eq!(c.pc, 0xFFF0_0700);
}

#[test]
fn every_exception_has_its_vector() {
    let mut c = Cpu::new();
    c.msr = 0;
    for (v, want) in [
        (vector::MACHINE_CHECK, 0x200),
        (vector::DSI, 0x300),
        (vector::ISI, 0x400),
        (vector::EXTERNAL, 0x500),
        (vector::ALIGNMENT, 0x600),
        (vector::PROGRAM, 0x700),
        (vector::FP_UNAVAILABLE, 0x800),
        (vector::DECREMENTER, 0x900),
        (vector::SYSCALL, 0xC00),
    ] {
        c.exception(v, 0x1234, 0);
        assert_eq!(c.pc, want);
    }
    c.system_reset();
    assert_eq!(c.pc, 0x100);
}

/// Memory with an interrupt controller that can say its line is down.
struct Line {
    ram: Ram,
    up: bool,
    asked: u32,
}

impl Bus for Line {
    fn read8(&mut self, pa: u32) -> u8 {
        self.ram.read8(pa)
    }
    fn write8(&mut self, pa: u32, v: u8) {
        self.ram.write8(pa, v);
    }
    fn external_interrupt(&mut self) -> bool {
        self.asked += 1;
        self.up
    }
}

#[test]
fn an_external_interrupt_whose_line_went_away_is_not_taken() {
    for jit in [false, true] {
        let (mut c, ram) = machine(&[li(3, 1), li(4, 2), li(5, 3), li(6, 4)]);
        c.use_jit = jit;
        let mut bus = Line {
            ram,
            up: false,
            asked: 0,
        };
        // Masked: nobody is asked.
        c.ext_irq = true;
        c.run(&mut bus, 1);
        assert_eq!((c.pc, bus.asked, c.ext_irq), (0x1004, 0, true));
        // About to be taken, but the line is down: the instruction runs.
        c.msr |= msr::EE;
        c.run(&mut bus, 1);
        assert_eq!(
            (c.pc, bus.asked, c.ext_irq),
            (0x1008, 1, false),
            "jit {jit}"
        );
        assert_eq!(c.gpr[4], 2);
        c.run(&mut bus, 1);
        assert_eq!((c.pc, bus.asked), (0x100C, 1), "not asked again");
        // The decrementer's interrupt is still taken when the line is down.
        c.ext_irq = true;
        c.dec_pending = true;
        c.run(&mut bus, 1);
        assert_eq!((c.pc, bus.asked, c.ext_irq), (0x900, 2, false));
        assert!(!c.dec_pending);
        // And the external one when it is up.
        c.msr |= msr::EE;
        c.pc = 0x100C;
        c.ext_irq = true;
        bus.up = true;
        c.run(&mut bus, 1);
        assert_eq!((c.pc, c.srr0, bus.asked), (0x500, 0x100C, 3));
        assert!(c.ext_irq, "the machine lowers it");
    }
}

#[test]
fn external_interrupt_and_decrementer_need_ee() {
    let (mut c, mut r) = machine(&[li(3, 1), li(4, 2), li(5, 3)]);
    c.ext_irq = true;
    c.step(&mut r);
    assert_eq!(c.pc, 0x1004, "masked while EE is clear");
    c.msr |= msr::EE;
    c.step(&mut r);
    assert_eq!(c.pc, 0x500);
    assert_eq!(c.srr0, 0x1004);
    assert_eq!(c.msr & msr::EE, 0);
    // Decrementer: expires after wrapping through zero.
    let (mut c, mut r) = machine(&[li(3, 1); 8]);
    c.tb_div = 1;
    c.dec = 2;
    c.msr |= msr::EE;
    c.run(&mut r, 3);
    assert_eq!(c.pc, 0x900, "dec 2,1,0 -> wraps on the fourth tick");
}

/// The decrementer interrupt is requested when the register's top bit
/// goes from 0 to 1, also when software writes such a value: the Mac OS
/// 9.2.2 kernel writes a negative count when a timer's deadline has
/// already passed and waits for the interrupt (it idled for ever when the
/// write did nothing).
#[test]
fn writing_a_negative_count_to_the_decrementer_requests_its_interrupt() {
    // li r3,-5; mtdec r3; then two more instructions.
    let prog = [li(3, -5), mtspr(spr::DEC, 3), li(4, 1), li(5, 2)];
    let (mut c, mut r) = machine(&prog);
    c.tb_div = 1000;
    c.dec = 1_000_000;
    c.msr |= msr::EE;
    c.run(&mut r, 3);
    assert_eq!(c.pc, 0x900, "taken before the next instruction");
    assert_eq!(c.srr0, 0x1008);
    assert_eq!(c.dec, 0xFFFF_FFFB, "the register holds what was written");
    // With interrupts off it stays pending until they are enabled.
    let (mut c, mut r) = machine(&prog);
    c.tb_div = 1000;
    c.dec = 5;
    c.run(&mut r, 4);
    assert_eq!(c.pc, 0x1010, "masked");
    c.msr |= msr::EE;
    c.step(&mut r);
    assert_eq!(c.pc, 0x900);
    // A positive count requests nothing, and neither does a negative one
    // written over a negative one (no 0 to 1 transition).
    let (mut c, mut r) = machine(&[li(3, 100), mtspr(spr::DEC, 3), li(4, 1)]);
    c.tb_div = 1000;
    c.dec = 7;
    c.msr |= msr::EE;
    c.run(&mut r, 3);
    assert_eq!(c.pc, 0x100C);
    let (mut c, mut r) = machine(&prog);
    c.tb_div = 1000;
    c.dec = 0xFFFF_0000;
    c.msr |= msr::EE;
    c.run(&mut r, 4);
    assert_eq!(c.pc, 0x1010);
    // Counting through zero still does, once.
    let (mut c, mut r) = machine(&[li(3, 1); 8]);
    c.tb_div = 1;
    c.dec = 0;
    c.msr |= msr::EE;
    c.step(&mut r);
    assert_eq!(c.pc, 0x900);
    assert_eq!(c.dec, 0xFFFF_FFFF);
}

#[test]
fn alignment_exception_for_lmw_and_lwarx() {
    let (mut c, mut r) = machine(&[li(3, 2), x(31, 4, 0, 3, 20, 0)]);
    c.run(&mut r, 2);
    assert_eq!(c.pc, 0x600);
    assert_eq!(c.dar, 2);
}

// ---- MMU ---------------------------------------------------------------

#[test]
fn bat_translation_and_protection() {
    let (mut c, mut r) = machine(&[]);
    // DBAT0: effective 0x8000_0000, BL=1 -> a 256 KB block, RW, to 0x0004_0000.
    c.dbat[0] = [0x8000_0000 | 1 << 2 | 2, 0x0004_0000 | 2];
    c.msr = msr::DR;
    r.write32(0x4_0010, 0xCAFE_F00D);
    assert_eq!(c.load(&mut r, 0x8000_0010, 4), Ok(0xCAFE_F00D));
    assert_eq!(c.load(&mut r, 0x8003_FFFC, 4), Ok(r.read32(0x7_FFFC)));
    // Outside the block: no BAT and no page table -> DSI no-PTE.
    let e = c.load(&mut r, 0x8004_0000, 4).unwrap_err();
    assert_eq!(
        e,
        Exc::Dsi {
            dar: 0x8004_0000,
            dsisr: 0x4000_0000
        }
    );
    // Read-only BAT refuses stores with a protection fault.
    c.dbat[0][1] = 0x0004_0000 | 1;
    let e = c.store(&mut r, 0x8000_0000, 4, 1).unwrap_err();
    assert_eq!(
        e,
        Exc::Dsi {
            dar: 0x8000_0000,
            dsisr: 0x0800_0000 | 0x0200_0000
        }
    );
    // User mode needs Vp.
    c.msr |= msr::PR;
    assert!(c.load(&mut r, 0x8000_0000, 4).is_err());
    c.dbat[0][0] |= 1;
    assert!(c.load(&mut r, 0x8000_0000, 4).is_ok());
}

#[test]
fn instruction_fetch_uses_the_ibats() {
    let (mut c, mut r) = machine(&[]);
    r.write32(0x4000, li(3, 9));
    c.ibat[1] = [0xF000_0000 | 2, 1];
    c.msr = msr::IR;
    c.pc = 0xF000_4000;
    c.step(&mut r);
    assert_eq!(c.gpr[3], 9);
    c.pc = 0xE000_0000;
    c.step(&mut r);
    assert_eq!((c.pc, c.srr1 & 0x4000_0000), (0x400, 0x4000_0000), "ISI");
}

/// Install a one-page mapping `ea -> pa` in the hashed page table at 0x8_0000.
fn map_page(c: &mut Cpu, r: &mut Ram, ea: u32, pa: u32, vsid: u32, pp: u32) {
    c.sdr1 = 0x0008_0000; // 64 KB table (HTABMASK 0)
    c.sr[(ea >> 28) as usize] = vsid;
    let page = (ea >> 12) & 0xFFFF;
    let hash = (vsid & 0x7_FFFF) ^ page;
    let pteg = 0x8_0000 | ((hash << 6) & 0xFFFF);
    let api = (ea >> 22) & 0x3F;
    r.write32(pteg, 0x8000_0000 | vsid << 7 | api);
    r.write32(pteg + 4, (pa & 0xFFFF_F000) | pp);
}

#[test]
fn hashed_page_table_translation_sets_referenced_and_changed() {
    let (mut c, mut r) = machine(&[]);
    c.msr = msr::DR;
    map_page(&mut c, &mut r, 0x1234_5000, 0x0003_0000, 0x00_1234, 2);
    r.write32(0x3_0008, 0x1357_9BDF);
    assert_eq!(c.load(&mut r, 0x1234_5008, 4), Ok(0x1357_9BDF));
    let pte1 = r.read32(0x8_0000 + (((0x1234 ^ 0x2345) << 6) & 0xFFFF) + 4);
    assert_eq!(pte1 & 0x180, 0x100, "R set, C clear after a load");
    c.store(&mut r, 0x1234_5010, 4, 7).unwrap();
    let pte1 = r.read32(0x8_0000 + (((0x1234 ^ 0x2345) << 6) & 0xFFFF) + 4);
    assert_eq!(pte1 & 0x180, 0x180);
    assert_eq!(r.read32(0x3_0010), 7);
    // Unmapped page: DSI.
    assert!(c.load(&mut r, 0x1234_9000, 4).is_err());
}

#[test]
fn secondary_hash_and_key_protection() {
    let (mut c, mut r) = machine(&[]);
    c.msr = msr::DR;
    let (ea, vsid) = (0x2000_3000u32, 0x00_0042u32);
    c.sdr1 = 0x0008_0000;
    c.sr[2] = vsid | 0x4000_0000; // Ks = 1: supervisor keyed
    let page = (ea >> 12) & 0xFFFF;
    let hash = !((vsid & 0x7_FFFF) ^ page) & 0x7_FFFF;
    let pteg = 0x8_0000 | ((hash << 6) & 0xFFFF);
    r.write32(
        pteg + 8,
        0x8000_0000 | vsid << 7 | 1 << 6 | ((ea >> 22) & 0x3F),
    );
    r.write32(pteg + 12, 0x0004_0000 | 1); // PP = 1: read-only with key 1
    assert!(c.load(&mut r, ea, 4).is_ok());
    let e = c.store(&mut r, ea, 4, 1).unwrap_err();
    assert!(matches!(e, Exc::Dsi { dsisr, .. } if dsisr & 0x0800_0000 != 0));
}

#[test]
fn direct_store_segments_fault_and_no_execute_blocks_fetch() {
    let (mut c, mut r) = machine(&[]);
    c.msr = msr::DR | msr::IR;
    c.sr[3] = 0x8000_0000;
    assert!(c.load(&mut r, 0x3000_0000, 4).is_err());
    c.sr[4] = 0x1000_0001; // N bit
    c.pc = 0x4000_0000;
    c.step(&mut r);
    assert_eq!((c.pc, c.srr1 & 0x1000_0000), (0x400, 0x1000_0000));
}

#[test]
fn segment_register_moves_are_privileged() {
    let c = run(&[
        lis(3, 0x1234),
        x(31, 3, 5, 0, 210, 0),
        x(31, 4, 5, 0, 595, 0),
    ]);
    assert_eq!(c.sr[5], 0x1234_0000);
    assert_eq!(c.gpr[4], 0x1234_0000);
}

// ---- floating point -----------------------------------------------------

fn fp_machine(prog: &[u32]) -> (Cpu, Ram) {
    let (mut c, r) = machine(prog);
    c.msr = msr::FP;
    (c, r)
}

fn a_form(op: u32, frd: u32, fra: u32, frb: u32, frc: u32, xo: u32) -> u32 {
    op << 26 | frd << 21 | fra << 16 | frb << 11 | frc << 6 | xo << 1
}

#[test]
fn fp_arithmetic_loads_and_stores() {
    let (mut c, mut r) = fp_machine(&[
        lis(3, 0x0001),
        d(50, 1, 3, 0),                          // lfd f1,0(r3)
        d(50, 2, 3, 8),                          // lfd f2,8(r3)
        a_form(63, 3, 1, 2, 0, 21),              // fadd f3,f1,f2
        a_form(63, 4, 1, 0, 2, 25),              // fmul f4,f1,f2
        a_form(63, 5, 1, 2, 4, 29),              // fmadd f5 = f1*f4 + f2
        a_form(59, 6, 1, 2, 0, 18),              // fdivs f6 = f1/f2
        d(54, 3, 3, 16),                         // stfd f3,16(r3)
        d(52, 6, 3, 24),                         // stfs f6,24(r3)
        63 << 26 | 7 << 21 | 2 << 11 | 40 << 1,  // fneg f7,f2
        63 << 26 | 8 << 21 | 7 << 11 | 264 << 1, // fabs f8,f7
        63 << 26 | 9 << 21 | 1 << 16 | 2 << 11,  // fcmpu cr0? (crfD 9>>2 = 2)
    ]);
    let put = |r: &mut Ram, a: u32, v: f64| {
        r.write32(a, (v.to_bits() >> 32) as u32);
        r.write32(a + 4, v.to_bits() as u32);
    };
    put(&mut r, 0x10000, 6.0);
    put(&mut r, 0x10008, 1.5);
    c.run(&mut r, 12);
    assert_eq!(c.fpr_f64(3), 7.5);
    assert_eq!(c.fpr_f64(4), 9.0);
    assert_eq!(c.fpr_f64(5), 6.0 * 9.0 + 1.5);
    assert_eq!(c.fpr_f64(6), 4.0);
    assert_eq!(r.read32(0x10010), (7.5f64.to_bits() >> 32) as u32);
    assert_eq!(r.read32(0x10018), 4.0f32.to_bits());
    assert_eq!(c.fpr_f64(8), 1.5);
    assert_eq!(c.cr_field(2), 4, "6.0 > 1.5: GT");
}

#[test]
fn fp_conversions_fsel_and_fpscr() {
    let (mut c, mut r) = fp_machine(&[
        63 << 26 | 3 << 21 | 1 << 11 | 14 << 1, // fctiw f3,f1 (nearest)
        63 << 26 | 4 << 21 | 1 << 11 | 15 << 1, // fctiwz f4,f1 (truncate)
        a_form(63, 5, 2, 6, 7, 23),             // fsel f5 = f2>=0 ? f7 : f6
        63 << 26 | 8 << 21 | 1 << 11 | 12 << 1, // frsp f8
        63 << 26 | 9 << 21 | 583 << 1,          // mffs f9
    ]);
    c.fpr[1] = 2.5f64.to_bits();
    c.fpr[2] = (-1.0f64).to_bits();
    c.fpr[6] = 10.0f64.to_bits();
    c.fpr[7] = 20.0f64.to_bits();
    c.run(&mut r, 5);
    assert_eq!(c.fpr[3] as u32, 2, "2.5 rounds to even");
    assert_eq!(c.fpr[4] as u32, 2);
    assert_eq!(c.fpr_f64(5), 10.0, "f2 < 0 selects frB");
    assert_eq!(c.fpr_f64(8), 2.5);
    assert_eq!(
        c.fpr[9] as u32 & 0x1F000,
        0x4000,
        "FPRF of frsp: positive normal, FG"
    );
}

/// The instruction cache: a loop that rewrites one of its own
/// instructions with a store runs the new instruction on the next pass;
/// a device write reported through `invalidate_code` does the same. A store
/// takes out exactly the words it overwrites.
#[test]
fn the_instruction_cache_follows_stores_and_device_writes() {
    // 0x1000: addi r3,r3,1 ; stw r5,0(r6) ; b 0x1000
    let addi1 = d(14, 3, 3, 1);
    let prog = [
        addi1,
        d(36, 5, 6, 0),
        18 << 26 | (-8i32 as u32 & 0x03FF_FFFC),
    ];
    let (mut c, mut r) = machine(&prog);
    c.use_jit = false; // (the interpreter's fetches and their counters)
    c.set_code_memory(1 << 20, 0, 0);
    // Each pass stores addi1 over itself (no change): that word is fetched
    // again, the other two stay cached.
    c.gpr[5] = addi1;
    c.gpr[6] = 0x1000;
    c.run(&mut r, 6);
    assert_eq!(c.gpr[3], 2);
    assert_eq!(
        c.icache_stats(),
        (2, 4),
        "the first pass fills three words, the second refetches the stored one"
    );
    // Now the store puts `addi r3,r3,100` there: the next pass runs it.
    c.gpr[5] = d(14, 3, 3, 100);
    c.run(&mut r, 3);
    assert_eq!(c.gpr[3], 3);
    c.run(&mut r, 1);
    assert_eq!(c.gpr[3], 103, "the rewritten instruction ran");
    // A store next to the loop (the word after the branch, same page)
    // leaves the loop's three words cached.
    c.gpr[6] = 0x100C;
    c.run(&mut r, 2);
    let before = c.icache_stats();
    c.run(&mut r, 30);
    let after = c.icache_stats();
    assert_eq!(
        after.1 - before.1,
        0,
        "no misses: other words were stored to"
    );
    assert_eq!(after.0 - before.0, 30);
    // A two-byte store across a word boundary takes out both words.
    c.gpr[6] = 0x8000;
    c.run(&mut r, 3);
    assert_eq!(c.pc, 0x1000);
    // (It writes the bytes that are there already: the low byte of word 0
    // and the high byte of word 1.)
    let before = c.icache_stats();
    let same = (r.read32(0x1000) & 0xFF) << 8 | r.read32(0x1004) >> 24;
    c.store(&mut r, 0x1003, 2, same).unwrap();
    c.run(&mut r, 3);
    assert_eq!(c.icache_stats().1 - before.1, 2, "both words fetched again");
    let r3 = c.gpr[3];
    // A device writes `addi r3,r3,7` into the loop: reported, it runs.
    r.write32(0x1000, d(14, 3, 3, 7));
    c.invalidate_code(0x1000, 4);
    while c.pc != 0x1000 {
        c.step(&mut r); // the store and the branch
    }
    assert_eq!(c.gpr[3], r3);
    c.step(&mut r);
    assert_eq!(c.gpr[3], r3 + 7);
}

#[test]
fn nothing_is_cached_without_declared_memory_and_the_cache_outlives_translation_changes() {
    let prog = [d(14, 3, 3, 1), 18 << 26 | (-4i32 as u32 & 0x03FF_FFFC)];
    let (mut c, mut r) = machine(&prog);
    c.use_jit = false; // (the interpreter's fetches and their counters)
    c.run(&mut r, 10);
    assert_eq!(c.icache_stats().0, 0, "no memory declared: no hits");
    c.set_code_memory(1 << 20, 0, 0);
    c.run(&mut r, 10);
    assert_eq!(c.icache_stats().0, 8);
    // A changed mapping (here: a BAT write) makes the processor translate
    // the page again, but the cache is keyed by physical page: the words
    // are still there, so there is no new miss.
    c.write_spr(spr::IBAT0U, 0);
    let before = c.icache_stats();
    c.run(&mut r, 2);
    assert_eq!(c.icache_stats().1, before.1);
    assert_eq!(c.icache_stats().0 - before.0, 2);
    // Emptying it on request brings the misses back.
    c.flush_icache();
    let before = c.icache_stats().1;
    c.run(&mut r, 2);
    assert_eq!(c.icache_stats().1 - before, 2, "emptied: both words again");
    // Read-only memory is cached for good: stores elsewhere do not touch
    // it and the whole RAM can change without it going stale.
    let (mut c, mut r) = machine(&prog);
    c.use_jit = false;
    c.set_code_memory(0, 0, 1 << 20);
    c.run(&mut r, 4);
    c.invalidate_code(0, 1 << 20);
    let before = c.icache_stats();
    c.run(&mut r, 4);
    assert_eq!(c.icache_stats().0 - before.0, 4);
    assert_eq!(c.icache_stats().1, before.1);
}

/// More pages of code than the cache holds: the oldest page is given up,
/// what the processor remembered about page places is dropped, and every
/// page still runs the instructions that are in memory.
#[test]
fn the_instruction_cache_reuses_its_oldest_page_when_it_is_full() {
    // One `addi r3,r3,1 ; b +0x1000-4` per page: a chain through
    // DEFAULT_CODE_PAGES + 8 pages, ending in a branch back to the first.
    let pages = crate::DEFAULT_CODE_PAGES as u32 + 8;
    let mut ram = vec![0u8; ((pages + 2) << 12) as usize];
    for p in 0..pages {
        let at = ((p + 1) << 12) as usize;
        // (The way back is further than a relative branch reaches: `ba`.)
        let branch = if p + 1 == pages {
            18 << 26 | 0x1000 | 2
        } else {
            18 << 26 | (0x1000 - 4)
        };
        let words = [d(14, 3, 3, 1), branch];
        for (k, w) in words.iter().enumerate() {
            ram[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
        }
    }
    let mut r = Ram(ram);
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = 0x1000;
    c.set_code_memory((pages + 2) << 12, 0, 0);
    // Three times round: every page was evicted and came back.
    c.run(&mut r, u64::from(pages) * 2 * 3);
    assert_eq!(c.gpr[3], pages * 3);
    assert_eq!(c.pc, 0x1000);
    // Rewrite one page's instruction behind the cache's back and report it.
    r.write32(5 << 12, d(14, 3, 3, 50));
    c.invalidate_code(5 << 12, 4);
    c.run(&mut r, u64::from(pages) * 2);
    assert_eq!(c.gpr[3], pages * 4 + 49);
}

/// RAM below 64 KB and a recorded device above it.
struct RamAndDevice(Vec<u8>, Vec<(u32, u8)>);

impl Bus for RamAndDevice {
    fn read8(&mut self, pa: u32) -> u8 {
        self.0.get(pa as usize).copied().unwrap_or(0)
    }
    fn write8(&mut self, pa: u32, v: u8) {
        match self.0.get_mut(pa as usize) {
            Some(b) => *b = v,
            None => self.1.push((pa, v)),
        }
    }
    fn is_device(&self, pa: u32) -> bool {
        pa as usize >= self.0.len()
    }
}

#[test]
fn dcbz_zeroes_memory_but_sends_nothing_to_a_device() {
    // dcbz 0,r3 (RAM line at 0x2040), dcbz 0,r4 (device at 0x1_0000),
    // then a store of 0x12345678 to the device line.
    let dcbz = |rb| x(31, 0, 0, rb, 1014, 0);
    let prog = [
        li(3, 0x2044),
        lis(4, 1),
        lis(5, 0x1234),
        d(24, 5, 5, 0x5678),
        dcbz(3),
        dcbz(4),
        d(36, 5, 4, 0), // stw r5,0(r4)
    ];
    let mut bus = RamAndDevice(vec![0xAA; 0x1_0000], Vec::new());
    for (k, w) in prog.iter().enumerate() {
        bus.write32(0x1000 + 4 * k as u32, *w);
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = 0x1000;
    c.run(&mut bus, prog.len() as u64);
    assert_eq!(c.pc, 0x1000 + 4 * prog.len() as u32);
    // The whole aligned line in RAM is zero, its neighbours are not.
    assert!(bus.0[0x2040..0x2060].iter().all(|b| *b == 0));
    assert_eq!((bus.0[0x203F], bus.0[0x2060]), (0xAA, 0xAA));
    // The device saw only the store, not 32 zero bytes.
    assert_eq!(
        bus.1,
        vec![
            (0x1_0000, 0x12),
            (0x1_0001, 0x34),
            (0x1_0002, 0x56),
            (0x1_0003, 0x78)
        ]
    );
}

#[test]
fn dcba_is_a_hint_that_changes_nothing_and_never_faults() {
    // dcba 0,r3 on a RAM line, then dcba 0,r4 with data translation on and
    // nothing mapped: neither raises an exception or touches memory.
    let dcba = |rb| x(31, 0, 0, rb, 758, 0);
    let prog = [li(3, 0x2044), dcba(3), lis(4, 0x7000), dcba(4)];
    let mut bus = RamAndDevice(vec![0xAA; 0x1_0000], Vec::new());
    for (k, w) in prog.iter().enumerate() {
        bus.write32(0x1000 + 4 * k as u32, *w);
    }
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = 0x1000;
    c.run(&mut bus, 3);
    c.msr = crate::msr::DR;
    c.run(&mut bus, 1);
    assert_eq!(c.pc, 0x1000 + 4 * prog.len() as u32, "no exception");
    assert!(bus.0[0x2000..0x3000].iter().all(|b| *b == 0xAA));
    assert!(bus.1.is_empty());
}

/// Every pre-decoded operation does exactly what `Cpu::execute` does: random
/// words of each, on random register state (addresses often inside RAM,
/// sometimes with data translation on and nothing mapped, so the storage
/// faults are compared too), through both paths from the same start.
#[test]
fn predecoded_instructions_match_execute() {
    use crate::decode::{decode, GENERIC, OPS};
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u32
    };
    let primaries = [
        7, 8, 10, 11, 12, 13, 14, 15, 16, 18, 19, 20, 21, 23, 24, 25, 26, 27, 28, 29, 31, 32, 33,
        34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45,
    ];
    let xo31 = [
        0, 32, 266, 778, 10, 522, 138, 650, 40, 552, 8, 520, 136, 648, 104, 616, 235, 747, 28, 60,
        124, 316, 444, 24, 536, 824, 26, 922, 954, 23, 151, 87, 279, 144, 19, 467, 339, 371,
    ];
    let sprs = [1u32, 8, 9, 268, 269];
    let mut seen = [0u32; OPS as usize];
    let memory: Vec<u8> = (0..0x1_0000).map(|_| rnd() as u8).collect();
    for _ in 0..200_000 {
        // Opcode 31 half the time: it has most of the operations.
        let p = if rnd() & 1 == 0 {
            31
        } else {
            primaries[rnd() as usize % primaries.len()]
        };
        let mut w = p << 26 | (rnd() & 0x03FF_FFFF);
        if p == 19 {
            let xo = if rnd() & 1 == 0 { 16 } else { 528 };
            w = (w & !0x7FE) | xo << 1;
        } else if p == 31 {
            let xo = xo31[rnd() as usize % xo31.len()];
            w = (w & !0x7FE) | xo << 1;
            if matches!(xo, 467 | 339 | 371) {
                let n = sprs[rnd() as usize % sprs.len()];
                w = (w & !0x001F_F800) | (n & 31) << 16 | (n >> 5) << 11;
            }
        }
        let op = decode(w);
        if op == GENERIC {
            continue;
        }
        seen[op as usize] += 1;
        let mut c = Cpu::new();
        for (k, g) in c.gpr.iter_mut().enumerate() {
            let v = rnd();
            *g = match k % 3 {
                0 => v,
                1 => v & 0xFFFF,
                _ => (v & 0xFF) | (v & 0x8000_0000),
            };
        }
        c.cr = rnd();
        c.xer = rnd() & 0xE000_007F;
        c.lr = rnd();
        c.ctr = if rnd() & 3 == 0 { 1 } else { rnd() };
        c.tb = u64::from(rnd()) << 32 | u64::from(rnd());
        c.msr = if rnd() & 7 == 0 { msr::DR } else { 0 };
        c.pc = 0x4000;
        c.next_pc = 0x4004;
        let mut ram = Ram(memory.clone());
        let (mut g, mut f) = (c.clone(), c);
        let mut ram2 = Ram(ram.0.clone());
        let rg = g.execute(&mut ram, w);
        let rf = f.execute_op(&mut ram2, op, w);
        let state = |c: &Cpu| {
            (
                c.gpr,
                c.cr,
                c.xer,
                c.lr,
                c.ctr,
                c.msr,
                c.next_pc,
                c.tb,
                c.dec,
                c.srr0,
                c.srr1,
                c.reservation,
            )
        };
        assert_eq!(rg, rf, "word {w:08X} op {op}: result");
        assert_eq!(state(&g), state(&f), "word {w:08X} op {op}: state");
        assert!(ram.0 == ram2.0, "word {w:08X} op {op}: memory");
    }
    for (op, n) in seen.iter().enumerate().skip(1) {
        assert!(*n > 30, "operation {op} was tried only {n} times");
    }
}

/// A write to a register the translation depends on drops only what can
/// depend on it: nothing when the value is the one it has, a segment's
/// entries for its segment register, the data tables for a data BAT, the
/// fetch table and the places of code for an instruction BAT.
#[test]
fn mapping_writes_forget_only_what_they_change() {
    use crate::mmu::Access;
    let mtsr = |sr: u32, rs: u32| 31 << 26 | rs << 21 | sr << 16 | 210 << 1;
    let filled = |c: &mut Cpu| {
        for table in c.tlb.iter_mut() {
            table[3] = [0x3000_3000 | 1, 0x0000_3000];
            table[5] = [0x5000_5000 | 1, 0x0000_5000];
        }
        c.code_tlb[3] = [0x3000_3000 | 1, 7];
        c.code_tlb[5] = [0x5000_5000 | 1, 9];
        // (Placed here, not by a fetch: the segments' lists of places do
        // not have them, so they are searched for.)
        c.code_fills[3] = None;
        c.code_fills[5] = None;
        c.tlb_fills[3] = None;
        c.tlb_fills[5] = None;
        c.fetch_tag = 0x5000_5000 | 1;
    };
    let run = |c: &mut Cpu, word: u32| {
        let mut bus = Ram(vec![0; 0x1000]);
        bus.write32(0x100, word);
        c.pc = 0x100;
        c.msr = 0;
        c.step(&mut bus);
        assert_eq!(c.pc, 0x104, "executed");
    };
    let has = |c: &Cpu, kind: Access, slot: usize| c.tlb[kind as usize][slot][0] != 0;
    // A segment's epochs (one for each class of pages).
    fn row(e: &[u32; 1024], n: usize) -> &[u32] {
        &e[n * 64..n * 64 + 64]
    }

    // The same value: nothing goes.
    let mut c = Cpu::new();
    c.sr[3] = 0x1234;
    c.flush_tlb(); // (as whoever writes a segment register directly must)
    c.gpr[4] = 0x1234;
    filled(&mut c);
    let epochs = c.code_epoch.cur;
    run(&mut c, mtsr(3, 4));
    assert!(has(&c, Access::Read, 3) && has(&c, Access::Fetch, 5));
    assert_eq!((c.code_epoch.cur, c.code_tlb[3][0]), (epochs, 0x3000_3001));

    // Another value: segment 3's entries and epoch, not segment 5's.
    c.gpr[4] = 0x5678;
    run(&mut c, mtsr(3, 4));
    assert_eq!(c.sr[3], 0x5678);
    for kind in [Access::Read, Access::Write, Access::Fetch] {
        assert!(!has(&c, kind, 3) && has(&c, kind, 5), "{kind:?}");
    }
    assert_eq!((c.code_tlb[3][0], c.code_tlb[5][0]), (0, 0x5000_5001));
    assert!(row(&c.code_epoch.cur, 3)
        .iter()
        .zip(row(&epochs, 3))
        .all(|(a, b)| a != b));
    assert_eq!(row(&c.code_epoch.cur, 5), row(&epochs, 5));

    // Back to the first value: the epochs it had then, so what was found
    // under it is current again. A tlbie meanwhile takes its class out of
    // both; a third value and back again, likewise.
    let (first, second) = (row(&epochs, 3).to_vec(), row(&c.code_epoch.cur, 3).to_vec());
    c.gpr[4] = 0x1234;
    run(&mut c, mtsr(3, 4));
    assert_eq!(row(&c.code_epoch.cur, 3), &first[..]);
    c.gpr[4] = 0x9999;
    run(&mut c, mtsr(3, 4));
    assert!(row(&c.code_epoch.cur, 3)
        .iter()
        .all(|e| !first.contains(e) && !second.contains(e)));
    // tlbie of a page of class 7 (in any segment): slot 7 of every table
    // and class 7 of every segment, and nothing else.
    filled(&mut c);
    for table in c.tlb.iter_mut() {
        table[7] = [0x3000_7001, 0x7000];
        table[64 + 7] = [0x5004_7001, 0x7000];
    }
    c.code_tlb[7] = [0x3000_7001, 3];
    let before = c.code_epoch.cur;
    c.gpr[5] = 0x8000_7123;
    run(&mut c, 31 << 26 | 5 << 11 | 306 << 1);
    for kind in [Access::Read, Access::Write, Access::Fetch] {
        assert!(!has(&c, kind, 7) && !has(&c, kind, 64 + 7), "{kind:?}");
        assert!(has(&c, kind, 5), "{kind:?}");
    }
    assert_eq!((c.code_tlb[7][0], c.code_tlb[5][0]), (0, 0x5000_5001));
    for (k, (now, was)) in c.code_epoch.cur.iter().zip(before).enumerate() {
        assert_eq!(*now != was, k % 64 == 7, "epoch {k}");
    }
    c.gpr[4] = 0x5678;
    run(&mut c, mtsr(3, 4));
    for (k, (now, was)) in row(&c.code_epoch.cur, 3).iter().zip(&second).enumerate() {
        assert_eq!(now == was, k != 7, "class {k} back");
    }
    // After everything is forgotten (an instruction cache flush), nothing
    // comes back.
    c.flush_icache();
    c.gpr[4] = 0x1234;
    run(&mut c, mtsr(3, 4));
    assert!(row(&c.code_epoch.cur, 3)
        .iter()
        .all(|e| !first.contains(e) && *e != 0));

    // A data BAT over segment 3: that segment's data entries, not the
    // others', and not where code is.
    let mut c = Cpu::new();
    filled(&mut c);
    let epochs = c.code_epoch.cur;
    c.gpr[4] = 0x3000_1FFE;
    run(&mut c, mtspr(536, 4));
    assert!(!has(&c, Access::Read, 3) && !has(&c, Access::Write, 3));
    assert!(has(&c, Access::Read, 5) && has(&c, Access::Write, 5));
    assert!(has(&c, Access::Fetch, 3) && has(&c, Access::Fetch, 5));
    assert_eq!((c.code_epoch.cur, c.code_tlb[3][0]), (epochs, 0x3000_3001));

    // An instruction BAT over segment 3: its fetch entries and places of
    // code.
    filled(&mut c);
    run(&mut c, mtspr(528, 4));
    assert!(has(&c, Access::Read, 3) && has(&c, Access::Write, 3));
    assert!(!has(&c, Access::Fetch, 3) && has(&c, Access::Fetch, 5));
    assert!(row(&c.code_epoch.cur, 3)
        .iter()
        .zip(row(&epochs, 3))
        .all(|(a, b)| a != b));
    assert_eq!(row(&c.code_epoch.cur, 5), row(&epochs, 5));
    assert_eq!((c.code_tlb[3][0], c.code_tlb[5][0]), (0, 0x5000_5001));

    // A BAT that is and stays invalid maps nothing: nothing goes.
    filled(&mut c);
    let epochs = c.code_epoch.cur;
    c.gpr[4] = 0x5000_0000;
    run(&mut c, mtspr(530, 4));
    assert!(has(&c, Access::Fetch, 3) && has(&c, Access::Fetch, 5));
    assert_eq!(c.code_epoch.cur, epochs);

    // The segments a BAT covers: 128 KB in one, 256 MB from 0x80000000 in
    // one, and none without a valid bit.
    assert_eq!(super::bat_segments(0x3004_0002), 1 << 3);
    assert_eq!(super::bat_segments(0x8000_1FFF), 1 << 8);
    assert_eq!(super::bat_segments(0x8000_1FFC), 0);
}

/// The instruction cache's size: clamped to its bounds, the environment's
/// value over the configured one (when it is a number), and never more
/// pages than the declared memory has.
#[test]
fn the_instruction_cache_takes_the_size_it_is_given() {
    use crate::{
        clamp_code_pages, code_pages_from, code_pages_with, DEFAULT_CODE_PAGES, MAX_CODE_PAGES,
        MIN_CODE_PAGES,
    };
    assert_eq!(clamp_code_pages(0), MIN_CODE_PAGES);
    assert_eq!(clamp_code_pages(100_000), MAX_CODE_PAGES);
    assert_eq!(clamp_code_pages(3000), 3000);
    assert_eq!(code_pages_from(None), None);
    assert_eq!(code_pages_from(Some("")), None);
    assert_eq!(code_pages_from(Some("lots")), None);
    assert_eq!(code_pages_from(Some(" 4096 ")), Some(4096));
    assert_eq!(code_pages_from(Some("100")), Some(MIN_CODE_PAGES));
    assert_eq!(code_pages_from(Some("99999")), Some(MAX_CODE_PAGES));
    // The environment wins; a value that is not a number does not.
    assert_eq!(code_pages_with(Some("1024"), 8192), 1024);
    assert_eq!(code_pages_with(None, 4096), 4096);
    assert_eq!(code_pages_with(Some("x"), 4096), 4096);
    assert_eq!(code_pages_with(None, 1), MIN_CODE_PAGES);
    assert_eq!(code_pages_with(None, DEFAULT_CODE_PAGES), 8192);

    let mut c = Cpu::new();
    assert_eq!(c.code_cache_pages(), 0);
    // 64 MB of RAM and 4 MB of ROM: the limit decides.
    c.set_code_memory_pages(64 << 20, 0xFFC0_0000, 4 << 20, 1024);
    assert_eq!(c.code_cache_pages(), 1024);
    c.set_code_memory(64 << 20, 0xFFC0_0000, 4 << 20);
    assert_eq!(c.code_cache_pages(), DEFAULT_CODE_PAGES);
    c.set_code_memory_pages(64 << 20, 0xFFC0_0000, 4 << 20, 1 << 20);
    assert_eq!(c.code_cache_pages(), MAX_CODE_PAGES);
    // 1 MB of RAM and no ROM: 256 pages, whatever is asked.
    c.set_code_memory_pages(1 << 20, 0, 0, 8192);
    assert_eq!(c.code_cache_pages(), 256);
}

/// A cache declared again with another size: the JIT's tables follow, and
/// the code runs the same before and after (with pages given up in the
/// smaller one).
#[test]
fn code_runs_the_same_after_the_cache_changes_size() {
    // One `addi r3,r3,1 ; b +0x1000-4` per page through 600 pages, ending
    // in `ba 0x1000`: more pages than the smallest cache.
    let pages = 600u32;
    let mut ram = vec![0u8; ((pages + 2) << 12) as usize];
    for p in 0..pages {
        let at = ((p + 1) << 12) as usize;
        let branch = if p + 1 == pages {
            18 << 26 | 0x1000 | 2
        } else {
            18 << 26 | (0x1000 - 4)
        };
        for (k, w) in [d(14, 3, 3, 1), branch].iter().enumerate() {
            ram[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
        }
    }
    let mut r = Ram(ram);
    let mut c = Cpu::new();
    c.msr = 0;
    c.pc = 0x1000;
    c.set_code_memory_pages((pages + 2) << 12, 0, 0, crate::MIN_CODE_PAGES);
    assert_eq!(c.code_cache_pages(), crate::MIN_CODE_PAGES);
    c.run(&mut r, u64::from(pages) * 2 * 3);
    assert_eq!(c.gpr[3], pages * 3);
    c.set_code_memory_pages((pages + 2) << 12, 0, 0, 1024);
    assert_eq!(c.code_cache_pages(), pages as usize + 2);
    c.run(&mut r, u64::from(pages) * 2 * 3);
    assert_eq!(c.gpr[3], pages * 6);
    assert_eq!(c.pc, 0x1000);
}

/// A bus that takes one instruction of its own (primary opcode 6, which no
/// PowerPC has) as a call: it doubles `r3`.
struct Calls(Ram, u32);

impl Bus for Calls {
    fn read8(&mut self, pa: u32) -> u8 {
        self.0.read8(pa)
    }
    fn write8(&mut self, pa: u32, v: u8) {
        self.0.write8(pa, v);
    }
    fn emulator_call(&mut self, cpu: &mut Cpu, instr: u32) -> bool {
        if instr != 0x1841_4E58 {
            return false;
        }
        cpu.gpr[3] *= 2;
        self.1 += 1;
        true
    }
}

/// An instruction with primary opcode 6 is the machine's to take
/// ([`Bus::emulator_call`]): taken, execution goes on after it with the
/// registers the machine left; refused (the default), it is an illegal
/// instruction like any other.
#[test]
fn opcode_6_is_an_emulator_call_or_an_illegal_instruction() {
    let prog = [li(3, 21), 0x1841_4E58, d(14, 4, 3, 1)];
    let (mut c, ram) = machine(&prog);
    let mut bus = Calls(ram, 0);
    c.run(&mut bus, 3);
    assert_eq!((c.gpr[3], c.gpr[4], bus.1), (42, 43, 1));
    assert_eq!(c.pc, 0x100C);

    // Another instruction with the same opcode: not the machine's.
    let (mut c, ram) = machine(&[li(3, 21), 0x1800_0000, d(14, 4, 3, 1)]);
    let mut bus = Calls(ram, 0);
    c.run(&mut bus, 2);
    assert_eq!(c.pc, 0x700, "the program exception");
    assert_eq!(c.srr0, 0x1004);
    assert_eq!(c.srr1 & program::ILLEGAL, program::ILLEGAL);
    assert_eq!((c.gpr[3], bus.1), (21, 0));

    // A bus that takes none.
    let (mut c, mut ram) = machine(&prog);
    c.run(&mut ram, 2);
    assert_eq!((c.pc, c.srr0), (0x700, 0x1004));
}

// ---- what a demand-paged kernel relies on (Mac OS X's) ---------------------

const USER: u32 = msr::PR | msr::IR | msr::DR | msr::EE | msr::ME;
/// The segments' VSIDs in these tests, user state keyed (Kp).
const KP: u32 = 0x2000_0000;

/// A machine with translation on, the program's page mapped where it is
/// (segment 0, read-only to user state), and the page table at 0x80000.
fn paged(prog: &[u32]) -> (Cpu, Ram) {
    let (mut c, mut r) = machine(prog);
    map_page(&mut c, &mut r, 0x1000, 0x1000, 0x100 | KP, 1);
    (c, r)
}

/// The address of the second word of the page table entry `map_page` made.
fn pte1(ea: u32, vsid: u32) -> u32 {
    let hash = (vsid & 0x7_FFFF) ^ ((ea >> 12) & 0xFFFF);
    0x8_0000 + ((hash << 6) & 0xFFFF) + 4
}

#[test]
fn a_user_page_fault_is_reported_mapped_and_the_instruction_run_again() {
    let (mut c, mut r) = paged(&[d(32, 3, 4, 0), d(36, 3, 4, 4)]);
    r.write32(0x300, RFI);
    r.write32(0x3_0000, 0xCAFE_F00D);
    c.gpr[4] = 0x5000;
    c.msr = USER;
    c.step(&mut r);
    // The load found no page: DSI, everything the handler needs.
    assert_eq!((c.pc, c.srr0, c.srr1), (0x300, 0x1000, USER));
    assert_eq!((c.dar, c.dsisr), (0x5000, 0x4000_0000));
    assert_eq!(
        c.msr,
        msr::ME,
        "the handler starts in real mode, supervisor"
    );
    assert_eq!(c.gpr[3], 0);
    // The pager maps the page read-only and returns.
    map_page(&mut c, &mut r, 0x5000, 0x3_0000, 0x100 | KP, 1);
    c.step(&mut r);
    assert_eq!((c.pc, c.msr), (0x1000, USER));
    c.step(&mut r);
    assert_eq!((c.pc, c.gpr[3]), (0x1004, 0xCAFE_F00D));
    let at = pte1(0x5000, 0x100);
    assert_eq!(r.read32(at) & 0x180, 0x100, "referenced, not changed");
    // The store is refused: a protection fault, marked as a store.
    c.step(&mut r);
    assert_eq!((c.pc, c.srr0), (0x300, 0x1004));
    assert_eq!((c.dar, c.dsisr), (0x5004, 0x0A00_0000));
    assert_eq!(r.read32(at) & 0x80, 0, "a refused store changes nothing");
    assert_eq!(r.read32(0x3_0004), 0);
    // Copy-on-write done: read-write now, and the store goes through.
    let w = r.read32(at);
    r.write32(at, (w & !3) | 2);
    c.step(&mut r);
    c.step(&mut r);
    assert_eq!((c.pc, r.read32(0x3_0004)), (0x1008, 0xCAFE_F00D));
    assert_eq!(r.read32(at) & 0x180, 0x180, "referenced and changed");
    // A store to a page that is not there: no page, and a store.
    c.gpr[4] = 0x9000;
    c.pc = 0x1004;
    c.step(&mut r);
    assert_eq!((c.dar, c.dsisr), (0x9004, 0x4200_0000));
}

#[test]
fn a_fetch_from_a_page_that_is_not_mapped_is_an_isi_at_that_address() {
    let (mut c, mut r) = paged(&[18 << 26 | 0x5000]);
    c.msr = USER;
    c.dar = 0x1111;
    c.step(&mut r);
    assert_eq!(c.pc, 0x6000, "the branch itself completes");
    c.step(&mut r);
    assert_eq!((c.pc, c.srr0), (0x400, 0x6000));
    assert_eq!(c.srr1, USER | 0x4000_0000);
    assert_eq!(c.dar, 0x1111, "an ISI leaves DAR alone");
    // A page user state may not touch at all (PP 0 with its key): protection.
    map_page(&mut c, &mut r, 0x6000, 0x4_0000, 0x100 | KP, 0);
    c.msr = USER;
    c.pc = 0x6000;
    c.step(&mut r);
    assert_eq!((c.pc, c.srr1), (0x400, USER | 0x0800_0000));
    // The supervisor's key is 0: the same page runs.
    r.write32(0x4_0000, li(9, 77));
    c.msr = msr::IR | msr::DR;
    c.pc = 0x6000;
    c.step(&mut r);
    assert_eq!((c.pc, c.gpr[9]), (0x6004, 77));
}

#[test]
fn a_changed_page_table_entry_is_seen_after_its_tlbie() {
    // tlbie r4; the loads and stores are made directly.
    let (mut c, mut r) = paged(&[x(31, 0, 0, 4, 306, 0)]);
    c.msr = msr::IR | msr::DR;
    let ea = 0x0004_5000;
    map_page(&mut c, &mut r, ea, 0x3_0000, 0x100 | KP, 2);
    r.write32(0x3_0000, 0xAAAA_AAAA);
    r.write32(0x4_0000, 0xBBBB_BBBB);
    assert_eq!(c.load(&mut r, ea, 4), Ok(0xAAAA_AAAA));
    // The entry now names another frame, with R and C clear.
    let at = pte1(ea, 0x100);
    r.write32(at, 0x4_0000 | 2);
    assert_eq!(
        c.load(&mut r, ea, 4),
        Ok(0xAAAA_AAAA),
        "the TLB still has the old one"
    );
    assert_eq!(r.read32(at) & 0x100, 0);
    c.gpr[4] = ea;
    c.step(&mut r);
    assert_eq!(c.pc, 0x1004);
    assert_eq!(c.load(&mut r, ea, 4), Ok(0xBBBB_BBBB));
    assert_eq!(r.read32(at) & 0x180, 0x100, "R set again by the reload");
    c.store(&mut r, ea, 4, 5).unwrap();
    assert_eq!(r.read32(at) & 0x180, 0x180, "C set by the first store");
    // The pager clears C to see later changes: without a tlbie the next
    // store is not noticed (as on the processor), with one it is.
    let w = r.read32(at);
    r.write32(at, w & !0x80);
    c.store(&mut r, ea, 4, 6).unwrap();
    assert_eq!(r.read32(at) & 0x80, 0);
    c.tlbie(ea);
    c.store(&mut r, ea, 4, 7).unwrap();
    assert_eq!(r.read32(at) & 0x80, 0x80);
    // In user state tlbie and tlbsync are privileged.
    let (mut c, mut r) = machine(&[x(31, 0, 0, 4, 306, 0), x(31, 0, 0, 0, 566, 0)]);
    for pc in [0x1000, 0x1004] {
        c.msr = msr::PR;
        c.pc = pc;
        c.step(&mut r);
        assert_eq!((c.pc, c.srr1 & 0x000F_0000), (0x700, program::PRIVILEGED));
    }
}

/// A kernel without `tlbia` (the 7400 has none) empties the TLB with a
/// `tlbie` for each of 64 consecutive pages, one per set.
#[test]
fn sixty_four_tlbies_empty_the_translation_cache() {
    let (mut c, mut r) = machine(&[]);
    c.msr = msr::DR;
    let pages = [0x0004_5000u32, 0x0123_4000, 0x00FF_F000];
    for (k, ea) in pages.into_iter().enumerate() {
        map_page(&mut c, &mut r, ea, 0x3_0000 + 0x1000 * k as u32, 0x100, 2);
        r.write32(0x3_0000 + 0x1000 * k as u32, k as u32);
        assert_eq!(c.load(&mut r, ea, 4), Ok(k as u32));
        // Unmapped again.
        r.write32(pte1(ea, 0x100) - 4, 0);
        assert!(c.load(&mut r, ea, 4).is_ok(), "still in the TLB");
    }
    for k in 0..64 {
        c.tlbie(0x7000_0000 + (k << 12));
    }
    for ea in pages {
        assert_eq!(
            c.load(&mut r, ea, 4),
            Err(Exc::Dsi {
                dar: ea,
                dsisr: 0x4000_0000
            })
        );
    }
}

/// A page table larger than 64 KB: HTABMASK brings more of the hash into
/// the group's address.
#[test]
fn a_larger_page_table_uses_more_of_the_hash() {
    let (mut c, mut r) = machine(&[]);
    c.msr = msr::DR;
    c.sdr1 = 0x0004_0003; // 256 KB at 0x40000
    let (ea, vsid) = (0x3ABC_D000u32, 0x07_1234u32);
    c.sr[3] = vsid;
    let hash = (vsid ^ 0xABCD) & 0x7_FFFF;
    let group = 0x4_0000 + ((hash & 0xFFF) << 6);
    assert_ne!(
        hash & 0xC00,
        0,
        "the test needs the hash bits HTABMASK adds"
    );
    // In the secondary group, the last entry.
    let group2 = 0x4_0000 + ((!hash & 0xFFF) << 6);
    r.write32(
        group2 + 56,
        0x8000_0000 | vsid << 7 | 0x40 | (ea >> 22) & 0x3F,
    );
    r.write32(group2 + 60, 0x2_0000 | 2);
    r.write32(0x2_0010, 0x1234_5678);
    assert_eq!(c.load(&mut r, ea + 0x10, 4), Ok(0x1234_5678));
    assert_eq!(r.read32(group2 + 60) & 0x180, 0x100);
    // The primary group wins when both have the page.
    r.write32(group, 0x8000_0000 | vsid << 7 | (ea >> 22) & 0x3F);
    r.write32(group + 4, 0x2_1000 | 2);
    r.write32(0x2_1010, 0x9ABC_DEF0);
    c.tlbie(ea);
    assert_eq!(c.load(&mut r, ea + 0x10, 4), Ok(0x9ABC_DEF0));
}

#[test]
fn interrupts_taken_in_user_state_enter_the_supervisor_in_real_mode() {
    for (ip, base) in [(0, 0), (msr::IP, 0xFFF0_0000)] {
        // External.
        let (mut c, mut r) = paged(&[li(3, 1), li(4, 2)]);
        r.write32(0x500, RFI);
        c.msr = USER | msr::FP | msr::RI | ip;
        c.step(&mut r);
        c.ext_irq = true;
        c.step(&mut r);
        assert_eq!((c.pc, c.srr0), (base + 0x500, 0x1004));
        assert_eq!(c.srr1, USER | msr::FP | msr::RI | ip);
        assert_eq!(c.msr, msr::ME | ip, "EE, PR, IR, DR, FP and RI cleared");
        assert_eq!(c.gpr[4], 0, "the interrupted instruction has not run");
        if ip == 0 {
            // The handler returns: user state and translation are back.
            c.ext_irq = false;
            c.step(&mut r);
            assert_eq!((c.pc, c.msr), (0x1004, USER | msr::FP | msr::RI));
            c.step(&mut r);
            assert_eq!(c.gpr[4], 2);
        }
        // The decrementer, behind an external interrupt that is also up.
        let (mut c, mut r) = paged(&[li(3, 1), li(4, 2)]);
        c.msr = USER | ip;
        c.tb_div = 1;
        c.dec = 0;
        c.ext_irq = true;
        c.step(&mut r);
        assert_eq!(c.pc, base + 0x500, "the external interrupt goes first");
        assert_eq!(c.srr0, 0x1000);
        // Its handler turns interrupts back on with the line down.
        c.ext_irq = false;
        c.msr |= msr::EE;
        c.step(&mut r);
        assert_eq!((c.pc, c.srr0), (base + 0x900, base + 0x500));
        assert_eq!(c.srr1, msr::ME | msr::EE | ip);
        assert_eq!(c.msr, msr::ME | ip);
    }
}

#[test]
fn rfi_takes_no_exception_flag_for_an_msr_bit() {
    // mfmsr in user state: the privileged-instruction flag is POW's bit.
    let (mut c, mut r) = machine(&[x(31, 3, 0, 0, 83, 0), li(4, 1)]);
    r.write32(0x700, RFI);
    c.msr = msr::PR | msr::ME;
    c.step(&mut r);
    assert_eq!(c.srr1 & msr::POW, program::PRIVILEGED);
    c.step(&mut r);
    assert_eq!((c.pc, c.msr), (0x1000, msr::PR | msr::ME));
    // ILE is the handlers' byte order: an exception keeps it, rfi does
    // not load it.
    c.msr = msr::ILE | msr::EE;
    c.pc = 0x1004;
    c.ext_irq = true;
    c.step(&mut r);
    assert_eq!(c.msr, msr::ILE);
    c.srr1 = msr::EE;
    c.pc = 0x700;
    c.step(&mut r);
    assert_eq!(c.msr, msr::ILE | msr::EE);
}

#[test]
fn cache_instructions_translate_and_only_dcbi_faults() {
    let op = |xo: u32| x(31, 0, 0, 4, xo, 0);
    // dcbst, dcbf, icbi on a page that is not mapped: passed over (the
    // Mac OS 9.2.2 start-up needs that of dcbf).
    for xo in [54, 86, 982] {
        let (mut c, mut r) = paged(&[op(xo)]);
        c.msr = USER;
        c.gpr[4] = 0x5010;
        c.dar = 0x1111;
        c.step(&mut r);
        assert_eq!((c.pc, c.dar, c.msr), (0x1004, 0x1111, USER), "{xo}");
        // Mapped read-only, they run and mark the page referenced.
        map_page(&mut c, &mut r, 0x5000, 0x3_0000, 0x100 | KP, 1);
        c.msr = USER;
        c.pc = 0x1000;
        c.step(&mut r);
        assert_eq!(c.pc, 0x1004, "{xo}");
        assert_eq!(r.read32(pte1(0x5000, 0x100)) & 0x180, 0x100, "{xo}");
    }
    // The hints never fault.
    for xo in [246, 278] {
        let (mut c, mut r) = paged(&[op(xo)]);
        c.msr = USER;
        c.gpr[4] = 0x5010;
        c.step(&mut r);
        assert_eq!(c.pc, 0x1004, "{xo}");
    }
    // dcbi: privileged; in the supervisor, checked like a store.
    let (mut c, mut r) = paged(&[op(470)]);
    c.msr = USER;
    c.gpr[4] = 0x5010;
    c.step(&mut r);
    assert_eq!((c.pc, c.srr1 & 0x000F_0000), (0x700, program::PRIVILEGED));
    map_page(&mut c, &mut r, 0x5000, 0x3_0000, 0x100 | KP, 3);
    c.msr = msr::IR | msr::DR;
    c.pc = 0x1000;
    c.step(&mut r);
    assert_eq!((c.pc, c.dar, c.dsisr), (0x300, 0x5010, 0x0A00_0000));
}

/// `lmw`, `stmw` and `lwarx` at an address that is not a multiple of 4:
/// the alignment exception with the address in DAR. DSISR is left 0, not
/// the description of the instruction the manuals give: with that, Mac
/// OS 9.2.2's handler carries out an unaligned `stmw` in its ROM and a
/// start-up then fails (docs/ppc-core.md, the 2026-12-10 audit).
#[test]
fn an_alignment_exception_gives_the_address_and_no_dsisr() {
    for (instr, dar) in [
        (d(47, 29, 1, 2), 0x2002),
        (d(46, 30, 2, 6), 0x3006),
        (x(31, 5, 2, 3, 20, 0), 0x3001),
    ] {
        let (mut c, mut r) = machine(&[instr]);
        c.gpr[1] = 0x2000;
        c.gpr[2] = 0x3000;
        c.gpr[3] = 1;
        c.dsisr = 0x1234;
        c.step(&mut r);
        assert_eq!((c.pc, c.srr0), (0x600, 0x1000));
        assert_eq!((c.dar, c.dsisr), (dar, 0), "{instr:08X}");
    }
}

#[test]
fn single_step_and_branch_trace() {
    // Single-step: the trace exception after each instruction.
    let (mut c, mut r) = machine(&[li(3, 1), li(4, 2)]);
    r.write32(0xD00, RFI);
    c.msr = msr::SE | msr::ME;
    c.step(&mut r);
    assert_eq!((c.gpr[3], c.pc, c.srr0), (1, 0xD00, 0x1004));
    assert_eq!((c.srr1, c.msr), (msr::SE | msr::ME, msr::ME));
    // The handler's rfi goes back with SE set and is not itself traced.
    c.step(&mut r);
    assert_eq!((c.pc, c.msr), (0x1004, msr::SE | msr::ME));
    c.step(&mut r);
    assert_eq!((c.gpr[4], c.pc, c.srr0), (2, 0xD00, 0x1008));
    // An instruction that raises its own exception is not traced as well.
    let (mut c, mut r) = machine(&[17 << 26 | 2]);
    c.msr = msr::SE;
    c.step(&mut r);
    assert_eq!((c.pc, c.srr0), (0xC00, 0x1004));
    // Branch trace: only after a branch, with SRR0 its target.
    let (mut c, mut r) = machine(&[li(3, 1), 18 << 26 | 8, li(4, 2), li(5, 3)]);
    c.msr = msr::BE;
    c.step(&mut r);
    assert_eq!(c.pc, 0x1004);
    c.run(&mut r, 1);
    assert_eq!((c.pc, c.srr0, c.srr1), (0xD00, 0x100C, msr::BE));
}
