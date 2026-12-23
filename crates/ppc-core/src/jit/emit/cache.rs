//! The register cache: guest GPRs and FPRs kept in host registers within a
//! block (see the notes in `emit`).

use super::{fpr, gpr, Alu, Emitter, Fop};
use dynasmrt::{dynasm, DynasmApi};

impl Emitter<'_> {
    /// Note that `eax` holds guest register `r` here, the end of an
    /// instruction's code: the next instruction's [`Emitter::eax`] of the
    /// same register, if it is the very next thing emitted, needs no load.
    /// Only for code every path through which leaves `eax` so (no label
    /// bound after the value was made), and nothing may be emitted
    /// between: the position is what says the note still holds, so the
    /// counted copy's budget tests, an interpreter call or anything else
    /// in between drop it.
    pub(super) fn keep(&mut self, r: usize) {
        self.fresh = Some((r, self.asm.offset().0));
    }

    /// `eax` = guest register `r`: from the `Cpu`, unless the instruction
    /// before left it there ([`Emitter::keep`]).
    pub(super) fn eax(&mut self, r: usize) {
        if self.fresh != Some((r, self.asm.offset().0)) {
            self.load(0, r);
        }
    }

    /// The host register guest GPR `r` is kept in for this block, if it
    /// is one of those.
    pub(super) fn ghost(&self, r: usize) -> Option<u8> {
        self.gpin.iter().find(|p| p.0 == r).map(|p| p.1)
    }

    /// The host register that holds guest GPR `r` (loaded now if it did
    /// not yet), or `None` when the register lives in the `Cpu` only.
    /// Emits a load the first time: only where every path to the code
    /// after it passes (or ends in [`Emitter::reload`], emitted later).
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn g(&mut self, r: usize) -> Option<u8> {
        let h = self.ghost(r)?;
        if self.gvalid & 1 << r == 0 {
            dynasm!(self.asm ; .arch x64 ; mov Rd(h), [r15 + gpr(r)]);
            self.gvalid |= 1 << r;
        }
        Some(h)
    }

    /// Host register `to` (0 `eax`, 1 `ecx`, 2 `edx`) = guest GPR `r`.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn load(&mut self, to: u8, r: usize) {
        match self.g(r) {
            Some(h) => dynasm!(self.asm ; .arch x64 ; mov Rd(to), Rd(h)),
            None => dynasm!(self.asm ; .arch x64 ; mov Rd(to), [r15 + gpr(r)]),
        }
    }

    /// `eax` `op` guest GPR `r` (flags as the host instruction sets them;
    /// a load into the cache before it leaves the flags alone).
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn alu(&mut self, op: Alu, r: usize) {
        match (op, self.g(r)) {
            (Alu::Add, Some(h)) => dynasm!(self.asm ; .arch x64 ; add eax, Rd(h)),
            (Alu::Add, None) => dynasm!(self.asm ; .arch x64 ; add eax, [r15 + gpr(r)]),
            (Alu::Adc, Some(h)) => dynasm!(self.asm ; .arch x64 ; adc eax, Rd(h)),
            (Alu::Adc, None) => dynasm!(self.asm ; .arch x64 ; adc eax, [r15 + gpr(r)]),
            (Alu::Cmp, Some(h)) => dynasm!(self.asm ; .arch x64 ; cmp eax, Rd(h)),
            (Alu::Cmp, None) => dynasm!(self.asm ; .arch x64 ; cmp eax, [r15 + gpr(r)]),
            (Alu::Imul, Some(h)) => dynasm!(self.asm ; .arch x64 ; imul eax, Rd(h)),
            (Alu::Imul, None) => dynasm!(self.asm ; .arch x64 ; imul eax, [r15 + gpr(r)]),
        }
    }

    /// Guest GPR `r` = `eax`, in an instruction that cannot leave the
    /// block or call out ([`Emitter::pure`]): a register kept in a host
    /// register is written there only, and reaches the `Cpu` at the next
    /// [`Emitter::sync`].
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn put(&mut self, r: usize) {
        match self.ghost(r) {
            Some(h) => {
                dynasm!(self.asm ; .arch x64 ; mov Rd(h), eax);
                self.gvalid |= 1 << r;
                self.gdirty |= 1 << r;
            }
            None => dynasm!(self.asm ; .arch x64 ; mov [r15 + gpr(r)], eax),
        }
    }

    /// Guest GPR `r` = host register `from` (0 `eax`, 1 `ecx`, 6 `esi`),
    /// in the `Cpu` and in its host register if it has one: for the
    /// instructions that are not [`Emitter::pure`], after their
    /// [`Emitter::sync`]. On a path of its own only if the instruction's
    /// other paths end in [`Emitter::reload`], emitted after this.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn wr(&mut self, r: usize, from: u8) {
        debug_assert_eq!(self.gdirty, 0);
        dynasm!(self.asm ; .arch x64 ; mov [r15 + gpr(r)], Rd(from));
        if let Some(h) = self.ghost(r) {
            dynasm!(self.asm ; .arch x64 ; mov Rd(h), Rd(from));
            self.gvalid |= 1 << r;
        }
    }

    /// Guest GPR `r` = host register `from` (1 `ecx`, 6 `esi`) on an
    /// instruction's inline path, as [`Emitter::put`]: the instruction's
    /// other paths write the `Cpu` and end in [`Emitter::reload`],
    /// emitted after this.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn put_from(&mut self, r: usize, from: u8) {
        match self.ghost(r) {
            Some(h) => {
                dynasm!(self.asm ; .arch x64 ; mov Rd(h), Rd(from));
                self.gvalid |= 1 << r;
                self.gdirty |= 1 << r;
            }
            None => dynasm!(self.asm ; .arch x64 ; mov [r15 + gpr(r)], Rd(from)),
        }
    }

    /// Write the guest GPRs of `dirty` back to the `Cpu` on a path of its
    /// own (to the interpreter or the bus) without forgetting that they
    /// are ahead of it on the others: where the paths meet they are
    /// written again later, the same values.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn flush(&mut self, dirty: u32) {
        for &(r, h) in &self.gpin {
            if dirty & 1 << r != 0 {
                dynasm!(self.asm ; .arch x64 ; mov [r15 + gpr(r)], Rd(h));
            }
        }
    }

    /// Write the guest GPRs that are ahead of the `Cpu` back to it: before
    /// every instruction that can read them there, call out, raise an
    /// exception or leave the block, and at the block's end.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn sync(&mut self) {
        for &(r, h) in &self.gpin {
            if self.gdirty & 1 << r != 0 {
                dynasm!(self.asm ; .arch x64 ; mov [r15 + gpr(r)], Rd(h));
            }
        }
        self.gdirty = 0;
    }

    /// Bring every host register that holds a guest register back from
    /// the `Cpu`: after a call into Rust (which may have changed the
    /// guest's registers, and does not keep `r10`, `r11` or the `xmm`
    /// registers), on the way back to the instruction's other paths.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn reload(&mut self) {
        for &(r, h) in &self.gpin {
            if self.gvalid & 1 << r != 0 {
                dynasm!(self.asm ; .arch x64 ; mov Rd(h), [r15 + gpr(r)]);
            }
        }
        for &(r, h) in &self.fpin {
            if self.fvalid & 1 << r != 0 {
                dynasm!(self.asm ; .arch x64 ; movsd Rx(h), [r15 + fpr(r)]);
            }
        }
    }

    /// The host register that holds guest FPR `r` (loaded now if it did
    /// not yet), or `None` when the register lives in the `Cpu` only.
    /// Emitted at the start of an instruction, before its first branch,
    /// for every FPR it reads or writes: the instruction's paths through
    /// the interpreter and the bus then bring it back with
    /// [`Emitter::reload`], and its inline path with [`Emitter::fput`].
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn f(&mut self, r: usize) -> Option<u8> {
        let h = self.fpin.iter().find(|p| p.0 == r).map(|p| p.1)?;
        if self.fvalid & 1 << r == 0 {
            dynasm!(self.asm ; .arch x64 ; movsd Rx(h), [r15 + fpr(r)]);
            self.fvalid |= 1 << r;
        }
        Some(h)
    }

    /// Guest FPR `d` = the bits in `rax`: in the `Cpu` and in its host
    /// register `h` if it has one (the `Cpu` always has an FPR's value:
    /// the interpreter and `mtfsf` read it there).
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn fput(&mut self, d: usize, h: Option<u8>) {
        dynasm!(self.asm ; .arch x64 ; mov [r15 + fpr(d)], rax);
        if let Some(h) = h {
            dynasm!(self.asm ; .arch x64 ; movq Rx(h), rax);
        }
    }

    /// An SSE operation of `xmm0` (`Load1`: `xmm1`) with guest FPR `r`,
    /// from its host register `h` or from the `Cpu`.
    // (dynasm converts a register number with `.into()`.)
    #[allow(clippy::useless_conversion)]
    pub(super) fn fop(&mut self, op: Fop, r: usize, h: Option<u8>) {
        let m = fpr(r);
        match (op, h) {
            (Fop::Load, Some(h)) => dynasm!(self.asm ; .arch x64 ; movapd xmm0, Rx(h)),
            (Fop::Load, None) => dynasm!(self.asm ; .arch x64 ; movsd xmm0, [r15 + m]),
            (Fop::Load1, Some(h)) => dynasm!(self.asm ; .arch x64 ; movapd xmm1, Rx(h)),
            (Fop::Load1, None) => dynasm!(self.asm ; .arch x64 ; movsd xmm1, [r15 + m]),
            (Fop::Div, Some(h)) => dynasm!(self.asm ; .arch x64 ; divsd xmm0, Rx(h)),
            (Fop::Div, None) => dynasm!(self.asm ; .arch x64 ; divsd xmm0, [r15 + m]),
            (Fop::Sub, Some(h)) => dynasm!(self.asm ; .arch x64 ; subsd xmm0, Rx(h)),
            (Fop::Sub, None) => dynasm!(self.asm ; .arch x64 ; subsd xmm0, [r15 + m]),
            (Fop::Add, Some(h)) => dynasm!(self.asm ; .arch x64 ; addsd xmm0, Rx(h)),
            (Fop::Add, None) => dynasm!(self.asm ; .arch x64 ; addsd xmm0, [r15 + m]),
            (Fop::Mul, Some(h)) => dynasm!(self.asm ; .arch x64 ; mulsd xmm0, Rx(h)),
            (Fop::Mul, None) => dynasm!(self.asm ; .arch x64 ; mulsd xmm0, [r15 + m]),
            (Fop::Ucomi, Some(h)) => dynasm!(self.asm ; .arch x64 ; ucomisd xmm0, Rx(h)),
            (Fop::Ucomi, None) => dynasm!(self.asm ; .arch x64 ; ucomisd xmm0, [r15 + m]),
            (Fop::Fmsub, Some(h)) => {
                dynasm!(self.asm ; .arch x64 ; vfmsub213sd xmm0, xmm1, Rx(h))
            }
            (Fop::Fmsub, None) => {
                dynasm!(self.asm ; .arch x64 ; vfmsub213sd xmm0, xmm1, QWORD [r15 + m])
            }
            (Fop::Fmadd, Some(h)) => {
                dynasm!(self.asm ; .arch x64 ; vfmadd213sd xmm0, xmm1, Rx(h))
            }
            (Fop::Fmadd, None) => {
                dynasm!(self.asm ; .arch x64 ; vfmadd213sd xmm0, xmm1, QWORD [r15 + m])
            }
        }
    }

    /// Drop the register cache (nothing may be waiting to be written
    /// back).
    pub(super) fn unpin(&mut self) {
        debug_assert_eq!(self.gdirty, 0);
        self.gpin.clear();
        self.fpin.clear();
        (self.gvalid, self.fvalid) = (0, 0);
        self.fresh = None;
    }
}
