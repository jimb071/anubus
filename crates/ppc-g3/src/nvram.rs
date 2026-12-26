//! Open Firmware's configuration variables in the Beige G3's 8 KB NVRAM.
//!
//! Old World Open Firmware (2.0f1 here) does not use CHRP partitions. Its
//! variables sit in one block at NVRAM offset `0x1800`, 0x800 bytes long
//! (layout read back from what the ROM itself writes after `setenv`):
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | `0x00` | 2 | magic `0x1275` |
//! | `0x02` | 1 | version (5) |
//! | `0x03` | 1 | size in 256-byte pages (8) |
//! | `0x04` | 2 | checksum: one's complement of the one's-complement sum of the block's big-endian 16-bit words (this field as zero) |
//! | `0x06` | 2 | "here": NVRAM offset of the end of the fixed part (`0x185C`) |
//! | `0x08` | 2 | "top": NVRAM offset of the lowest string byte |
//! | `0x0A` | 2 | next block (0) |
//! | `0x0C` | 1 | the eight flags, `little-endian?` = `0x80` down to `use-nvramrc?` = `0x01` |
//! | `0x10` | 9 x 4 | the integer variables |
//! | `0x34` | 10 x 4 | the string variables: NVRAM offset and length, 16 bits each |
//! | ...`0x7FF` | | string bytes, packed downwards from the end of the block |
//!
//! A block whose magic or checksum is wrong is replaced by the firmware with
//! its defaults at start-up. The firmware also keeps a second block of the
//! same form at `0x1400` (version 1, 4 pages) that it creates itself; it is
//! not modelled here.

/// NVRAM offset of the Open Firmware block.
pub const OF_BLOCK: usize = 0x1800;
/// Its length.
pub const OF_BLOCK_SIZE: usize = 0x800;
const MAGIC: u16 = 0x1275;
/// The firmware's default `boot-device`: the Mac OS in the ROM.
pub const BOOT_ROM: &str = "/AAPL,ROM";

/// The Mac OS's extended PRAM (256 bytes) in this machine's NVRAM: Cuda's
/// own PRAM is not used.
pub const XPRAM: usize = 0x1300;
/// Where the ROM keeps the extended PRAM's signature, `NuMc`; it sets all
/// 256 bytes to its defaults when it is missing.
pub const XPRAM_SIGNATURE: std::ops::Range<usize> = XPRAM + 0x0C..XPRAM + 0x10;
/// The start-up disk's record in the extended PRAM (four bytes).
pub const STARTUP_RECORD: usize = XPRAM + 0x78;

/// The record that starts from the master on ATA cell `cell` (0: the hard
/// disk, 1: the CD-ROM drive), as Mac OS 9.2.2's Startup Disk control panel
/// writes it but for the second byte, the partition's number there, which
/// the ROM starts without.
pub const fn startup_record_for_ata(cell: u8) -> [u8; 4] {
    [cell, 0, 0x20, 0]
}

/// The record that starts from the disk at SCSI `id` on MESH, as the
/// control panel writes it.
pub const fn startup_record_for_scsi(id: u8) -> [u8; 4] {
    [id << 3, 1, 0, 0]
}

/// The record that starts from the disk at SCSI `id` on a SCSI card in the
/// Beige G3's PCI slot `slot`, as the control panel writes it: MESH's with
/// the slot's PCI device number (`A1` is 13) in the third byte. `None` for
/// a slot the machine does not have.
pub fn startup_record_for_card(slot: &str, id: u8) -> Option<[u8; 4]> {
    let slots = crate::pci_slots(crate::Board::Gossamer);
    let dev = slots.iter().find(|s| s.name == slot)?.dev;
    Some([id << 3, 1, dev, 0])
}

const FIXED_END: usize = 0x5C;

/// The flag variables, most significant bit first.
pub const FLAG_NAMES: [&str; 8] = [
    "little-endian?",
    "real-mode?",
    "auto-boot?",
    "diag-switch?",
    "fcode-debug?",
    "oem-banner?",
    "oem-logo?",
    "use-nvramrc?",
];
/// The integer variables in storage order.
pub const INT_NAMES: [&str; 9] = [
    "real-base",
    "real-size",
    "virt-base",
    "virt-size",
    "load-base",
    "pci-probe-list",
    "screen-#columns",
    "screen-#rows",
    "selftest-#megs",
];
/// The string variables in storage order.
pub const STRING_NAMES: [&str; 10] = [
    "boot-device",
    "boot-file",
    "diag-device",
    "diag-file",
    "input-device",
    "output-device",
    "oem-banner",
    "oem-logo",
    "nvramrc",
    "boot-command",
];

/// The Open Firmware variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfConfig {
    pub flags: u8,
    pub ints: [u32; 9],
    pub strings: [String; 10],
}

impl Default for OfConfig {
    /// The firmware's own defaults (`printenv`'s DEFAULT column).
    fn default() -> OfConfig {
        let s = |v: &str| v.to_string();
        OfConfig {
            flags: 0x20, // auto-boot?
            ints: [
                0xFFFF_FFFF,
                0x0010_0000,
                0xFFFF_FFFF,
                0x0010_0000,
                0x4000,
                0xFFFF_FFFF,
                100,
                40,
                0,
            ],
            strings: [
                s("/AAPL,ROM"),
                s(""),
                s("fd:diags"),
                s(""),
                s("kbd"),
                s("screen"),
                s(""),
                s(""),
                s(""),
                s("boot"),
            ],
        }
    }
}

/// The block checksum (with the checksum field taken as zero).
pub fn checksum(block: &[u8]) -> u16 {
    let mut sum = 0u32;
    for (i, pair) in block.chunks(2).enumerate() {
        if i == 2 {
            continue; // the checksum field itself
        }
        sum += u32::from(pair[0]) << 8 | u32::from(pair.get(1).copied().unwrap_or(0));
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

fn parse_int(v: &str) -> Option<u32> {
    let v = v.trim();
    if let Some(neg) = v.strip_prefix('-') {
        return u32::from_str_radix(neg, 16).ok().map(u32::wrapping_neg);
    }
    u32::from_str_radix(v, 16).ok()
}

impl OfConfig {
    /// Set a variable by name the way `setenv` would: flags take
    /// `true`/`false`, integers are hexadecimal (`-1` allowed). Returns false
    /// for an unknown name or a value that does not parse.
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        if let Some(i) = FLAG_NAMES.iter().position(|n| *n == name) {
            let bit = 0x80u8 >> i;
            match value {
                "true" => self.flags |= bit,
                "false" => self.flags &= !bit,
                _ => return false,
            }
            return true;
        }
        if let Some(i) = INT_NAMES.iter().position(|n| *n == name) {
            return match parse_int(value) {
                Some(v) => {
                    self.ints[i] = v;
                    true
                }
                None => false,
            };
        }
        if let Some(i) = STRING_NAMES.iter().position(|n| *n == name) {
            self.strings[i] = value.to_string();
            return true;
        }
        false
    }

    /// A variable's value as `printenv` shows it.
    pub fn get(&self, name: &str) -> Option<String> {
        if let Some(i) = FLAG_NAMES.iter().position(|n| *n == name) {
            return Some((self.flags & (0x80 >> i) != 0).to_string());
        }
        if let Some(i) = INT_NAMES.iter().position(|n| *n == name) {
            let v = self.ints[i];
            return Some(if v == 0xFFFF_FFFF {
                "-1".to_string()
            } else {
                format!("{v:x}")
            });
        }
        STRING_NAMES
            .iter()
            .position(|n| *n == name)
            .map(|i| self.strings[i].clone())
    }

    /// The 0x800-byte block, or `None` when the strings do not fit.
    pub fn to_block(&self) -> Option<Vec<u8>> {
        let mut b = vec![0u8; OF_BLOCK_SIZE];
        b[0..2].copy_from_slice(&MAGIC.to_be_bytes());
        b[2] = 5;
        b[3] = (OF_BLOCK_SIZE / 256) as u8;
        b[6..8].copy_from_slice(&((OF_BLOCK + FIXED_END) as u16).to_be_bytes());
        b[0x0C] = self.flags;
        for (i, v) in self.ints.iter().enumerate() {
            b[0x10 + 4 * i..][..4].copy_from_slice(&v.to_be_bytes());
        }
        let mut top = OF_BLOCK_SIZE;
        for (i, s) in self.strings.iter().enumerate() {
            let bytes = s.as_bytes();
            if bytes.len() > 0xFFFF || top < FIXED_END + bytes.len() {
                return None;
            }
            top -= bytes.len();
            b[top..top + bytes.len()].copy_from_slice(bytes);
            let e = 0x34 + 4 * i;
            b[e..e + 2].copy_from_slice(&((OF_BLOCK + top) as u16).to_be_bytes());
            b[e + 2..e + 4].copy_from_slice(&(bytes.len() as u16).to_be_bytes());
        }
        b[8..10].copy_from_slice(&((OF_BLOCK + top) as u16).to_be_bytes());
        let c = checksum(&b);
        b[4..6].copy_from_slice(&c.to_be_bytes());
        Some(b)
    }

    /// Store the block in an NVRAM image. Returns false when it does not fit.
    pub fn write(&self, nvram: &mut [u8]) -> bool {
        match (
            self.to_block(),
            nvram.get_mut(OF_BLOCK..OF_BLOCK + OF_BLOCK_SIZE),
        ) {
            (Some(b), Some(dst)) => {
                dst.copy_from_slice(&b);
                true
            }
            _ => false,
        }
    }

    /// Read the block from an NVRAM image; `None` when the magic, checksum
    /// or a string reference is wrong (the firmware would start from its
    /// defaults).
    pub fn read(nvram: &[u8]) -> Option<OfConfig> {
        let b = nvram.get(OF_BLOCK..OF_BLOCK + OF_BLOCK_SIZE)?;
        let word = |o: usize| u16::from_be_bytes([b[o], b[o + 1]]);
        if word(0) != MAGIC || word(4) != checksum(b) {
            return None;
        }
        let mut c = OfConfig {
            flags: b[0x0C],
            ints: [0; 9],
            strings: Default::default(),
        };
        for (i, v) in c.ints.iter_mut().enumerate() {
            let o = 0x10 + 4 * i;
            *v = u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        }
        for (i, s) in c.strings.iter_mut().enumerate() {
            let e = 0x34 + 4 * i;
            let len = usize::from(word(e + 2));
            let at = usize::from(word(e)).checked_sub(OF_BLOCK)?;
            *s = String::from_utf8_lossy(b.get(at..at + len)?).into_owned();
        }
        Some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_block_is_byte_for_byte_what_the_firmware_writes() {
        // Rows of the block Open Firmware 2.0f1 wrote into a blank NVRAM
        // (offsets relative to 0x1800; everything else is zero).
        let rows: [(usize, [u8; 16]); 8] = [
            (
                0x000,
                [
                    0x12, 0x75, 0x05, 0x08, 0x78, 0xFB, 0x18, 0x5C, 0x1F, 0xE2, 0, 0, 0x20, 0, 0, 0,
                ],
            ),
            (
                0x010,
                [
                    0xFF, 0xFF, 0xFF, 0xFF, 0, 0x10, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x10, 0, 0,
                ],
            ),
            (
                0x020,
                [
                    0, 0, 0x40, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0x64, 0, 0, 0, 0x28,
                ],
            ),
            (
                0x030,
                [
                    0, 0, 0, 0, 0x1F, 0xF7, 0, 9, 0x1F, 0xF7, 0, 0, 0x1F, 0xEF, 0, 8,
                ],
            ),
            (
                0x040,
                [
                    0x1F, 0xEF, 0, 0, 0x1F, 0xEC, 0, 3, 0x1F, 0xE6, 0, 6, 0x1F, 0xE6, 0, 0,
                ],
            ),
            (
                0x050,
                [
                    0x1F, 0xE6, 0, 0, 0x1F, 0xE6, 0, 0, 0x1F, 0xE2, 0, 4, 0, 0, 0, 0,
                ],
            ),
            (0x7E0, *b"\0\0bootscreenkbdf"),
            (0x7F0, *b"d:diags/AAPL,ROM"),
        ];
        let mut want = vec![0u8; OF_BLOCK_SIZE];
        for (at, row) in rows {
            want[at..at + 16].copy_from_slice(&row);
        }
        let got = OfConfig::default().to_block().expect("fits");
        assert_eq!(got, want);
        assert_eq!(checksum(&got), 0x78FB);
    }

    #[test]
    fn variables_round_trip_through_an_nvram_image() {
        let mut c = OfConfig::default();
        assert!(c.set("output-device", "ttya"));
        assert!(c.set("input-device", "ttya"));
        assert!(c.set("auto-boot?", "false"));
        assert!(c.set("load-base", "8000"));
        assert!(c.set("real-base", "-1"));
        assert!(c.set("nvramrc", "dev /packages\n"));
        assert!(!c.set("no-such-variable", "1"));
        assert!(!c.set("auto-boot?", "maybe"));
        assert!(!c.set("load-base", "xyz"));
        let mut nv = vec![0u8; 8192];
        assert!(c.write(&mut nv));
        // The checksum the firmware computed for the same three setenv calls
        // differs only through nvramrc/load-base; check ours is consistent.
        let back = OfConfig::read(&nv).expect("valid block");
        assert_eq!(back, c);
        assert_eq!(back.get("output-device").as_deref(), Some("ttya"));
        assert_eq!(back.get("auto-boot?").as_deref(), Some("false"));
        assert_eq!(back.get("load-base").as_deref(), Some("8000"));
        assert_eq!(back.get("real-base").as_deref(), Some("-1"));
        assert_eq!(back.get("unknown"), None);
    }

    #[test]
    fn the_block_the_firmware_wrote_after_setenv_checks_out() {
        // After `setenv output-device ttya`, `setenv input-device ttya` and
        // `setenv auto-boot? false` the ROM stored checksum 0xF5BB.
        let mut c = OfConfig::default();
        c.set("output-device", "ttya");
        c.set("input-device", "ttya");
        c.set("auto-boot?", "false");
        // The firmware allocates a changed string anew below the others,
        // so its bytes are laid out differently from a fresh block; the
        // checksum rule is what must agree. Rebuild its exact image.
        let mut b = c.to_block().unwrap();
        b[0x34..0x5C].copy_from_slice(&[
            0x1F, 0xF7, 0, 9, 0x1F, 0xF7, 0, 0, 0x1F, 0xEF, 0, 8, 0x1F, 0xEF, 0, 0, 0x1F, 0xE3, 0,
            4, 0x1F, 0xEB, 0, 4, 0x1F, 0xEB, 0, 0, 0x1F, 0xEB, 0, 0, 0x1F, 0xEB, 0, 0, 0x1F, 0xE7,
            0, 4,
        ]);
        b[0x7E0..].copy_from_slice(b"\0\0\0ttyabootttyafd:diags/AAPL,ROM");
        b[8..10].copy_from_slice(&[0x1F, 0xE3]);
        assert_eq!(checksum(&b), 0xF5BB);
        let mut nv = vec![0u8; 8192];
        b[4..6].copy_from_slice(&[0xF5, 0xBB]);
        nv[OF_BLOCK..].copy_from_slice(&b);
        assert_eq!(OfConfig::read(&nv), Some(c));
    }

    #[test]
    fn a_blank_or_damaged_block_is_rejected() {
        let mut nv = vec![0u8; 8192];
        assert_eq!(OfConfig::read(&nv), None);
        assert!(OfConfig::default().write(&mut nv));
        assert!(OfConfig::read(&nv).is_some());
        nv[OF_BLOCK + 0x20] ^= 1;
        assert_eq!(OfConfig::read(&nv), None, "the checksum no longer matches");
        let mut big = OfConfig::default();
        big.strings[8] = "x".repeat(0x800);
        assert_eq!(big.to_block(), None, "nvramrc does not fit");
    }
}
