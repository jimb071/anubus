//! Disk Copy 6 images (NDIF, "New Disk Image Format"), read-only, and disk
//! images that travel wrapped (MacBinary, BinHex, an AppleDouble pair).
//!
//! An NDIF image keeps its sectors in the data fork, in chunks, and the
//! map of them in the resource fork: resource `'bcem'` 128. So it can only
//! be read where the resource fork came along: in a MacBinary (`.bin`) or
//! BinHex (`.hqx`) file, or as a data file with its AppleDouble `._` file
//! beside it (which is how a Mac file lands on a non-Mac disk, and how the
//! disk manager writes one out of a `.sit`).
//!
//! The `'bcem'` resource (layout as Matt Jacobson's `ndif2raw` reads it;
//! big-endian):
//!
//! | offset | size | field |
//! |---|---|---|
//! | 0 | 2 | version (10, 11 or 12) |
//! | 2 | 2 | file system ID |
//! | 4 | 64 | name (Pascal string) |
//! | 68 | 4 | image size in 512-byte blocks |
//! | 72 | 4 | largest chunk, in blocks |
//! | 76 | 4 | base offset of compressed chunks in the data fork |
//! | 80 | 4 | CRC-32 of the image (0 when none) |
//! | 84 | 40 | segment, reserved |
//! | 124 | 4 | chunk count |
//! | 128 | 12 each | chunks: first block (24 bits), type (8 bits), data-fork offset (32), stored length (32) |
//!
//! A chunk covers the blocks from its first block to the next chunk's.
//! Types: 0 zeros (nothing stored), 2 raw, `$83` ADC (Apple Data
//! Compression, below), `$80` KenCode (Apple's own coder, undocumented:
//! recognised, not decoded), `$FF` the end.
//!
//! ADC, a byte-oriented LZ77: a command byte `c` is
//! - `1xxxxxxx`: `(c & $7F) + 1` literal bytes follow;
//! - `01xxxxxx oooooooo oooooooo`: copy `(c & $3F) + 4` bytes from
//!   `offset + 1` back;
//! - `00llllo o oooooooo`: copy `((c >> 2) & $F) + 3` bytes from
//!   `((c & 3) << 8 | next) + 1` back.
//!
//! Copies run byte by byte, so they may overlap what they write.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::hfs_read::Disk;
use crate::macfile::MacFile;

/// NDIF chunk types.
pub const CHUNK_ZERO: u8 = 0;
pub const CHUNK_RAW: u8 = 2;
pub const CHUNK_KENCODE: u8 = 0x80;
pub const CHUNK_ADC: u8 = 0x83;
pub const CHUNK_END: u8 = 0xFF;

const BLOCK: usize = 512;

/// A resource's data from a resource fork, by type and ID.
pub fn find_resource(fork: &[u8], kind: &[u8; 4], id: i16) -> Option<Vec<u8>> {
    let be32 = |o: usize| -> Option<usize> {
        Some(u32::from_be_bytes(fork.get(o..o + 4)?.try_into().ok()?) as usize)
    };
    let be16 = |o: usize| -> Option<usize> {
        Some(usize::from(u16::from_be_bytes(
            fork.get(o..o + 2)?.try_into().ok()?,
        )))
    };
    let data = be32(0)?;
    let map = be32(4)?;
    let types = map + be16(map + 24)?;
    let ntypes = (be16(types)? + 1) & 0xFFFF;
    for t in 0..ntypes {
        let e = types + 2 + t * 8;
        if fork.get(e..e + 4)? != kind {
            continue;
        }
        let count = be16(e + 4)? + 1;
        let refs = types + be16(e + 6)?;
        for r in 0..count {
            let at = refs + r * 12;
            if be16(at)? as u16 as i16 != id {
                continue;
            }
            let off = data + (be32(at + 4)? & 0xFF_FFFF);
            let len = be32(off)?;
            return fork.get(off + 4..off + 4 + len).map(<[u8]>::to_vec);
        }
    }
    None
}

/// Does this resource fork describe an NDIF image?
pub fn is_ndif(rsrc: &[u8]) -> bool {
    find_resource(rsrc, b"bcem", 128).is_some()
}

/// One chunk of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub first_block: u32,
    pub kind: u8,
    pub offset: u32,
    pub len: u32,
}

/// What the `'bcem'` resource says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    pub version: u16,
    pub name: String,
    pub blocks: u32,
    pub max_chunk_blocks: u32,
    pub base: u32,
    pub crc32: u32,
    pub chunks: Vec<Chunk>,
}

impl Map {
    pub fn parse(bcem: &[u8]) -> Result<Map, String> {
        let be16 = |o: usize| u16::from_be_bytes([bcem[o], bcem[o + 1]]);
        let be32 = |o: usize| u32::from_be_bytes([bcem[o], bcem[o + 1], bcem[o + 2], bcem[o + 3]]);
        if bcem.len() < 128 {
            return Err("the NDIF map ('bcem') is too short".into());
        }
        let version = be16(0);
        if !(10..=12).contains(&version) {
            return Err(format!("NDIF map version {version} is not one this reads"));
        }
        let n = be32(124) as usize;
        if bcem.len() < 128 + n * 12 {
            return Err("the NDIF map ('bcem') is cut short".into());
        }
        let nlen = usize::from(bcem[4]).min(63);
        let chunks = (0..n)
            .map(|i| {
                let e = 128 + i * 12;
                Chunk {
                    first_block: u32::from_be_bytes([0, bcem[e], bcem[e + 1], bcem[e + 2]]),
                    kind: bcem[e + 3],
                    offset: be32(e + 4),
                    len: be32(e + 8),
                }
            })
            .collect();
        Ok(Map {
            version,
            name: crate::hfs_read::mac_roman(&bcem[5..5 + nlen]),
            blocks: be32(68),
            max_chunk_blocks: be32(72),
            base: be32(76),
            crc32: be32(80),
            chunks,
        })
    }

    /// How the image is stored, for a status line ("ADC-compressed").
    pub fn describe(&self) -> &'static str {
        let has = |k| self.chunks.iter().any(|c| c.kind == k);
        if has(CHUNK_KENCODE) {
            "KenCode-compressed"
        } else if has(CHUNK_ADC) {
            "ADC-compressed"
        } else {
            "uncompressed"
        }
    }
}

/// Expand ADC data into at most `max` bytes.
pub fn adc_decompress(src: &[u8], max: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::with_capacity(max);
    let mut i = 0;
    let bad = || "damaged ADC data".to_string();
    while i < src.len() && out.len() < max {
        let c = src[i];
        let (len, back) = if c & 0x80 != 0 {
            let n = usize::from(c & 0x7F) + 1;
            let lit = src.get(i + 1..i + 1 + n).ok_or_else(bad)?;
            out.extend_from_slice(lit);
            i += 1 + n;
            continue;
        } else if c & 0x40 != 0 {
            let o = src.get(i + 1..i + 3).ok_or_else(bad)?;
            i += 3;
            (
                usize::from(c & 0x3F) + 4,
                usize::from(u16::from_be_bytes([o[0], o[1]])) + 1,
            )
        } else {
            let o = *src.get(i + 1).ok_or_else(bad)?;
            i += 2;
            (
                usize::from((c >> 2) & 0x0F) + 3,
                (usize::from(c & 3) << 8 | usize::from(o)) + 1,
            )
        };
        let from = out.len().checked_sub(back).ok_or_else(bad)?;
        for k in 0..len {
            let b = out[from + k];
            out.push(b);
        }
    }
    out.truncate(max);
    Ok(out)
}

/// The whole image an NDIF data fork and map hold.
pub fn decode(data: &[u8], rsrc: &[u8]) -> Result<Vec<u8>, String> {
    let bcem = find_resource(rsrc, b"bcem", 128).ok_or("no NDIF map ('bcem' 128)")?;
    let map = Map::parse(&bcem)?;
    let total = map.blocks as usize * BLOCK;
    let mut out = vec![0u8; total];
    let chunks: Vec<&Chunk> = map
        .chunks
        .iter()
        .filter(|c| c.first_block < map.blocks)
        .collect();
    for (n, c) in chunks.iter().enumerate() {
        let end = chunks
            .get(n + 1)
            .map_or(map.blocks, |next| next.first_block)
            .min(map.blocks);
        let at = c.first_block as usize * BLOCK;
        let want = (end.saturating_sub(c.first_block)) as usize * BLOCK;
        let stored = |base: u32| -> Result<&[u8], String> {
            let o = base as usize + c.offset as usize;
            data.get(o..o + c.len as usize)
                .ok_or_else(|| format!("chunk {n} lies past the end of the data fork"))
        };
        let bytes = match c.kind {
            CHUNK_ZERO => continue,
            // The base applies to stored chunks too: a Disk Copy 4.2 file
            // that Disk Copy 6 mapped keeps its sectors after the 84-byte
            // header, with base 84 and the chunk at offset 0. (Every NDIF
            // image seen has base 0.)
            CHUNK_RAW => stored(map.base)?.to_vec(),
            CHUNK_ADC => adc_decompress(stored(map.base)?, want)?,
            CHUNK_KENCODE => {
                return Err(
                    "this Disk Copy 6 image is KenCode-compressed, which isn't decoded here: \
                     convert it with Disk Copy (or ndif2raw) to an uncompressed or ADC image"
                        .into(),
                )
            }
            CHUNK_END => break,
            k => return Err(format!("NDIF chunk type {k:#04X} is not one this reads")),
        };
        let n = bytes.len().min(want);
        out[at..at + n].copy_from_slice(&bytes[..n]);
    }
    Ok(out)
}

/// How a wrapped image was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unwrapped {
    /// "MacBinary", "BinHex" or "AppleDouble".
    pub wrapper: &'static str,
    /// The NDIF map, when it was a Disk Copy 6 image (else the data fork
    /// was the image: raw or Disk Copy 4.2).
    pub ndif: Option<Map>,
}

impl Unwrapped {
    /// "NDIF (Disk Copy 6, ADC-compressed) in MacBinary".
    pub fn describe(&self) -> String {
        match &self.ndif {
            Some(m) => format!("NDIF (Disk Copy 6, {}) in {}", m.describe(), self.wrapper),
            None => format!("a disk image in {}", self.wrapper),
        }
    }
}

/// The file beside `path` holding its AppleDouble header (`._name`).
pub fn apple_double_path(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!("._{name}")))
}

/// The Mac file `path` holds when it is wrapped: MacBinary, BinHex, or a
/// data file with an AppleDouble header beside it.
fn wrapped_file(path: &Path) -> Option<(MacFile, &'static str)> {
    use std::io::Read;
    let mut head = [0u8; 128];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let head = &head[..n];
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if let Some(ad) = apple_double_path(path).filter(|p| p.is_file()) {
        let header = std::fs::read(ad).ok()?;
        if crate::appledouble::is_apple_double(&header) {
            let data = std::fs::read(path).ok()?;
            let name = crate::hfs_read::to_mac_roman_lossy(&path.file_name()?.to_string_lossy());
            if let Ok(f) = crate::appledouble::decode(&header, data, &name) {
                return Some((f, "AppleDouble"));
            }
        }
    }
    // MacBinary: a header that checks out (its CRC, or a `.bin` name for
    // MacBinary I).
    let bin = lower.ends_with(".bin") || lower.ends_with(".macbin");
    if n == 128 && head[0] == 0 && head[1] > 0 && head[1] < 64 {
        let bytes = std::fs::read(path).ok()?;
        if let Some(m) = crate::macbinary::decode(&bytes, bin) {
            return Some((m.to_file(), "MacBinary"));
        }
    }
    if lower.ends_with(".hqx") || crate::binhex::is_binhex(head) {
        let bytes = std::fs::read(path).ok()?;
        if let Ok(f) = crate::binhex::decode_file(&bytes) {
            return Some((f, "BinHex"));
        }
    }
    None
}

/// Does the data fork look like a disk (Disk Copy 4.2, HFS/MFS, a
/// partition map)?
fn looks_like_disk(d: &[u8]) -> bool {
    crate::DiskImage::from_bytes(d).is_ok()
        || matches!(
            d.get(1024..1026),
            Some(b"BD" | b"H+" | b"HX" | [0xD2, 0xD7])
        )
        || d.starts_with(b"ER")
}

/// A decoded image and how it was wrapped.
pub type Opened = (Arc<Vec<u8>>, Unwrapped);

/// A wrapped disk image, unwrapped (and decoded if NDIF), or `None` when
/// `path` isn't one. Kept for the last file asked about, so a window
/// reading one file after another decodes it once.
pub fn open_wrapped(path: &Path) -> Option<Result<Opened, String>> {
    type Cached = (PathBuf, u64, std::time::SystemTime, Arc<Vec<u8>>, Unwrapped);
    static LAST: Mutex<Option<Cached>> = Mutex::new(None);
    let meta = std::fs::metadata(path).ok()?;
    let (len, time) = (meta.len(), meta.modified().ok()?);
    if let Ok(last) = LAST.lock() {
        if let Some((p, l, t, img, how)) = &*last {
            if p == path && *l == len && *t == time {
                return Some(Ok((img.clone(), how.clone())));
            }
        }
    }
    let (f, wrapper) = wrapped_file(path)?;
    let result = if let Some(bcem) = find_resource(&f.rsrc, b"bcem", 128) {
        Map::parse(&bcem).and_then(|map| {
            decode(&f.data, &f.rsrc).map(|img| {
                (
                    img,
                    Unwrapped {
                        wrapper,
                        ndif: Some(map),
                    },
                )
            })
        })
    } else if wrapper != "AppleDouble" && looks_like_disk(&f.data) {
        // (A plain image with an AppleDouble file beside it, as macOS
        // leaves on other disks, is read where it lies instead.)
        let data = match crate::DiskImage::from_bytes(&f.data) {
            Ok(d) => d.data,
            Err(_) => f.data,
        };
        Ok((
            data,
            Unwrapped {
                wrapper,
                ndif: None,
            },
        ))
    } else {
        return None;
    };
    Some(result.map(|(img, how)| {
        let img = Arc::new(img);
        if let Ok(mut last) = LAST.lock() {
            *last = Some((path.to_path_buf(), len, time, img.clone(), how.clone()));
        }
        (img, how)
    }))
}

/// A decoded image shared with the cache.
pub struct Shared(pub Arc<Vec<u8>>);

impl Disk for Shared {
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        self.0.as_slice().read(off, len)
    }
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
}

/// ADC-compress `src` (greedy, one candidate a position from a hash of
/// three bytes). Made for tests and [`encode`]; Disk Copy itself has not
/// read what it makes.
pub fn adc_compress(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut lit: Vec<u8> = Vec::new();
    let flush = |out: &mut Vec<u8>, lit: &mut Vec<u8>| {
        for c in lit.chunks(128) {
            out.push(0x80 | (c.len() as u8 - 1));
            out.extend_from_slice(c);
        }
        lit.clear();
    };
    let mut last: std::collections::HashMap<[u8; 3], usize> = std::collections::HashMap::new();
    let mut i = 0;
    while i < src.len() {
        let mut best = 0;
        let mut back = 0;
        if i + 3 <= src.len() {
            let key = [src[i], src[i + 1], src[i + 2]];
            if let Some(&j) = last.get(&key) {
                if i - j <= 65536 {
                    let mut l = 0;
                    while l < 67 && i + l < src.len() && src[j + l] == src[i + l] {
                        l += 1;
                    }
                    (best, back) = (l, i - j);
                }
            }
            last.insert(key, i);
        }
        if best >= 3 && back <= 1024 {
            let best = best.min(18);
            flush(&mut out, &mut lit);
            let o = back - 1;
            out.push((((best - 3) as u8) << 2) | (o >> 8) as u8);
            out.push(o as u8);
            i += best;
        } else if best >= 4 {
            flush(&mut out, &mut lit);
            out.push(0x40 | (best - 4) as u8);
            out.extend_from_slice(&((back - 1) as u16).to_be_bytes());
            i += best;
        } else {
            lit.push(src[i]);
            i += 1;
        }
    }
    flush(&mut out, &mut lit);
    out
}

/// A resource fork holding one resource.
pub fn fork_with(kind: &[u8; 4], id: i16, data: &[u8]) -> Vec<u8> {
    let mut f = vec![0u8; 256];
    f[0..4].copy_from_slice(&256u32.to_be_bytes());
    let map = 256 + 4 + data.len();
    f[4..8].copy_from_slice(&(map as u32).to_be_bytes());
    f[8..12].copy_from_slice(&((4 + data.len()) as u32).to_be_bytes());
    f.extend_from_slice(&(data.len() as u32).to_be_bytes());
    f.extend_from_slice(data);
    let mut m = vec![0u8; 28];
    m[24..26].copy_from_slice(&28u16.to_be_bytes());
    m[26..28].copy_from_slice(&50u16.to_be_bytes());
    m.extend_from_slice(&0u16.to_be_bytes()); // one type
    m.extend_from_slice(kind);
    m.extend_from_slice(&0u16.to_be_bytes()); // one resource
    m.extend_from_slice(&10u16.to_be_bytes()); // refs at type list + 10
    m.extend_from_slice(&id.to_be_bytes());
    m.extend_from_slice(&0xFFFFu16.to_be_bytes());
    m.extend_from_slice(&0u32.to_be_bytes());
    m.extend_from_slice(&0u32.to_be_bytes());
    f.extend_from_slice(&m);
    f[12..16].copy_from_slice(&(m.len() as u32).to_be_bytes());
    f
}

/// An NDIF data fork and resource fork for `image` (padded to 512-byte
/// blocks): all-zero chunks stored as zeros, the rest in chunks of `per`
/// blocks, ADC-compressed when `adc`, else raw. Made for tests (the reader
/// is what this module is for); Disk Copy 6 has not read one.
pub fn encode(image: &[u8], name: &str, per: usize, adc: bool) -> (Vec<u8>, Vec<u8>) {
    let mut image = image.to_vec();
    image.resize(image.len().div_ceil(BLOCK) * BLOCK, 0);
    let per = per.max(1);
    let blocks = image.len() / BLOCK;
    let mut data = Vec::new();
    let mut table = Vec::new();
    let mut b = 0;
    while b < blocks {
        let n = per.min(blocks - b);
        let part = &image[b * BLOCK..(b + n) * BLOCK];
        let (kind, stored) = if part.iter().all(|&x| x == 0) {
            (CHUNK_ZERO, Vec::new())
        } else if adc {
            (CHUNK_ADC, adc_compress(part))
        } else {
            (CHUNK_RAW, part.to_vec())
        };
        table.extend_from_slice(&(b as u32).to_be_bytes()[1..]);
        table.push(kind);
        table.extend_from_slice(&(data.len() as u32).to_be_bytes());
        table.extend_from_slice(&(stored.len() as u32).to_be_bytes());
        data.extend_from_slice(&stored);
        b += n;
    }
    table.extend_from_slice(&(blocks as u32).to_be_bytes()[1..]);
    table.push(CHUNK_END);
    table.extend_from_slice(&[0; 8]);
    let mut bcem = vec![0u8; 128];
    bcem[0..2].copy_from_slice(&11u16.to_be_bytes());
    let raw = crate::hfs_read::to_mac_roman_lossy(name);
    let raw = &raw[..raw.len().min(63)];
    bcem[4] = raw.len() as u8;
    bcem[5..5 + raw.len()].copy_from_slice(raw);
    bcem[68..72].copy_from_slice(&(blocks as u32).to_be_bytes());
    bcem[72..76].copy_from_slice(&(per as u32).to_be_bytes());
    bcem[124..128].copy_from_slice(&((table.len() / 12) as u32).to_be_bytes());
    bcem.extend_from_slice(&table);
    (data, fork_with(b"bcem", 128, &bcem))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ndif(image: &[u8], per: usize, adc: bool) -> (Vec<u8>, Vec<u8>) {
        encode(image, "Test", per, adc)
    }

    #[test]
    fn adc_round_trips_all_three_commands() {
        // Literals, a near run (2-byte reference), a far repeat (3-byte).
        let mut src: Vec<u8> = (0..3000u32).map(|i| (i * 31 % 251) as u8).collect();
        src.extend(std::iter::repeat_n(7u8, 40));
        let early = src[100..160].to_vec();
        src.extend_from_slice(&early);
        let packed = adc_compress(&src);
        assert!(packed.iter().any(|&c| c & 0xC0 == 0x40), "a 3-byte command");
        assert!(packed.len() < src.len());
        assert_eq!(adc_decompress(&packed, src.len()).unwrap(), src);
        // Hand-made: "ab" then copy 6 from 2 back (overlapping), then
        // 4 from 8 back with a 3-byte command.
        let hand = [0x81, b'a', b'b', (3 << 2), 1, 0x40, 0, 7];
        assert_eq!(adc_decompress(&hand, 100).unwrap(), b"abababababab");
        assert!(adc_decompress(&[0x05, 9], 10).is_err(), "before the start");
    }

    #[test]
    fn a_disk_copy_4_2_file_with_a_map_decodes_past_its_header() {
        // As in Apple's System 7.5.5 Update floppies: the data fork is a
        // Disk Copy 4.2 image, and 'bcem' gives base 84 with one stored
        // chunk at offset 0.
        let sectors: Vec<u8> = (0..20 * BLOCK as u32).map(|i| (i % 253) as u8).collect();
        let mut data = vec![0u8; 84];
        data.extend_from_slice(&sectors);
        let mut bcem = vec![0u8; 128 + 2 * 12];
        bcem[0..2].copy_from_slice(&10u16.to_be_bytes());
        bcem[68..72].copy_from_slice(&20u32.to_be_bytes());
        bcem[76..80].copy_from_slice(&84u32.to_be_bytes());
        bcem[124..128].copy_from_slice(&2u32.to_be_bytes());
        bcem[128 + 3] = CHUNK_RAW;
        bcem[128 + 8..128 + 12].copy_from_slice(&(sectors.len() as u32).to_be_bytes());
        bcem[140..144].copy_from_slice(&(20u32 << 8 | u32::from(CHUNK_END)).to_be_bytes());
        let rsrc = fork_with(b"bcem", 128, &bcem);
        assert_eq!(decode(&data, &rsrc).unwrap(), sectors);
    }

    #[test]
    fn ndif_images_decode_raw_adc_and_zero_chunks() {
        let mut image = vec![0u8; 200 * BLOCK];
        for (i, b) in image[..60 * BLOCK].iter_mut().enumerate() {
            *b = (i / 7) as u8;
        }
        image[150 * BLOCK..150 * BLOCK + 5].copy_from_slice(b"hello");
        for adc in [false, true] {
            let (data, rsrc) = ndif(&image, 20, adc);
            assert!(is_ndif(&rsrc));
            let map = Map::parse(&find_resource(&rsrc, b"bcem", 128).unwrap()).unwrap();
            assert_eq!((map.name.as_str(), map.blocks), ("Test", 200));
            assert_eq!(
                map.describe(),
                if adc {
                    "ADC-compressed"
                } else {
                    "uncompressed"
                }
            );
            assert!(map.chunks.iter().any(|c| c.kind == CHUNK_ZERO));
            assert_eq!(decode(&data, &rsrc).unwrap(), image);
        }
        // KenCode is refused, with what to do.
        let (data, mut rsrc) = ndif(&image, 20, true);
        let at = rsrc
            .windows(4)
            .position(|w| w == [0, 0, 0, CHUNK_ADC])
            .unwrap();
        rsrc[at + 3] = CHUNK_KENCODE;
        let err = decode(&data, &rsrc).unwrap_err();
        assert!(err.contains("KenCode"), "{err}");
    }
}
