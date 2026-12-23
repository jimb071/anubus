//! One instruction: which are inline, and the integer, branch and
//! special-register instructions emitted in place.

use super::{gpr, Alu, Emitter, End, CR, CTR, LR, MSR, PC, XER};
use crate::decode as op;
use crate::exec::rot_mask;
use crate::{msr, Cpu};
use dynasmrt::{dynasm, DynasmApi};

impl Emitter<'_> {
    /// The loads and stores [`Emitter::memory`] compiles: they keep the
    /// register cache as it is on their inline path and write it back
    /// only on the way to the interpreter or the bus.
    pub(super) fn plain_memory(o: u8) -> bool {
        matches!(
            o,
            op::LWZ
                | op::LBZ
                | op::LHZ
                | op::LHA
                | op::STW
                | op::STB
                | op::STH
                | op::LWZU
                | op::LBZU
                | op::LHZU
                | op::LHAU
                | op::STWU
                | op::STBU
                | op::STHU
                | op::LWZX
                | op::LBZX
                | op::LHZX
                | op::STWX
        )
    }

    /// Whether the instruction is one of those that read and write guest
    /// GPRs only through the register cache and cannot call out, raise an
    /// exception or leave the block: the integer arithmetic, logic,
    /// shifts, compares and moves to and from CR, XER, LR and CTR. Every
    /// other instruction starts with a [`Emitter::sync`].
    pub(super) fn pure(o: u8, word: u32) -> bool {
        let xo = (word >> 1) & 0x3FF;
        matches!(
            o,
            op::ADDI
                | op::ADDIS
                | op::ORI
                | op::ORIS
                | op::XORI
                | op::XORIS
                | op::ANDI
                | op::ANDIS
                | op::MULLI
                | op::SUBFIC
                | op::ADDIC
                | op::ADDIC_RC
                | op::CMPI
                | op::CMPLI
                | op::CMP
                | op::CMPL
                | op::RLWINM
                | op::RLWIMI
                | op::RLWNM
                | op::AND
                | op::ANDC
                | op::NOR
                | op::XOR
                | op::OR
                | op::SLW
                | op::SRW
                | op::SRAWI
                | op::CNTLZW
                | op::EXTSH
                | op::EXTSB
                | op::ADD
                | op::ADDC
                | op::ADDE
                | op::SUBF
                | op::SUBFC
                | op::SUBFE
                | op::NEG
                | op::MULLW
                | op::MTCRF
                | op::MFCR
                | op::MTXER
                | op::MTLR
                | op::MTCTR
                | op::MFXER
                | op::MFLR
                | op::MFCTR
        ) || (o == op::GENERIC
            && word >> 26 == 31
            && (matches!(xo & 0x1FF, 11 | 75 | 459 | 491 | 200 | 202 | 232 | 234) || xo == 792))
    }

    /// Emit instruction `k` (at `pc`); for a branch (which ends the block),
    /// how it leaves (the PC is set).
    pub(super) fn instruction(&mut self, k: usize, pc: u32, entry: u64) -> Option<End> {
        let word = entry as u32;
        let o = (entry >> 32) as u8;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let simm = word as i16 as i32;
        let uimm = (word & 0xFFFF) as i32;
        if !Self::pure(o, word) && !Self::plain_memory(o) {
            self.sync();
        }
        match o {
            op::ADDI => {
                self.base(a);
                dynasm!(self.asm ; .arch x64 ; add eax, simm);
                self.put(d);
                self.keep(d);
            }
            op::ADDIS => {
                self.base(a);
                dynasm!(self.asm ; .arch x64 ; add eax, uimm << 16);
                self.put(d);
                self.keep(d);
            }
            op::ORI | op::ORIS | op::XORI | op::XORIS => {
                let imm = if matches!(o, op::ORIS | op::XORIS) {
                    uimm << 16
                } else {
                    uimm
                };
                self.eax(d);
                if matches!(o, op::ORI | op::ORIS) {
                    dynasm!(self.asm ; .arch x64 ; or eax, imm);
                } else {
                    dynasm!(self.asm ; .arch x64 ; xor eax, imm);
                }
                self.put(a);
                self.keep(a);
            }
            op::ANDI | op::ANDIS => {
                let imm = if o == op::ANDIS { uimm << 16 } else { uimm };
                self.eax(d);
                dynasm!(self.asm ; .arch x64 ; and eax, imm);
                self.put(a);
                self.cr0();
                self.keep(a);
            }
            op::MULLI => {
                self.eax(a);
                dynasm!(self.asm ; .arch x64 ; imul eax, eax, simm);
                self.put(d);
                self.keep(d);
            }
            op::SUBFIC => {
                // !rA + simm + 1, with the carry.
                self.load(1, a);
                dynasm!(self.asm
                    ; .arch x64
                    ; not ecx
                    ; mov eax, simm
                    ; stc
                    ; adc eax, ecx
                    ; setc r8b
                );
                self.set_ca_r8();
                self.put(d);
                self.keep(d);
            }
            op::ADDIC | op::ADDIC_RC => {
                self.eax(a);
                dynasm!(self.asm ; .arch x64 ; add eax, simm ; setc r8b);
                self.set_ca_r8();
                self.put(d);
                if o == op::ADDIC_RC {
                    self.cr0();
                }
                self.keep(d);
            }
            op::CMPI => {
                self.eax(a);
                dynasm!(self.asm ; .arch x64 ; cmp eax, simm);
                self.compare_field((word >> 23) & 7, true);
                self.keep(a);
            }
            op::CMPLI => {
                self.eax(a);
                dynasm!(self.asm ; .arch x64 ; cmp eax, uimm);
                self.compare_field((word >> 23) & 7, false);
                self.keep(a);
            }
            op::CMP | op::CMPL => {
                self.eax(a);
                self.alu(Alu::Cmp, b);
                self.compare_field((word >> 23) & 7, o == op::CMP);
                self.keep(a);
            }
            op::RLWINM | op::RLWIMI | op::RLWNM => {
                let m = rot_mask((word >> 6) & 31, (word >> 1) & 31) as i32;
                self.eax(d);
                if o == op::RLWNM {
                    self.load(1, b);
                    dynasm!(self.asm ; .arch x64 ; rol eax, cl);
                } else {
                    let sh = ((word >> 11) & 31) as i8;
                    dynasm!(self.asm ; .arch x64 ; rol eax, sh);
                }
                dynasm!(self.asm ; .arch x64 ; and eax, m);
                if o == op::RLWIMI {
                    self.load(1, a);
                    dynasm!(self.asm ; .arch x64 ; and ecx, !m ; or eax, ecx);
                }
                self.finish(word, a);
            }
            op::AND | op::ANDC | op::NOR | op::XOR | op::OR => {
                self.eax(d);
                self.load(1, b);
                match o {
                    op::AND => dynasm!(self.asm ; .arch x64 ; and eax, ecx),
                    op::ANDC => dynasm!(self.asm ; .arch x64 ; not ecx ; and eax, ecx),
                    op::NOR => dynasm!(self.asm ; .arch x64 ; or eax, ecx ; not eax),
                    op::XOR => dynasm!(self.asm ; .arch x64 ; xor eax, ecx),
                    _ => dynasm!(self.asm ; .arch x64 ; or eax, ecx),
                }
                self.finish(word, a);
            }
            op::SLW | op::SRW => {
                self.load(1, b);
                dynasm!(self.asm ; .arch x64 ; and ecx, 0x3F);
                self.load(0, d);
                if o == op::SLW {
                    dynasm!(self.asm ; .arch x64 ; shl eax, cl);
                } else {
                    dynasm!(self.asm ; .arch x64 ; shr eax, cl);
                }
                // A count of 32 to 63 gives 0.
                dynasm!(self.asm ; .arch x64 ; test ecx, 0x20 ; mov edx, 0 ; cmovnz eax, edx);
                self.finish(word, a);
            }
            op::SRAWI => {
                let n = b as u32;
                let low = ((1u64 << n) - 1) as u32 as i32;
                // CA: negative and a 1 shifted out.
                self.eax(d);
                dynasm!(self.asm
                    ; .arch x64
                    ; mov edx, eax
                    ; and edx, low
                    ; test edx, edx
                    ; setnz r8b
                    ; test eax, eax
                    ; sets r9b
                    ; and r8b, r9b
                );
                self.set_ca_r8();
                dynasm!(self.asm ; .arch x64 ; sar eax, n as i8);
                self.finish(word, a);
            }
            op::CNTLZW => {
                self.eax(d);
                dynasm!(self.asm
                    ; .arch x64
                    ; mov edx, -1
                    ; bsr ecx, eax
                    ; cmovz ecx, edx
                    ; mov eax, 31
                    ; sub eax, ecx
                );
                self.finish(word, a);
            }
            op::EXTSH => {
                self.load(0, d);
                dynasm!(self.asm ; .arch x64 ; movsx eax, ax);
                self.finish(word, a);
            }
            op::EXTSB => {
                self.load(0, d);
                dynasm!(self.asm ; .arch x64 ; movsx eax, al);
                self.finish(word, a);
            }
            op::ADD
            | op::ADDC
            | op::ADDE
            | op::SUBF
            | op::SUBFC
            | op::SUBFE
            | op::NEG
            | op::MULLW => {
                match o {
                    op::ADD | op::ADDC => {
                        self.eax(a);
                        self.alu(Alu::Add, b);
                    }
                    op::ADDE => {
                        self.eax(a);
                        dynasm!(self.asm
                            ; .arch x64
                            ; bt DWORD [r15 + XER], 29
                        );
                        self.alu(Alu::Adc, b);
                    }
                    op::SUBF | op::SUBFC | op::SUBFE => {
                        // !rA + rB + 1 (or + CA).
                        self.load(1, a);
                        dynasm!(self.asm ; .arch x64 ; not ecx);
                        self.load(0, b);
                        if o == op::SUBFE {
                            dynasm!(self.asm ; .arch x64 ; bt DWORD [r15 + XER], 29);
                        } else {
                            dynasm!(self.asm ; .arch x64 ; stc);
                        }
                        dynasm!(self.asm ; .arch x64 ; adc eax, ecx);
                    }
                    op::NEG => {
                        self.eax(a);
                        dynasm!(self.asm ; .arch x64 ; neg eax);
                    }
                    _ => {
                        self.eax(a);
                        self.alu(Alu::Imul, b);
                    }
                }
                dynasm!(self.asm ; .arch x64 ; seto r9b ; setc r8b);
                if matches!(o, op::ADDC | op::ADDE | op::SUBFC | op::SUBFE) {
                    self.set_ca_r8();
                }
                // OE: bit 0x200 of the extended opcode.
                if word & 0x400 != 0 {
                    self.set_ov_r9();
                }
                self.finish(word, d);
            }
            op::MTCRF => {
                let crm = (word >> 12) & 0xFF;
                let m = (0..8)
                    .filter(|k| crm & (0x80 >> k) != 0)
                    .fold(0u32, |m, k| m | 0xF << (28 - 4 * k)) as i32;
                self.eax(d);
                dynasm!(self.asm
                    ; .arch x64
                    ; and eax, m
                    ; mov ecx, [r15 + CR]
                    ; and ecx, !m
                    ; or ecx, eax
                    ; mov [r15 + CR], ecx
                );
            }
            op::MFCR => {
                dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + CR]);
                self.put(d);
                self.keep(d);
            }
            op::MTXER => {
                self.eax(d);
                dynasm!(self.asm ; .arch x64 ; mov [r15 + XER], eax);
                self.keep(d);
            }
            op::MTLR => {
                self.eax(d);
                dynasm!(self.asm ; .arch x64 ; mov [r15 + LR], eax);
                self.keep(d);
            }
            op::MTCTR => {
                self.eax(d);
                dynasm!(self.asm ; .arch x64 ; mov [r15 + CTR], eax);
                self.keep(d);
            }
            op::MFXER => {
                dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + XER]);
                self.put(d);
                self.keep(d);
            }
            op::MFLR => {
                dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + LR]);
                self.put(d);
                self.keep(d);
            }
            op::MFCTR => {
                dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + CTR]);
                self.put(d);
                self.keep(d);
            }
            op::B => {
                let disp = (((word & 0x03FF_FFFC) << 6) as i32 >> 6) as u32;
                let target = if word & 2 != 0 {
                    disp
                } else {
                    pc.wrapping_add(disp)
                };
                if word & 1 != 0 {
                    dynasm!(self.asm ; .arch x64 ; mov DWORD [r15 + LR], pc.wrapping_add(4) as i32);
                }
                dynasm!(self.asm ; .arch x64 ; mov DWORD [r15 + PC], target as i32);
                return Some(End::Static);
            }
            op::BC | op::BCLR | op::BCCTR => {
                let (bo, bi) = (d as u32, a as u32);
                // The target in edx (read before LR changes).
                match o {
                    op::BC => {
                        let disp = (word & 0xFFFC) as i16 as i32 as u32;
                        let t = if word & 2 != 0 {
                            disp
                        } else {
                            pc.wrapping_add(disp)
                        };
                        dynasm!(self.asm ; .arch x64 ; mov edx, t as i32);
                    }
                    op::BCLR => dynasm!(self.asm ; .arch x64 ; mov edx, [r15 + LR] ; and edx, -4),
                    _ => dynasm!(self.asm ; .arch x64 ; mov edx, [r15 + CTR] ; and edx, -4),
                }
                // eax: taken.
                dynasm!(self.asm ; .arch x64 ; mov eax, 1 ; xor r8d, r8d);
                if o != op::BCCTR && bo & 4 == 0 {
                    // Decrement CTR and test it.
                    dynasm!(self.asm ; .arch x64 ; sub DWORD [r15 + CTR], 1);
                    if bo & 2 == 0 {
                        dynasm!(self.asm ; .arch x64 ; cmovz eax, r8d);
                    } else {
                        dynasm!(self.asm ; .arch x64 ; cmovnz eax, r8d);
                    }
                }
                if bo & 0x10 == 0 {
                    dynasm!(self.asm ; .arch x64 ; bt DWORD [r15 + CR], (31 - bi) as i8);
                    if bo & 8 != 0 {
                        dynasm!(self.asm ; .arch x64 ; cmovnc eax, r8d);
                    } else {
                        dynasm!(self.asm ; .arch x64 ; cmovc eax, r8d);
                    }
                }
                if word & 1 != 0 {
                    dynasm!(self.asm ; .arch x64 ; mov DWORD [r15 + LR], pc.wrapping_add(4) as i32);
                }
                dynasm!(self.asm
                    ; .arch x64
                    ; mov ecx, pc.wrapping_add(4) as i32
                    ; test eax, eax
                    ; cmovnz ecx, edx
                    ; mov [r15 + PC], ecx
                );
                return Some(if o == op::BC {
                    End::Conditional
                } else {
                    End::Indirect
                });
            }
            op::LWZ | op::LBZ | op::LHZ | op::LHA | op::STW | op::STB | op::STH => {
                self.base(a);
                dynasm!(self.asm ; .arch x64 ; add eax, simm);
                self.memory(k, pc, entry, o, d, None);
            }
            op::LWZU | op::LBZU | op::LHZU | op::LHAU | op::STWU | op::STBU | op::STHU => {
                self.load(0, a);
                dynasm!(self.asm ; .arch x64 ; add eax, simm);
                self.memory(k, pc, entry, o, d, Some(a));
            }
            op::LWZX | op::LBZX | op::LHZX | op::STWX => {
                self.base(a);
                self.alu(Alu::Add, b);
                self.memory(k, pc, entry, o, d, None);
            }
            op::MFTBL | op::MFTBU => self.time_base(k, d, o == op::MFTBU),
            op::GENERIC => self.generic(k, pc, entry),
            _ => self.interpret(k, pc, entry),
        }
        None
    }

    /// An instruction with no pre-decoded operation: the few compiled
    /// inline, the rest to the interpreter.
    pub(super) fn generic(&mut self, k: usize, pc: u32, entry: u64) {
        let word = entry as u32;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let xo = (word >> 1) & 0x3FF;
        let spr = ((word >> 16) & 31) | ((word >> 6) & 0x3E0);
        match (word >> 26, xo) {
            // No cache is modelled: dcbtst, dcbt, dcba, sync and eieio do
            // nothing (`execute`), nor does isync (which ends its block).
            // dcbst, dcbf and icbi translate their address (the page is
            // marked referenced): inline when that changes nothing.
            (31, 246 | 278 | 598 | 758 | 854) | (19, 150) => {}
            (31, 54 | 86 | 982) => self.cache_touch(k, pc, entry, a, b),
            (31, 1014) => self.dcbz(k, pc, entry, a, b),
            // The arithmetic group's remaining members, with and without
            // OE (bit 0x200 of the extended opcode): mulhwu, mulhw, divwu,
            // divw, subfze, addze, subfme, addme.
            (31, _) if matches!(xo & 0x1FF, 11 | 75 | 459 | 491 | 200 | 202 | 232 | 234) => {
                self.arith(word, xo & 0x1FF, d, a, b)
            }
            (31, 792) => self.sraw(word, d, a, b),
            (19, 33 | 129 | 193 | 225 | 257 | 289 | 417 | 449) => self.cr_logic(xo, d, a, b),
            // The indexed loads and stores that are not pre-decoded: with
            // update, the stores of bytes and halfwords, the algebraic
            // halfword loads, and the byte-reversed ones.
            (
                31,
                55 | 119 | 311 | 343 | 375 | 183 | 215 | 247 | 407 | 439 | 534 | 790 | 662 | 918,
            ) => self.memory_indexed(k, pc, entry, xo),
            (31, 20) => self.lwarx(k, pc, entry),
            (31, 150) => self.stwcx(k, pc, entry),
            (48..=55, _) => {
                self.fp_memory(k, pc, entry, (word >> 26) & !1, word >> 26 & 1 != 0, false)
            }
            (31, 535 | 567) => self.fp_memory(k, pc, entry, 48, xo == 567, true),
            (31, 599 | 631) => self.fp_memory(k, pc, entry, 50, xo == 631, true),
            (31, 663 | 695) => self.fp_memory(k, pc, entry, 52, xo == 695, true),
            (31, 727 | 759) => self.fp_memory(k, pc, entry, 54, xo == 759, true),
            (59 | 63, _) => self.fp_op(k, pc, entry),
            (46 | 47, _) => self.multiple(k, pc, entry),
            // AltiVec, on a processor that has it (`msr_writable` has VEC).
            (4, _) if self.msr_writable & msr::VEC != 0 => self.vector(k, pc, entry),
            (31, 6 | 38 | 103 | 359 | 231 | 487 | 135 | 167 | 199)
                if self.msr_writable & msr::VEC != 0 =>
            {
                self.vector_memory(k, pc, entry, xo)
            }
            // The data stream hints (dst, dstst, dss) do nothing.
            (31, 342 | 374 | 822) if self.msr_writable & msr::VEC != 0 => {}
            (31, 146) if !self.user => self.mtmsr(k, pc, entry, d),
            // mfmsr.
            (31, 83) if !self.user => {
                dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + MSR]);
                self.wr(d, 0);
            }
            (31, 339) => match self.plain_spr(spr) {
                Some(at) => {
                    dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + at]);
                    self.wr(d, 0);
                }
                None => self.interpret(k, pc, entry),
            },
            (31, 467) => match self.plain_spr(spr) {
                Some(at) => {
                    dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + gpr(d)] ; mov [r15 + at], eax)
                }
                None => self.interpret(k, pc, entry),
            },
            _ => self.interpret(k, pc, entry),
        }
    }
}
