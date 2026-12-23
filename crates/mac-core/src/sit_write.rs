//! Classic StuffIt archives written: the format StuffIt 1.5 introduced and
//! every StuffIt and StuffIt Expander since reads, on a 68000 under System 6
//! as on Mac OS 9.
//!
//! ```text
//! archive header (22 bytes): "SIT!", entries at the top (u16), archive
//!     length (u32), "rLau", version 1, then zeros
//! entry header (112 bytes): resource and data methods, name (length byte
//!     and up to 31 Mac Roman bytes), type +66, creator +70, Finder flags
//!     +74, created +76, modified +80, fork lengths +84 (rsrc) +88 (data),
//!     compressed lengths +92 +96, fork CRC-16s +100 +102, header CRC-16
//!     +110 (of bytes 0-109)
//! then the resource fork and the data fork, compressed
//! ```
//!
//! A folder is a start entry (both methods `$20`) with the folder's name,
//! Finder flags and dates, its contents, and an end entry (`$21`). Forks are
//! compressed with method 2, the 14-bit LZW of Unix `compress` (block mode,
//! codes low bit first from 9 bits, the width growing as the table fills,
//! never cleared), or stored (method 0) when that is not smaller or when
//! [`Method::Stored`] is asked for. CRCs are CRC-16/ARC of the uncompressed
//! fork. Names are cut to 31 bytes; an archive keeps type, creator, Finder
//! flags and the two dates (not icon positions, lock or backup date).
//!
//! [`write`] reads every archive it makes back through
//! [`crate::stuffit::read`] and compares it with what went in before
//! returning it.

use crate::macfile::MacFile;
use crate::stuffit::{crc16_arc, Item};

/// How forks are packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Method 0: as they are.
    Stored,
    /// Method 2: LZW, or stored where that is smaller.
    Lzw,
}

/// What goes into an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    File(MacFile),
    /// A folder (its name, Finder flags and dates in the `MacFile`) and its
    /// contents.
    Folder(MacFile, Vec<Entry>),
}

const MAX_CODES: u32 = 1 << 14;

/// Bits written low bit first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, width: u32) {
        self.acc |= u64::from(v) << self.n;
        self.n += width;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// LZW as StuffIt's method 2 (and `compress -b14`) reads it. The code
/// width follows the reader: it grows by one bit when, after a code other
/// than the first, the reader's table reaches a power of two.
pub fn lzw(data: &[u8]) -> Vec<u8> {
    let Some((&first, rest)) = data.split_first() else {
        return Vec::new();
    };
    let mut dict: std::collections::HashMap<(u32, u8), u32> = std::collections::HashMap::new();
    let mut next = 257u32;
    // The reader's table size and code width.
    let mut seen = 257u32;
    let mut width = 9u32;
    let mut emitted = 0usize;
    let mut bits = Bits::default();
    let mut emit = |bits: &mut Bits, code: u32| {
        bits.put(code, width);
        if emitted >= 1 && seen < MAX_CODES {
            seen += 1;
            if seen < MAX_CODES && seen.is_power_of_two() {
                width += 1;
            }
        }
        emitted += 1;
    };
    let mut cur = u32::from(first);
    for &c in rest {
        if let Some(&code) = dict.get(&(cur, c)) {
            cur = code;
            continue;
        }
        emit(&mut bits, cur);
        if next < MAX_CODES {
            dict.insert((cur, c), next);
            next += 1;
        }
        cur = u32::from(c);
    }
    emit(&mut bits, cur);
    bits.finish()
}

/// A fork packed: (method, bytes).
fn pack(fork: &[u8], method: Method) -> (u8, Vec<u8>) {
    if method == Method::Lzw && !fork.is_empty() {
        let z = lzw(fork);
        if z.len() < fork.len() {
            return (2, z);
        }
    }
    (0, fork.to_vec())
}

fn name31(n: &[u8]) -> &[u8] {
    &n[..n.len().min(31)]
}

fn header(
    methods: (u8, u8),
    f: &MacFile,
    lens: (usize, usize),
    packed: (usize, usize),
    crcs: (u16, u16),
) -> [u8; 112] {
    let mut h = [0u8; 112];
    h[0] = methods.0;
    h[1] = methods.1;
    let name = name31(&f.name);
    h[2] = name.len() as u8;
    h[3..3 + name.len()].copy_from_slice(name);
    h[66..70].copy_from_slice(&f.file_type());
    h[70..74].copy_from_slice(&f.creator());
    h[74..76].copy_from_slice(&f.flags().to_be_bytes());
    h[76..80].copy_from_slice(&f.created.to_be_bytes());
    h[80..84].copy_from_slice(&f.modified.to_be_bytes());
    h[84..88].copy_from_slice(&(lens.0 as u32).to_be_bytes());
    h[88..92].copy_from_slice(&(lens.1 as u32).to_be_bytes());
    h[92..96].copy_from_slice(&(packed.0 as u32).to_be_bytes());
    h[96..100].copy_from_slice(&(packed.1 as u32).to_be_bytes());
    h[100..102].copy_from_slice(&crcs.0.to_be_bytes());
    h[102..104].copy_from_slice(&crcs.1.to_be_bytes());
    let crc = crc16_arc(&h[..110]);
    h[110..112].copy_from_slice(&crc.to_be_bytes());
    h
}

fn put(entries: &[Entry], method: Method, out: &mut Vec<u8>) -> Result<(), String> {
    for e in entries {
        match e {
            Entry::File(f) => {
                if f.data.len() > u32::MAX as usize || f.rsrc.len() > u32::MAX as usize {
                    return Err(format!(
                        "\"{}\" is too big for a StuffIt archive",
                        f.name_text()
                    ));
                }
                let (rm, r) = pack(&f.rsrc, method);
                let (dm, d) = pack(&f.data, method);
                out.extend_from_slice(&header(
                    (rm, dm),
                    f,
                    (f.rsrc.len(), f.data.len()),
                    (r.len(), d.len()),
                    (crc16_arc(&f.rsrc), crc16_arc(&f.data)),
                ));
                out.extend_from_slice(&r);
                out.extend_from_slice(&d);
            }
            Entry::Folder(f, children) => {
                out.extend_from_slice(&header((0x20, 0x20), f, (0, 0), (0, 0), (0, 0)));
                put(children, method, out)?;
                out.extend_from_slice(&header((0x21, 0x21), f, (0, 0), (0, 0), (0, 0)));
            }
        }
    }
    Ok(())
}

/// What reading the archive back must give: the entries in archive order,
/// with what the format keeps.
fn expected(entries: &[Entry], folders: &mut Vec<Vec<u8>>, out: &mut Vec<Item>) {
    for e in entries {
        let (f, dir) = match e {
            Entry::File(f) => (f, false),
            Entry::Folder(f, _) => (f, true),
        };
        let mut kept = MacFile::new(name31(&f.name), f.file_type(), f.creator());
        if dir {
            kept.set_type([0; 4]);
            kept.set_creator([0; 4]);
        }
        kept.set_flags(f.flags());
        kept.created = f.created;
        kept.modified = f.modified;
        if !dir {
            kept.data = f.data.clone();
            kept.rsrc = f.rsrc.clone();
        }
        out.push(Item {
            folders: folders.clone(),
            dir,
            file: kept,
        });
        if let Entry::Folder(f, children) = e {
            folders.push(name31(&f.name).to_vec());
            expected(children, folders, out);
            folders.pop();
        }
    }
}

/// A classic StuffIt archive of `entries`, read back and checked.
pub fn write(entries: &[Entry], method: Method) -> Result<Vec<u8>, String> {
    let mut out = vec![0u8; 22];
    put(entries, method, &mut out)?;
    let total = u32::try_from(out.len()).map_err(|_| "the archive would pass 4 GB".to_string())?;
    out[0..4].copy_from_slice(b"SIT!");
    out[4..6].copy_from_slice(&(entries.len().min(0xFFFF) as u16).to_be_bytes());
    out[6..10].copy_from_slice(&total.to_be_bytes());
    out[10..14].copy_from_slice(b"rLau");
    out[14] = 1;
    // Read it back: every item, name, code, flag, date and fork as written.
    let back = crate::stuffit::read(&out)
        .map_err(|e| format!("the archive written doesn't read back: {e}"))?;
    let mut want = Vec::new();
    expected(entries, &mut Vec::new(), &mut want);
    if back != want {
        let at = back
            .iter()
            .zip(&want)
            .position(|(a, b)| a != b)
            .unwrap_or(back.len().min(want.len()));
        return Err(format!(
            "the archive written doesn't read back the same (item {at} of {})",
            want.len()
        ));
    }
    Ok(out)
}

/// An archive as a Mac file named `name`: type `SIT!`, creator `SIT!`.
pub fn as_file(sit: Vec<u8>, name: &[u8]) -> MacFile {
    let mut f = MacFile::new(name, *b"SIT!", *b"SIT!");
    f.data = sit;
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &[u8], data: Vec<u8>, rsrc: Vec<u8>) -> MacFile {
        let mut f = MacFile::new(name, *b"APPL", *b"GAME");
        f.set_flags(0x2100);
        f.created = 3_000_000_000;
        f.modified = 3_000_000_100;
        f.data = data;
        f.rsrc = rsrc;
        f
    }

    /// Text-like data compresses; the decoder gives it back.
    #[test]
    fn lzw_round_trips_through_the_reader_s_decoder() {
        for data in [
            b"TOBEORNOTTOBEORTOBEORNOT".repeat(200),
            (0..300_000u32)
                .map(|i| ((i * 7) % 13) as u8)
                .collect::<Vec<u8>>(),
            vec![0x55; 70_000],
            b"a".to_vec(),
            (0..=255u8).collect(),
        ] {
            let z = lzw(&data);
            assert_eq!(crate::stuffit::decode_lzw(&z, data.len()).unwrap(), data);
        }
        // Past the 14-bit table (16384 codes) it keeps going unchanged.
        let noisy: Vec<u8> = (0..400_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        assert_eq!(
            crate::stuffit::decode_lzw(&lzw(&noisy), noisy.len()).unwrap(),
            noisy
        );
    }

    #[test]
    fn nested_folders_both_methods_read_back() {
        let big = b"Cap'n Magneto ".repeat(4000);
        let inner = MacFile {
            name: b"Inner \xA5 Folder".to_vec(),
            ..MacFile::default()
        };
        let mut top = MacFile {
            name: b"Caf\x8E\xAA".to_vec(),
            ..MacFile::default()
        };
        top.set_flags(0x0400);
        top.created = 5;
        let entries = vec![
            Entry::Folder(
                top,
                vec![
                    Entry::File(file(
                        b"R\x8Esum\x8E",
                        big.clone(),
                        (0..500u32).map(|i| i as u8).collect(),
                    )),
                    Entry::Folder(inner, vec![Entry::File(file(b"Empty", vec![], vec![]))]),
                ],
            ),
            Entry::File(file(b"Top", b"x".to_vec(), vec![])),
        ];
        for m in [Method::Stored, Method::Lzw] {
            let sit = write(&entries, m).unwrap();
            assert!(crate::stuffit::is_stuffit(&sit));
            let items = crate::stuffit::read(&sit).unwrap();
            assert_eq!(items.len(), 5);
            assert_eq!(items[1].folders, [b"Caf\x8E\xAA".to_vec()]);
            assert_eq!(items[1].file.data, big);
            assert_eq!(items[3].folders.len(), 2);
            assert!(items[0].dir && items[0].file.flags() == 0x0400 && items[0].file.created == 5);
            let methods = (sit[22], sit[23]);
            match m {
                Method::Stored => assert_eq!(methods, (0x20, 0x20)),
                Method::Lzw => {
                    assert!(sit.len() < big.len() / 3, "{} bytes", sit.len());
                }
            }
        }
    }

    #[test]
    fn headers_carry_their_checksums() {
        let sit = write(
            &[Entry::File(file(b"A", b"data".to_vec(), b"res".to_vec()))],
            Method::Stored,
        )
        .unwrap();
        let h = &sit[22..134];
        assert_eq!(u16::from_be_bytes([h[110], h[111]]), crc16_arc(&h[..110]));
        assert_eq!(u16::from_be_bytes([h[100], h[101]]), crc16_arc(b"res"));
        assert_eq!(u16::from_be_bytes([h[102], h[103]]), crc16_arc(b"data"));
        assert_eq!(&sit[0..4], b"SIT!");
        assert_eq!(&sit[10..14], b"rLau");
        assert_eq!(
            u32::from_be_bytes(sit[6..10].try_into().unwrap()) as usize,
            sit.len()
        );
        // A name over 31 bytes is cut.
        let long = write(
            &[Entry::File(file(&[b'n'; 40], vec![], vec![]))],
            Method::Lzw,
        )
        .unwrap();
        assert_eq!(long[24], 31);
    }
}
