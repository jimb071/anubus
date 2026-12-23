//! The 7400's vector unit: trapping, VSCR/VRSAVE, element order, and the
//! instruction groups.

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

// Encoders.
fn va(xo: u32, d: u32, a: u32, b: u32, c: u32) -> u32 {
    4 << 26 | d << 21 | a << 16 | b << 11 | c << 6 | xo
}
fn vx(xo: u32, d: u32, a: u32, b: u32) -> u32 {
    4 << 26 | d << 21 | a << 16 | b << 11 | xo
}
fn vc(xo: u32, d: u32, a: u32, b: u32) -> u32 {
    vx(xo | 0x400, d, a, b)
}
fn x31(xo: u32, d: u32, a: u32, b: u32) -> u32 {
    31 << 26 | d << 21 | a << 16 | b << 11 | xo << 1
}
fn li(rd: u32, v: i32) -> u32 {
    14 << 26 | rd << 21 | (v as u32 & 0xFFFF)
}

/// A 7400 in real mode with MSR[VEC] set, 64 KB of RAM, the program at
/// 0x1000.
fn g4(prog: &[u32]) -> (Cpu, Ram) {
    let mut ram = Ram(vec![0; 0x1_0000]);
    for (k, w) in prog.iter().enumerate() {
        ram.write32(0x1000 + 4 * k as u32, *w);
    }
    let mut c = Cpu::with_model(CpuModel::Ppc7400);
    c.msr = msr::VEC;
    c.pc = 0x1000;
    (c, ram)
}

/// Run one instruction with the given vector registers.
fn op(i: u32, regs: &[(usize, u128)]) -> Cpu {
    let (mut c, mut r) = g4(&[i]);
    for (n, v) in regs {
        c.vr[*n] = *v;
    }
    c.step(&mut r);
    assert_eq!(c.pc, 0x1004, "instruction {i:08x} ran");
    c
}

fn bytes(v: [u8; 16]) -> u128 {
    u128::from_be_bytes(v)
}
fn halves(h: [u16; 8]) -> u128 {
    let mut b = [0u8; 16];
    for (i, x) in h.iter().enumerate() {
        b[2 * i..2 * i + 2].copy_from_slice(&x.to_be_bytes());
    }
    u128::from_be_bytes(b)
}
fn words(w: [u32; 4]) -> u128 {
    let mut b = [0u8; 16];
    for (i, x) in w.iter().enumerate() {
        b[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    u128::from_be_bytes(b)
}
fn floats(f: [f32; 4]) -> u128 {
    words(f.map(f32::to_bits))
}
fn as_words(v: u128) -> [u32; 4] {
    let b = v.to_be_bytes();
    core::array::from_fn(|i| {
        u32::from_be_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
    })
}
fn as_floats(v: u128) -> [f32; 4] {
    as_words(v).map(f32::from_bits)
}

#[test]
fn the_7400_identifies_itself_and_has_vrsave() {
    let c = Cpu::with_model(CpuModel::Ppc7400);
    assert_eq!(c.read_spr(spr::PVR), 0x000C_0209);
    assert_eq!(Cpu::new().read_spr(spr::PVR), 0x0008_0202);
    assert_eq!(c.vscr, vscr::NJ, "VSCR resets with NJ set");
    // mtspr VRSAVE / mfspr in user mode.
    // SPR 256: low five bits 0 in the rA field, high five bits 8 in rB.
    let mtspr = 31 << 26 | 3 << 21 | 8 << 11 | 467 << 1;
    let mfspr = 31 << 26 | 4 << 21 | 8 << 11 | 339 << 1;
    let (mut c, mut r) = g4(&[li(3, 0x7F00), mtspr, mfspr]);
    c.msr |= msr::PR;
    c.run(&mut r, 3);
    assert_eq!((c.vrsave, c.gpr[4]), (0x7F00, 0x7F00));
}

#[test]
fn vector_instructions_trap_when_msr_vec_is_clear() {
    // vaddubm v1,v2,v3 with MSR[VEC] clear: AltiVec unavailable at 0xF20.
    let (mut c, mut r) = g4(&[vx(0, 1, 2, 3)]);
    c.msr = msr::EE;
    c.step(&mut r);
    assert_eq!((c.pc, c.srr0), (0x0F20, 0x1000));
    // So do the vector loads and stores; the data stream hints do not.
    let lvx = x31(103, 1, 0, 3);
    let dst = x31(342, 0, 3, 4);
    let dss = x31(822, 0, 0, 0);
    let (mut c, mut r) = g4(&[dst, dss, lvx]);
    c.msr = 0;
    c.run(&mut r, 3);
    assert_eq!((c.pc, c.srr0), (0x0F20, 0x1008));
    // On a 750, opcode 4 and the vector loads are illegal instructions.
    let mut c = Cpu::new();
    let mut r = Ram(vec![0; 0x1_0000]);
    r.write32(0x1000, vx(0, 1, 2, 3));
    c.msr = msr::VEC;
    c.pc = 0x1000;
    c.step(&mut r);
    assert_eq!(c.pc, 0x0700);
    assert_ne!(c.srr1 & program::ILLEGAL, 0);
}

#[test]
fn msr_vec_is_writable_on_the_7400_only_and_survives_an_exception() {
    let mtmsr = |rs| x31(146, rs, 0, 0);
    let mfmsr = |rd| x31(83, rd, 0, 0);
    let lis = |rd: u32, v: u32| 15 << 26 | rd << 21 | v;
    // mtmsr with VEC on a 750 and on a 7400.
    for (model, kept) in [(CpuModel::Ppc750, 0), (CpuModel::Ppc7400, msr::VEC)] {
        let mut c = Cpu::with_model(model);
        let mut r = Ram(vec![0; 0x1_0000]);
        for (k, w) in [lis(3, 0x0200), mtmsr(3), mfmsr(4)].iter().enumerate() {
            r.write32(0x1000 + 4 * k as u32, *w);
        }
        c.msr = 0;
        c.pc = 0x1000;
        c.run(&mut r, 3);
        assert_eq!(c.gpr[4] & msr::VEC, kept, "{model:?}");
    }
    // A system call keeps MSR[VEC] in SRR1 and clears it; rfi brings it
    // back.
    let sc = 17 << 26 | 2;
    let rfi = 19 << 26 | 50 << 1;
    let (mut c, mut r) = g4(&[sc]);
    r.write32(0x0C00, rfi);
    c.step(&mut r);
    assert_eq!(c.msr & msr::VEC, 0);
    assert_ne!(c.srr1 & msr::VEC, 0);
    c.step(&mut r);
    assert_eq!((c.pc, c.msr & msr::VEC), (0x1004, msr::VEC));
}

#[test]
fn loads_and_stores_keep_big_endian_element_order() {
    // Memory 0x2000.. holds 0x00, 0x01, ... 0x1F.
    let (mut c, mut r) = g4(&[
        li(3, 0x2000),
        li(4, 0x2005),
        x31(103, 1, 0, 3), // lvx v1,0,r3
        x31(103, 2, 0, 4), // lvx v2,0,r4: aligned down to 0x2000
        x31(71, 3, 0, 4),  // lvewx v3,0,r4: word at 0x2004 into element 1
        x31(39, 4, 0, 4),  // lvehx v4,0,r4: halfword at 0x2004 into element 2
        x31(6, 5, 0, 4),   // lvsl v5,0,r4
        x31(38, 6, 0, 4),  // lvsr v6,0,r4
        li(5, 0x3000),
        x31(231, 1, 0, 5), // stvx v1,0,r5
        li(6, 0x3016),
        x31(167, 1, 0, 6), // stvehx v1,0,r6: element 3 (0x06,0x07) to 0x3016
        li(7, 0x3023),
        x31(135, 1, 0, 7), // stvebx v1,0,r7: element 3 to 0x3023
    ]);
    for k in 0..32u8 {
        r.0[0x2000 + k as usize] = k;
    }
    c.run(&mut r, 14);
    let seq = |from: u8| bytes(core::array::from_fn(|k| from + k as u8));
    assert_eq!(c.vr[1], seq(0));
    assert_eq!(c.vr[2], seq(0), "lvx ignores the low four address bits");
    assert_eq!(as_words(c.vr[3])[1], 0x0405_0607);
    assert_eq!(c.vr[4].to_be_bytes()[4..6], [4, 5]);
    assert_eq!(c.vr[5], seq(5));
    assert_eq!(c.vr[6], seq(11));
    assert_eq!(&r.0[0x3000..0x3010], &(0..16).collect::<Vec<u8>>()[..]);
    assert_eq!(&r.0[0x3016..0x3018], &[6, 7]);
    assert_eq!(r.0[0x3023], 3);
    assert_eq!((r.0[0x3015], r.0[0x3018], r.0[0x3022]), (0, 0, 0));
}

#[test]
fn an_unaligned_load_through_lvsl_and_vperm() {
    // The classic idiom: two aligned loads and lvsl, then vperm.
    let (mut c, mut r) = g4(&[
        li(3, 0x2003),
        li(4, 15),
        x31(103, 1, 0, 3),  // lvx v1,0,r3
        x31(103, 2, 3, 4),  // lvx v2,r3,r4 (the next block)
        x31(6, 3, 0, 3),    // lvsl v3,0,r3
        va(43, 4, 1, 2, 3), // vperm v4,v1,v2,v3
    ]);
    for k in 0..32u8 {
        r.0[0x2000 + k as usize] = 0xA0 ^ k;
    }
    c.run(&mut r, 6);
    assert_eq!(
        c.vr[4],
        bytes(core::array::from_fn(|k| 0xA0 ^ (3 + k as u8)))
    );
}

#[test]
fn permute_select_and_shift_by_octets() {
    let a = bytes(core::array::from_fn(|k| k as u8));
    let b = bytes(core::array::from_fn(|k| 0x10 + k as u8));
    // vperm: reverse the bytes of vB, the top bits of each index ignored.
    let ctl = bytes(core::array::from_fn(|k| 0xE0 | (31 - k as u8)));
    let c = op(va(43, 1, 2, 3, 4), &[(2, a), (3, b), (4, ctl)]);
    assert_eq!(c.vr[1], bytes(core::array::from_fn(|k| 0x1F - k as u8)));
    // vsel: bits of vB where vC is 1, of vA where 0.
    let c = op(va(42, 1, 2, 3, 4), &[(2, 0x0F0F), (3, 0xF0F0), (4, 0x00FF)]);
    assert_eq!(c.vr[1], 0x0FF0);
    // vsldoi by 5: bytes 5..20 of vA || vB.
    let c = op(va(44, 1, 2, 3, 5), &[(2, a), (3, b)]);
    assert_eq!(c.vr[1], bytes(core::array::from_fn(|k| 5 + k as u8)));
    // vslo/vsro by two bytes (count in bits 121-124), vsl/vsr by 3 bits.
    let c = op(vx(1036, 1, 2, 3), &[(2, a), (3, 2 << 3)]);
    assert_eq!(c.vr[1], a << 16);
    let c = op(vx(1100, 1, 2, 3), &[(2, a), (3, 2 << 3)]);
    assert_eq!(c.vr[1], a >> 16);
    let c = op(
        vx(452, 1, 2, 3),
        &[(2, a), (3, 0x0303_0303_0303_0303_0303_0303_0303_0303)],
    );
    assert_eq!(c.vr[1], a << 3);
    // vsrab: arithmetic per byte; vrlw per word.
    let c = op(
        vx(772, 1, 2, 3),
        &[(2, bytes([0x80; 16])), (3, bytes([9; 16]))],
    );
    assert_eq!(c.vr[1], bytes([0xC0; 16]), "shift count 9 & 7 = 1");
    let c = op(
        vx(132, 1, 2, 3),
        &[(2, words([0x8000_0001; 4])), (3, words([4; 4]))],
    );
    assert_eq!(c.vr[1], words([0x0000_0018; 4]));
}

#[test]
fn saturating_arithmetic_sets_vscr_sat() {
    // vaddubs: 0xF0 + 0x20 saturates, 0x10 + 0x20 does not.
    let mut x = [0x10u8; 16];
    x[0] = 0xF0;
    let c = op(vx(512, 1, 2, 3), &[(2, bytes(x)), (3, bytes([0x20; 16]))]);
    assert_eq!(c.vr[1].to_be_bytes()[..2], [0xFF, 0x30]);
    assert_ne!(c.vscr & vscr::SAT, 0);
    // No saturation leaves SAT as it was.
    let c = op(
        vx(512, 1, 2, 3),
        &[(2, bytes([1; 16])), (3, bytes([2; 16]))],
    );
    assert_eq!(c.vscr & vscr::SAT, 0);
    // vsubuws clamps at 0; vaddshs at 0x7FFF and -0x8000.
    let c = op(
        vx(1664, 1, 2, 3),
        &[(2, words([1, 5, 0, 9])), (3, words([2, 3, 0, 9]))],
    );
    assert_eq!(as_words(c.vr[1]), [0, 2, 0, 0]);
    let c = op(
        vx(832, 1, 2, 3),
        &[
            (2, halves([0x7000, 0x9000, 1, 0, 0, 0, 0, 0])),
            (3, halves([0x2000, 0x9000, 2, 0, 0, 0, 0, 0])),
        ],
    );
    assert_eq!(
        c.vr[1] >> 80,
        u128::from(0x7FFFu64 << 32 | 0x8000 << 16 | 3)
    );
    // vpkshus: signed halfwords to unsigned bytes, clamped.
    let c = op(
        vx(270, 1, 2, 3),
        &[
            (2, halves([0xFFFF, 0x0100, 0x0042, 0, 0, 0, 0, 0])),
            (3, halves([7; 8])),
        ],
    );
    assert_eq!(
        c.vr[1].to_be_bytes(),
        [0, 0xFF, 0x42, 0, 0, 0, 0, 0, 7, 7, 7, 7, 7, 7, 7, 7]
    );
    assert_ne!(c.vscr & vscr::SAT, 0);
    // vsum4sbs: four signed bytes plus the signed word of vB.
    let c = op(
        vx(1800, 1, 2, 3),
        &[(2, bytes([0xFF; 16])), (3, words([10, 0x7FFF_FFFF, 0, 4]))],
    );
    assert_eq!(as_words(c.vr[1]), [6, 0x7FFF_FFFB, 0xFFFF_FFFC, 0]);
    // vmsumshs: two signed products plus vC, saturated.
    let c = op(
        va(41, 1, 2, 3, 4),
        &[
            (2, halves([0x7FFF; 8])),
            (3, halves([0x7FFF; 8])),
            (4, words([0x7FFF_FFFF, 0, 0, 0])),
        ],
    );
    assert_eq!(
        as_words(c.vr[1]),
        [0x7FFF_FFFF, 0x7FFE_0002, 0x7FFE_0002, 0x7FFE_0002]
    );
    // vmhraddshs: (a*b + 0x4000) >> 15 + c.
    let c = op(
        va(33, 1, 2, 3, 4),
        &[
            (2, halves([0x4000; 8])),
            (3, halves([0x4000; 8])),
            (4, halves([1; 8])),
        ],
    );
    assert_eq!(c.vr[1], halves([0x2001; 8]));
    // mfvscr / mtvscr.
    let c = op(vx(1540, 1, 0, 0), &[]);
    assert_eq!(c.vr[1], u128::from(vscr::NJ));
    let c = op(vx(1604, 0, 0, 2), &[(2, 1)]);
    assert_eq!(c.vscr, vscr::SAT);
}

#[test]
fn multiplies_merges_splats_and_unpacks_use_element_numbering() {
    let a = bytes(core::array::from_fn(|k| k as u8 + 1));
    let b = bytes([2; 16]);
    // vmuleub: even elements 0, 2, ...; vmuloub: odd.
    let c = op(vx(520, 1, 2, 3), &[(2, a), (3, b)]);
    assert_eq!(c.vr[1], halves([2, 6, 10, 14, 18, 22, 26, 30]));
    let c = op(vx(8, 1, 2, 3), &[(2, a), (3, b)]);
    assert_eq!(c.vr[1], halves([4, 8, 12, 16, 20, 24, 28, 32]));
    // vmrghw / vmrglw.
    let (p, q) = (words([1, 2, 3, 4]), words([5, 6, 7, 8]));
    assert_eq!(
        op(vx(140, 1, 2, 3), &[(2, p), (3, q)]).vr[1],
        words([1, 5, 2, 6])
    );
    assert_eq!(
        op(vx(396, 1, 2, 3), &[(2, p), (3, q)]).vr[1],
        words([3, 7, 4, 8])
    );
    // vspltw 2, vspltisb -3 (the immediate is in the vA field).
    assert_eq!(op(vx(652, 1, 2, 3), &[(3, q)]).vr[1], words([7; 4]));
    assert_eq!(op(vx(780, 1, 0x1D, 0), &[]).vr[1], bytes([0xFD; 16]));
    // vupkhsb sign-extends the first eight bytes of vB.
    let c = op(
        vx(526, 1, 0, 2),
        &[(
            2,
            bytes([0x80, 0x7F, 1, 2, 3, 4, 5, 6, 9, 9, 9, 9, 9, 9, 9, 9]),
        )],
    );
    assert_eq!(c.vr[1], halves([0xFF80, 0x7F, 1, 2, 3, 4, 5, 6]));
    // vpkpx then vupkhpx: 32-bit pixels to 1-5-5-5 and back.
    let px = words([0x01F8_0800, 0x0000_00F8, 0, 0]);
    let c = op(vx(782, 1, 2, 2), &[(2, px)]);
    assert_eq!(c.vr[1] >> 96, u128::from(0xFC20u32 << 16 | 0x001F));
    let c = op(vx(846, 3, 0, 1), &[(1, c.vr[1])]);
    assert_eq!(as_words(c.vr[3])[..2], [0xFF1F_0100, 0x0000_001F]);
}

#[test]
fn compares_record_all_or_none_in_cr6() {
    let a = words([1, 2, 3, 4]);
    // vcmpequw. with everything equal: CR6 = 0b1000.
    let c = op(vc(134, 1, 2, 2), &[(2, a)]);
    assert_eq!((c.vr[1], c.cr_field(6)), (u128::MAX, 8));
    // vcmpgtsw. with nothing greater: CR6 = 0b0010.
    let c = op(vc(902, 1, 2, 3), &[(2, a), (3, words([5; 4]))]);
    assert_eq!((c.vr[1], c.cr_field(6)), (0, 2));
    // Mixed: neither bit; without Rc, CR6 untouched.
    let c = op(vc(646, 1, 2, 3), &[(2, a), (3, words([2; 4]))]);
    assert_eq!(
        (as_words(c.vr[1]), c.cr_field(6)),
        ([0, 0, u32::MAX, u32::MAX], 0)
    );
    let (mut c, mut r) = g4(&[vx(646, 1, 2, 3)]);
    c.cr = 0x0000_00F0;
    c.vr[2] = a;
    c.step(&mut r);
    assert_eq!(c.cr, 0x0000_00F0);
    // vcmpbfp.: in bounds when -b <= a <= b.
    let c = op(
        vc(966, 1, 2, 3),
        &[(2, floats([0.5, -2.0, 3.0, 0.0])), (3, floats([1.0; 4]))],
    );
    assert_eq!(as_words(c.vr[1]), [0, 0x4000_0000, 0x8000_0000, 0]);
    assert_eq!(c.cr_field(6), 0);
    let c = op(
        vc(966, 1, 2, 3),
        &[(2, floats([0.5; 4])), (3, floats([1.0; 4]))],
    );
    assert_eq!(c.cr_field(6), 2);
    // A NaN compares false.
    let c = op(vx(198, 1, 2, 2), &[(2, words([0x7FC0_0000; 4]))]);
    assert_eq!(c.vr[1], 0);
}

#[test]
fn vector_floating_point_follows_the_altivec_rules() {
    let x = floats([1.5, -2.0, 1.0e30, 0.25]);
    let y = floats([2.25, 0.5, 1.0e30, -0.25]);
    assert_eq!(
        as_floats(op(vx(10, 1, 2, 3), &[(2, x), (3, y)]).vr[1]),
        [3.75, -1.5, 2.0e30, 0.0]
    );
    assert_eq!(
        as_floats(op(vx(74, 1, 2, 3), &[(2, x), (3, y)]).vr[1]),
        [-0.75, -2.5, 0.0, 0.5]
    );
    // vmaddfp is fused: (1 + 2^-23) * (1 - 2^-23) + -1 = -2^-46, which a
    // rounded product would lose.
    let e = f32::EPSILON;
    let c = op(
        va(46, 1, 2, 3, 4),
        &[
            (2, floats([1.0 + e; 4])),
            (4, floats([1.0 - e; 4])),
            (3, floats([-1.0; 4])),
        ],
    );
    assert_eq!(as_floats(c.vr[1])[0], -(e * e));
    // vnmsubfp: -(a*c - b).
    let c = op(
        va(47, 1, 2, 3, 4),
        &[
            (2, floats([2.0; 4])),
            (4, floats([3.0; 4])),
            (3, floats([1.0; 4])),
        ],
    );
    assert_eq!(as_floats(c.vr[1]), [-5.0; 4]);
    // NaNs: the first NaN operand, quieted.
    let snan = 0x7F80_0001;
    let c = op(
        vx(10, 1, 2, 3),
        &[
            (2, words([1.0f32.to_bits(), snan, 0, 0])),
            (3, words([0x7FC0_1234; 4])),
        ],
    );
    assert_eq!(as_words(c.vr[1])[..2], [0x7FC0_1234, 0x7FC0_0001]);
    // Estimates and rounding.
    let c = op(
        vx(266, 1, 0, 2),
        &[(2, floats([4.0, -0.5, 0.0, f32::INFINITY]))],
    );
    assert_eq!(as_floats(c.vr[1]), [0.25, -2.0, f32::INFINITY, 0.0]);
    let c = op(vx(330, 1, 0, 2), &[(2, floats([4.0, 16.0, 1.0, 0.25]))]);
    assert_eq!(as_floats(c.vr[1]), [0.5, 0.25, 1.0, 2.0]);
    let c = op(vx(394, 1, 0, 2), &[(2, floats([3.0, -1.0, 0.0, 10.0]))]);
    assert_eq!(as_floats(c.vr[1]), [8.0, 0.5, 1.0, 1024.0]);
    let c = op(vx(458, 1, 0, 2), &[(2, floats([8.0, 0.5, 1.0, 1024.0]))]);
    assert_eq!(as_floats(c.vr[1]), [3.0, -1.0, 0.0, 10.0]);
    let r = floats([2.5, -2.5, 1.7, -1.2]);
    assert_eq!(
        as_floats(op(vx(522, 1, 0, 2), &[(2, r)]).vr[1]),
        [2.0, -2.0, 2.0, -1.0]
    );
    assert_eq!(
        as_floats(op(vx(586, 1, 0, 2), &[(2, r)]).vr[1]),
        [2.0, -2.0, 1.0, -1.0]
    );
    assert_eq!(
        as_floats(op(vx(650, 1, 0, 2), &[(2, r)]).vr[1]),
        [3.0, -2.0, 2.0, -1.0]
    );
    assert_eq!(
        as_floats(op(vx(714, 1, 0, 2), &[(2, r)]).vr[1]),
        [2.0, -3.0, 1.0, -2.0]
    );
    // max(+0, -0) = +0, min = -0.
    let c = op(
        vx(1034, 1, 2, 3),
        &[(2, floats([0.0; 4])), (3, floats([-0.0; 4]))],
    );
    assert_eq!(as_words(c.vr[1])[0], 0);
    let c = op(
        vx(1098, 1, 2, 3),
        &[(2, floats([0.0; 4])), (3, floats([-0.0; 4]))],
    );
    assert_eq!(as_words(c.vr[1])[0], 0x8000_0000);
    // Fixed-point conversions with a scale, saturating.
    let c = op(vx(842, 1, 4, 2), &[(2, words([32, (-48i32) as u32, 1, 0]))]);
    assert_eq!(as_floats(c.vr[1]), [2.0, -3.0, 0.0625, 0.0]);
    let c = op(
        vx(970, 1, 1, 2),
        &[(2, floats([1.75, -3.25, 3.0e9, f32::NAN]))],
    );
    assert_eq!(as_words(c.vr[1]), [3, (-6i32) as u32, i32::MAX as u32, 0]);
    assert_ne!(c.vscr & vscr::SAT, 0);
    let c = op(vx(906, 1, 0, 2), &[(2, floats([-1.0, 7.9, 5.0e9, 0.0]))]);
    assert_eq!(as_words(c.vr[1]), [0, 7, u32::MAX, 0]);
}

#[test]
fn non_java_mode_flushes_denormals_and_java_mode_keeps_them() {
    let tiny = f32::from_bits(0x0000_0010); // a denormal
    let c = op(
        vx(10, 1, 2, 3),
        &[(2, floats([tiny; 4])), (3, floats([0.0; 4]))],
    );
    assert_eq!(as_words(c.vr[1])[0], 0, "NJ: the input is zero");
    // A normal result that underflows into a denormal is flushed too.
    let small = f32::MIN_POSITIVE;
    let c = op(
        vx(74, 1, 2, 3),
        &[(2, floats([small * 1.5; 4])), (3, floats([small; 4]))],
    );
    assert_eq!(as_words(c.vr[1])[0], 0);
    // With NJ clear (Java mode) the denormal stays.
    let (mut c, mut r) = g4(&[vx(10, 1, 2, 3)]);
    c.vscr = 0;
    c.vr[2] = floats([tiny; 4]);
    c.step(&mut r);
    assert_eq!(as_words(c.vr[1])[0], 0x10);
}

#[test]
fn vector_code_runs_from_the_instruction_cache_and_follows_stores() {
    // A loop adding v2 into v1 eight times, run with RAM declared for the
    // instruction cache; then the loop's vadd is overwritten with a vsub.
    let lis = |rd: u32, v: u32| 15 << 26 | rd << 21 | v;
    let ori = |ra: u32, rs: u32, v: u32| 24 << 26 | rs << 21 | ra << 16 | v;
    let stw = |rs: u32, ra: u32, d: u32| 36 << 26 | rs << 21 | ra << 16 | d;
    let mtctr = 31 << 26 | 3 << 21 | 9 << 16 | 467 << 1;
    let bdnz = 16 << 26 | 16 << 21 | (0xFFFC & 0xFFFF);
    let prog = [
        li(3, 8),
        mtctr,
        vx(128, 1, 1, 2), // 0x1008: vadduwm v1,v1,v2
        bdnz,             // back to 0x1008
        lis(4, vx(1152, 1, 1, 2) >> 16),
        ori(4, 4, vx(1152, 1, 1, 2) & 0xFFFF),
        li(5, 0x1008),
        stw(4, 5, 0),
        li(3, 3),
        mtctr,
        18 << 26 | (0x1008u32.wrapping_sub(0x1028) & 0x03FF_FFFC), // b 0x1008
    ];
    let (mut c, mut r) = g4(&prog);
    c.use_jit = false; // (the interpreter's fetches and their counters)
    c.set_code_memory(0x1_0000, 0, 0);
    c.vr[2] = words([1, 2, 3, 4]);
    c.run(&mut r, 2 + 16);
    assert_eq!(c.vr[1], words([8, 16, 24, 32]));
    // Store the vsub over the vadd, branch back: the cache must follow.
    c.run(&mut r, 7 + 6);
    assert_eq!(c.vr[1], words([5, 10, 15, 20]));
    assert!(c.icache_stats().0 > 0, "the loop ran from the cache");
}

/// The 7400's thermal assist unit answers at once (the Mac OS calibrates
/// it with interrupts off and waited for ever for TIV), and its L2CR
/// invalidate and flush bits read back clear (its boot ROM polls them).
/// The 750 keeps L2CR as written; its thermal unit is the same.
#[test]
fn the_7400_thermal_unit_and_l2cr_self_clearing_bits() {
    let mut c = Cpu::with_model(CpuModel::Ppc7400);
    // Off (THRM3[E] clear): neither TIV nor TIN.
    c.write_spr(spr::THRM1, 50 << 23 | 1);
    assert_eq!(c.read_spr(spr::THRM1) >> 30, 0);
    c.write_spr(spr::THRM3, 1);
    // Threshold 50 above the junction (40): valid, not exceeded.
    assert_eq!(c.read_spr(spr::THRM1) >> 30, 0b01);
    // Threshold 30: exceeded.
    c.write_spr(spr::THRM1, 30 << 23 | 1);
    assert_eq!(c.read_spr(spr::THRM1) >> 30, 0b11);
    // TID: signal when below the threshold.
    c.write_spr(spr::THRM2, 50 << 23 | 4 | 1);
    assert_eq!(c.read_spr(spr::THRM2) >> 30, 0b11);
    // Not valid (V clear): nothing.
    c.write_spr(spr::THRM2, 50 << 23);
    assert_eq!(c.read_spr(spr::THRM2) >> 30, 0);
    // L2CR: L2I and L2HWF are done at once.
    c.write_spr(spr::L2CR, 0x8020_0800 | 0x0010_0000);
    assert_eq!(c.read_spr(spr::L2CR), 0x8010_0000);
    // MSSCR0: the L1 data cache hardware flush (DL1HWF) is done at once;
    // the other bits are kept.
    c.write_spr(spr::MSSCR0, 0x0080_0000 | 0x0000_4000);
    assert_eq!(c.read_spr(spr::MSSCR0), 0x0000_4000);
    let mut g3 = Cpu::with_model(CpuModel::Ppc750);
    g3.write_spr(spr::MSSCR0, 0x0080_0000);
    assert_eq!(g3.read_spr(spr::MSSCR0), 0x0080_0000, "the 750 keeps it");
    g3.write_spr(spr::L2CR, 0x8020_0800);
    assert_eq!(g3.read_spr(spr::L2CR), 0x8020_0800);
    g3.write_spr(spr::THRM3, 1);
    g3.write_spr(spr::THRM1, 30 << 23 | 1);
    assert_eq!(
        g3.read_spr(spr::THRM1) >> 30,
        0,
        "off unless the machine enables it"
    );
    g3.thermal_750 = true;
    assert_eq!(
        g3.read_spr(spr::THRM1) >> 30,
        0b11,
        "the 750 has the same thermal unit"
    );
}

/// The 604 (the PCI Power Macintoshes): version 4 in PVR, no vector unit,
/// no thermal assist unit, and HID1 and L2CR (which it does not have) kept
/// as plain registers rather than with the 7400's read-only and
/// self-clearing bits. Saved states keep the variant numbers of the 750
/// and the 7400.
#[test]
fn the_604_s_version_and_registers() {
    let mut c = Cpu::with_model(CpuModel::Ppc604);
    assert_eq!(c.read_spr(spr::PVR), 0x0004_0103);
    assert!(!c.model.has_altivec());
    c.write_spr(spr::HID1, 0xF000_0000);
    assert_eq!(c.read_spr(spr::HID1), 0xF000_0000);
    c.write_spr(spr::L2CR, 0x8020_0801);
    assert_eq!(c.read_spr(spr::L2CR), 0x8020_0801);
    c.write_spr(spr::THRM3, 1);
    c.write_spr(spr::THRM1, 30 << 23 | 1);
    assert_eq!(c.read_spr(spr::THRM1) >> 30, 0, "no thermal unit");
    let numbers = [CpuModel::Ppc750, CpuModel::Ppc7400, CpuModel::Ppc604]
        .map(|m| postcard::to_stdvec(&m).unwrap());
    assert_eq!(numbers, [vec![0], vec![1], vec![2]]);
}
