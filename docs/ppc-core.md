# PowerPC processor core (`ppc-core`)

A machine-agnostic interpreter, with a basic-block JIT on x86-64 hosts (see "The JIT"), behind its own `Bus` trait: the 750 (Beige G3) and the 7400 with AltiVec (Sawtooth G4), a software translation cache and an instruction cache holding pre-decoded instructions. About 111-115 million instructions a second for the whole G3 machine in the Mac OS 8.5 start-up and 103-107 for the G4 in the Mac OS 9.2.2 CD start-up on the development host (2026-12-02, night); the real machines are about 266 and 450.

The MMU, exceptions and interrupt delivery were audited on 2026-12-10 against what a demand-paged kernel relies on (Mac OS X's; the last section): the page-table walk was right, a few other things were not, and two differences from the manuals had to stay because Mac OS 9.2.2 depends on them. No Mac OS X has been started: there is no Mac OS X disc among the fixtures.

## The JIT (2026-12-03)

A basic-block compiler to x86-64 (`ppc-core/src/jit`), feature `jit` (default on x86-64; elsewhere, or with the feature off, or with the environment variable `PPC_NOJIT` set, `Cpu::run` interprets). `Cpu::use_jit` switches it per processor; the G3 and G4 run their chunks through `Cpu::run` (the G3 keeps its per-instruction DMA check when the JIT is off). Backend: dynasmrt 5 (assembly at compile time of the emulator, so compiling a block is copying bytes and patching immediates). A block still costs about 12 microseconds to compile in the desktop (mostly the code chunk's two protection changes), against well under one to interpret it: see "Code that keeps changing" below.

**`unsafe`.** The workspace denies it; with one exception for the JIT (2026-12-03): `jit/native.rs`, each use with its `SAFETY` reasoning: turning the shared entry's address into a function pointer and calling it, and turning the context's raw pointers back into `&mut Cpu` / `&mut B` in the three functions compiled code calls (to interpret an instruction, and since 2026-12-08 to hand a store outside memory to the bus and to ask it for a load); four uses in all. Everything else (the block table, the code cache, code generation, linking) is safe code; dynasmrt's own `unsafe` (its executable memory) is behind its API.

**Design.**
- *Blocks*: up to 48 instructions in one page, from the instruction cache's pre-decoded entries. A block ends after `b`, `bc`, `bclr`, `bcctr`, `sc`, `rfi` or `isync`, at the page's end, or before an instruction that reads or writes the time base or the decrementer (`mftb`, `mfspr`/`mtspr` of DEC, TBL, TBU: `step_only`), which `Cpu::step` runs. A block of none (its first instruction is one of those, or the word is 0) is left to `step`.
- *State*: guest registers live in `Cpu` in memory; compiled code reads and writes them there for every instruction and keeps nothing in host registers across instructions. Host registers in a run: `r14` the context (`Ctx`), `r15` the `Cpu`, `r13` RAM, `r12` RAM's length, `rbx` the translation cache, `rbp` the instruction budget.
- *Inline* (`jit/emit.rs`): `addi`, `addis`, `ori`/`oris`/`xori`/`xoris`, `andi.`/`andis.`, `mulli`, `subfic`, `addic(.)`, `cmp`/`cmpl`/`cmpi`/`cmpli`, `rlwinm`/`rlwimi`/`rlwnm`, `and`/`andc`/`nor`/`xor`/`or`, `slw`/`srw`/`srawi`, `cntlzw`, `extsh`/`extsb`, `add`/`addc`/`adde`/`subf`/`subfc`/`subfe`/`neg`/`mullw` with OE and Rc, `mtcrf`/`mfcr`, `mt`/`mf` XER/LR/CTR, the branches, and the loads and stores `lwz`/`lbz`/`lhz`/`lha`/`stw`/`stb`/`sth`, their update forms, `lwzx`/`lbzx`/`lhzx`/`stwx`. XER[CA] and OV come from the host's carry and overflow flags (`subf` and friends as `!rA + rB + 1` with `adc`, as `add_c` computes them), CR fields from conditional moves.
- *Loads and stores*: inline, the translation cache lookup exactly as `translate_fault` does it (tag from the block's MSR mode, the read or write table), then RAM directly (`Bus::ram`, which a machine provides when RAM accesses have no side effects: the G3 and G4 do), byte-swapped. A miss, a page crossing, an address outside RAM, or a store to a page the instruction cache holds goes to the interpreter for that instruction (its full MMU, device and invalidation path; a DSI is raised there). Since 2026-12-08 a store outside RAM whose page the translation cache has is handed to the bus without the interpreter: see "Stores to devices from compiled code" below.
- *Everything else* (floating point, AltiVec, `lmw`/`stmw`, string, cache and system instructions...) is run by the interpreter in the middle of the block (`Cpu::jit_interp_one`, called from compiled code). The block stops right after it when it did not go on to the next word (a branch taken, an exception), changed the MSR, the translation (`fetch_tag`) or compiled code (`ICache::code_gen`).
- *Invalidation*: blocks are found by the instruction cache index of their first word (physical page and word), with their effective address and MSR mode bits checked. Each cache page has a generation (`ICache::gens`); a cached word that is part of a block carries `COMPILED` (bit 63 of the entry, which the interpreter's byte of operation does not see). A store or device write that drops a compiled word (`ICache::stored`, so `invalidate_code` too), the reuse of a cache page, or a flush moves the generation and `code_gen`; the page's blocks are then stale and are compiled again when reached. Stores to cached pages always take the interpreter's path, so self-modifying code and the Mac OS's 68k dynamic recompilation cache go through the same invalidation as with the interpreter.
- *Chaining*: one shared entry and exit (`emit::trampoline`). A block starts by checking that its stamp equals the epoch of its address (`epochs.rs`, see "Floating point, `mtmsr`, and blocks that survive address-space switches" below; Rust found it at its address since the translation last changed: `Cpu::code_epoch` moves with `forget_code_pages`) and that its instruction cache page still has the generation it was compiled at; if not it leaves with its own address in the PC. Then it takes its length from the budget; when the budget is shorter than the block it runs the block's counted copy instead, which stops at the instruction the budget ends on ("The end of a slice, compiled" below; until 2026-12-08, night, it left and Rust interpreted the remainder). (Until 2026-12-04 the epoch also moved with every store into compiled code; see "Per-page validity, and what the counters show" below.) Its direct successors (the next word, a `b` or `bc` target) are links. A link jumps through its entry in the link table (`Jit::links`, a plain `Vec<u64>` that compiled code only reads, through `Ctx::links`); while the entry is zero it stores its number in the context and leaves, and Rust, having found or compiled the successor, puts the successor's address in the entry. Code is written once, when its block is compiled, and never patched (until 2026-12-03, night, Rust overwrote the link with a `jmp`; see "Links through a table" below). `bclr` and `bcctr` look their target up in a 64K-entry table (address and MSR mode to block) that Rust fills whenever it enters a block. A stale target costs a return to Rust, never a wrong instruction.
- *Timing*: a run returns the instructions it completed; the instruction count, the time base and the decrementer move by that many at once (`Cpu::account`, the same as that many `tick_time`s). The budget is the instructions left in the `run` call and stops short of the instruction at which the decrementer interrupt falls due (`until_decrementer`: `step` takes the interrupt in place of that instruction), so the interrupt is taken before the same instruction as by the interpreter. External interrupts change only between `run` calls. The result is the interpreter's, instruction for instruction.
- *Code cache*: 256 KB chunks of executable memory; adding a block changes the protection of that chunk only (writable, then executable: never both), and nothing else writes to code. An earlier version used dynasmrt's growing assembler buffer, whose every commit re-protected the whole buffer: 74% of the time went to `mprotect`. Emptied at 64 MB.

**Accuracy.** `jit::tests::random_blocks_run_the_same_compiled_and_interpreted`: 20,000 random blocks of 1-24 instructions (every pre-decoded operation, other instructions the interpreter runs inside the block, loads and stores into RAM including the code page itself, a random branch at the end), in real mode, with translation on through a BAT, in user mode, with the decrementer near zero and interrupts on half the time, run the same number of instructions both ways; every register, the time base, decrementer, instruction count and all of memory must match. It caught a decrementer off-by-one (a block allowed to end on the instruction at which the interrupt falls due) and a planted CR0 error at once. `ppc-g4/examples/g4_jitcheck.rs` (`jitcheck` before 2026-12-15) runs two Sawtooths, compiled and interpreted, side by side and compares them every 4096 instructions: identical (processor and RAM) for 6,000 million instructions from the Mac OS 9.2.2 CD. The interpreter's own tests that count instruction cache hits run with the JIT off.

**Speed** (development host, release; interpreter and JIT on the same build, `PPC_NOJIT` for the interpreter):

| Workload | Interpreter | JIT | |
|---|---|---|---|
| `examples/bench` (the 68k emulator's dispatch shape), translation off / on | 193 / 188 MIPS | 577 / 496 MIPS | 3.0x / 2.6x |
| G3, Mac OS 8.5 CD start-up, first 3,000 M instructions (`examples/g3`) | 17.2 s (174 MIPS) | 8.6-8.9 s (about 340 MIPS) | 2.0x |
| G4, Mac OS 9.2.2 CD start-up, first 3,000 M (`of_prompt`, `NOWAIT=3000`) | 20.7 s (145 MIPS) | 10.6 s (282 MIPS) | 1.95x |
| G4, Alpha Centauri's intro movie, 3,000 M from the double-click + 7,000 M (WSL harness) | 122.6 MIPS | 197.9 MIPS | 1.6x |

Against the morning's interpreter (before the G4's flash window was cached and its chunks widened) the G4 CD start-up went from 26.2 s to 10.6 s. On the way: with dynasmrt's growing buffer every compile re-protected all the code (74% of the time, `mprotect`); without chaining a run was 2.8 instructions on average (835 million returns to Rust in 3,000 M); with the G4's devices brought up to date every 50 instructions, every chunk started from Rust (15% of the game's time in `run_jit`). `Sawtooth::run` now updates its devices every 1.25 microseconds of guest time (125 instructions at 100 MIPS, still under the PMU handshake's 16 device cycles; see [ppc-g4.md](ppc-g4.md)), and Rust remembers the blocks it entered lately (by address, trusted while their stamp is the epoch), which skips the page lookup and the table. What is left in the game: about a quarter of the time in instructions the interpreter runs inside blocks (floating point, loads and stores that miss or reach the frame buffer), a tenth in the devices.

**Validation**: the strict Harte suite (68000, 317,500 vectors; the PowerPC JIT does not touch it), every G3 and G4 boot test, `jit::tests` (random blocks; `a_block_that_rewrites_itself_runs_the_new_code`), and the `jitcheck` examples of both machines (`g3_jitcheck` and `g4_jitcheck` since 2026-12-15) (compiled and interpreted side by side: G4 identical for 6,000 M instructions from the 9.2.2 CD, and again for 4,000 M with the wider chunks; G3 identical for 3,000 M from the 8.5 CD, processor and RAM).
**The external interrupt line** (2026-12-08): `Bus::external_interrupt` is asked when `step` is about to take an external interrupt; a machine whose controller can tell (the G4's OpenPIC) answers whether the line is still up, and the interrupt is not taken, and `ext_irq` cleared, when it is not. The default answers yes. Interrupts are taken in `step` for the JIT too, so both give the same result (`an_external_interrupt_whose_line_went_away_is_not_taken`).

**A stored register carried to the next instruction (2026-12-09).** Guest registers still live in the `Cpu` and every instruction reads and writes them there; one value is now carried in a host register. An instruction that ends by storing `eax` to a guest register (the arithmetic and logical ones through `finish`, `addi`/`addis`, the immediate logicals, `mulli`, `subfic`, `addic`, `mfcr`/`mfxer`/`mflr`/`mfctr`), or that leaves the register it read in `eax` (`cmpi`, `cmpli`, `cmp`, `cmpl`, `mtxer`/`mtlr`/`mtctr`), notes the register and the code position (`Emitter::keep`). The next instruction's first load of `eax` goes through `Emitter::eax` (also `base`, the address of a load or store): when the note names the same register and nothing has been emitted since, the `mov eax, [r15 + gpr]` is left out. The position is the whole safety argument: an interpreter call, the counted copy's budget test between instructions, or any other code in between moves it and the load is emitted as before. `keep` is called only where every path through the instruction reaches the store (no label bound after the value is made); loads and stores of memory do not call it (their slow path joins after the store). Nothing about exceptions, CR or XER changes: the stores to the `Cpu` are all still made, only a reload of a value already in hand is dropped. A real register allocator (guest registers held in host registers across a block, written back at exits) was not attempted: every exit, slow path and interpreter call would need the write-back.

Checked: `jit::tests::a_register_carried_from_one_instruction_to_the_next_is_the_stored_value` (3,000 blocks of integer instructions on three registers, whole and in slices of every length, against the interpreter; it fails when `eax` ignores which register was kept), the 20,000 random blocks, and `jitcheck` on a G4 starting Mac OS 9.2.2 from the CD: no difference in 6,000 M instructions.

Measured (`Q2_BENCH=1 cargo test --release -p ppc-g4 --test voodoo quake2_draws_through_the_voodoo4`, three runs each, the same machine, CPU rasteriser; start-up is the test's time less the rounds: Open Firmware and Mac OS 9.2.2 to the Finder, 8,250 M instructions; the rounds are 16 of 500 M instructions with Quake II's demo, which include the rasteriser's time):

| | Before (`d9ce857`) | After |
|---|---|---|
| Start-up to the Finder | 53.6, 50.8, 52.8 s (mean 52.4) | 51.7, 49.5, 49.9 s (mean 50.3) |
| 16 rounds of Quake II | 118.4, 118.8, 117.1 s (mean 118.1; 68 MIPS) | 119.1, 114.3, 110.6 s (mean 114.7; 70 MIPS) |

About 4% on start-up and 3% in the game by the means, with runs that overlap (the slowest run after is slower than every run before in the game): a small gain, not far outside the noise of this machine. How many loads were left out was not counted.

**Guest registers in host registers across a block (2026-12-09, later).** A block now keeps the guest registers it uses most in host registers, and this did not make the machine faster (see the figures below); the carried `eax` above stays.

- *Which.* `pins(words)` counts the references to each guest GPR and FPR in the block's instructions and gives the three most used GPRs (of those referred to at least twice) the hosts `r10`, `r11`, `r12`, and the six most used FPRs `xmm10` to `xmm15`. `r12` used to hold RAM's length; the two bounds checks compare with the context's copy instead (`CTX_RAM_LEN`). The counted copy of a block (the end of a slice) has none (`unpin`).
- *GPRs are lazy both ways.* A host register is loaded at the first read (`g`, `load`, `alu`; `gvalid`) and written back only when needed (`put` marks it in `gdirty`). `sync` writes the dirty ones to the `Cpu` before every instruction that is not `pure` (the integer arithmetic, logic, shifts, compares, the CR/XER/LR/CTR moves) or `plain_memory`, and at the block's end; so everything that can raise an exception, call the interpreter or the bus, or leave the block sees the `Cpu` complete.
- *Loads and stores* (`memory`: `lwz`/`lbz`/`lhz`/`lha`/`stw`/`stb`/`sth`, their update forms, `lwzx`/`lbzx`/`lhzx`/`stwx`) do not `sync`. Their inline path reads the address and the stored value from host registers and puts the loaded value and the updated base there (`put_from`). Their paths to the interpreter and to the bus first write back what was dirty when the instruction began (`flush`, which leaves `gdirty` alone: where the paths meet those registers are written once more, the same values), and end in `reload`, which brings every valid host register back from the `Cpu` (the calls are System V and keep none of them; the interpreter may have changed any). A store the bus declines goes on to the interpreter past the flush, because the call has already destroyed the host registers. A stored register is loaded into its host before the instruction's first branch, so that it is valid on every path.
- *FPRs are write-through.* The `Cpu` always has an FPR's value (the interpreter, `mtfsf` and the bus paths read it there); the host register is a copy that the arithmetic reads (`fop`) and every inline write updates (`fput`, and the inline `lfs`/`lfd`). Each FP instruction loads the hosts of the registers it reads or writes before its MSR[FP] test (`f`), so the copy is valid whichever path runs, and the interpreter and bus paths end in the same `reload`.
- *Exceptions.* Nothing compiled raises one: DSI, ISI, alignment, program and FP-unavailable all come from the interpreter call or end the block, and the `Cpu` is complete before both. CR, XER and FPSCR are not cached.

Checked: the JIT's tests (20,000 random integer blocks, the floating-point blocks, device loads and stores, the carried register) in release and with debug assertions, and `jitcheck` on a G4 starting Mac OS 9.2.2 from the CD after each of the three steps (GPRs; FPRs; loads and stores): no difference from the interpreter in 6,000 M instructions, registers and RAM.

Measured as above (the baseline run again on the same evening, the machine busier than for the table above):

| | `18e5c65` | GPR and FPR cache, flushed before every load and store | with loads and stores using it |
|---|---|---|---|
| Start-up to the Finder | 51.0, 53.0 s (mean 52.0) | 52.5, 52.1, 57.7 s (mean 54.1) | 52.0, 50.7, 47.4 s (mean 50.0) |
| 16 rounds of Quake II | 116.6, 119.1 s (mean 117.8) | 118.2, 118.1, 119.9 s (mean 118.7) | 120.5, 122.1, 108.1 s (mean 116.9) |

No measurable gain: the runs of one build spread further (108 to 122 s in the game, the last run taken when the machine was quieter) than the builds differ, so neither a small gain nor a small loss can be told from these figures. Why a large gain was not to be expected (reasoning, not measured): a guest register read from the `Cpu` just after it was written is a forwarded store on the host and costs little more than a register; the cache adds loads at first use, write-backs at each flush and up to nine reloads after every interpreter call; blocks are short (48 instructions at most, typically a handful between branches) and each starts with nothing in host registers. A gain would need registers to stay in host registers across linked blocks, which this does not attempt.

**Quake II on the G4, profiled (2026-12-08):** the links work (nearly every return to Rust was the end of the machine's device slice), compiled code is half of the processor's time, and the gain was in the machine's slice length, not here: [ppc-g4.md](ppc-g4.md), the last section.

**Not done yet** (`mftb`, scalar floating point and the common AltiVec have been done since, see the sections of 2026-12-04 below): `lmw`/`stmw`, host register allocation across instructions (done within a block 2026-12-09, no gain; across linked blocks not done), a link back to a successor whose block went stale (it returns to Rust each time).

### Code that keeps changing (2026-12-03, evening)

**The symptom.** In the desktop the G4 dropped to single-digit frame rates at the Mac OS 9.2.2 desktop and in Alpha Centauri: some frames took 130-230 ms of emulation instead of about 10. The drawing was not the cause (about 3 ms a frame). `MAC_TIMING=1` (the desktop's per-second log, see [desktop-app.md](desktop-app.md)) showed the JIT compiling 50,000-80,000 blocks a second during those stretches, against 1,000-4,000 normally. The cause was 40,000-60,000 stores a second that hit compiled words (`ICache::code_stores`), with almost no cache page evictions (`evictions`) and no code cache resets. Every store made its page's blocks stale, and each was compiled again when next reached. The guest writes new code over old, so the block starts change too: the 68k emulator's dynamic recompilation cache is the likely writer (not verified). Interpreting a block is cheap; compiling it at about 12 microseconds is not.

**The fix** (`jit/mod.rs`):
- *Warm-up*: a block start is interpreted `Cpu::jit_warm` times (4) before it is compiled, and again after its code changes (`Jit::warm`, one count per instruction cache entry). Code that runs only a few times between changes is never compiled. While interpreted, a start runs along its straight line, as its block would (`step_line`).
- *Cold pages*: each cache page keeps `PageHeat`. A page whose generation moved `HOT_LIMIT` (4) times in a row, each within `SETTLED` (2^24) instructions of the last compile on it, is interpreted for `COLD_BASE` (2^22) instructions, then twice as long each further time, up to 32 times. A page left unchanged for long enough is forgiven. **Superseded 2026-12-04:** pages no longer go cold; see "Stores into code kill only the blocks they overlap".
- Interpreted instructions are counted in `jit_stats()[5]`. Test: `code_that_keeps_changing_is_interpreted_not_compiled_again_and_again` (a loop storing over its own first word 20,000 times: fewer than 20 compiles, the interpreter's result). The random-block and self-modifying tests set `jit_warm` to 0 so that every block is compiled.

**Result**, in the same desktop start-up (a copy of a 9.2.2 test disk, the fast profile): the stretch that ran at 10-30 fps now runs at 52-63 fps, with the emulation taking 63-80% of the wall-clock time. The quiet desktop holds 60 fps at about 40%.

**Not verified**: what writes the code. The thresholds were chosen from this one workload and not tuned; it has not been measured in Alpha Centauri itself. The remaining compile cost could be cut by batching the protection changes.

### Links through a table (2026-12-03, night)

**Why.** In the stretch after the Mac OS 9.2.2 desktop appears the JIT still compiles 15,000-45,000 blocks a second (code that keeps changing, above). Each compile made its chunk writable and executable again, and so did each link patched into a `jmp`: on the development host a writable/executable flip pair costs about 5 µs on a 256 KB chunk (3.6 µs on a single 4 KB page, so smaller chunks would not help much).

**What changed** (`jit/emit.rs`, `jit/mod.rs`). A link no longer gets patched. Each link has an entry in `Jit::links`, and its code is `mov rax, [r14 + links]; mov rax, [rax + 8 * n]; test rax, rax; jz unlinked; jmp rax`, with `unlinked` storing `n + 1` in `Ctx::link` and leaving. Rust fills the entry with the successor's address when it next enters that successor, as it patched the `jmp` before. `emit::block` is given the table's length as the block's first link number and returns how many links it made. The table is emptied with the code cache, which also starts over if the table would pass `LINK_LIMIT` (2^24 entries; 64 MB of code holds far fewer links). The code memory stays writable or executable, never both, and is now written only when a block is added. `native.rs` has the same two uses of `unsafe`; only the `SAFETY` reasoning of `enter` changed (a link jumps to an address Rust put in the table, always a block's).

**Measured** (the desktop on a copy of the G4 test disk, 107 s from power-on, `MAC_MIPS=100`, one run each; "heavy" is the seconds with 5,000 or more compiles, 39 before and 38 after):

| Heavy stretch, per second | Patched links | Link table |
|---|---|---|
| Protection changes (`jit_stats()[6]`) | 55,756 | 33,332 (-40%) |
| Blocks compiled / links made | 15,933 / 11,922 | 16,641 / 13,675 |
| Emulation per frame | 14.26 ms | 13.04 ms (-9%) |
| Frame rate (seconds under 55 fps) | 54.8 fps (15) | 57.2 fps (11) |
| Slowest second | 38 fps | 41 fps |

Over the whole run the protection changes went from 2.39 million to 1.38 million. Steady compiled speed is unchanged: 3,000 M instructions of the Mac OS 9.2.2 CD start-up after the first 1,000 M, three runs each, 276-294 MIPS with the table against 285-289 with patched links (an indirect jump through the table in place of a direct one).

**Checked.** Compiled and interpreted machines identical for 3,000 M instructions on the G4 (from the Mac OS 9.2.2 CD) and the G3 (`jitcheck`); the random-block, self-modifying and changing-code tests pass.

**Not done** (links). The two protection changes of each compile remain (about 5 µs of roughly 12 a block). Removing them needs memory that is writable and executable at once, which means `unsafe` allocation: left as an open design decision. Not measured in Alpha Centauri.

### Per-page validity, and what the counters show (2026-12-04)

**Counters.** `Cpu::jit_counts()` gives (group, name, count) rows, and the desktop's `MAC_TIMING` log prints each second's changes, one line a group:
- `exit`: why a run of compiled code returned to Rust. Every way out of a block stores its reason in `Ctx::why` (an unlinked link sets `Ctx::link`): `slice` (the caller's instruction budget ran out), `decrementer` (the budget was cut short for the decrementer interrupt), `translation` (the block's stamp is not the epoch), `page-changed` (its page's generation moved), `unlinked` (a link taken for the first time), `indirect-miss` (a `bclr`/`bcctr` target not in the table), `interpreter` (an instruction the interpreter ran ended the block). (Since 2026-12-04 `page-changed` is named `code-changed` and also counts a block a store killed, entered through the indirect branch table.)
- `stop`: why such an instruction ended its block: `exception`, `code-changed`, `msr-or-translation`, `branch`.
- `step`: instructions Rust interpreted outside blocks: `interrupt`, `not-cached`, `uncompilable` (a block of none: it starts with an instruction that reads or writes the time base or decrementer), `short-budget` (the block is longer than the budget left, so one instruction is stepped), `warm-up`, `cold-page`. (Since 2026-12-04 `cold-page` is `cold-block`: a start waiting longer than the plain warm-up because its code or its page keeps changing.)
- `interp`: instructions the interpreter ran inside blocks, by kind (`jit::kind`): `memory-slow-path` (an inline load or store that could not be done inline), `fp-arithmetic`, `fp-load-store`, `altivec`, `lmw-stmw-string`, `indexed-load-store` (update, indexed and byte-reversed forms not inline), `mfspr-mtspr`, `msr` (`mfmsr`, `mtmsr`), `segment-tlb` (segment registers, `tlbie`), `mul-div-shift` (divide, multiply high, `addze` and its kin, `sraw`), `cr-logic`, `cache-hint-sync` (`dcbt`, `dcbf`, `icbi`, `sync`, `isync` and the like), `dcbz`, `lwarx-stwcx`, `system` (`sc`, `rfi`, traps), `other`. (The first version, whose figures are in the tables just below, had `spr-msr` for the three register kinds together and `cache-sync` for the last three.)
- `map` (from 2026-12-04, evening): writes that can change the translation, counted with or without the JIT: `sr-same`/`sr-changed`, `ibat-…`, `dbat-…`, `sdr1-…` (a write of the value the register already has, or of another), `tlbie`, `tlbia`, `page-evicted` (an instruction cache page given to other memory).
- `slow` (from 2026-12-05): why an integer load or store compiled inline went to the interpreter (the `memory-slow-path` and `indexed-load-store` instructions; `Cpu::slow_reason` looks the address up again as the inline code did): `page-crossing`, `translation-miss` (the page is not in the translation cache), `device` (not RAM: a device's registers, the frame buffer), `rom`, `code-words` (a store over words the instruction cache holds), `other`.

**Per-page validity.** The epoch a block's stamp is compared with now moves only with the translation (`Cpu::code_epoch`). Changed code is caught by the block itself: its first instructions compare its instruction cache page's generation (`ICache::gens`, through `Ctx::gens`) with the generation it was compiled at. A store into compiled code therefore makes only that page's blocks return to Rust; before, it moved the epoch and every block returned once to be validated again. `ICache::declare` no longer starts the generations again from zero (a block compiled before could have looked current). Test: `changed_code_makes_only_its_own_pages_blocks_stale` (a loop calls a routine on each of 64 pages and stores over it, 192 changes: no block is validated again; with the old global epoch the same test counts 507).

**Measured** (the desktop on a copy of the G4 test disk, 107 s from power-on, `MAC_MIPS=100`; the seconds with 5,000 or more compiles; one run before, two after):

| Heavy stretch | Global epoch | Per-page (two runs) |
|---|---|---|
| Emulation per frame | 13.04 ms | 13.50, 13.39 ms |
| Frame rate | 57.2 fps | 56.7, 56.5 fps |
| Runs of compiled code entered a second | 2.40 M | 2.05 M, 2.06 M |

No gain in frame time beyond the noise between runs: the counters show that changed code was never the main reason blocks went back to Rust. Per second in that stretch (two runs):

| Counter | Per second |
|---|---|
| `exit translation` | 1,043,000 and 1,057,000 |
| `exit slice` | 702,000 and 693,000 |
| `exit indirect-miss` | 134,000 and 140,000 |
| `exit interpreter` | 120,000 |
| `exit unlinked` | 55,000 and 46,000 |
| `exit page-changed` | 249 and 301 |
| `step cold-page` | 6.2 M and 7.0 M instructions |
| `step short-budget` | 3.2 M |
| `interp cache-sync` | 5.2 M and 4.2 M |
| `interp spr-msr` | 3.2 M and 2.7 M |
| `interp altivec` | 2.5 M and 2.0 M |
| `interp memory-slow-path` | 0.86 M and 0.83 M |

What they say:
- *The translation epoch is the storm.* About a million runs a second end because a block's stamp is stale, against a few hundred for changed code. The epoch moves in `forget_code_pages`, which `flush_tlb` calls for every `mtsr`, `mtsrin`, BAT or SDR1 write and every `tlbie`, whether or not the value changes, and which an instruction cache eviction also calls. Which of these the Mac OS does so often was not measured. `flush_tlb` also empties the data translation cache each time, which is where much of `memory-slow-path` would come from.
- *`short-budget`*: when the budget left is shorter than the next block, Rust steps one instruction at a time to the end of the slice: 3.2 M single steps a second, about four for each of the 700,000 slices (`Sawtooth::run` gives 125 instructions at 100 MIPS).
- *In a quiet stretch* (two sampled seconds about 24 s in, 250 ms of emulation each): about 800,000 `slice` exits and 500,000 `unlinked` a second, 1.5 M `uncompilable` steps and 1.45 M `short-budget` steps, with `mul-div-shift` 1.9 M and `cache-sync` 1.5 M interpreted in blocks. This looks like a loop that polls the time base: its `mftb` starts a block of none (`uncompilable`), so the link that leads to it is taken half a million times a second and can never be filled. `mftb` inside blocks (already listed as not done) would remove both.
- *During start-up*, one second ran 28 M `cache-sync`, 14 M `spr-msr` and 14 M `altivec` instructions through the interpreter (a memory clear or copy loop: `dcbz`/`dcbt`, a VRSAVE or similar SPR, vector loads and stores).

**Not done, by what the counters suggest:** not moving the epoch (or emptying the translation cache) when a segment register or BAT is written with the value it already has, and finding which write is so frequent; running a partial block to the end of the budget instead of single-stepping; `dcbt`/`dcbtst` as nothing and `dcbz`, plain `mfspr`/`mtspr` (SPRGs, VRSAVE) inline; divide and multiply-high inline. **Not measured:** Alpha Centauri (a `MAC_TIMING` log from the game will show its own mix). With the `jit` feature off, `cargo clippy -p ppc-core --no-default-features` already failed before this change on two unused fields (`jit`, `jit_warm`); not fixed here.

### Mapping writes, the end of a slice, and more instructions inline (2026-12-04, evening)

Three changes prompted by the counters above.

**1. Translation writes forget only what they change** (`Cpu::mapping_written`, `bat_written`, `forget_segments`). Until now every `mtsr`, `mtsrin`, BAT or SDR1 write emptied the whole translation cache and moved the JIT's epoch.
- A write of the value the register already has forgets nothing. (A changed page table entry is not seen until its `tlbie`, as on the processor.)
- A segment register forgets its own segment: the translation cache entries of its pages (all three tables), the remembered places of its pages of code, and that segment's epoch. `Cpu::code_epoch` is now one count a segment, and a block compares its stamp with its own segment's (read straight from the `Cpu`).
- A data BAT forgets the load and store entries of the segment its block lies in (a BAT block is at most 256 MB, so one segment), and nothing about code. An instruction BAT forgets that segment's fetch entries, places of code and epoch. A BAT that is and stays invalid forgets nothing.
- SDR1, `tlbie`/`tlbia` and an instruction cache eviction still forget everything.
- The MSR's IR, DR and PR bits never emptied anything: they are part of each translation cache tag and of a block's mode.
- Test: `mapping_writes_forget_only_what_they_change`.

**2. The end of a slice.** When the next block is longer than the budget left (the caller's slice, or the instructions before the decrementer falls due), Rust now interprets that remainder in one go. Before, it stepped one instruction and went round the whole loop again, which also compiled blocks that start in the middle of others. Timing is unchanged and exact: the same instructions run, `Cpu::run(n)` still runs exactly `n`. The two alternatives were not taken: letting a block overshoot would make `run` inexact against the interpreter (`jitcheck` compares at slice ends), and a budget test before every instruction of every block costs the common case. (Since 2026-12-08, night, the remainder runs compiled, in a second copy of the block that does have the test before every instruction and is entered only when the budget is short: "The end of a slice, compiled" below.)

**3. Inline** (`emit.rs`, `generic`, `time_base`, `dcbz`, `plain_spr`):
- `mftb`/`mftbu`. A run moves the time base only when it ends, so the block adds the instructions the run has completed: with `m` the instruction's number in the run (the budget less `rbp`, adjusted for its place in the block), it reads `tb + (tb_phase + m) / tb_div`. `mftb` no longer ends a block (`step_only` keeps `mfspr`/`mtspr` of the decrementer and the time base). Test: `the_time_base_read_in_a_block_is_the_interpreters` (two linked blocks, divider 3, a carry into the upper half, 7 instructions a slice).
- `dcbt`, `dcbtst`, `dcbf`, `dcbst`, `icbi`, `sync`, `eieio` and `isync` emit nothing (the interpreter does nothing for them either; `isync` still ends its block).
- `dcbz` zeroes its 32 bytes when the line is RAM the store translation cache has and the instruction cache does not hold; else the interpreter. Test: `dcbz_in_a_block_zeroes_the_line`.
- `mfspr`/`mtspr` of DSISR, DAR, SRR0, SRR1, SPRG0-3 (in blocks compiled for supervisor mode) and VRSAVE, and `mfmsr` (supervisor): plain loads and stores of the `Cpu`'s fields. LR, CTR and XER were inline already.
- The random-block test now draws these too, and compares the SPRGs, VRSAVE and HID0.

**Measured** (the desktop on a copy of the G4 test disk, 107 s from power-on, `MAC_MIPS=100`, two runs each; "heavy": seconds with 5,000 or more compiles; "quiet": seconds with under 500 compiles and 59 frames or more):

| | Before (`5ba2781`) | After |
|---|---|---|
| Heavy: emulation per frame | 13.50, 13.39 ms | 12.03, 12.05 ms (-10%) |
| Heavy: frame rate | 56.7, 56.5 fps | 59.4, 59.1 fps |
| Heavy: seconds under 55 fps | 9 and 11 of 39-40 | 3 and 3 of 34 |
| Quiet: emulation per frame | 5.01, 5.01 ms | 4.38, 4.68 ms (-7 to -13%) |
| Runs entered a second, heavy / quiet | 2.05 M / 1.78 M | 1.82 M / 0.95 M |

(The first of the two "after" runs was made before the BAT narrowing, which changed nothing measurable.) The counters, per second:

| Counter | Before | After |
|---|---|---|
| Quiet `exit unlinked` | 850,000 | 1,000 |
| Quiet `step uncompilable` | 1.67 M | 1,000 |
| Quiet `interp` cache hints | 3.4 M | 0 |
| Heavy `interp` cache hints and `dcbz` | 4.2-5.2 M | 2,000 (`dcbz` on pages that hold code) |
| Heavy `interp mfspr-mtspr` | 780,000 (after the split, before inlining) | 75,000-80,000 |
| Heavy `exit translation` | 1.05 M | 0.80 M |
| Heavy `step short-budget` | 3.2 M single steps | 3.7 M instructions in about 700,000 goes |

**The mapping writes, heavy stretch, per second** (the culprit asked for): `sr-changed` 10,300-10,900, `sr-same` 3,100-3,200, `ibat-changed` 2,500-2,650, `dbat-changed` the same, `ibat-same` and `dbat-same` 1,250-1,330 each, `tlbie` 1,450-1,570, `page-evicted` 200-230. That is about 1,300 switches a second, each rewriting eight segment registers and both sets of BATs, with about as many `tlbie`. About a fifth of the writes are of the value already there. Quiet: `sr-changed` 700-1,300, `tlbie` 400-450, BATs 175-330.

**What did not work.** The stale-stamp exits fell only from 1.05 M to 0.80 M a second: the changed segment registers and instruction BATs are those of the segment the running code is in. Tried and taken out again: giving a segment back the epoch it had when its segment register returns to an earlier value (as a processor's TLB entries, tagged with the VSID, are good again). It brought 795,000 down to 711,000 and no frame time, because each switch also changes the instruction BATs and is followed by a `tlbie`, both of which still moved the epoch.

**Not done, in the order the counters suggest:**
- An epoch for each (segment, `tlbie` class) that is restored when the segment register and the instruction BATs return to an earlier state, so blocks stay valid across the Mac OS's switches; and keeping the data translation cache across them likewise (`memory-slow-path` is still 0.9-1.3 M a second).
- `mtmsr` (most of `interp msr`, 1.7-2.3 M a second in the heavy stretch against 65,000 `msr-or-translation` stops, so nearly all write a value that changes nothing the block depends on).
- AltiVec loads, stores and the common operations (2-2.5 M), divide and multiply-high (1.4-1.5 M at the quiet desktop), the indexed and update load/store forms (1.3 M).
- A partial block still runs interpreted at the end of each slice (about five instructions of each 125; compiled since 2026-12-08, night); longer slices (run to the next device event) would remove most `slice` exits as well.

**Not measured:** Alpha Centauri.

### Floating point, `mtmsr`, and blocks that survive address-space switches (2026-12-04, night)

**What a `MAC_TIMING` log from inside Alpha Centauri showed** (`MAC_TIMING`, the Sawtooth at 100 MIPS with 700-880 ms of emulation a second): in the game 11-27 M scalar floating-point instructions a second through the interpreter (for example `fp-arithmetic` 10.8 M and `fp-load-store` 6.7 M); in the menus `altivec` 35.5 M and `msr` 35.7 M; `sr-changed` 13,000-38,000 and `ibat-changed` 3,000-9,000 a second with 260,000 to 2.5 M `translation` exits.

**1. Scalar floating point inline** (`emit.rs`: `fp_memory`, `fp_op`, `fprf`, `ram_address`). The interpreter (`fpu.rs`) computes on host doubles, rounds to nearest whatever FPSCR[RN] says, keeps FPRF/FPCC and raises no floating-point exception, so SSE2 gives the same bits for every result that is a number.
- Loads and stores: `lfs`, `lfd`, `stfs`, `stfd`, their update forms and all eight indexed forms, through the same translation cache and RAM test as the integer ones (a double is one 8-byte access, so it must lie in one page; the store test on the instruction cache's pages applies). A single is converted with `cvtss2sd`/`cvtsd2ss`, as the interpreter's casts are.
- Arithmetic: `fadd`, `fsub`, `fmul`, `fdiv` and their single forms (computed in double and rounded through single, as the interpreter does); `fmadd`, `fmsub`, `fnmadd`, `fnmsub` and their single forms with the host's FMA instructions (`vfmadd213sd`/`vfmsub213sd`, the negated ones by flipping the sign afterwards, as the interpreter negates the fused result; without FMA on the host they stay interpreted); `frsp`; `fmr`, `fneg`, `fabs`, `fnabs` as operations on the 64 bits; `fcmpu`/`fcmpo` (the interpreter treats them alike) into FPCC and the CR field; `fctiw`, `fctiwz`. FPRF is set from the result's bits by the same classes as `set_fprf`.
- To the interpreter, at run time: MSR[FP] clear (it raises the unavailable exception; the bit is tested before each floating-point instruction, since `mtmsr` can now change it inside a block); a result that is not a number (which of two NaN operands' payloads survives depends on how the compiler ordered the interpreter's operands); a conversion to integer whose host answer is 0x80000000 (out of range, or exactly that); `fctiw` when FPSCR[RN] is not nearest. At compile time: the record forms (Rc), `fres`, `frsqrte`, the FPSCR instructions, `stfiwx` (and `fsel` until 2026-12-08: see "Stores to devices from compiled code").

**2. `mtmsr` inline** (`emit.rs`, `mtmsr`), in blocks compiled for supervisor mode: the new value is formed as the interpreter forms it (`Cpu::msr_writable`); when it differs from the old one only in EE, FP, VEC, RI, FE0 or FE1, and does not set EE while the external line or the decrementer is pending, it is stored and the block goes on. Anything else (a change of IR, DR, PR, IP, LE, ILE, POW..., or an interrupt let in) is the interpreter's, which stops the block; Rust then takes the interrupt before the next instruction, as `step` does.

**3. Epochs by context and by `tlbie` class** (`epochs.rs`, `Cpu::tlbie`). `Cpu::code_epoch` is now `CodeEpochs`: one epoch for each segment and, within it, each of the 64 classes of pages a `tlbie` invalidates together (bits 12-17 of the address, the processor's TLB set). An epoch is a number never used before; a block's stamp is 0 until Rust finds it.
- A segment's *context* is its segment register and the instruction BATs that cover it. When a segment register or an instruction BAT is written with a new value, the segment's 64 epochs are put away under the old context and those put away under the new context come back (eight contexts a segment are kept, least recently used out; otherwise new epochs). So a switch to another address space and back leaves the blocks stamped before it current, as a processor's VSID-tagged TLB entries are.
- `tlbie` drops only its class: slot `class + 64k` of the three translation cache tables and of the table of code pages, the current fetch page if it is of the class, and the class's epoch in every segment and in everything put away. `tlbia` still drops everything (counted apart, `map tlbia`).
- SDR1, `tlbia`, an instruction cache eviction, `flush_tlb` from outside: every epoch replaced, nothing kept, and the contexts taken again from the registers (so whoever writes `sr` or `ibat` directly must call `flush_tlb`, as before).
- After four thousand million epochs they start again from 1 with a new `era`; the JIT zeroes its stamps when it sees the era move.
- Tests: `mapping_writes_forget_only_what_they_change` (extended: the epochs come back with the value, a `tlbie` takes exactly its class), `blocks_stay_valid_across_address_space_switches` (a hashed page table, two address spaces in segment 1, an instruction BAT switched in segment 2, then a page table entry changed and `tlbie`d: the interpreter's results, the expected sums, and fewer than 30 blocks found again in 200 switches; with the restoring disabled it counts 49).
- A limit seen while writing the test: code that differs between two spaces *at the same address* still returns to Rust at each call, because the indirect branch table and the table of recent blocks hold one block an address.

**Tests added for 1 and 2:** the random-block test draws all of these, with floating-point registers of every kind (any bits, ordinary values, zeros, infinities, the edges of the 32-bit integers), MSR[FP] on and off, FPSCR random, `mtmsr` values that stay inline, and an external interrupt pending now and then; it compares the FPSCR too. `floating_point_blocks_run_compiled_and_match_the_interpreter` (3,000 blocks on ordinary values, fewer than a fifth of the instructions interpreted). `mtmsr_in_a_block_matches_the_interpreter` (EE/FP toggled in a loop, with and without an interrupt arriving: fewer than 20 `mtmsr` interpreted).

**Measured** (the desktop on a copy of the G4 test disk, 107 s from power-on, `MAC_MIPS=100`; before: `b5773d5`, two runs; after: one run; start-up and the desktop, not the game):

| Per second | Before | After |
|---|---|---|
| Heavy: emulation per frame | 12.03, 12.05 ms | 11.35 ms |
| Heavy: `exit translation` | 795,000-802,000 | 353,000 |
| Heavy: `interp msr` | 1.7-2.3 M | 4,100 |
| Heavy: `interp fp-arithmetic` + `fp-load-store` | 370,000 | 5,600 |
| Heavy: runs entered | 1.82 M | 1.38 M |
| Quiet: `exit translation` | 120,000-130,000 | 4,400 |
| Quiet: `interp msr` | 0.7-1.4 M | 33 |
| Quiet: emulation per frame | 4.38, 4.68 ms | 4.59 ms |

**Not verified:** Alpha Centauri itself (the floating-point and `mtmsr` loads that the game's log shows are far larger there than in this start-up, so the gain should be too, but it was not run). **Not done:** AltiVec inline (2.3 M a second here, 35 M in the game's menus), the record forms of floating point, `fsel`/`fres`/`frsqrte`; the remaining 353,000 stale exits of the heavy stretch (the instruction cache evictions, about 230 a second, still replace every epoch; code at one address in two spaces); keeping the data translation cache across switches (`memory-slow-path` 0.9-1.3 M).
### Stores to devices from compiled code; `fsel` and a few more AltiVec operations (2026-12-08)

**What was expected and what was found.** Quake II through a Voodoo4 (`Q2_BENCH=1` on `ppc-g4`'s `tests/voodoo.rs`, [ppc-g4.md](ppc-g4.md)) had about 9 M `fp-load-store` and 7 M `altivec` instructions a round of 500 M handed to the interpreter, and the note from the day before read both as Glide's FIFO stores, `stfs` and `stvx`, not being compiled. They were compiled already (2026-12-04 and 2026-12-05), for RAM. The `stfs` went to the interpreter because the FIFO is a device: every inline store gave up at "not RAM". The `stvx` was not among the thirty most frequent: counted by instruction (a temporary histogram, removed), the 7 M were arithmetic, `vmsumshs` (2.2 M a round), `vsumsws` (0.8 M), `vpkswss`, `vsraw`, `vcmpbfp.`, `vrefp`, `vcmpeqfp`, `vsum2sws`, `vsldoi`, with 1.1 M `fsel` among the floating-point ones (a mixer by the look of it; whose was not traced).

**Stores outside RAM** (`emit.rs`: `device_store`; `Cpu::jit_device_store`; `native::store`). An inline store that finds its address is not all in RAM (after the page-crossing test and the translation cache lookup, which are unchanged) no longer calls the interpreter for the instruction. It calls a second function with the physical address, the size and the value, which does what `Cpu::store` does after its translation for such an address: `write8`, `write16` or `write32` on the bus, and for `stfd` two and for `stvx` four `write32`s in ascending order, as `fp_access` and the vector store make them. All the stores compiled inline take it: `stw`, `stb`, `sth`, their update and indexed forms, `stwbrx`/`sthbrx` (the value reversed first), `stfs` (converted with `cvtsd2ss`, as inline), `stfd`, their update and indexed forms, `stvx`/`stvxl`.
- *What stays the interpreter's*, so that exceptions and side effects are as before: a translation cache miss (the page tables are walked and a DSI raised there), an access across a page, MSR[FP] or MSR[VEC] clear (the unavailable exception), and any store that starts below the top of the memory the instruction cache was told of (`ICache::ram_top`): across the end of RAM, or on a bus whose `ram` is shorter than that memory. The function declines those and the interpreter runs the instruction, so cached code is dropped exactly where it was. Above that top `ICache::stored` does nothing, which is why the function need not call it.
- *Nothing else is skipped.* The bus cannot reach the processor, so after such a store the MSR, the translation and the compiled code are what they were: the tests the interpreter's call makes afterwards (stop the block?) have nothing to find. The program counter is not kept inside a block either way.
- *The update forms* keep the effective address in the entry's spare stack slot (its alignment padding) across the call and write rA after it; when the function declines, no register has changed and the interpreter computes the address again.
- *Counter:* `device stores` (stores handed to the bus this way; they are in no `interp` or `slow` count any more).
- *Loads from devices* were not done here (2.5 M a second through the interpreter at the idle Mac OS 9.2.2 desktop on 2026-12-05, a device polled in a loop); they were the same evening: the next section.

**`fsel`** (`fp_op`): c when a >= 0, else b (so b when a is not a number), with `ucomisd` against zero; a result that is not a number goes to the interpreter like the other A forms'.

**AltiVec** (`vector`):
- `vmsumshs` with `pmaddwd` and `paddd`, `vsumsws` and `vsum2sws` with 64-bit sums, `vpkswss` with `packssdw`: compiled for the case in which nothing saturates. A lane out of range (for `vmsumshs`: the one sum of two products that does not fit a word, which `pmaddwd` gives as 0x80000000, or an overflow adding c; for the sums: a result that does not fit a word; for the pack: a word that does not fit a halfword) sends the instruction to the interpreter, which saturates and sets VSCR[SAT].
- `vslw`, `vsrw`, `vsraw` with the host's AVX2 per-lane shifts (counts masked to five bits first); without AVX2 they stay interpreted.
- `vsldoi` as two byte shifts of the registers as numbers.
- `vcmpeqfp`, `vcmpgefp`, `vcmpgtfp` without the record bit, for plain lanes: a denormal or a lane that is not a number sends the instruction to the interpreter (it reads denormals as VSCR[NJ] says).
- Still interpreted, per round of the same run: about 1.7 M AltiVec instructions (among them `vcmpbfp.`, `vrefp`, `mtvscr`/`mfvscr`, `stvebx`, and the compiled ones' out-of-range cases; the rest was not counted by instruction again) and 0.17 M floating-point ones.

**Measured** (the Quake II demo on a Voodoo4, `compute` rasteriser, rounds 10 to 15, old and new test binaries run alternately twice each): 230-240 MIPS before; 248-266 with the device stores alone; 262-280 with `fsel` and the AltiVec operations as well (about 15 % in all). Per round: `fp-load-store` 9.2 M to under 0.1 M, `altivec` 6.9 M to 1.7 M, `fp-arithmetic` 2.3 M to 0.17 M, `indexed-load-store` 0.9 M to under 0.1 M, `device stores` 9.6 M. The card received the same writes, packets, triangles and swaps.

**Tests** (`jit/tests.rs`).
- `device_stores_from_compiled_code_are_the_interpreters`: 3,000 loops of random stores of every kind (and the element stores and `stfiwx`, which stay interpreted) at a device, at the end of RAM, across pages and in RAM, in real mode and through two BATs (one maps the device away from its effective address), with FP or VEC off now and then, and every fifth with the instruction cache told of twice the bus's RAM. The device logs each write (address, value, size); the logs, the processors and RAM must match compiled against interpreted. About 34,000 stores are handed to the bus in it.
- `fsel_and_the_saturating_sums_match_the_interpreter_at_their_edges`: zeros of both signs, values that all fit (which must not reach the interpreter), the overflowing product, sums and words one inside and one outside the range.
- The two random block tests have the new operations in their lists.
- Each new path was checked by planting a fault in it (a wrong word order, a missing check, a swapped operand, `ja` for `jae`...) and seeing a test fail; three faults the random tests missed are what the second test was written for. One inline test was removed because nothing could tell it from the function's own (`pa` against the end of RAM).
- `jitcheck`: compiled and interpreted identical, processor and RAM, for 3,000 M instructions on the G3, without a disc and from the Mac OS 9.2.2 CD. **Correction:** this line first claimed the G4 as well. Both crates' examples build to `target/release/examples/jitcheck.exe`, and the run meant for the G4 was the G3's program (its lines have no time on them; the G4's do). The G4 was checked for real with the next section's code, which contains this section's.

**Not verified.** A 3dfx card on the G3 (never run under the Mac OS there). The host without AVX2 or FMA (the feature tests choose the interpreter; not run on such a host). The desktop app.

### Loads from devices; `lmw`/`stmw`, the element stores and the rest of the hot AltiVec operations (2026-12-08, evening)

**Loads outside RAM** (`emit.rs`: `device_load`; `Cpu::jit_device_load`; `native::load`). The mirror of the stores above: an inline load that finds its address is not all in RAM (after the page-crossing test and the translation cache lookup for a load) calls a function that asks the bus, `read8`, `read16` or `read32`, and for `lfd` two and for `lvx` four `read32`s in ascending order, as `Cpu::load`, `fp_access` and the vector load make them. All the loads compiled inline take it: `lwz`, `lbz`, `lhz`, `lha`, their update and indexed forms, `lwbrx`/`lhbrx` (reversed afterwards), `lhax`/`lhaux`, `lfs` (converted with `cvtss2sd`), `lfd`, their update and indexed forms, `lvx`/`lvxl`.
- *Nothing is declined.* A load changes nothing the processor keeps (no cached code to drop), so unlike a store it needs no test against declared memory: a load across the end of RAM, or of read-only memory, is the bus's as it was the interpreter's. A translation cache miss, a page crossing and MSR[FP] or MSR[VEC] clear stay the interpreter's.
- The value comes back in `rax`, and for `lvx` its first eight bytes in `rdx` (a `#[repr(C)]` pair of integers, which the System V ABI returns in those two registers). The update forms keep their address in the spare stack slot, as the stores do.
- *Counter:* `device loads`.

**`lmw` and `stmw`** (`multiple`): the registers from or to consecutive words inline, when the address is a multiple of 4 and all the words lie in one page of RAM the translation cache has (for `stmw`, none of them a cached instruction: `store_check` over every word). Otherwise the interpreter, which goes word by word and raises the alignment exception or a DSI part way. They were the largest group still interpreted in Quake II (0.84 M a round), though no AltiVec.

**AltiVec** (`vector`, `vector_memory`):
- `vcmpbfp` (a > b in the first bit of each word, a < -b in the second), for plain lanes like the other floating compares.
- The record forms of every compiled compare: CR6 is 8 when all elements are true, 2 when none is (`pmovmskb` of the result); for `vcmpbfp.` 2 when every element is within the bounds, else 0.
- `vrefp` and `vrsqrtefp` as the interpreter computes them, exactly (`divps` of 1.0, after `sqrtps`), not with the host's estimates; a lane of the operand or the result that is a denormal or not a number sends the instruction to the interpreter.
- `mfvscr`, `mtvscr` (NJ and SAT from the last word).
- `stvebx`, `stvehx`, `stvewx`: the element the address selects (offset o of the 16 is the host integer at 16 - size - o of the register), to RAM or, like the other stores, to the bus.
- *Saturating operations:* none was added. After the previous section's, the ones left in this workload are a few hundred a round (`vpkswss`'s out-of-range cases); `vcfux` (0.1 M a round) and the others were left.
- Still interpreted in a round of Quake II: about 0.2 M AltiVec instructions (`vcfux`, `lvx` on a translation cache miss, the out-of-range cases), 0.17 M floating-point ones (`mtfsb0`, `mtfsf`, `mffs`), and 0.43 M integer loads and stores, nearly all translation cache misses. (`vcfux`, `vcfsx`, `mffs`, `mtfsf`, `mtfsb0` and `mtfsb1` are compiled since the next section.)

**Measured** (the same Quake II run, `compute`; the host was busier than in the morning and both binaries were slower by a tenth, so only the alternating pairs count: four of each). The 16 rounds of 500 M instructions together: 28.7-29.8 s before, 27.4-28.7 s after (about 4 %); rounds 10 to 15, median 2.04-2.23 s against 2.00-2.17 s. Per round `altivec` 1.7 M to 0.2 M, `lmw-stmw-string` 0.84 M to under 0.1 M. `device loads` stays under 0.1 M a round in the demo: the game does not read the card. The rest of the test (the start-up to the demo, and the replay from the saved state) took about 41 s before and 30 s after; that was not broken down, but the start-up is where a device is polled. The card saw the same writes, packets, triangles and swaps on `cpu`, `compute` and `render`.

**Tests** (`jit/tests.rs`).
- `device_loads_and_stores_from_compiled_code_are_the_interpreters` (the store test, extended): the device now answers every read with a value made from the address, the size and the number of accesses before it, and logs reads with writes, so a read out of order or of the wrong size changes what follows. About 19,000 loads and 15,000 stores go to the bus in it.
- `vcmpbfp_and_vrefp_match_the_interpreter_at_their_edges`: a equal to a bound, all elements within the bounds (CR6), zeros, infinities, a reciprocal that is a denormal, elements that are not numbers, with VSCR[NJ] set and clear.
- `lmw_and_stmw_match_the_interpreter_at_their_edges`: across a page's end, across the end of RAM, unaligned, and a `stmw` over the instructions that follow it (they must be the ones that run).
- The random tests' lists have the new operations.
- A fault planted in each new path (31 of them) was caught in the end. Four were not by the random tests (`vcmpbfp` at an equal bound, CR6 for all within bounds, `stmw`'s test for cached instructions, the size of the multiple-word access), which is what the two directed tests are for; three of them still were not with those tests as first written, because **the directed tests ended their runs in the middle of a block**, which then is not entered at all (`step short-budget`), so the test compared the interpreter with itself. They now end each stretch with a branch to the next word and assert that compiled blocks were entered; the previous section's `fsel` test had the same flaw in its first half and was corrected.
- `jitcheck`: identical, processor and RAM, for 3,000 M instructions on the G4 from the Mac OS 9.2.2 CD (its own program this time, see the correction above) and on the G3 without a disc.

**Not verified.** A host without AVX2 or FMA. The desktop app. What exactly the 11 s outside the demo are made of.

### The end of a slice, compiled; `vcfux`/`vcfsx` and the FPSCR instructions (2026-12-08, night)

**The end of a slice** (`emit.rs`, the block's prologue and its `no_budget` copy; `mod.rs`, `run_jit`). Until now a block was entered only when the budget (the instructions left in the `run` call, or before the decrementer falls due) covered all of it, and Rust interpreted the remainder: 4.7 M instructions in a round of Quake II (500 M), in about a million goes. Now a block is entered with any budget of one or more:
- The prologue checks the stamp and the generation as before, then compares the budget with the block's length. When it covers the block, the block runs as it did.
- When it does not, the block's **counted copy** runs: the same instructions emitted a second time, each preceded by a comparison of the budget (taken as `rbp - len`, so instruction `k` stops when it is `k - len`) that, when the budget ends there, stores the instruction's address in the PC, zeroes the budget and leaves with `budget` as the reason. The last instruction needs no test and is not emitted: a budget that reached it would have covered the block. The copy shares the block's slow paths, exits and links; an instruction that leaves early (a fault, a taken branch, the interpreter's "stop here") adjusts the budget exactly as in the first copy, because both keep `rbp` at budget minus length.
- Rust steps only when the budget is zero where a block would start (`step short-budget`, now a few thousand a round) and for the reasons it stepped before (`interrupt`, `not-cached`, `uncompilable`).
- Timing is exact as before: `Cpu::run(n)` runs exactly `n` instructions, and the decrementer interrupt is taken at the same instruction.
- *Cost:* compiled code is roughly twice the size (the second copy has every instruction but the last). The code cache's use was not measured for this.

**Instructions.**
- `vcfux`, `vcfsx` (`vector`): `cvtdq2ps` and a multiplication by 2^-UIMM. `vcfux` goes to the interpreter when any word has its top bit set (the host's conversion is signed). Both round to nearest as the interpreter does.
- `mffs`, `mtfsf`, `mtfsb0`, `mtfsb1` (`fp_op`), the forms without Rc: `mffs` puts the FPSCR in the low word of the register under the interpreter's 0xFFF8_0000 high word; `mtfsf` replaces the fields FM selects with the low word of frB; `mtfsb0`/`mtfsb1` clear or set one bit. As in the interpreter the FPSCR is a plain word: no summary bits are recomputed, and the rounding mode is read from it by the operations that honour it. The record forms and `mtfsfi`, `mcrfs` stay interpreted.

**Host register allocation was not done.** The request named it. Every emitter reads and writes guest registers in `Cpu` (`[r15 + offset]`), and every slow path, call into the interpreter, fault and link assumes they are there. Keeping guest registers in host registers across instructions needs liveness per block and a flush before each of those ways out (most of the emitter), with the random tests as they are unable to tell a missing flush from a correct one unless the path is taken. It is a rewrite of `emit.rs`, not a step of this size, and was left for a branch of its own. What would bound its gain: in the Quake II profile compiled code is about half of the processor's time, and the registers' loads and stores should hit the host's first-level cache (an expectation, not a measurement).

**Measured** (the Quake II run on the Voodoo4, `compute`, `Q2_BENCH=1`; three alternating pairs of the previous and the new test binary):
- Per round of 500 M: instructions Rust stepped 4,709,000 to 8,000; interpreted `altivec` 204,000 to 106,000; `fp-arithmetic` 169,000 to under 100,000.
- **The demo's rounds are not measurably faster**: rounds 10 to 15, median 1.75-1.87 s before and 1.77-1.81 s after; the 16 rounds together 24.0-25.0 s against 24.4-25.1 s. One instruction in a hundred was stepped; removing that is inside the host's drift.
- The whole test (start-up to the demo, the rounds, the replay from the saved state): 59-60 s before, 52.2-52.6 s after, in all three pairs. That is outside the rounds, where slices are presumably shorter (the devices are brought up to date every 10 cycles during a PMU handshake, against 80); it was not broken down further.
- The card's counts are those of the previous build, on `cpu`, `compute` and `render`, round by round (1,565,650 triangles and 708 swaps by the last).

**Tests** (`jit/tests.rs`).
- `a_slice_that_ends_inside_a_block_runs_the_blocks_start_compiled`: a loop of 12 instructions run in slices of 1 to 13 instructions, 650 slices, with and without decrementer interrupts, against the interpreter after every slice (registers, memory); it asserts that the instructions Rust stepped are no more than one per slice plus the interrupts and that the rest ran in blocks.
- 778 (`vcfux`) and 842 (`vcfsx`) are in the random tests' lists; the FPSCR instructions were there already (as interpreted ones).
- Planted faults caught: the counted copy's comparison off by one, its budget left non-zero, its PC one instruction late; `vcfux` without the top-bit test, the scale's exponent; `mffs`'s high word, `mtfsf`'s mask, `mtfsb0`'s bit. The same fault in `mtfsb1` was not planted (the script's pattern did not match after formatting); the two share their code but for the `or`/`and`.
- `jitcheck`: identical, processor and RAM, for 3,000 M instructions on the G4 from the Mac OS 9.2.2 CD and on the G3 without a disc (each confirmed to be its own crate's program).

**Not verified.** The size of the code cache after the change, on a workload that fills it. A host without AVX2 or FMA. The desktop app's frame rate. Why `fp-load-store` showed a 100,000 line in the new run's counters that the old run did not print (the counter's threshold for printing is 100,000; both may be about there).

### Mac OS X under Warcraft III: where the time goes; segment writes and cache hints (2026-12-14)

**The benchmark.** A Sawtooth G4 save state of Mac OS X 10.2 in Warcraft III (512 MB, the Radeon 7500 drawing on the host GPU, the game's CD and both hard disks attached, copies of all of them), run by `ppc-g4`'s `of_prompt` example: 300 M instructions of warm-up, then 3,000 M timed (`ACT="w:300;jit;w:3000;jit"`, `MIPS=300`). The runs are deterministic (the JIT's counts are the same each time) and CPU-bound (wall time equals the main thread's CPU time).

**Baseline** (about 280 guest MIPS): exits per 3,000 M: end of slice 1.10 M, decrementer 19.6 k, translation 765 k, unlinked 197 k, indirect miss 227 k, to the interpreter 633 k. Instructions interpreted: 9.04 M memory accesses on the slow path (all translation-cache misses), 11.9 M `dcbst`/`dcbf`/`icbi`, 3.0 M `lwarx`/`stwcx.`, about 850 k segment-register and TLB instructions, AltiVec about 170 k. 10.4 M page-table walks. Mac OS X writes every segment register at each kernel entry and exit: 370 k writes changed a value, 127 k wrote the same one. Host time on the main thread (sampled): compiled code 53%; the Radeon's device work about 20% (its draw path 6%, heap allocation and freeing about 7%, `gpu_target` 3%); `Cpu::mapping_written` 4.6%; the interpreter's fallbacks 4-10%; `VirtualProtect` 2% (two calls per new block, about 24 k blocks); `Cpu::run` 2%. Within compiled code about 12% of samples land at block entry; the guest's time is spread (game code 16%, ATI's driver 14%, libGLImage 9%), with no hot loop and AltiVec negligible.

**Kept, both exact** (each drops or keeps the same state as the interpreter):
- **Per-segment fill lists.** Each segment keeps the translation-cache entries made under it (`Cpu::tlb_fills`, up to 256) and its `code_tlb` slots (`Cpu::code_fills`, up to 64); a changed segment register clears those (`forget_segment`, `forget_code_places`) and falls back to the full scan once a list has overflowed. `mapping_written` fell from 4.6% of samples to 0.04%. The walks are unchanged.
- **`dcbst`, `dcbf` and `icbi` compiled** (`emit.rs`, `cache_touch`): with data translation off, or the page in the load table, they do nothing; otherwise they call the interpreter as before, whose only effect is a translation fault taken as for a load. Interpreted from 11.9 M to 75 k. The inline translation sequence is now one function (`translated()`), shared by loads, stores, `dcbz` and these.

**Tried and taken out:**
- A TLB tagged with the segment's context (the context in the tag and mixed into the index, 4,096 entries): walks from 10.45 M to 0.97 M, slow-path accesses from 9.04 M to 0.74 M, and no gain in time (10.58-11.20 s against 10.50-11.20 s): the extra load and compare in every inline access cost what the misses had.
- Saving a segment value's entries at a switch and restoring the new one's: 0.93 M walks, but `mapping_written` rose to 5-7.6% (Mac OS X's working sets are large) and the time was no better.

**Not done, and why:** AltiVec on host SIMD (not hot in this workload); a return-address stack for `blr` and registers kept across blocks (indirect misses and unlinked exits are each under about 1% of the time); a BAT fast path (132 BAT translations in the run; they hit the cache); `lwarx`/`stwcx.` compiled (the largest interpreted group left; since done, see "`lwarx` and `stwcx.` compiled" at the end); fewer `VirtualProtect` calls (about 2%). The largest cost outside compiled code is the Radeon's draw path in `mac-devices` (allocations per draw; since removed, [ppc-g4.md](ppc-g4.md), last section).

**Measured** (main-thread CPU seconds per 3,000 M, baseline and new binaries alternated): the agent's runs 10.42-10.91 s before, 10.09-10.30 s after; rerun afterwards, three pairs: 11.52, 11.22, 11.44 s before and 10.72, 10.86, 10.92 s after. About 4.5-5% faster: from about 280 to about 295 guest MIPS on this machine.

Checks: `jit::tests::segment_register_writes_drop_their_data_translations` (segment 1 switched among 40 VSIDs 600 times, with loads and stores between, JIT against interpreter every 11 instructions); the random-block JIT test; every `ppc-g4` and `ppc-g3` release suite with fixtures; `jitcheck` on the Mac OS 9.2.2 CD for 3,000 M instructions, no difference. New JIT counters: `tlb miss-empty`, `miss-other`, `bat`, `walk`; `Cpu::jit_blocks` and `of_prompt`'s `ACT` step `jitmap:FILE` write the compiled-block map for a profiler. (Build `jitcheck` with `-p ppc-g4` alone: `ppc-g3` has an example of the same name and the two overwrite each other's binary.)

## Pre-decoded dispatch (2026-12-02, night)

**What changed** (`ppc-core/src/decode.rs`). When a word enters the instruction cache, its operation is worked out once as a small number (`decode`, 70 operations: the common integer, compare, rotate, branch, D-form load/store, `lwzx`/`stwx`/`lbzx`/`lhzx`, `mtcrf`/`mfcr`, `mtspr`/`mfspr` of XER/LR/CTR and `mftb`), and the cache entry holds both: an entry is a `u64`, the operation above the word (`decode::entry`; 0 is still "not cached"), so the word and its operation come from the same host cache line. `Cpu::step` dispatches on that number with one flat `match` (`Cpu::execute_op`); anything not listed is `GENERIC` and goes through `Cpu::execute`, the full decoder, as before. Before, an X-form instruction went through the primary `match`, then `group31`'s, and for the arithmetic group a third in `arith`; opcode 31 is about 37% of the Mac OS 8.5 start-up (`mtspr` 9.3%, `mftb` 7.1%, `subfe` 4.9%, `addco`, `subfc`, `cmpw`), `bc` 13.4%, `rlwimi` 6.6%, `lhau` 6.3% (the 68k emulator fetching 68k opcodes), `b` 6.2%, `bclr` 5.6%. The decoding depends on the word alone (not the model or any state), which is what lets it be cached; words read from memory the cache does not cover are decoded at each fetch.

Smaller changes: `base(rA)` (rA or 0) is branchless (the register number varies from one instruction to the next and the branch predicted badly: 4.5% of the profile, most of it in `group31`, which evaluated it for every X-form instruction); `step` tests `ext_irq | dec_pending` before MSR[EE], one predictable test when nothing is pending instead of three.

**Accuracy.** Each handler copies `execute`'s code for its operation and calls the same helpers. The test `predecoded_instructions_match_execute` runs 200,000 random words of every pre-decoded operation (opcode 31 half the time, the SPR numbers and extended opcodes chosen among the decoded ones) on random register state, through `execute` and through `execute_op` from the same start, with addresses often inside RAM and one case in eight with data translation on and nothing mapped (so the DSI paths are compared too), and compares the result, every register, `next_pc`, the reservation and memory. A deliberately wrong `subfe` (carry in forced to 1) fails it at once. The strict Harte suite (68000, 317,500 vectors) and every G3 and G4 boot test pass.

**Profiles** (WSL build, `SIGPROF` sampling every 0.5 ms, addr2line). G3, Mac OS 8.5 CD start-up from 1.5 billion instructions, 3 billion sampled, share of the time:

| Where | Before | After |
|---|---|---|
| operation dispatch and execution (`execute` + `group31`/`group19`/`arith`/`load_store_imm`; after: `execute_op`) | 47% | 41% |
| of which the dispatch line itself and its jump (no source line) | 26% | 27% |
| `fetch` (cache entry load: 8.8%) | 8% | 17% |
| `step` (counters, interrupt test, `next_pc`, result) | 7% | 12% |
| `tick_time` | 3% | 3% |
| `translate_fault` (data translation cache) | 6% | 6% |
| `base()` | 4.5% | 1.6% |
| bus reads and writes | 5% | 5% |

The shares move because the whole got smaller; what is left is the indirect jump of the dispatch (one per instruction, poorly predicted: the 68k emulator's code is spread over half a megabyte), the load of the instruction's cache entry (a host cache miss for the same reason) and the per-instruction bookkeeping. The devices stay under 1% on the G3.

G4, Mac OS 9.2.2 CD start-up with the Rage 128 (`524C`), 1.5 billion instructions from 1.5 billion: two device costs the G3 does not have came out. `OpenPic::best` (5.4%) filtered all 64 sources at every device update; it now walks only the set bits of `level` (same winner: highest priority, ties to the lowest number). `Rage128::replace_firmware_edid` (4.4%; the search for Open Firmware's iMac EDID, ten times a guest second until the Mac OS driver enables interrupts) compared byte by byte across 8 MB; it now looks at aligned words, since an EDID header (`00 FF FF FF FF FF FF 00`) at any alignment puts a word of `FFFFFFFF` or `00FFFFFF` 0-3 bytes after its start (`the_edid_search_finds_blocks_at_any_alignment`), and checks those starts: 0.8%. After: `execute_op` 19%, `fetch` 16%, the run loop 13%, `step` 12%, `translate_fault` 8%, `G4Bus::advance` 4%, `collect_device_writes` 2%. The WSL harness ran 126 MIPS before these two and 139 after over the same stretch.

**Numbers** (Windows host, release; old and new binaries run alternately, since the host's speed drifts during the day by more than the gain, so compare within a row; the 122-131 machine and 161-167 processor-alone figures quoted from earlier sessions were measured on other days and are not a baseline for these):

| | Before (804a04c) | After |
|---|---|---|
| G3 machine, Mac OS 8.5 start-up (`BENCH=1500 BENCHSAME=1 MIPS=100 RAM_MB=64`), 5 pairs | 93.4-102.9, mean 99.2 | 110.9-114.7, mean 112.8 (+14%) |
| G3 machine, same start (state reloaded), 5 pairs | 104.2-113.1, mean 107.7 | 122.3-131.1, mean 125.3 (+16%) |
| G3 processor alone, 5 pairs | 122.8-131.6 | 133.1-149.8 |
| G4, 3 billion instructions of the Mac OS 9.2.2 CD start-up (`of_prompt`, `RAGE=524c NOWAIT=3000`), 2 pairs | 92.0, 93.5 (32.6 s, 32.1 s) | 102.7, 106.8 (29.2 s, 28.1 s) (+13%) |
| `--example bench` (synthetic, translation and cache on), 2 pairs | 190.9, 210.9 | 212.3, 215.2 |

Not done, in the order they look promising: folding `tick_time` and the interrupt test into a countdown to the next event (a few percent); a smaller cache entry (the `u64` doubled the footprint of the cached code; a separate `u8` array of operations would cost a second load); keeping the processor's hot registers out of memory across instructions (a translated block, i.e. a simple JIT), which is the only way past the dispatch jump.

**Translation without side effects** (same night): `Cpu::translate_peek(ea, kind, read32)` translates as the processor would now but changes nothing: no translation cache entry, no referenced/changed bit in the page table, no miss counted. The page-table walk is now `pte_search` (pure), shared with `page_lookup`, which then sets the bits. The desktop's memory inspector uses it for its Virtual view (see [desktop-app.md](desktop-app.md)).

## The instruction cache (2026-12-02, morning)

**The instruction cache was rebuilt on 2026-12-02; this replaces the description in "Phase 8, milestone 2" below** (the 32,768-entry cache of single instructions with page write generations and an epoch is gone; the API is the same). Its entries now also hold the pre-decoded operation (section above).

- **Structure** (`ICache` in `lib.rs`, `Cpu::fetch` / `fetch_slow` in `mmu.rs`): 8,192 whole pages of instruction words by default (`DEFAULT_CODE_PAGES`, 32 MB of guest code; 1,024 until 2026-12-04, see "A larger instruction cache"; 512 to 16,384 by `Cpu::set_code_memory_pages`), keyed by *physical* page, from the memory declared with `Cpu::set_code_memory`. A word of 0 means "not cached". The processor holds the page it is executing (`fetch_tag`, `fetch_base`): a fetch along a page is one compare and one load. A jump to another page looks in `code_tlb` (1,024 entries, effective page + mode bits -> place in the cache) before it translates.
- **Invalidation**: a store clears exactly the words it overwrites (`ICache::stored(pa, n)`), and `Cpu::invalidate_code` does the same for a device's range, so a page that mixes code and data keeps its code cached. A change of translation (`flush_tlb`) leaves the cache alone and only empties `code_tlb`; when the cache is full the oldest page is reused and `code_tlb` is emptied. `icache_stats()` counts a fetch as a miss only when the word had to be read from memory.
- **The G4 uses it too** (RAM only: what a read of the flash ROM returns depends on the chip's command state). Its DBDMA channels' and OHCI controllers' RAM writes are handed to `invalidate_code` after every chunk (`Sawtooth::collect_device_writes`; the channels' lists used to grow without ever being emptied on the G4).

**Profile** (Mac OS 8.5 CD start-up on the G3, 1.5 to 3.1 billion instructions, sampled program counters resolved with addr2line; a Linux build under WSL, since Windows sampling needs administrator rights). Share of the machine's time, after the change:

| Where | Share |
|---|---|
| `fetch` (of which the load of the instruction word, one line: 8.6%) | 18% |
| `execute`: primary opcode dispatch and the simple operations | 14% |
| the run loop itself, mostly the dispatch jump (no source line) | 14% |
| `step` (interrupt checks, counters) and `tick_time` | 11% |
| `translate_fault` (data translation cache) | 7% |
| `load_store_imm`, `group31`, `group19`, `arith` | 13% |
| memory reads and writes through the bus | 6% |
| `G3Bus::advance` (all devices) | under 1% |

What it says: the devices cost almost nothing (the earlier guess that a quarter of the time was outside the interpreter was wrong: "processor alone" in the benchmark is a different stretch of code with the devices frozen, not the same work without devices). No single stage dominates. The workload is the ROM's 68k emulator, whose dispatch jumps to another page every few instructions and touches code spread over half a megabyte, so the instruction word's load is a host cache miss and the dispatch jump is poorly predicted. A first version without `code_tlb` spent 10% re-translating on those page switches; reading memory directly instead of caching words was slower than the old cache.

**Numbers** (same host, old and new builds run alternately because the host's speed drifted by a quarter during the day: the 122-131 MIPS measured that morning was 95-103 for the same binary in the afternoon; compare only within a row):

| | Before | After |
|---|---|---|
| G3 machine, Mac OS 8.5 start-up (`BENCH=1500 MIPS=100 RAM_MB=64`), 4 pairs | 98.7-102.8, mean 100.3 | 100.5-104.9, mean 103.0 |
| G3 "processor alone", same runs | 126-138 | 125-143 |
| `--example bench`, translation and cache on | 181-195 | 191-224 |
| G4, 3 billion instructions of the Mac OS 9.2.2 CD start-up (`of_prompt`, `RAGE=524c NOWAIT=3000`) | 78-80 | 101-102 |

So the G3 gains about 3%, which is within the run-to-run spread, and the G4 about 29%. Nearly all of the G4's gain is not the cache (2-3% by itself) but `Sawtooth::run` updating the devices every 4 device cycles (`mips / 2` instructions, 16 to 256) instead of every 16 instructions, which at 100 MIPS was 0.3 device cycles.

Not done: pre-decoding instructions (one dispatch instead of the primary/extended opcode matches). The profile puts the two-level dispatch at roughly 15-20% in all, of which a pre-decode can remove only the second level; the dispatch jump's misprediction stays. Folding the per-instruction bookkeeping (`tick_time`, the interrupt checks) into a countdown is the other candidate, a few percent.

## The PowerPC 750 interpreter

PowerPC 750 / Beige Power Mac G3 (boots to the Open Firmware prompt and, since Era 5 below, Mac OS 8.5/9.0.4 from a CD image; `crates/ppc-core`, `crates/ppc-g3`; neither touches the 68k crates or mac-web; `mac-desktop` runs it as model `g3beige`): `ppc-core` is a machine-agnostic interpreter behind its own `Bus` trait (big-endian physical bytes, 16/32-bit defaults): GPR/FPR (raw f64 bits), CR/LR/CTR/XER/MSR, SRR0/1, DAR/DSISR, DEC, 64-bit time base (`tb_div` instructions per tick, default 16), SPRG0-3, HID0/1, L2CR, IBAT/DBAT 0-3, SDR1, 16 segment registers, PVR `0x00080202`, every other SPR stored in `spr_misc`. Instructions: all integer (add/sub/mul/div families with OE/Rc/CA, rotates, shifts, cntlzw, extsb/h, compares, CR logic, mtcrf/mcrxr), branches (b, bc, bclr, bcctr with CTR/CR conditions and LK), loads/stores (D and X forms, update forms, byte-reversed lwbrx/lhbrx/stwbrx/sthbrx, lmw/stmw, lswi/lswx/stswi/stswx, lwarx/stwcx., dcbz), system (sc, rfi, mfmsr/mtmsr, mfspr/mtspr, mftb, mtsr/mfsr/mtsrin/mfsrin, tw/twi, no-op cache/TLB/sync instructions), and the FPU (lfs/lfd/stfs/stfd with update and indexed forms, stfiwx, fadd/fsub/fmul/fdiv and the single versions, fmadd/fmsub/fnmadd/fnmsub, fsel, fres, frsqrte, frsp, fctiw/fctiwz, fcmpu/fcmpo, fabs/fneg/fnabs/fmr, mffs/mtfsf/mtfsfi/mtfsb0/1/mcrfs; FPSCR keeps RN and FPRF, the exception bits are stored not raised; the 750 has no fsqrt). Exceptions with SRR0/SRR1 and MSR[IP] vectors: reset 0x100, machine check 0x200, DSI 0x300, ISI 0x400, external 0x500, alignment 0x600, program 0x700 (illegal/privileged/trap flags), FP unavailable 0x800, decrementer 0x900, syscall 0xC00; interrupts need MSR[EE]; reset state is MSR[IP], PC `0xFFF0_0100`. MMU (`mmu.rs`): real mode when IR/DR are clear, BAT block translation (BL masks, Vs/Vp, PP) before the 32-bit hashed page table (segment T/Ks/Kp/N, primary and secondary hash, PTE R/C update, key and PP protection; page-crossing accesses go byte by byte); no TLB (every access walks), little-endian mode and direct-store segments are not implemented (the latter fault). Tests: `cargo test -p ppc-core` (27: ALU, carry/overflow, mul/div, rotates, compares, branches, byte-reversed and string accesses, SPRs, time base, sc/rfi, every vector, interrupts, BAT, page table, protection, FP).

## Phase 8, milestone 2 - the PowerPC instruction cache, and what the time goes to

*The cache* (`ppc-core`, `ICache`): 32,768 entries, direct-mapped by word address, each holding the instruction word fetched at an effective address together with the fetch mode (MSR[IR] and MSR[PR] in the tag's low bits), the cache epoch, and where the word came from: a RAM page and that page's write generation, or `ROM_PAGE`. A hit skips translation and the bus. A machine opts in with `Cpu::set_code_memory(ram_top, rom_base, rom_len)`; nothing is cached without it, so other users of `ppc-core` are unchanged. Invalidation: every processor store moves the generation of its RAM page on (only when the page holds cached code: odd generation = has code; `ICache::stored`, one array access per store); `Cpu::invalidate_code(pa, len)` does the same for writes the processor does not make; `flush_tlb` (segment registers, SDR1, BATs, `tlbie`/`tlbia`, state load) moves the epoch on; ROM entries stay. The cache is not saved: a restored or reset processor starts empty, and `BeigeG3::run` declares RAM and ROM again whenever the processor has none declared (`code_memory_set`). DMA: each `dbdma::Channel` lists the RAM it wrote (`wrote`: status write-backs, INPUT data, STORE_QUAD/LOAD_QUAD), `G3Bus::dma_maybe` is raised where channels run or take register writes, and `BeigeG3::run` hands the lists to `invalidate_code` after the instruction (one field test per instruction). Code that writes `bus.ram` directly between runs must call `cpu.invalidate_code` or `flush_icache` (no test writes code that way). `BeigeG3::icache` (default on; runner `NOICACHE=1`) switches it off. Not modelled: the real 750's 32 KB eight-way instruction cache and its non-coherence (a real 750 needs `icbi` after a store to code; this cache follows stores whether or not the guest issues `icbi`, which costs nothing and hides no bug that real hardware would show differently in practice).

*The codec buffer.* With nobody draining the sound (the runner, the headless tests) `Screamer::trim_pcm` moved two seconds of samples at every device update: 11-17% of the machine's time in the profile. It now cuts back only at four seconds; `drain`/`pending_frames` still hand over at most the newest two. The desktop drains every frame and was not affected.

*Numbers* (development host; `cargo run --release -p ppc-g3 --example g3 -- ROM` with `CD=Mac_OS_8.5.iso BENCH=1500 BENCHSAME=1 MIPS=100 RAM_MB=64`, which runs 200 million instructions of the Mac OS 8.5 CD start-up from one saved point twice, once as the machine and once as the processor alone; the host's figures vary by about 5% from run to run): before this milestone 94-104 million instructions a second for the machine; after, 112-117 with the cache and 92-96 with it switched off in the same build; the processor alone 123-133 with the cache and 83-92 without; the cache answers 98% of fetches. The Mac OS 9.2.2 hard-disk start-up (`HD=` a cleanly shut-down copy, `BENCH=3000 BENCHSAME=1`): machine 98 against 93.5 with the cache off (+5%), processor alone 187 against 143 (+31%). `cargo run --release -p ppc-core --example bench` (a loop shaped like the ROM's 68k emulator on a plain RAM bus): 125 -> 203 MIPS with translation on through a BAT, 147 -> 204 with it off.

**200 million instructions a second for the whole machine was not reached.** What is known about the rest: a sampling profile (`pprof` in a WSL build; Windows sampling needs administrator rights) attributes about 80% to the interpreter's inlined `step`/`fetch`/`execute` body, which it cannot split further; translation misses (64,000 per 200 million) and exceptions (58,000) are negligible; updating the devices four times less often changes nothing; the `mtspr`s (8.8% of instructions) are `mtlr`/`mtctr`/`mtxer`; the same loop as `BeigeG3::run` compiled in the runner is no faster. Next steps, in the order they look promising: pre-decoding into a dense operation index stored in the cache entry (one jump table instead of two levels of `match`), keeping hot registers out of memory across instructions (a translated block, i.e. a simple JIT), and a smaller entry (20 bytes now). Runner additions: `BENCH` prints the cache hit rate, translation misses and exceptions; `BENCHSAME=1`; `SPRHIST=skipM` (which SPRs `mtspr` writes, and `mtsr`/`tlbie`/`mtmsr` counts); `NOICACHE=1`. Tests: `ppc-core` `the_instruction_cache_follows_stores_and_device_writes`, `nothing_is_cached_without_declared_memory_and_translation_changes_flush`; every Mac OS test runs with the cache on.

## PowerPC 7400 (G4) core with AltiVec (Phase 9, milestone 1)

`ppc_core::CpuModel` (`Ppc750`, the default, and `Ppc7400`; `Cpu::with_model`, field `Cpu::model`) chooses what `PVR` reads (`0x0008_0202` / `0x000C_0209`; `CpuModel::pvr`) and whether the vector unit exists. On the 7400: `MSR[VEC]` (`msr::VEC`, `0x0200_0000`) can be set by `mtmsr`/`rfi` (`Cpu::msr_writable`; on the 750 the bit stays clear), an exception saves it in SRR1 and clears it, and a vector instruction with it clear takes the AltiVec unavailable exception (`vector::ALTIVEC_UNAVAILABLE` = `0x0F20`, `Exc::VecUnavailable`); the data stream hints (`dst`, `dstt`, `dstst`, `dststt`, `dss`, `dssall`) run regardless and do nothing. On the 750 opcode 4 and the vector loads stay illegal instructions. State: `vr: [u128; 32]` (element 0 in the most significant bytes, i.e. `to_be_bytes()` order), `vscr` (`vscr::NJ` set at power-on, `vscr::SAT` sticky; `mfvscr`/`mtvscr`), `vrsave` (SPR 256, `spr::VRSAVE`, readable and writable in user mode); all three are in the saved processor state, so the G3's save states moved to `G3BEIGE7` (older ones are refused). `ppc-core/src/altivec.rs` implements every opcode-4 instruction: VA form (`vmhaddshs`, `vmhraddshs`, `vmladduhm`, `vmsum*`, `vsel`, `vperm`, `vsldoi`, `vmaddfp`, `vnmsubfp`), the compares with `Rc` setting CR6 (all true `0b1000`, all false `0b0010`; `vcmpbfp.` sets `0b0010` when all are within bounds), and the VX form: modulo and saturating add/subtract, carries, max/min, averages, rotates and element shifts, `vsl`/`vsr` (0-7 bits, count from the last byte), `vslo`/`vsro` (octets, bits 121-124), logical, even/odd multiplies, `vsum4*`, `vsum2sws`, `vsumsws`, merges, splats (`vsplt*` index and `vspltis*` immediate in the vA field), packs incl. `vpkpx`, unpacks incl. `vupkhpx`/`vupklpx`, and the float operations; plus `lvx`, `lvxl`, `lvebx`, `lvehx`, `lvewx` (one element into its slot, the others kept), `lvsl`, `lvsr`, `stvx`, `stvxl`, `stvebx`, `stvehx`, `stvewx` under opcode 31 (addresses aligned down to the element size or to 16). Vector floating point: round to nearest, no exceptions, a NaN operand gives the first NaN in operand order quieted (`vmaddfp`: A, B, C), an invalid result is `0x7FC0_0000`; `vmaddfp`/`vnmsubfp` are fused (`f32::mul_add`); with `VSCR[NJ]` denormal inputs and results are zeros of the same sign; `vrefp`, `vrsqrtefp`, `vexptefp`, `vlogefp` return the exact value (within every accuracy bound the architecture allows; real chips give 12-bit estimates, so bit-exact comparisons with hardware will differ there); `vrfin` rounds half to even; `vcfux`/`vcfsx` divide by 2^UIMM, `vctuxs`/`vctsxs` multiply by it, truncate and saturate (a NaN gives 0 and sets SAT). Saturating integer instructions set `VSCR[SAT]`. Tests: `cargo test -p ppc-core` (`tests_altivec.rs`, 12 tests: model and VRSAVE, trapping and the 750's illegal instruction, MSR[VEC] through `mtmsr`/`sc`/`rfi`, element order through every load and store, the `lvsl` + `vperm` unaligned load, permute/select/octet shifts, saturation and SAT, multiplies/merges/splats/unpacks and the pixel pack round trip, CR6 recording, float rules incl. fused multiply-add, NaN order, rounding, conversions, NJ flushing and Java mode, and vector code run from the instruction cache after a store replaced it). The Beige G3 still runs a `Ppc750`; the Sawtooth G4 below runs a `Ppc7400`.

### AltiVec, the rest of the integer instructions, and stores beside code (2026-12-05)

**What a second log from Alpha Centauri showed** (after the previous section's changes: `fp-*`, `msr` and `translation` near zero, menus and movies at 450 MIPS; the game itself still at 100-250 MIPS): `altivec` 1.5-65 M a second through the interpreter, `mul-div-shift` 1.3-9 M, `cr-logic` 1-4.4 M, `indexed-load-store` up to 37.5 M during the intro video, `memory-slow-path` 1-4.2 M.

**1. AltiVec inline** (`emit.rs`: `vector`, `vector_memory`, `splat_word`, `or_awkward`), on a processor that has it, with MSR[VEC] tested before each instruction (clear: the interpreter raises the unavailable exception). A vector register is a `u128` whose most significant byte is element 0, so in the host's memory its 16 bytes are the elements in reverse order, and each halfword or word element is a host integer in a lane of its own. Element-wise operations are therefore the host's on the same lanes; the ones that order elements are written for the reversed order.
- `lvx`/`lvxl`, `stvx`/`stvxl`: the 16 bytes at the address rounded down to 16 (two 8-byte moves, each byte-swapped and the halves exchanged), RAM through the translation cache like any inline access. `lvsl`/`lvsr`: computed from the address. The data stream hints (`dst`, `dstst`, `dss`) emit nothing.
- `vand`, `vandc`, `vor`, `vxor`, `vnor`, `vsel`; `vperm` with `pshufb` (the host index is the control byte's low four bits complemented, bit 4 chooses the second source; needs SSSE3, else interpreted); `vspltb/h/w`, `vspltisb/h/w`; `vmrghb/h/w`, `vmrglb/h/w` (`punpckh`/`punpckl` with the sources exchanged); `vpkuhum`, `vpkuwum`; `vupkhsb`, `vupklsb`, `vupkhsh`, `vupklsh`; `vaddubm/uhm/uwm`, `vsububm/uhm/uwm`; `vavgub`, `vavguh`; `vmaxub`, `vminub`, `vmaxsh`, `vminsh`; `vcmpequb/h/w` and `vcmpgtsb/h/w` without the record bit; `vmladduhm`.
- `vaddfp`, `vsubfp`, and with the host's FMA `vmaddfp`, `vnmsubfp`, for the plain case only: when any lane of an operand or of the result is a denormal or not a number, the whole instruction goes to the interpreter, which has AltiVec's rules for those (VSCR[NJ] flushing, which NaN comes through).
- Left to the interpreter: everything that saturates (it sets VSCR[SAT]), `vpkpx`, the pixel unpacks, the `vmsum` family, the shifts and rotates, the unsigned greater-than and floating compares, the record forms, `lvebx`/`lvehx`/`lvewx` and the element stores. (Since 2026-12-08 `vmsumshs`, `vsumsws`, `vsum2sws`, `vpkswss`, the word shifts, `vsldoi` and the floating compares are compiled: "Stores to devices from compiled code" under "The JIT".)

**2. Integer.** `mulhw`, `mulhwu`, `divw`, `divwu` (a division by zero, or of 0x80000000 by -1, gives 0 and overflow, as `Cpu::arith`), `addze`, `addme`, `subfze`, `subfme`, all with their OE and record forms; `sraw`; the eight condition register logical operations; the indexed loads and stores that were not pre-decoded: `lwzux`, `lbzux`, `lhzux`, `lhax`, `lhaux`, `stwux`, `stbx`, `stbux`, `sthx`, `sthux`, `lwbrx`, `lhbrx`, `stwbrx`, `sthbrx`. (`slw`, `srw`, `srawi`, `cntlzw`, `extsb`, `extsh`, `lwzx`, `lbzx`, `lhzx`, `stwx` were inline already.)

**3. Why loads and stores left the fast path, and stores beside code.** The new `slow` counters, in the start-up benchmark, per second:

| Reason | Heavy stretch | Quiet stretch |
|---|---|---|
| store to a page that holds code | 585,000 | 4,700 |
| not RAM | 157,000 | 2.54 M |
| translation miss | 103,000 | 2,500 |
| page crossing | 600 | 5 |

- Page crossings and the size of the translation cache are not what costs: unaligned accesses within a page were always inline.
- *Stores to a page that holds code* were the heavy stretch's reason: the inline store gave up whenever the instruction cache held any word of the page, and the Mac OS keeps code and data on the same pages. `store_check` now looks at the words the store touches (`Ctx::words`): while they are 0 (not cached) the store is done inline, since the interpreter's store would have nothing to drop either. That took 585,000 down to 116,000 (`code-words`: stores that really are over cached instructions), and `memory-slow-path` from 841,000 to 381,000. Test: `stores_beside_code_are_inline_and_stores_over_it_are_not`.
- *Not RAM* at the quiet desktop is device registers (`device` 2.55 M, `rom` 3,000), half through `lwbrx`-style indexed loads and half plain: an idle loop polling a device. Those have to go through the bus. The frame buffer is a device too (the Rage 128's memory is not in `Bus::ram`), which is the likely reason for the game's and the video's counts; not measured.
- *Translation misses* (about 100,000 in the heavy stretch) follow the address-space switches, which drop the data entries of the switched segments.

**Tests.** The random-block test draws all of these: opcode 4 with the compiled operations, some that saturate or record, and anything; a 7400 three times in four; MSR[VEC] on and off; vector registers of any bits, small integers, ordinary singles, denormals, infinities and NaNs; divisors of 0 and -1 and shift counts around 32; the condition register operations. `altivec_blocks_run_compiled_and_match_the_interpreter` (3,000 blocks; fewer than a fifth of the instructions interpreted; with MSR[VEC] clear the unavailable exception both ways).

**Measured** (the desktop on a copy of the G4 test disk, 107 s from power-on, `MAC_MIPS=100`, one run each; before: `cd634c8`):

| Per second | Before | After |
|---|---|---|
| Heavy: emulation per frame | 11.35 ms | 11.31 ms |
| Heavy: `interp altivec` | 2.28 M | 2,300 |
| Heavy: `interp cr-logic` | 488,000 | 21,000 |
| Heavy: `interp indexed-load-store` | 284,000 | 2,800 |
| Heavy: `interp mul-div-shift` | 102,000 | 0 |
| Heavy: `interp memory-slow-path` | 888,000 | 381,000 |
| Quiet: emulation per frame | 4.59 ms | 4.26 ms |
| Quiet: `interp mul-div-shift` | 1.50 M | 0 |
| Quiet: `interp altivec` | 718,000 | 0 |
| Quiet: `interp indexed-load-store` | 1.29 M | 1.28 M (device registers) |

The heavy stretch's frame time did not move: what is left there is interpreting code that keeps changing (`step cold-page`, 7-8 M instructions a second) and compiling (15,000 blocks a second), not these instructions. The game's mix is different (tens of millions of these a second), so the gain there should be large, but it was not run.

**Not verified:** Alpha Centauri itself. **Not done:** the saturating AltiVec operations, `vmsum*`, vector shifts, the pixel packs; an inline path for the frame buffer (a second directly addressed region besides RAM) and a cheaper call for device registers; `lmw`/`stmw` (190,000 a second in the heavy stretch); the data translation cache across address-space switches.

### A larger instruction cache: evictions were the compile storm (2026-12-04)

**What a log from Alpha Centauri showed** (`MAC_TIMING_LOG`, 222 s, 174 of them in the game). The instruction fallbacks were gone (AltiVec 63,000 a second interpreted, floating-point loads and stores 71,000), but the rate still sat at 100 MIPS for 69 of the 174 seconds. The cost followed compiling: 1.4 ns of host time an instruction in seconds with under 2,000 compiles, 5.3 ns in seconds with 10,000 or more (71 seconds, 18,900 blocks and 6.9 M `step cold-page` instructions a second). The game compiled 1.79 M blocks in all, and the instruction cache gave up 22,175 pages: with 1,024 pages it turned over about 21 times. Compiles a second followed evictions a second (correlation 0.78; 4,200 compiles in seconds without evictions, 27,800 in seconds with 300 or more).

**Why an eviction costs so much.** A page given up loses its words and so every block compiled on it; when the page is wanted again it is fetched, warmed up and compiled again. Worse, an eviction moves the cache page's generation, and `page_is_cold` keeps its churn count by *cache* page: a place that keeps changing hands looks like code that keeps changing, and what lands there is interpreted (`step cold-page`). An eviction also renews every code epoch (`forget_code_pages`), so every block has to be found again.

**What changed.** `CODE_PAGES` is 8,192 (32 MB of guest code) instead of 1,024. The cache holds as many pages as the declared memory has, up to that (`ICache::declare`), so a small memory (the tests) makes a small cache: with the full size for every processor, the tests that clone a `Cpu` thousands of times copied 64 MB each time and the suite went from 90 s to over ten minutes. The JIT's block table and warm-up counts are sized by `CODE_PAGES` (zeroed allocations: the host commits what is used). At the full size the tables are about 100 MB of address space (words 64 MB, block table 32 MB, warm-up 8 MB). `CODE_LIMIT` (compiled code before the code cache is emptied) went from 64 MB to 256 MB with it; chunks are still taken as needed. `slot` stays `u16` (8,192 + 1 fits).

**Measured** (the desktop on a copy of the G4 test disk, 107 s from power-on, one run each; before: `fd0f06b`; start-up and the desktop, not the game):

| | Before | After |
|---|---|---|
| `MAC_MIPS=100`: pages evicted | 8,048 | 0 |
| `MAC_MIPS=100`: blocks compiled | 603,896 | 338,667 |
| `MAC_MIPS=100`: seconds with 5,000 or more compiles | 33 | 24 |
| `MAC_MIPS=100`: emulation a frame in those seconds | 11.31 ms | 9.61 ms |
| `MAC_MIPS=100`: emulation a second, whole run | 403 ms | 362 ms |
| Free rate: pages evicted | 8,918 | 0 |
| Free rate: blocks compiled | 641,362 | 349,492 |
| Free rate: instructions run | 32.4 G | 34.0 G |

Instructions interpreted on cold pages did not move (about 290 M in the run either way): at start-up the code really does keep changing (stores that hit compiled code, 390,000-660,000 in the run), which is the next thing to look at if the game still compiles heavily.

**Not verified:** Alpha Centauri itself (whether its evictions are zero at 8,192 pages; `map page-evicted` in the log says). **Not done:** keeping the churn count by memory page instead of cache page (it only matters when pages are evicted).

### The cache's size is set per machine (2026-12-04)

`Cpu::set_code_memory_pages(ram_top, rom_base, rom_len, pages)` declares the memory with a cache of `pages` pages. `set_code_memory` is the same with `DEFAULT_CODE_PAGES` (8,192).

- **Bounds.** `pages` is clamped to `MIN_CODE_PAGES..=MAX_CODE_PAGES` (512 to 16,384; `clamp_code_pages`) and capped at the declared memory's pages, as before. Any count in range works: the cache gives up its pages round robin. `slot` stays `u16` (16,384 + 1 fits). `Cpu::code_cache_pages` reports the size in use.
- **The JIT's tables follow the cache.** The block table, the warm-up counts and the per-page churn used to be allocated at the maximum. They are now sized from the cache at the first run after a declaration with another size (`Jit::resize`, which forgets every block), so a small cache costs a small table.
- **Where the size comes from.** `BeigeG3` and `Sawtooth` keep it across processor resets (`code_pages`, set with `set_code_pages`, used whenever they declare their memory). It starts as `code_pages(DEFAULT_CODE_PAGES)`: the environment variable `PPC_JIT_PAGES` (`CODE_PAGES_ENV`) when it is a number, else the default. `set_code_pages(n)` applies the same rule, so the environment wins over what a caller asks for; `code_pages_with(env, configured)` is the pure form the tests use.
- **When it takes effect.** On the G3, `set_code_pages` declares the memory again at once. On the G4, the next `run` does. Either way what was cached and compiled is dropped, so the desktop sets it when it builds the machine (the profile's `[advanced] jit_cache_pages`, see [desktop-app.md](desktop-app.md), "The Advanced page").

**Tests.** `the_instruction_cache_takes_the_size_it_is_given` covers the bounds, the environment's precedence and the cap of memory. `code_runs_the_same_after_the_cache_changes_size` runs 600 pages of code through a 512-page cache (with evictions), declares it again at 1,024 pages (the JIT's tables resized) and runs on.

### Stores into code kill only the blocks they overlap (2026-12-04)

**What a second log from Alpha Centauri showed** (`timing_2.log`, 197 s, 8,192-page cache): no evictions, the rate at 300-450 MIPS in play, and what compile bursts were left (4,000-15,000 blocks, 10,000-31,000 protection changes and 5-20 M `step cold-page` instructions a second) going with `slow code-words` and code stores (7,300 a second on average).

**What was wrong.** A store over a compiled word moved its cache page's generation, so every block of the page went stale, was looked up again and, its page now "changing", often interpreted: after four such changes close together the whole page was cold for 4 M instructions or more, hot loops included. (A store to a word no block holds never did any of this; the trouble was one overwritten block taking its 4 KB page with it.)

**What changed** (`ICache::stored` in `lib.rs`; `Cpu::apply_kills`, `warm_needed`, `PageBlocks` in `jit/mod.rs`).

- **Exact kills.** A store over a compiled word puts the word's cache index in `ICache::killed` and no longer moves the generation. Before Rust looks for the next block (the top of `run_jit`'s loop) `apply_kills` goes through the page's list of live blocks (`Jit::pages`) and kills those whose words `[idx, idx + len)` include it. The granularity is the instruction word, finer than a cache line. A store that hits compiled code is always made by the interpreter (compiled stores are inline only where no word is cached), and the block it ran in stops after it (`code_gen` moved), so nothing compiled runs between the store and the kill.
- **What a kill does.** The block is marked dead, its stamp zeroed (no epoch is zero, so its own first check sends whoever jumps to it back to Rust), its table entry dropped, and the links Rust had pointed at it emptied (`Block::from`), so a caller comes back once and is linked to the replacement. The first version left those links, and every call went through the dead block to Rust and back for good. The `COMPILED` mark comes off the dead block's words except where a live block holds them too.
- **What stays.** Other blocks of the page keep their code, stamps and links: nothing is compiled or protected again for them. The generation still moves when a page changes hands or the cache is emptied, and as a fallback when the kill list is full (4,096 entries: nobody is draining it, the JIT is off).
- **Warm-up instead of cold pages.** The page-wide cold period is gone. A block start has to be wanted `jit_warm` (4) times before it is compiled, and more often in two cases:
  - Its own churn: a block killed within `SETTLED` (2^24) instructions of being compiled adds one to the count of where it started, a longer-lived one clears it. Past two, each further kill doubles the times needed (up to 2^12): code rewritten on every pass ends up interpreted.
  - Its page's young deaths: blocks killed within `YOUNG` (2^26) instructions of being compiled are counted per page, the count halving every 2^26 instructions. Past four, each doubling of the count doubles the times needed (up to 32 times, so 128 with the default). This is for a buffer that new code keeps being written into, where compiling pays only for what runs often.
  Either way only starts that are *not yet compiled* wait; what is compiled keeps running compiled.
- **Counters.** A new `code` line: `blocks-killed`, `blocks-spared` (live blocks on the page of each kill, which the old scheme would have made stale) and `stores-without-block`. `exit page-changed` is now `exit code-changed`, `step cold-page` is `step cold-block`.
- **A block of none** (its first instruction is one `step` must run) now marks its word too, so a store there drops it.

No new `unsafe`; code memory is written only when a block is added, as before.

**Why the page count is needed** (measured, and the reason for the second rule). With exact kills and per-start churn alone, start-up got slower: 779,936 blocks compiled against 338,667, emulation 385 ms a second against 362. About two thirds of all compiled blocks were killed, most of them 4-64 M instructions after being compiled (of 499,000 kills: 6% under 1 M instructions, 12% 1-4 M, 42% 4-16 M, 30% 16-64 M, 10% older). That is code that is replaced for good, not rewritten in place, so its start never churns; the old cold pages had been hiding it. A compile costs about 12 microseconds, which a short block earns back only after some 90 runs. A stronger setting (past two deaths, up to 64 times) measured the same as the one kept (363-364 against 359-369 ms).

**Measured** (the desktop on a copy of the G4 test disk, 107 s from power-on; before: `1e37bd4`, one run; after: three runs at 100 MIPS, one at the free rate; start-up and the desktop, not the game):

| | Before | After |
|---|---|---|
| `MAC_MIPS=100`: emulation a second | 362 ms | 359, 364, 369 ms |
| `MAC_MIPS=100`: instructions interpreted while cold or warming | 285 M | 112 M |
| `MAC_MIPS=100`: blocks compiled | 338,667 | 398,392 |
| `MAC_MIPS=100`: stores over compiled words | 389,542 | 176,513 |
| `MAC_MIPS=100`: blocks killed / blocks on those pages spared | (whole pages) | 166,105 / 8.27 M |
| Free rate: emulation a second | 517 ms | 501 ms |
| Free rate: instructions run | 34.0 G | 36.1 G |
| Free rate: seconds at 100 MIPS | 24 | 18 |

At start-up the time is the same within the runs' spread: fewer instructions are interpreted, somewhat more blocks compiled. The case this is for is the game's, where one store on a page of hot code cost that page millions of interpreted instructions.

**Tests.** `a_store_kills_only_the_blocks_that_hold_the_word`: a loop and two routines on one page; the guest stores over the first routine; one block is killed, four are spared, only the routine is compiled again, no block is sent back as stale, and a store to a word no block holds kills nothing. `code_that_keeps_changing...` and `changed_code_makes_only_its_own_pages_blocks_stale` hold with the new rules. The random differential test, the full suite and the 3,000 M side-by-side runs on the G4 and G3 pass.

**Not verified:** Alpha Centauri itself. **Open:** a dead block's entry in the indirect branch table stays until Rust enters a block at that address again (32,800 `exit code-changed` a second in the heavy stretch, each a return to Rust for code that is then interpreted or compiled anyway); blocks stale after an eviction still keep the links pointing at them.

## 2026-12-08 (late): an instruction for the machine (`Bus::emulator_call`)

An instruction with primary opcode 6 (no 750 or 7400 instruction has it) is offered to the machine's bus before it raises the illegal-instruction program exception: `Bus::emulator_call(&mut self, cpu, instr) -> bool`, which refuses by default. The G3's and G4's buses take one word, `0x18414E58`, the call the Anubus Virtual Display's Mac OS driver makes into its model ([anubus-display.md](anubus-display.md)). The bus may read and change the registers; guest RAM it writes is reported the way a device's writes are, so compiled code over it is dropped. `Cpu::ram_index` translates a logical address to an index in RAM without raising an exception, for the bus to reach the caller's memory.

The JIT does not compile the opcode: it reaches `execute` like any instruction the JIT leaves to the interpreter. A boot with the driver gave the same record of calls with the JIT on and off. Test: `opcode_6_is_an_emulator_call_or_an_illegal_instruction`.

## 2026-12-10: audit for a demand-paged kernel (Mac OS X); what was wrong and what was not

Read against the 750's and 7400's behaviour, with a kernel such as Mac OS X's XNU in mind: one that maps pages on demand, runs user programs in user state with translation on, and returns from every exception with `rfi`. **Nothing here was run under Mac OS X** (no disc of it among the fixtures); the tests are unit tests of the processor, and the G3's and G4's Mac OS 8.5 to 9.2.2 boots are the regression check.

**Found correct, and now pinned by tests** (`ppc-core/src/tests.rs`, the section "what a demand-paged kernel relies on"):

- *The hashed page table.* The group's address from SDR1 (HTABORG, and HTABMASK bringing in more of the hash: `a_larger_page_table_uses_more_of_the_hash`, a 256 KB table), the primary hash (the VSID's low 19 bits exclusive-or the page index), the secondary (its complement, entries with H set), the primary group first, an entry's match on valid, VSID, H and API.
- *Protection.* The key is Kp of the segment register in user state and Ks in the supervisor; with key 0, PP 3 is read-only and the rest read-write; with key 1, PP 0 is no access, 1 and 3 read-only, 2 read-write. The segment's N bit stops fetches only; a BAT hit comes before the page table and has its own PP.
- *Referenced and changed.* R is set by the access that loads the translation, C by the first store (loads and stores have separate tables in the translation cache, so a page read first still gets its C on the first store). A store that is refused changes neither. As on the processor, a bit cleared in the entry is set again only after a `tlbie` of the page.
- *`tlbie`.* It drops every remembered translation of the address's set (bits 12-17 of the address, 64 sets, whatever the segment), so the loop a kernel without `tlbia` uses, one `tlbie` for each of 64 consecutive pages, empties the cache (`sixty_four_tlbies_empty_the_translation_cache`). A changed entry is not seen before its `tlbie` (`a_changed_page_table_entry_is_seen_after_its_tlbie`).
- *DSI and ISI.* DSI: SRR0 the instruction, DAR the byte's address (the first byte in the second page for an access that crosses), DSISR `0x4000_0000` no entry, `0x0800_0000` protection, `0x0200_0000` added for a store. ISI: SRR0 the address that could not be fetched, SRR1 `0x4000_0000` no entry, `0x0800_0000` protection, `0x1000_0000` no-execute segment, DAR untouched. SRR1 otherwise carries the interrupted MSR's low 16 bits (and VEC), and the handler starts with only ME and IP (and ILE) left: real mode, supervisor, interrupts off (`a_user_page_fault_is_reported_mapped_and_the_instruction_run_again`, `a_fetch_from_a_page_that_is_not_mapped_is_an_isi_at_that_address`).
- *Interrupts across privilege.* The external interrupt and the decrementer are taken from user state with translation on exactly as from the supervisor: before the next instruction, external first, the decrementer kept pending while EE is clear and taken when the handler sets EE again, the vector at `0xFFF0_0000` with IP (`interrupts_taken_in_user_state_enter_the_supervisor_in_real_mode`).

**Wrong, and fixed:**

- *`rfi` loaded MSR[POW] and MSR[ILE] from SRR1.* SRR1 bits 1-4 and 10-15 hold an exception's flags, not MSR bits, and `rfi` does not copy them. The privileged-instruction flag of a program exception (`0x0004_0000`) is POW's bit, so a handler that returned with SRR1 as it found it came back with POW set in the MSR. `rfi` now leaves both alone, and an exception keeps ILE (it cleared it). Neither bit does anything in this core (no power saving, no little-endian mode); what changes is what `mfmsr` reads back (`rfi_takes_no_exception_flag_for_an_msr_bit`).
- *`dcbi` and `tlbsync`.* `dcbi` did nothing but check for the supervisor; its address is now checked like a store's (a DSI when the page is not mapped or not writable). `tlbsync` is now privileged like `tlbie`.
- *`dcbst`, `dcbf` and `icbi` translate their address,* which marks a mapped page referenced (they did nothing at all). They still do not fault: see below. The JIT no longer compiles the three to nothing; the interpreter runs them inside the block (`cache_instructions_translate_and_only_dcbi_faults`).
- *No trace exception.* MSR[SE] (single-step) and MSR[BE] (branch trace) were stored and ignored. `step` now takes the trace exception (`0xD00`, SRR0 the next instruction) after an instruction that began with SE set, or with BE set when it is a branch; not after `rfi`, and not when the instruction raised its own exception. With either bit set the JIT hands every instruction to `step` (`single_step_and_branch_trace`). A debugger's single-step and a kernel's own use of it depend on this; the Mac OS 9 boots never set the bits.

**Looked at and left** (each is a difference from the hardware that an operating system could in principle see):

- *`dcbst`, `dcbf`, `icbi` on a page that is not mapped.* The manuals treat them as loads: a DSI. That was written first and **Mac OS 9.2.2 then does not start properly** (the test from its CD reached a screen with a menu bar after 4,000 M instructions with `Ticks` at 0 and then counting three times too fast; the start from a disk on the SCSI card never reached the desktop). Measured in that start-up: code in the Mac OS ROM (`FFD35A18`) and in RAM (`003C8218`), in user state, runs `dcbf` once a page down ranges of pages (`0036D000` on, `00487000` on) that have no entry in the page table and none the nanokernel will make: each DSI is followed by a second one inside the nanokernel at `00F15C90` (MSR `5010`: its own retry of the access with data translation on) for the same address, and then two `sc` from `00F15924` and `00F165A8`, about a thousand instructions in all, before the loop goes on to the next page. Why the start-up then goes wrong was not found. Without the DSI everything starts as before, so the three pass over an unmapped page. For a pager this means only that a flush of a page that is not in memory does not bring it in; with no cache modelled there is nothing to flush.
- *An alignment exception's DSISR is 0.* The manuals have it describe the instruction (bits 15-21 from the opcode, 22-26 rS/rD, 27-31 rA) for a handler that emulates the access without reading the instruction. That was written first (`stmw` gave `0x17 << 10 | rS << 5 | rA`) and **one Mac OS 9.2.2 start-up then fails**: from a disk on the 53C875 card the desktop never comes (`mac_os_starts_from_a_disk_on_a_pci_scsi_card`). Measured: the Mac OS ROM, in user state at `FFD74944`, runs `stmw r13,20(r3)` with `r3` two bytes off a word boundary (`071E52CE` and the like; six times in that test, the first after 18,033 M instructions). With the DSISR the nanokernel carries the `stmw` out itself, one word at a time (19 `sc` from `00F15924`); afterwards all 19 words are in memory as the instruction would have left them and no GPR, CR, LR, CTR or XER has changed, and the instruction after it runs. With DSISR 0, as before, the same test passes, and what the nanokernel does then was measured too: it takes the zero for a word load into `r0` (the table's entry 0 with rD 0), so nothing is stored (all 19 words at the address keep what they held) and `r0` comes back changed (`FFD7492C` to the word at the address). So the start-up survives the `stmw` being dropped and does not survive it being carried out, which points at the address: `r3` two bytes off a word boundary may itself be the result of something earlier that is wrong, and the 76 bytes then land on something that matters. Where `r3` comes from was not traced. Left at 0; DAR is the address. Whether a real 7400 raises this exception at all for an unaligned `lmw`/`stmw` in big-endian mode was not settled either.
- *MSR[POW].* Setting it does not stop the processor: the instructions after it run (a kernel's idle loop spins until the next interrupt, which costs host time but not correctness). SRR1 never carries POW, as on the hardware.
- *Machine checks.* None is ever raised; an access to an address nothing answers reads all ones. A kernel that probes for a device by expecting a machine check finds a device of all ones instead.
- *`dcba`* (750 and 7400) was not implemented (illegal instruction); since the same day it is a hint that does nothing and never faults, as the architecture allows, in the interpreter and the JIT. Mac OS X 10.2's libSystem runs it in `_bcopy_initialize`, and the program exception killed `init` ([ppc-g4.md](ppc-g4.md), the Mac OS X section). *DABR and IABR* are plain storage: no breakpoint exception. *Guarded pages* and the WIMG bits are ignored. *`stwcx.`* without its reservation does not translate its address.
- *The 7400's software table walk* (HID0[STEN], `tlbld`/`tlbli`) does not exist on the 7400 (it is the 745x's); nothing to do.
- *`eciwx`/`ecowx`, direct-store segments*: fault, as before.

## `lwarx` and `stwcx.` compiled (2026-12-14)

The reservation is now `Cpu::reservation: Reservation`, a `repr(C)` pair of words (`valid`, `addr`) that compiled code reads and writes at fixed offsets (`RES_VALID`, `RES_ADDR` in `jit/emit.rs`). It saves as before: serde writes it as the `Option<u32>` it was, so states from earlier builds load. Equality compares the reservation, not a stale address behind a cleared flag.

**`lwarx rD,rA,rB`** (31/20) in a block:
- A misaligned EA goes to the interpreter, which raises the alignment exception.
- Otherwise the EA goes through the inline translation of the other loads (`ram_address`: the translation cache, the RAM bound; a miss or a device address goes to the interpreter from the untouched state).
- The word is loaded and byte-swapped into rD.
- `valid` = 1 and `addr` = the EA, as the interpreter sets it (the reservation is kept by effective address).

**`stwcx. rS,rA,rB`** (31/150):
- A misaligned EA goes to the interpreter.
- No reservation, or one for another address: the store is not made, the reservation is cleared, and CR0 = `00` plus XER[SO]. The address is not translated, as in the interpreter: a `stwcx.` that fails takes no DSI.
- A matching reservation: the EA is translated for a store (`store_check`, so a write-protected page or code page goes to the interpreter, which faults or invalidates as it does for `stw`). The word is stored, CR0 = `EQ` plus SO, and the reservation is cleared.

Every exception clears the reservation (`Cpu::exception`), so an interrupt between the pair makes the `stwcx.` fail. A plain store to the reserved address by the same processor does not clear it, in the interpreter or here. That is the architecture's allowance for a uniprocessor, and nothing else on the bus stores. `jit::kind` still counts `lwarx-stwcx` for the instructions sent to the interpreter (the slow paths above).

**Tests** (`jit::tests`, compiled block against the interpreter):
- an atomic increment loop (`lwarx`/`addi`/`stwcx.`/`bne-`) runs compiled and ends with the same memory and registers;
- compare-and-swap that succeeds and fails, with CR0 read back through `mfcr`;
- a `stwcx.` to another address fails and clears the reservation;
- an interrupt between the pair, and a misaligned address, leave nothing to store through;
- the reservation saves as an `Option`;
- `lwarx` and `stwcx.` are in the random block generator.

The release suites of the G3 and the G4, Mac OS X 10.2 included, pass.

**Not measured:** the time saved on the Mac OS X workload of the measurements above (3.0 M interpreted `lwarx`/`stwcx.` per 3,000 M instructions).

## The 604 (2026-12-17)

`CpuModel::Ppc604`, for the PCI Power Macintoshes (`ppc-tnt`, docs/power-mac-8500.md): PVR `0x0004_0103` (version 4; the revision was not checked against a real 8500/120), no vector unit, no thermal assist unit, and HID1 and L2CR kept as written (the 604 has no L2CR; the ROM reads the PVR before it touches either). The variant is last in the enum, so saved states keep the 750's and the 7400's numbers (0 and 1; the test `the_604_s_version_and_registers`). Otherwise the 604 runs on the 750's model: the same BATs, segment registers and hashed page table with the hardware table walk, which is what the 8500's ROM, Open Firmware 1.0.5 and the nanokernel's start-up need as far as they have run. Not modelled: the 604's performance monitor beyond plain registers (MMCR0, PMC1/2, SIA, SDA read back what is written), its `HID0` cache-invalidate bits (kept as written), its timing.

## The 601 (2026-12-17)

`CpuModel::Ppc601`, for the NuBus Power Macintoshes (`ppc-pdm`, docs/power-mac-pdm.md). Last in the enum, so earlier saved states keep their numbers. What differs from the 750 the model is built on, and how (the instruction semantics follow the 601 user's manual as DingusPPC's interpreter implements them, read for the facts; no code was copied):

- **PVR** `0x0001_0001` (version 1, revision 1: not checked against a real 7100).
- **The POWER instructions** (`power.rs`), decoded only on the 601 (illegal on the others, `the_power_instructions_are_illegal_on_the_750`): `abs`, `nabs`, `doz`, `dozi`, `mul`, `div`, `divs`, `clcs` (the 601's cache line sizes), `lscbx`, `maskg`, `maskir`, `rlmi`, `rrib` and the shifts through MQ (`sle`, `sleq`, `sliq`, `slliq`, `sllq`, `slq`, `sre`, `sreq`, `sriq`, `srliq`, `srlq`, `srq`, `srea`, `sraiq`, `sraq`), with OE and Rc where they have them. They reach the interpreter as generic words (the pre-decoder does not know them); the JIT interprets generic words, so it runs 601 code unchanged.
- **MQ** is SPR 0 (`ppc_core::MQ`), kept in the generic SPR array: no new `Cpu` field, so no saved state changes shape.
- **The real-time clock** in place of the time base: RTCU (seconds) and RTCL (nanoseconds in bits 2-24, in steps of 128 ns) read as SPR 4 and 5 (user mode too) and written as SPR 20 and 21; the decrementer reads as SPR 6 as well as 22, and counts nanoseconds like RTCL: 128 for each tick, with no low seven bits (`DEC_STEP_601`, since 2026-12-23; the PDM ROM measures the processor's clock with it, docs/power-mac-pdm.md, last section; `the_601s_decrementer_counts_nanoseconds`). Derived from the time base counter (`ppc_core::RTC_601_HZ`, 7,812,500 ticks a second), so again no new field; the machine sets `tb_div` so that it counts at that rate. Since 2026-12-26 `Cpu::tb_step` (1 unless a machine sets it, not in a state) makes that rate any fraction: each instruction adds `tb_step` to the phase, a tick comes each `tb_div`, and the remainder carries over; the interpreter, the JIT's accounting, `until_decrementer` and compiled `mftb` all follow it (`the_time_base_can_tick_at_a_fraction_of_an_instruction`, and the random blocks run with fractional steps). `Cpu::stall(units)` adds to the phase without an instruction, for a bus that makes the processor wait. Both are used by the PDM boards only (docs/power-mac-pdm.md, last section).
- **Four unified BATs** (SPR 528-535; 536-543 read 0 and ignore writes): upper word BEPI, WIM, Ks, Ku, PP; lower word BRPN, V and the block size (128 KB to 8 MB). Fetches and data use the same four; the key is Ku in user mode and Ks in supervisor mode, with PP giving the access as for a page. Kept raw in `ibat`; the JIT's epochs see them converted to the 750's layout (`bat_601_as_604`), so blocks built under a BAT are forgotten when it changes.
- **Segments with T set come before the BATs**, and a T segment whose bus unit ID is `0x7F` is a *memory-forced I/O* segment: the address goes to the bus untranslated, the segment register's low four bits replacing the top four (`a_memory_forced_io_segment_comes_before_the_bats`). The PDM ROM's start-up sets segments 0, 1 and 5 that way (`0x87F0_000n`) and reaches AMIC through them; before this the first store to `0x50F32028` took a DSI with no handler and the ROM ran away. Any other T segment (direct-store) faults.
- HID1 and L2CR are kept as written, as on the 604.

Not modelled: the 601's unified cache and its timing, its HID0 bits beyond keeping them, its run-mode and trace registers (HID1-HID15 read back what is written), the POWER floating-point differences, and the 601's exception differences (its trace and run-mode vectors); the PDM ROM and System 7.5.3 have needed none of them so far. Tests: `tests_601.rs` (12: the PVR, MQ through `mul`/`div`, overflow and division by zero, `abs`/`nabs`/`doz`/`dozi`, the shifts, the masks with `rlmi`/`rrib`/`clcs`, `lscbx`, the real-time clock in both modes, the BATs and their keys, the memory-forced I/O segment, a state round trip).

## The emitter in several files (2026-12-23)

`jit/emit.rs` (3,156 lines) is now the module root (502 lines: the `Cpu`/`Ctx` offsets, the trampoline, the `Emitter` struct, `block`) with its methods moved, unchanged, into `jit/emit/`: `shared.rs` (sequences many instructions share: `link`, `interpret`, `cr0`, `finish`), `cache.rs` (the register cache), `dispatch.rs` (one instruction: `instruction`, `generic`), `integer.rs`, `memory.rs` (loads, stores, `lwarx`/`stwcx.`, `dcbz`), `float.rs` and `vector.rs`. Where the sections above say `emit.rs`, the function named is now in one of these. Moves only: the methods' bodies and the order they emit in are the same (checked by comparing the old file with the new ones line for line; the emitted bytes were not dumped and compared), and `ppc-core`'s 99 tests pass as before. The crate also lints clean without the `jit` feature now (three items only the JIT uses carry a targeted `allow` for that build).

## Data reads from ROM (2026-12-26)

`Bus::rom()` gives the core the read-only memory a machine declared as code, and an inline load whose address is in it reads it there (`emit/memory.rs`) in place of the call to the bus. Only the machines whose Mac OS runs from ROM gain: the PDM boards about a quarter at the idle Finder (docs/power-mac-pdm.md, last section); the 8500, the G3s and the G4 measured the same, as their Mac OS ROM is copied to RAM or mapped as RAM. Test: `loads_from_rom_stay_in_compiled_code`.

**Every Power Mac was checked for code that runs uncached**, as the PDM's did through the ROM's second address: with the interpreter's `step: not-cached` counter at the idle Finder no other model has any to speak of. The 68k cores have no code cache, so there is nothing of the kind there.
