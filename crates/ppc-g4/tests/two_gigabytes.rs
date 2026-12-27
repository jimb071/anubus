//! The Sawtooth with its most memory, 2 GB (four 512 MB DIMMs): Mac OS X
//! 10.2 and Mac OS 9.2.2 started from copies of their disks, and what each
//! makes of the memory.
//!
//! - Mac OS X: the kernel's `mem_size` and `max_mem` (found by name in the
//!   disk's `mach_kernel`; the kernel's addresses are physical ones) once
//!   the Setup Assistant is up. Needs `G4_OSX_HD` (default
//!   `disks/G4_OSX_10.2_Setup.hda`).
//! - Mac OS 9.2.2: the nanokernel's NKSystemInfo at the desktop (physical,
//!   usable and logical memory): all 2 GB seen, 1.5 GB used, the Mac OS's
//!   ceiling. Needs `G4_MACOS922_HD` (default
//!   `disks/G4_9.2.2_Sparse_2047MB_ID0.hda`).
//!
//! Both need the boot ROM (`G4_ROM`) and a release build, and are skipped
//! without them.

use mac_core::hfs_read::{Disk, Volume};
use std::path::PathBuf;

fn path(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var).map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(default)
        },
        PathBuf::from,
    )
}

const MB: usize = 1 << 20;

/// A machine with 2 GB, the ROM and the Rage 128, starting from a copy of
/// `disk` (in `dir`).
fn machine(
    rom: &[u8],
    disk: &std::path::Path,
    dir: &mac_core::fixtures::ScratchDir,
) -> ppc_g4::Sawtooth {
    let copy = dir.join("disk.hda");
    mac_core::fixtures::copy(disk, &copy).expect("copy the disk image");
    let mut m = ppc_g4::Sawtooth::new(2048);
    assert_eq!(m.bus.ram.len(), 2048 * MB);
    m.bus.mips = 100;
    assert!(m.load_rom(rom));
    m.bus.attach_rage128_as(0x524C);
    match mac_core::sparse::SparseImage::open(&copy) {
        Ok(s) => m.attach_sparse_disk(0, 0, s),
        Err(_) => m.attach_disk(0, 0, std::fs::read(&copy).unwrap()),
    }
    m
}

/// The value of each named symbol in a Mach-O file (thin, big-endian, as
/// Mac OS X 10.2's PowerPC kernel is).
fn symbols(macho: &[u8], names: &[&str]) -> Vec<Option<u32>> {
    let be = |o: usize| u32::from_be_bytes(macho[o..o + 4].try_into().unwrap());
    assert_eq!(be(0), 0xFEED_FACE, "a 32-bit big-endian Mach-O");
    let (ncmds, mut at) = (be(16), 28);
    let mut found = vec![None; names.len()];
    for _ in 0..ncmds {
        let (cmd, size) = (be(at), be(at + 4) as usize);
        if cmd == 2 {
            // LC_SYMTAB: symoff, nsyms, stroff, strsize.
            let (symoff, nsyms, stroff) = (
                be(at + 8) as usize,
                be(at + 12) as usize,
                be(at + 16) as usize,
            );
            for i in 0..nsyms {
                let n = symoff + i * 12;
                let s = stroff + be(n) as usize;
                let end = macho[s..].iter().position(|b| *b == 0).unwrap_or(0);
                let name = &macho[s..s + end];
                for (k, want) in names.iter().enumerate() {
                    if name == want.as_bytes() {
                        found[k] = Some(be(n + 8));
                    }
                }
            }
        }
        at += size;
    }
    found
}

/// `/mach_kernel` from the disk's HFS Plus volume.
fn kernel(disk: &std::path::Path) -> Vec<u8> {
    let image: Box<dyn Disk> = match mac_core::sparse::SparseImage::open_read_only(disk) {
        Ok(s) => Box::new(s),
        Err(_) => Box::new(mac_core::hfs_read::FileDisk::open(disk).expect("the disk")),
    };
    let part = mac_core::partition::volumes(image.as_ref())
        .into_iter()
        .find(|p| {
            p.kind.eq_ignore_ascii_case("Apple_HFS") || p.kind.eq_ignore_ascii_case("Apple_HFSX")
        })
        .expect("an HFS volume");
    let v = Volume::open_at(image.as_ref(), part.start, part.len).expect("the volume");
    let e = v
        .entries()
        .iter()
        .find(|e| !e.dir && v.path(e) == ["mach_kernel"])
        .expect("/mach_kernel");
    v.read(e, false).expect("its data")
}

fn ram32(m: &ppc_g4::Sawtooth, pa: u32) -> u32 {
    let i = pa as usize;
    u32::from_be_bytes(m.bus.ram[i..i + 4].try_into().unwrap())
}

/// The Setup Assistant's Welcome page (as `mac_os_x.rs` finds it): the
/// white page, the blue strip on the left, the black title.
fn setup_assistant(m: &ppc_g4::Sawtooth) -> bool {
    let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) else {
        return false;
    };
    let at = |x: u32, y: u32| px[(y * w + x) as usize] & 0xFF_FFFF;
    let count = |xs: std::ops::Range<u32>, ys: std::ops::Range<u32>, f: &dyn Fn(u32) -> bool| {
        ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| f(at(x, y)))
            .count() as u32
    };
    let (r, b) = (|p: u32| p >> 16 & 0xFF, |p: u32| p & 0xFF);
    let page = count(w / 4..w * 49 / 50, h * 7 / 10..h * 9 / 10, &|p| {
        p == 0xFF_FFFF
    });
    let film = count(0..w * 3 / 16, 0..h, &|p| b(p) > r(p) + 60);
    let title = count(w / 4..w / 2, h / 24..h / 8, &|p| p < 0x30_3030);
    page * 100 > (w * 73 / 100) * (h / 5) * 99 && film * 10 > (w * 3 / 16) * h * 8 && title > 300
}

/// Mac OS 9's menu bar (as `mac_os_hd.rs` finds it): its bottom rule
/// across the screen under its light grey.
fn menu_bar(m: &ppc_g4::Sawtooth) -> bool {
    let Some((w, _, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) else {
        return false;
    };
    let row = |y: u32| &px[(y * w) as usize..((y + 1) * w) as usize];
    let light = |p: u32| (0..3).all(|k| (p >> (8 * k)) & 0xFF > 0xA0);
    row(19)
        .iter()
        .filter(|&&p| p & 0xFF_FFFF < 0x30_3030)
        .count()
        > (w as usize) * 95 / 100
        && row(2).iter().filter(|&&p| light(p)).count() > (w as usize) * 90 / 100
}

#[test]
fn mac_os_x_10_2_sees_two_gigabytes() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = path("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom");
    let disk = path("G4_OSX_HD", "disks/G4_OSX_10.2_Setup.hda");
    if !mac_core::fixtures::exists(&rom) || !mac_core::fixtures::exists(&disk) {
        return;
    }
    let names = ["_mem_size", "_max_mem", "_mem_actual", "_sane_size"];
    let syms = symbols(&kernel(&disk), &names);
    eprintln!(
        "kernel symbols: {:x?}",
        names.iter().zip(&syms).collect::<Vec<_>>()
    );
    let mem_size = syms[0].expect("_mem_size in the kernel");
    let dir = mac_core::fixtures::ScratchDir::new("g4osx2gb");
    let mut m = machine(&mac_core::fixtures::read(&rom).unwrap(), &disk, &dir);
    m.bus.attach_firewire();
    m.attach_cdrom(1, 0, None);
    let mut at = 0;
    while ram32(&m, mem_size) == 0 || !setup_assistant(&m) {
        assert!(at < 40_000, "no Setup Assistant after {at} M instructions");
        m.run(250_000_000);
        at += 250;
    }
    for (name, addr) in names.iter().zip(&syms) {
        if let Some(a) = addr {
            eprintln!(
                "{name} = {:#x} ({} MB)",
                ram32(&m, *a),
                ram32(&m, *a) as usize / MB
            );
        }
    }
    eprintln!("the Setup Assistant after {at} M instructions");
    assert_eq!(
        ram32(&m, mem_size) as usize,
        2048 * MB,
        "the kernel's mem_size"
    );
}

#[test]
fn mac_os_9_2_2_starts_with_two_gigabytes() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = path("G4_ROM", "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom");
    let disk = path("G4_MACOS922_HD", "disks/G4_9.2.2_Sparse_2047MB_ID0.hda");
    if !mac_core::fixtures::exists(&rom) || !mac_core::fixtures::exists(&disk) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("g4os9-2gb");
    let mut m = machine(&mac_core::fixtures::read(&rom).unwrap(), &disk, &dir);
    let mut at = 0u64;
    let mut tries = 0;
    while !menu_bar(&m) || at < 7_000 {
        assert!(
            at < 60_000,
            "no desktop after {at} M instructions (restarts {})",
            m.resets
        );
        m.run(250_000_000);
        at += 250;
        if at > 7_000 && at.is_multiple_of(1_000) && !menu_bar(&m) && tries < 20 {
            m.usb_type("\r");
            tries += 1;
        }
    }
    m.run(4_000_000_000);
    // The nanokernel's memory figures, read through the processor's
    // translation while the Mac OS runs with data translation on (in the
    // nanokernel it is off, and these logical addresses mean nothing).
    let mut n = 0;
    while m.cpu.msr & 0x10 == 0 {
        assert!(n < 100_000, "data translation never on");
        m.run(1_000);
        n += 1;
    }
    let byte = |ea: u32| -> u8 {
        m.cpu
            .translate_peek(ea, ppc_core::Access::Read, |pa| {
                (0..4).fold(0, |v, k| {
                    v << 8 | u32::from(m.bus.peek8(pa + k).unwrap_or(0))
                })
            })
            .and_then(|pa| m.bus.peek8(pa))
            .unwrap_or(0)
    };
    let long = |ea: u32| (0..4).fold(0u32, |v, k| v << 8 | u32::from(byte(ea + k)));
    // `0x5FFF_EFF0` points to NKSystemInfo: PhysicalMemorySize,
    // UsableMemorySize, LogicalMemorySize, HashTableSize.
    let info = long(0x5FFF_EFF0);
    let [physical, usable, logical, hash] = [0, 4, 8, 12].map(|o| long(info + o) as usize);
    eprintln!(
        "after {at} M instructions: physical {physical:#x}, usable {usable:#x}, logical {logical:#x}, hash table {hash:#x}"
    );
    // All 2 GB are seen (less the pages the nanokernel keeps), and the Mac
    // OS uses its most, 1.5 GB.
    assert!(
        physical > 2047 * MB && physical <= 2048 * MB,
        "physical {physical:#x}"
    );
    assert!(
        usable > 1535 * MB && usable <= 1536 * MB,
        "usable {usable:#x}"
    );
    assert!(logical <= 1536 * MB, "logical {logical:#x}");
}
