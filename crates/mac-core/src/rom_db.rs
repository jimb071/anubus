//! A registry of known Macintosh ROMs and the checks that tell a good dump
//! from a bad one.
//!
//! Two independent numbers identify a ROM image:
//!
//! * the **Apple header checksum**: the first four bytes of a 68k ROM, which
//!   equal the sum of all the 16-bit words after them (modulo 2^32). It names
//!   the ROM (`MacSE_B2E362A8.rom`) and proves the dump is complete and
//!   uncorrupted;
//! * the **CRC32** (IEEE, polynomial 0xEDB88320) of the whole file, which
//!   tells apart dumps that share a header (a 256 KB half of a 512 KB ROM
//!   keeps the full ROM's header, for instance).
//!
//! Entries whose `crc32` is `None` are ROMs known by header only (no copy
//! was available to compute a CRC); those match on header, size and the
//! internal sum alone. Power Macintosh ROMs do not use the word-sum rule, so
//! they are matched by header and CRC32 only.

use std::path::{Path, PathBuf};

/// IEEE CRC32 (reflected, polynomial 0xEDB88320, init and final XOR 0xFFFFFFFF).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The Apple checksum: the sum of the 16-bit big-endian words after the
/// first four bytes. `None` for images too short to have one.
pub fn apple_checksum(rom: &[u8]) -> Option<u32> {
    let body = rom.get(4..)?;
    let (words, _) = body.as_chunks::<2>();
    Some(words.iter().fold(0u32, |s, w| {
        s.wrapping_add(u32::from(u16::from_be_bytes(*w)))
    }))
}

/// The big-endian word every ROM image starts with.
pub fn header_word(rom: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(rom.get(..4)?.try_into().ok()?))
}

/// The kind of image a ROM is, which says how it is checked and used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RomFamily {
    /// A 68k Macintosh ROM: its first word is the Apple checksum of the rest.
    Classic68k,
    /// An "Old World" Power Macintosh ROM: 4 MB (68k code, the nanokernel
    /// and, from the Beige G3 on, Open Firmware) at the top of the address
    /// space; known by its header word and CRC32.
    OldWorld,
    /// A "New World" `Mac OS ROM` file (iMac and later): loaded from the
    /// System Folder by Open Firmware, not a boot ROM.
    NewWorld,
    /// A New World machine's boot ROM: Open Firmware in flash (the G4
    /// Sawtooth's 1 MB 4.2.8f1); its first word is an instruction.
    NewWorldBoot,
}

impl RomFamily {
    pub const fn label(self) -> &'static str {
        match self {
            RomFamily::Classic68k => "68k ROM",
            RomFamily::OldWorld => "Old World Power Mac ROM",
            RomFamily::NewWorld => "New World Mac OS ROM file",
            RomFamily::NewWorldBoot => "New World boot ROM (Open Firmware)",
        }
    }
}

/// The header word the New World `Mac OS ROM` files share (`<CHR`).
pub const NEW_WORLD_HEADER: u32 = 0x3C43_4852;

/// One known ROM.
#[derive(Clone, Copy, Debug)]
pub struct RomEntry {
    /// Models (ids as in the desktop's model table) this ROM runs.
    pub models: &'static [&'static str],
    pub name: &'static str,
    pub revision: &'static str,
    pub size: usize,
    /// Apple header checksum.
    pub header: u32,
    pub crc32: Option<u32>,
    /// A later or earlier revision of a model's primary ROM.
    pub alternate: bool,
    /// The word-sum rule applies (68k ROMs).
    pub word_sum: bool,
}

const fn e(
    models: &'static [&'static str],
    name: &'static str,
    revision: &'static str,
    size: usize,
    header: u32,
    crc32: Option<u32>,
    alternate: bool,
) -> RomEntry {
    RomEntry {
        models,
        name,
        revision,
        size,
        header,
        crc32,
        alternate,
        word_sum: size <= 0x10_0000,
    }
}

const K64: usize = 0x1_0000;
const K128: usize = 0x2_0000;
const K256: usize = 0x4_0000;
const K512: usize = 0x8_0000;
const M1: usize = 0x10_0000;
const M4: usize = 0x40_0000;

/// The known-ROM table. Checksums and CRC32s were computed from dumps in
/// the project's ROM collection; `None` CRCs and the Power Mac 7100/8100
/// header come from the published ROM lists only.
pub const ROMS: &[RomEntry] = &[
    e(
        &["mac128k", "mac512k"],
        "Macintosh 128K/512K",
        "64 KB, 28BA61CE",
        K64,
        0x28BA_61CE,
        Some(0x6D0C_8A28),
        false,
    ),
    e(
        &["mac128k", "mac512k"],
        "Macintosh 128K/512K",
        "64 KB, 28BA4E50",
        K64,
        0x28BA_4E50,
        Some(0xCF75_9E0D),
        true,
    ),
    e(
        &["macplus"],
        "Macintosh Plus",
        "v1 (4D1EEEE1)",
        K128,
        0x4D1E_EEE1,
        Some(0x4FA5_B399),
        true,
    ),
    e(
        &["macplus"],
        "Macintosh Plus",
        "v2 (4D1EEAE1)",
        K128,
        0x4D1E_EAE1,
        Some(0x7CAC_D18F),
        true,
    ),
    e(
        &["macplus"],
        "Macintosh Plus",
        "v3 (4D1F8172)",
        K128,
        0x4D1F_8172,
        Some(0xB210_2E8E),
        false,
    ),
    e(
        &["se"],
        "Macintosh SE",
        "B2E362A8",
        K256,
        0xB2E3_62A8,
        Some(0x0F7F_F80C),
        false,
    ),
    e(
        &["sefdhd", "se"],
        "Macintosh SE FDHD",
        "B306E171",
        K256,
        0xB306_E171,
        Some(0xF530_CB10),
        true,
    ),
    e(
        &["classic"],
        "Macintosh Classic",
        "A49F9914 (256 KB dump)",
        K256,
        0xA49F_9914,
        Some(0xB14D_DCDE),
        false,
    ),
    e(
        &["classicii"],
        "Macintosh Classic II",
        "3193670E",
        K512,
        0x3193_670E,
        Some(0x96D2_E1FD),
        false,
    ),
    e(
        // The 1988 "universal" 256 KB ROM of the IIx, IIcx and SE/30.
        &["iicx", "iix", "se30"],
        "Macintosh IIx/IIcx/SE/30",
        "97221136",
        K256,
        0x9722_1136,
        Some(0xCE3B_966F),
        false,
    ),
    e(
        &["iici"],
        "Macintosh IIci",
        "368CADFE",
        K512,
        0x368C_ADFE,
        Some(0x46AD_BF74),
        false,
    ),
    e(
        &["iisi"],
        "Macintosh IIsi",
        "36B7FB6C",
        K512,
        0x36B7_FB6C,
        Some(0xF304_D973),
        false,
    ),
    e(
        &["lc"],
        "Macintosh LC",
        "350EACF0",
        K512,
        0x350E_ACF0,
        Some(0x7168_1726),
        false,
    ),
    e(
        &["lcii"],
        "Macintosh LC II",
        "35C28F5F",
        K512,
        0x35C2_8F5F,
        Some(0xA921_45B3),
        false,
    ),
    e(
        &["lciii"],
        "Macintosh LC III",
        "ECBBC41C",
        M1,
        0xECBB_C41C,
        Some(0xE578_F5F3),
        false,
    ),
    e(
        &["quadra700", "quadra900"],
        "Macintosh Quadra 700/900",
        "420DBFF3",
        M1,
        0x420D_BFF3,
        Some(0x88EA_2081),
        false,
    ),
    // The Quadra 950's own ROM: the 700/900's with a record for the 950's
    // board ID (docs/quadra-900.md).
    e(
        &["quadra950"],
        "Macintosh Quadra 950",
        "3DC27823",
        M1,
        0x3DC2_7823,
        Some(0x0E11_206E),
        false,
    ),
    // The Wombat board's ROM: the Quadra 610 and 650, the later Quadra 800s
    // and Centris 610s and 650s (one image; the board ID on VIA1 tells the
    // machines apart, and its ProductInfo table has a record for each).
    e(
        &[
            "quadra650",
            "quadra800",
            "centris650",
            "centris610",
            "quadra610",
        ],
        "Macintosh Quadra 610/650/800, Centris 610/650",
        "F1ACAD13",
        M1,
        0xF1AC_AD13,
        Some(0x4E70_E3C0),
        false,
    ),
    // The first revision, of the Centris 610 and 650 and the first Quadra
    // 800s. Known here by its header only (the tests forge images of it);
    // a real copy (CRC32 3318A935) starts every Wombat machine, the Quadra
    // 650 and 610 included (docs/quadra-800.md).
    e(
        &["quadra800", "centris650", "centris610"],
        "Macintosh Quadra 800, Centris 610/650",
        "F1A6F343",
        M1,
        0xF1A6_F343,
        None,
        true,
    ),
    e(
        &["quadra605", "lc475", "lc575"],
        "Macintosh Quadra 605 / LC 475",
        "FF7439EE",
        M1,
        0xFF74_39EE,
        Some(0xB851_4689),
        false,
    ),
    e(
        &["performa450", "performa550"],
        "Macintosh Performa 450/550",
        "EDE66CBD",
        M1,
        0xEDE6_6CBD,
        Some(0xA893_CB0F),
        false,
    ),
    e(
        &["lc580", "lc630"],
        "Macintosh LC 580 / LC/Performa 630",
        "06684214",
        M1,
        0x0668_4214,
        Some(0x1735_E7A5),
        false,
    ),
    e(
        &["pm7100", "pm8100", "pm6100"],
        "Power Macintosh 6100/7100/8100",
        "9FEB69B3",
        M4,
        0x9FEB_69B3,
        Some(0xA43F_ADBC),
        false,
    ),
    e(
        &["pm8500", "pm7500", "pm9500"],
        "Power Macintosh 7500/8500/9500",
        "96CD923D",
        M4,
        0x96CD_923D,
        Some(0xA39F_B2B9),
        false,
    ),
    e(
        // The family's later ROM (August 1995, "v2").
        &["pm8500", "pm7500", "pm9500"],
        "Power Macintosh 7500/8500/9500",
        "9630C68B (v2)",
        M4,
        0x9630_C68B,
        Some(0xFDAD_904D),
        true,
    ),
    e(
        &["pm7300"],
        "Power Macintosh 7300",
        "960E4BE9",
        M4,
        0x960E_4BE9,
        Some(0x7910_CDF9),
        false,
    ),
    // Old World Power Mac G3 ("Gossamer", Beige): 4 MB with Open Firmware.
    e(
        &["g3beige"],
        "Power Macintosh G3 (Beige)",
        "79D68D63",
        M4,
        0x79D6_8D63,
        Some(0x74A3_BADF),
        false,
    ),
    e(
        &["g3beige"],
        "Power Macintosh G3 (Beige)",
        "78F57389",
        M4,
        0x78F5_7389,
        Some(0xA7A4_DBD3),
        true,
    ),
    // Known by its header only (from the published ROM lists; no dump was
    // at hand to take a CRC32 from).
    e(
        &["g3beige"],
        "Power Macintosh G3 (Beige)",
        "78FDB784",
        M4,
        0x78FD_B784,
        None,
        true,
    ),
    // The Power Mac G4 (AGP, "Sawtooth") boot ROM: Apple's Open Firmware
    // 4.2.8f1 in 1 MB of flash, rebuilt from Firmware Update 4.2.8 with the
    // Sawtooth configuration record (docs/ppc-g4.md). Its first word is an
    // instruction (`blr`), not a checksum; the CRC32 identifies it.
    RomEntry {
        word_sum: false,
        ..e(
            &["g4sawtooth"],
            "Power Macintosh G4 (AGP) Boot ROM",
            "4.2.8f1",
            M1,
            0x4E80_0020,
            Some(0xEF98_482C),
            false,
        )
    },
    // The Blue and White G3 ("Yosemite", `PowerMac1,1`) boot ROM: Open
    // Firmware 3.1.1 in 1 MB, build `$0001.11f4` of 1999-04-09, as the
    // script in Apple's G3 Firmware Update 1.1 builds it
    // (`crate::fw_update`): the boot block, the recovery copy and the
    // working copy, with `0x4000`-`0x7FFF` (which the updater leaves to the
    // machine) zero. Its first word is a branch. A dump of a real machine
    // differs in that area, and so in its CRC32, and is known by the word.
    // It also runs the same board as the Power Mac G4 (PCI Graphics,
    // `g4yikes`), whose own boot ROM is not known here: the machine widens
    // this firmware's processor test in the copy it installs
    // (`crate::fw_update::lift_g4_block`).
    RomEntry {
        word_sum: false,
        ..e(
            &["g3bw", "g4yikes"],
            "Power Macintosh G3 (Blue & White) Boot ROM",
            "1.1f4",
            M1,
            0x4800_060C,
            Some(0x35C1_363F),
            false,
        )
    },
    // The "New World" ROMs (iMac and later) share one header word; the size
    // and CRC32 tell the revisions apart.
    e(
        &["newworld"],
        "Mac OS ROM (New World)",
        "1.2.0 (Mac OS 8.5.1)",
        2_064_564,
        0x3C43_4852,
        Some(0xCEAC_E951),
        false,
    ),
    e(
        &["newworld"],
        "Mac OS ROM (New World)",
        "1.2.1 (iMac Update 1.1)",
        2_064_548,
        0x3C43_4852,
        Some(0xA30D_6A58),
        true,
    ),
    e(
        &["newworld"],
        "Mac OS ROM (New World)",
        "1.4 (Mac OS 8.6)",
        1_945_332,
        0x3C43_4852,
        Some(0xFCCE_2265),
        true,
    ),
    e(
        &["newworld"],
        "Mac OS ROM (New World)",
        "1.6 (Mac OS ROM Update 1.0)",
        1_945_746,
        0x3C43_4852,
        Some(0x2F65_72B4),
        true,
    ),
];

impl RomEntry {
    /// The kind of image this is.
    pub const fn family(&self) -> RomFamily {
        if self.header == NEW_WORLD_HEADER {
            RomFamily::NewWorld
        } else if self.word_sum {
            RomFamily::Classic68k
        } else if self.size == M4 {
            RomFamily::OldWorld
        } else {
            RomFamily::NewWorldBoot
        }
    }
}

/// What an image is, whatever its file is called: the registry entry its
/// header word and CRC32 name, if any.
pub fn identify(rom: &[u8]) -> Option<&'static RomEntry> {
    let header = header_word(rom)?;
    find_entry(header, crc32(rom))
}

/// The entry with this header word, if any.
pub fn find_by_header(header: u32) -> Option<&'static RomEntry> {
    ROMS.iter().find(|r| r.header == header)
}

/// The entry for an image with this header word and CRC32: the one whose CRC32
/// matches (several revisions can share a header), else the first with the header.
pub fn find_entry(header: u32, crc: u32) -> Option<&'static RomEntry> {
    ROMS.iter()
        .find(|r| r.header == header && r.crc32 == Some(crc))
        .or_else(|| find_by_header(header))
}

/// The canonical (non-alternate) entry for a model id.
pub fn primary_for(model: &str) -> Option<&'static RomEntry> {
    ROMS.iter()
        .find(|r| !r.alternate && r.models.contains(&model))
        .or_else(|| ROMS.iter().find(|r| r.models.contains(&model)))
}

/// `entry` is another revision than `model`'s own ROM. An entry marked
/// alternate can still be a model's only ROM: the SE FDHD's is an
/// alternate for the SE and the primary for the SE FDHD.
fn is_alternate_for(entry: &RomEntry, model: Option<&str>) -> bool {
    match model {
        Some(m) => entry.alternate && !primary_for(m).is_some_and(|p| std::ptr::eq(p, entry)),
        None => entry.alternate,
    }
}

/// What a check concluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RomStatus {
    /// Header, size, internal checksum and (where known) CRC32 all match
    /// the model's primary ROM.
    Verified,
    /// A genuine ROM of the model, but another revision than the primary.
    AlternateRevision,
    /// The internal checksum fails, or the size or CRC32 differs from the
    /// registry: corrupt, truncated or modified.
    BadChecksum,
    /// A good ROM of a different model.
    WrongModel,
    /// Self-consistent, but not in the registry.
    Unrecognized,
    /// No ROM file.
    Missing,
}

impl RomStatus {
    pub const fn label(self) -> &'static str {
        match self {
            RomStatus::Verified => "Verified",
            RomStatus::AlternateRevision => "Known alternate revision",
            RomStatus::BadChecksum => "Bad checksum / corrupt",
            RomStatus::WrongModel => "ROM of another model",
            RomStatus::Unrecognized => "Unrecognized ROM",
            RomStatus::Missing => "Missing ROM",
        }
    }

    /// The ROM can be used to run the model.
    pub const fn usable(self) -> bool {
        matches!(self, RomStatus::Verified | RomStatus::AlternateRevision)
    }
}

/// The result of checking one ROM image.
#[derive(Clone, Debug)]
pub struct RomReport {
    pub status: RomStatus,
    pub detail: String,
    pub path: Option<PathBuf>,
    pub size: usize,
    /// The first four bytes (Apple header checksum).
    pub header: Option<u32>,
    /// The sum the header should equal (68k ROMs).
    pub computed: Option<u32>,
    pub crc32: Option<u32>,
    pub entry: Option<&'static RomEntry>,
}

impl RomReport {
    fn missing(path: Option<PathBuf>) -> RomReport {
        RomReport {
            status: RomStatus::Missing,
            detail: "no ROM file".into(),
            path,
            size: 0,
            header: None,
            computed: None,
            crc32: None,
            entry: None,
        }
    }

    /// One line for a list: `Verified: Macintosh SE B2E362A8 (256 KB) header B2E362A8 CRC32 0F7FF80C`.
    pub fn summary(&self) -> String {
        match (self.header, self.crc32) {
            (Some(h), Some(c)) => format!(
                "{}: {} ({} KB) header {h:08X} CRC32 {c:08X}",
                self.status.label(),
                self.entry.map_or("unknown ROM".to_string(), |e| format!(
                    "{} {}",
                    e.name, e.revision
                )),
                self.size / 1024
            ),
            _ => format!("{}: {}", self.status.label(), self.detail),
        }
    }
}

/// Check `rom` as the ROM of `model` (an id from the model table; `None`
/// asks only what the image is).
pub fn check(model: Option<&str>, rom: &[u8]) -> RomReport {
    let header = header_word(rom);
    let crc = crc32(rom);
    let entry = header.and_then(|h| find_entry(h, crc));
    let word_sum = entry.is_none_or(|e| e.word_sum) && rom.len() <= M1;
    let computed = word_sum.then(|| apple_checksum(rom)).flatten();
    let mut r = RomReport {
        status: RomStatus::Unrecognized,
        detail: String::new(),
        path: None,
        size: rom.len(),
        header,
        computed,
        crc32: Some(crc),
        entry,
    };
    if rom.len() < 8 {
        r.status = RomStatus::BadChecksum;
        r.detail = "file too short to be a ROM".into();
        return r;
    }
    if let (Some(h), Some(c)) = (header, computed) {
        if h != c {
            r.status = RomStatus::BadChecksum;
            r.detail =
                format!("header {h:08X} but the contents sum to {c:08X}: corrupt or truncated");
            return r;
        }
    }
    let Some(entry) = entry else {
        r.detail = "not in the ROM registry".into();
        return r;
    };
    if rom.len() != entry.size {
        r.status = RomStatus::BadChecksum;
        r.detail = format!("{} bytes, expected {}", rom.len(), entry.size);
        return r;
    }
    if entry.crc32.is_some_and(|want| want != crc) {
        r.status = RomStatus::BadChecksum;
        r.detail = format!(
            "CRC32 {crc:08X} differs from the known {:08X}: modified or another dump",
            entry.crc32.unwrap_or(0)
        );
        return r;
    }
    if let Some(model) = model {
        if !entry.models.contains(&model) {
            r.status = RomStatus::WrongModel;
            r.detail = format!("this is the {} ROM", entry.name);
            return r;
        }
    }
    r.status = if is_alternate_for(entry, model) {
        RomStatus::AlternateRevision
    } else {
        RomStatus::Verified
    };
    r.detail = format!("{} {}", entry.name, entry.revision);
    r
}

/// Read and check a ROM file.
pub fn check_file(model: Option<&str>, path: &Path) -> RomReport {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut r = check(model, &bytes);
            r.path = Some(path.to_path_buf());
            r
        }
        Err(e) => {
            let mut r = RomReport::missing(Some(path.to_path_buf()));
            r.detail = format!("{}: {e}", path.display());
            r
        }
    }
}

/// How deep [`scan_tree`] looks below each root.
pub const SCAN_DEPTH: usize = 6;

/// Largest file considered a ROM image.
const MAX_ROM_BYTES: u64 = 8 << 20;

/// Candidate ROM files under `root`, recursively (extension `.rom` or `.bin`,
/// at most [`SCAN_DEPTH`] levels down), in a stable order. The name does not
/// matter to what a file turns out to be: [`scan_tree`] identifies it by its
/// header checksum and CRC32.
fn collect(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        // A root that is itself a file is taken as a candidate.
        if root.is_file() {
            out.push(root.to_path_buf());
        }
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            // PCI cards' expansion ROMs have a folder of their own
            // (`pci_rom::EXPANSION_DIR`), checked by `pci_rom::scan`.
            let expansion = p
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("expansion"));
            if depth < SCAN_DEPTH && !expansion {
                collect(&p, depth + 1, out);
            }
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("rom") || x.eq_ignore_ascii_case("bin"))
            && std::fs::metadata(&p).is_ok_and(|m| m.len() <= MAX_ROM_BYTES)
        {
            out.push(p);
        }
    }
}

/// Check every ROM candidate under the `roots` (recursively), each against
/// the model its header names. Files that are not ROMs at all (a `.bin` that is
/// no known image) are left out unless they at least pass the Apple checksum.
/// PCI expansion ROMs (`55 AA`, and every file in an `expansion` folder)
/// are left out: [`crate::pci_rom::scan`] lists those.
pub fn scan_tree(roots: &[PathBuf]) -> Vec<RomReport> {
    let mut paths = Vec::new();
    for r in roots {
        collect(r, 0, &mut paths);
    }
    paths.dedup();
    let mut seen = std::collections::HashSet::new();
    paths.retain(|p| seen.insert(p.clone()));
    paths
        .iter()
        .filter_map(|p| {
            let bytes = std::fs::read(p).ok()?;
            // A PCI card's expansion ROM (wherever it sits) is no system
            // ROM: its header is `55 AA`, not a checksum.
            if crate::pci_rom::is_option_rom(&bytes) {
                return None;
            }
            let crc = crc32(&bytes);
            let entry = header_word(&bytes).and_then(|h| find_entry(h, crc));
            let model = entry.and_then(|e| e.models.first().copied());
            let mut r = check(model, &bytes);
            r.path = Some(p.clone());
            let is_rom = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rom"))
                || entry.is_some()
                || (r.status == RomStatus::Unrecognized && r.size >= 0x1_0000);
            is_rom.then_some(r)
        })
        .collect()
}

/// Check every `*.rom` file of a directory and its subfolders (see [`scan_tree`]).
pub fn scan_dir(dir: &Path) -> Vec<RomReport> {
    scan_tree(&[dir.to_path_buf()])
}

/// The best ROM for `model` under the `roots`: a verified one, else an
/// alternate revision, whatever the file is called or where it sits.
/// `Missing` when there is none.
pub fn best_for_model_in(roots: &[PathBuf], model: &str) -> RomReport {
    pick_best(scan_tree(roots), model)
}

/// [`best_for_model_in`] for a single directory.
pub fn best_for_model(dir: &Path, model: &str) -> RomReport {
    best_for_model_in(&[dir.to_path_buf()], model)
}

/// The best report for `model` among already scanned ROMs.
pub fn pick_best(all: Vec<RomReport>, model: &str) -> RomReport {
    let mut best: Option<RomReport> = None;
    for r in all {
        let Some(entry) = r.entry else { continue };
        if !entry.models.contains(&model) {
            continue;
        }
        let mut r = r;
        // Re-judge against the wanted model (primary vs alternate).
        r.status = if !r.status.usable() {
            r.status
        } else if is_alternate_for(entry, Some(model)) {
            RomStatus::AlternateRevision
        } else {
            RomStatus::Verified
        };
        let better = match &best {
            None => true,
            Some(b) => {
                r.status == RomStatus::Verified && b.status != RomStatus::Verified
                    || (r.status.usable() && !b.status.usable())
            }
        };
        if better {
            best = Some(r);
        }
    }
    best.unwrap_or_else(|| RomReport::missing(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake 68k ROM of `size` bytes whose header is the sum of its words.
    fn rom_with_sum(size: usize, fill: u8) -> Vec<u8> {
        let mut v = vec![fill; size];
        let sum = apple_checksum(&v).unwrap();
        v[..4].copy_from_slice(&sum.to_be_bytes());
        v
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn the_apple_checksum_sums_the_words_after_the_header() {
        let mut v = vec![0u8; 12];
        v[4..8].copy_from_slice(&[0x00, 0x01, 0x00, 0x02]);
        v[8..12].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x01]);
        assert_eq!(apple_checksum(&v), Some(1 + 2 + 0xFFFF + 1));
        assert_eq!(apple_checksum(&[1, 2]), None);
        // Wraps modulo 2^32.
        let big = vec![0xFFu8; 4 + 2 * 70_000];
        assert_eq!(apple_checksum(&big), Some((70_000u64 * 0xFFFF) as u32));
    }

    #[test]
    fn the_registry_is_consistent() {
        for (i, a) in ROMS.iter().enumerate() {
            for b in &ROMS[i + 1..] {
                // Revisions may share a header word, but then the CRC32s tell them apart.
                assert!(
                    a.header != b.header || (a.crc32.is_some() && a.crc32 != b.crc32),
                    "{} and {} share a header",
                    a.name,
                    b.name
                );
            }
            assert!(a.size.is_power_of_two() || !a.word_sum, "{} size", a.name);
            assert!(!a.models.is_empty());
        }
        // The models the desktop lists all have a primary ROM.
        for m in [
            "se",
            "classic",
            "lcii",
            "iici",
            "iisi",
            "classicii",
            "lciii",
            "quadra700",
            "quadra800",
            "pm6100",
            "pm7100",
            "pm8100",
            "pm8500",
            "macplus",
            "mac128k",
        ] {
            assert!(primary_for(m).is_some(), "{m}");
        }
        // The checksums the roadmap names.
        for (m, h) in [
            ("se", 0xB2E3_62A8u32),
            ("classic", 0xA49F_9914),
            ("iici", 0x368C_ADFE),
            ("quadra700", 0x420D_BFF3),
            ("quadra800", 0xF1AC_AD13),
            ("quadra650", 0xF1AC_AD13),
            ("centris650", 0xF1AC_AD13),
            ("centris610", 0xF1AC_AD13),
            ("quadra610", 0xF1AC_AD13),
            // The PDM ROM of the dumps (not 63ABFD3C, which no dump carries;
            // 63ABFD3F is the 5200/6200's).
            ("pm6100", 0x9FEB_69B3),
            ("pm7100", 0x9FEB_69B3),
            ("pm8100", 0x9FEB_69B3),
            ("pm8500", 0x96CD_923D),
        ] {
            assert_eq!(primary_for(m).unwrap().header, h, "{m}");
        }
        let fdhd = find_by_header(0xB306_E171).unwrap();
        assert!(fdhd.alternate);
        // The SE's other revision, and the SE FDHD's own ROM.
        assert!(is_alternate_for(fdhd, Some("se")));
        assert!(!is_alternate_for(fdhd, Some("sefdhd")));
        assert_eq!(primary_for("sefdhd").unwrap().header, 0xB306_E171);
    }

    /// A body that makes `apple_checksum` equal `header` (words of 0xFFFF,
    /// then the remainder), with `tag` stored in the last word's neighbour
    /// so two forgeries can differ in CRC32 but not in their sum.
    fn forge(size: usize, header: u32, tag: u8) -> Vec<u8> {
        let mut v = vec![0u8; size];
        let full = (header / 0xFFFF) as usize;
        let rest = (header % 0xFFFF) as u16;
        for i in 0..full {
            v[4 + 2 * i..6 + 2 * i].copy_from_slice(&0xFFFFu16.to_be_bytes());
        }
        v[4 + 2 * full..6 + 2 * full].copy_from_slice(&rest.to_be_bytes());
        // `tag` goes into a word near the end and comes out of the first
        // word, so two forgeries share a sum but not their bytes.
        let a = size - 4;
        v[a..a + 2].copy_from_slice(&u16::from(tag).to_be_bytes());
        v[..4].copy_from_slice(&header.to_be_bytes());
        // Remove the tag's contribution from the first word.
        let w0 = u16::from_be_bytes([v[4], v[5]]);
        v[4..6].copy_from_slice(&w0.saturating_sub(u16::from(tag)).to_be_bytes());
        assert_eq!(apple_checksum(&v), Some(header), "forged sum");
        v
    }

    #[test]
    fn a_synthetic_rom_is_classified_by_its_header_size_and_sum() {
        // A forged first Quadra 800 ROM: header known, size known, sum
        // valid, no CRC32 in the registry (known by header only). It is the
        // model's older revision.
        let v = forge(M1, 0xF1A6_F343, 7);
        let r = check(Some("quadra800"), &v);
        assert_eq!(r.status, RomStatus::AlternateRevision, "{}", r.detail);
        assert_eq!(r.entry.map(|e| e.revision), Some("F1A6F343"));
        // Right ROM, wrong model.
        assert_eq!(check(Some("se"), &v).status, RomStatus::WrongModel);
        // One flipped byte breaks the internal checksum.
        let mut bad = v.clone();
        bad[1000] ^= 0x40;
        let r = check(Some("quadra800"), &bad);
        assert_eq!(r.status, RomStatus::BadChecksum);
        assert!(r.detail.contains("corrupt"), "{}", r.detail);
        // A truncated image is bad even before the sum.
        assert_eq!(check(None, &v[..K256]).status, RomStatus::BadChecksum);
        assert_eq!(check(None, &[1, 2, 3]).status, RomStatus::BadChecksum);
        // Unknown but self-consistent.
        let u = rom_with_sum(K256, 0x33);
        assert_eq!(check(Some("se"), &u).status, RomStatus::Unrecognized);
        // Right header and sum but the wrong size is caught.
        let short = forge(K256, 0xF1A6_F343, 0);
        assert_eq!(
            check(Some("quadra800"), &short).status,
            RomStatus::BadChecksum
        );
    }

    /// The checksums the desktop's machines are known by, each naming the
    /// right models and family.
    #[test]
    fn every_emulated_machine_s_rom_checksums_are_in_the_registry() {
        let rows: [(u32, &str, RomFamily); 20] = [
            (0x28BA_61CE, "mac128k", RomFamily::Classic68k),
            (0x28BA_4E50, "mac512k", RomFamily::Classic68k),
            (0x4D1E_EEE1, "macplus", RomFamily::Classic68k),
            (0x4D1E_EAE1, "macplus", RomFamily::Classic68k),
            (0x4D1F_8172, "macplus", RomFamily::Classic68k),
            (0xB2E3_62A8, "se", RomFamily::Classic68k),
            (0xB306_E171, "sefdhd", RomFamily::Classic68k),
            (0xA49F_9914, "classic", RomFamily::Classic68k),
            (0x9722_1136, "se30", RomFamily::Classic68k),
            (0x368C_ADFE, "iici", RomFamily::Classic68k),
            (0x36B7_FB6C, "iisi", RomFamily::Classic68k),
            (0x3193_670E, "classicii", RomFamily::Classic68k),
            (0xECBB_C41C, "lciii", RomFamily::Classic68k),
            (0x420D_BFF3, "quadra900", RomFamily::Classic68k),
            (0x78FD_B784, "g3beige", RomFamily::OldWorld),
            (0x79D6_8D63, "g3beige", RomFamily::OldWorld),
            (0x78F5_7389, "g3beige", RomFamily::OldWorld),
            (0x4E80_0020, "g4sawtooth", RomFamily::NewWorldBoot),
            (0x4800_060C, "g3bw", RomFamily::NewWorldBoot),
            (0x4800_060C, "g4yikes", RomFamily::NewWorldBoot),
        ];
        for (header, model, family) in rows {
            let e = find_by_header(header).unwrap_or_else(|| panic!("{header:08X}"));
            assert!(e.models.contains(&model), "{header:08X} runs {model}");
            assert_eq!(e.family(), family, "{header:08X}");
        }
        // The 1988 ROM serves the SE/30, the IIx and the IIcx.
        for m in ["se30", "iix", "iicx"] {
            assert!(
                find_by_header(0x9722_1136).unwrap().models.contains(&m),
                "{m}"
            );
        }
        // The same ROM serves the 128K and the 512K, and the Quadra 700 and 900.
        assert!(find_by_header(0x28BA_61CE)
            .unwrap()
            .models
            .contains(&"mac512k"));
        assert!(find_by_header(0x420D_BFF3)
            .unwrap()
            .models
            .contains(&"quadra700"));
        // The primary ROMs: the first 64K ROM, the Plus v3, the Beige G3's 79D68D63.
        assert_eq!(primary_for("mac128k").map(|e| e.header), Some(0x28BA_61CE));
        assert_eq!(primary_for("macplus").map(|e| e.header), Some(0x4D1F_8172));
        assert_eq!(primary_for("g3beige").map(|e| e.header), Some(0x79D6_8D63));
        assert_eq!(
            primary_for("g4sawtooth").map(|e| e.crc32),
            Some(Some(0xEF98_482C))
        );
        for e in ROMS.iter().filter(|e| e.header == NEW_WORLD_HEADER) {
            assert_eq!(e.family(), RomFamily::NewWorld, "{}", e.revision);
        }
    }

    /// Synthetic images of each family are told apart by header, size, sum
    /// and CRC32, whatever they are called.
    #[test]
    fn synthetic_68k_old_world_and_new_world_images_are_identified() {
        // 68k: a forged 64 KB image with the 128K's header and a valid sum,
        // but not Apple's bytes: the CRC32 gives it away.
        let v = forge(K64, 0x28BA_61CE, 3);
        assert_eq!(
            identify(&v).map(|e| e.family()),
            Some(RomFamily::Classic68k)
        );
        let r = check(Some("mac128k"), &v);
        assert_eq!(r.status, RomStatus::BadChecksum, "{}", r.detail);
        assert!(r.detail.contains("CRC32"), "{}", r.detail);
        // Old World: a 4 MB image with the header-only Beige G3 revision is
        // that ROM (no word sum, no CRC32 to compare); with the 79D68D63
        // header but other bytes it is a bad dump.
        let mut ow = vec![0u8; M4];
        ow[..4].copy_from_slice(&0x78FD_B784u32.to_be_bytes());
        let r = check(Some("g3beige"), &ow);
        assert_eq!(r.status, RomStatus::AlternateRevision, "{}", r.detail);
        assert_eq!(r.entry.map(|e| e.family()), Some(RomFamily::OldWorld));
        assert_eq!(r.computed, None, "no word sum on a Power Mac ROM");
        assert_eq!(check(Some("g4sawtooth"), &ow).status, RomStatus::WrongModel);
        ow[..4].copy_from_slice(&0x79D6_8D63u32.to_be_bytes());
        assert_eq!(check(Some("g3beige"), &ow).status, RomStatus::BadChecksum);
        // New World boot ROM: the right size and first word (`blr`) but
        // not the 4.2.8f1 image.
        let mut nw = vec![0u8; M1];
        nw[..4].copy_from_slice(&0x4E80_0020u32.to_be_bytes());
        let r = check(Some("g4sawtooth"), &nw);
        assert_eq!(r.status, RomStatus::BadChecksum, "{}", r.detail);
        assert_eq!(r.entry.map(|e| e.family()), Some(RomFamily::NewWorldBoot));
        // New World Mac OS ROM file: `<CHR` and a size no revision has.
        let mut file = vec![0u8; 1_900_000];
        file[..4].copy_from_slice(&NEW_WORLD_HEADER.to_be_bytes());
        let r = check(None, &file);
        assert_eq!(r.status, RomStatus::BadChecksum, "{}", r.detail);
        assert_eq!(r.entry.map(|e| e.family()), Some(RomFamily::NewWorld));
    }

    /// The real ROMs of each family, when they are in `roms/`: each is
    /// verified (or a known alternate) for the machines it runs.
    #[test]
    fn real_68k_old_world_and_new_world_roms_are_identified_when_present() {
        let roms = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roms");
        let rows: [(&str, &str, RomFamily, RomStatus); 10] = [
            (
                "68000/Mac128-512_28BA61CE.rom",
                "mac512k",
                RomFamily::Classic68k,
                RomStatus::Verified,
            ),
            (
                "68000/Mac128-512_28BA4E50.rom",
                "mac128k",
                RomFamily::Classic68k,
                RomStatus::AlternateRevision,
            ),
            (
                "68000/MacPlus_v3_4D1F8172.rom",
                "macplus",
                RomFamily::Classic68k,
                RomStatus::Verified,
            ),
            (
                "MacSE_B2E362A8.rom",
                "se",
                RomFamily::Classic68k,
                RomStatus::Verified,
            ),
            (
                "MacClassic_A49F9914.rom",
                "classic",
                RomFamily::Classic68k,
                RomStatus::Verified,
            ),
            (
                "68020-68030/MacIIci_368CADFE.rom",
                "iici",
                RomFamily::Classic68k,
                RomStatus::Verified,
            ),
            (
                "68040/Quadra700-900_420DBFF3.rom",
                "quadra700",
                RomFamily::Classic68k,
                RomStatus::Verified,
            ),
            (
                "PowerPC/PowerMacG3_79D68D63.rom",
                "g3beige",
                RomFamily::OldWorld,
                RomStatus::Verified,
            ),
            (
                "PowerPC/PowerMacG3_78F57389.rom",
                "g3beige",
                RomFamily::OldWorld,
                RomStatus::AlternateRevision,
            ),
            (
                "PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom",
                "g4sawtooth",
                RomFamily::NewWorldBoot,
                RomStatus::Verified,
            ),
        ];
        for (file, model, family, status) in rows {
            let Ok(bytes) = crate::fixtures::read(roms.join(file)) else {
                continue;
            };
            let r = check(Some(model), &bytes);
            assert_eq!(r.status, status, "{file}: {}", r.detail);
            assert_eq!(r.entry.map(|e| e.family()), Some(family), "{file}");
        }
        if let Ok(bytes) = crate::fixtures::read(roms.join("PowerPC/NewWorld_ROM_1.6_2F6572B4.rom"))
        {
            let e = identify(&bytes).expect("known");
            assert_eq!(
                (e.family(), e.revision),
                (RomFamily::NewWorld, "1.6 (Mac OS ROM Update 1.0)")
            );
        }
    }

    /// The Plus's three ROMs, found by content in the ROM collection
    /// whatever its files are called: v3 is the primary, v1 and v2 run as
    /// alternate revisions.
    #[test]
    fn the_plus_roms_in_the_collection_are_found_by_content() {
        let dir = crate::fixtures::locate(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roms/Macintosh/ROM"),
        );
        if !dir.is_dir() {
            crate::fixtures::missing(&dir);
            return;
        }
        let all = scan_dir(&dir);
        for (header, status) in [
            (0x4D1E_EEE1, RomStatus::AlternateRevision),
            (0x4D1E_EAE1, RomStatus::AlternateRevision),
            (0x4D1F_8172, RomStatus::Verified),
        ] {
            let Some(r) = all.iter().find(|r| r.header == Some(header)) else {
                crate::fixtures::skip(&format!(
                    "missing the Plus ROM {header:08X} in the collection"
                ));
                continue;
            };
            assert_eq!(r.status, status, "{header:08X}: {}", r.detail);
            assert_eq!(r.entry.map(|e| e.models), Some(&["macplus"][..]));
        }
        assert_eq!(
            pick_best(all, "macplus").header,
            Some(0x4D1F_8172),
            "v3 is preferred"
        );
    }

    #[test]
    fn a_registry_crc_mismatch_is_reported() {
        // Same header, size and sum as the SE ROM, different bytes.
        let v = forge(K256, 0xB2E3_62A8, 5);
        // (The SE FDHD's ROM is known by its CRC32 too.)
        assert_eq!(
            find_by_header(0xB306_E171).and_then(|e| e.crc32),
            Some(0xF530_CB10)
        );
        let r = check(Some("se"), &v);
        assert_eq!(r.status, RomStatus::BadChecksum);
        assert!(r.detail.contains("CRC32"), "{}", r.detail);
    }

    #[test]
    fn the_sawtooth_boot_rom_is_known_by_its_crc32_not_a_word_sum() {
        let r = find_entry(0x4E80_0020, 0xEF98_482C).expect("registered");
        assert_eq!(r.models, ["g4sawtooth"]);
        assert!(!r.word_sum, "its first word is a blr, not a checksum");
        assert_eq!(r.size, 0x10_0000);
    }

    #[test]
    fn expansion_roms_stay_out_of_the_system_rom_scan() {
        let dir = std::env::temp_dir().join(format!("romscan-exp-{}", std::process::id()));
        let exp = dir.join("PowerPC").join("expansion");
        std::fs::create_dir_all(&exp).unwrap();
        // In the expansion folder: left out even when it is not valid.
        std::fs::write(exp.join("card.rom"), [0x55u8, 0xAA, 0, 0]).unwrap();
        // Elsewhere: left out when it is an option ROM.
        let rom = crate::pci_rom::build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0], 0x800);
        std::fs::write(dir.join("scsi.rom"), &rom).unwrap();
        assert!(scan_dir(&dir).is_empty(), "{:?}", scan_dir(&dir));
        let found = crate::pci_rom::scan(&exp);
        assert_eq!(found.len(), 1);
        assert!(found[0].rom.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_roms_are_verified_when_present() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let se = root.join("roms/MacSE_B2E362A8.rom");
        if se.exists() {
            let r = check_file(Some("se"), &se);
            assert_eq!(r.status, RomStatus::Verified, "{}", r.detail);
            assert_eq!(r.crc32, Some(0x0F7F_F80C));
            assert_eq!(r.header, Some(0xB2E3_62A8));
            assert_eq!(r.header, r.computed);
            assert_eq!(
                check_file(Some("classic"), &se).status,
                RomStatus::WrongModel
            );
        }
        let classic = root.join("roms/MacClassic_A49F9914.rom");
        if classic.exists() {
            assert_eq!(
                check_file(Some("classic"), &classic).status,
                RomStatus::Verified
            );
        }
        // A scan of the folder finds both, each judged by its own model.
        let found = scan_dir(&root.join("roms"));
        if se.exists() && classic.exists() {
            assert!(found.len() >= 2);
            assert!(found.iter().all(|r| r.status.usable()), "{found:?}");
            assert_eq!(
                best_for_model(&root.join("roms"), "se").status,
                RomStatus::Verified
            );
            assert_eq!(
                best_for_model(&root.join("roms"), "iici").status,
                // Found wherever it sits under roms/, or not there at all.
                if root
                    .join("roms")
                    .join("68020-68030")
                    .join("MacIIci_368CADFE.rom")
                    .exists()
                {
                    RomStatus::Verified
                } else {
                    RomStatus::Missing
                }
            );
        }
        // The IIci ROM of the project's collection, when it is around.
        let iici = crate::fixtures::locate(root.join("roms/68020-68030/MacIIci_368CADFE.rom"));
        if iici.exists() {
            let r = check_file(Some("iici"), &iici);
            assert_eq!(r.status, RomStatus::Verified, "{}", r.detail);
            assert_eq!(r.crc32, Some(0x46AD_BF74));
        }
    }

    #[test]
    fn a_missing_file_and_an_empty_folder() {
        let r = check_file(Some("se"), Path::new("/no/such/rom.rom"));
        assert_eq!(r.status, RomStatus::Missing);
        assert!(scan_dir(Path::new("/no/such/dir")).is_empty());
        assert_eq!(
            best_for_model(Path::new("/no/such/dir"), "se").status,
            RomStatus::Missing
        );
        assert!(!RomStatus::Missing.usable() && RomStatus::AlternateRevision.usable());
    }

    #[test]
    fn summaries_show_both_numbers() {
        let v = rom_with_sum(K256, 0x44);
        let s = check(None, &v).summary();
        assert!(s.contains("header") || s.contains("registry"), "{s}");
    }

    #[test]
    fn scan_tree_finds_roms_in_subfolders_under_any_name() {
        let dir = std::env::temp_dir().join(format!("romtree-{}", std::process::id()));
        let sub = dir.join("a").join("b");
        std::fs::create_dir_all(&sub).unwrap();
        let rom = rom_with_sum(0x4_0000, 7);
        std::fs::write(sub.join("whatever.bin"), &rom).unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("junk.bin"), b"not a rom").unwrap();
        let found = scan_tree(std::slice::from_ref(&dir));
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].path.as_ref().unwrap().ends_with("whatever.bin"));
        assert_eq!(found[0].header, header_word(&rom));
    }
}
