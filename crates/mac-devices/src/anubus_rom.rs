//! The Anubus Virtual Display's expansion ROM, made here: one Open Firmware
//! image whose FCode names the card's node (`ANBS,AnubusGfx`, a `display`),
//! gives it its `reg` property and, in `driver,AAPL,MacOS,PowerPC`, a Mac OS
//! driver.
//!
//! The driver is a native driver (`ndrv`) in a PEF container with almost
//! nothing in it. Its two routines, `DoDriverIO` and the card's interrupt
//! handler, are one loop: save the arguments in the stack frame, then
//! execute an instruction no PowerPC has ([`CALL`], primary opcode 6). The
//! emulator takes it (`ppc_core::Bus::emulator_call`) and the card's model
//! does the work in Rust ([`crate::anubus_ndrv`]), reading and writing the
//! caller's parameter block in guest memory. It answers either "return
//! this" (`r12` zero, the result in `r3`) or "call this Mac OS routine
//! with these arguments and come back" (`r12` the routine's transition
//! vector, `r3` up the arguments): that is how the driver completes a
//! command (`IOCommandIsComplete`), makes its vertical blanking service
//! (`VSLNewInterruptService`), installs its interrupt handler and, in the
//! handler, runs the Mac OS's vertical blanking tasks
//! (`VSLDoInterruptService`). So the guest's side never changes, and what
//! the driver does and answers is ordinary code here.
//!
//! The container: a code section (the loop), a data section (the two
//! routines' transition vectors, the pointers to the imported routines the
//! loader fills in, `TheDriverDescription`, a linear gamma table for
//! `cscGetGamma`, and room the model uses for the Mac OS's answers), and
//! the loader section (three imported libraries, six symbols, two
//! relocation instructions, two exports). The layout was checked field by
//! field against the drivers in two real cards' ROMs.

use crate::anubus_gfx::{CLASS, DEVICE, MMIO_SIZE, VENDOR, VRAM_BYTES};

/// The instruction the driver executes to call the card's model: primary
/// opcode 6, which the 750 and 7400 do not have.
pub const CALL: u32 = 0x1841_4E58;
/// The node's name, and the name the driver description is matched by.
pub const NAME: &str = "ANBS,AnubusGfx";
/// The Mac OS driver's name (a Device Manager name starts with a dot).
pub const DRIVER_NAME: &str = ".Display_Video_Anubus";
/// The ROM's size (a power of two).
pub const ROM_BYTES: usize = 0x1000;

/// Offsets in the driver's data section (the routines' TOC, `r2`).
pub mod data {
    /// `DoDriverIO`'s transition vector: code address, TOC.
    pub const TVECTOR: u32 = 0x00;
    /// The interrupt handler's transition vector.
    pub const TVECTOR_ISR: u32 = 0x08;
    /// The pointers to the imported routines' transition vectors, in
    /// [`super::IMPORTS`]' order.
    pub const IMPORTS: u32 = 0x10;
    /// `TheDriverDescription` (128 bytes).
    pub const DESCRIPTION: u32 = 0x28;
    /// A `GammaTbl`: one channel of 256 bytes, each its own index.
    pub const GAMMA: u32 = 0xA8;
    pub const GAMMA_BYTES: u32 = 12 + 256;
    /// Room for the model, zero in the container: the device's
    /// `RegEntryID` (16 bytes), copied from `kInitializeCommand`.
    pub const ENTRY: u32 = 0x1B4;
    /// The vertical blanking service's `InterruptServiceID`.
    pub const SERVICE: u32 = 0x1C4;
    /// The node's `driver-ist` property (three interrupt set members) and,
    /// after it, its size.
    pub const IST: u32 = 0x1C8;
    pub const IST_SIZE: u32 = 0x1E0;
    /// `GetInterruptFunctions`' answers: the reference constant, the
    /// handler there was, the enabler and the disabler.
    pub const REF_CON: u32 = 0x1E4;
    pub const OLD_HANDLER: u32 = 0x1E8;
    pub const ENABLER: u32 = 0x1EC;
    pub const DISABLER: u32 = 0x1F0;
    /// The property's name, a C string the model writes.
    pub const IST_NAME: u32 = 0x1F4;
    pub const SIZE: u32 = 0x200;
}

/// The routines the driver imports, by library; a routine's index here is
/// its pointer's place from [`data::IMPORTS`].
pub const IMPORTS: [(&str, &[&str]); 3] = [
    (
        "DriverServicesLib",
        &[
            "IOCommandIsComplete",
            "GetInterruptFunctions",
            "InstallInterruptFunctions",
        ],
    ),
    ("NameRegistryLib", &["RegistryPropertyGet"]),
    (
        "VideoServicesLib",
        &["VSLNewInterruptService", "VSLDoInterruptService"],
    ),
];

/// Where in the data section the pointer to the imported routine `name`
/// is.
pub fn import(name: &str) -> u32 {
    let at = IMPORTS
        .iter()
        .flat_map(|l| l.1.iter())
        .position(|n| *n == name)
        .expect("an imported routine");
    data::IMPORTS + 4 * at as u32
}

/// The routines' stack frame (96 bytes), from the stack pointer at
/// [`CALL`]: the arguments `r3`-`r7` as they came, the step the model has
/// reached (zero at entry; the model's to keep), and which routine this
/// is.
pub mod frame {
    pub const ARGS: u32 = 56;
    pub const STEP: u32 = 76;
    /// 0 `DoDriverIO`, 1 the interrupt handler.
    pub const ROUTINE: u32 = 80;
}

/// The interrupt handler's offset in the code section.
pub const ISR_ENTRY: u32 = 8;

/// The code section. `DoDriverIO(addressSpaceID, ioCommandID,
/// ioCommandContents, ioCommandCode, ioCommandKind)` starts at 0 and the
/// interrupt handler (`member`, `refCon`, `count`) at [`ISR_ENTRY`]; both
/// save their arguments in the frame and loop on [`CALL`], calling the
/// routine the model names in `r12` until it names none.
pub fn code() -> Vec<u32> {
    vec![
        0x3960_0000, // li r11, 0             DoDriverIO
        0x4800_0008, // b +8
        0x3960_0001, // li r11, 1             the interrupt handler
        0x7C08_02A6, // mflr r0
        0x9001_0008, // stw r0, 8(r1)
        0x9421_FFA0, // stwu r1, -96(r1)
        0x9061_0038, // stw r3, 56(r1)
        0x9081_003C, // stw r4, 60(r1)
        0x90A1_0040, // stw r5, 64(r1)
        0x90C1_0044, // stw r6, 68(r1)
        0x90E1_0048, // stw r7, 72(r1)
        0x3800_0000, // li r0, 0
        0x9001_004C, // stw r0, 76(r1)        the step
        0x9161_0050, // stw r11, 80(r1)       the routine
        CALL,        //                       r12: a routine to call, or 0
        0x2C0C_0000, // cmpwi r12, 0
        0x4182_0020, // beq +32               done: return r3
        0x9041_0014, // stw r2, 20(r1)
        0x800C_0000, // lwz r0, 0(r12)
        0x804C_0004, // lwz r2, 4(r12)
        0x7C09_03A6, // mtctr r0
        0x4E80_0421, // bctrl
        0x8041_0014, // lwz r2, 20(r1)
        0x4BFF_FFDC, // b -36                 back to the call
        0x3821_0060, // addi r1, r1, 96
        0x8001_0008, // lwz r0, 8(r1)
        0x7C08_03A6, // mtlr r0
        0x4E80_0020, // blr
    ]
}

fn pstr31(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    let b = s.as_bytes();
    assert!(b.len() <= 31, "a Str31");
    out[0] = b.len() as u8;
    out[1..=b.len()].copy_from_slice(b);
    out
}

/// The driver's data section.
pub fn data_section() -> Vec<u8> {
    // The transition vectors and the import pointers are relocated by the
    // loader: section offsets here (the handler's place in the code).
    let mut d = vec![0u8; data::DESCRIPTION as usize];
    let isr = data::TVECTOR_ISR as usize;
    d[isr..isr + 4].copy_from_slice(&ISR_ENTRY.to_be_bytes());
    let mut put = |bytes: &[u8]| d.extend_from_slice(bytes);
    put(b"mtej"); // driverDescSignature
    put(&0u32.to_be_bytes()); // kInitialDriverDescriptor
    put(&pstr31(NAME)); // driverType.nameInfoStr
    put(&[0x01, 0x00, 0x80, 0x00]); // driverType.version 1.0
                                    // kDriverIsOpenedUponLoad | kDriverIsUnderExpertControl
    put(&6u32.to_be_bytes());
    put(&pstr31(DRIVER_NAME)); // driverOSRuntimeInfo.driverName
    put(&[0u8; 32]); // driverDescReserved
    put(&1u32.to_be_bytes()); // nServices
    put(b"ndrv"); // kServiceCategoryNdrvDriver
    put(b"vido"); // kNdrvTypeIsVideo
    put(&[0x01, 0x00, 0x00, 0x00]); // serviceVersion
                                    // GammaTbl: gVersion 0, gType 0, gFormulaSize 0, gChanCnt 1,
                                    // gDataCnt 256, gDataWidth 8, then the data.
    for v in [0u16, 0, 0, 1, 256, 8] {
        put(&v.to_be_bytes());
    }
    let ramp: Vec<u8> = (0..=255).collect();
    put(&ramp);
    assert_eq!(d.len(), (data::GAMMA + data::GAMMA_BYTES) as usize);
    d.resize(data::SIZE as usize, 0);
    d
}

/// PEF's hash of an exported symbol's name: its length in the top half.
pub fn pef_hash(name: &str) -> u32 {
    let mut h: i32 = 0;
    for &c in name.as_bytes() {
        h = (h.wrapping_shl(1).wrapping_sub(h >> 16)) ^ i32::from(c);
    }
    ((name.len() as u32) << 16) | ((h ^ (h >> 16)) as u32 & 0xFFFF)
}

/// The driver's loader section: the libraries and routines of
/// [`IMPORTS`], the data section's relocations, and the exports
/// `TheDriverDescription` (data) and `DoDriverIO` (a transition vector).
pub fn loader_section() -> Vec<u8> {
    // The string table: imports end in a zero; exports are found by the
    // length in their hash word, and end in one here all the same.
    let mut strings = Vec::new();
    let mut string = |s: &str| {
        let at = strings.len() as u32;
        strings.extend_from_slice(s.as_bytes());
        strings.push(0);
        at
    };
    // Each library: its name, its routines' count and the first one's
    // index; each routine's name.
    let mut libs_table = Vec::new();
    let mut symbols_table = Vec::new();
    for (lib, routines) in IMPORTS {
        libs_table.push((
            string(lib),
            routines.len() as u32,
            symbols_table.len() as u32,
        ));
        for r in routines {
            symbols_table.push(string(r));
        }
    }
    let exports = [
        ("TheDriverDescription", 1u32, data::DESCRIPTION),
        ("DoDriverIO", 2, data::TVECTOR),
    ];
    let export_names: Vec<u32> = exports.iter().map(|e| string(e.0)).collect();

    // Relocations of the data section, from its offset 0: two transition
    // vectors (the code section's address added to the first word of each,
    // the data section's to the second), then the imported symbols'
    // addresses in order. Each instruction's low bits are its count less
    // one.
    let relocs: [u16; 2] = [0x4601, 0x4A00 | (symbols_table.len() as u16 - 1)];

    let header = 56u32;
    let libs = header;
    let symbols = libs + 24 * libs_table.len() as u32;
    let reloc_headers = symbols + 4 * symbols_table.len() as u32;
    let reloc_instrs = reloc_headers + 12;
    let strings_at = reloc_instrs + 2 * relocs.len() as u32;
    let hash_at = (strings_at + strings.len() as u32).div_ceil(4) * 4;

    let mut l = Vec::new();
    let be = |l: &mut Vec<u8>, v: u32| l.extend_from_slice(&v.to_be_bytes());
    // The header: no main, initialisation or termination routine.
    for v in [u32::MAX, 0, u32::MAX, 0, u32::MAX, 0] {
        be(&mut l, v);
    }
    be(&mut l, libs_table.len() as u32); // importedLibraryCount
    be(&mut l, symbols_table.len() as u32); // totalImportedSymbolCount
    be(&mut l, 1); // relocSectionCount
    be(&mut l, reloc_instrs);
    be(&mut l, strings_at);
    be(&mut l, hash_at);
    be(&mut l, 0); // exportHashTablePower: one slot
    be(&mut l, exports.len() as u32);
    // Each library: name, oldImpVersion, currentVersion, its symbols'
    // count and first index, options.
    for (name, count, first) in libs_table {
        for v in [name, 0, 0, count, first, 0] {
            be(&mut l, v);
        }
    }
    // Each imported symbol: class 2 (a transition vector) and its name.
    for name in symbols_table {
        be(&mut l, 2 << 24 | name);
    }
    // The relocation header: section 1, the instructions' count and
    // offset.
    l.extend_from_slice(&1u16.to_be_bytes());
    l.extend_from_slice(&0u16.to_be_bytes());
    be(&mut l, relocs.len() as u32);
    be(&mut l, 0);
    for r in relocs {
        l.extend_from_slice(&r.to_be_bytes());
    }
    l.extend_from_slice(&strings);
    l.resize(hash_at as usize, 0);
    // The export hash table: one slot holding both, their hash words, then
    // the symbols (class and name, value, section).
    be(&mut l, (exports.len() as u32) << 18);
    for e in &exports {
        be(&mut l, pef_hash(e.0));
    }
    for (e, name) in exports.iter().zip(&export_names) {
        be(&mut l, e.1 << 24 | name);
        be(&mut l, e.2);
        l.extend_from_slice(&1u16.to_be_bytes());
    }
    l
}

/// The Mac OS driver: a PEF container.
pub fn driver() -> Vec<u8> {
    let code: Vec<u8> = code().iter().flat_map(|w| w.to_be_bytes()).collect();
    let data = data_section();
    let loader = loader_section();
    let align = |n: usize| n.div_ceil(16) * 16;
    let code_at = align(40 + 3 * 28);
    let data_at = align(code_at + code.len());
    let loader_at = align(data_at + data.len());
    let mut p = Vec::new();
    p.extend_from_slice(b"Joy!peffpwpc");
    let be = |p: &mut Vec<u8>, v: u32| p.extend_from_slice(&v.to_be_bytes());
    be(&mut p, 1); // formatVersion
    be(&mut p, 0); // dateTimeStamp
    be(&mut p, 0); // oldDefVersion
    be(&mut p, 0); // oldImpVersion
    be(&mut p, 0); // currentVersion
    p.extend_from_slice(&3u16.to_be_bytes()); // sectionCount
    p.extend_from_slice(&2u16.to_be_bytes()); // instSectionCount
    be(&mut p, 0);
    // Section headers: name (none), default address, total, unpacked and
    // packed sizes, offset in the container, kind, sharing, alignment.
    let section = |p: &mut Vec<u8>, sizes: [u32; 3], at: usize, kind: u8, share: u8| {
        be(p, u32::MAX);
        be(p, 0);
        for s in sizes {
            be(p, s);
        }
        be(p, at as u32);
        p.extend_from_slice(&[kind, share, 4, 0]);
    };
    let (c, d) = (code.len() as u32, data.len() as u32);
    // Code (kind 0, shared globally), unpacked data (kind 1, one copy a
    // process), the loader section (kind 4).
    section(&mut p, [c, c, c], code_at, 0, 4);
    section(&mut p, [d, d, d], data_at, 1, 1);
    section(&mut p, [0, 0, loader.len() as u32], loader_at, 4, 4);
    p.resize(code_at, 0);
    p.extend_from_slice(&code);
    p.resize(data_at, 0);
    p.extend_from_slice(&data);
    p.resize(loader_at, 0);
    p.extend_from_slice(&loader);
    p
}

/// FCode tokens.
mod tok {
    pub const B_LIT: u8 = 0x10;
    pub const B_STRING: u8 = 0x12;
    pub const OR: u8 = 0x24;
    pub const ZERO: u8 = 0xA5;
    pub const MY_ADDRESS: [u8; 2] = [0x01, 0x02];
    pub const MY_SPACE: [u8; 2] = [0x01, 0x03];
    pub const PROPERTY: [u8; 2] = [0x01, 0x10];
    pub const ENCODE_INT: [u8; 2] = [0x01, 0x11];
    pub const ENCODE_PLUS: [u8; 2] = [0x01, 0x12];
    pub const ENCODE_PHYS: [u8; 2] = [0x01, 0x13];
    pub const ENCODE_BYTES: [u8; 2] = [0x01, 0x15];
    pub const DEVICE_TYPE: [u8; 2] = [0x01, 0x1A];
    pub const DEVICE_NAME: [u8; 2] = [0x02, 0x01];
    pub const END0: u8 = 0x00;
}

/// The FCode program (the tokens after the header): the node's name and
/// type, `reg` (the configuration space and the two memory windows), and
/// the driver property.
pub fn fcode() -> Vec<u8> {
    let mut f = Vec::new();
    let string = |f: &mut Vec<u8>, s: &[u8]| {
        f.push(tok::B_STRING);
        f.push(s.len() as u8);
        f.extend_from_slice(s);
    };
    let lit = |f: &mut Vec<u8>, v: u32| {
        f.push(tok::B_LIT);
        f.extend_from_slice(&v.to_be_bytes());
    };
    string(&mut f, NAME.as_bytes());
    f.extend_from_slice(&tok::DEVICE_NAME);
    string(&mut f, b"display");
    f.extend_from_slice(&tok::DEVICE_TYPE);
    // reg: my-address my-space encode-phys 0 encode-int encode+ 0
    // encode-int encode+, then for each window my-address my-space
    // 0200.00xx or encode-phys encode+ 0 encode-int encode+ size
    // encode-int encode+.
    f.extend_from_slice(&tok::MY_ADDRESS);
    f.extend_from_slice(&tok::MY_SPACE);
    f.extend_from_slice(&tok::ENCODE_PHYS);
    for _ in 0..2 {
        f.push(tok::ZERO);
        f.extend_from_slice(&tok::ENCODE_INT);
        f.extend_from_slice(&tok::ENCODE_PLUS);
    }
    for (register, size) in [(0x10u32, VRAM_BYTES as u32), (0x14, MMIO_SIZE)] {
        f.extend_from_slice(&tok::MY_ADDRESS);
        f.extend_from_slice(&tok::MY_SPACE);
        lit(&mut f, 0x0200_0000 | register);
        f.push(tok::OR);
        f.extend_from_slice(&tok::ENCODE_PHYS);
        f.extend_from_slice(&tok::ENCODE_PLUS);
        f.push(tok::ZERO);
        f.extend_from_slice(&tok::ENCODE_INT);
        f.extend_from_slice(&tok::ENCODE_PLUS);
        lit(&mut f, size);
        f.extend_from_slice(&tok::ENCODE_INT);
        f.extend_from_slice(&tok::ENCODE_PLUS);
    }
    string(&mut f, b"reg");
    f.extend_from_slice(&tok::PROPERTY);
    // The driver, in strings of at most 252 bytes joined with encode+.
    for (i, chunk) in driver().chunks(252).enumerate() {
        string(&mut f, chunk);
        f.extend_from_slice(&tok::ENCODE_BYTES);
        if i > 0 {
            f.extend_from_slice(&tok::ENCODE_PLUS);
        }
    }
    string(&mut f, b"driver,AAPL,MacOS,PowerPC");
    f.extend_from_slice(&tok::PROPERTY);
    f.push(tok::END0);
    f
}

/// The card's expansion ROM.
pub fn rom() -> Vec<u8> {
    mac_core::pci_rom::build_open_firmware(VENDOR, DEVICE, CLASS, &fcode(), ROM_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn be32(b: &[u8], at: usize) -> u32 {
        u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    #[test]
    fn the_export_hash_is_pefs() {
        // The hash words of the same two names in real cards' drivers.
        assert_eq!(pef_hash("TheDriverDescription"), 0x0014_BDE0);
        assert_eq!(pef_hash("DoDriverIO"), 0x000A_D1FD);
    }

    #[test]
    fn the_rom_is_one_open_firmware_image_for_the_card() {
        let rom = rom();
        assert_eq!(rom.len(), ROM_BYTES);
        let r = mac_core::pci_rom::OptionRom::parse(&rom).expect("parses");
        let i = r.open_firmware().expect("an Open Firmware image");
        assert_eq!((i.vendor, i.device, i.class), (VENDOR, DEVICE, CLASS));
        assert!(i.last);
        let f = i.fcode.as_ref().expect("FCode");
        assert_eq!(f.computed, Some(f.checksum));
        assert!(
            f.offset + f.len as usize <= ROM_BYTES,
            "the program fits the ROM"
        );
        assert!(r.problems().is_empty(), "{:?}", r.problems());
    }

    /// Read the FCode back as Open Firmware would: the strings, the
    /// tokens between them, and the driver property's bytes.
    #[test]
    fn the_fcode_names_the_node_and_carries_the_driver_whole() {
        let f = fcode();
        let mut at = 0;
        let mut strings: Vec<Vec<u8>> = Vec::new();
        let mut tokens: Vec<u16> = Vec::new();
        let mut driver_bytes = Vec::new();
        while at < f.len() {
            match f[at] {
                0x12 => {
                    let n = usize::from(f[at + 1]);
                    let s = f[at + 2..at + 2 + n].to_vec();
                    at += 2 + n;
                    if f[at..at + 2] == tok::ENCODE_BYTES {
                        driver_bytes.extend_from_slice(&s);
                    } else {
                        strings.push(s);
                    }
                }
                0x10 => {
                    tokens.push(0x10);
                    at += 5;
                }
                0x01 | 0x02 => {
                    tokens.push(u16::from(f[at]) << 8 | u16::from(f[at + 1]));
                    at += 2;
                }
                t => {
                    tokens.push(u16::from(t));
                    at += 1;
                }
            }
        }
        assert_eq!(
            strings,
            [
                b"ANBS,AnubusGfx".to_vec(),
                b"display".to_vec(),
                b"reg".to_vec(),
                b"driver,AAPL,MacOS,PowerPC".to_vec()
            ]
        );
        assert_eq!(driver_bytes, driver());
        assert_eq!(&tokens[..2], &[0x0201, 0x011A], "device-name, device-type");
        assert_eq!(*tokens.last().unwrap(), 0, "end0");
        // Four properties' worth: reg and the driver by `property`.
        assert_eq!(tokens.iter().filter(|&&t| t == 0x0110).count(), 2);
        // reg is three entries of five cells: encode-phys three times, and
        // six sizes' cells by encode-int.
        assert_eq!(tokens.iter().filter(|&&t| t == 0x0113).count(), 3);
        assert_eq!(tokens.iter().filter(|&&t| t == 0x0111).count(), 6);
    }

    #[test]
    fn the_driver_is_a_pef_container_with_the_two_exports() {
        let p = driver();
        assert_eq!(&p[..12], b"Joy!peffpwpc");
        assert_eq!(be32(&p, 12), 1, "format version");
        assert_eq!(
            &p[32..36],
            &[0, 3, 0, 2],
            "three sections, two instantiated"
        );
        let section = |n: usize| {
            let h = 40 + 28 * n;
            (
                be32(&p, h + 8) as usize,  // total
                be32(&p, h + 16) as usize, // packed
                be32(&p, h + 20) as usize, // offset
                p[h + 24],                 // kind
            )
        };
        let (code_total, code_packed, code_at, kind) = section(0);
        assert_eq!((code_total, code_packed, kind), (112, 112, 0));
        let words: Vec<u32> = (0..28).map(|i| be32(&p, code_at + 4 * i)).collect();
        assert_eq!(words, code());
        assert_eq!(words[14], CALL);
        assert_eq!(CALL >> 26, 6, "an opcode no PowerPC has");
        // The handler's entry, where its transition vector says.
        assert_eq!(words[ISR_ENTRY as usize / 4], 0x3960_0001);
        // "No routine to call" lands on the epilogue; after a routine the
        // loop goes back to the call.
        assert_eq!(words[16], 0x4182_0000 | ((24 - 16) * 4));
        assert_eq!(words[24], 0x3821_0060);
        assert_eq!(
            words[23],
            0x4800_0000 | (((14 - 23) * 4) as u32 & 0x03FF_FFFC)
        );
        // The frame's fields are the ones the prologue stores.
        assert_eq!(words[6] & 0xFFFF, frame::ARGS);
        assert_eq!(words[12] & 0xFFFF, frame::STEP);
        assert_eq!(words[13] & 0xFFFF, frame::ROUTINE);

        let (data_total, _, data_at, kind) = section(1);
        assert_eq!((data_total, kind), (data::SIZE as usize, 1));
        let d = &p[data_at..data_at + data_total];
        // Relocated by the loader: the transition vectors hold their
        // routines' offsets in the code, the imports nothing.
        assert_eq!(&d[..8], &[0; 8]);
        assert_eq!(be32(d, 8), ISR_ENTRY);
        assert_eq!(&d[12..data::DESCRIPTION as usize], &[0; 28]);
        assert_eq!(import("IOCommandIsComplete"), data::IMPORTS);
        assert_eq!(import("VSLDoInterruptService"), data::IMPORTS + 20);
        assert_eq!(import("VSLDoInterruptService") + 4, data::DESCRIPTION);
        assert!(d[data::ENTRY as usize..].iter().all(|&b| b == 0));
        let desc = &d[data::DESCRIPTION as usize..];
        assert_eq!(&desc[..8], b"mtej\0\0\0\0");
        assert_eq!(desc[8], 14);
        assert_eq!(&desc[9..23], b"ANBS,AnubusGfx");
        assert_eq!(be32(desc, 44), 6, "opened upon load, under expert control");
        assert_eq!(desc[48] as usize, DRIVER_NAME.len());
        assert_eq!(&desc[49..49 + DRIVER_NAME.len()], DRIVER_NAME.as_bytes());
        assert_eq!(be32(desc, 112), 1);
        assert_eq!(&desc[116..124], b"ndrvvido");
        let gamma = &d[data::GAMMA as usize..];
        assert_eq!(&gamma[6..12], &[0, 1, 1, 0, 0, 8], "one channel, 256 bytes");
        assert!((0..256).all(|i| gamma[12 + i] == i as u8));

        let (_, loader_len, loader_at, kind) = section(2);
        assert_eq!(kind, 4);
        assert_eq!(loader_at + loader_len, p.len());
        let l = &p[loader_at..];
        assert_eq!(be32(l, 0), u32::MAX, "no main routine");
        assert_eq!((be32(l, 24), be32(l, 28), be32(l, 32)), (3, 6, 1));
        let (instrs, strings, hash) = (
            be32(l, 36) as usize,
            be32(l, 40) as usize,
            be32(l, 44) as usize,
        );
        let name = |o: u32| {
            let s = &l[strings + o as usize..];
            String::from_utf8_lossy(&s[..s.iter().position(|&b| b == 0).unwrap()]).into_owned()
        };
        // The libraries (24 bytes each): name, symbols' count and first.
        let lib = |n: usize| {
            let at = 56 + 24 * n;
            (name(be32(l, at)), be32(l, at + 12), be32(l, at + 16))
        };
        assert_eq!(lib(0), ("DriverServicesLib".into(), 3, 0));
        assert_eq!(lib(1), ("NameRegistryLib".into(), 1, 3));
        assert_eq!(lib(2), ("VideoServicesLib".into(), 2, 4));
        let symbols: Vec<String> = (0..6)
            .map(|n| {
                let w = be32(l, 128 + 4 * n);
                assert_eq!(w >> 24, 2, "a transition vector");
                name(w & 0x00FF_FFFF)
            })
            .collect();
        assert_eq!(
            symbols,
            [
                "IOCommandIsComplete",
                "GetInterruptFunctions",
                "InstallInterruptFunctions",
                "RegistryPropertyGet",
                "VSLNewInterruptService",
                "VSLDoInterruptService"
            ]
        );
        // Section 1's relocations: two transition vectors, six imports.
        assert_eq!(&l[152..164], &[0, 1, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0]);
        assert_eq!(&l[instrs..instrs + 4], &[0x46, 0x01, 0x4A, 0x05]);
        assert_eq!(hash % 4, 0);
        assert_eq!(be32(l, hash), 2 << 18, "one slot, two symbols");
        assert_eq!(be32(l, hash + 4), 0x0014_BDE0);
        assert_eq!(be32(l, hash + 8), 0x000A_D1FD);
        let export = |n: usize| {
            let e = hash + 12 + 10 * n;
            (
                be32(l, e) >> 24,
                name(be32(l, e) & 0x00FF_FFFF),
                be32(l, e + 4),
                u16::from_be_bytes([l[e + 8], l[e + 9]]),
            )
        };
        assert_eq!(
            export(0),
            (1, "TheDriverDescription".into(), data::DESCRIPTION, 1)
        );
        assert_eq!(export(1), (2, "DoDriverIO".into(), data::TVECTOR, 1));
        assert_eq!(hash + 12 + 20, l.len());
    }
}
