//! Code generation: blocks of PowerPC instructions as x86-64 code, and the
//! shared entry and exit (`trampoline`).
//!
//! A run starts at the entry (System V: `fn(*mut Ctx, block) -> u64`, the
//! instructions completed), which saves the registers the ABI preserves,
//! loads the ones below and jumps to the block; blocks jump to each other
//! through their links and leave through the shared exit. Registers while
//! compiled code runs: `r14` the context, `r15` the `Cpu`, `r13` RAM,
//! `rbx` the translation cache, `rbp` the instructions the run may still
//! complete (a block subtracts its length when it starts and gives back
//! what it did not run when it stops early; the exit returns the budget
//! less `rbp`); `r10`, `r11`, `r12` and `xmm10` to `xmm15` the register
//! cache; the others are scratch. One value is carried besides: a guest
//! register an instruction has just stored (or compared) is still in
//! `eax`, and the next instruction, when it starts by reading that
//! register, does not load it again (`Emitter::keep`).
//!
//! The register cache. Guest registers live in the `Cpu`; a block keeps
//! the ones it refers to most in host registers (`pins`: three GPRs, six
//! FPRs), each loaded when first read. No block is entered with anything
//! in them, and none leaves with anything owed to the `Cpu`.
//! - GPRs are written back late. `put` changes the host register only
//!   and marks it dirty; `sync` writes the dirty ones to the `Cpu` before
//!   every instruction that could raise an exception, call the
//!   interpreter or the bus, or leave the block (all but `pure` and
//!   `plain_memory`), and at the block's end. The plain loads and stores
//!   keep the cache on their inline path and write back (`flush`) only on
//!   their paths to the interpreter and the bus.
//! - FPRs are written through: the `Cpu` always has the value, the host
//!   register is a copy for the arithmetic to read (`f`, `fop`, `fput`).
//! - A call into Rust keeps none of these host registers and may change
//!   any guest register: every path that makes one ends in `reload`.
//! - What the emitter knows (`gvalid`, `gdirty`, `fvalid`) must hold on
//!   every path to the code that follows. So a host register is loaded
//!   or set either before an instruction's first branch, or on its inline
//!   path with the other paths ending in a `reload` emitted afterwards.
//!
//! A block starts by checking that `rbp` covers it, that its stamp is the
//! current epoch of its address (`Cpu::code_epoch`, see `epochs`: Rust
//! found it there, and the translation of that address is still what it
//! was then) and that its instruction cache page still has the generation
//! it was compiled at (no compiled word on that page was stored to, and
//! the page was not given to other memory); if not it stores its address
//! in the PC and leaves. Every way out stores why in the context
//! (`Ctx::why`, the `WHY_*` numbers), for the counters. Each instruction is either inline or handed to the interpreter
//! (`native::interp`), which returns whether the block must stop after it;
//! loads and stores are inline with that call as their slow path (a
//! translation cache miss, a page crossing, memory that is not RAM, or a
//! store to a page the instruction cache holds). A block ends with the PC
//! set and, for a direct successor (the next word, a `b` or `bc` target),
//! a link: a jump through the link's entry in the link table
//! (`Jit::links`, ordinary writable memory) when Rust has put the
//! successor's address there; while the entry is zero the link stores its
//! number (plus one) in the context and leaves, which tells Rust which
//! entry to fill. Linking blocks therefore never writes to code.
//!
//! This file has the offsets the code uses, the entry and exit, the
//! choice of registers to cache and a block's frame (`block`). The
//! `Emitter`'s methods are in the modules below, by subject.

mod cache;
mod dispatch;
mod float;
mod integer;
mod memory;
mod shared;
mod vector;

use super::{native, Ctx, MODE, TARGETS};
use crate::{msr, Bus, Cpu};
use dynasmrt::{dynasm, x64::X64Relocation, DynamicLabel, DynasmApi, DynasmLabelApi, VecAssembler};
use std::mem::offset_of;

type Asm = VecAssembler<X64Relocation>;

const XER_OV: u32 = 0x4000_0000;
const XER_CA: u32 = 0x2000_0000;

fn gpr(r: usize) -> i32 {
    (offset_of!(Cpu, gpr) + 4 * r) as i32
}
const CR: i32 = offset_of!(Cpu, cr) as i32;
const XER: i32 = offset_of!(Cpu, xer) as i32;
const RES_VALID: i32 =
    (offset_of!(Cpu, reservation) + offset_of!(crate::Reservation, valid)) as i32;
const RES_ADDR: i32 = (offset_of!(Cpu, reservation) + offset_of!(crate::Reservation, addr)) as i32;
const LR: i32 = offset_of!(Cpu, lr) as i32;
const CTR: i32 = offset_of!(Cpu, ctr) as i32;
const PC: i32 = offset_of!(Cpu, pc) as i32;
const MSR: i32 = offset_of!(Cpu, msr) as i32;
const FPSCR: i32 = offset_of!(Cpu, fpscr) as i32;
const VSCR: i32 = offset_of!(Cpu, vscr) as i32;
const EXT_IRQ: i32 = offset_of!(Cpu, ext_irq) as i32;
const DEC_PENDING: i32 = offset_of!(Cpu, dec_pending) as i32;
fn fpr(r: usize) -> i32 {
    (offset_of!(Cpu, fpr) + 8 * r) as i32
}
/// A vector register: a `u128` whose most significant byte is element 0,
/// so in the host's memory the 16 bytes are the elements in reverse order
/// (element 0 at offset 15), and each halfword or word element is a host
/// integer of its own (the last element at offset 0).
fn vr(r: usize) -> i32 {
    (offset_of!(Cpu, vr) + 16 * r) as i32
}
const TB: i32 = offset_of!(Cpu, tb) as i32;
const TB_PHASE: i32 = offset_of!(Cpu, tb_phase) as i32;
const TB_DIV: i32 = offset_of!(Cpu, tb_div) as i32;
const TB_STEP: i32 = offset_of!(Cpu, tb_step) as i32;
const TLB: i32 = offset_of!(Cpu, tlb) as i32;
const CTX_CPU: i32 = offset_of!(Ctx, cpu) as i32;
const CTX_RAM: i32 = offset_of!(Ctx, ram) as i32;
const CTX_RAM_LEN: i32 = offset_of!(Ctx, ram_len) as i32;
const CTX_SLOT: i32 = offset_of!(Ctx, slot) as i32;
const CTX_SLOT_PAGES: i32 = offset_of!(Ctx, slot_pages) as i32;
const CTX_WORDS: i32 = offset_of!(Ctx, words) as i32;
const CTX_BUDGET: i32 = offset_of!(Ctx, budget) as i32;
const CTX_STAMPS: i32 = offset_of!(Ctx, stamps) as i32;
const CODE_EPOCH: i32 =
    (offset_of!(Cpu, code_epoch) + offset_of!(crate::epochs::CodeEpochs, cur)) as i32;
const CTX_LINK: i32 = offset_of!(Ctx, link) as i32;
const CTX_LINKS: i32 = offset_of!(Ctx, links) as i32;
const CTX_GENS: i32 = offset_of!(Ctx, gens) as i32;
const CTX_WHY: i32 = offset_of!(Ctx, why) as i32;

/// Why a run left compiled code (`Ctx::why`; a link taken while unlinked
/// sets `Ctx::link` instead): the indexes of `JitCounts`' exits, plus one.
const WHY_BUDGET: i32 = 1;
const WHY_STAMP: i32 = 3;
const WHY_GEN: i32 = 4;
const WHY_INDIRECT: i32 = 6;
const WHY_INTERP: i32 = 7;
const CTX_ROM: i32 = offset_of!(Ctx, rom) as i32;
const CTX_ROM_LEN: i32 = offset_of!(Ctx, rom_len) as i32;
const CTX_ROM_BASE: i32 = offset_of!(Ctx, rom_base) as i32;
const CTX_TARGETS: i32 = offset_of!(Ctx, targets) as i32;

/// Bytes of one translation cache table (`Cpu::tlb[kind]`).
const TLB_TABLE: i32 = (crate::TLB_ENTRIES * 8) as i32;

/// How a block's last instruction leaves it.
enum End {
    /// To a fixed address (`b`).
    Static,
    /// A `bc`: taken (eax non-zero, flags from `test eax, eax`) or not.
    Conditional,
    /// To an address computed at run time (`bclr`, `bcctr`).
    Indirect,
}

/// The shared entry and exit: the code, and the exit's offset in it.
pub(super) fn trampoline() -> (Vec<u8>, usize) {
    let mut asm = Asm::new(0);
    // Entry: rdi the context, rsi the block. The callee-saved registers,
    // then 8 more bytes so calls see an aligned stack.
    dynasm!(asm
        ; .arch x64
        ; push rbx
        ; push rbp
        ; push r12
        ; push r13
        ; push r14
        ; push r15
        ; sub rsp, 8
        ; mov r14, rdi
        ; mov r15, [rdi + CTX_CPU]
        ; mov r13, [rdi + CTX_RAM]
        ; mov rbx, [r15 + TLB]
        ; mov rbp, [rdi + CTX_BUDGET]
        ; jmp rsi
    );
    let exit = asm.offset().0;
    dynasm!(asm
        ; .arch x64
        ; mov rax, [r14 + CTX_BUDGET]
        ; sub rax, rbp
        ; add rsp, 8
        ; pop r15
        ; pop r14
        ; pop r13
        ; pop r12
        ; pop rbp
        ; pop rbx
        ; ret
    );
    (asm.finalize().expect("no labels"), exit)
}

struct Emitter<'a> {
    asm: &'a mut Asm,
    /// The block's way out (to the shared exit).
    stop: DynamicLabel,
    len: usize,
    interp: i64,
    /// `native::store` and `native::load` for the block's bus.
    store: i64,
    load: i64,
    /// The block's translation tag bits (as `translate_fault` makes them)
    /// and whether data translation is on.
    tag_mode: u32,
    data_translated: bool,
    /// Compiled for user mode (MSR[PR]): privileged instructions go to the
    /// interpreter, which raises their exception.
    user: bool,
    /// The MSR bits `mtmsr` can set on this processor (`Cpu::msr_writable`).
    msr_writable: u32,
    /// The host has fused multiply-add (the `fmadd` family is compiled
    /// with it, else left to the interpreter).
    fma: bool,
    /// The host has SSSE3 (`pshufb`, for `vperm`).
    ssse3: bool,
    /// The host has AVX2 (a shift count for each word: `vslw`, `vsrw`,
    /// `vsraw`).
    avx2: bool,
    /// The link table entry the block's next link uses.
    next_link: u32,
    /// A guest register whose value `eax` still holds, and where in the
    /// code that was so (see [`Emitter::keep`]).
    fresh: Option<(usize, usize)>,
    /// The guest GPRs this block keeps in host registers (guest, host),
    /// see the module's notes on the register cache; none in the counted
    /// copy.
    gpin: Pins,
    /// Of those (a bit a guest register): the host register holds the
    /// guest's value; and the `Cpu` does not have it yet.
    gvalid: u32,
    gdirty: u32,
    /// The guest FPRs kept in host `xmm` registers (guest, host), and
    /// which hold their register's value (the `Cpu` always has it too).
    fpin: Pins,
    fvalid: u32,
}

/// Guest registers and the host register each is kept in.
type Pins = Vec<(usize, u8)>;

/// The host registers guest GPRs are kept in: `r10`, `r11`, `r12`.
const GPR_HOSTS: [u8; 3] = [10, 11, 12];
/// The host registers guest FPRs are kept in: `xmm10` to `xmm15`.
const FPR_HOSTS: [u8; 6] = [10, 11, 12, 13, 14, 15];

/// The guest GPRs and FPRs a block of `words` refers to more than once,
/// the most used first, each with the host register it is kept in (as
/// many as there are host registers for). A register that turns out not
/// to be used costs nothing: it is loaded when first read.
fn pins(words: &[(u32, u64)]) -> (Pins, Pins) {
    let (mut g, mut f) = ([0u32; 32], [0u32; 32]);
    for &(_, entry) in words {
        let word = entry as u32;
        let (d, a, b) = (Cpu::rd(word), Cpu::ra(word), Cpu::rb(word));
        let c = ((word >> 6) & 31) as usize;
        match word >> 26 {
            14 | 15 => {
                g[d] += 1;
                if a != 0 {
                    g[a] += 1;
                }
            }
            7 | 8 | 12 | 13 | 20 | 21 | 24..=29 => {
                g[d] += 1;
                g[a] += 1;
            }
            10 | 11 => g[a] += 1,
            23 => {
                g[d] += 1;
                g[a] += 1;
                g[b] += 1;
            }
            32..=45 => {
                g[d] += 1;
                if a != 0 {
                    g[a] += 1;
                }
            }
            46..=55 => {
                if word >> 26 >= 48 {
                    f[d] += 1;
                }
                if a != 0 {
                    g[a] += 1;
                }
            }
            59 | 63 => {
                let x5 = (word >> 1) & 0x1F;
                let a_form = matches!(x5, 18 | 20 | 21 | 23 | 25 | 28..=31);
                // mtfsb0, mtfsb1 and the compares name no register in
                // their first field.
                let x10 = (word >> 1) & 0x3FF;
                if a_form || !matches!(x10, 0 | 32 | 38 | 70 | 711) {
                    f[d] += 1;
                }
                if a_form || matches!(x10, 0 | 32) {
                    f[a] += 1;
                }
                f[b] += 1;
                if matches!(x5, 23 | 25 | 28..=31) {
                    f[c] += 1;
                }
            }
            31 => {
                let xo = (word >> 1) & 0x3FF;
                if matches!(xo, 535 | 567 | 599 | 631 | 663 | 695 | 727 | 759) {
                    f[d] += 1;
                } else {
                    g[d] += 1;
                }
                g[a] += 1;
                g[b] += 1;
            }
            _ => {}
        }
    }
    let pick = |counts: &[u32; 32], hosts: &[u8]| {
        let mut used: Vec<usize> = (0..32).filter(|&r| counts[r] >= 2).collect();
        used.sort_by_key(|&r| std::cmp::Reverse(counts[r]));
        used.into_iter()
            .zip(hosts.iter().copied())
            .collect::<Vec<_>>()
    };
    (pick(&g, &GPR_HOSTS), pick(&f, &FPR_HOSTS))
}

/// An operation on `xmm0` with a guest FPR ([`Emitter::fop`]).
#[derive(Clone, Copy)]
enum Fop {
    Load,
    Load1,
    Div,
    Sub,
    Add,
    Mul,
    Ucomi,
    Fmsub,
    Fmadd,
}

/// An operation on `eax` with a guest register ([`Emitter::alu`]).
#[derive(Clone, Copy)]
enum Alu {
    Add,
    Adc,
    Cmp,
    Imul,
}

/// The code of a block of `words` (address and instruction cache entry
/// each), compiled for MSR mode bits `mode`, block number `id`, with the
/// shared exit at `exit`: position-independent (jumps within the block are
/// relative, calls and the exit go through absolute addresses). Its links
/// use the link table's entries from `first_link` on; the second value is
/// how many it has. `page` is its instruction cache page and `gen` that
/// page's generation now; `msr_writable` is `Cpu::msr_writable`.
pub(super) fn block<B: Bus>(
    words: &[(u32, u64)],
    mode: u32,
    id: u32,
    exit: i64,
    first_link: u32,
    (page, gen): (u32, u32),
    msr_writable: u32,
) -> (Vec<u8>, u32) {
    let mut code = Asm::new(0);
    let asm = &mut code;
    let stop = asm.new_dynamic_label();
    let out = asm.new_dynamic_label();
    let (no_budget, no_stamp, no_gen) = (
        asm.new_dynamic_label(),
        asm.new_dynamic_label(),
        asm.new_dynamic_label(),
    );
    let len = words.len() as i32;
    let first = words.first().map_or(0, |w| w.0);
    // Rust has stamped it in this epoch, its page's code has not changed
    // since it was compiled, and the budget covers it (when it covers
    // only its start: the counted copy below).
    dynasm!(asm
        ; .arch x64
        ; mov rax, [r14 + CTX_STAMPS]
        ; mov eax, [rax + (4 * id) as i32]
        ; cmp eax, [r15 + CODE_EPOCH + 4 * crate::epochs::CodeEpochs::index(first) as i32]
        ; jne =>no_stamp
        ; mov rax, [r14 + CTX_GENS]
        ; cmp DWORD [rax + (4 * page) as i32], gen as i32
        ; jne =>no_gen
        ; cmp rbp, len
        ; jb =>no_budget
        ; sub rbp, len
    );
    let mut e = Emitter {
        asm,
        stop,
        len: words.len(),
        interp: native::interp::<B> as *const () as i64,
        store: native::store::<B> as *const () as i64,
        load: native::load::<B> as *const () as i64,
        tag_mode: ((mode >> 4) & 3) << 2 | ((mode >> 14) & 1) << 1 | 1,
        data_translated: mode & msr::DR != 0,
        user: mode & msr::PR != 0,
        msr_writable,
        fma: std::arch::is_x86_feature_detected!("fma"),
        ssse3: std::arch::is_x86_feature_detected!("ssse3"),
        avx2: std::arch::is_x86_feature_detected!("avx2"),
        next_link: first_link,
        fresh: None,
        gpin: Vec::new(),
        gvalid: 0,
        gdirty: 0,
        fpin: Vec::new(),
        fvalid: 0,
    };
    (e.gpin, e.fpin) = pins(words);
    let mut end = None;
    for (k, &(pc, entry)) in words.iter().enumerate() {
        end = e.instruction(k, pc, entry);
    }
    // (A branch wrote the registers back before it began; this is for a
    // block that runs on into the next word.)
    e.sync();
    let next = words.last().map_or(0, |w| w.0.wrapping_add(4));
    match end {
        None => {
            // On to the next word.
            dynasm!(e.asm ; .arch x64 ; mov DWORD [r15 + PC], next as i32);
            e.link();
        }
        Some(End::Static) => e.link(),
        Some(End::Conditional) => {
            let taken = e.asm.new_dynamic_label();
            dynasm!(e.asm ; .arch x64 ; jnz =>taken);
            e.link();
            dynasm!(e.asm ; .arch x64 ; =>taken);
            e.link();
        }
        Some(End::Indirect) => {
            // The indirect branch table: the target's block, if Rust has
            // entered one at that address in this mode (its own checks
            // still decide whether it runs).
            dynasm!(e.asm
                ; .arch x64
                ; mov ecx, [r15 + PC]
                ; mov eax, [r15 + MSR]
                ; and eax, MODE as i32
                ; shl rax, 32
                ; or rax, rcx
                ; mov edx, ecx
                ; shr edx, 2
                ; and edx, (TARGETS - 1) as i32
                ; shl rdx, 4
                ; add rdx, [r14 + CTX_TARGETS]
                ; cmp rax, [rdx]
                ; jne >miss
                ; jmp QWORD [rdx + 8]
                ; miss:
                ; mov QWORD [r14 + CTX_WHY], WHY_INDIRECT
                ; jmp =>stop
            );
        }
    }
    // The counted copy, for a budget that ends inside the block (the
    // caller's slice ends there, or the decrementer falls due): the same
    // instructions again, each after a test that the budget is not used
    // up, so the run ends before exactly the instruction the interpreter
    // would stop at. The whole length is taken off `rbp` as in the block
    // proper (it goes negative), so the instructions' own code (what they
    // give back when they stop the block, the time base) is the same;
    // before instruction k the budget is used up when `rbp` is k - len.
    // The last instruction is never reached: the budget is under the
    // length.
    // (Without the register cache: the copy can stop before any of its
    // instructions.)
    e.unpin();
    dynasm!(e.asm ; .arch x64 ; =>no_budget ; sub rbp, len);
    for (k, &(pc, entry)) in words.iter().enumerate() {
        if k + 1 < words.len() {
            dynasm!(e.asm ; .arch x64 ; cmp rbp, k as i32 - len ; jne >go);
        }
        dynasm!(e.asm
            ; .arch x64
            ; mov DWORD [r15 + PC], pc as i32
            ; xor ebp, ebp
            ; mov QWORD [r14 + CTX_WHY], WHY_BUDGET
            ; jmp =>stop
        );
        if k + 1 < words.len() {
            dynasm!(e.asm ; .arch x64 ; go:);
            e.instruction(k, pc, entry);
        }
    }
    dynasm!(e.asm
        ; .arch x64
        ; =>no_stamp
        ; mov QWORD [r14 + CTX_WHY], WHY_STAMP
        ; jmp =>out
        ; =>no_gen
        ; mov QWORD [r14 + CTX_WHY], WHY_GEN
        ; =>out
        ; mov DWORD [r15 + PC], first as i32
        ; =>stop
        ; mov rcx, QWORD exit
        ; jmp rcx
    );
    let links = e.next_link - first_link;
    (
        code.finalize().expect("a block's labels are all defined"),
        links,
    )
}
