//! 68020/68030 JSON single-step vectors, when present locally.
//!
//! Looks for `*.json` files in `HARTE_68020_DIR`, else
//! `<workspace>/test_data/m68020`; nothing there means the test is skipped
//! (the public SingleStepTests repositories only provide the 68000 at the
//! time of writing, so this runner is written against the TomHarte
//! ProcessorTests JSON layout and has not been run against real data).
//!
//! Assumed layout: an array of cases, each `{"name", "initial", "final"}`
//! where a state has `d0..d7`, `a0..a6`, `usp`, `ssp` (and optionally
//! `msp`, `isp`, `vbr`, `cacr`), `sr`, `pc` and `ram` as `[[address, byte], ...]`.
//! `pc` is the address of the instruction to run. Registers, SR, PC and RAM
//! are compared; cycle counts are not (the 68020 core's timing is
//! approximate). `HARTE_STRICT=1` fails on any mismatch, `HARTE_FILTER` is a
//! file-name prefix, `HARTE_020_VARIANT=030` selects the 68030.

use mac_cpu_68k::{Bus, Cpu, Variant};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Default)]
struct TestBus(HashMap<u32, u8>);

impl Bus for TestBus {
    fn read8(&mut self, addr: u32) -> u8 {
        *self.0.get(&addr).unwrap_or(&0)
    }
    fn read16(&mut self, addr: u32) -> u16 {
        u16::from(self.read8(addr)) << 8 | u16::from(self.read8(addr.wrapping_add(1)))
    }
    fn write8(&mut self, addr: u32, val: u8) {
        self.0.insert(addr, val);
    }
    fn write16(&mut self, addr: u32, val: u16) {
        self.write8(addr, (val >> 8) as u8);
        self.write8(addr.wrapping_add(1), val as u8);
    }
}

fn num(s: &Value, key: &str) -> Option<u32> {
    s.get(key).and_then(Value::as_u64).map(|v| v as u32)
}

fn load(cpu: &mut Cpu, bus: &mut TestBus, s: &Value) {
    for (i, d) in cpu.d.iter_mut().enumerate() {
        *d = num(s, &format!("d{i}")).unwrap_or(0);
    }
    for (i, a) in cpu.a.iter_mut().enumerate().take(7) {
        *a = num(s, &format!("a{i}")).unwrap_or(0);
    }
    cpu.set_sr(0x2000);
    cpu.set_isp(num(s, "isp").or(num(s, "ssp")).unwrap_or(0));
    cpu.set_msp(num(s, "msp").unwrap_or(0));
    cpu.set_usp(num(s, "usp").unwrap_or(0));
    cpu.vbr = num(s, "vbr").unwrap_or(0);
    cpu.cacr = num(s, "cacr").unwrap_or(0);
    cpu.set_sr(num(s, "sr").unwrap_or(0x2700) as u16);
    cpu.pc = num(s, "pc").unwrap_or(0);
    for e in s["ram"].as_array().into_iter().flatten() {
        let (a, v) = (
            e[0].as_u64().unwrap_or(0) as u32,
            e[1].as_u64().unwrap_or(0) as u8,
        );
        bus.write8(a, v);
    }
}

fn compare(cpu: &Cpu, bus: &mut TestBus, f: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    let mut cmp = |name: String, got: u32, want: Option<u32>| {
        if let Some(w) = want {
            if got != w {
                errs.push(format!("{name}: got {got:#x} want {w:#x}"));
            }
        }
    };
    for (i, d) in cpu.d.iter().enumerate() {
        cmp(format!("d{i}"), *d, num(f, &format!("d{i}")));
    }
    for (i, a) in cpu.a.iter().enumerate().take(7) {
        cmp(format!("a{i}"), *a, num(f, &format!("a{i}")));
    }
    cmp("sr".into(), u32::from(cpu.sr()), num(f, "sr"));
    cmp("pc".into(), cpu.pc, num(f, "pc"));
    cmp("usp".into(), cpu.usp(), num(f, "usp"));
    for e in f["ram"].as_array().into_iter().flatten() {
        let (a, v) = (
            e[0].as_u64().unwrap_or(0) as u32,
            e[1].as_u64().unwrap_or(0) as u32,
        );
        cmp(format!("ram[{a:#x}]"), u32::from(bus.read8(a)), Some(v));
    }
    errs
}

fn data_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("HARTE_68020_DIR") {
        return Some(PathBuf::from(d));
    }
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_data/m68020");
    d.is_dir().then_some(d)
}

#[test]
fn harte_68020() {
    let Some(dir) = data_dir() else {
        mac_core::fixtures::skip("no test_data/m68020 (the optional 68020 vectors)");
        return;
    };
    let variant = if std::env::var("HARTE_020_VARIANT").is_ok_and(|v| v == "030") {
        Variant::M68030
    } else {
        Variant::M68020
    };
    let filter = std::env::var("HARTE_FILTER").unwrap_or_default();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.ends_with(".json") && n.starts_with(&filter)
        })
        .collect();
    files.sort();
    let (mut pass, mut fail) = (0u32, 0u32);
    for path in files {
        let cases: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).expect("json");
        for t in cases.as_array().expect("array of cases") {
            let mut cpu = Cpu::with_variant(variant);
            cpu.trace_disabled = true;
            let mut bus = TestBus::default();
            load(&mut cpu, &mut bus, &t["initial"]);
            cpu.step(&mut bus);
            let errs = compare(&cpu, &mut bus, &t["final"]);
            if errs.is_empty() {
                pass += 1;
            } else {
                fail += 1;
                if fail <= 3 {
                    eprintln!("  failure [{}]: {}", t["name"], errs.join("; "));
                }
            }
        }
    }
    eprintln!("68020 vectors: {pass} passed, {fail} failed");
    if std::env::var("HARTE_STRICT").is_ok() {
        assert_eq!(fail, 0);
    }
}
