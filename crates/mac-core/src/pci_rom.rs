//! PCI expansion ("option") ROM images, as a card's expansion ROM base
//! address register (`0x30`) shows them to firmware.
//!
//! A ROM is a chain of images. Each starts with the signature `55 AA`; the
//! little-endian word at `+0x18` points to its PCI data structure (`PCIR`):
//! vendor and device IDs (`+4`, `+6`), its own length (`+0xA`), revision
//! (`+0xC`), class code (`+0xD`, three bytes), the image length in 512-byte
//! units (`+0x10`), the code revision (`+0x12`), the code type (`+0x14`: 0
//! x86, 1 Open Firmware, 3 EFI) and the indicator (`+0x15`, bit 7: the last
//! image). In an Open Firmware image the word at `+2` is the offset of the
//! FCode program, which starts with an FCode header: a start token (`F0`,
//! `F1`, `F2`, `F3` or the old `FD`), a format byte, a 16-bit checksum (the
//! sum of the program's bytes after the header) and the program's 32-bit
//! length including the header, both big-endian.
//!
//! Apple's Mac cards carry one Open Firmware image whose FCode builds the
//! card's node and, in `driver,AAPL,MacOS,PowerPC`, the Mac OS driver (a
//! PEF container, `Joy!peff`).

use std::path::{Path, PathBuf};

/// The FCode program at the start of an Open Firmware image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fcode {
    /// Offset of the header in the ROM file.
    pub offset: usize,
    pub start: u8,
    pub format: u8,
    pub checksum: u16,
    /// The program's length, header included.
    pub len: u32,
    /// The checksum of the bytes the file holds (`None` when the program
    /// runs past the end of the file).
    pub computed: Option<u16>,
}

/// One image of the chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Offset of the image in the ROM file.
    pub offset: usize,
    /// The length the PCI data structure gives.
    pub len: usize,
    pub vendor: u16,
    pub device: u16,
    pub class: u32,
    pub revision: u16,
    pub code_type: u8,
    pub last: bool,
    pub fcode: Option<Fcode>,
}

impl Image {
    pub fn code_type_name(&self) -> &'static str {
        match self.code_type {
            0 => "x86",
            1 => "Open Firmware",
            2 => "PA-RISC",
            3 => "EFI",
            _ => "unknown",
        }
    }
}

/// A parsed expansion ROM file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionRom {
    pub size: usize,
    pub images: Vec<Image>,
}

fn le16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// The start tokens an FCode program may begin with.
const FCODE_STARTS: [u8; 5] = [0xF0, 0xF1, 0xF2, 0xF3, 0xFD];

fn fcode_at(rom: &[u8], o: usize) -> Option<Fcode> {
    let start = *rom.get(o)?;
    if !FCODE_STARTS.contains(&start) {
        return None;
    }
    let len = be32(rom, o + 4)?;
    let end = o.checked_add(len as usize)?;
    let computed = rom
        .get(o + 8..end)
        .map(|body| body.iter().fold(0u16, |s, &b| s.wrapping_add(u16::from(b))));
    Some(Fcode {
        offset: o,
        start,
        format: rom[o + 1],
        checksum: be16(rom, o + 2)?,
        len,
        computed,
    })
}

impl OptionRom {
    /// Parse `rom`; an error when it does not start with a valid image
    /// (signature, `PCIR` structure inside the file). Images after the
    /// first that are damaged end the chain.
    pub fn parse(rom: &[u8]) -> Result<OptionRom, String> {
        let mut images = Vec::new();
        let mut o = 0usize;
        loop {
            let image = Self::image_at(rom, o);
            let image = match (image, images.is_empty()) {
                (Ok(i), _) => i,
                (Err(e), true) => return Err(e),
                (Err(_), false) => break,
            };
            let (last, len) = (image.last, image.len);
            images.push(image);
            if last || len == 0 || o + len >= rom.len() {
                break;
            }
            o += len;
        }
        Ok(OptionRom {
            size: rom.len(),
            images,
        })
    }

    fn image_at(rom: &[u8], o: usize) -> Result<Image, String> {
        if rom.get(o..o + 2) != Some(&[0x55, 0xAA][..]) {
            return Err(format!("no 55 AA signature at {o:#x}"));
        }
        let p = o + usize::from(le16(rom, o + 0x18).ok_or("the header is cut short")?);
        if rom.get(p..p + 4) != Some(&b"PCIR"[..]) || rom.len() < p + 0x18 {
            return Err(format!("no PCIR structure at {p:#x}"));
        }
        let class =
            u32::from(rom[p + 0xD]) | u32::from(rom[p + 0xE]) << 8 | u32::from(rom[p + 0xF]) << 16;
        let code_type = rom[p + 0x14];
        let fcode = (code_type == 1)
            .then(|| le16(rom, o + 2))
            .flatten()
            .filter(|&off| off != 0)
            .and_then(|off| fcode_at(rom, o + usize::from(off)));
        Ok(Image {
            offset: o,
            len: usize::from(le16(rom, p + 0x10).unwrap_or(0)) * 512,
            vendor: le16(rom, p + 4).unwrap_or(0),
            device: le16(rom, p + 6).unwrap_or(0),
            class,
            revision: le16(rom, p + 0x12).unwrap_or(0),
            code_type,
            last: rom[p + 0x15] & 0x80 != 0,
            fcode,
        })
    }

    /// The Open Firmware image, if there is one.
    pub fn open_firmware(&self) -> Option<&Image> {
        self.images.iter().find(|i| i.code_type == 1)
    }

    /// What is wrong with a ROM that parses: images or an FCode program
    /// that run past the end of the file (a partial dump), or an FCode
    /// checksum that does not match.
    pub fn problems(&self) -> Vec<String> {
        let mut v = Vec::new();
        for i in &self.images {
            if i.offset + i.len > self.size {
                v.push(format!(
                    "the {} image says {} bytes but the file has {} from its start (a partial dump)",
                    i.code_type_name(),
                    i.len,
                    self.size - i.offset
                ));
            }
            if let Some(f) = &i.fcode {
                match f.computed {
                    None => v.push(format!(
                        "the FCode program is {} bytes and runs past the end of the file",
                        f.len
                    )),
                    Some(c) if c != f.checksum => v.push(format!(
                        "the FCode checksum is {c:04X}, its header says {:04X}",
                        f.checksum
                    )),
                    Some(_) => {}
                }
            }
        }
        v
    }

    /// One line for a list.
    pub fn summary(&self) -> String {
        let first = &self.images[0];
        let kinds: Vec<&str> = self.images.iter().map(Image::code_type_name).collect();
        format!(
            "PCI {:04X}:{:04X} class {:06X}, {} KB, images: {}",
            first.vendor,
            first.device,
            first.class,
            self.size / 1024,
            kinds.join(", ")
        )
    }
}

/// Whether `rom` starts like an expansion ROM (`55 AA` and a `PCIR`
/// structure).
pub fn is_option_rom(rom: &[u8]) -> bool {
    OptionRom::parse(rom).is_ok()
}

/// Where expansion ROMs go, under the ROM folder.
pub const EXPANSION_DIR: &str = "PowerPC/expansion";

/// One expansion ROM file found by [`scan`].
#[derive(Clone, Debug)]
pub struct ExpansionReport {
    pub path: PathBuf,
    /// The parsed ROM, or why it is not one.
    pub rom: Result<OptionRom, String>,
}

impl ExpansionReport {
    /// The ROM parses and has an Open Firmware image (what a Mac uses).
    pub fn usable_on_a_mac(&self) -> bool {
        self.rom.as_ref().is_ok_and(|r| r.open_firmware().is_some())
    }
}

/// Check one file as an expansion ROM.
pub fn check_file(path: &Path) -> ExpansionReport {
    let rom = std::fs::read(path)
        .map_err(|e| format!("{}: {e}", path.display()))
        .and_then(|b| OptionRom::parse(&b));
    ExpansionReport {
        path: path.to_path_buf(),
        rom,
    }
}

/// The `.rom` and `.bin` files of `dir` (not its subfolders), each
/// checked as an expansion ROM, by name.
pub fn scan(dir: &Path) -> Vec<ExpansionReport> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("rom") || x.eq_ignore_ascii_case("bin"))
        })
        .collect();
    paths.sort();
    paths.iter().map(|p| check_file(p)).collect()
}

/// A small ROM image for tests: one Open Firmware image of `vendor:device`
/// with the FCode program `fcode` (tokens after the 8-byte header, which is
/// filled in), padded to `size` bytes.
pub fn build_open_firmware(
    vendor: u16,
    device: u16,
    class: u32,
    fcode: &[u8],
    size: usize,
) -> Vec<u8> {
    let mut rom = vec![0xFF; size];
    rom[0] = 0x55;
    rom[1] = 0xAA;
    rom[2..4].copy_from_slice(&0x40u16.to_le_bytes());
    rom[4..0x18].fill(0);
    rom[0x18..0x1A].copy_from_slice(&0x20u16.to_le_bytes());
    let p = 0x20;
    rom[p..p + 0x20].fill(0);
    rom[p..p + 4].copy_from_slice(b"PCIR");
    rom[p + 4..p + 6].copy_from_slice(&vendor.to_le_bytes());
    rom[p + 6..p + 8].copy_from_slice(&device.to_le_bytes());
    rom[p + 0xA..p + 0xC].copy_from_slice(&0x18u16.to_le_bytes());
    rom[p + 0xD..p + 0x10].copy_from_slice(&class.to_le_bytes()[..3]);
    rom[p + 0x10..p + 0x12].copy_from_slice(&((size / 512) as u16).to_le_bytes());
    rom[p + 0x14] = 1;
    rom[p + 0x15] = 0x80;
    let f = 0x40;
    let len = 8 + fcode.len();
    let sum = fcode
        .iter()
        .fold(0u16, |s, &b| s.wrapping_add(u16::from(b)));
    rom[f] = 0xF1;
    rom[f + 1] = 0x08;
    rom[f + 2..f + 4].copy_from_slice(&sum.to_be_bytes());
    rom[f + 4..f + 8].copy_from_slice(&(len as u32).to_be_bytes());
    rom[f + 8..f + len].copy_from_slice(fcode);
    rom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_firmware_image_parses_with_its_fcode_header() {
        let rom = build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0x12, 0x34, 0x00], 0x800);
        let r = OptionRom::parse(&rom).expect("parses");
        assert_eq!(r.images.len(), 1);
        let i = r.open_firmware().expect("an OF image");
        assert_eq!((i.vendor, i.device, i.class), (0x1000, 0x000F, 0x01_0000));
        assert!(i.last);
        assert_eq!(i.len, 0x800);
        let f = i.fcode.as_ref().expect("FCode");
        assert_eq!((f.offset, f.start, f.len), (0x40, 0xF1, 11));
        assert_eq!(f.computed, Some(0x46));
        assert_eq!(f.checksum, 0x46);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert!(r.summary().contains("1000:000F"), "{}", r.summary());
    }

    #[test]
    fn a_cut_dump_and_a_bad_checksum_are_problems_not_errors() {
        let mut rom = build_open_firmware(0x1002, 0x5245, 0x03_0000, &[1, 2, 3], 0x1000);
        rom.truncate(0x800);
        let r = OptionRom::parse(&rom).expect("still a ROM");
        assert_eq!(r.problems().len(), 1, "{:?}", r.problems());
        let mut rom = build_open_firmware(0x1002, 0x5245, 0x03_0000, &[1, 2, 3], 0x800);
        rom[0x48] = 9;
        let r = OptionRom::parse(&rom).expect("parses");
        assert!(r.problems()[0].contains("checksum"), "{:?}", r.problems());
    }

    #[test]
    fn a_chain_of_images_is_followed_to_the_last() {
        let mut x86 = build_open_firmware(0x1000, 0x0001, 0x01_0000, &[], 0x800);
        x86[0x20 + 0x14] = 0; // x86
        x86[0x20 + 0x15] = 0; // not the last
        let of = build_open_firmware(0x1000, 0x0001, 0x01_0000, &[0], 0x800);
        let rom = [x86, of].concat();
        let r = OptionRom::parse(&rom).expect("parses");
        assert_eq!(r.images.len(), 2);
        assert_eq!(r.open_firmware().map(|i| i.offset), Some(0x800));
    }

    #[test]
    fn other_files_are_not_option_roms() {
        assert!(OptionRom::parse(&[0u8; 64]).is_err());
        let mut rom = build_open_firmware(1, 2, 3, &[], 0x800);
        rom[0x20] = b'X';
        assert!(OptionRom::parse(&rom).unwrap_err().contains("PCIR"));
        assert!(!is_option_rom(&[0x55, 0xAA]));
    }

    /// The dumps in `roms/PowerPC/expansion/` (when present) parse; the
    /// Rage 128 Mac card's is a partial dump (32 KB of a 74 KB image).
    #[test]
    fn the_expansion_folder_holds_option_roms_when_present() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../roms")
            .join(EXPANSION_DIR);
        for r in scan(&dir) {
            let rom = r
                .rom
                .as_ref()
                .unwrap_or_else(|e| panic!("{}: {e}", r.path.display()));
            assert!(!rom.images.is_empty());
        }
        let rage = dir.join("rage-128-pci-mac-6a496d313fec8451228008.ROM");
        if rage.is_file() {
            let r = check_file(&rage);
            assert!(r.usable_on_a_mac());
            let rom = r.rom.unwrap();
            let i = rom.open_firmware().unwrap();
            assert_eq!((i.vendor, i.device, i.class), (0x1002, 0x5245, 0x03_0000));
            assert_eq!(i.fcode.as_ref().map(|f| f.offset), Some(0x40));
            assert!(!rom.problems().is_empty(), "the dump is partial");
        }
    }
}
