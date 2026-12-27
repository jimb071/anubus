//! The only `unsafe` code in the workspace (see CONTRIBUTING.md): entering
//! compiled code, and the calls compiled code makes back into Rust. Each use
//! is the one thing native code needs that safe Rust cannot express;
//! everything else about the JIT is in safe code (`super`).

use super::Ctx;
use crate::Bus;

/// Run compiled code from the block at `block`, through the shared entry
/// at `entry`, with `ctx`; the instructions completed.
pub(super) fn enter(entry: usize, block: usize, ctx: &mut Ctx) -> u64 {
    // SAFETY: `entry` is the address of the shared entry that
    // `super::emit::trampoline` assembled into the code cache, which stays
    // mapped and executable while the JIT exists (chunks never move; the
    // cache is only emptied between runs). It is a complete function with
    // the System V ABI and this signature: it saves and restores the
    // registers that ABI preserves, keeps the stack aligned for its calls,
    // and jumps to `block`, the address of a block the caller has just
    // looked up and validated in its block table. Blocks only ever jump to
    // blocks or to the shared exit: a link jumps to the address in its
    // entry of the link table (`ctx.links`), which `run_jit` only ever sets
    // to the address of a block in the code cache, and both tables are
    // emptied together. The link table is not written or moved while the
    // code runs (it grows only in `compile`, between runs, and `run_jit`
    // passes its address anew for every call), and a block's link numbers
    // are below the table's length from the moment it is compiled. A block
    // reads its instruction cache page's generation at `ctx.gens`, which
    // has one entry for each cache page (the block's page number is below
    // that count) and is not moved while the code runs. An inline store
    // reads the instruction cache's words at `ctx.words` for the page its
    // address is cached at: the place comes from `ctx.slot` (at most the
    // number of cache pages) and the word's index is below 1024, so the
    // entry is inside the cache's `pages * 1024` words. An inline load or
    // store reads the translation cache entry at a slot masked to the
    // table's size (`TLB_ENTRIES`). An inline load outside RAM reads the
    // bus's read-only memory at `ctx.rom` only where the whole access is
    // below `ctx.rom_len`; no bus writes or moves it while the code runs
    // (`Bus::rom`), and without one the length is 0. The
    // code reads and writes memory only through the pointers in `ctx`,
    // which are valid for the whole call: `run_jit` built `ctx` from the
    // processor and bus it holds exclusively and uses neither until the
    // call returns.
    let run: extern "sysv64" fn(*mut Ctx, usize) -> u64 = unsafe { std::mem::transmute(entry) };
    run(ctx, block)
}

/// Called by compiled code to have the interpreter execute one instruction
/// (`Cpu::jit_interp_one`); non-zero: the block must stop after it.
pub(super) extern "sysv64" fn interp<B: Bus>(ctx: *mut Ctx, pc: u32, lo: u32, hi: u32) -> u32 {
    // SAFETY: only compiled code calls this, with the `ctx` that `enter`
    // passed it: its `cpu` and `bus` point to the processor and the bus
    // (of type `B`: blocks are compiled per bus type) that `run_jit` holds
    // exclusively, which nothing else touches while the code runs. The
    // references live only for this call, and compiled code does not touch
    // memory until it returns.
    let (cpu, bus) = unsafe { (&mut *(*ctx).cpu, &mut *(*ctx).bus.cast::<B>()) };
    u32::from(cpu.jit_interp_one(bus, pc, u64::from(hi) << 32 | u64::from(lo)))
}

/// What `load` returns: two integers, which the System V ABI returns in
/// `rax` (`lo`) and `rdx` (`hi`).
#[repr(C)]
pub(super) struct Loaded {
    lo: u64,
    hi: u64,
}

/// Called by compiled code for a load outside RAM (`Cpu::jit_device_load`).
pub(super) extern "sysv64" fn load<B: Bus>(ctx: *mut Ctx, pa: u32, size: u32) -> Loaded {
    // SAFETY: as for `interp`: only compiled code calls this, with the
    // `ctx` that `enter` passed it, whose `cpu` and `bus` (of type `B`)
    // `run_jit` holds exclusively for the whole run; the references live
    // only for this call, and compiled code touches no memory until it
    // returns. The other arguments and the result are plain values.
    let (cpu, bus) = unsafe { (&mut *(*ctx).cpu, &mut *(*ctx).bus.cast::<B>()) };
    let (lo, hi) = cpu.jit_device_load(bus, pa, size);
    Loaded { lo, hi }
}

/// Called by compiled code for a store outside RAM
/// (`Cpu::jit_device_store`); zero: nothing was done, and the interpreter
/// must run the instruction.
pub(super) extern "sysv64" fn store<B: Bus>(
    ctx: *mut Ctx,
    pa: u32,
    size: u32,
    hi: u64,
    lo: u64,
) -> u32 {
    // SAFETY: as for `interp`: only compiled code calls this, with the
    // `ctx` that `enter` passed it, whose `cpu` and `bus` (of type `B`)
    // `run_jit` holds exclusively for the whole run; the references live
    // only for this call, and compiled code touches no memory until it
    // returns. The other arguments are plain values.
    let (cpu, bus) = unsafe { (&mut *(*ctx).cpu, &mut *(*ctx).bus.cast::<B>()) };
    u32::from(cpu.jit_device_store(bus, pa, size, hi, lo))
}
