//! Integer arithmetic that needs more than one host instruction, CR logic,
//! the time base, the special registers held in the `Cpu` and `mtmsr`.

use super::{
    gpr, Emitter, CR, CTX_BUDGET, DEC_PENDING, EXT_IRQ, MSR, TB, TB_DIV, TB_PHASE, TB_STEP, XER,
};
use crate::{msr, Cpu};
use dynasmrt::{dynasm, DynasmApi, DynasmLabelApi};
use std::mem::offset_of;

impl Emitter<'_> {
    /// `mftb`: the time base as `step` would have it at this instruction.
    /// A run moves the time base only when it ends (`Cpu::account`), so
    /// the instructions it has completed are added here: with `m` the
    /// number of this instruction in the run (from 1; the budget less what
    /// is left of it, `rbp`, which already has the whole block taken off),
    /// the time base is `tb + (tb_phase + m * tb_step) / tb_div`, since `step` ticks
    /// before it executes.
    pub(super) fn time_base(&mut self, k: usize, d: usize, upper: bool) {
        let m = k as i32 + 1 - self.len as i32;
        dynasm!(self.asm
            ; .arch x64
            ; mov rax, [r14 + CTX_BUDGET]
            ; sub rax, rbp
            ; add rax, m
            ; mov ecx, [r15 + TB_STEP]
            ; imul rax, rcx
            ; mov ecx, [r15 + TB_PHASE]
            ; add rax, rcx
            // (A divider of 0 counts as 1, as in `account`.)
            ; mov ecx, [r15 + TB_DIV]
            ; mov edx, 1
            ; test ecx, ecx
            ; cmovz ecx, edx
            ; xor edx, edx
            ; div rcx
            ; add rax, [r15 + TB]
        );
        if upper {
            dynasm!(self.asm ; .arch x64 ; shr rax, 32);
        }
        self.wr(d, 0);
    }

    /// Where `mfspr`/`mtspr` of register `n` reads or writes when that is
    /// all it does (`Cpu::read_spr`, `write_spr`) and this block's mode may
    /// (the privileged ones in supervisor mode only): DSISR, DAR, SRR0,
    /// SRR1, SPRG0-3, VRSAVE. XER, LR and CTR are pre-decoded.
    pub(super) fn plain_spr(&self, n: u32) -> Option<i32> {
        if n & 0x10 != 0 && self.user {
            return None;
        }
        Some(match n {
            18 => offset_of!(Cpu, dsisr),
            19 => offset_of!(Cpu, dar),
            26 => offset_of!(Cpu, srr0),
            27 => offset_of!(Cpu, srr1),
            256 => offset_of!(Cpu, vrsave),
            272..=275 => offset_of!(Cpu, sprg) + 4 * (n as usize - 272),
            _ => return None,
        } as i32)
    }

    /// `mulhw[u]`, `divw[u]`, `addze`, `addme`, `subfze`, `subfme` (`xo`
    /// without its OE bit), as `Cpu::arith` computes them: a division by
    /// zero, or of 0x80000000 by -1, gives 0 and overflow.
    pub(super) fn arith(&mut self, word: u32, xo: u32, d: usize, a: usize, b: usize) {
        match xo {
            75 => {
                self.load(0, a);
                self.load(1, b);
                dynasm!(self.asm
                    ; .arch x64
                    ; imul ecx
                    ; mov eax, edx
                    ; xor r9d, r9d
                );
            }
            11 => {
                self.load(0, a);
                self.load(1, b);
                dynasm!(self.asm
                    ; .arch x64
                    ; mul ecx
                    ; mov eax, edx
                    ; xor r9d, r9d
                );
            }
            491 => {
                self.load(0, a);
                self.load(1, b);
                dynasm!(self.asm
                    ; .arch x64
                    ; test ecx, ecx
                    ; jz >none
                    ; cmp ecx, -1
                    ; jne >divide
                    ; cmp eax, i32::MIN
                    ; je >none
                    ; divide:
                    ; cdq
                    ; idiv ecx
                    ; xor r9d, r9d
                    ; jmp >have
                    ; none:
                    ; xor eax, eax
                    ; mov r9d, 1
                    ; have:
                );
            }
            459 => {
                self.load(0, a);
                self.load(1, b);
                dynasm!(self.asm
                    ; .arch x64
                    ; test ecx, ecx
                    ; jz >none
                    ; xor edx, edx
                    ; div ecx
                    ; xor r9d, r9d
                    ; jmp >have
                    ; none:
                    ; xor eax, eax
                    ; mov r9d, 1
                    ; have:
                );
            }
            _ => {
                // rA (or its complement) + 0 or -1 + CA.
                self.load(0, a);
                if matches!(xo, 200 | 232) {
                    dynasm!(self.asm ; .arch x64 ; not eax);
                }
                let other = if matches!(xo, 232 | 234) { -1 } else { 0 };
                dynasm!(self.asm
                    ; .arch x64
                    ; bt DWORD [r15 + XER], 29
                    ; adc eax, other
                    ; seto r9b
                    ; setc r8b
                );
                self.set_ca_r8();
            }
        }
        if word & 0x400 != 0 {
            self.set_ov_r9();
        }
        self.finish(word, d);
    }

    /// `sraw`: a count of 32 to 63 gives the sign everywhere; CA is set
    /// when the value is negative and a 1 was shifted out.
    pub(super) fn sraw(&mut self, word: u32, s: usize, a: usize, b: usize) {
        self.load(1, b);
        self.load(0, s);
        dynasm!(self.asm
            ; .arch x64
            ; and ecx, 0x3F
            ; cmp ecx, 31
            ; ja >all
            ; mov edx, 1
            ; shl edx, cl
            ; sub edx, 1
            ; and edx, eax
            ; setnz r8b
            ; test eax, eax
            ; sets r9b
            ; and r8b, r9b
            ; sar eax, cl
            ; jmp >have
            ; all:
            ; test eax, eax
            ; sets r8b
            ; sar eax, 31
            ; have:
        );
        self.set_ca_r8();
        self.finish(word, a);
    }

    /// The condition register logical operations (`crand`, `cror`, ...):
    /// bit `d` from bits `a` and `b` (bit 0 is the most significant).
    pub(super) fn cr_logic(&mut self, xo: u32, d: usize, a: usize, b: usize) {
        dynasm!(self.asm
            ; .arch x64
            ; mov edx, [r15 + CR]
            ; mov eax, edx
            ; shr eax, (31 - a) as i8
            ; mov ecx, edx
            ; shr ecx, (31 - b) as i8
        );
        match xo {
            33 => dynasm!(self.asm ; .arch x64 ; or eax, ecx ; not eax),
            129 => dynasm!(self.asm ; .arch x64 ; not ecx ; and eax, ecx),
            193 => dynasm!(self.asm ; .arch x64 ; xor eax, ecx),
            225 => dynasm!(self.asm ; .arch x64 ; and eax, ecx ; not eax),
            257 => dynasm!(self.asm ; .arch x64 ; and eax, ecx),
            289 => dynasm!(self.asm ; .arch x64 ; xor eax, ecx ; not eax),
            417 => dynasm!(self.asm ; .arch x64 ; not ecx ; or eax, ecx),
            _ => dynasm!(self.asm ; .arch x64 ; or eax, ecx),
        }
        dynasm!(self.asm
            ; .arch x64
            ; and eax, 1
            ; shl eax, (31 - d) as i8
            ; and edx, !(1u32 << (31 - d)) as i32
            ; or edx, eax
            ; mov [r15 + CR], edx
        );
    }

    /// `mtmsr` in supervisor mode, when all it changes is among EE, FP,
    /// VEC, RI, FE0 and FE1 (nothing a block is compiled for: those are
    /// the translation and privilege bits) and it does not let in an
    /// interrupt that is waiting (EE set with the external line or the
    /// decrementer pending: `step` takes that before the next
    /// instruction). Anything else is the interpreter's, which stops the
    /// block when the MSR changes.
    pub(super) fn mtmsr(&mut self, k: usize, pc: u32, entry: u64, s: usize) {
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        let w = self.msr_writable as i32;
        let safe = msr::EE | msr::FP | msr::VEC | msr::RI | msr::FE0 | msr::FE1;
        dynasm!(self.asm
            ; .arch x64
            ; mov eax, [r15 + gpr(s)]
            ; and eax, w
            ; mov ecx, [r15 + MSR]
            ; mov edx, ecx
            ; and edx, !w
            ; or eax, edx
            ; mov edx, eax
            ; xor edx, ecx
            ; test edx, !safe as i32
            ; jnz =>slow
            ; test eax, msr::EE as i32
            ; jz >set
            ; cmp BYTE [r15 + EXT_IRQ], 0
            ; jne =>slow
            ; cmp BYTE [r15 + DEC_PENDING], 0
            ; jne =>slow
            ; set:
            ; mov [r15 + MSR], eax
            ; jmp =>done
            ; =>slow
        );
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }
}
