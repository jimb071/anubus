//! StuffIt archives, read on the host: the classic format (StuffIt 1.5 to
//! 4, signature `SIT!` ... `rLau`) and the StuffIt 5 format ("StuffIt
//! (c)1997-..."), with the compression methods most archives use:
//!
//! | Method | Name | |
//! |---|---|---|
//! | 0 | none | |
//! | 1 | RLE ($90 escapes) | |
//! | 2 | LZW (`compress`, 14 bits, block mode) | StuffIt 1.5 |
//! | 3 | static Huffman | |
//! | 13 | LZSS + Huffman | StuffIt 3 and later, "fastest" in StuffIt 5 |
//! | 15 | Arsenic (BWT + arithmetic coding) | StuffIt 5's default |
//!
//! Methods 5 (LZAH), 8 (MW) and 14 and encrypted entries are refused with a
//! message naming them. The format was worked out from The Unarchiver's
//! documentation of it (XADMaster's StuffIt parsers and handles); the code
//! here is written from that description, and its tables (method 13's
//! fixed code lengths, Arsenic's randomisation table) are the format's
//! constants.
//!
//! [`read`] gives the archive's folders and files as [`Item`]s: raw Mac
//! Roman names, Finder flags, dates and both forks, in archive order.
//! [`expand`] gives them as an [`crate::hfs_tree::TreeDir`] (names made
//! ASCII) for [`crate::hfs_tree::build_tree_auto`]. [`write`] makes a
//! classic archive (`sit_write`).

use crate::hfs_tree::{TreeDir, TreeFile};
use crate::hostpack::mac_name;
use crate::macfile::MacFile;

/// A folder or file in an archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// The folders it is in, from the top (Mac Roman names).
    pub folders: Vec<Vec<u8>>,
    pub dir: bool,
    /// The file (a folder: its name, Finder flags and dates; no forks).
    pub file: MacFile,
}

pub use crate::sit_write::{write, Entry, Method};

/// Is `data` a StuffIt archive (classic or 5)? Also true for the archive
/// at the start of a self-extracting `.sea`'s data fork.
pub fn is_stuffit(data: &[u8]) -> bool {
    is_classic(data) || is_sit5(data)
}

fn is_classic(b: &[u8]) -> bool {
    if b.len() < 22 || &b[10..14] != b"rLau" {
        return false;
    }
    &b[0..4] == b"SIT!"
        || (b[0] == b'S'
            && b[1] == b'T'
            && ((b[2] == b'i' && (b[3] == b'n' || b[3].is_ascii_digit()))
                || (b[2].is_ascii_digit() && b[3].is_ascii_digit())))
}

const SIT5_TEXT: &[u8] = b"StuffIt (c)1997-";
const SIT5_TAIL: &[u8] = b" Aladdin Systems, Inc., http://www.aladdinsys.com/StuffIt/\r\n";

fn is_sit5(b: &[u8]) -> bool {
    b.len() >= 100 && b.starts_with(SIT5_TEXT) && b[20..].starts_with(SIT5_TAIL)
}

/// The folders and files of a StuffIt archive, in archive order (a
/// folder before what is in it).
pub fn read(data: &[u8]) -> Result<Vec<Item>, String> {
    let mut b = Builder::default();
    if is_classic(data) {
        classic(data, &mut b)?;
    } else if is_sit5(data) {
        sit5(data, &mut b)?;
    } else {
        return Err("not a StuffIt archive".into());
    }
    Ok(b.items)
}

/// Expand a StuffIt archive into a folder tree (the root has no name).
pub fn expand(data: &[u8]) -> Result<TreeDir, String> {
    Ok(tree(&read(data)?))
}

/// Items as a folder tree: names made ASCII and unique per folder, Finder
/// flags without "inited".
pub fn tree(items: &[Item]) -> TreeDir {
    let mut t = Tree::default();
    for it in items {
        let path: Vec<String> = it.folders.iter().map(|n| name(n)).collect();
        if it.dir {
            let mut p = path;
            p.push(name(&it.file.name));
            t.dir(&p);
        } else {
            let f = &it.file;
            t.file(
                &path,
                TreeFile {
                    name: name(&f.name),
                    file_type: f.file_type(),
                    creator: f.creator(),
                    flags: f.flags() & !0x0100,
                    created: f.created,
                    modified: f.modified,
                    data: f.data.clone(),
                    rsrc: f.rsrc.clone(),
                },
            );
        }
    }
    t.root
}

/// The items being read.
#[derive(Default)]
struct Builder {
    items: Vec<Item>,
}

impl Builder {
    fn dir(&mut self, folders: &[Vec<u8>], f: MacFile) {
        self.items.push(Item {
            folders: folders.to_vec(),
            dir: true,
            file: f,
        });
    }

    fn file(&mut self, folders: &[Vec<u8>], f: MacFile) {
        self.items.push(Item {
            folders: folders.to_vec(),
            dir: false,
            file: f,
        });
    }
}

fn mac_file(
    name: &[u8],
    ty: [u8; 4],
    cr: [u8; 4],
    flags: u16,
    created: u32,
    modified: u32,
) -> MacFile {
    let mut f = MacFile::new(name, ty, cr);
    f.set_flags(flags);
    f.created = created;
    f.modified = modified;
    f
}

/// A folder tree built from items.
#[derive(Default)]
struct Tree {
    root: TreeDir,
}

impl Tree {
    /// The folder at `path`, made if missing.
    fn dir(&mut self, path: &[String]) -> &mut TreeDir {
        let mut d = &mut self.root;
        for name in path {
            let i = match d.dirs.iter().position(|x| x.name == *name) {
                Some(i) => i,
                None => {
                    d.dirs.push(TreeDir {
                        name: name.clone(),
                        ..Default::default()
                    });
                    d.dirs.len() - 1
                }
            };
            d = &mut d.dirs[i];
        }
        d
    }

    fn file(&mut self, path: &[String], mut f: TreeFile) {
        let d = self.dir(path);
        // Names must be unique in a folder (case-insensitively).
        let base = f.name.clone();
        let mut n = 1;
        while d
            .files
            .iter()
            .map(|x| &x.name)
            .chain(d.dirs.iter().map(|x| &x.name))
            .any(|x| x.eq_ignore_ascii_case(&f.name))
        {
            n += 1;
            let tail = format!(" {n}");
            let keep = base.len().min(31 - tail.len());
            f.name = format!("{}{tail}", &base[..keep]);
        }
        d.files.push(f);
    }
}

/// A Mac file name for the volume: MacRoman bytes made ASCII.
fn name(raw: &[u8]) -> String {
    mac_name(raw, 31)
}

fn be16(b: &[u8], o: usize) -> Result<u16, String> {
    b.get(o..o + 2)
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
        .ok_or_else(truncated)
}

fn be32(b: &[u8], o: usize) -> Result<u32, String> {
    b.get(o..o + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(truncated)
}

fn four(b: &[u8], o: usize) -> Result<[u8; 4], String> {
    Ok(be32(b, o)?.to_be_bytes())
}

fn truncated() -> String {
    "the archive is truncated".into()
}

fn slice(b: &[u8], at: usize, len: usize) -> Result<&[u8], String> {
    b.get(at..at.checked_add(len).ok_or_else(truncated)?)
        .ok_or_else(truncated)
}

/// CRC-16/ARC (reflected polynomial $A001, initial 0), as StuffIt uses.
pub fn crc16_arc(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn crc32(data: &[u8]) -> u32 {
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

fn method_name(m: u8) -> &'static str {
    match m {
        0 => "none",
        1 => "RLE",
        2 => "LZW",
        3 => "Huffman",
        5 => "LZAH",
        6 => "fixed Huffman",
        8 => "MW",
        13 => "LZ+Huffman",
        14 => "Installer",
        15 => "Arsenic",
        _ => "unknown",
    }
}

/// Decompress one fork. `crc` is checked when given (StuffIt keeps a
/// CRC-16 for every method but Arsenic, which checks its own CRC-32).
fn unpack(
    file: &str,
    method: u8,
    src: &[u8],
    len: usize,
    crc: Option<u16>,
) -> Result<Vec<u8>, String> {
    let m = method & 0x0F;
    let out = match m {
        0 => src.get(..len).ok_or_else(truncated)?.to_vec(),
        1 => rle90(src, len)?,
        2 => lzw(src, len)?,
        3 => huffman(src, len)?,
        13 => method13(src, len)?,
        15 => arsenic(src, len)?,
        _ => {
            return Err(format!(
                "\"{file}\" uses StuffIt compression method {m} ({}), which isn't supported",
                method_name(m)
            ))
        }
    };
    if out.len() < len {
        return Err(format!("\"{file}\": the compressed data ends early"));
    }
    if let Some(c) = crc.filter(|_| m != 15) {
        if crc16_arc(&out) != c {
            return Err(format!(
                "\"{file}\": checksum mismatch ({})",
                method_name(m)
            ));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The classic format: a 22-byte header, then 112-byte entry headers, each
// followed by the entry's resource fork and data fork; folders are bracketed
// by start ($20) and end ($21) entries.

fn classic(b: &[u8], out: &mut Builder) -> Result<(), String> {
    let total = (be32(b, 6)? as usize).min(b.len());
    let mut at = 22;
    let mut path: Vec<Vec<u8>> = Vec::new();
    while at + 112 <= total {
        let h = &b[at..at + 112];
        if be16(h, 110)? != crc16_arc(&h[..110]) {
            return Err("an entry header's checksum is wrong".into());
        }
        let rmethod = h[0];
        let dmethod = h[1];
        let nlen = usize::from(h[2]).min(31);
        let raw = h[3..3 + nlen].to_vec();
        let fname = crate::hfs_read::mac_roman(&raw);
        at += 112;
        let folder = |m: u8| m & !0x90;
        if folder(rmethod) == 0x20 || folder(dmethod) == 0x20 {
            let f = mac_file(
                &raw,
                [0; 4],
                [0; 4],
                be16(h, 74)?,
                be32(h, 76)?,
                be32(h, 80)?,
            );
            out.dir(&path, f);
            path.push(raw);
            continue;
        }
        if folder(rmethod) == 0x21 || folder(dmethod) == 0x21 {
            path.pop();
            continue;
        }
        if (rmethod | dmethod) & 0x80 != 0 {
            return Err(format!("\"{fname}\" is encrypted"));
        }
        let rlen = be32(h, 84)? as usize;
        let dlen = be32(h, 88)? as usize;
        let rclen = be32(h, 92)? as usize;
        let dclen = be32(h, 96)? as usize;
        let rsrc = if rlen > 0 {
            unpack(
                &fname,
                rmethod,
                slice(b, at, rclen)?,
                rlen,
                Some(be16(h, 100)?),
            )?
        } else {
            Vec::new()
        };
        let data = if dlen > 0 {
            unpack(
                &fname,
                dmethod,
                slice(b, at + rclen, dclen)?,
                dlen,
                Some(be16(h, 102)?),
            )?
        } else {
            Vec::new()
        };
        at += rclen + dclen;
        let mut f = mac_file(
            &raw,
            four(h, 66)?,
            four(h, 70)?,
            be16(h, 74)?,
            be32(h, 76)?,
            be32(h, 80)?,
        );
        f.data = data;
        f.rsrc = rsrc;
        out.file(&path, f);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// StuffIt 5: a 100-byte header, then entries linked by offsets; a folder
// entry is followed by its children, and each entry names its folder by the
// folder entry's offset.

fn sit5(b: &[u8], out: &mut Builder) -> Result<(), String> {
    if b[82] != 5 {
        return Err(format!(
            "StuffIt 5 archive version {} isn't supported",
            b[82]
        ));
    }
    if b[83] & 0x80 != 0 {
        return Err("the archive is encrypted".into());
    }
    let mut todo = usize::from(be16(b, 92)?);
    let mut at = be32(b, 94)? as usize;
    let mut dirs: std::collections::HashMap<usize, Vec<Vec<u8>>> = Default::default();
    let mut guard = 0usize;
    while todo > 0 {
        guard += 1;
        if guard > 1_000_000 {
            return Err("the archive's entries loop".into());
        }
        todo -= 1;
        let offs = at;
        if be32(b, at)? != 0xA5A5_A5A5 {
            return Err("an entry header is missing (bad offset)".into());
        }
        let version = b[at + 4];
        let hsize = usize::from(be16(b, at + 6)?);
        let flags = b[at + 9];
        let created = be32(b, at + 10)?;
        let modified = be32(b, at + 14)?;
        let parent_offs = be32(b, at + 26)? as usize;
        let nlen = usize::from(be16(b, at + 30)?);
        let dlen = be32(b, at + 34)?;
        let dclen = be32(b, at + 38)? as usize;
        let dcrc = be16(b, at + 42)?;
        at += 46;
        let dir = flags & 0x40 != 0;
        let mut children = 0;
        let mut dmethod = 0;
        if dir {
            children = usize::from(be16(b, at)?);
            at += 2;
            if dlen == 0xFFFF_FFFF {
                // An entry of unknown meaning after each folder: skipped.
                todo += 1;
                continue;
            }
        } else {
            dmethod = b.get(at).copied().ok_or_else(truncated)?;
            let pass = usize::from(b.get(at + 1).copied().ok_or_else(truncated)?);
            if flags & 0x20 != 0 || pass != 0 {
                return Err("an entry is encrypted".into());
            }
            at += 2;
        }
        let raw = slice(b, at, nlen)?.to_vec();
        let fname = crate::hfs_read::mac_roman(&raw);
        at += nlen;
        if at < offs + hsize {
            let clen = usize::from(be16(b, at)?);
            at += 4 + clen;
        }
        let something = be16(b, at)?;
        at += 4;
        let file_type = four(b, at)?;
        let creator = four(b, at + 4)?;
        let finder = be16(b, at + 8)?;
        at += 10 + if version == 1 { 22 } else { 18 };
        let (mut rlen, mut rclen, mut rcrc, mut rmethod) = (0usize, 0usize, 0u16, 0u8);
        if something & 1 != 0 {
            rlen = be32(b, at)? as usize;
            rclen = be32(b, at + 4)? as usize;
            rcrc = be16(b, at + 8)?;
            rmethod = b.get(at + 12).copied().ok_or_else(truncated)?;
            let pass = usize::from(b.get(at + 13).copied().ok_or_else(truncated)?);
            if pass != 0 {
                return Err("an entry is encrypted".into());
            }
            at += 14;
        }
        let parent = dirs.get(&parent_offs).cloned().unwrap_or_default();
        if dir {
            out.dir(
                &parent,
                mac_file(&raw, [0; 4], [0; 4], finder, created, modified),
            );
            let mut p = parent;
            p.push(raw);
            dirs.insert(offs, p);
            todo += children;
            continue;
        }
        let rsrc = if rlen > 0 {
            unpack(&fname, rmethod, slice(b, at, rclen)?, rlen, Some(rcrc))?
        } else {
            Vec::new()
        };
        let dlen = dlen as usize;
        let data = if dlen > 0 {
            unpack(
                &fname,
                dmethod,
                slice(b, at + rclen, dclen)?,
                dlen,
                Some(dcrc),
            )?
        } else {
            Vec::new()
        };
        at += rclen + dclen;
        let mut f = mac_file(&raw, file_type, creator, finder, created, modified);
        f.data = data;
        f.rsrc = rsrc;
        out.file(&parent, f);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Bit readers. Reading past the end gives zero bits; `over` says how far.

struct MsbBits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl MsbBits<'_> {
    fn bit(&mut self) -> u32 {
        let byte = self.b.get(self.pos >> 3).copied().unwrap_or(0);
        let v = (byte >> (7 - (self.pos & 7))) & 1;
        self.pos += 1;
        u32::from(v)
    }

    fn bits(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| (v << 1) | self.bit())
    }

    fn over(&self) -> bool {
        self.pos > (self.b.len() + 16) * 8
    }
}

struct LsbBits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl LsbBits<'_> {
    fn bit(&mut self) -> u32 {
        let byte = self.b.get(self.pos >> 3).copied().unwrap_or(0);
        let v = (byte >> (self.pos & 7)) & 1;
        self.pos += 1;
        u32::from(v)
    }

    /// `n` bits, the first read the lowest.
    fn bits(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, i| v | (self.bit() << i))
    }

    fn over(&self) -> bool {
        self.pos > (self.b.len() + 16) * 8
    }

    fn done(&self) -> bool {
        self.pos >= self.b.len() * 8
    }
}

// ---------------------------------------------------------------------------
// Method 1: run lengths. $90 n repeats the previous byte to n in all;
// $90 0 is a literal $90.

fn rle90(src: &[u8], len: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(len);
    let mut last = 0u8;
    let mut i = 0;
    while out.len() < len && i < src.len() {
        let b = src[i];
        i += 1;
        if b != 0x90 {
            out.push(b);
            last = b;
            continue;
        }
        let n = src.get(i).copied().ok_or_else(truncated)?;
        i += 1;
        match n {
            0 => {
                out.push(0x90);
                last = 0x90;
            }
            1 => return Err("bad RLE data".into()),
            _ => out.extend(std::iter::repeat_n(last, usize::from(n) - 1)),
        }
    }
    out.truncate(len);
    Ok(out)
}

/// Method 2 alone: `len` bytes from LZW data (for checking the writer).
pub fn decode_lzw(src: &[u8], len: usize) -> Result<Vec<u8>, String> {
    lzw(src, len)
}

// ---------------------------------------------------------------------------
// Method 2: Unix `compress` LZW, codes low bit first from 9 to 14 bits, code
// 256 clears the table (and the rest of its group of eight codes is padding).

fn lzw(src: &[u8], len: usize) -> Result<Vec<u8>, String> {
    const MAX: usize = 1 << 14;
    const FIRST: usize = 257;
    let mut parent = vec![-1i32; MAX];
    let mut chr = vec![0u8; MAX];
    for (i, c) in chr.iter_mut().enumerate().take(256) {
        *c = i as u8;
    }
    let mut n = FIRST;
    let mut size = 9u32;
    let mut prev: i32 = -1;
    let mut counter = 0usize;
    let mut r = LsbBits { b: src, pos: 0 };
    let mut out = Vec::with_capacity(len);
    let mut stack = Vec::new();
    let first_byte = |parent: &[i32], chr: &[u8], mut s: usize| {
        while parent[s] >= 0 {
            s = parent[s] as usize;
        }
        chr[s]
    };
    while out.len() < len && !r.done() {
        let sym = r.bits(size) as usize;
        counter += 1;
        if sym == 256 {
            if !counter.is_multiple_of(8) {
                r.pos += size as usize * (8 - counter % 8);
            }
            n = FIRST;
            size = 9;
            prev = -1;
            counter = 0;
            continue;
        }
        if prev >= 0 {
            let post = if sym < n {
                first_byte(&parent, &chr, sym)
            } else if sym == n {
                first_byte(&parent, &chr, prev as usize)
            } else {
                return Err("bad LZW data".into());
            };
            if n < MAX {
                parent[n] = prev;
                chr[n] = post;
                n += 1;
                if n < MAX && n.is_power_of_two() {
                    size += 1;
                }
            }
        } else if sym >= n {
            return Err("bad LZW data".into());
        }
        prev = sym as i32;
        let mut s = sym as i32;
        stack.clear();
        while s >= 0 {
            stack.push(chr[s as usize]);
            s = parent[s as usize];
        }
        out.extend(stack.iter().rev());
    }
    out.truncate(len);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Prefix codes, read a bit at a time; a code's bits come high bit first.

struct Code {
    /// (length, code) -> symbol.
    map: std::collections::HashMap<(u32, u32), u16>,
    max: u32,
}

impl Code {
    fn new() -> Code {
        Code {
            map: Default::default(),
            max: 0,
        }
    }

    fn add(&mut self, sym: u16, code: u32, len: u32) {
        self.map.insert((len, code), sym);
        self.max = self.max.max(len);
    }

    /// The canonical code for `lengths` (shortest codes are all zeros).
    fn canonical(lengths: &[i32]) -> Code {
        let mut c = Code::new();
        let mut code = 0u32;
        for len in 1..=32 {
            for (i, &l) in lengths.iter().enumerate() {
                if l == len {
                    c.add(i as u16, code, len as u32);
                    code = code.wrapping_add(1);
                }
            }
            code = code.wrapping_shl(1);
        }
        c
    }

    fn read(&self, mut bit: impl FnMut() -> u32) -> Result<u16, String> {
        let mut code = 0u32;
        for len in 1..=self.max {
            code = (code << 1) | bit();
            if let Some(&s) = self.map.get(&(len, code)) {
                return Ok(s);
            }
        }
        Err("bad prefix code".into())
    }
}

// ---------------------------------------------------------------------------
// Method 3: a Huffman tree stored at the start (1 = leaf with 8-bit value,
// 0 = node: zero branch then one branch), bits high first.

fn huffman(src: &[u8], len: usize) -> Result<Vec<u8>, String> {
    fn tree(r: &mut MsbBits<'_>, c: &mut Code, code: u32, depth: u32) -> Result<(), String> {
        if depth > 32 || r.over() {
            return Err("bad Huffman tree".into());
        }
        if r.bit() == 1 {
            c.add(r.bits(8) as u16, code, depth);
            Ok(())
        } else {
            tree(r, c, code << 1, depth + 1)?;
            tree(r, c, (code << 1) | 1, depth + 1)
        }
    }
    let mut r = MsbBits { b: src, pos: 0 };
    let mut c = Code::new();
    tree(&mut r, &mut c, 0, 0)?;
    let mut out = Vec::with_capacity(len);
    if c.max == 0 {
        // A single symbol.
        let s = c.map.values().next().copied().unwrap_or(0) as u8;
        out.resize(len, s);
        return Ok(out);
    }
    while out.len() < len {
        if r.over() {
            return Err(truncated());
        }
        out.push(c.read(|| r.bit())? as u8);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Method 13: LZSS with Huffman codes, bits low first. The first byte picks
// one of five fixed sets of codes, or (high nibble 0) codes sent in the
// stream through a fixed meta code.

fn method13(src: &[u8], len: usize) -> Result<Vec<u8>, String> {
    let head = *src.first().ok_or_else(truncated)?;
    let mut r = LsbBits { b: src, pos: 8 };
    let set = head >> 4;
    let (first, second, offset) = if set == 0 {
        let mut meta = Code::new();
        for (i, (&code, &l)) in M13_META_CODES
            .iter()
            .zip(M13_META_LENGTHS.iter())
            .enumerate()
        {
            meta.add(i as u16, reverse(code, l), l);
        }
        let first = read_lengths(&mut r, &meta, 321)?;
        let second = if head & 0x08 != 0 {
            first.clone()
        } else {
            read_lengths(&mut r, &meta, 321)?
        };
        let offset = read_lengths(&mut r, &meta, usize::from(head & 7) + 10)?;
        (
            Code::canonical(&first),
            Code::canonical(&second),
            Code::canonical(&offset),
        )
    } else if set < 6 {
        let s = usize::from(set - 1);
        let lens = |t: &[u8]| t.iter().map(|&x| i32::from(x)).collect::<Vec<_>>();
        (
            Code::canonical(&lens(M13_FIRST[s])),
            Code::canonical(&lens(M13_SECOND[s])),
            Code::canonical(&lens(M13_OFFSET[s])),
        )
    } else {
        return Err("bad method 13 header".into());
    };
    let mut out: Vec<u8> = Vec::with_capacity(len);
    let mut use_second = false;
    while out.len() < len {
        if r.over() {
            return Err(truncated());
        }
        let code = if use_second { &second } else { &first };
        let v = code.read(|| r.bit())?;
        if v < 0x100 {
            out.push(v as u8);
            use_second = false;
            continue;
        }
        use_second = true;
        let n = match v {
            0x100..=0x13D => usize::from(v) - 0x100 + 3,
            0x13E => r.bits(10) as usize + 65,
            0x13F => r.bits(15) as usize + 65,
            _ => break,
        };
        let bl = u32::from(offset.read(|| r.bit())?);
        let dist = match bl {
            0 => 1,
            1 => 2,
            _ => (1usize << (bl - 1)) + r.bits(bl - 1) as usize + 1,
        };
        for _ in 0..n {
            let b = if dist <= out.len() {
                out[out.len() - dist]
            } else {
                0
            };
            out.push(b);
        }
    }
    out.truncate(len);
    Ok(out)
}

fn reverse(code: u32, len: u32) -> u32 {
    (0..len).fold(0, |v, i| (v << 1) | ((code >> i) & 1))
}

fn read_lengths(r: &mut LsbBits<'_>, meta: &Code, n: usize) -> Result<Vec<i32>, String> {
    let mut lengths = vec![0i32; n];
    let mut length = 0i32;
    let mut i = 0;
    let set = |lengths: &mut Vec<i32>, i: &mut usize, l: i32| {
        if let Some(x) = lengths.get_mut(*i) {
            *x = l;
        }
        *i += 1;
    };
    while i < n {
        if r.over() {
            return Err(truncated());
        }
        match meta.read(|| r.bit())? {
            31 => length = -1,
            32 => length += 1,
            33 => length -= 1,
            34 => {
                if r.bit() == 1 {
                    set(&mut lengths, &mut i, length);
                }
            }
            35 => {
                for _ in 0..r.bits(3) + 2 {
                    set(&mut lengths, &mut i, length);
                }
            }
            36 => {
                for _ in 0..r.bits(6) + 10 {
                    set(&mut lengths, &mut i, length);
                }
            }
            v => length = i32::from(v) + 1,
        }
        set(&mut lengths, &mut i, length);
    }
    Ok(lengths)
}

// ---------------------------------------------------------------------------
// Method 15, Arsenic: an adaptive arithmetic coder carries a Burrows-Wheeler
// transformed, move-to-front coded block stream with run lengths of zeros;
// the output then has bzip2-style runs (four equal bytes and a count).

struct Model {
    inc: u32,
    limit: u32,
    total: u32,
    first: u32,
    freq: Vec<u32>,
}

impl Model {
    fn new(first: u32, last: u32, inc: u32, limit: u32) -> Model {
        let mut m = Model {
            inc,
            limit,
            total: 0,
            first,
            freq: vec![0; (last - first + 1) as usize],
        };
        m.reset();
        m
    }

    fn reset(&mut self) {
        self.total = self.inc * self.freq.len() as u32;
        self.freq.fill(self.inc);
    }

    fn bump(&mut self, i: usize) {
        self.freq[i] += self.inc;
        self.total += self.inc;
        if self.total > self.limit {
            self.total = 0;
            for f in &mut self.freq {
                *f = (*f + 1) >> 1;
                self.total += *f;
            }
        }
    }
}

const ARITH_BITS: u32 = 26;
const ONE: i64 = 1 << (ARITH_BITS - 1);
const HALF: i64 = 1 << (ARITH_BITS - 2);

struct Arith<'a> {
    r: MsbBits<'a>,
    range: i64,
    code: i64,
}

impl Arith<'_> {
    fn symbol(&mut self, m: &mut Model) -> Result<u32, String> {
        if self.r.over() {
            return Err(truncated());
        }
        let per = self.range / i64::from(m.total);
        if per == 0 {
            return Err("bad Arsenic data".into());
        }
        let target = self.code / per;
        let mut cum = 0i64;
        let mut n = 0;
        while n < m.freq.len() - 1 {
            if cum + i64::from(m.freq[n]) > target {
                break;
            }
            cum += i64::from(m.freq[n]);
            n += 1;
        }
        let size = i64::from(m.freq[n]);
        let low_incr = per * cum;
        self.code -= low_incr;
        if cum + size == i64::from(m.total) {
            self.range -= low_incr;
        } else {
            self.range = size * per;
        }
        while self.range <= HALF {
            self.range <<= 1;
            self.code = (self.code << 1) | i64::from(self.r.bit());
        }
        m.bump(n);
        Ok(m.first + n as u32)
    }

    /// `bits` symbols of a 0/1 model, the first the lowest bit.
    fn bits(&mut self, m: &mut Model, bits: u32) -> Result<u32, String> {
        let mut v = 0;
        for i in 0..bits {
            if self.symbol(m)? != 0 {
                v |= 1 << i;
            }
        }
        Ok(v)
    }
}

fn arsenic(src: &[u8], len: usize) -> Result<Vec<u8>, String> {
    let mut a = Arith {
        r: MsbBits { b: src, pos: 0 },
        range: ONE,
        code: 0,
    };
    a.code = i64::from(a.r.bits(ARITH_BITS));
    let mut initial = Model::new(0, 1, 1, 256);
    let mut selector = Model::new(0, 10, 8, 1024);
    let mut mtf_models = [
        Model::new(2, 3, 8, 1024),
        Model::new(4, 7, 4, 1024),
        Model::new(8, 15, 4, 1024),
        Model::new(16, 31, 4, 1024),
        Model::new(32, 63, 2, 1024),
        Model::new(64, 127, 2, 1024),
        Model::new(128, 255, 1, 1024),
    ];
    if a.bits(&mut initial, 8)? != u32::from(b'A') || a.bits(&mut initial, 8)? != u32::from(b's') {
        return Err("bad Arsenic header".into());
    }
    let block_bits = a.bits(&mut initial, 4)? + 9;
    let block_size = 1usize << block_bits;
    let mut end = a.symbol(&mut initial)? != 0;
    let mut out = Vec::with_capacity(len);
    let mut block = vec![0u8; block_size];
    let mut transform = vec![0u32; block_size];
    let mut stored_crc = None;
    while !end {
        let mut mtf: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut mtf_decode = |s: usize| {
            let v = mtf[s];
            mtf.copy_within(0..s, 1);
            mtf[0] = v;
            v
        };
        let randomized = a.symbol(&mut initial)? != 0;
        let mut index = a.bits(&mut initial, block_bits)? as usize;
        let mut n = 0usize;
        loop {
            let mut sel = a.symbol(&mut selector)?;
            if sel < 2 {
                let mut state = 1usize;
                let mut zeros = 0usize;
                while sel < 2 {
                    zeros += if sel == 0 { state } else { 2 * state };
                    state = state.checked_mul(2).ok_or("bad Arsenic data")?;
                    if zeros > block_size {
                        return Err("bad Arsenic data".into());
                    }
                    sel = a.symbol(&mut selector)?;
                }
                if n + zeros > block_size {
                    return Err("bad Arsenic data".into());
                }
                let v = mtf_decode(0);
                block[n..n + zeros].fill(v);
                n += zeros;
            }
            let sym = match sel {
                10 => break,
                2 => 1,
                _ => a.symbol(&mut mtf_models[sel as usize - 3])? as usize,
            };
            if n >= block_size {
                return Err("bad Arsenic data".into());
            }
            block[n] = mtf_decode(sym);
            n += 1;
        }
        if index >= n {
            return Err("bad Arsenic data".into());
        }
        selector.reset();
        for m in &mut mtf_models {
            m.reset();
        }
        if a.symbol(&mut initial)? != 0 {
            stored_crc = Some(a.bits(&mut initial, 32)?);
            end = true;
        }
        // The inverse transform.
        let mut counts = [0usize; 256];
        for &b in &block[..n] {
            counts[usize::from(b)] += 1;
        }
        let mut cum = [0usize; 256];
        let mut total = 0;
        for i in 0..256 {
            cum[i] = total;
            total += counts[i];
        }
        for (i, &b) in block[..n].iter().enumerate() {
            let b = usize::from(b);
            transform[cum[b]] = i as u32;
            cum[b] += 1;
        }
        // Undo the randomisation and the runs.
        let (mut count, mut last) = (0, 0u8);
        let (mut rand_i, mut rand_at) = (0usize, usize::from(ARSENIC_RANDOM[0]));
        for at in 0..n {
            index = transform[index] as usize;
            let mut byte = block[index];
            if randomized && rand_at == at {
                byte ^= 1;
                rand_i = (rand_i + 1) & 255;
                rand_at += usize::from(ARSENIC_RANDOM[rand_i]);
            }
            if count == 4 {
                count = 0;
                out.extend(std::iter::repeat_n(last, usize::from(byte)));
            } else {
                if byte == last {
                    count += 1;
                } else {
                    count = 1;
                    last = byte;
                }
                out.push(byte);
            }
        }
        if out.len() > len + block_size * 256 {
            break;
        }
    }
    if let Some(c) = stored_crc {
        if c != crc32(&out) {
            return Err("checksum mismatch (Arsenic)".into());
        }
    }
    out.truncate(len);
    Ok(out)
}

const ARSENIC_RANDOM: [u16; 256] = [
    0xee, 0x56, 0xf8, 0xc3, 0x9d, 0x9f, 0xae, 0x2c, 0xad, 0xcd, 0x24, 0x9d, 0xa6, 0x101, 0x18,
    0xb9, 0xa1, 0x82, 0x75, 0xe9, 0x9f, 0x55, 0x66, 0x6a, 0x86, 0x71, 0xdc, 0x84, 0x56, 0x96, 0x56,
    0xa1, 0x84, 0x78, 0xb7, 0x32, 0x6a, 0x3, 0xe3, 0x2, 0x11, 0x101, 0x8, 0x44, 0x83, 0x100, 0x43,
    0xe3, 0x1c, 0xf0, 0x86, 0x6a, 0x6b, 0xf, 0x3, 0x2d, 0x86, 0x17, 0x7b, 0x10, 0xf6, 0x80, 0x78,
    0x7a, 0xa1, 0xe1, 0xef, 0x8c, 0xf6, 0x87, 0x4b, 0xa7, 0xe2, 0x77, 0xfa, 0xb8, 0x81, 0xee, 0x77,
    0xc0, 0x9d, 0x29, 0x20, 0x27, 0x71, 0x12, 0xe0, 0x6b, 0xd1, 0x7c, 0xa, 0x89, 0x7d, 0x87, 0xc4,
    0x101, 0xc1, 0x31, 0xaf, 0x38, 0x3, 0x68, 0x1b, 0x76, 0x79, 0x3f, 0xdb, 0xc7, 0x1b, 0x36, 0x7b,
    0xe2, 0x63, 0x81, 0xee, 0xc, 0x63, 0x8b, 0x78, 0x38, 0x97, 0x9b, 0xd7, 0x8f, 0xdd, 0xf2, 0xa3,
    0x77, 0x8c, 0xc3, 0x39, 0x20, 0xb3, 0x12, 0x11, 0xe, 0x17, 0x42, 0x80, 0x2c, 0xc4, 0x92, 0x59,
    0xc8, 0xdb, 0x40, 0x76, 0x64, 0xb4, 0x55, 0x1a, 0x9e, 0xfe, 0x5f, 0x6, 0x3c, 0x41, 0xef, 0xd4,
    0xaa, 0x98, 0x29, 0xcd, 0x1f, 0x2, 0xa8, 0x87, 0xd2, 0xa0, 0x93, 0x98, 0xef, 0xc, 0x43, 0xed,
    0x9d, 0xc2, 0xeb, 0x81, 0xe9, 0x64, 0x23, 0x68, 0x1e, 0x25, 0x57, 0xde, 0x9a, 0xcf, 0x7f, 0xe5,
    0xba, 0x41, 0xea, 0xea, 0x36, 0x1a, 0x28, 0x79, 0x20, 0x5e, 0x18, 0x4e, 0x7c, 0x8e, 0x58, 0x7a,
    0xef, 0x91, 0x2, 0x93, 0xbb, 0x56, 0xa1, 0x49, 0x1b, 0x79, 0x92, 0xf3, 0x58, 0x4f, 0x52, 0x9c,
    0x2, 0x77, 0xaf, 0x2a, 0x8f, 0x49, 0xd0, 0x99, 0x4d, 0x98, 0x101, 0x60, 0x93, 0x100, 0x75,
    0x31, 0xce, 0x49, 0x20, 0x56, 0x57, 0xe2, 0xf5, 0x26, 0x2b, 0x8a, 0xbf, 0xde, 0xd0, 0x83, 0x34,
    0xf4, 0x17,
];

// Method 13's meta code (for code lengths sent in the stream), its codes
// given low bit first, and its five fixed code sets.

const M13_META_CODES: [u32; 37] = [
    0x5d8, 0x058, 0x040, 0x0c0, 0x000, 0x078, 0x02b, 0x014, 0x00c, 0x01c, 0x01b, 0x00b, 0x010,
    0x020, 0x038, 0x018, 0x0d8, 0xbd8, 0x180, 0x680, 0x380, 0xf80, 0x780, 0x480, 0x080, 0x280,
    0x3d8, 0xfd8, 0x7d8, 0x9d8, 0x1d8, 0x004, 0x001, 0x002, 0x007, 0x003, 0x008,
];

const M13_META_LENGTHS: [u32; 37] = [
    11, 8, 8, 8, 8, 7, 6, 5, 5, 5, 5, 6, 5, 6, 7, 7, 9, 12, 10, 11, 11, 12, 12, 11, 11, 11, 12, 12,
    12, 12, 12, 5, 2, 2, 3, 4, 5,
];

const M13_FIRST: [&[u8]; 5] = [
    &M13_FIRST_1,
    &M13_FIRST_2,
    &M13_FIRST_3,
    &M13_FIRST_4,
    &M13_FIRST_5,
];
const M13_SECOND: [&[u8]; 5] = [
    &M13_SECOND_1,
    &M13_SECOND_2,
    &M13_SECOND_3,
    &M13_SECOND_4,
    &M13_SECOND_5,
];
const M13_OFFSET: [&[u8]; 5] = [
    &[5, 6, 3, 3, 3, 3, 3, 3, 3, 4, 6],
    &[5, 6, 4, 4, 3, 3, 3, 3, 3, 4, 4, 4, 6],
    &[6, 7, 4, 4, 3, 3, 3, 3, 3, 4, 4, 4, 5, 7],
    &[3, 6, 5, 4, 2, 3, 3, 3, 4, 4, 6],
    &[6, 7, 7, 6, 4, 3, 2, 2, 3, 3, 6],
];

include!("stuffit_tables.rs");

#[cfg(test)]
mod test_encoders;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crcs_match_their_standard_check_values() {
        assert_eq!(crc16_arc(b"123456789"), 0xBB3D);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn rle90_runs_and_escapes() {
        assert_eq!(
            rle90(&[1, 0x90, 4, 2, 0x90, 0, 3], 8).unwrap(),
            [1, 1, 1, 1, 2, 0x90, 3]
        );
    }

    #[test]
    fn method13_fixed_tables_have_the_right_sizes_and_are_complete_codes() {
        for s in 0..5 {
            assert_eq!(M13_FIRST[s].len(), 321);
            assert_eq!(M13_SECOND[s].len(), 321);
            for t in [M13_FIRST[s], M13_SECOND[s], M13_OFFSET[s]] {
                // Kraft sum of a complete prefix code is exactly 1.
                let k: f64 = t.iter().map(|&l| 0.5f64.powi(i32::from(l))).sum();
                assert!((k - 1.0).abs() < 1e-9, "set {s}: {k}");
            }
        }
        let k: f64 = M13_META_LENGTHS
            .iter()
            .map(|&l| 0.5f64.powi(l as i32))
            .sum();
        assert!((k - 1.0).abs() < 1e-9);
    }

    #[test]
    fn lzw_decodes_a_compress_stream() {
        // "ABABABA": A, B, AB(257... in block mode the first free code is
        // 257), ABA (the KwKwK case).
        let codes = [65u32, 66, 257, 259];
        let mut bits = Vec::new();
        for c in codes {
            for i in 0..9 {
                bits.push((c >> i) & 1);
            }
        }
        let mut bytes = vec![0u8; bits.len().div_ceil(8)];
        for (i, b) in bits.iter().enumerate() {
            bytes[i / 8] |= (*b as u8) << (i % 8);
        }
        assert_eq!(lzw(&bytes, 7).unwrap(), b"ABABABA");
    }

    #[test]
    fn not_an_archive_is_refused() {
        assert!(!is_stuffit(b"hello"));
        assert!(expand(&[0; 200]).is_err());
    }

    /// What goes into a StuffIt 5 archive made by [`sit5_archive`].
    enum Sit5 {
        /// Name, type, creator, Finder flags, data, resource fork, method.
        File(&'static [u8], [u8; 4], [u8; 4], u16, Vec<u8>, Vec<u8>, u8),
        Folder(&'static [u8], Vec<Sit5>),
    }

    /// A fork packed with `method` (0 stored, 2 LZW, 13 LZSS and Huffman
    /// with the fixed code set 2, 15 Arsenic): (packed, CRC-16).
    fn pack(fork: &[u8], method: u8) -> (Vec<u8>, u16) {
        use super::test_encoders::{arsenic_encode, method13_encode, M13Codes};
        let packed = match method {
            0 => fork.to_vec(),
            2 => crate::sit_write::lzw(fork),
            13 => method13_encode(fork, &M13Codes::Fixed(2)),
            15 => arsenic_encode(fork, 12, &[true]),
            _ => unreachable!("methods 0, 2, 13 and 15 are written here"),
        };
        (packed, crc16_arc(fork))
    }

    /// A StuffIt 5 archive as the reader takes it: the 100-byte header,
    /// then entries (`A5A5A5A5`, version 1), each folder's entries after
    /// it and pointing back at it, each file's resource fork before its data.
    fn sit5_archive(root: &[Sit5]) -> Vec<u8> {
        fn entries(out: &mut Vec<u8>, items: &[Sit5], parent: u32) {
            for item in items {
                let offs = out.len();
                let (name, dir) = match item {
                    Sit5::File(n, ..) => (*n, false),
                    Sit5::Folder(n, _) => (*n, true),
                };
                let mut h = vec![0u8; 46];
                h[0..4].copy_from_slice(&0xA5A5_A5A5u32.to_be_bytes());
                h[4] = 1;
                let hsize = 46 + 2 + name.len();
                h[6..8].copy_from_slice(&(hsize as u16).to_be_bytes());
                h[9] = if dir { 0x40 } else { 0 };
                h[10..14].copy_from_slice(&3_000_000_000u32.to_be_bytes());
                h[14..18].copy_from_slice(&3_000_000_100u32.to_be_bytes());
                h[26..30].copy_from_slice(&parent.to_be_bytes());
                h[30..32].copy_from_slice(&(name.len() as u16).to_be_bytes());
                match item {
                    Sit5::Folder(_, children) => {
                        out.extend_from_slice(&h);
                        out.extend_from_slice(&(children.len() as u16).to_be_bytes());
                        out.extend_from_slice(name);
                        out.extend_from_slice(&[0; 4]); // no resource fork
                        out.extend_from_slice(&[0; 10 + 22]);
                        entries(out, children, offs as u32);
                    }
                    Sit5::File(_, ty, cr, flags, data, rsrc, method) => {
                        let (d, dcrc) = pack(data, *method);
                        let (r, rcrc) = pack(rsrc, *method);
                        h[34..38].copy_from_slice(&(data.len() as u32).to_be_bytes());
                        h[38..42].copy_from_slice(&(d.len() as u32).to_be_bytes());
                        h[42..44].copy_from_slice(&dcrc.to_be_bytes());
                        out.extend_from_slice(&h);
                        out.extend_from_slice(&[*method, 0]);
                        out.extend_from_slice(name);
                        let has_rsrc = u16::from(!rsrc.is_empty());
                        out.extend_from_slice(&has_rsrc.to_be_bytes());
                        out.extend_from_slice(&[0; 2]);
                        out.extend_from_slice(ty);
                        out.extend_from_slice(cr);
                        out.extend_from_slice(&flags.to_be_bytes());
                        out.extend_from_slice(&[0; 22]);
                        if !rsrc.is_empty() {
                            out.extend_from_slice(&(rsrc.len() as u32).to_be_bytes());
                            out.extend_from_slice(&(r.len() as u32).to_be_bytes());
                            out.extend_from_slice(&rcrc.to_be_bytes());
                            out.extend_from_slice(&[0, 0, *method, 0]);
                            out.extend_from_slice(&r);
                        }
                        out.extend_from_slice(&d);
                    }
                }
            }
        }
        let mut out = vec![0u8; 100];
        out[..16].copy_from_slice(SIT5_TEXT);
        out[16..20].copy_from_slice(b"2001");
        out[20..20 + SIT5_TAIL.len()].copy_from_slice(SIT5_TAIL);
        out[82] = 5;
        out[92..94].copy_from_slice(&(root.len() as u16).to_be_bytes());
        out[94..98].copy_from_slice(&100u32.to_be_bytes());
        entries(&mut out, root, 0);
        out
    }

    /// StuffIt 5 archives made here: folders inside folders, both forks,
    /// stored and LZW, come out with their names, types, flags and bytes,
    /// and a damaged fork fails its checksum.
    #[test]
    fn stuffit_5_archives_made_here_expand() {
        let app: Vec<u8> = b"Generated ".repeat(3000);
        let code: Vec<u8> = (0..12_000u32).map(|i| (i % 253) as u8).collect();
        let archive = sit5_archive(&[
            Sit5::Folder(
                b"Game 1.0",
                vec![
                    Sit5::File(
                        b"Game",
                        *b"APPL",
                        *b"GAME",
                        0x2000,
                        app.clone(),
                        code.clone(),
                        2,
                    ),
                    Sit5::Folder(
                        b"Levels",
                        vec![
                            Sit5::File(b"Level 1", *b"LEVL", *b"GAME", 0, vec![7; 900], vec![], 0),
                            Sit5::File(
                                b"Level 2",
                                *b"LEVL",
                                *b"GAME",
                                0,
                                app[..2500].to_vec(),
                                vec![],
                                15,
                            ),
                            Sit5::File(
                                b"Level 3",
                                *b"LEVL",
                                *b"GAME",
                                0,
                                code[..4000].to_vec(),
                                vec![],
                                13,
                            ),
                        ],
                    ),
                ],
            ),
            Sit5::File(
                b"Read Me",
                *b"TEXT",
                *b"ttxt",
                0,
                b"Hello".to_vec(),
                vec![],
                0,
            ),
        ]);
        assert!(is_stuffit(&archive));
        let tree = expand(&archive).unwrap();
        assert_eq!(tree.counts(), (5, 2));
        assert_eq!(tree.files[0].name, "Read Me");
        assert_eq!(tree.files[0].data, b"Hello");
        let game = &tree.dirs[0];
        assert_eq!(game.name, "Game 1.0");
        let f = &game.files[0];
        assert_eq!(
            (f.name.as_str(), f.file_type, f.creator),
            ("Game", *b"APPL", *b"GAME")
        );
        assert_eq!(f.flags, 0x2000);
        assert_eq!((f.created, f.modified), (3_000_000_000, 3_000_000_100));
        assert_eq!((f.data == app, f.rsrc == code), (true, true));
        let levels = &game.dirs[0].files;
        assert_eq!(levels[0].data, vec![7; 900]);
        assert_eq!(
            (levels[1].name.as_str(), &levels[1].data[..]),
            ("Level 2", &app[..2500])
        );
        assert_eq!(
            (levels[2].name.as_str(), &levels[2].data[..]),
            ("Level 3", &code[..4000])
        );
        // One byte of the stored data fork changed: the checksum says so.
        let mut bad = archive.clone();
        let at = bad.windows(5).rposition(|w| w == b"Hello").unwrap();
        bad[at] = b'J';
        assert!(expand(&bad).unwrap_err().contains("checksum"));
    }

    /// The games in `disks/games` (StuffIt 5, Arsenic): every file comes out
    /// and passes its checksum.
    #[test]
    fn real_archives_expand() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../disks/games");
        for (image, files) in [
            ("CannonFodder.dsk", 1usize),
            ("Continuum.dsk", 6),
            ("CapnMagneto2168k.dsk", 9),
        ] {
            let Ok(bytes) = crate::fixtures::read(dir.join(image)) else {
                continue;
            };
            let vol = crate::hfs_read::Volume::open(&bytes).expect(image);
            let e = vol
                .entries()
                .iter()
                .find(|e| !e.dir && is_stuffit(&vol.read(e, false).unwrap_or_default()))
                .expect("an archive");
            let tree =
                expand(&vol.read(e, false).unwrap()).unwrap_or_else(|x| panic!("{image}: {x}"));
            assert_eq!(tree.counts().0, files, "{image}");
        }
    }
}
