//! Unit tests of the 68040 additions (`cpu040.rs`, `mmu040.rs`, the 68040
//! paths in `fpu.rs` and `ext020.rs`).

use crate::bus::Bus;
use crate::cpu::{Cpu, Variant};
use crate::fpu::{Ext, Fpu};
use crate::mmu::Fault;
use crate::regs;
use std::vec::Vec;

struct Ram(Vec<u8>);

impl Ram {
    fn at(&self, a: u32) -> u8 {
        self.0.get(a as usize).copied().unwrap_or(0)
    }
}

impl Bus for Ram {
    fn read8(&mut self, a: u32) -> u8 {
        self.at(a)
    }
    fn read16(&mut self, a: u32) -> u16 {
        u16::from(self.at(a)) << 8 | u16::from(self.at(a + 1))
    }
    fn write8(&mut self, a: u32, v: u8) {
        if let Some(b) = self.0.get_mut(a as usize) {
            *b = v;
        }
    }
    fn write16(&mut self, a: u32, v: u16) {
        self.write8(a, (v >> 8) as u8);
        self.write8(a + 1, v as u8);
    }
}

struct T {
    cpu: Cpu,
    bus: Ram,
    /// Next free byte for page-table memory.
    next: u32,
}

const ROOT: u32 = 0x4_0000;

impl T {
    fn new() -> T {
        let mut cpu = Cpu::with_variant(Variant::M68040);
        cpu.set_sr(regs::S);
        cpu.a[7] = 0xF000;
        cpu.pc = 0x1000;
        T {
            cpu,
            bus: Ram(std::vec![0; 0x10_0000]),
            next: ROOT + 0x200,
        }
    }

    fn code(&mut self, words: &[u16]) -> &mut T {
        let mut a = self.cpu.pc;
        for w in words {
            self.bus.write16(a, *w);
            a += 2;
        }
        self
    }

    fn step(&mut self) -> &mut T {
        self.cpu.step(&mut self.bus);
        self
    }

    fn alloc(&mut self, size: u32) -> u32 {
        let a = self.next.next_multiple_of(size);
        self.next = a + size;
        a
    }

    /// Map one page with page-descriptor bits `flags` (the resident bit is added).
    fn map(&mut self, log: u32, phys: u32, flags: u32) {
        let shift = if self.cpu.mmu.tc & 0x4000 != 0 {
            13
        } else {
            12
        };
        let ri = ROOT + ((log >> 25) & 0x7F) * 4;
        let mut d = self.bus.read32(ri);
        if d & 3 < 2 {
            d = self.alloc(0x200) | 3;
            self.bus.write32(ri, d);
        }
        let pi = (d & 0xFFFF_FE00) + ((log >> 18) & 0x7F) * 4;
        let mut d = self.bus.read32(pi);
        if d & 3 < 2 {
            d = self.alloc(0x200) | 3;
            self.bus.write32(pi, d);
        }
        let (base, idx) = if shift == 12 {
            (d & 0xFFFF_FF00, (log >> 12) & 0x3F)
        } else {
            (d & 0xFFFF_FF80, (log >> 13) & 0x1F)
        };
        self.bus
            .write32(base + idx * 4, (phys & !((1 << shift) - 1)) | flags | 1);
    }

    fn enable(&mut self, p8k: bool) {
        let tc = 0x8000 | if p8k { 0x4000 } else { 0 };
        self.cpu.mmu.write_reg040(0x003, tc).unwrap();
        self.cpu.mmu.write_reg040(0x807, ROOT).unwrap();
        self.cpu.mmu.write_reg040(0x806, ROOT).unwrap();
    }
}

fn movec_to(t: &mut T, code: u16, v: u32) {
    t.cpu.d[0] = v;
    t.code(&[0x4E7B, code]); // MOVEC D0,Rc
    t.step();
}

fn movec_from(t: &mut T, code: u16) -> u32 {
    t.code(&[0x4E7A, 0x1000 | code]); // MOVEC Rc,D1
    t.step();
    t.cpu.d[1]
}

#[test]
fn movec_reaches_the_68040_control_registers_and_not_the_caar() {
    let mut t = T::new();
    for (code, v, want) in [
        (0x003u16, 0x4000u32, 0x4000u32),
        (0x004, 0x4000_E664, 0x4000_E664),
        (0x005, 0xFFFF_FFFF, 0xFFFF_E664),
        (0x006, 0x00FF_8000, 0x00FF_8000),
        (0x007, 0x0000_0000, 0),
        (0x806, 0x1234_5678, 0x1234_5600),
        (0x807, 0x8765_4321, 0x8765_4200),
        (0x002, 0xFFFF_FFFF, 0x8000_8000),
        (0x801, 0x0000_2000, 0x2000),
    ] {
        t.cpu.pc = 0x1000;
        movec_to(&mut t, code, v);
        t.cpu.pc = 0x1000;
        assert_eq!(movec_from(&mut t, code), want, "register {code:03X}");
    }
    // No CAAR on a 68040; an unknown register is an illegal instruction.
    for code in [0x802u16, 0x008, 0x808] {
        let mut t = T::new();
        t.bus.write32(4 * 4, 0x3000);
        movec_to(&mut t, code, 1);
        assert_eq!(t.cpu.pc, 0x3000, "register {code:03X}");
    }
}

#[test]
fn the_68030_pmmu_opcodes_are_gone() {
    let mut t = T::new();
    t.bus.write32(11 * 4, 0x3000);
    t.code(&[0xF000, 0x4000]); // PMOVE on a 68030
    t.step();
    assert_eq!(t.cpu.pc, 0x3000, "F-line exception");
}

#[test]
fn move16_copies_a_line_in_all_five_forms() {
    let mut t = T::new();
    for i in 0..16u32 {
        t.bus.write8(0x2000 + i, 0x10 + i as u8);
    }
    // (A0)+,(A1)+ : both addresses are rounded down to a line.
    t.cpu.a[0] = 0x2003;
    t.cpu.a[1] = 0x2105;
    t.code(&[0xF620, 0x9000]);
    t.step();
    assert_eq!((t.cpu.a[0], t.cpu.a[1]), (0x2013, 0x2115));
    assert_eq!(t.bus.read32(0x2100), 0x1011_1213);
    assert_eq!(t.bus.read32(0x210C), 0x1C1D_1E1F);
    // (A0)+,abs.L
    t.cpu.pc = 0x1000;
    t.cpu.a[0] = 0x2000;
    t.code(&[0xF600, 0x0000, 0x2200]);
    t.step();
    assert_eq!(t.cpu.a[0], 0x2010);
    assert_eq!(t.bus.read32(0x2200), 0x1011_1213);
    // abs.L,(A2)+
    t.cpu.pc = 0x1000;
    t.cpu.a[2] = 0x2300;
    t.code(&[0xF60A, 0x0000, 0x2000]);
    t.step();
    assert_eq!(t.cpu.a[2], 0x2310);
    assert_eq!(t.bus.read32(0x2300), 0x1011_1213);
    // (A0),abs.L and abs.L,(A3) leave the address registers alone.
    t.cpu.pc = 0x1000;
    t.cpu.a[0] = 0x2000;
    t.code(&[0xF610, 0x0000, 0x2400]);
    t.step();
    assert_eq!(t.cpu.a[0], 0x2000);
    assert_eq!(t.bus.read32(0x2404), 0x1415_1617);
    t.cpu.pc = 0x1000;
    t.cpu.a[3] = 0x2500;
    t.code(&[0xF61B, 0x0000, 0x2000]);
    t.step();
    assert_eq!(t.cpu.a[3], 0x2500);
    assert_eq!(t.bus.read32(0x2504), 0x1415_1617);
}

#[test]
fn move16_is_not_privileged_but_cinv_cpush_pflush_ptest_are() {
    for ir in [0xF4D8u16, 0xF4F8, 0xF508, 0xF518, 0xF548, 0xF568] {
        let mut t = T::new();
        t.bus.write32(8 * 4, 0x3000);
        t.cpu.set_ssp(0xF000);
        t.cpu.set_sr(0);
        t.code(&[ir]);
        t.step();
        assert_eq!(t.cpu.pc, 0x3000, "{ir:04X} in user mode");
    }
    let mut t = T::new();
    t.cpu.set_ssp(0xF000);
    t.cpu.set_sr(0);
    t.cpu.a[0] = 0x2000;
    t.cpu.a[1] = 0x2100;
    t.code(&[0xF620, 0x9000]);
    t.step();
    assert_eq!(t.cpu.pc, 0x1004, "MOVE16 runs in user mode");
    // In supervisor mode CINVA, CPUSHA and friends just complete.
    let mut t = T::new();
    t.code(&[0xF4D8, 0xF4F8, 0xF4E8 | 3, 0xF410 | 0x40]);
    t.step().step().step().step();
    assert_eq!(t.cpu.pc, 0x1008);
    // Scope 0 does not exist.
    let mut t = T::new();
    t.bus.write32(4 * 4, 0x3000);
    t.code(&[0xF400 | 0x40]);
    t.step();
    assert_eq!(t.cpu.pc, 0x3000);
}

#[test]
fn a_three_level_walk_translates_with_4k_pages_and_sets_u_and_m() {
    let mut t = T::new();
    t.map(0x0000_0000, 0x0000_0000, 0);
    t.map(0x4000_0000, 0x0008_0000, 0);
    t.map(0x4000_1000, 0x0008_5000, 0);
    t.enable(false);
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    assert_eq!(m.translate(bus, 0x4000_0123, 5, false), Ok(0x0008_0123));
    assert_eq!(m.translate(bus, 0x4000_1FFC, 5, false), Ok(0x0008_5FFC));
    assert_eq!(m.walks, 2);
    // Cached: no more walks.
    assert_eq!(m.translate(bus, 0x4000_0FFF, 5, false), Ok(0x0008_0FFF));
    assert_eq!(m.walks, 2);
    // A read set U in the page descriptor but not M; a write sets M.
    let (_, w) = m.test(bus, 0x4000_0000, 5, false);
    assert_eq!(bus.read32(w.last_desc) & 0x18, 0x08, "used, not modified");
    assert_eq!(m.translate(bus, 0x4000_0004, 5, true), Ok(0x0008_0004));
    assert_eq!(bus.read32(w.last_desc) & 0x18, 0x18);
    // An unmapped page.
    assert_eq!(m.translate(bus, 0x4000_2000, 5, false), Err(Fault::Invalid));
}

#[test]
fn eight_kb_pages_use_a_five_bit_page_index() {
    let mut t = T::new();
    t.cpu.mmu.tc = 0x4000;
    t.map(0x2000_0000, 0x000A_0000, 0);
    t.map(0x2000_2000, 0x000C_0000, 0);
    t.enable(true);
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    assert_eq!(m.translate(bus, 0x2000_1FFF, 5, false), Ok(0x000A_1FFF));
    assert_eq!(m.translate(bus, 0x2000_2010, 5, false), Ok(0x000C_0010));
}

#[test]
fn write_protect_supervisor_and_indirect_descriptors() {
    let mut t = T::new();
    t.map(0x1000_0000, 0x0009_0000, 4); // W
    t.map(0x1000_1000, 0x0009_1000, 0x80); // S
    t.map(0x1000_2000, 0x0009_2000, 0);
    t.enable(false);
    // Turn the third page into an indirect descriptor pointing at 0x7_0000.
    let (_, w) = {
        let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
        m.test(bus, 0x1000_2000, 5, false)
    };
    t.bus.write32(0x7_0000, 0x000B_0000 | 1);
    t.bus.write32(w.last_desc, 0x7_0000 | 2);
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    assert_eq!(m.translate(bus, 0x1000_0010, 5, false), Ok(0x0009_0010));
    assert_eq!(
        m.translate(bus, 0x1000_0010, 5, true),
        Err(Fault::WriteProtect)
    );
    assert_eq!(m.translate(bus, 0x1000_1010, 5, false), Ok(0x0009_1010));
    assert_eq!(
        m.translate(bus, 0x1000_1010, 1, false),
        Err(Fault::Supervisor)
    );
    assert_eq!(m.translate(bus, 0x1000_2018, 5, true), Ok(0x000B_0018));
    assert_eq!(
        bus.read32(0x7_0000) & 0x18,
        0x18,
        "U and M land in the real descriptor"
    );
}

#[test]
fn user_and_supervisor_use_their_own_root_pointers() {
    let mut t = T::new();
    t.map(0x3000_0000, 0x000D_0000, 0);
    t.enable(false);
    // The user root pointer gets an empty table.
    t.cpu.mmu.write_reg040(0x806, 0x6_0000).unwrap();
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    assert_eq!(m.translate(bus, 0x3000_0000, 5, false), Ok(0x000D_0000));
    assert_eq!(m.translate(bus, 0x3000_0000, 1, false), Err(Fault::Invalid));
}

#[test]
fn transparent_windows_split_instruction_and_data_and_user_and_supervisor() {
    let mut t = T::new();
    t.enable(false);
    // DTT0: $40xxxxxx, supervisor only. ITT0: $50xxxxxx, both modes, write protected.
    t.cpu
        .mmu
        .write_reg040(0x006, 0x4000_0000 | 0x8000 | 0x2000)
        .unwrap();
    t.cpu
        .mmu
        .write_reg040(0x004, 0x5000_0000 | 0x8000 | 0x6000 | 4)
        .unwrap();
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    assert_eq!(m.translate(bus, 0x4012_3456, 5, false), Ok(0x4012_3456));
    assert!(
        m.translate(bus, 0x4012_3456, 1, false).is_err(),
        "user mode misses the window"
    );
    assert!(
        m.translate(bus, 0x4012_3456, 6, false).is_err(),
        "an instruction fetch uses ITT"
    );
    assert_eq!(m.translate(bus, 0x5000_0100, 6, false), Ok(0x5000_0100));
    assert!(
        m.translate(bus, 0x5000_0100, 6, true).is_err(),
        "W protects the window"
    );
    let (sr, _) = m.test(bus, 0x4012_3456, 5, false);
    assert_eq!(sr & 2, 2, "T");
    // A mask of $0F covers $40-$4F.
    m.write_reg040(0x007, 0x4000_0000 | 0x0F_0000 | 0x8000 | 0x4000)
        .unwrap();
    assert_eq!(m.translate(bus, 0x4F00_0000, 1, false), Ok(0x4F00_0000));
}

fn mmusr(t: &mut T) -> u32 {
    let pc = t.cpu.pc;
    t.cpu.pc = 0x2000;
    t.bus.write16(0x2000, 0x4E7A);
    t.bus.write16(0x2002, 0x1805); // MOVEC MMUSR,D1
    t.cpu.step(&mut t.bus);
    t.cpu.pc = pc;
    t.cpu.d[1]
}

#[test]
fn pflush_drops_atc_entries_and_ptest_fills_the_mmusr() {
    let mut t = T::new();
    t.map(0x4000_0000, 0x0008_0000, 0x400 | 0x200 | 0x60); // G, U1, CM
    t.map(0x4000_1000, 0x0008_1000, 0);
    for p in 0..3u32 {
        t.map(p << 12, p << 12, 0); // the code and the scratch instruction
    }
    t.enable(false);
    // PTESTR (A0) with DFC = 5.
    t.cpu.dfc = 5;
    t.cpu.a[0] = 0x4000_0123;
    t.code(&[0xF568]);
    t.step();
    let sr = mmusr(&mut t);
    assert_eq!(sr & 0xFFFF_F000, 0x0008_0000, "physical page");
    assert_eq!(sr & 1, 1, "resident");
    assert_eq!(sr & 0x400, 0x400, "global");
    assert_eq!(sr & 0x200, 0x200, "U1");
    assert_eq!(sr & 0x60, 0x60, "cache mode");
    // A page that is not there: R clear.
    t.cpu.pc = 0x1000;
    t.cpu.a[0] = 0x4000_5000;
    t.step();
    assert_eq!(mmusr(&mut t) & 1, 0);
    // Fill the ATC, then PFLUSH (A0) and PFLUSHAN / PFLUSHA.
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    m.translate(bus, 0x4000_0000, 5, false).unwrap();
    m.translate(bus, 0x4000_1000, 5, false).unwrap();
    let walks = m.walks;
    m.translate(bus, 0x4000_0000, 5, false).unwrap();
    assert_eq!(m.walks, walks, "cached");
    t.cpu.pc = 0x1000;
    t.cpu.a[0] = 0x4000_1000;
    t.code(&[0xF508]); // PFLUSH (A0)
    t.step();
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    m.translate(bus, 0x4000_0000, 5, false).unwrap();
    assert_eq!(m.walks, walks, "other page still cached");
    m.translate(bus, 0x4000_1000, 5, false).unwrap();
    assert_eq!(m.walks, walks + 1, "flushed page walks again");
    // PFLUSHAN keeps the global page.
    t.cpu.pc = 0x1000;
    t.code(&[0xF510]);
    t.step();
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    let walks = m.walks;
    m.translate(bus, 0x4000_0000, 5, false).unwrap();
    assert_eq!(m.walks, walks, "global entry kept");
    m.translate(bus, 0x4000_1000, 5, false).unwrap();
    assert_eq!(m.walks, walks + 1);
    t.cpu.pc = 0x1000;
    t.code(&[0xF518]);
    t.step();
    let (bus, m) = (&mut t.bus, &mut t.cpu.mmu);
    let walks = m.walks;
    m.translate(bus, 0x4000_0000, 5, false).unwrap();
    assert_eq!(m.walks, walks + 1, "PFLUSHA drops global entries too");
}

#[test]
fn a_page_fault_makes_a_format_7_frame_and_rte_restarts_the_instruction() {
    let mut t = T::new();
    for p in 0..0x10u32 {
        t.map(p << 12, p << 12, 0);
    }
    t.bus.write32(2 * 4, 0x3000); // access error vector
    t.enable(false);
    t.code(&[0x2039, 0x4000, 0x0010]); // MOVE.L $40000010,D0
    t.cpu.d[0] = 0x1111_1111;
    t.step();
    assert_eq!(t.cpu.pc, 0x3000);
    // Sixty bytes: SR, PC (the instruction), format/vector, EA, SSW, ..., FA.
    let sp = t.cpu.a[7];
    assert_eq!(sp, 0xF000 - 60);
    assert_eq!(t.bus.read16(sp + 6) >> 12, 7);
    assert_eq!(t.bus.read16(sp + 6) & 0xFFF, 8);
    assert_eq!(t.bus.read32(sp + 2), 0x1000, "restart at the instruction");
    assert_eq!(t.bus.read32(sp + 8), 0x4000_0010, "effective address");
    let ssw = t.bus.read16(sp + 12);
    assert_eq!(ssw & 0x0100, 0x0100, "read");
    assert_eq!(ssw & 0x0400, 0x0400, "ATC fault");
    assert_eq!(ssw & 7, 5, "supervisor data");
    assert_eq!(t.bus.read32(sp + 20), 0x4000_0010, "fault address");
    assert_eq!(t.cpu.d[0], 0x1111_1111, "nothing was loaded");
    // The handler maps the page and returns: the load now works.
    t.map(0x4000_0000, 0x0006_0000, 0);
    t.bus.write32(0x6_0010, 0xCAFE_F00D);
    t.cpu.mmu.flush_all040();
    t.bus.write16(0x3000, 0x4E73); // RTE
    t.step();
    assert_eq!((t.cpu.pc, t.cpu.a[7]), (0x1000, 0xF000));
    t.step();
    assert_eq!(t.cpu.d[0], 0xCAFE_F00D);
    assert_eq!(t.cpu.pc, 0x1006);
}

fn fp_op(t: &mut T, ext: u16) {
    t.cpu.pc = 0x1000;
    t.bus.write16(0x1000, 0xF200);
    t.bus.write16(0x1002, ext);
    t.cpu.step(&mut t.bus);
}

/// Run one instruction of `words` at 0x1000.
fn one(t: &mut T, words: &[u16]) {
    t.cpu.pc = 0x1000;
    for (i, w) in words.iter().enumerate() {
        t.bus.write16(0x1000 + 2 * i as u32, *w);
    }
    t.cpu.step(&mut t.bus);
}

/// FSAVE and FRESTORE in the 68040's frame format: a null frame before
/// the FPU is used, then the 4-byte idle frame (version $41, size 0), not
/// the 68882's ($1F38 and a 56-byte body); FRESTORE steps over the 68040's
/// unimplemented-instruction frame ($30 bytes) by its size byte.
#[test]
fn fsave_writes_the_68040_s_own_frames() {
    let read32 =
        |t: &mut T, a: u32| u32::from(t.bus.read16(a)) << 16 | u32::from(t.bus.read16(a + 2));
    let mut t = T::new();
    t.cpu.fpu = Fpu::attached();
    t.cpu.a[0] = 0x2100;
    one(&mut t, &[0xF320]); // FSAVE -(A0)
    assert_eq!(
        (t.cpu.a[0], read32(&mut t, 0x20FC)),
        (0x20FC, 0),
        "null frame"
    );
    t.cpu.fpu.fp[2] = Ext::from_f64(2.5);
    t.cpu.fpu.used = true;
    t.cpu.a[0] = 0x2100;
    one(&mut t, &[0xF320]);
    assert_eq!(t.cpu.a[0], 0x20FC, "the idle frame is one long word");
    assert_eq!(read32(&mut t, 0x20FC), 0x4100_0000);
    one(&mut t, &[0xF358]); // FRESTORE (A0)+
    assert_eq!(t.cpu.a[0], 0x2100);
    assert!(t.cpu.fpu.used && t.cpu.fpu.fp[2].to_f64() == 2.5);
    // An unimplemented-instruction frame: header and $30 bytes.
    t.bus.write16(0x3000, 0x4130);
    t.bus.write16(0x3002, 0);
    t.cpu.a[1] = 0x3000;
    one(&mut t, &[0xF359]); // FRESTORE (A1)+
    assert_eq!(t.cpu.a[1], 0x3034);
    // A null frame resets the FPU.
    t.bus.write16(0x3100, 0);
    t.bus.write16(0x3102, 0);
    t.cpu.a[1] = 0x3100;
    one(&mut t, &[0xF359]);
    assert!(!t.cpu.fpu.used && t.cpu.fpu.fp[2].is_nan());
}

#[test]
fn the_68040_fpu_has_single_and_double_rounding_opcodes() {
    let mut t = T::new();
    t.cpu.fpu = Fpu::attached();
    // FDIV, FSDIV, FDDIV: FP1 / FP0 -> FP1.
    let mut results = Vec::new();
    for op in [0x20u16, 0x60, 0x64] {
        t.cpu.fpu.fp[0] = Ext::from_f64(3.0);
        t.cpu.fpu.fp[1] = Ext::from_f64(1.0);
        fp_op(&mut t, (1 << 7) | op);
        results.push(t.cpu.fpu.fp[1].to_f64());
    }
    assert_eq!(results[1], f64::from(1.0f32 / 3.0));
    assert_eq!(results[2], 1.0 / 3.0);
    assert_ne!(results[1], results[2], "single rounding is visible");
    // FSADD: 16777216 + 1 is not representable in single precision.
    t.cpu.fpu.fp[0] = Ext::from_f64(1.0);
    t.cpu.fpu.fp[1] = Ext::from_f64(16_777_216.0);
    fp_op(&mut t, (1 << 7) | 0x62);
    assert_eq!(t.cpu.fpu.fp[1].to_f64(), 16_777_216.0);
    t.cpu.fpu.fp[0] = Ext::from_f64(1.0);
    t.cpu.fpu.fp[1] = Ext::from_f64(16_777_216.0);
    fp_op(&mut t, (1 << 7) | 0x66); // FDADD
    assert_eq!(t.cpu.fpu.fp[1].to_f64(), 16_777_217.0);
    // FSMOVE .. FDSUB, register to register (one-operand forms read FP1).
    for (op, a, b, want) in [
        (0x40u16, 0.0, 2.5, 2.5),
        (0x44, 0.0, 2.5, 2.5),
        (0x41, 0.0, 16.0, 4.0),
        (0x45, 0.0, 16.0, 4.0),
        (0x58, 0.0, -2.0, 2.0),
        (0x5C, 0.0, -2.0, 2.0),
        (0x5A, 0.0, 2.0, -2.0),
        (0x5E, 0.0, 2.0, -2.0),
        (0x63, 3.0, 4.0, 12.0),
        (0x67, 3.0, 4.0, 12.0),
        (0x68, 3.0, 10.0, 7.0),
        (0x6C, 3.0, 10.0, 7.0),
    ] {
        t.cpu.fpu.fp[0] = Ext::from_f64(a);
        t.cpu.fpu.fp[1] = Ext::from_f64(b);
        let one_operand = matches!(op, 0x40 | 0x44 | 0x41 | 0x45 | 0x58 | 0x5C | 0x5A | 0x5E);
        let src: u16 = if one_operand { 1 } else { 0 };
        fp_op(&mut t, (src << 10) | (1 << 7) | op);
        assert_eq!(t.cpu.fpu.fp[1].to_f64(), want, "opcode {op:02X}");
    }
}

/// The instructions a real 68040 leaves to the FPSP (transcendentals,
/// FREM, FMOD, FSCALE, FGETEXP, FMOVECR) are carried out by the core as on
/// a 68030 with a 68882: same results, no exception. (A plain F-line
/// exception there was a system error 10 in Mac OS 8's Finder: the
/// Quadra's ROM answers only the 68040's own format-2 frame.)
#[test]
fn the_68040_runs_the_instructions_a_real_one_leaves_to_the_fpsp() {
    let run = |variant: Variant, ext: u16| {
        let mut t = T::new();
        t.cpu = Cpu::with_variant(variant);
        t.cpu.set_sr(regs::S);
        t.cpu.a[7] = 0xF000;
        t.cpu.fpu = Fpu::attached();
        t.bus.write32(11 * 4, 0x3000);
        t.cpu.fpu.fp[0] = Ext::from_f64(0.5);
        fp_op(&mut t, ext);
        assert_eq!(t.cpu.pc, 0x1004, "{ext:04X} runs to the next instruction");
        t.cpu.fpu.fp[0].to_f64()
    };
    for op in [
        0x0Eu16, 0x0F, 0x10, 0x14, 0x1D, 0x1E, 0x1F, 0x21, 0x25, 0x26,
    ] {
        assert_eq!(
            run(Variant::M68040, op),
            run(Variant::M68030, op),
            "opcode {op:02X}"
        );
    }
    // FMOVECR #0,FP0: pi.
    assert_eq!(run(Variant::M68040, 0x5C00), core::f64::consts::PI);
    assert_eq!(run(Variant::M68040, 0x0E), libm::sin(0.5), "FSIN");
}

#[test]
fn the_other_families_are_unaffected() {
    let c = Cpu::with_variant(Variant::M68030);
    assert!(!c.mmu.m040 && !c.is_040());
    let c = Cpu::new();
    assert!(!c.mmu.m040 && !c.is_020());
    assert!(Cpu::with_variant(Variant::M68040).is_020());
    // A reset keeps the 68040 and its MMU flavour.
    let mut t = T::new();
    t.bus.write32(0, 0x9000);
    t.bus.write32(4, 0x1000);
    t.cpu.reset(&mut t.bus);
    assert!(t.cpu.is_040() && t.cpu.mmu.m040);
}

/// MOVE from CCR (`$42C0`, 68010 and later): the condition codes as a word
/// with a zero high byte, to a register or to memory, in user mode too and
/// with the codes left as they were. Mac OS 8's start-up code uses it.
#[test]
fn move_from_ccr_stores_the_condition_codes_as_a_word() {
    let mut t = T::new();
    t.cpu.d[2] = 0xFFFF_FFFF;
    t.cpu.a[0] = 0x2000;
    t.bus.write16(0x2000, 0xFFFF);
    // MOVE #$15,CCR; MOVE CCR,D2; MOVE CCR,(A0)
    t.code(&[0x44FC, 0x0015, 0x42C2, 0x42D0]);
    t.step();
    t.step();
    assert_eq!(t.cpu.d[2], 0xFFFF_0015, "the low word of D2");
    t.step();
    assert_eq!(t.bus.read16(0x2000), 0x0015);
    assert_eq!(t.cpu.sr() & 0x1F, 0x15, "the codes are unchanged");
}
