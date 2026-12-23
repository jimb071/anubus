//! Apple's Open Firmware updaters for the first New World machines, read
//! on the host: the boot ROM image a `G3 Firmware` file carries.
//!
//! The Blue and White G3's "G3 Firmware Update 1.1" is a self-mounting
//! image (`.smi`: an NDIF disk image, [`crate::ndif`]) holding an updater
//! application and the file `G3 Firmware` (type `fmwr`). That file is not a
//! binary: it is a Forth script, which the machine's old Open Firmware
//! loads and runs, and which builds the new 1 MB ROM in memory before it
//! programs the flash. (The G4's updater keeps a binary image behind its
//! script instead: docs/ppc-g4.md.) What the script does to build the
//! image, and so what [`script_rom`] does:
//!
//! - its first line names the build: `\ BootROM for Yosemite,
//!   BuildVersion=0x000111F4, BuildDate=0x19990409`;
//! - the script as a whole is checked: Adler-32 over all but its last 14
//!   bytes, which are `\ h# XXXXXXXX` and a return, the expected value;
//! - the image starts as 1 MB of zeros;
//! - `tBASE XXXXXXXX + to tHERE` moves the write position to an offset;
//! - `dc85 TEXT` appends 32-bit big-endian words from base-85 text: five
//!   characters from `!` up make a word, most significant first, `z` is
//!   the word 0 and `y` the word `FFFFFFFF`;
//! - `1 tBASE OFF + LEN adler32 ... tBASE POS + !` stores the Adler-32 of
//!   `LEN` bytes at `OFF` in the word at `POS`, and the next line,
//!   `( adler32 ) XXXXXXXX <> abort" ..."`, gives the value it must have.
//!
//! The Yosemite script has three sections: the boot block at 0 (`0x4000`
//! bytes), and the same compressed Open Firmware image twice, as the
//! recovery copy at `0x8000` and the working copy at `0x80000`. `0x4000`
//! to `0x7FFF` is left to the machine (the script writes nothing there).
//!
//! The later updaters (Open Firmware 4.x: the Power Mac G4 Firmware Update
//! 4.2.8 and its kin) keep the image in binary behind a Forth script, in a
//! file of type `fw99` ([`binary_rom`]): the script, then a header (the
//! file's length, the ROM's size in 64 KB, the header's length, the build
//! and its date, the fill byte, the number of sections), then for each
//! section 24 bytes: type, flags (`80` present, `01` summed, `02` one
//! record a model, `04` kept from the old flash), where its bytes are in
//! the file, where it goes in the ROM, its size, the bytes the file holds
//! (the rest is the fill byte) and its Adler-32, which covers the section
//! but its last word and is stored in that word. The section of model
//! records holds, for each machine the file serves, 16 bytes (the record's
//! length, the product, a 12-byte name) and the 128-byte configuration
//! record, whose own Adler-32 is its last word. The file's last word is
//! the Adler-32 of all before it.

use crate::hfs_read::Volume;
use std::path::Path;

/// The size of the image a script builds.
pub const ROM_SIZE: usize = 0x10_0000;

/// One part of the image, as the script loads and checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Where the part starts in the ROM.
    pub offset: u32,
    /// The bytes the script's text held for it.
    pub loaded: u32,
    /// The bytes its checksum covers.
    pub summed: u32,
    /// Its Adler-32, as the script requires it and as stored in the ROM.
    pub adler32: u32,
}

/// A boot ROM built from an updater's script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptRom {
    /// The machine the script names ("Yosemite").
    pub machine: String,
    /// `BuildVersion`: `0x000111F4` is the release 1.1f4.
    pub build: u32,
    /// `BuildDate`, as BCD: `0x19990409`.
    pub date: u32,
    pub sections: Vec<Section>,
    /// The image, [`ROM_SIZE`] bytes.
    pub rom: Vec<u8>,
    /// The machines the file has a configuration record for (a binary
    /// firmware file; `machine` is the one built). Empty for a script.
    pub models: Vec<String>,
}

impl ScriptRom {
    /// The build as the Apple System Profiler shows a boot ROM's:
    /// `$0001.11f4` (the release Apple calls 1.1f4).
    pub fn version(&self) -> String {
        format!("${:04x}.{:04x}", self.build >> 16, self.build & 0xFFFF)
    }
}

/// Adler-32 from a starting value (1 for a new sum).
pub fn adler32(seed: u32, data: &[u8]) -> u32 {
    let (mut a, mut b) = (seed & 0xFFFF, seed >> 16);
    for &x in data {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    b << 16 | a
}

/// The Open Firmware images of a Yosemite boot ROM: where each starts
/// and the word that holds its Adler-32 (over everything before that
/// word): the recovery copy and the working copy.
pub const YOSEMITE_IMAGES: [(usize, usize); 2] = [(0x8000, 0x7_FFFC), (0x8_0000, 0xF_FFFC)];

/// Where a Yosemite Open Firmware image tests the processor, from the
/// image's start: `andi. r1,r1,0x0100` on one shifted left by the
/// processor version register's type, so only type 8 (the 750) passes.
/// Build 1.1f4 stops there with any other processor (the "G4 block" of
/// the G3 Firmware Update 1.1; the boot block before it takes a 7400).
const G4_TEST: usize = 0x3610;
const G4_TEST_750: [u8; 4] = [0x70, 0x21, 0x01, 0x00];
/// The same test passing type 12 (the 7400) as well.
const G4_TEST_750_7400: [u8; 4] = [0x70, 0x21, 0x11, 0x00];

/// Let the Open Firmware of a Yosemite boot ROM (build 1.1f4) start on a
/// 7400: the processor test of both images takes type 12 too, and each
/// image's Adler-32 is brought up to date (the boot block checks it and
/// stops without a good image). What the makers of G4 upgrade cards did
/// for the Blue and White G3, and how its board runs as the Power Mac G4
/// (PCI Graphics), whose own boot ROM this is not. False, and `image`
/// unchanged, when it is not such a ROM (a real G4 ROM needs nothing).
pub fn lift_g4_block(image: &mut [u8]) -> bool {
    if image.len() != ROM_SIZE {
        return false;
    }
    let good = |image: &[u8]| {
        YOSEMITE_IMAGES.iter().all(|&(start, sum)| {
            image[start + G4_TEST..][..4] == G4_TEST_750
                && adler32(1, &image[start..sum]).to_be_bytes() == image[sum..sum + 4]
        })
    };
    if !good(image) {
        return false;
    }
    for (start, sum) in YOSEMITE_IMAGES {
        image[start + G4_TEST..][..4].copy_from_slice(&G4_TEST_750_7400);
        let adler = adler32(1, &image[start..sum]);
        image[sum..sum + 4].copy_from_slice(&adler.to_be_bytes());
    }
    true
}

/// Does this look like an updater's script (its first line)?
pub fn is_script(data: &[u8]) -> bool {
    data.starts_with(b"\\ BootROM for ")
}

fn hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches("0x");
    u32::from_str_radix(s, 16).ok()
}

/// The text after `key` up to the next comma or the line's end.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = &line[line.find(key)? + key.len()..];
    Some(rest.split(',').next().unwrap_or(rest).trim())
}

/// Append the words of one `dc85` token at `pos`.
fn dc85(rom: &mut [u8], pos: &mut usize, text: &[u8]) -> Result<(), String> {
    let mut i = 0;
    while i < text.len() {
        let word = match text[i] {
            b'y' => {
                i += 1;
                u32::MAX
            }
            b'z' => {
                i += 1;
                0
            }
            _ => {
                let group = text.get(i..i + 5).ok_or("a base-85 group cut short")?;
                let mut w = 0u32;
                for &c in group {
                    if !(b'!'..=b'u').contains(&c) {
                        return Err(format!("{:?} in base-85 text", c as char));
                    }
                    // The script's own arithmetic wraps at 32 bits.
                    w = w.wrapping_mul(85).wrapping_add(u32::from(c - b'!'));
                }
                i += 5;
                w
            }
        };
        let at = rom
            .get_mut(*pos..*pos + 4)
            .ok_or("the script writes past the end of the ROM")?;
        at.copy_from_slice(&word.to_be_bytes());
        *pos += 4;
    }
    Ok(())
}

/// Build the ROM a `G3 Firmware` script describes, checking the script's
/// own checksum and each section's.
pub fn script_rom(script: &[u8]) -> Result<ScriptRom, String> {
    if !is_script(script) {
        return Err("not a firmware updater's script".into());
    }
    // The script's own check: all but the last 14 bytes against the value
    // those bytes give.
    let n = script.len();
    let tail = script
        .get(n.saturating_sub(14)..)
        .and_then(|t| std::str::from_utf8(t).ok())
        .and_then(|t| t.trim().strip_prefix("\\ h# "))
        .and_then(hex)
        .ok_or("no checksum at the end of the script")?;
    let sum = adler32(1, &script[..n - 14]);
    if sum != tail {
        return Err(format!(
            "the script is damaged: Adler-32 {sum:08X}, it says {tail:08X}"
        ));
    }
    let text = String::from_utf8_lossy(script);
    let mut lines = text.split(['\r', '\n']);
    let first = lines.next().unwrap_or_default();
    let machine = field(first, "BootROM for ").unwrap_or_default().to_string();
    let build = field(first, "BuildVersion=")
        .and_then(hex)
        .ok_or("no BuildVersion")?;
    let date = field(first, "BuildDate=").and_then(hex).unwrap_or(0);

    let mut rom = vec![0u8; ROM_SIZE];
    let mut sections: Vec<Section> = Vec::new();
    let (mut pos, mut start) = (0usize, 0usize);
    // The checksum computed by the line before a `( adler32 )` line.
    let mut computed: Option<(u32, u32, u32)> = None;
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["tBASE", off, "+", "to", "tHERE", ..] => {
                pos = hex(off).ok_or("a bad offset")? as usize;
                start = pos;
            }
            ["dc85", token] => dc85(&mut rom, &mut pos, token.as_bytes())?,
            ["1", "tBASE", off, "+", len, "adler32", rest @ ..] => {
                let (off, len) = (
                    hex(off).ok_or("a bad offset")?,
                    hex(len).ok_or("a bad length")?,
                );
                // `... tBASE POS + !` at the line's end.
                let at = match rest {
                    [.., "tBASE", at, "+", "!"] => hex(at).ok_or("a bad offset")?,
                    _ => return Err("a checksum that is not stored".into()),
                };
                let (o, l, a) = (off as usize, len as usize, at as usize);
                if o + l > ROM_SIZE || a + 4 > ROM_SIZE {
                    return Err("a checksum outside the ROM".into());
                }
                let sum = adler32(1, &rom[o..o + l]);
                rom[a..a + 4].copy_from_slice(&sum.to_be_bytes());
                computed = Some((off, len, sum));
            }
            ["(", "adler32", ")", want, "<>", ..] => {
                let want = hex(want).ok_or("a bad checksum")?;
                let (offset, summed, sum) =
                    computed.take().ok_or("a checksum with nothing summed")?;
                if sum != want {
                    return Err(format!(
                        "the section at {offset:06X} sums to {sum:08X}, the script wants {want:08X}"
                    ));
                }
                sections.push(Section {
                    offset,
                    loaded: (pos - start) as u32,
                    summed,
                    adler32: sum,
                });
            }
            _ => {}
        }
    }
    if sections.is_empty() {
        return Err("the script loads no sections".into());
    }
    Ok(ScriptRom {
        machine,
        build,
        date,
        sections,
        rom,
        models: Vec::new(),
    })
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

/// The bytes of one configuration record a model section holds.
const RECORD: usize = 0x80;

/// Where the binary header of a `fw99` file starts: the first place whose
/// first word is the file's length and whose header length fits its
/// section count. `None` for any other file.
fn binary_header(file: &[u8]) -> Option<usize> {
    let len = u32::try_from(file.len()).ok()?;
    (0..file.len().min(1 << 20).saturating_sub(20)).find(|&h| {
        be32(file, h) == Some(len)
            && be16(file, h + 6).map(usize::from) == Some(20 + 24 * usize::from(file[h + 19]))
            && file[h + 19] > 0
    })
}

/// Is this an Open Firmware 4.x updater's binary firmware file?
pub fn is_binary(file: &[u8]) -> bool {
    binary_header(file).is_some()
}

/// The models a binary firmware file has a configuration record for, each
/// with its 128-byte record.
fn model_records(records: &[u8]) -> Result<Vec<(String, &[u8])>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 16 <= records.len() {
        let n = usize::from(be16(records, at).unwrap_or(0));
        if n == 0 {
            break;
        }
        if n < 16 + RECORD || at + n > records.len() {
            return Err(format!("a model record of {n} bytes at {at:X}"));
        }
        let name = &records[at + 4..at + 16];
        let name = name.split(|&b| b == 0).next().unwrap_or_default();
        out.push((
            String::from_utf8_lossy(name).into_owned(),
            &records[at + 16..at + 16 + RECORD],
        ));
        at += n;
    }
    Ok(out)
}

/// Build the ROM a binary firmware file (type `fw99`, Open Firmware 4.x)
/// holds, with the configuration record of `model` (its name in the file,
/// such as `Sawtooth`; case is ignored), checking the file's Adler-32,
/// every section's and the record's. A file with records for several
/// models needs `model`; the error lists them.
pub fn binary_rom(file: &[u8], model: Option<&str>) -> Result<ScriptRom, String> {
    let h = binary_header(file).ok_or("not an Open Firmware updater's binary firmware file")?;
    let n = file.len();
    let want = be32(file, n - 4).unwrap_or(0);
    let sum = adler32(1, &file[..n - 4]);
    if sum != want {
        return Err(format!(
            "the firmware file is damaged: Adler-32 {sum:08X}, it says {want:08X}"
        ));
    }
    let size = usize::from(be16(file, h + 4).unwrap_or(0)) << 16;
    if size == 0 || size > 4 << 20 {
        return Err(format!("a ROM of {size} bytes"));
    }
    let build = be32(file, h + 8).unwrap_or(0);
    let date = be32(file, h + 12).unwrap_or(0);
    let fill = file[h + 16];
    let mut rom = vec![fill; size];
    let mut sections = Vec::new();
    let mut models = Vec::new();
    let mut machine = String::new();
    for i in 0..usize::from(file[h + 19]) {
        let s = h + 20 + 24 * i;
        let flags = file[s + 1];
        if flags & 0x80 == 0 {
            continue;
        }
        let word = |k: usize| be32(file, s + 4 + 4 * k).unwrap_or(0) as usize;
        let (pos, offset, len, stored) = (word(0), word(1), word(2), word(3));
        let adler = word(4) as u32;
        if offset + len > size || len < 4 {
            return Err(format!("section {i} lies outside the ROM"));
        }
        let bytes = file
            .get(pos..pos + stored)
            .ok_or(format!("section {i} lies outside the file"))?;
        if flags & 0x02 != 0 {
            // One configuration record a model.
            let records = model_records(bytes)?;
            models = records.iter().map(|r| r.0.clone()).collect();
            let pick = match model {
                Some(m) => records.iter().find(|r| r.0.eq_ignore_ascii_case(m)),
                None if records.len() == 1 => records.first(),
                None => None,
            };
            let Some((name, record)) = pick else {
                return Err(match model {
                    Some(m) => format!(
                        "no configuration record for {m}; the file has {}",
                        models.join(", ")
                    ),
                    None => format!(
                        "the file builds the ROM of several models: choose one of {}",
                        models.join(", ")
                    ),
                });
            };
            if len != RECORD {
                return Err(format!("a model section of {len} bytes"));
            }
            let own = adler32(1, &record[..RECORD - 4]);
            if be32(record, RECORD - 4) != Some(own) {
                return Err(format!("the configuration record for {name} is damaged"));
            }
            rom[offset..offset + RECORD].copy_from_slice(record);
            machine.clone_from(name);
            sections.push(Section {
                offset: offset as u32,
                loaded: RECORD as u32,
                summed: (RECORD - 4) as u32,
                adler32: own,
            });
            continue;
        }
        if stored > len {
            return Err(format!("section {i} holds more than its size"));
        }
        rom[offset..offset + stored].copy_from_slice(bytes);
        if flags & 0x01 != 0 {
            let end = offset + len - 4;
            let got = adler32(1, &rom[offset..end]);
            if got != adler {
                return Err(format!(
                    "the section at {offset:06X} sums to {got:08X}, the file wants {adler:08X}"
                ));
            }
            rom[end..end + 4].copy_from_slice(&got.to_be_bytes());
            sections.push(Section {
                offset: offset as u32,
                loaded: stored as u32,
                summed: (len - 4) as u32,
                adler32: got,
            });
        }
    }
    if sections.is_empty() {
        return Err("the firmware file holds no sections".into());
    }
    Ok(ScriptRom {
        machine,
        build,
        date,
        sections,
        rom,
        models,
    })
}

/// The models a firmware file builds the ROM of, by their names in the
/// file (a binary `fw99` file's configuration records; empty for a script,
/// which builds one machine's ROM). Nothing is checked beyond the layout.
pub fn firmware_models(file: &[u8]) -> Result<Vec<String>, String> {
    if is_script(file) {
        return Ok(Vec::new());
    }
    let h = binary_header(file).ok_or("not an Open Firmware updater's firmware file")?;
    for i in 0..usize::from(file[h + 19]) {
        let s = h + 20 + 24 * i;
        if file[s + 1] & 0x80 == 0 || file[s + 1] & 0x02 == 0 {
            continue;
        }
        let pos = be32(file, s + 4).unwrap_or(0) as usize;
        let stored = be32(file, s + 16).unwrap_or(0) as usize;
        let bytes = file
            .get(pos..pos + stored)
            .ok_or(format!("section {i} lies outside the file"))?;
        return Ok(model_records(bytes)?.into_iter().map(|r| r.0).collect());
    }
    Ok(Vec::new())
}

/// The models an updater file builds the ROM of ([`firmware_models`]).
pub fn models_in_update(path: &Path) -> Result<Vec<String>, String> {
    firmware_models(&firmware_in_update(path)?)
}

/// Build the ROM a firmware file holds, in either form: a `G3 Firmware`
/// script or a binary `fw99` file (`model` chooses its configuration
/// record; see [`binary_rom`]).
pub fn firmware_rom(file: &[u8], model: Option<&str>) -> Result<ScriptRom, String> {
    if is_script(file) {
        script_rom(file)
    } else if is_binary(file) {
        binary_rom(file, model)
    } else {
        Err("not an Open Firmware updater's firmware file".into())
    }
}

/// A small binary firmware file in the `fw99` form, made for tests (it
/// holds no Apple code): a 64 KB ROM of fill `FF` with a summed section of
/// 0x800 bytes at 0 (0x1000 long), a configuration record for each of
/// `models` at 0x3F00, and a section kept from the old flash at 0x4000.
pub fn synthetic_binary(models: &[&str]) -> Vec<u8> {
    let mut f = b"\\ Copyright: a test.\r\\ 00012345 20240101\rdoit\r".to_vec();
    let h = f.len();
    let boot: Vec<u8> = (0..0x800u32).map(|i| (i * 7 + 3) as u8).collect();
    let mut records = Vec::new();
    for (k, name) in models.iter().enumerate() {
        let mut rec = vec![0u8; RECORD];
        rec[..4].copy_from_slice(&[0xC9, 0x9C, 0x10, k as u8]);
        rec[8..8 + name.len().min(16)].copy_from_slice(&name.as_bytes()[..name.len().min(16)]);
        let sum = adler32(1, &rec[..RECORD - 4]);
        rec[RECORD - 4..].copy_from_slice(&sum.to_be_bytes());
        let mut n = [0u8; 12];
        n[..name.len().min(12)].copy_from_slice(&name.as_bytes()[..name.len().min(12)]);
        records.extend_from_slice(&((16 + RECORD) as u16).to_be_bytes());
        records.extend_from_slice(&(0x1000 + k as u16).to_be_bytes());
        records.extend_from_slice(&n);
        records.extend_from_slice(&rec);
    }
    let header = 20 + 3 * 24;
    let (boot_at, records_at) = (h + header, h + header + boot.len());
    let mut rom = vec![0xFFu8; 0x1000];
    rom[..boot.len()].copy_from_slice(&boot);
    let boot_sum = adler32(1, &rom[..0x1000 - 4]);
    let total = records_at + records.len() + 4;
    f.extend_from_slice(&(total as u32).to_be_bytes());
    f.extend_from_slice(&1u16.to_be_bytes());
    f.extend_from_slice(&(header as u16).to_be_bytes());
    f.extend_from_slice(&0x0001_2345u32.to_be_bytes());
    f.extend_from_slice(&0x2024_0101u32.to_be_bytes());
    f.extend_from_slice(&[0xFF, 0xFF, 0xFF, 3]);
    let section = |f: &mut Vec<u8>, kind: u8, flags: u8, w: [u32; 5]| {
        f.extend_from_slice(&[kind, flags, 0, 0]);
        for x in w {
            f.extend_from_slice(&x.to_be_bytes());
        }
    };
    section(
        &mut f,
        0,
        0x81,
        [boot_at as u32, 0, 0x1000, boot.len() as u32, boot_sum],
    );
    section(
        &mut f,
        1,
        0x87,
        [
            records_at as u32,
            0x3F00,
            RECORD as u32,
            records.len() as u32,
            0,
        ],
    );
    section(&mut f, 2, 0x04, [u32::MAX, 0x4000, 0x4000, 0, 0]);
    f.extend_from_slice(&boot);
    f.extend_from_slice(&records);
    let sum = adler32(1, &f);
    f.extend_from_slice(&sum.to_be_bytes());
    f
}

/// Is this a firmware file's type (`fmwr`, `fw99` and the like)?
fn firmware_type(t: &[u8; 4]) -> bool {
    t == b"fmwr" || t.starts_with(b"fw")
}

/// The firmware file of the updater volume `disk` (a raw or Disk Copy 4.2
/// image): its file of type `fmwr` or `fw99`.
fn firmware_on_volume(disk: &[u8]) -> Result<Vec<u8>, String> {
    let data = crate::DiskImage::from_bytes(disk).map_or_else(|_| disk.to_vec(), |d| d.data);
    let vol = Volume::open(&data)?;
    let entry = vol
        .entries()
        .iter()
        .find(|e| firmware_type(&e.file_type))
        .ok_or("no firmware file (type 'fmwr' or 'fw99') on the updater's volume")?;
    vol.read(entry, false)
        .ok_or_else(|| "the firmware file could not be read".to_string())
}

/// The firmware file of an updater as it was downloaded: a `.smi` in
/// MacBinary or BinHex (or with its AppleDouble file beside it), a StuffIt
/// archive holding the `.smi` (`.smi.sit`), a disk image already decoded,
/// or the firmware file itself.
pub fn firmware_in_update(path: &Path) -> Result<Vec<u8>, String> {
    if let Some(opened) = crate::ndif::open_wrapped(path) {
        return firmware_on_volume(&opened?.0);
    }
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if is_script(&data) || is_binary(&data) {
        return Ok(data);
    }
    if crate::stuffit::is_stuffit(&data) {
        let items = crate::archive::items(&data)?;
        let mut last = String::from("no updater disk image in the archive");
        for it in items.iter().filter(|i| !i.dir) {
            let f = &it.file;
            if firmware_type(&f.file_type()) {
                return Ok(f.data.clone());
            }
            let image = if crate::ndif::find_resource(&f.rsrc, b"bcem", 128).is_some() {
                crate::ndif::decode(&f.data, &f.rsrc)
            } else {
                Ok(f.data.clone())
            };
            match image.and_then(|d| firmware_on_volume(&d)) {
                Ok(fw) => return Ok(fw),
                Err(e) => last = format!("{}: {e}", f.name_text()),
            }
        }
        return Err(last);
    }
    firmware_on_volume(&data).map_err(|e| {
        let ext = path
            .extension()
            .map(|x| x.to_string_lossy().to_ascii_lowercase());
        if matches!(ext.as_deref(), Some("smi" | "img" | "dmg")) {
            format!(
                "{e} (a Disk Copy image needs its resource fork: use the MacBinary \
                 `.smi.bin`, the archive it came in, or keep its `._` AppleDouble file \
                 beside it)"
            )
        } else {
            e
        }
    })
}

/// The boot ROM an updater file holds (`model`: see [`binary_rom`]).
pub fn rom_in_update(path: &Path, model: Option<&str>) -> Result<ScriptRom, String> {
    firmware_rom(&firmware_in_update(path)?, model)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Five characters for a word, as the script's `(dc85)` reads them.
    fn enc(w: u32) -> String {
        match w {
            0 => "z".into(),
            u32::MAX => "y".into(),
            _ => (0..5)
                .rev()
                .map(|i| (b'!' + (w / 85u32.pow(i) % 85) as u8) as char)
                .collect(),
        }
    }

    /// A script in the updater's form: one section of `words` at `0x8000`,
    /// summed over `0x100` bytes with the sum stored at `0x80FC`.
    fn script(words: &[u32], want: Option<u32>) -> Vec<u8> {
        let mut rom = vec![0u8; ROM_SIZE];
        for (i, w) in words.iter().enumerate() {
            rom[0x8000 + 4 * i..0x8004 + 4 * i].copy_from_slice(&w.to_be_bytes());
        }
        let sum = want.unwrap_or_else(|| adler32(1, &rom[0x8000..0x80FC]));
        let text: String = words.iter().map(|&w| enc(w)).collect();
        let mut s = format!(
            "\\ BootROM for Testbed, BuildVersion=0x000111F4, BuildDate=0x19990409\r\
             hex\rtBASE 00008000 + to tHERE \\ 00008000 00000010\rdc85 {text}\r\r\
             1 tBASE 00008000 + 000000FC adler32 .\" , adler32=\" dup u. dup tBASE 000080FC + !\r\
             ( adler32 ) {sum:08X} <> abort\" adler32 doesn't match\" \rdoit\r\r"
        )
        .into_bytes();
        let whole = adler32(1, &s);
        s.extend_from_slice(format!("\\ h# {whole:08X}\r").as_bytes());
        s
    }

    #[test]
    fn a_script_builds_its_rom_and_checks_each_section() {
        let words = [0x4800_0100, 0, u32::MAX, 0x1234_5678, 0xFFFF_FFFE, 1];
        let s = script(&words, None);
        assert!(is_script(&s));
        let r = script_rom(&s).expect("builds");
        assert_eq!(r.machine, "Testbed");
        assert_eq!((r.build, r.date), (0x0001_11F4, 0x1999_0409));
        assert_eq!(r.version(), "$0001.11f4");
        assert_eq!(r.rom.len(), ROM_SIZE);
        for (i, w) in words.iter().enumerate() {
            let at = 0x8000 + 4 * i;
            assert_eq!(r.rom[at..at + 4], w.to_be_bytes(), "word {i}");
        }
        let sum = adler32(1, &r.rom[0x8000..0x80FC]);
        assert_eq!(r.rom[0x80FC..0x8100], sum.to_be_bytes(), "stored");
        assert_eq!(
            r.sections,
            [Section {
                offset: 0x8000,
                loaded: 24,
                summed: 0xFC,
                adler32: sum
            }]
        );
        // Nothing else is written.
        assert!(r.rom[..0x8000].iter().all(|&b| b == 0));
        assert!(r.rom[0x8100..].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_damaged_script_or_section_is_refused() {
        let good = script(&[7, 8, 9], None);
        // A changed byte anywhere fails the script's own checksum.
        let mut bad = good.clone();
        bad[100] ^= 1;
        assert!(script_rom(&bad).unwrap_err().contains("damaged"));
        // A section whose data does not give the sum the script wants.
        let e = script_rom(&script(&[7, 8, 9], Some(0x1234_5678))).unwrap_err();
        assert!(e.contains("008000") && e.contains("12345678"), "{e}");
        assert!(script_rom(b"not a script").is_err());
        assert!(!is_script(b"\\ something else"));
    }

    /// The G4 block of a Yosemite image is lifted with its checksums kept
    /// good, and only in an image that has it.
    #[test]
    fn the_g4_block_is_lifted_with_the_images_sums() {
        let mut rom = vec![0u8; ROM_SIZE];
        assert!(!lift_g4_block(&mut rom), "no processor test there");
        for (start, sum) in YOSEMITE_IMAGES {
            rom[start + G4_TEST..][..4].copy_from_slice(&G4_TEST_750);
            let a = adler32(1, &rom[start..sum]);
            rom[sum..sum + 4].copy_from_slice(&a.to_be_bytes());
        }
        let before = rom.clone();
        assert!(lift_g4_block(&mut rom));
        for (start, sum) in YOSEMITE_IMAGES {
            assert_eq!(rom[start + G4_TEST..][..4], G4_TEST_750_7400);
            assert_eq!(
                adler32(1, &rom[start..sum]).to_be_bytes(),
                rom[sum..sum + 4]
            );
        }
        let changed = rom.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert!((2..=10).contains(&changed), "{changed} bytes changed");
        // Done once: the test is no longer the 750's alone.
        assert!(!lift_g4_block(&mut rom));
        // A bad sum: left alone.
        let mut bad = before.clone();
        bad[0x9000] ^= 1;
        assert!(!lift_g4_block(&mut bad));
        assert!(!lift_g4_block(&mut [0u8; 16]));
    }

    #[test]
    fn adler32_continues_from_a_sum() {
        assert_eq!(adler32(1, b"Wikipedia"), 0x11E6_0398);
        assert_eq!(adler32(adler32(1, b"Wiki"), b"pedia"), 0x11E6_0398);
    }

    /// Recompute a synthetic file's own Adler-32 after an edit.
    fn resum(f: &mut [u8]) {
        let n = f.len();
        let sum = adler32(1, &f[..n - 4]);
        f[n - 4..].copy_from_slice(&sum.to_be_bytes());
    }

    #[test]
    fn a_binary_firmware_file_builds_the_rom_of_the_model_chosen() {
        let f = synthetic_binary(&["Alpha", "Beta"]);
        assert!(is_binary(&f) && !is_script(&f));
        let r = binary_rom(&f, Some("beta")).expect("built");
        assert_eq!(r.machine, "Beta");
        assert_eq!(r.models, ["Alpha", "Beta"]);
        assert_eq!(
            (r.build, r.date, r.version().as_str()),
            (0x1_2345, 0x2024_0101, "$0001.2345")
        );
        assert_eq!(r.rom.len(), 0x1_0000);
        // The stored bytes, the fill, the section's sum in its last word.
        assert_eq!(r.rom[1], 10);
        assert_eq!(r.rom[0x800..0xFFC], [0xFF; 0x7FC]);
        let sum = adler32(1, &r.rom[..0xFFC]);
        assert_eq!(r.rom[0xFFC..0x1000], sum.to_be_bytes());
        // Beta's record, and the section kept from the old flash left as fill.
        assert_eq!(r.rom[0x3F00..0x3F04], [0xC9, 0x9C, 0x10, 1]);
        assert_eq!(&r.rom[0x3F08..0x3F0C], b"Beta");
        assert_eq!(r.rom[0x4000..0x8000], [0xFF; 0x4000]);
        let at: Vec<(u32, u32)> = r.sections.iter().map(|s| (s.offset, s.summed)).collect();
        assert_eq!(at, [(0, 0xFFC), (0x3F00, 0x7C)]);
        // The same through `firmware_rom`, and one model needs no choice.
        assert_eq!(firmware_rom(&f, Some("BETA")).expect("built").rom, r.rom);
        let one = synthetic_binary(&["Only"]);
        assert_eq!(binary_rom(&one, None).expect("built").machine, "Only");
        // The models are listed before any is chosen.
        assert_eq!(firmware_models(&f).expect("listed"), ["Alpha", "Beta"]);
        assert_eq!(firmware_models(&one).expect("listed"), ["Only"]);
        assert!(firmware_models(b"not firmware").is_err());
    }

    #[test]
    fn a_binary_firmware_file_that_does_not_check_out_is_refused() {
        let f = synthetic_binary(&["Alpha", "Beta"]);
        let e = binary_rom(&f, None).unwrap_err();
        assert!(e.contains("choose one of Alpha, Beta"), "{e}");
        let e = binary_rom(&f, Some("Gamma")).unwrap_err();
        assert!(e.contains("no configuration record for Gamma"), "{e}");
        // A byte of the image changed: the file's own sum, then (with that
        // sum made good) the section's.
        let h = binary_header(&f).expect("header");
        let boot = h + 20 + 3 * 24;
        let mut bad = f.clone();
        bad[boot + 5] ^= 1;
        assert!(binary_rom(&bad, Some("Alpha"))
            .unwrap_err()
            .contains("firmware file is damaged"));
        resum(&mut bad);
        let e = binary_rom(&bad, Some("Alpha")).unwrap_err();
        assert!(e.contains("the section at 000000 sums to"), "{e}");
        // A damaged record.
        let mut bad = f.clone();
        bad[boot + 0x800 + 16 + 40] ^= 1;
        resum(&mut bad);
        let e = binary_rom(&bad, Some("Alpha")).unwrap_err();
        assert!(e.contains("record for Alpha is damaged"), "{e}");
        // A section past the ROM's end.
        let mut bad = f.clone();
        bad[h + 20 + 8..h + 20 + 12].copy_from_slice(&0xF800u32.to_be_bytes());
        resum(&mut bad);
        assert!(binary_rom(&bad, Some("Alpha"))
            .unwrap_err()
            .contains("outside the ROM"));
        // Not a firmware file at all.
        assert!(firmware_rom(b"hello", None).is_err());
        assert!(!is_binary(&f[..f.len() - 1]));
    }

    #[test]
    fn the_firmware_file_is_found_in_an_updater_volume_ndif_image_or_archive() {
        use crate::hfs_tree::{TreeDir, TreeFile};
        let fw = synthetic_binary(&["Alpha", "Beta"]);
        let dir = crate::fixtures::ScratchDir::new("fw-update");
        let file = |name: &str, t: &[u8; 4], data: Vec<u8>| TreeFile {
            name: name.into(),
            file_type: *t,
            creator: *b"fg43",
            flags: 0,
            created: 0,
            modified: 0,
            data,
            rsrc: Vec::new(),
        };
        let root = TreeDir {
            name: "Update".into(),
            files: vec![
                file("Read Me", b"TEXT", b"hello".to_vec()),
                file("Test Firmware", b"fw99", fw.clone()),
            ],
            dirs: Vec::new(),
        };
        let volume = crate::hfs_tree::build_tree_auto("Update", &root, 0).expect("volume");
        // The firmware file itself, and a plain volume image.
        let bare = dir.join("firmware");
        std::fs::write(&bare, &fw).expect("write");
        assert_eq!(firmware_in_update(&bare).expect("found"), fw);
        let plain = dir.join("update.img");
        std::fs::write(&plain, &volume).expect("write");
        assert_eq!(firmware_in_update(&plain).expect("found"), fw);
        // An NDIF image (the `.smi`) in a StuffIt archive.
        let (data, rsrc) = crate::ndif::encode(&volume, "Update", 64, true);
        let mut smi = crate::macfile::MacFile::new(b"Update.smi", *b"APPL", *b"oneb");
        smi.data = data;
        smi.rsrc = rsrc;
        let sit = crate::sit_write::write(
            &[crate::sit_write::Entry::File(smi)],
            crate::sit_write::Method::Lzw,
        )
        .expect("archive");
        let archived = dir.join("update.smi.sit");
        std::fs::write(&archived, &sit).expect("write");
        assert_eq!(firmware_in_update(&archived).expect("found"), fw);
        let r = rom_in_update(&archived, Some("Alpha")).expect("built");
        assert_eq!(r.machine, "Alpha");
        // A volume without one.
        let other = TreeDir {
            name: "Other".into(),
            files: vec![file("Read Me", b"TEXT", b"hello".to_vec())],
            dirs: Vec::new(),
        };
        let none = dir.join("other.img");
        let v = crate::hfs_tree::build_tree_auto("Other", &other, 0).expect("volume");
        std::fs::write(&none, v).expect("write");
        assert!(firmware_in_update(&none)
            .unwrap_err()
            .contains("no firmware file"));
    }

    /// Apple's G3 Firmware Update 1.1, when the collection has it: the
    /// Yosemite ROM 1.1f4, every checksum right.
    #[test]
    fn the_blue_and_white_g3_update_gives_its_boot_rom() {
        let Some(root) = std::env::var_os("ANUBUS_FIXTURES_DIR") else {
            crate::fixtures::skip("missing G3_Firmware_Update_1.1.smi.bin");
            return;
        };
        let path = Path::new(&root).join("G3_Firmware_Update_1.1.smi.bin");
        if !path.is_file() {
            crate::fixtures::skip("missing G3_Firmware_Update_1.1.smi.bin");
            return;
        }
        let r = rom_in_update(&path, None).expect("the updater's ROM");
        assert_eq!(r.machine, "Yosemite");
        assert_eq!(r.version(), "$0001.11f4");
        assert_eq!(r.date, 0x1999_0409);
        let at: Vec<(u32, u32)> = r.sections.iter().map(|s| (s.offset, s.adler32)).collect();
        assert_eq!(
            at,
            [
                (0, 0x4E40_465A),
                (0x8000, 0xB9C7_F354),
                (0x8_0000, 0xDB26_F354)
            ]
        );
        // The reset vector holds code, and the image is recognised.
        assert_ne!(r.rom[0x100..0x104], [0; 4]);
        let e = crate::rom_db::identify(&r.rom).expect("in the registry");
        assert!(e.models.contains(&"g3bw"), "{:?}", e.models);
    }

    /// Apple's Power Mac G4 Firmware Update 4.2.8 as it was archived (the
    /// `.smi` in StuffIt), when the collection has it: with the Sawtooth
    /// record, the G4 (AGP) boot ROM 4.2.8f1 the registry knows; with
    /// another model's, the same build with that record.
    #[test]
    fn the_g4_update_gives_the_sawtooth_boot_rom() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = crate::fixtures::locate(
            root.join("disks/Macintosh/ROM/PowerPC/G4-FW-Update-4-2-8.smi.sit"),
        );
        if !crate::fixtures::exists(&path) {
            return;
        }
        let e = rom_in_update(&path, None).unwrap_err();
        assert!(e.contains("Sawtooth") && e.contains("Pismo"), "{e}");
        let models = models_in_update(&path).expect("listed");
        assert_eq!(models.len(), 26);
        assert!(models.iter().any(|m| m == "Sawtooth"), "{models:?}");
        let r = rom_in_update(&path, Some("Sawtooth")).expect("the updater's ROM");
        assert_eq!((r.version().as_str(), r.date), ("$0004.28f1", 0x2001_1011));
        assert_eq!(r.models.len(), 26);
        assert_eq!(crate::rom_db::crc32(&r.rom), 0xEF98_482C);
        let e = crate::rom_db::identify(&r.rom).expect("in the registry");
        assert!(e.models.contains(&"g4sawtooth"), "{:?}", e.models);
        let pismo = rom_in_update(&path, Some("Pismo")).expect("built");
        assert_eq!(pismo.rom[..0x3F00], r.rom[..0x3F00]);
        assert_eq!(pismo.rom[0x3F00..0x3F04], [0xC9, 0x9C, 0x30, 0xC1]);
    }
}
