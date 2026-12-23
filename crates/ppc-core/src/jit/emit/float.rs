//! Floating point: loads and stores, FPSCR[FPRF] and the arithmetic of
//! opcodes 59 and 63.

use super::{fpr, gpr, Emitter, Fop, CR, FPSCR, MSR};
use crate::{msr, Cpu};
use dynasmrt::{dynasm, DynasmApi, DynasmLabelApi};

impl Emitter<'_> {
    /// A floating-point load or store (`kind`: 48 `lfs`, 50 `lfd`, 52
    /// `stfs`, 54 `stfd`; with update, indexed): inline for RAM while
    /// MSR[FP] is set, as `Cpu::fp_access` does it (a single is converted
    /// to and from the double in the register; a double is its 8 bytes),
    /// else the interpreter (which also raises the unavailable exception).
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn fp_memory(
        &mut self,
        k: usize,
        pc: u32,
        entry: u64,
        kind: u32,
        update: bool,
        indexed: bool,
    ) {
        let word = entry as u32;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        let hd = self.f(d);
        dynasm!(self.asm ; .arch x64 ; test DWORD [r15 + MSR], msr::FP as i32 ; jz =>slow);
        if update {
            dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + gpr(a)]);
        } else {
            self.base(a);
        }
        if indexed {
            dynasm!(self.asm ; .arch x64 ; add eax, [r15 + gpr(b)]);
        } else {
            dynasm!(self.asm ; .arch x64 ; add eax, word as i16 as i32);
        }
        dynasm!(self.asm ; .arch x64 ; mov esi, eax);
        let size = if kind == 48 || kind == 52 { 4 } else { 8 };
        let device = self.asm.new_dynamic_label();
        self.ram_address(size, kind >= 52, slow, Some(device));
        match kind {
            48 => {
                dynasm!(self.asm
                    ; .arch x64
                    ; mov ecx, [r13 + rdx]
                    ; bswap ecx
                    ; movd xmm0, ecx
                    ; cvtss2sd xmm0, xmm0
                    ; movsd [r15 + fpr(d)], xmm0
                );
                if let Some(h) = hd {
                    dynasm!(self.asm ; .arch x64 ; movapd Rx(h), xmm0);
                }
            }
            50 => {
                dynasm!(self.asm
                    ; .arch x64
                    ; mov rcx, [r13 + rdx]
                    ; bswap rcx
                    ; mov [r15 + fpr(d)], rcx
                );
                if let Some(h) = hd {
                    dynasm!(self.asm ; .arch x64 ; movq Rx(h), rcx);
                }
            }
            52 => {
                match hd {
                    Some(h) => dynasm!(self.asm ; .arch x64 ; cvtsd2ss xmm0, Rx(h)),
                    None => dynasm!(self.asm
                        ; .arch x64
                        ; movsd xmm0, [r15 + fpr(d)]
                        ; cvtsd2ss xmm0, xmm0
                    ),
                }
                dynasm!(self.asm
                    ; .arch x64
                    ; movd ecx, xmm0
                    ; bswap ecx
                    ; mov [r13 + rdx], ecx
                );
            }
            _ => {
                match hd {
                    Some(h) => dynasm!(self.asm ; .arch x64 ; movq rcx, Rx(h)),
                    None => dynasm!(self.asm ; .arch x64 ; mov rcx, [r15 + fpr(d)]),
                }
                dynasm!(self.asm ; .arch x64 ; bswap rcx ; mov [r13 + rdx], rcx);
            }
        }
        if update {
            self.wr(a, 6);
        }
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>device);
        if kind < 52 {
            self.device_load(size, update.then_some(a), done, |asm| {
                if kind == 48 {
                    dynasm!(asm
                        ; .arch x64
                        ; movd xmm0, eax
                        ; cvtss2sd xmm0, xmm0
                        ; movsd [r15 + fpr(d)], xmm0
                    );
                } else {
                    dynasm!(asm ; .arch x64 ; mov [r15 + fpr(d)], rax);
                }
            });
        } else {
            self.device_store(size, update.then_some(a), (slow, done), |asm| {
                if kind == 52 {
                    dynasm!(asm
                        ; .arch x64
                        ; movsd xmm0, [r15 + fpr(d)]
                        ; cvtsd2ss xmm0, xmm0
                        ; movd r8d, xmm0
                    );
                } else {
                    dynasm!(asm ; .arch x64 ; mov r8, [r15 + fpr(d)]);
                }
            });
        }
        dynasm!(self.asm ; .arch x64 ; =>slow);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// FPSCR[FPRF] from the result whose bits are in `rax`, as
    /// `Cpu::set_fprf` classifies it.
    pub(super) fn fprf(&mut self) {
        dynasm!(self.asm
            ; .arch x64
            ; mov rdx, rax
            ; shr rdx, 63
            ; mov rcx, rax
            ; add rcx, rcx
            ; jz >zero
            // Normal 4 (8 negative), infinite 5 (9), denormal 0x14 (0x18).
            ; mov edi, 4
            ; mov r8, rcx
            ; shr r8, 53
            ; jz >denormal
            ; cmp r8d, 0x7FF
            ; jne >class
            ; mov edi, 5
            ; shl rcx, 11
            ; jz >class
            // Not a number: 0x11 whatever the sign.
            ; mov edi, 0x11
            ; xor edx, edx
            ; jmp >class
            ; denormal:
            ; mov edi, 0x14
            ; jmp >class
            // Zero: 2 (0x12 negative).
            ; zero:
            ; mov edi, 2
            ; shl edx, 2
            ; class:
            ; lea edi, [rdi + rdx * 4]
            ; shl edi, 12
            ; mov ecx, [r15 + FPSCR]
            ; and ecx, !0x1F000
            ; or ecx, edi
            ; mov [r15 + FPSCR], ecx
        );
    }

    /// The arithmetic of opcodes 59 and 63 that is compiled, exactly as
    /// `fpu.rs` computes it on host doubles (round to nearest, whatever
    /// FPSCR[RN]; no exception flags): add, subtract, multiply, divide and
    /// the multiply-add family in both precisions, `frsp`, the moves
    /// (`fmr`, `fneg`, `fabs`, `fnabs`), `fcmpu`/`fcmpo`, `fctiw` and
    /// `fctiwz`. Left to the interpreter: the record forms (Rc), the other
    /// operations, an instruction while MSR[FP] is clear (the unavailable
    /// exception), and whatever the inline code does not settle the same
    /// way for certain: a result that is not a number (which payload it
    /// carries depends on how the interpreter was compiled), a conversion
    /// that overflows, and `fctiw` when FPSCR[RN] is not round to nearest.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn fp_op(&mut self, k: usize, pc: u32, entry: u64) {
        let word = entry as u32;
        let single = word >> 26 == 59;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let c = ((word >> 6) & 31) as usize;
        let (x5, x10) = ((word >> 1) & 0x1F, (word >> 1) & 0x3FF);
        let a_form = matches!(x5, 18 | 20 | 21 | 25 | 28..=31) || (x5 == 23 && !single);
        let fpscr_op = !single && !a_form && matches!(x10, 583 | 711 | 38 | 70);
        let known = a_form
            || fpscr_op
            || (!single && matches!(x10, 0 | 32 | 12 | 14 | 15 | 40 | 72 | 136 | 264));
        if word & 1 != 0 || !known || (a_form && x5 >= 28 && !self.fma) {
            return self.interpret(k, pc, entry);
        }
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        // The host registers of the FPRs this instruction reads and
        // writes (see `Emitter::f`): frD unless the field is a bit or a CR
        // field, frA and frC where the form has them, frB except for
        // `mtfsf` (which reads its low word from the `Cpu`) and the rest
        // of the FPSCR instructions.
        let compare = !a_form && matches!(x10, 0 | 32);
        let hd = if (fpscr_op && x10 != 583) || compare {
            None
        } else {
            self.f(d)
        };
        let ha = if a_form || compare { self.f(a) } else { None };
        let hb = if fpscr_op || (a_form && x5 == 25) {
            None
        } else {
            self.f(b)
        };
        let hc = if a_form && matches!(x5, 23 | 25 | 28..=31) {
            self.f(c)
        } else {
            None
        };
        dynasm!(self.asm ; .arch x64 ; test DWORD [r15 + MSR], msr::FP as i32 ; jz =>slow);
        if fpscr_op {
            match x10 {
                // mffs: FPSCR under the bits the interpreter puts above it.
                583 => {
                    dynasm!(self.asm
                        ; .arch x64
                        ; mov eax, [r15 + FPSCR]
                        ; mov rcx, QWORD 0xFFF8_0000_0000_0000u64 as i64
                        ; or rax, rcx
                    );
                    self.fput(d, hd);
                }
                // mtfsf: the fields FM names, from the low word of frB.
                711 => {
                    let fm = (word >> 17) & 0xFF;
                    let m = (0..8)
                        .filter(|k| fm & (0x80 >> k) != 0)
                        .fold(0u32, |m, k| m | 0xF << (28 - 4 * k))
                        as i32;
                    dynasm!(self.asm
                        ; .arch x64
                        ; mov eax, [r15 + fpr(b)]
                        ; and eax, m
                        ; mov ecx, [r15 + FPSCR]
                        ; and ecx, !m
                        ; or ecx, eax
                        ; mov [r15 + FPSCR], ecx
                    );
                }
                // mtfsb1, mtfsb0: bit crbD.
                38 => {
                    dynasm!(self.asm ; .arch x64 ; or DWORD [r15 + FPSCR], (0x8000_0000u32 >> d) as i32)
                }
                _ => {
                    dynasm!(self.asm ; .arch x64 ; and DWORD [r15 + FPSCR], !(0x8000_0000u32 >> d) as i32)
                }
            }
            dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>slow);
            self.interpret(k, pc, entry);
            dynasm!(self.asm ; .arch x64 ; =>done);
            return;
        }
        if a_form || x10 == 12 {
            if a_form {
                self.fop(Fop::Load, a, ha);
                match x5 {
                    18 => self.fop(Fop::Div, b, hb),
                    20 => self.fop(Fop::Sub, b, hb),
                    21 => self.fop(Fop::Add, b, hb),
                    25 => self.fop(Fop::Mul, c, hc),
                    // fsel: c when a >= 0 (not when a is not a number),
                    // else b. (The moves leave the flags alone.)
                    23 => {
                        dynasm!(self.asm ; .arch x64 ; xorpd xmm1, xmm1 ; ucomisd xmm0, xmm1);
                        self.fop(Fop::Load, c, hc);
                        dynasm!(self.asm ; .arch x64 ; jae >chosen);
                        self.fop(Fop::Load, b, hb);
                        dynasm!(self.asm ; .arch x64 ; chosen:);
                    }
                    // a * c - b (fmsub, and fnmsub negated below).
                    28 | 30 => {
                        self.fop(Fop::Load1, c, hc);
                        self.fop(Fop::Fmsub, b, hb);
                    }
                    // a * c + b (fmadd, and fnmadd negated below).
                    _ => {
                        self.fop(Fop::Load1, c, hc);
                        self.fop(Fop::Fmadd, b, hb);
                    }
                }
            } else {
                self.fop(Fop::Load, b, hb);
            }
            if single || !a_form {
                dynasm!(self.asm ; .arch x64 ; cvtsd2ss xmm0, xmm0 ; cvtss2sd xmm0, xmm0);
            }
            dynasm!(self.asm ; .arch x64 ; ucomisd xmm0, xmm0 ; jp =>slow ; movq rax, xmm0);
            if a_form && x5 >= 30 {
                dynasm!(self.asm ; .arch x64 ; btc rax, 63);
            }
            self.fput(d, hd);
            self.fprf();
        } else if matches!(x10, 0 | 32) {
            // Unordered 1, less 8, greater 4, equal 2: FPCC and the CR field.
            let sh = (28 - 4 * ((word >> 23) & 7)) as i8;
            let keep = !(0xFu32 << sh) as i32;
            self.fop(Fop::Load, a, ha);
            self.fop(Fop::Ucomi, b, hb);
            dynasm!(self.asm
                ; .arch x64
                ; mov edx, 1
                ; jp >set
                ; mov edx, 8
                ; jb >set
                ; mov edx, 4
                ; ja >set
                ; mov edx, 2
                ; set:
                ; mov ecx, edx
                ; shl ecx, 12
                ; mov eax, [r15 + FPSCR]
                ; and eax, !0xF000
                ; or eax, ecx
                ; mov [r15 + FPSCR], eax
                ; shl edx, sh
                ; mov eax, [r15 + CR]
                ; and eax, keep
                ; or eax, edx
                ; mov [r15 + CR], eax
            );
        } else if matches!(x10, 14 | 15) {
            if x10 == 14 {
                dynasm!(self.asm ; .arch x64 ; test DWORD [r15 + FPSCR], 3 ; jnz =>slow);
            }
            self.fop(Fop::Load, b, hb);
            if x10 == 14 {
                dynasm!(self.asm ; .arch x64 ; cvtsd2si eax, xmm0);
            } else {
                dynasm!(self.asm ; .arch x64 ; cvttsd2si eax, xmm0);
            }
            // (The host's answer to anything out of range, 0x80000000:
            // the interpreter sorts those out.)
            dynasm!(self.asm
                ; .arch x64
                ; cmp eax, i32::MIN
                ; je =>slow
                ; mov rcx, QWORD 0xFFF8_0000_0000_0000u64 as i64
                ; or rax, rcx
            );
            self.fput(d, hd);
        } else {
            // fneg 40, fmr 72, fnabs 136, fabs 264: the bits, whatever
            // they are.
            match hb {
                Some(h) => dynasm!(self.asm ; .arch x64 ; movq rax, Rx(h)),
                None => dynasm!(self.asm ; .arch x64 ; mov rax, [r15 + fpr(b)]),
            }
            match x10 {
                40 => dynasm!(self.asm ; .arch x64 ; btc rax, 63),
                136 => dynasm!(self.asm ; .arch x64 ; bts rax, 63),
                264 => dynasm!(self.asm ; .arch x64 ; btr rax, 63),
                _ => {}
            }
            self.fput(d, hd);
            self.fprf();
        }
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>slow);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }
}
