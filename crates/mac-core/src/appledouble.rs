//! AppleDouble (and AppleSingle): how Mac files keep their resource fork
//! and Finder info on file systems with one fork. A file `name` keeps its
//! data fork; `._name` holds the rest:
//!
//! ```text
//! 0   magic $00051607 (AppleSingle: $00051600)   4   version $00020000
//! 8   16 filler bytes                            24  entry count (u16)
//! 26  entries: ID, offset, length (u32 each)
//! ```
//!
//! Entries read and written: 2 resource fork, 3 real name (read), 8 file
//! dates (creation, modification, backup, access: signed seconds from
//! 2000-01-01, `$80000000` unknown), 9 Finder info (`FInfo` then `FXInfo`;
//! macOS may append extended attributes after the 32 bytes, ignored), 10
//! Macintosh file info (bit 0: locked). AppleSingle's entry 1 (the data
//! fork) is read too.

use crate::macfile::MacFile;

const DOUBLE: u32 = 0x0005_1607;
const SINGLE: u32 = 0x0005_1600;
/// Seconds from 1904-01-01 (Mac time) to 2000-01-01.
const MAC_TO_2000: u32 = 3_029_529_600;
const UNKNOWN: u32 = 0x8000_0000;

/// The `._name` companion of a host file `name`.
pub fn header_name(name: &str) -> String {
    format!("._{name}")
}

fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn to_2000(t: u32) -> u32 {
    if t == 0 {
        UNKNOWN
    } else {
        t.wrapping_sub(MAC_TO_2000)
    }
}

fn from_2000(t: u32) -> u32 {
    if t == UNKNOWN {
        0
    } else {
        t.wrapping_add(MAC_TO_2000)
    }
}

/// Is `bytes` an AppleDouble header (or an AppleSingle file)?
pub fn is_apple_double(bytes: &[u8]) -> bool {
    matches!(be32(bytes, 0), Some(DOUBLE | SINGLE)) && be32(bytes, 4) == Some(0x0002_0000)
}

/// The `._name` file for `f`: Finder info, dates, file info and the
/// resource fork (the data fork goes in `name` itself).
pub fn encode_header(f: &MacFile) -> Vec<u8> {
    let mut fi = f.finder_info.to_vec();
    fi.extend_from_slice(&f.ext_info);
    let mut dates = Vec::new();
    for t in [f.created, f.modified, f.backup, f.modified] {
        dates.extend_from_slice(&to_2000(t).to_be_bytes());
    }
    let info = u32::from(f.locked).to_be_bytes().to_vec();
    let entries: [(u32, &[u8]); 4] = [(9, &fi), (8, &dates), (10, &info), (2, &f.rsrc)];
    let mut out = Vec::new();
    out.extend_from_slice(&DOUBLE.to_be_bytes());
    out.extend_from_slice(&0x0002_0000u32.to_be_bytes());
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    let mut at = 26 + 12 * entries.len();
    for (id, body) in &entries {
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        at += body.len();
    }
    for (_, body) in &entries {
        out.extend_from_slice(body);
    }
    out
}

/// Put together a file from its AppleDouble header and its data fork (for
/// AppleSingle, `data` is ignored when the file has its own). `name` is
/// used unless the header carries the real name.
pub fn decode(header: &[u8], data: Vec<u8>, name: &[u8]) -> Result<MacFile, String> {
    if !is_apple_double(header) {
        return Err("not an AppleDouble file".into());
    }
    let count = usize::from(u16::from_be_bytes([header[24], header[25]]));
    let mut f = MacFile {
        name: name.to_vec(),
        data,
        ..MacFile::default()
    };
    for i in 0..count {
        let e = 26 + 12 * i;
        let (Some(id), Some(off), Some(len)) =
            (be32(header, e), be32(header, e + 4), be32(header, e + 8))
        else {
            return Err("the AppleDouble entry table is cut short".into());
        };
        let body = header
            .get(off as usize..off as usize + len as usize)
            .ok_or("an AppleDouble entry lies past the end")?;
        match id {
            1 => f.data = body.to_vec(),
            2 => f.rsrc = body.to_vec(),
            3 if !body.is_empty() => f.name = body.to_vec(),
            8 if body.len() >= 12 => {
                f.created = from_2000(be32(body, 0).unwrap_or(UNKNOWN));
                f.modified = from_2000(be32(body, 4).unwrap_or(UNKNOWN));
                f.backup = from_2000(be32(body, 8).unwrap_or(UNKNOWN));
            }
            9 if body.len() >= 16 => {
                f.finder_info.copy_from_slice(&body[..16]);
                if body.len() >= 32 {
                    f.ext_info.copy_from_slice(&body[16..32]);
                }
            }
            10 if body.len() >= 4 => f.locked = be32(body, 0).unwrap_or(0) & 1 != 0,
            _ => {}
        }
    }
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_round_trips_through_its_header_and_data() {
        let mut f = MacFile::new(b"R\x8Esum\x8E", *b"ttro", *b"ttxt");
        f.set_flags(0x0100 | 0x4000);
        f.set_location((12, 34));
        f.ext_info = [3; 16];
        f.created = 3_100_000_000;
        f.modified = 3_200_000_000;
        f.backup = 0;
        f.locked = true;
        f.data = b"the data fork".to_vec();
        f.rsrc = (0..500u32).map(|i| i as u8).collect();
        let header = encode_header(&f);
        assert!(is_apple_double(&header));
        assert_eq!(&header[0..4], &[0, 5, 0x16, 7]);
        let back = decode(&header, f.data.clone(), &f.name).unwrap();
        assert_eq!(back, f);
        assert_eq!(header_name("Read Me"), "._Read Me");
    }

    #[test]
    fn macos_headers_with_extended_attributes_and_apple_single_are_read() {
        // A macOS-style header: Finder info entry of 3810 bytes (32 + xattrs).
        let mut h = Vec::new();
        h.extend_from_slice(&DOUBLE.to_be_bytes());
        h.extend_from_slice(&0x0002_0000u32.to_be_bytes());
        h.extend_from_slice(b"Mac OS X        ");
        h.extend_from_slice(&2u16.to_be_bytes());
        let fi_at = 26 + 24;
        for (id, off, len) in [(9u32, fi_at, 3810u32), (2, fi_at + 3810, 3)] {
            h.extend_from_slice(&id.to_be_bytes());
            h.extend_from_slice(&(off as u32).to_be_bytes());
            h.extend_from_slice(&len.to_be_bytes());
        }
        let mut fi = vec![0u8; 3810];
        fi[0..8].copy_from_slice(b"APPLMOOF");
        h.extend_from_slice(&fi);
        h.extend_from_slice(b"RES");
        let f = decode(&h, b"d".to_vec(), b"x").unwrap();
        assert_eq!((f.file_type(), f.creator()), (*b"APPL", *b"MOOF"));
        assert_eq!(
            (f.data.as_slice(), f.rsrc.as_slice()),
            (&b"d"[..], &b"RES"[..])
        );
        assert_eq!(f.created, 0, "no dates entry");
        // AppleSingle: the data fork and the name inside.
        let mut s = Vec::new();
        s.extend_from_slice(&SINGLE.to_be_bytes());
        s.extend_from_slice(&0x0002_0000u32.to_be_bytes());
        s.extend_from_slice(&[0; 16]);
        s.extend_from_slice(&2u16.to_be_bytes());
        for (id, off, len) in [(1u32, 50u32, 4u32), (3, 54, 4)] {
            s.extend_from_slice(&id.to_be_bytes());
            s.extend_from_slice(&off.to_be_bytes());
            s.extend_from_slice(&len.to_be_bytes());
        }
        s.extend_from_slice(b"DATAName");
        let f = decode(&s, Vec::new(), b"ignored").unwrap();
        assert_eq!(
            (f.data.as_slice(), f.name.as_slice()),
            (&b"DATA"[..], &b"Name"[..])
        );
        assert!(decode(b"not one", Vec::new(), b"n").is_err());
    }
}
