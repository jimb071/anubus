//! Sequences many instructions share: links, the call to the interpreter,
//! CR fields, XER's carry and overflow, a load or store's base register.

use super::{Emitter, CR, CTX_LINK, CTX_LINKS, CTX_WHY, WHY_INTERP, XER, XER_CA, XER_OV};
use dynasmrt::{dynasm, DynasmApi, DynasmLabelApi};

impl Emitter<'_> {
    /// A link (see the module's notes): a jump to the address in its
    /// link table entry; while that is zero, it reports its number (plus
    /// one) and leaves.
    pub(super) fn link(&mut self) {
        let stop = self.stop;
        let n = self.next_link;
        self.next_link += 1;
        dynasm!(self.asm
            ; .arch x64
            ; mov rax, [r14 + CTX_LINKS]
            ; mov rax, [rax + (8 * n) as i32]
            ; test rax, rax
            ; jz >unlinked
            ; jmp rax
            ; unlinked:
            ; mov QWORD [r14 + CTX_LINK], (n + 1) as i32
            ; jmp =>stop
        );
    }

    /// Hand instruction `k` (at `pc`) to the interpreter; stop the block
    /// after it if it says so (giving back the instructions not run).
    pub(super) fn interpret(&mut self, k: usize, pc: u32, entry: u64) {
        let (interp, stop) = (self.interp, self.stop);
        let unrun = (self.len - k - 1) as i32;
        dynasm!(self.asm
            ; .arch x64
            ; mov rdi, r14
            ; mov esi, pc as i32
            ; mov edx, entry as u32 as i32
            ; mov ecx, (entry >> 32) as u32 as i32
            ; mov rax, QWORD interp
            ; call rax
            ; test eax, eax
            ; jz >next
            ; add rbp, unrun
            ; mov QWORD [r14 + CTX_WHY], WHY_INTERP
            ; jmp =>stop
            ; next:
        );
        self.reload();
    }

    /// CR0 from the result in `eax` (and XER[SO]).
    pub(super) fn cr0(&mut self) {
        dynasm!(self.asm
            ; .arch x64
            ; mov edx, 4
            ; mov ecx, 8
            ; test eax, eax
            ; cmovs edx, ecx
            ; mov ecx, 2
            ; cmovz edx, ecx
            ; mov ecx, [r15 + XER]
            ; shr ecx, 31
            ; or edx, ecx
            ; shl edx, 28
            ; mov ecx, [r15 + CR]
            ; and ecx, 0x0FFF_FFFF
            ; or ecx, edx
            ; mov [r15 + CR], ecx
        );
    }

    /// CR field `crf` from the flags of a `cmp` just done (signed or
    /// unsigned) and XER[SO].
    pub(super) fn compare_field(&mut self, crf: u32, signed: bool) {
        let sh = (28 - 4 * crf) as i8;
        let keep = !(0xFu32 << (28 - 4 * crf)) as i32;
        dynasm!(self.asm ; .arch x64 ; mov edx, 2 ; mov ecx, 8);
        if signed {
            dynasm!(self.asm ; .arch x64 ; cmovl edx, ecx ; mov ecx, 4 ; cmovg edx, ecx);
        } else {
            dynasm!(self.asm ; .arch x64 ; cmovb edx, ecx ; mov ecx, 4 ; cmova edx, ecx);
        }
        dynasm!(self.asm
            ; .arch x64
            ; mov ecx, [r15 + XER]
            ; shr ecx, 31
            ; or edx, ecx
            ; shl edx, sh
            ; mov ecx, [r15 + CR]
            ; and ecx, keep
            ; or ecx, edx
            ; mov [r15 + CR], ecx
        );
    }

    /// XER[CA] from `r8b` (0 or 1).
    pub(super) fn set_ca_r8(&mut self) {
        dynasm!(self.asm
            ; .arch x64
            ; movzx r8d, r8b
            ; shl r8d, 29
            ; and DWORD [r15 + XER], !XER_CA as i32
            ; or [r15 + XER], r8d
        );
    }

    /// XER[OV] (and SO when set) from `r9b` (0 or 1).
    pub(super) fn set_ov_r9(&mut self) {
        dynasm!(self.asm
            ; .arch x64
            ; movzx r9d, r9b
            ; and DWORD [r15 + XER], !XER_OV as i32
            // 1 becomes SO and OV, 0 stays 0.
            ; neg r9d
            ; and r9d, (XER_OV | 0x8000_0000) as i32
            ; or [r15 + XER], r9d
        );
    }

    /// `eax` = rA, or 0 for r0.
    pub(super) fn base(&mut self, a: usize) {
        if a == 0 {
            dynasm!(self.asm ; .arch x64 ; xor eax, eax);
        } else {
            self.eax(a);
        }
    }

    /// Store `eax` in rD, and CR0 when Rc (bit 0 of the word) is set.
    pub(super) fn finish(&mut self, word: u32, d: usize) {
        self.put(d);
        if word & 1 != 0 {
            self.cr0();
        }
        self.keep(d);
    }
}
