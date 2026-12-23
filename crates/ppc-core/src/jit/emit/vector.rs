//! AltiVec: the vector loads and stores and the opcode 4 operations.

use super::{gpr, vr, Asm, Emitter, CR, MSR, VSCR};
use crate::{msr, Cpu};
use dynasmrt::{dynasm, DynasmApi, DynasmLabelApi};

impl Emitter<'_> {
    /// `lvx`/`lvxl`, `stvx`/`stvxl` (the 16 bytes at the address rounded
    /// down to 16, RAM through the translation cache like any inline load
    /// or store; the register's bytes are the memory's in reverse order,
    /// see `vr`), `stvebx`/`stvehx`/`stvewx` (the element the address
    /// selects, at the address rounded down to its size) and
    /// `lvsl`/`lvsr`, while MSR[VEC] is set; else the interpreter (which
    /// raises the unavailable exception).
    pub(super) fn vector_memory(&mut self, k: usize, pc: u32, entry: u64, xo: u32) {
        let word = entry as u32;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        dynasm!(self.asm ; .arch x64 ; test DWORD [r15 + MSR], msr::VEC as i32 ; jz =>slow);
        self.base(a);
        dynasm!(self.asm ; .arch x64 ; add eax, [r15 + gpr(b)]);
        match xo {
            // lvsl: bytes sh, sh + 1, ...; lvsr: 16 - sh, 17 - sh, ...
            6 | 38 => {
                dynasm!(self.asm ; .arch x64 ; and eax, 15);
                if xo == 38 {
                    dynasm!(self.asm ; .arch x64 ; neg eax ; add eax, 16);
                }
                dynasm!(self.asm
                    ; .arch x64
                    ; mov rcx, QWORD 0x0101_0101_0101_0101
                    ; imul rax, rcx
                    // Elements 15 down to 8, then 7 down to 0.
                    ; mov rcx, QWORD 0x0809_0A0B_0C0D_0E0F
                    ; add rcx, rax
                    ; mov [r15 + vr(d)], rcx
                    ; mov rcx, QWORD 0x0001_0203_0405_0607
                    ; add rcx, rax
                    ; mov [r15 + vr(d) + 8], rcx
                );
            }
            103 | 359 => {
                dynasm!(self.asm ; .arch x64 ; and eax, -16);
                let device = self.asm.new_dynamic_label();
                self.ram_address(16, false, slow, Some(device));
                dynasm!(self.asm
                    ; .arch x64
                    ; mov rax, [r13 + rdx]
                    ; mov rcx, [r13 + rdx + 8]
                    ; bswap rax
                    ; bswap rcx
                    ; mov [r15 + vr(d) + 8], rax
                    ; mov [r15 + vr(d)], rcx
                    ; jmp =>done
                    ; =>device
                );
                // Elements 0 to 7 (the first eight bytes) are the upper half.
                self.device_load(16, None, done, |asm| {
                    dynasm!(asm ; .arch x64 ; mov [r15 + vr(d) + 8], rdx ; mov [r15 + vr(d)], rax);
                });
            }
            135 | 167 | 199 => {
                let n: i32 = match xo {
                    135 => 1,
                    167 => 2,
                    _ => 4,
                };
                dynasm!(self.asm ; .arch x64 ; and eax, -n);
                let device = self.asm.new_dynamic_label();
                self.ram_address(n, true, slow, Some(device));
                // The element at offset o of the 16 (the physical address
                // in `esi` has it, as the effective one does) is the host
                // integer at 16 - n - o in the register.
                let element = move |asm: &mut Asm| {
                    dynasm!(asm ; .arch x64 ; mov ecx, esi ; and ecx, 15 ; neg rcx);
                    match n {
                        1 => dynasm!(asm ; .arch x64 ; movzx r8d, BYTE [r15 + rcx + vr(d) + 15]),
                        2 => dynasm!(asm ; .arch x64 ; movzx r8d, WORD [r15 + rcx + vr(d) + 14]),
                        _ => dynasm!(asm ; .arch x64 ; mov r8d, [r15 + rcx + vr(d) + 12]),
                    }
                };
                dynasm!(self.asm ; .arch x64 ; mov esi, edx);
                element(self.asm);
                match n {
                    1 => dynasm!(self.asm ; .arch x64 ; mov [r13 + rdx], r8b),
                    2 => dynasm!(self.asm ; .arch x64 ; rol r8w, 8 ; mov [r13 + rdx], r8w),
                    _ => dynasm!(self.asm ; .arch x64 ; bswap r8d ; mov [r13 + rdx], r8d),
                }
                dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>device);
                self.device_store(n, None, (slow, done), element);
            }
            _ => {
                dynasm!(self.asm ; .arch x64 ; and eax, -16);
                let device = self.asm.new_dynamic_label();
                self.ram_address(16, true, slow, Some(device));
                dynasm!(self.asm
                    ; .arch x64
                    ; mov rax, [r15 + vr(d) + 8]
                    ; mov rcx, [r15 + vr(d)]
                    ; bswap rax
                    ; bswap rcx
                    ; mov [r13 + rdx], rax
                    ; mov [r13 + rdx + 8], rcx
                    ; jmp =>done
                    ; =>device
                );
                // Elements 0 to 7 are the register's upper half.
                self.device_store(16, None, (slow, done), |asm| {
                    dynasm!(asm ; .arch x64 ; mov rcx, [r15 + vr(d) + 8] ; mov r8, [r15 + vr(d)]);
                });
            }
        }
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>slow);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// `xmm` register `to` = the word `v` in each of its four lanes.
    // (dynasm's `Rx` converts the register number it is given.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn splat_word(&mut self, to: u8, v: u32) {
        dynasm!(self.asm
            ; .arch x64
            ; mov eax, v as i32
            ; movd Rx(to), eax
            ; pshufd Rx(to), Rx(to), 0
        );
    }

    /// Into `xmm7`'s lanes, all ones where the single in the same lane of
    /// `xmm` register `x` is a denormal or not a number (`xmm4`: the
    /// exponent mask, `xmm5`: the fraction mask; uses `xmm6`, `xmm3`,
    /// `xmm8`).
    // (dynasm's `Rx` converts the register number it is given.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn or_awkward(&mut self, x: u8) {
        dynasm!(self.asm
            ; .arch x64
            ; movdqa xmm6, Rx(x)
            ; pand xmm6, xmm4
            ; pxor xmm3, xmm3
            ; pcmpeqd xmm3, xmm6
            ; pcmpeqd xmm6, xmm4
            ; por xmm6, xmm3
            ; movdqa xmm3, Rx(x)
            ; pand xmm3, xmm5
            ; pxor xmm8, xmm8
            ; pcmpeqd xmm3, xmm8
            ; pandn xmm3, xmm6
            ; por xmm7, xmm3
        );
    }

    /// The opcode 4 (AltiVec) operations that are compiled, on the
    /// registers as they lie in memory (see `vr`): element-wise operations
    /// are the host's on the same lanes; the ones that order elements
    /// (merges, packs, unpacks, splats, `vperm`) are written for the
    /// reversed order. Of the operations that saturate, `vmsumshs`,
    /// `vsumsws`, `vsum2sws` and `vpkswss` are compiled for the case in
    /// which nothing does: a result out of range sends the instruction to
    /// the interpreter, which saturates it and sets VSCR[SAT]. Left to the
    /// interpreter: the others that saturate, the record forms of the
    /// compares, the rest, and any of them while MSR[VEC] is clear. The single-precision operations
    /// (`vaddfp`, `vsubfp`, `vmaddfp`, `vnmsubfp`) are compiled for the
    /// plain case only: a lane that is a denormal or not a number, in an
    /// operand or in the result, sends the instruction to the interpreter
    /// (`altivec.rs` has the rules for those).
    pub(super) fn vector(&mut self, k: usize, pc: u32, entry: u64) {
        let word = entry as u32;
        let d = Cpu::rd(word);
        let (a, b) = (Cpu::ra(word), Cpu::rb(word));
        let c = ((word >> 6) & 31) as usize;
        let (va, xo) = (word & 0x3F, word & 0x7FF);
        let uimm = (word >> 16) & 31;
        let simm = ((uimm as i32) << 27) >> 27;
        // What kind it is, as `Cpu::altivec` sorts them: the VA forms, the
        // compares (by ten bits, the eleventh their record bit), the rest.
        #[derive(PartialEq)]
        enum Kind {
            Va,
            Compare,
            Vx,
        }
        let kind = if (32..=47).contains(&va) {
            Kind::Va
        } else if matches!(
            xo & 0x3FF,
            6 | 70 | 134 | 198 | 454 | 518 | 582 | 646 | 710 | 774 | 838 | 902 | 966
        ) {
            Kind::Compare
        } else {
            Kind::Vx
        };
        let compiled = match kind {
            Kind::Va => match va {
                34 | 41 | 42 | 44 => true,
                43 => self.ssse3,
                46 | 47 => self.fma,
                _ => false,
            },
            Kind::Compare => matches!(
                xo & 0x3FF,
                6 | 70 | 134 | 774 | 838 | 902 | 198 | 454 | 710 | 966
            ),
            Kind::Vx => {
                matches!(
                    xo,
                    388 | 644 | 900 if self.avx2
                ) || matches!(
                    xo,
                    266 | 330
                        | 778
                        | 842
                        | 1540
                        | 1604
                        | 462
                        | 1672
                        | 1928
                        | 0
                        | 64
                        | 128
                        | 1024
                        | 1088
                        | 1152
                        | 2
                        | 514
                        | 322
                        | 834
                        | 1026
                        | 1090
                        | 1028
                        | 1092
                        | 1156
                        | 1220
                        | 1284
                        | 12
                        | 268
                        | 76
                        | 332
                        | 140
                        | 396
                        | 524
                        | 588
                        | 652
                        | 780
                        | 844
                        | 908
                        | 14
                        | 78
                        | 526
                        | 654
                        | 590
                        | 718
                        | 10
                        | 74
                )
            }
        };
        if !compiled {
            return self.interpret(k, pc, entry);
        }
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        if kind == Kind::Vx && xo == 1604 {
            // mtvscr: NJ and SAT from b's last word; no register changes.
            dynasm!(self.asm
                ; .arch x64
                ; test DWORD [r15 + MSR], msr::VEC as i32
                ; jz =>slow
                ; mov eax, [r15 + vr(b)]
                ; and eax, (crate::vscr::NJ | crate::vscr::SAT) as i32
                ; mov [r15 + VSCR], eax
                ; jmp =>done
                ; =>slow
            );
            self.interpret(k, pc, entry);
            dynasm!(self.asm ; .arch x64 ; =>done);
            return;
        }
        dynasm!(self.asm
            ; .arch x64
            ; test DWORD [r15 + MSR], msr::VEC as i32
            ; jz =>slow
            ; movdqu xmm0, [r15 + vr(a)]
            ; movdqu xmm1, [r15 + vr(b)]
        );
        // The result is left in xmm0.
        match kind {
            Kind::Va => {
                dynasm!(self.asm ; .arch x64 ; movdqu xmm2, [r15 + vr(c)]);
                match va {
                    // vmladduhm: a * b + c in each halfword.
                    34 => dynasm!(self.asm ; .arch x64 ; pmullw xmm0, xmm1 ; paddw xmm0, xmm2),
                    // vmsumshs: the two products of each word's halfwords
                    // and c's word, while nothing saturates: `pmaddwd`
                    // gives 0x80000000 only for the one sum of products
                    // that does not fit (2^31), and adding c overflows
                    // when both have one sign and the sum the other.
                    41 => dynasm!(self.asm
                        ; .arch x64
                        ; pmaddwd xmm0, xmm1
                        ; pcmpeqd xmm3, xmm3
                        ; pslld xmm3, 31
                        ; pcmpeqd xmm3, xmm0
                        ; movdqa xmm4, xmm0
                        ; pxor xmm4, xmm2
                        ; paddd xmm0, xmm2
                        ; pxor xmm2, xmm0
                        ; pandn xmm4, xmm2
                        ; por xmm4, xmm3
                        ; movmskps eax, xmm4
                        ; test eax, eax
                        ; jnz =>slow
                    ),
                    // vsldoi: bytes sh to sh + 15 of a then b; as numbers,
                    // a moved up by sh bytes with b's top bytes below.
                    44 => {
                        let sh = ((word >> 6) & 15) as i8;
                        dynasm!(self.asm
                            ; .arch x64
                            ; pslldq xmm0, sh
                            ; psrldq xmm1, 16 - sh
                            ; por xmm0, xmm1
                        );
                    }
                    // vsel: b where c's bit is set, else a.
                    42 => dynasm!(self.asm
                        ; .arch x64
                        ; pand xmm1, xmm2
                        ; pandn xmm2, xmm0
                        ; por xmm2, xmm1
                        ; movdqa xmm0, xmm2
                    ),
                    // vperm: byte element c & 31 of a then b. Element e is
                    // host byte 15 - e, so the host index is the low four
                    // bits complemented; bit 4 chooses b.
                    43 => {
                        self.splat_word(3, 0x0F0F_0F0F);
                        dynasm!(self.asm
                            ; .arch x64
                            ; movdqa xmm4, xmm2
                            ; pand xmm4, xmm3
                            ; pxor xmm4, xmm3
                            ; pshufb xmm0, xmm4
                            ; pshufb xmm1, xmm4
                            // All ones in the bytes whose bit 4 is set.
                            ; psllw xmm2, 3
                            ; pxor xmm5, xmm5
                            ; pcmpgtb xmm5, xmm2
                            ; pand xmm1, xmm5
                            ; pandn xmm5, xmm0
                            ; por xmm5, xmm1
                            ; movdqa xmm0, xmm5
                        );
                    }
                    // vmaddfp a * c + b, vnmsubfp -(a * c - b): fused.
                    _ => {
                        self.splat_word(4, 0x7F80_0000);
                        self.splat_word(5, 0x007F_FFFF);
                        dynasm!(self.asm ; .arch x64 ; pxor xmm7, xmm7);
                        self.or_awkward(0);
                        self.or_awkward(1);
                        self.or_awkward(2);
                        if va == 46 {
                            dynasm!(self.asm ; .arch x64 ; vfmadd213ps xmm0, xmm2, xmm1);
                        } else {
                            dynasm!(self.asm
                                ; .arch x64
                                ; vfmsub213ps xmm0, xmm2, xmm1
                                ; pcmpeqd xmm1, xmm1
                                ; pslld xmm1, 31
                                ; pxor xmm0, xmm1
                            );
                        }
                        self.or_awkward(0);
                        dynasm!(self.asm ; .arch x64 ; pmovmskb eax, xmm7 ; test eax, eax ; jnz =>slow);
                    }
                }
            }
            Kind::Compare => match xo & 0x3FF {
                6 => dynasm!(self.asm ; .arch x64 ; pcmpeqb xmm0, xmm1),
                70 => dynasm!(self.asm ; .arch x64 ; pcmpeqw xmm0, xmm1),
                134 => dynasm!(self.asm ; .arch x64 ; pcmpeqd xmm0, xmm1),
                774 => dynasm!(self.asm ; .arch x64 ; pcmpgtb xmm0, xmm1),
                838 => dynasm!(self.asm ; .arch x64 ; pcmpgtw xmm0, xmm1),
                902 => dynasm!(self.asm ; .arch x64 ; pcmpgtd xmm0, xmm1),
                // vcmpeqfp, vcmpgefp, vcmpgtfp, vcmpbfp, for plain lanes
                // (a denormal is read as VSCR[NJ] says: the interpreter's).
                _ => {
                    self.splat_word(4, 0x7F80_0000);
                    self.splat_word(5, 0x007F_FFFF);
                    dynasm!(self.asm ; .arch x64 ; pxor xmm7, xmm7);
                    self.or_awkward(0);
                    self.or_awkward(1);
                    dynasm!(self.asm ; .arch x64 ; pmovmskb eax, xmm7 ; test eax, eax ; jnz =>slow);
                    match xo & 0x3FF {
                        198 => dynasm!(self.asm ; .arch x64 ; cmpeqps xmm0, xmm1),
                        454 => {
                            dynasm!(self.asm ; .arch x64 ; cmpleps xmm1, xmm0 ; movdqa xmm0, xmm1)
                        }
                        710 => {
                            dynasm!(self.asm ; .arch x64 ; cmpltps xmm1, xmm0 ; movdqa xmm0, xmm1)
                        }
                        // vcmpbfp: the first bit of a word where a > b,
                        // the second where a < -b.
                        _ => dynasm!(self.asm
                            ; .arch x64
                            ; pcmpeqd xmm3, xmm3
                            ; pslld xmm3, 31
                            ; movdqa xmm2, xmm1
                            ; pxor xmm2, xmm3
                            ; cmpltps xmm1, xmm0
                            ; pand xmm1, xmm3
                            ; cmpltps xmm0, xmm2
                            ; psrld xmm3, 1
                            ; pand xmm0, xmm3
                            ; por xmm0, xmm1
                        ),
                    }
                }
            },
            Kind::Vx => match xo {
                // vrefp 1 / b, vrsqrtefp 1 / sqrt(b), as exact as the
                // interpreter's, for plain lanes and results.
                266 | 330 => {
                    self.splat_word(4, 0x7F80_0000);
                    self.splat_word(5, 0x007F_FFFF);
                    dynasm!(self.asm ; .arch x64 ; pxor xmm7, xmm7);
                    self.or_awkward(1);
                    self.splat_word(0, 0x3F80_0000);
                    if xo == 330 {
                        dynasm!(self.asm ; .arch x64 ; sqrtps xmm1, xmm1);
                    }
                    dynasm!(self.asm ; .arch x64 ; divps xmm0, xmm1);
                    self.or_awkward(0);
                    dynasm!(self.asm ; .arch x64 ; pmovmskb eax, xmm7 ; test eax, eax ; jnz =>slow);
                }
                // vcfux, vcfsx: b's words as numbers, divided by 2^UIMM
                // (one rounding, since the division is exact). An
                // unsigned word with its top bit set is the
                // interpreter's.
                778 | 842 => {
                    if xo == 778 {
                        dynasm!(self.asm ; .arch x64 ; movmskps eax, xmm1 ; test eax, eax ; jnz =>slow);
                    }
                    self.splat_word(2, (127 - uimm) << 23);
                    dynasm!(self.asm ; .arch x64 ; cvtdq2ps xmm0, xmm1 ; mulps xmm0, xmm2);
                }
                // mfvscr: VSCR in the last word, the rest 0.
                1540 => dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + VSCR] ; movd xmm0, eax),
                // vslw, vsrw, vsraw: each word by the low five bits of
                // b's word.
                388 | 644 | 900 => {
                    self.splat_word(2, 31);
                    dynasm!(self.asm ; .arch x64 ; pand xmm1, xmm2);
                    match xo {
                        388 => dynasm!(self.asm ; .arch x64 ; vpsllvd xmm0, xmm0, xmm1),
                        644 => dynasm!(self.asm ; .arch x64 ; vpsrlvd xmm0, xmm0, xmm1),
                        _ => dynasm!(self.asm ; .arch x64 ; vpsravd xmm0, xmm0, xmm1),
                    }
                }
                // vpkswss: a's words then b's as halfwords, while each
                // fits one (x + 0x8000 is then under 0x10000).
                462 => {
                    self.splat_word(2, 0x8000);
                    dynasm!(self.asm
                        ; .arch x64
                        ; movdqa xmm3, xmm0
                        ; paddd xmm3, xmm2
                        ; paddd xmm2, xmm1
                        ; por xmm3, xmm2
                        ; psrld xmm3, 16
                        ; pxor xmm4, xmm4
                        ; pcmpeqd xmm3, xmm4
                        ; movmskps eax, xmm3
                        ; cmp eax, 15
                        ; jne =>slow
                        ; packssdw xmm1, xmm0
                        ; movdqa xmm0, xmm1
                    );
                }
                // vsum2sws: elements 1 and 3 are the sums of a's first
                // and second pair of words with b's element 1 and 3, the
                // others 0; vsumsws: element 3 is the sum of a's four
                // words and b's element 3. While the sums fit a word.
                1672 => dynasm!(self.asm
                    ; .arch x64
                    ; movsxd rax, DWORD [r15 + vr(a)]
                    ; movsxd rcx, DWORD [r15 + vr(a) + 4]
                    ; add rax, rcx
                    ; movsxd rcx, DWORD [r15 + vr(b)]
                    ; add rax, rcx
                    ; movsxd rcx, eax
                    ; cmp rcx, rax
                    ; jne =>slow
                    ; movsxd rdx, DWORD [r15 + vr(a) + 8]
                    ; movsxd rcx, DWORD [r15 + vr(a) + 12]
                    ; add rdx, rcx
                    ; movsxd rcx, DWORD [r15 + vr(b) + 8]
                    ; add rdx, rcx
                    ; movsxd rcx, edx
                    ; cmp rcx, rdx
                    ; jne =>slow
                    ; movd xmm0, eax
                    ; movd xmm1, edx
                    ; punpcklqdq xmm0, xmm1
                ),
                1928 => dynasm!(self.asm
                    ; .arch x64
                    ; movsxd rax, DWORD [r15 + vr(a)]
                    ; movsxd rcx, DWORD [r15 + vr(a) + 4]
                    ; add rax, rcx
                    ; movsxd rcx, DWORD [r15 + vr(a) + 8]
                    ; add rax, rcx
                    ; movsxd rcx, DWORD [r15 + vr(a) + 12]
                    ; add rax, rcx
                    ; movsxd rcx, DWORD [r15 + vr(b)]
                    ; add rax, rcx
                    ; movsxd rcx, eax
                    ; cmp rcx, rax
                    ; jne =>slow
                    ; movd xmm0, eax
                ),
                0 => dynasm!(self.asm ; .arch x64 ; paddb xmm0, xmm1),
                64 => dynasm!(self.asm ; .arch x64 ; paddw xmm0, xmm1),
                128 => dynasm!(self.asm ; .arch x64 ; paddd xmm0, xmm1),
                1024 => dynasm!(self.asm ; .arch x64 ; psubb xmm0, xmm1),
                1088 => dynasm!(self.asm ; .arch x64 ; psubw xmm0, xmm1),
                1152 => dynasm!(self.asm ; .arch x64 ; psubd xmm0, xmm1),
                2 => dynasm!(self.asm ; .arch x64 ; pmaxub xmm0, xmm1),
                514 => dynasm!(self.asm ; .arch x64 ; pminub xmm0, xmm1),
                322 => dynasm!(self.asm ; .arch x64 ; pmaxsw xmm0, xmm1),
                834 => dynasm!(self.asm ; .arch x64 ; pminsw xmm0, xmm1),
                1026 => dynasm!(self.asm ; .arch x64 ; pavgb xmm0, xmm1),
                1090 => dynasm!(self.asm ; .arch x64 ; pavgw xmm0, xmm1),
                1028 => dynasm!(self.asm ; .arch x64 ; pand xmm0, xmm1),
                // vandc: a and not b.
                1092 => dynasm!(self.asm ; .arch x64 ; pandn xmm1, xmm0 ; movdqa xmm0, xmm1),
                1156 => dynasm!(self.asm ; .arch x64 ; por xmm0, xmm1),
                1220 => dynasm!(self.asm ; .arch x64 ; pxor xmm0, xmm1),
                1284 => dynasm!(self.asm
                    ; .arch x64
                    ; por xmm0, xmm1
                    ; pcmpeqd xmm2, xmm2
                    ; pxor xmm0, xmm2
                ),
                // The merges: a's element, then b's, from the first half
                // of the elements (the host's upper half) or the second.
                12 => dynasm!(self.asm ; .arch x64 ; punpckhbw xmm1, xmm0 ; movdqa xmm0, xmm1),
                268 => dynasm!(self.asm ; .arch x64 ; punpcklbw xmm1, xmm0 ; movdqa xmm0, xmm1),
                76 => dynasm!(self.asm ; .arch x64 ; punpckhwd xmm1, xmm0 ; movdqa xmm0, xmm1),
                332 => dynasm!(self.asm ; .arch x64 ; punpcklwd xmm1, xmm0 ; movdqa xmm0, xmm1),
                140 => dynasm!(self.asm ; .arch x64 ; punpckhdq xmm1, xmm0 ; movdqa xmm0, xmm1),
                396 => dynasm!(self.asm ; .arch x64 ; punpckldq xmm1, xmm0 ; movdqa xmm0, xmm1),
                // The splats of an element of b...
                524 => {
                    let at = vr(b) + 15 - (uimm & 15) as i32;
                    dynasm!(self.asm
                        ; .arch x64
                        ; movzx eax, BYTE [r15 + at]
                        ; imul eax, eax, 0x0101_0101
                        ; movd xmm0, eax
                        ; pshufd xmm0, xmm0, 0
                    );
                }
                588 => {
                    let at = vr(b) + 2 * (7 - (uimm & 7) as i32);
                    dynasm!(self.asm
                        ; .arch x64
                        ; movzx eax, WORD [r15 + at]
                        ; imul eax, eax, 0x0001_0001
                        ; movd xmm0, eax
                        ; pshufd xmm0, xmm0, 0
                    );
                }
                652 => {
                    let at = vr(b) + 4 * (3 - (uimm & 3) as i32);
                    dynasm!(self.asm ; .arch x64 ; movd xmm0, DWORD [r15 + at] ; pshufd xmm0, xmm0, 0);
                }
                // ...and of the sign-extended immediate.
                780 => self.splat_word(0, (simm as u8 as u32).wrapping_mul(0x0101_0101)),
                844 => self.splat_word(0, (simm as u16 as u32).wrapping_mul(0x0001_0001)),
                908 => self.splat_word(0, simm as u32),
                // vpkuhum, vpkuwum: the low half of each of a's elements,
                // then of b's (b's go to the host's lower half).
                14 => dynasm!(self.asm
                    ; .arch x64
                    ; pcmpeqd xmm2, xmm2
                    ; psrlw xmm2, 8
                    ; pand xmm0, xmm2
                    ; pand xmm1, xmm2
                    ; packuswb xmm1, xmm0
                    ; movdqa xmm0, xmm1
                ),
                78 => dynasm!(self.asm
                    ; .arch x64
                    ; pslld xmm0, 16
                    ; psrad xmm0, 16
                    ; pslld xmm1, 16
                    ; psrad xmm1, 16
                    ; packssdw xmm1, xmm0
                    ; movdqa xmm0, xmm1
                ),
                // The sign-extending unpacks of b's first or second half.
                526 => {
                    dynasm!(self.asm ; .arch x64 ; punpckhbw xmm1, xmm1 ; psraw xmm1, 8 ; movdqa xmm0, xmm1)
                }
                654 => {
                    dynasm!(self.asm ; .arch x64 ; punpcklbw xmm1, xmm1 ; psraw xmm1, 8 ; movdqa xmm0, xmm1)
                }
                590 => {
                    dynasm!(self.asm ; .arch x64 ; punpckhwd xmm1, xmm1 ; psrad xmm1, 16 ; movdqa xmm0, xmm1)
                }
                718 => {
                    dynasm!(self.asm ; .arch x64 ; punpcklwd xmm1, xmm1 ; psrad xmm1, 16 ; movdqa xmm0, xmm1)
                }
                // vaddfp, vsubfp.
                _ => {
                    self.splat_word(4, 0x7F80_0000);
                    self.splat_word(5, 0x007F_FFFF);
                    dynasm!(self.asm ; .arch x64 ; pxor xmm7, xmm7);
                    self.or_awkward(0);
                    self.or_awkward(1);
                    if xo == 10 {
                        dynasm!(self.asm ; .arch x64 ; addps xmm0, xmm1);
                    } else {
                        dynasm!(self.asm ; .arch x64 ; subps xmm0, xmm1);
                    }
                    self.or_awkward(0);
                    dynasm!(self.asm ; .arch x64 ; pmovmskb eax, xmm7 ; test eax, eax ; jnz =>slow);
                }
            },
        }
        if kind == Kind::Compare && xo & 0x400 != 0 {
            // The record form: CR6 says whether every element is true (8)
            // and whether none is (2); for vcmpbfp, only whether every
            // element is within the bounds (2).
            if xo & 0x3FF == 966 {
                dynasm!(self.asm
                    ; .arch x64
                    ; pxor xmm2, xmm2
                    ; pcmpeqd xmm2, xmm0
                    ; movmskps eax, xmm2
                    ; xor ecx, ecx
                    ; cmp eax, 15
                    ; sete cl
                    ; shl ecx, 5
                );
            } else {
                dynasm!(self.asm
                    ; .arch x64
                    ; pmovmskb eax, xmm0
                    ; xor ecx, ecx
                    ; cmp eax, 0xFFFF
                    ; sete cl
                    ; shl ecx, 7
                    ; xor edx, edx
                    ; test eax, eax
                    ; setz dl
                    ; shl edx, 5
                    ; or ecx, edx
                );
            }
            dynasm!(self.asm
                ; .arch x64
                ; mov eax, [r15 + CR]
                ; and eax, !0xF0
                ; or eax, ecx
                ; mov [r15 + CR], eax
            );
        }
        dynasm!(self.asm ; .arch x64 ; movdqu [r15 + vr(d)], xmm0 ; jmp =>done ; =>slow);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }
}
