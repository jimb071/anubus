//! Loads and stores: the translation cache lookup, RAM and device paths,
//! the check for stores into compiled code, `lwarx`/`stwcx.`, `lmw`/`stmw`
//! and the cache instructions.

use super::{
    gpr, Asm, Emitter, CR, CTX_RAM_LEN, CTX_ROM, CTX_ROM_BASE, CTX_ROM_LEN, CTX_SLOT,
    CTX_SLOT_PAGES, CTX_WORDS, RES_ADDR, RES_VALID, TLB_TABLE, XER,
};
use crate::decode as op;
use crate::Cpu;
use dynasmrt::{dynasm, DynamicLabel, DynasmApi, DynasmLabelApi};

impl Emitter<'_> {
    /// The translation cache entry for the page of the effective address
    /// in `eax`, from the store table when `store`, else the load table,
    /// as `translate_fault` looks it up: to `miss`, with `eax` unchanged,
    /// when it is not there; else `edx` = the physical address. Uses `rcx`
    /// and `rdi`.
    pub(super) fn translated(&mut self, store: bool, miss: DynamicLabel) {
        let table = if store { TLB_TABLE } else { 0 };
        let tag = self.tag_mode as i32;
        dynasm!(self.asm
            ; .arch x64
            ; mov ecx, eax
            ; shr ecx, 12
            ; and ecx, (crate::TLB_ENTRIES - 1) as i32
            ; lea rdi, [rbx + table]
            ; mov edx, eax
            ; and edx, 0xFFFF_F000u32 as i32
            ; or edx, tag
            ; cmp edx, [rdi + rcx * 8]
            ; jne =>miss
            ; mov edx, [rdi + rcx * 8 + 4]
            ; and eax, 0xFFF
            ; or edx, eax
        );
    }

    /// The physical address in `rdx` of the `size` bytes of RAM at the
    /// effective address in `eax`, as an inline load or store finds it
    /// (see `memory`): within one page, in the translation cache for a
    /// load or a store, RAM, and for a store not on a page the instruction
    /// cache holds; else to `slow`. Leaves `rsi` alone. With `device`, an
    /// access that is not all in RAM goes there instead, its physical
    /// address in `rdx` (see `device_store`, `device_load`).
    pub(super) fn ram_address(
        &mut self,
        size: i32,
        store: bool,
        slow: DynamicLabel,
        device: Option<DynamicLabel>,
    ) {
        dynasm!(self.asm ; .arch x64 ; mov ecx, eax ; and ecx, 0xFFF ; cmp ecx, 0x1000 - size ; ja =>slow);
        if self.data_translated {
            self.translated(store, slow);
        } else {
            dynasm!(self.asm ; .arch x64 ; mov edx, eax);
        }
        let outside = device.unwrap_or(slow);
        dynasm!(self.asm ; .arch x64 ; mov ecx, edx ; add rcx, size ; cmp rcx, [r14 + CTX_RAM_LEN] ; ja =>outside);
        if store {
            self.store_check(size, slow);
        }
    }

    /// A load that did not end in RAM, its physical address in `rdx` and
    /// its effective address in `esi` (the translation cache had the page
    /// and the access stays within it). Up to four bytes that are all in
    /// the bus's read-only memory (`Bus::rom`) are read from it; else the
    /// bus is asked (`native::load`, the interpreter's load without the
    /// interpreter: the same reads in the same order). Then to `done`.
    /// `finish` puts
    /// the value, which is in `rax` (and, for 16 bytes, its first eight in
    /// `rdx`), where the instruction wants it. `update`: as for
    /// `device_store`.
    pub(super) fn device_load(
        &mut self,
        size: i32,
        update: Option<usize>,
        done: DynamicLabel,
        finish: impl FnOnce(&mut Asm),
    ) {
        let load = self.load;
        let (ask, value) = (self.asm.new_dynamic_label(), self.asm.new_dynamic_label());
        if update.is_some() {
            dynasm!(self.asm ; .arch x64 ; mov [rsp], esi);
        }
        if size <= 4 {
            // (An address below the ROM's wraps to an offset past its end.)
            dynasm!(self.asm
                ; .arch x64
                ; mov ecx, edx
                ; sub ecx, [r14 + CTX_ROM_BASE]
                ; lea rdi, [rcx + size]
                ; cmp rdi, [r14 + CTX_ROM_LEN]
                ; ja =>ask
                ; mov rdi, [r14 + CTX_ROM]
            );
            match size {
                4 => dynasm!(self.asm ; .arch x64 ; mov eax, [rdi + rcx] ; bswap eax),
                2 => dynasm!(self.asm ; .arch x64 ; movzx eax, WORD [rdi + rcx] ; rol ax, 8),
                _ => dynasm!(self.asm ; .arch x64 ; movzx eax, BYTE [rdi + rcx]),
            }
            dynasm!(self.asm ; .arch x64 ; jmp =>value);
        }
        dynasm!(self.asm
            ; .arch x64
            ; =>ask
            ; mov rdi, r14
            ; mov esi, edx
            ; mov edx, size
            ; mov rax, QWORD load
            ; call rax
            ; =>value
        );
        finish(self.asm);
        if let Some(a) = update {
            dynasm!(self.asm ; .arch x64 ; mov esi, [rsp] ; mov [r15 + gpr(a)], esi);
        }
        self.reload();
        dynasm!(self.asm ; .arch x64 ; jmp =>done);
    }

    /// A store that did not end in RAM, its physical address in `rdx` and
    /// its effective address in `esi` (the translation cache had the page
    /// and the access stays within it): it is handed to the bus as it is
    /// (`native::store`, the interpreter's store without the interpreter:
    /// the same writes in the same order), then to `done`; when that
    /// declines (the store is not all above memory), to `slow`, with no
    /// register changed. `value` loads the value into `r8` (and `rcx` for
    /// 16 bytes) and may use only those and `xmm0`. `update`: the register
    /// that takes the effective address afterwards, which waits in the
    /// spare stack slot (the entry's alignment padding) over the call.
    pub(super) fn device_store(
        &mut self,
        size: i32,
        update: Option<usize>,
        (slow, done): (DynamicLabel, DynamicLabel),
        value: impl FnOnce(&mut Asm),
    ) {
        let store = self.store;
        if update.is_some() {
            dynasm!(self.asm ; .arch x64 ; mov [rsp], esi);
        }
        dynasm!(self.asm ; .arch x64 ; mov esi, edx);
        value(self.asm);
        dynasm!(self.asm
            ; .arch x64
            ; mov rdi, r14
            ; mov edx, size
            ; mov rax, QWORD store
            ; call rax
            ; test eax, eax
            ; jz =>slow
        );
        if let Some(a) = update {
            dynasm!(self.asm ; .arch x64 ; mov esi, [rsp] ; mov [r15 + gpr(a)], esi);
        }
        self.reload();
        dynasm!(self.asm ; .arch x64 ; jmp =>done);
    }

    /// A store of `size` bytes to RAM at the physical address in `rdx`
    /// (within one page) may be done inline unless it would change an
    /// instruction the instruction cache holds: the interpreter's store
    /// drops such words (and what was compiled from them). The page's
    /// place in the cache is looked up, and then the words the store
    /// touches: while they are all 0 (not cached) there is nothing to
    /// drop, though the page holds code elsewhere (the Mac OS keeps code
    /// and data on the same pages). Else to `slow`. Uses `rcx`, `r8`.
    pub(super) fn store_check(&mut self, size: i32, slow: DynamicLabel) {
        dynasm!(self.asm
            ; .arch x64
            ; mov ecx, edx
            ; shr ecx, 12
            ; cmp rcx, [r14 + CTX_SLOT_PAGES]
            ; jae >uncached
            ; mov r8, [r14 + CTX_SLOT]
            ; movzx r8d, WORD [r8 + rcx * 2]
            ; test r8d, r8d
            ; jz >uncached
            // The page's words: (place - 1) * 1024 entries of 8 bytes.
            ; sub r8d, 1
            ; shl r8, 13
            ; add r8, [r14 + CTX_WORDS]
            ; mov ecx, edx
            ; and ecx, 0xFFF
            ; shr ecx, 2
            ; cmp QWORD [r8 + rcx * 8], 0
            ; jne =>slow
        );
        if size > 4 {
            // Whole words only (8, 16 or 32 bytes from a multiple of 4).
            dynasm!(self.asm ; .arch x64 ; test edx, 3 ; jnz =>slow);
            for k in 1..size / 4 {
                dynasm!(self.asm ; .arch x64 ; cmp QWORD [r8 + rcx * 8 + 8 * k], 0 ; jne =>slow);
            }
        } else if size > 1 {
            // The word its last byte is in (the same, or the next).
            dynasm!(self.asm
                ; .arch x64
                ; lea ecx, [rdx + size - 1]
                ; and ecx, 0xFFF
                ; shr ecx, 2
                ; cmp QWORD [r8 + rcx * 8], 0
                ; jne =>slow
            );
        }
        dynasm!(self.asm ; .arch x64 ; uncached:);
    }

    /// A load or store with its effective address in `eax`: RAM through
    /// the translation cache inline, else the interpreter. `update`: the
    /// register that takes the address afterwards.
    pub(super) fn memory(
        &mut self,
        k: usize,
        pc: u32,
        entry: u64,
        o: u8,
        rs: usize,
        update: Option<usize>,
    ) {
        let (size, store, signed): (i32, bool, bool) = match o {
            op::LWZ | op::LWZU | op::LWZX => (4, false, false),
            op::LBZ | op::LBZU | op::LBZX => (1, false, false),
            op::LHZ | op::LHZU | op::LHZX => (2, false, false),
            op::LHA | op::LHAU => (2, false, true),
            op::STW | op::STWU | op::STWX => (4, true, false),
            op::STB | op::STBU => (1, true, false),
            _ => (2, true, false),
        };
        let slow = self.asm.new_dynamic_label();
        let declined = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        // The register cache: what is ahead of the `Cpu` now goes back to
        // it on the paths to the interpreter and the bus only (`flush`);
        // a stored register is in its host register before the first
        // branch, and a loaded or updated one is set there on the inline
        // path and brought back from the `Cpu` on the others (`reload`).
        let dirty = self.gdirty;
        if store {
            self.g(rs);
        }
        dynasm!(self.asm ; .arch x64 ; mov esi, eax);
        if size > 1 {
            // Not across a page.
            dynasm!(self.asm ; .arch x64 ; mov ecx, eax ; and ecx, 0xFFF ; cmp ecx, 0x1000 - size ; ja =>slow);
        }
        if self.data_translated {
            // The translation cache entry for the page, as translate_fault
            // looks it up.
            self.translated(store, slow);
        } else {
            dynasm!(self.asm ; .arch x64 ; mov edx, eax);
        }
        // RAM, the whole access (elsewhere: `device_store`, `device_load`).
        let device = self.asm.new_dynamic_label();
        dynasm!(self.asm ; .arch x64 ; mov ecx, edx ; add rcx, size ; cmp rcx, [r14 + CTX_RAM_LEN] ; ja =>device);
        if store {
            // A page the instruction cache holds: the interpreter, which
            // keeps the cache (and compiled code) in step.
            self.store_check(size, slow);
            self.load(1, rs);
            match size {
                4 => dynasm!(self.asm ; .arch x64 ; bswap ecx ; mov [r13 + rdx], ecx),
                2 => dynasm!(self.asm ; .arch x64 ; rol cx, 8 ; mov [r13 + rdx], cx),
                _ => dynasm!(self.asm ; .arch x64 ; mov [r13 + rdx], cl),
            }
        } else {
            match size {
                4 => dynasm!(self.asm ; .arch x64 ; mov ecx, [r13 + rdx] ; bswap ecx),
                2 => {
                    dynasm!(self.asm ; .arch x64 ; movzx ecx, WORD [r13 + rdx] ; rol cx, 8);
                    if signed {
                        dynasm!(self.asm ; .arch x64 ; movsx ecx, cx);
                    }
                }
                _ => dynasm!(self.asm ; .arch x64 ; movzx ecx, BYTE [r13 + rdx]),
            }
            self.put_from(rs, 1);
        }
        if let Some(ra) = update {
            self.put_from(ra, 6);
        }
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>device);
        self.flush(dirty);
        if store {
            // (A store the bus declines goes on to the interpreter past
            // its flush: the call did not keep the host registers.)
            self.device_store(size, update, (declined, done), |asm| {
                dynasm!(asm ; .arch x64 ; mov r8d, [r15 + gpr(rs)]);
            });
        } else {
            self.device_load(size, update, done, |asm| {
                if signed {
                    dynasm!(asm ; .arch x64 ; movsx eax, ax);
                }
                dynasm!(asm ; .arch x64 ; mov [r15 + gpr(rs)], eax);
            });
        }
        dynasm!(self.asm ; .arch x64 ; =>slow);
        self.flush(dirty);
        dynasm!(self.asm ; .arch x64 ; =>declined);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// An indexed load or store that is not pre-decoded (`Cpu::indexed`):
    /// inline for RAM like the others, else the interpreter.
    pub(super) fn memory_indexed(&mut self, k: usize, pc: u32, entry: u64, xo: u32) {
        let word = entry as u32;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let update = matches!(xo, 55 | 119 | 311 | 375 | 183 | 247 | 439);
        let store = matches!(xo, 183 | 215 | 247 | 407 | 439 | 662 | 918);
        let size = match xo {
            55 | 183 | 534 | 662 => 4,
            119 | 215 | 247 => 1,
            _ => 2,
        };
        let reversed = matches!(xo, 534 | 790 | 662 | 918);
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        if update {
            dynasm!(self.asm ; .arch x64 ; mov eax, [r15 + gpr(a)]);
        } else {
            self.base(a);
        }
        dynasm!(self.asm ; .arch x64 ; add eax, [r15 + gpr(b)] ; mov esi, eax);
        let device = self.asm.new_dynamic_label();
        self.ram_address(size, store, slow, Some(device));
        if store {
            dynasm!(self.asm ; .arch x64 ; mov ecx, [r15 + gpr(d)]);
            match (size, reversed) {
                (4, false) => dynasm!(self.asm ; .arch x64 ; bswap ecx ; mov [r13 + rdx], ecx),
                (4, true) => dynasm!(self.asm ; .arch x64 ; mov [r13 + rdx], ecx),
                (2, false) => dynasm!(self.asm ; .arch x64 ; rol cx, 8 ; mov [r13 + rdx], cx),
                (2, true) => dynasm!(self.asm ; .arch x64 ; mov [r13 + rdx], cx),
                _ => dynasm!(self.asm ; .arch x64 ; mov [r13 + rdx], cl),
            }
        } else {
            match (size, reversed) {
                (4, false) => dynasm!(self.asm ; .arch x64 ; mov ecx, [r13 + rdx] ; bswap ecx),
                (4, true) => dynasm!(self.asm ; .arch x64 ; mov ecx, [r13 + rdx]),
                (2, true) => dynasm!(self.asm ; .arch x64 ; movzx ecx, WORD [r13 + rdx]),
                (2, false) => {
                    dynasm!(self.asm ; .arch x64 ; movzx ecx, WORD [r13 + rdx] ; rol cx, 8);
                    if matches!(xo, 343 | 375) {
                        dynasm!(self.asm ; .arch x64 ; movsx ecx, cx);
                    }
                }
                _ => dynasm!(self.asm ; .arch x64 ; movzx ecx, BYTE [r13 + rdx]),
            }
            self.wr(d, 1);
        }
        if update {
            self.wr(a, 6);
        }
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>device);
        if store {
            self.device_store(size, update.then_some(a), (slow, done), |asm| {
                dynasm!(asm ; .arch x64 ; mov r8d, [r15 + gpr(d)]);
                match (size, reversed) {
                    (4, true) => dynasm!(asm ; .arch x64 ; bswap r8d),
                    (2, true) => dynasm!(asm ; .arch x64 ; rol r8w, 8),
                    _ => {}
                }
            });
        } else {
            self.device_load(size, update.then_some(a), done, |asm| {
                match (size, reversed) {
                    (4, true) => dynasm!(asm ; .arch x64 ; bswap eax),
                    (2, true) => dynasm!(asm ; .arch x64 ; rol ax, 8),
                    _ => {}
                }
                if matches!(xo, 343 | 375) {
                    dynasm!(asm ; .arch x64 ; movsx eax, ax);
                }
                dynasm!(asm ; .arch x64 ; mov [r15 + gpr(d)], eax);
            });
        }
        dynasm!(self.asm ; .arch x64 ; =>slow);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// `lwarx`: a word-aligned word of RAM the translation cache has,
    /// inline, and the reservation set at its effective address. Anything
    /// else (misaligned: the alignment exception; a translation miss; a
    /// device) goes to the interpreter, which also sets the reservation.
    pub(super) fn lwarx(&mut self, k: usize, pc: u32, entry: u64) {
        let word = entry as u32;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        self.base(a);
        dynasm!(self.asm ; .arch x64 ; add eax, [r15 + gpr(b)] ; mov esi, eax ; test eax, 3 ; jnz =>slow);
        self.ram_address(4, false, slow, None);
        dynasm!(self.asm
            ; .arch x64
            ; mov ecx, [r13 + rdx]
            ; bswap ecx
            ; mov DWORD [r15 + RES_VALID], 1
            ; mov [r15 + RES_ADDR], esi
        );
        self.wr(d, 1);
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>slow);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// `stwcx.`: with no reservation at its effective address, it stores
    /// nothing, and the reservation is cleared and CR0 is SO alone, inline.
    /// With one, the store goes inline on the same terms as `stwx` (a
    /// word-aligned word of RAM the translation cache has, no cached
    /// instruction under it), then the reservation is cleared and CR0 is
    /// EQ and SO; otherwise the interpreter does the whole instruction from
    /// the state it began in (the reservation is still there for it).
    pub(super) fn stwcx(&mut self, k: usize, pc: u32, entry: u64) {
        let word = entry as u32;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let slow = self.asm.new_dynamic_label();
        let fail = self.asm.new_dynamic_label();
        let cr = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        self.base(a);
        dynasm!(self.asm
            ; .arch x64
            ; add eax, [r15 + gpr(b)]
            ; mov esi, eax
            ; test eax, 3
            ; jnz =>slow
            ; cmp DWORD [r15 + RES_VALID], 0
            ; je =>fail
            ; cmp eax, [r15 + RES_ADDR]
            ; jne =>fail
        );
        self.ram_address(4, true, slow, None);
        dynasm!(self.asm
            ; .arch x64
            ; mov ecx, [r15 + gpr(d)]
            ; bswap ecx
            ; mov [r13 + rdx], ecx
            ; mov edx, 2
            ; jmp =>cr
            ; =>fail
            ; xor edx, edx
            ; =>cr
            ; mov DWORD [r15 + RES_VALID], 0
            ; mov ecx, [r15 + XER]
            ; shr ecx, 31
            ; or edx, ecx
            ; shl edx, 28
            ; mov ecx, [r15 + CR]
            ; and ecx, 0x0FFF_FFFF
            ; or ecx, edx
            ; mov [r15 + CR], ecx
            ; jmp =>done
            ; =>slow
        );
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// `lmw` and `stmw`: registers rD to r31 from or to consecutive words,
    /// inline when the address is a multiple of 4 and all the words are in
    /// one page of RAM the translation cache has (and, for `stmw`, none is
    /// a cached instruction); else the interpreter, which does it word by
    /// word (and raises the alignment exception or a DSI part way).
    pub(super) fn multiple(&mut self, k: usize, pc: u32, entry: u64) {
        let word = entry as u32;
        let (d, a) = (Cpu::rd(word), Cpu::ra(word));
        let store = word >> 26 == 47;
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        self.base(a);
        dynasm!(self.asm ; .arch x64 ; add eax, word as i16 as i32 ; test eax, 3 ; jnz =>slow);
        self.ram_address(4 * (32 - d) as i32, store, slow, None);
        for r in d..32 {
            let at = 4 * (r - d) as i32;
            if store {
                dynasm!(self.asm ; .arch x64 ; mov ecx, [r15 + gpr(r)] ; bswap ecx ; mov [r13 + rdx + at], ecx);
            } else {
                dynasm!(self.asm ; .arch x64 ; mov ecx, [r13 + rdx + at] ; bswap ecx);
                self.wr(r, 1);
            }
        }
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>slow);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// `dcbst`, `dcbf`, `icbi`: the interpreter translates rA|0 + rB as a
    /// load (`translate_fault`, which marks a mapped page referenced, and
    /// passes over one that is not mapped) and does nothing else. With
    /// data translation off, or when the translation cache has the page
    /// for loads, that translation changes nothing, so neither does this;
    /// otherwise the interpreter.
    pub(super) fn cache_touch(&mut self, k: usize, pc: u32, entry: u64, a: usize, b: usize) {
        if !self.data_translated {
            return;
        }
        let (miss, done) = (self.asm.new_dynamic_label(), self.asm.new_dynamic_label());
        self.base(a);
        dynasm!(self.asm ; .arch x64 ; add eax, [r15 + gpr(b)]);
        self.translated(false, miss);
        dynasm!(self.asm ; .arch x64 ; jmp =>done ; =>miss);
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }

    /// `dcbz`: zero the 32-byte line of rA|0 + rB when it is RAM the
    /// translation cache has for stores and the instruction cache does not
    /// hold (as an inline store); else the interpreter.
    pub(super) fn dcbz(&mut self, k: usize, pc: u32, entry: u64, a: usize, b: usize) {
        let slow = self.asm.new_dynamic_label();
        let done = self.asm.new_dynamic_label();
        self.base(a);
        dynasm!(self.asm ; .arch x64 ; add eax, [r15 + gpr(b)] ; and eax, -32);
        if self.data_translated {
            self.translated(true, slow);
        } else {
            dynasm!(self.asm ; .arch x64 ; mov edx, eax);
        }
        dynasm!(self.asm
            ; .arch x64
            ; mov ecx, edx
            ; add rcx, 32
            ; cmp rcx, [r14 + CTX_RAM_LEN]
            ; ja =>slow
        );
        self.store_check(32, slow);
        dynasm!(self.asm
            ; .arch x64
            ; xor ecx, ecx
            ; mov [r13 + rdx], rcx
            ; mov [r13 + rdx + 8], rcx
            ; mov [r13 + rdx + 16], rcx
            ; mov [r13 + rdx + 24], rcx
            ; jmp =>done
            ; =>slow
        );
        self.interpret(k, pc, entry);
        dynasm!(self.asm ; .arch x64 ; =>done);
    }
}
