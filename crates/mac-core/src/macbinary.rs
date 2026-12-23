//! MacBinary I, II and III: a 128-byte header followed by the data fork and
//! the resource fork (each padded to a multiple of 128 bytes), which is how
//! Mac files (`.bin`) travel through hosts that only know one fork.
//!
//! Header layout (offsets): 0 version byte (0), 1 name length (1-63), 2-64
//! name, 65-68 file type, 69-72 creator, 73 Finder flags (high byte), 74 zero,
//! 75-82 position, folder, protect flag (82 zero), 83-86 data fork length,
//! 87-90 resource fork length, 91-94 creation date, 95-98 modification date,
//! 99-100 comment length, 101 Finder flags (low byte, MacBinary II), 102-105
//! `mBIN` (III), 116-119 unpacked length, 120-121 secondary header length,
//! 122 writing version, 123 minimum version, 124-125 CRC-16 of bytes 0-123.
//!
//! MacBinary II and III are recognised by that CRC; MacBinary I has none, so
//! it is accepted only when the reserved bytes are zero and the file is not
//! longer than the forks need.

/// A decoded MacBinary file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacBinary {
    /// The Mac file name as bytes (MacRoman).
    pub name: Vec<u8>,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    /// Finder flags.
    pub flags: u16,
    /// Mac dates (seconds since 1904).
    pub created: u32,
    pub modified: u32,
    pub data: Vec<u8>,
    pub rsrc: Vec<u8>,
    /// 1, 2 or 3 (as decoded; [`encode`] writes III for 3, else II).
    pub version: u8,
    /// The icon's position (vertical, horizontal) and its folder.
    pub location: (i16, i16),
    pub folder: u16,
    /// The protected (locked) flag.
    pub locked: bool,
}

impl MacBinary {
    /// As a [`crate::macfile::MacFile`].
    pub fn to_file(&self) -> crate::macfile::MacFile {
        let mut f = crate::macfile::MacFile::new(&self.name, self.file_type, self.creator);
        f.set_flags(self.flags);
        f.set_location(self.location);
        f.finder_info[14..16].copy_from_slice(&self.folder.to_be_bytes());
        f.created = self.created;
        f.modified = self.modified;
        f.locked = self.locked;
        f.data = self.data.clone();
        f.rsrc = self.rsrc.clone();
        f
    }

    /// From a [`crate::macfile::MacFile`], to be written as MacBinary
    /// `version` (2 or 3). Names longer than 63 bytes are cut.
    pub fn from_file(f: &crate::macfile::MacFile, version: u8) -> MacBinary {
        MacBinary {
            name: f.name[..f.name.len().min(63)].to_vec(),
            file_type: f.file_type(),
            creator: f.creator(),
            flags: f.flags(),
            created: f.created,
            modified: f.modified,
            data: f.data.clone(),
            rsrc: f.rsrc.clone(),
            version,
            location: f.location(),
            folder: u16::from_be_bytes([f.finder_info[14], f.finder_info[15]]),
            locked: f.locked,
        }
    }
}

/// CRC-16/XMODEM (polynomial $1021, initial value 0), as MacBinary uses.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn pad128(n: usize) -> usize {
    n.next_multiple_of(128)
}

/// Decode `bytes` as a MacBinary file, or `None` when it is not one.
/// `allow_v1` also accepts the CRC-less MacBinary I.
pub fn decode(bytes: &[u8], allow_v1: bool) -> Option<MacBinary> {
    if bytes.len() < 128 || bytes[0] != 0 || bytes[74] != 0 || bytes[82] != 0 {
        return None;
    }
    let nl = usize::from(bytes[1]);
    if !(1..=63).contains(&nl) {
        return None;
    }
    let (dlen, rlen) = (be32(bytes, 83) as usize, be32(bytes, 87) as usize);
    let crc_ok = u16::from_be_bytes([bytes[124], bytes[125]]) == crc16(&bytes[..124]);
    let version = if crc_ok && &bytes[102..106] == b"mBIN" {
        3
    } else if crc_ok {
        2
    } else if allow_v1
        && bytes[99..126].iter().all(|&b| b == 0)
        // MacBinary I has no CRC to vouch for its header: forks of 8 MB or
        // more mean it is some other file. A checked header may give any
        // size (Disk Copy images of whole CDs run to hundreds of MB); the
        // file must still hold them, below.
        && dlen < 0x80_0000
        && rlen < 0x80_0000
    {
        1
    } else {
        return None;
    };
    // A secondary header (MacBinary II/III) sits between the header and the data.
    let secondary = if version >= 2 {
        usize::from(u16::from_be_bytes([bytes[120], bytes[121]]))
    } else {
        0
    };
    let start = 128 + pad128(secondary);
    let rstart = start + pad128(dlen);
    let end = rstart + rlen;
    if bytes.len() < end || (version == 1 && bytes.len() - end >= 128) {
        return None;
    }
    let flags = u16::from(bytes[73]) << 8
        | if version >= 2 {
            u16::from(bytes[101])
        } else {
            0
        };
    Some(MacBinary {
        name: bytes[2..2 + nl].to_vec(),
        file_type: bytes[65..69].try_into().ok()?,
        creator: bytes[69..73].try_into().ok()?,
        flags,
        created: be32(bytes, 91),
        modified: be32(bytes, 95),
        data: bytes[start..start + dlen].to_vec(),
        rsrc: bytes[rstart..end].to_vec(),
        version,
        location: (
            i16::from_be_bytes([bytes[75], bytes[76]]),
            i16::from_be_bytes([bytes[77], bytes[78]]),
        ),
        folder: u16::from_be_bytes([bytes[79], bytes[80]]),
        locked: bytes[81] & 1 != 0,
    })
}

/// Encode as MacBinary III when `m.version` is 3 (the `mBIN` signature,
/// writing version 130), else MacBinary II.
pub fn encode(m: &MacBinary) -> Vec<u8> {
    let mut h = vec![0u8; 128];
    let name = &m.name[..m.name.len().min(63)];
    h[1] = name.len() as u8;
    h[2..2 + name.len()].copy_from_slice(name);
    h[65..69].copy_from_slice(&m.file_type);
    h[69..73].copy_from_slice(&m.creator);
    h[73] = (m.flags >> 8) as u8;
    h[75..77].copy_from_slice(&m.location.0.to_be_bytes());
    h[77..79].copy_from_slice(&m.location.1.to_be_bytes());
    h[79..81].copy_from_slice(&m.folder.to_be_bytes());
    h[81] = u8::from(m.locked);
    h[83..87].copy_from_slice(&(m.data.len() as u32).to_be_bytes());
    h[87..91].copy_from_slice(&(m.rsrc.len() as u32).to_be_bytes());
    h[91..95].copy_from_slice(&m.created.to_be_bytes());
    h[95..99].copy_from_slice(&m.modified.to_be_bytes());
    h[101] = m.flags as u8;
    if m.version == 3 {
        h[102..106].copy_from_slice(b"mBIN");
        h[106] = 0; // script: Roman
        h[107] = 0;
        h[122] = 130;
    } else {
        h[122] = 129;
    }
    h[123] = 129;
    let crc = crc16(&h[..124]);
    h[124..126].copy_from_slice(&crc.to_be_bytes());
    let mut out = h;
    out.extend_from_slice(&m.data);
    out.resize(128 + pad128(m.data.len()), 0);
    out.extend_from_slice(&m.rsrc);
    out.resize(128 + pad128(m.data.len()) + pad128(m.rsrc.len()), 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checked_header_may_carry_a_data_fork_of_8_mb_or_more() {
        // A Disk Copy image of a CD in MacBinary II: 24 MB of data.
        let big = MacBinary {
            data: vec![0x5A; 24 << 20],
            ..sample()
        };
        let bytes = encode(&big);
        let back = decode(&bytes, true).expect("a large MacBinary II file");
        assert_eq!(
            (back.data.len(), back.rsrc, back.version),
            (24 << 20, big.rsrc, 2)
        );
        // Cut short, it is refused.
        assert!(decode(&bytes[..bytes.len() - 1000], true).is_none());
        // Without a CRC (MacBinary I) such a size is not believed.
        let mut v1 = bytes.clone();
        v1[99..128].fill(0);
        assert!(decode(&v1, true).is_none());
    }

    fn sample() -> MacBinary {
        MacBinary {
            name: b"System Folder.smi".to_vec(),
            file_type: *b"dImg",
            creator: *b"ddsk",
            flags: 0x2101,
            created: 3_000_000_000,
            modified: 3_100_000_000,
            data: (0..1000u32).map(|i| (i * 3) as u8).collect(),
            rsrc: (0..300u32).map(|i| (i * 5 + 1) as u8).collect(),
            version: 2,
            location: (40, -12),
            folder: 0,
            locked: true,
        }
    }

    #[test]
    fn crc_matches_the_xmodem_check_value() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
    }

    #[test]
    fn a_macbinary_ii_file_decodes_with_both_forks_type_creator_and_dates() {
        let m = sample();
        let bytes = encode(&m);
        assert_eq!(bytes.len() % 128, 0);
        let d = decode(&bytes, false).expect("MacBinary II");
        assert_eq!(d, m);
        assert_eq!(&d.file_type, b"dImg");
        assert_eq!(&d.creator, b"ddsk");
        assert_eq!(d.rsrc.len(), 300);
    }

    #[test]
    fn macbinary_iii_and_a_secondary_header_are_handled() {
        let m = sample();
        let mut b = encode(&m);
        // Mark it MacBinary III and give it a 200-byte secondary header.
        b[102..106].copy_from_slice(b"mBIN");
        b[120..122].copy_from_slice(&200u16.to_be_bytes());
        let crc = crc16(&b[..124]);
        b[124..126].copy_from_slice(&crc.to_be_bytes());
        let mut with = b[..128].to_vec();
        with.extend_from_slice(&vec![0xEE; 256]); // padded secondary header
        with.extend_from_slice(&b[128..]);
        let d = decode(&with, false).expect("MacBinary III");
        assert_eq!(d.version, 3);
        assert_eq!((d.data, d.rsrc), (m.data, m.rsrc));
    }

    #[test]
    fn macbinary_i_needs_permission_and_clean_reserved_bytes() {
        let mut m = sample();
        m.flags &= 0xFF00;
        let mut b = encode(&m);
        // Strip the II extras: no CRC, no version bytes.
        b[101] = 0;
        b[122] = 0;
        b[123] = 0;
        b[124] = 0;
        b[125] = 0;
        assert!(decode(&b, false).is_none(), "no CRC, not allowed");
        let d = decode(&b, true).expect("MacBinary I");
        assert_eq!((d.version, d.data, d.rsrc), (1, m.data, m.rsrc));
        // Trailing junk beyond the padding is not MacBinary I.
        b.extend_from_slice(&[1; 200]);
        assert!(decode(&b, true).is_none());
    }

    #[test]
    fn ordinary_files_and_damaged_headers_are_not_macbinary() {
        assert!(decode(b"just some text", true).is_none());
        assert!(decode(&vec![0u8; 4096], true).is_none(), "zero name length");
        let mut b = encode(&sample());
        b[70] ^= 1; // damage the creator: the CRC no longer matches
        assert!(decode(&b, false).is_none());
        let mut short = encode(&sample());
        short.truncate(300);
        assert!(decode(&short, false).is_none(), "forks cut off");
    }

    #[test]
    fn macbinary_iii_is_written_and_a_mac_file_round_trips() {
        let mut f = crate::macfile::MacFile::new(b"Caf\x8E\xAA", *b"APPL", *b"GAME");
        f.set_flags(0x2100);
        f.set_location((7, 9));
        f.created = 10;
        f.modified = 20;
        f.locked = true;
        f.data = b"data".to_vec();
        f.rsrc = b"rsrc".to_vec();
        for version in [2, 3] {
            let b = encode(&MacBinary::from_file(&f, version));
            assert_eq!(&b[102..106] == b"mBIN", version == 3);
            let d = decode(&b, false).unwrap();
            assert_eq!(d.version, version);
            assert_eq!(d.to_file(), f);
        }
    }
}
