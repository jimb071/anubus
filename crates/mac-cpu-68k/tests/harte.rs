//! SingleStepTests/m68000 (Tom Harte-style) harness.
//!
//! Reads the suite's native `*.json.bin` files directly (little-endian
//! binary; layout mirrors the repo's `decode.py`, reimplemented here).
//!
//! Location: `HARTE_68000_DIR`, else `<workspace>/test_data/m68000/v1`
//! (git-ignored). Missing = skipped. `HARTE_FILTER` is a file-name prefix
//! (e.g. `MOVE.w`). `HARTE_STRICT=1` makes any mismatch fail the test.
//! `HARTE_IGNORE_CYCLES=1` compares state only (to separate logic bugs from timing).
//!
//! PC/prefetch model (confirmed by the suite README: "PC ... is the next
//! prefetch address, +4 from where the test starts executing"): the test's
//! `pc` is the address of the next word to be fetched; the opcode sits at
//! `pc - 4`, with the two prefetched words at `pc - 4` and `pc - 2`. We
//! place those words in RAM, start execution at `pc - 4`, and compare the
//! final `pc` against `cpu.pc + 4`.
//!
//! Compared: D0-D7, A0-A6, USP, SSP, SR, PC, RAM, and total cycle count.
//! Not yet compared: bus-transaction traces and the final prefetch queue.

use mac_cpu_68k::{Bus, Cpu};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Default)]
struct TestBus(HashMap<u32, u8>);

impl TestBus {
    fn a(addr: u32) -> u32 {
        addr & 0x00FF_FFFF
    }
}

impl Bus for TestBus {
    fn read8(&mut self, addr: u32) -> u8 {
        *self.0.get(&Self::a(addr)).unwrap_or(&0)
    }
    fn read16(&mut self, addr: u32) -> u16 {
        u16::from(self.read8(addr)) << 8 | u16::from(self.read8(addr.wrapping_add(1)))
    }
    fn write8(&mut self, addr: u32, val: u8) {
        self.0.insert(Self::a(addr), val);
    }
    fn write16(&mut self, addr: u32, val: u16) {
        self.write8(addr, (val >> 8) as u8);
        self.write8(addr.wrapping_add(1), val as u8);
    }
}

#[derive(Default)]
struct State {
    /// d0-d7, a0-a6, usp, ssp, sr, pc
    regs: [u32; 19],
    prefetch: [u32; 2],
    ram: Vec<(u32, u8)>,
}

struct Case {
    name: String,
    initial: State,
    fin: State,
    cycles: u32,
    /// Trace contains a read/write address-error cycle.
    addr_err: bool,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> u8 {
        let v = self.b[self.p];
        self.p += 1;
        v
    }
    fn u16(&mut self) -> u16 {
        let v = u16::from_le_bytes([self.b[self.p], self.b[self.p + 1]]);
        self.p += 2;
        v
    }
    fn u32(&mut self) -> u32 {
        let v = u32::from_le_bytes(self.b[self.p..self.p + 4].try_into().unwrap());
        self.p += 4;
        v
    }
    fn magic(&mut self, want: u32) {
        let _len = self.u32();
        assert_eq!(self.u32(), want, "bad block magic at {:#x}", self.p - 4);
    }

    fn state(&mut self) -> State {
        self.magic(0x0123_4567);
        let mut s = State::default();
        for r in &mut s.regs {
            *r = self.u32();
        }
        s.prefetch = [self.u32(), self.u32()];
        for _ in 0..self.u32() {
            let addr = self.u32();
            let data = self.u16();
            s.ram.push((addr, (data >> 8) as u8));
            s.ram.push((addr | 1, data as u8));
        }
        s
    }

    fn case(&mut self) -> Case {
        self.magic(0xABC1_2367);
        self.magic(0x89AB_CDEF);
        let n = self.u32() as usize;
        let name = String::from_utf8_lossy(&self.b[self.p..self.p + n]).into_owned();
        self.p += n;
        let initial = self.state();
        let fin = self.state();
        self.magic(0x4567_89AB);
        let cycles = self.u32();
        let mut addr_err = false;
        for _ in 0..self.u32() {
            let tw = self.u8();
            self.p += 4; // cycles field of this transaction
            if tw != 0 {
                self.p += 20; // fc, addr, data, uds, lds
            }
            addr_err |= tw >= 4;
        }
        Case {
            name,
            initial,
            fin,
            cycles,
            addr_err,
        }
    }
}

fn parse(bytes: &[u8]) -> Vec<Case> {
    let mut r = Reader { b: bytes, p: 0 };
    assert_eq!(r.u32(), 0x1A3F_5D71, "bad file magic");
    let n = r.u32();
    let cases = (0..n).map(|_| r.case()).collect();
    assert_eq!(r.p, bytes.len(), "trailing bytes: parser out of sync");
    cases
}

fn load(cpu: &mut Cpu, bus: &mut TestBus, s: &State) {
    cpu.d.copy_from_slice(&s.regs[0..8]);
    cpu.a[..7].copy_from_slice(&s.regs[8..15]);
    // Establish supervisor first so USP/SSP land in the right slots.
    cpu.set_sr(0x2000);
    cpu.set_ssp(s.regs[16]);
    cpu.set_usp(s.regs[15]);
    cpu.set_sr(s.regs[17] as u16);
    cpu.pc = s.regs[18].wrapping_sub(4);
    for &(a, v) in &s.ram {
        bus.write8(a, v);
    }
    // Prefetch words override whatever RAM held there.
    bus.write16(cpu.pc, s.prefetch[0] as u16);
    bus.write16(cpu.pc + 2, s.prefetch[1] as u16);
}

fn check(cpu: &Cpu, bus: &mut TestBus, f: &State, cycles: u32, want_cycles: u32) -> Vec<String> {
    let mut errs = Vec::new();
    let mut cmp = |name: String, got: u32, want: u32| {
        if got != want {
            errs.push(format!("{name}: got {got:#x} want {want:#x}"));
        }
    };
    for i in 0..8 {
        cmp(format!("d{i}"), cpu.d[i], f.regs[i]);
    }
    for i in 0..7 {
        cmp(format!("a{i}"), cpu.a[i], f.regs[8 + i]);
    }
    cmp("usp".into(), cpu.usp(), f.regs[15]);
    cmp("ssp".into(), cpu.ssp(), f.regs[16]);
    cmp("sr".into(), u32::from(cpu.sr()), f.regs[17]);
    // A stopped CPU does not refill its prefetch queue.
    let pc_bias = if cpu.stopped { 0 } else { 4 };
    cmp("pc".into(), cpu.pc.wrapping_add(pc_bias), f.regs[18]);
    for &(a, v) in &f.ram {
        cmp(
            format!("ram[{a:#x}]"),
            u32::from(bus.read8(a)),
            u32::from(v),
        );
    }
    if std::env::var("HARTE_IGNORE_CYCLES").is_err() {
        cmp("cycles".into(), cycles, want_cycles);
    }
    errs
}

fn data_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("HARTE_68000_DIR") {
        return Some(PathBuf::from(d));
    }
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_data/m68000/v1");
    d.is_dir().then_some(d)
}

#[test]
fn harte_68000() {
    let Some(dir) = data_dir() else {
        mac_core::fixtures::skip(
            "missing test_data/m68000/v1 (the Tom Harte suite: scripts/fetch_harte_tests.sh)",
        );
        return;
    };
    let filter = std::env::var("HARTE_FILTER").unwrap_or_default();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.ends_with(".json.bin") && n.starts_with(&filter)
        })
        .collect();
    files.sort();
    let (mut pass, mut fail, mut fail_ae) = (0u32, 0u32, 0u32);
    for path in files {
        let cases = parse(&std::fs::read(&path).unwrap());
        let (mut fp, mut ff, mut fae) = (0u32, 0u32, 0u32);
        let show: usize = std::env::var("HARTE_SHOW")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        for t in &cases {
            let mut cpu = Cpu::new();
            // The suite was generated with tracing off.
            cpu.trace_disabled = true;
            let mut bus = TestBus::default();
            load(&mut cpu, &mut bus, &t.initial);
            let cycles = cpu.step(&mut bus);
            let errs = check(&cpu, &mut bus, &t.fin, cycles, t.cycles);
            if errs.is_empty() {
                fp += 1;
            } else {
                if t.addr_err {
                    fae += 1;
                } else {
                    ff += 1;
                }
                if (ff + fae) as usize <= show {
                    {
                        eprintln!("  failure [{}]: {}", t.name, errs.join("; "));
                        if std::env::var("HARTE_VERBOSE").is_ok() {
                            eprintln!(
                                "    initial regs {:x?} prefetch {:x?}",
                                t.initial.regs, t.initial.prefetch
                            );
                            eprintln!("    initial ram {:x?}", t.initial.ram);
                            eprintln!("    final   regs {:x?}", t.fin.regs);
                        }
                    }
                }
            }
        }
        eprintln!(
            "{}: {fp} ok, {ff} failed, {fae} failed (address-error cases)",
            path.file_name().unwrap().to_string_lossy()
        );
        pass += fp;
        fail += ff;
        fail_ae += fae;
    }
    eprintln!("harte total: {pass} passed, {fail} failed, {fail_ae} address-error cases failed");
    if std::env::var("HARTE_STRICT").is_ok() {
        assert_eq!(fail + fail_ae, 0, "{} Harte cases failed", fail + fail_ae);
    }
}
