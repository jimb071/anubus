//! ISO 9660 CD volumes, read (and a small writer for tests and blank
//! CDs): pure ISO discs, and the ISO side of Mac/PC hybrid discs whose HFS
//! volume is in a partition (or at the start) and whose ISO volume
//! descriptors are at byte 32,768.
//!
//! Names come from the best source the disc has:
//! - **Rock Ridge** (`NM` entries in the System Use area, after an `SP`
//!   entry in the root's `.` record; `CE` continuation areas followed);
//! - else **Joliet** (a supplementary descriptor with escape `%/@`, `%/C`
//!   or `%/E`: UCS-2 big-endian names), unless the primary tree carries
//!   Apple's extensions (below), which Joliet trees don't;
//! - else the plain ISO name, `;1` and a trailing `.` taken off.
//!
//! Apple's ISO 9660 extensions are read from the primary tree: an `AA`
//! entry (14 bytes, version 2: type, creator, Finder flags) and
//! *associated files* (flag bit 2, the record before the file of the same
//! name), which hold resource forks.
//!
//! Directory records (all both-endian; the little-endian half read):
//! length 0, extent 2, size 10, date 18 (7 bytes: years since 1900,
//! month, day, hour, minute, second, offset from GMT in 15 minutes),
//! flags 25 (bit 1 directory, bit 2 associated, bit 7 more extents
//! follow), name length 32, name 33, then (after a pad byte when the name
//! length is even) the System Use area. A record never crosses a sector:
//! a zero length byte means the rest of the sector is unused.

use crate::hfs_read::Disk;
use crate::hfs_tree::{TreeDir, TreeFile};

pub const SECTOR: u64 = 2048;
/// The first volume descriptor's offset.
pub const DESCRIPTORS: u64 = 16 * SECTOR;

/// Where names came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    Iso,
    Joliet,
    RockRidge,
}

impl Names {
    pub fn label(self) -> &'static str {
        match self {
            Names::Iso => "ISO 9660",
            Names::Joliet => "ISO 9660, Joliet names",
            Names::RockRidge => "ISO 9660, Rock Ridge names",
        }
    }
}

/// A folder or file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IsoEntry {
    /// The root is 2; the rest are numbered from 16 in the order read.
    pub id: u32,
    pub parent: u32,
    pub name: String,
    pub dir: bool,
    /// (first block, bytes) of each extent of the data.
    pub extents: Vec<(u64, u64)>,
    pub size: u64,
    /// The resource fork (an associated file), likewise.
    pub rsrc: Vec<(u64, u64)>,
    pub rsrc_size: u64,
    /// From an Apple `AA` entry, else zeros.
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    pub finder_flags: u16,
    /// Unix time.
    pub modified: i64,
}

/// An ISO 9660 volume's tree.
#[derive(Clone, Debug)]
pub struct IsoVolume {
    pub name: String,
    pub names: Names,
    pub block_size: u64,
    pub blocks: u64,
    pub created: i64,
    pub modified: i64,
    pub entries: Vec<IsoEntry>,
}

fn le32(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 4).map_or(0, |s| {
        u64::from(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    })
}

fn le16(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 2)
        .map_or(0, |s| u64::from(u16::from_le_bytes([s[0], s[1]])))
}

/// Days from 1970-01-01 to a civil date.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A directory record's 7-byte date, as Unix time.
fn record_time(b: &[u8]) -> i64 {
    if b.len() < 7 || b[1] == 0 {
        return 0;
    }
    let t = days(1900 + i64::from(b[0]), i64::from(b[1]), i64::from(b[2])) * 86_400
        + i64::from(b[3]) * 3600
        + i64::from(b[4]) * 60
        + i64::from(b[5]);
    t - i64::from(b[6] as i8) * 900
}

/// A descriptor's 17-byte date ("YYYYMMDDHHMMSScc" and the offset).
fn descriptor_time(b: &[u8]) -> i64 {
    let n = |r: std::ops::Range<usize>| -> i64 {
        std::str::from_utf8(&b[r])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    };
    if b.len() < 17 || n(0..4) == 0 {
        return 0;
    }
    days(n(0..4), n(4..6), n(6..8)) * 86_400 + n(8..10) * 3600 + n(10..12) * 60 + n(12..14)
        - i64::from(b[16] as i8) * 900
}

fn ucs2(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_be_bytes(c))
        .collect();
    String::from_utf16_lossy(&units)
}

/// The volume descriptors at `start`: (primary, Joliet supplementary).
fn descriptors(disk: &dyn Disk, start: u64) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let mut primary = None;
    let mut joliet = None;
    for i in 0..32 {
        let d = disk.read(start + DESCRIPTORS + i * SECTOR, SECTOR as usize)?;
        if &d[1..6] != b"CD001" {
            break;
        }
        match d[0] {
            1 if primary.is_none() => primary = Some(d),
            2 if matches!(&d[88..91], b"%/@" | b"%/C" | b"%/E") => joliet = Some(d),
            255 => break,
            _ => {}
        }
    }
    primary.map(|p| (p, joliet))
}

/// Is there an ISO 9660 volume at `start`?
pub fn is_iso(disk: &dyn Disk, start: u64) -> bool {
    disk.read(start + DESCRIPTORS, 6)
        .is_some_and(|d| d[0] == 1 && &d[1..6] == b"CD001")
}

/// One directory record, as read.
struct Record {
    extent: u64,
    size: u64,
    flags: u8,
    name: Vec<u8>,
    time: i64,
    /// The System Use area.
    su: Vec<u8>,
}

fn records(disk: &dyn Disk, start: u64, bs: u64, extent: u64, size: u64) -> Vec<Record> {
    let mut out = Vec::new();
    let Some(data) = disk.read(start + extent * bs, size.min(16 << 20) as usize) else {
        return out;
    };
    let mut at = 0usize;
    while at < data.len() {
        let len = usize::from(data[at]);
        if len == 0 {
            // On to the next sector.
            at = (at / SECTOR as usize + 1) * SECTOR as usize;
            continue;
        }
        let Some(r) = data.get(at..at + len) else {
            break;
        };
        if len < 34 {
            break;
        }
        let nlen = usize::from(r[32]);
        let name = r.get(33..33 + nlen).unwrap_or(&[]).to_vec();
        let su_at = 33 + nlen + usize::from(nlen.is_multiple_of(2));
        out.push(Record {
            extent: le32(r, 2),
            size: le32(r, 10),
            flags: r[25],
            name,
            time: record_time(&r[18..25]),
            su: r.get(su_at..).unwrap_or(&[]).to_vec(),
        });
        at += len;
    }
    out
}

/// System Use entries (signature, data after the 4-byte header), `CE`
/// continuation areas followed.
fn su_entries(
    disk: &dyn Disk,
    start: u64,
    bs: u64,
    su: &[u8],
    skip: usize,
) -> Vec<([u8; 2], Vec<u8>)> {
    let mut out = Vec::new();
    let mut area = su.get(skip..).unwrap_or(&[]).to_vec();
    for _ in 0..16 {
        let mut next = None;
        let mut at = 0;
        while at + 4 <= area.len() {
            let len = usize::from(area[at + 2]);
            if len < 4 || at + len > area.len() {
                break;
            }
            let sig = [area[at], area[at + 1]];
            let body = area[at + 4..at + len].to_vec();
            if &sig == b"CE" && body.len() >= 24 {
                next = Some((le32(&body, 0), le32(&body, 8), le32(&body, 16)));
            } else if &sig == b"ST" {
                break;
            } else {
                out.push((sig, body));
            }
            at += len;
        }
        match next.and_then(|(b, o, l)| disk.read(start + b * bs + o, l.min(65536) as usize)) {
            Some(a) => area = a,
            None => break,
        }
    }
    out
}

fn plain_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw).into_owned();
    let s = s.split(';').next().unwrap_or("").to_string();
    s.strip_suffix('.').map(str::to_string).unwrap_or(s)
}

/// Read the ISO 9660 volume at `start`.
pub fn read(disk: &dyn Disk, start: u64) -> Result<IsoVolume, String> {
    let (pvd, joliet) = descriptors(disk, start).ok_or("no ISO 9660 volume descriptor at 32 KB")?;
    let bs = match le16(&pvd, 128) {
        0 => SECTOR,
        n => n,
    };
    let root = |d: &[u8]| (le32(d, 156 + 2), le32(d, 156 + 10));
    let (root_extent, root_size) = root(&pvd);
    // Rock Ridge: an SP entry in the root's "." record.
    let dot = records(disk, start, bs, root_extent, root_size.min(SECTOR));
    let rr_skip = dot.first().and_then(|d| {
        let s = &d.su;
        (s.len() >= 7 && &s[0..2] == b"SP" && s[4] == 0xBE && s[5] == 0xEF)
            .then(|| usize::from(s[6]))
    });
    let mut vol = IsoVolume {
        name: String::from_utf8_lossy(&pvd[40..72]).trim_end().to_string(),
        names: Names::Iso,
        block_size: bs,
        blocks: le32(&pvd, 80),
        created: descriptor_time(&pvd[813..830]),
        modified: descriptor_time(&pvd[830..847]),
        entries: Vec::new(),
    };
    // The Joliet volume name keeps its case and spaces.
    if let Some(j) = &joliet {
        let name = ucs2(&j[40..72]).trim_end_matches([' ', '\0']).to_string();
        if !name.is_empty() {
            vol.name = name;
        }
    }
    let primary = walk(disk, start, bs, root_extent, root_size, rr_skip, false);
    let apple = primary
        .iter()
        .any(|e| !e.rsrc.is_empty() || e.file_type != [0; 4]);
    vol.entries = match (&joliet, rr_skip) {
        (_, Some(_)) => {
            vol.names = Names::RockRidge;
            primary
        }
        (Some(j), None) if !apple => {
            vol.names = Names::Joliet;
            let (e, s) = root(j);
            walk(disk, start, bs, e, s, None, true)
        }
        _ => primary,
    };
    let root_time = vol.modified;
    vol.entries.insert(
        0,
        IsoEntry {
            id: 2,
            parent: 1,
            name: vol.name.clone(),
            dir: true,
            extents: Vec::new(),
            size: 0,
            rsrc: Vec::new(),
            rsrc_size: 0,
            file_type: [0; 4],
            creator: [0; 4],
            finder_flags: 0,
            modified: root_time,
        },
    );
    Ok(vol)
}

/// An associated file waiting for its file: (name as recorded, extents,
/// total bytes).
type Pending = (Vec<u8>, Vec<(u64, u64)>, u64);

/// Every folder and file under the root, breadth first.
fn walk(
    disk: &dyn Disk,
    start: u64,
    bs: u64,
    root_extent: u64,
    root_size: u64,
    rr: Option<usize>,
    joliet: bool,
) -> Vec<IsoEntry> {
    let mut out: Vec<IsoEntry> = Vec::new();
    let mut queue = std::collections::VecDeque::from([(2u32, root_extent, root_size)]);
    let mut seen = std::collections::HashSet::from([root_extent]);
    let mut next_id = 16u32;
    while let Some((dir_id, extent, size)) = queue.pop_front() {
        let mut pending_rsrc: Option<Pending> = None;
        let mut last_file: Option<usize> = None;
        for r in records(disk, start, bs, extent, size) {
            if r.name == [0] || r.name == [1] {
                continue;
            }
            let mut name = if joliet {
                let n = ucs2(&r.name);
                n.split(';').next().unwrap_or("").to_string()
            } else {
                plain_name(&r.name)
            };
            let (mut ftype, mut creator, mut fflags) = ([0u8; 4], [0u8; 4], 0u16);
            let mut relocated = false;
            if !joliet {
                let mut nm = String::new();
                let mut has_nm = false;
                for (sig, body) in su_entries(disk, start, bs, &r.su, rr.unwrap_or(0)) {
                    match &sig {
                        b"NM" if rr.is_some() && !body.is_empty() => {
                            // Flags: bit 1 ".", bit 2 "..".
                            if body[0] & 6 == 0 {
                                nm.push_str(&String::from_utf8_lossy(&body[1..]));
                                has_nm = true;
                            }
                        }
                        b"RE" if rr.is_some() => relocated = true,
                        b"AA" if body.len() >= 10 => {
                            ftype.copy_from_slice(&body[0..4]);
                            creator.copy_from_slice(&body[4..8]);
                            fflags = u16::from_be_bytes([body[8], body[9]]);
                        }
                        _ => {}
                    }
                }
                if has_nm {
                    name = nm;
                }
            }
            if relocated {
                continue;
            }
            let dir = r.flags & 2 != 0;
            // An associated file: the next file of that name's resource fork.
            if r.flags & 4 != 0 && !dir {
                match &mut pending_rsrc {
                    Some((n, ext, total)) if *n == r.name => {
                        ext.push((r.extent, r.size));
                        *total += r.size;
                    }
                    _ => pending_rsrc = Some((r.name.clone(), vec![(r.extent, r.size)], r.size)),
                }
                continue;
            }
            // More extents of the file before.
            if let Some(i) = last_file {
                let e = &mut out[i];
                if !dir && e.name == name && records_more(e) && e.extents.len() < 4096 {
                    e.extents.push((r.extent, r.size));
                    e.size += r.size;
                    if r.flags & 0x80 == 0 {
                        e.finder_flags &= !MORE;
                    }
                    continue;
                }
            }
            let (rsrc, rsrc_size) = match pending_rsrc.take() {
                Some((n, ext, total)) if n == r.name => (ext, total),
                _ => (Vec::new(), 0),
            };
            let id = next_id;
            next_id += 1;
            if dir {
                if seen.insert(r.extent) && out.len() < 1_000_000 {
                    queue.push_back((id, r.extent, r.size));
                }
                last_file = None;
            }
            out.push(IsoEntry {
                id,
                parent: dir_id,
                name,
                dir,
                extents: if dir {
                    Vec::new()
                } else {
                    vec![(r.extent, r.size)]
                },
                size: if dir { 0 } else { r.size },
                rsrc,
                rsrc_size,
                file_type: ftype,
                creator,
                // MORE marks "more extents follow" while reading.
                finder_flags: fflags | if !dir && r.flags & 0x80 != 0 { MORE } else { 0 },
                modified: r.time,
            });
            if !dir {
                last_file = Some(out.len() - 1);
            }
        }
    }
    for e in &mut out {
        e.finder_flags &= !MORE;
    }
    out
}

/// Not a Finder flag: "more extents follow", while reading (bit 1 is
/// reserved in the Finder flags, and cleared before they are returned).
const MORE: u16 = 1 << 1;

fn records_more(e: &IsoEntry) -> bool {
    e.finder_flags & MORE != 0
}

// -- Writing --

/// A d-character name for the primary tree: upper case, `A-Z 0-9 _`, at
/// most 30 characters (with the extension), unique in its folder.
fn iso_name(name: &str, dir: bool, taken: &mut std::collections::HashSet<String>) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| c.to_ascii_uppercase())
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !dir && !s.is_empty() && e.len() <= 3 => (clean(s), clean(e)),
        _ => (clean(name), String::new()),
    };
    let stem: String = stem.chars().take(26).collect();
    for n in 0.. {
        let s = if n == 0 {
            stem.clone()
        } else {
            format!("{}_{n}", &stem[..stem.len().min(22)])
        };
        let full = if ext.is_empty() {
            s
        } else {
            format!("{s}.{ext}")
        };
        if taken.insert(full.clone()) {
            return full;
        }
    }
    unreachable!()
}

/// One record as written.
fn record(extent: u32, size: u32, flags: u8, name: &[u8], su: &[u8]) -> Vec<u8> {
    let pad = usize::from(name.len().is_multiple_of(2));
    let mut len = 33 + name.len() + pad + su.len();
    len += len % 2;
    let mut r = vec![0u8; len];
    r[0] = len as u8;
    r[2..6].copy_from_slice(&extent.to_le_bytes());
    r[6..10].copy_from_slice(&extent.to_be_bytes());
    r[10..14].copy_from_slice(&size.to_le_bytes());
    r[14..18].copy_from_slice(&size.to_be_bytes());
    // 2000-01-01 00:00 GMT.
    r[18..25].copy_from_slice(&[100, 1, 1, 0, 0, 0, 0]);
    r[25] = flags;
    r[28..30].copy_from_slice(&1u16.to_le_bytes());
    r[30..32].copy_from_slice(&1u16.to_be_bytes());
    r[32] = name.len() as u8;
    r[33..33 + name.len()].copy_from_slice(name);
    let su_at = 33 + name.len() + pad;
    r[su_at..su_at + su.len()].copy_from_slice(su);
    r
}

fn both32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    b[o + 4..o + 8].copy_from_slice(&v.to_be_bytes());
}

fn both16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
    b[o + 2..o + 4].copy_from_slice(&v.to_be_bytes());
}

/// How [`build`] names things.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Rock Ridge `NM` names in the primary tree.
    pub rock_ridge: bool,
    /// A Joliet tree beside the primary one.
    pub joliet: bool,
    /// Apple's `AA` entries and resource forks as associated files.
    pub apple: bool,
}

struct Child<'a> {
    name: String,
    dir: Option<usize>,
    file: Option<&'a TreeFile>,
}

/// Write an ISO 9660 volume of `tree`, preceded by `system` (at most 32 KB,
/// the system area: a partition map or an HFS volume's first blocks on a
/// hybrid). Files keep their data forks; with `apple`, type, creator and
/// resource forks too.
pub fn build(name: &str, tree: &TreeDir, opts: Options, system: &[u8]) -> Vec<u8> {
    // The folders, breadth first, each with its children.
    let mut dirs: Vec<(&TreeDir, usize)> = vec![(tree, 0)];
    let mut i = 0;
    while i < dirs.len() {
        let d = dirs[i].0;
        for sub in &d.dirs {
            dirs.push((sub, i));
        }
        i += 1;
    }
    let children: Vec<Vec<Child<'_>>> = dirs
        .iter()
        .map(|(d, _)| {
            let mut c: Vec<Child<'_>> = d
                .dirs
                .iter()
                .map(|s| Child {
                    name: s.name.clone(),
                    dir: Some(
                        dirs.iter()
                            .position(|(x, _)| std::ptr::eq(*x, s))
                            .unwrap_or(0),
                    ),
                    file: None,
                })
                .chain(d.files.iter().map(|f| Child {
                    name: f.name.clone(),
                    dir: None,
                    file: Some(f),
                }))
                .collect();
            c.sort_by(|a, b| a.name.cmp(&b.name));
            c
        })
        .collect();
    // ISO names per folder.
    let iso: Vec<Vec<String>> = children
        .iter()
        .map(|cs| {
            let mut taken = std::collections::HashSet::new();
            cs.iter()
                .map(|c| iso_name(&c.name, c.dir.is_some(), &mut taken))
                .collect()
        })
        .collect();
    let su_of = |c: &Child<'_>| -> Vec<u8> {
        let mut su = Vec::new();
        if opts.rock_ridge {
            let n = c.name.as_bytes();
            let n = &n[..n.len().min(250)];
            su.extend_from_slice(&[b'N', b'M', (5 + n.len()) as u8, 1, 0]);
            su.extend_from_slice(n);
        }
        if let (true, Some(f)) = (opts.apple, c.file) {
            su.extend_from_slice(&[b'A', b'A', 14, 2]);
            su.extend_from_slice(&f.file_type);
            su.extend_from_slice(&f.creator);
            su.extend_from_slice(&f.flags.to_be_bytes());
        }
        su
    };
    let root_su: Vec<u8> = if opts.rock_ridge {
        vec![b'S', b'P', 7, 1, 0xBE, 0xEF, 0]
    } else {
        Vec::new()
    };
    let joliet_name = |s: &str, dir: bool| -> Vec<u8> {
        let mut n: Vec<u8> = s
            .encode_utf16()
            .take(64)
            .flat_map(u16::to_be_bytes)
            .collect();
        if !dir {
            n.extend_from_slice(&[0, b';', 0, b'1']);
        }
        n
    };
    // Directory sizes (records never cross a sector).
    let fit = |sizes: &[usize]| -> u64 {
        let mut sectors = 1u64;
        let mut used = 0usize;
        for &s in sizes {
            if used + s > SECTOR as usize {
                sectors += 1;
                used = 0;
            }
            used += s;
        }
        sectors
    };
    let rec_len = |nlen: usize, su: usize| {
        let l = 33 + nlen + usize::from(nlen.is_multiple_of(2)) + su;
        l + l % 2
    };
    let dir_sectors = |joliet: bool| -> Vec<u64> {
        children
            .iter()
            .enumerate()
            .map(|(di, cs)| {
                let mut sizes = vec![
                    rec_len(1, if di == 0 && !joliet { root_su.len() } else { 0 }),
                    rec_len(1, 0),
                ];
                for (ci, c) in cs.iter().enumerate() {
                    if joliet {
                        sizes.push(rec_len(joliet_name(&c.name, c.dir.is_some()).len(), 0));
                    } else {
                        let l = rec_len(
                            iso[di][ci].len() + if c.dir.is_some() { 0 } else { 2 },
                            su_of(c).len(),
                        );
                        if c.file.is_some_and(|f| opts.apple && !f.rsrc.is_empty()) {
                            sizes.push(l);
                        }
                        sizes.push(l);
                    }
                }
                fit(&sizes)
            })
            .collect()
    };
    let p_sectors = dir_sectors(false);
    let j_sectors = if opts.joliet {
        dir_sectors(true)
    } else {
        Vec::new()
    };
    // Layout: system area, descriptors, path tables, directories, files.
    let n_desc = 2 + u64::from(opts.joliet);
    let path_table = |joliet: bool, big: bool, extents: &[u64]| -> Vec<u8> {
        let mut t = Vec::new();
        for (di, (d, parent)) in dirs.iter().enumerate() {
            let id: Vec<u8> = if di == 0 {
                vec![0]
            } else if joliet {
                joliet_name(&d.name, true)
            } else {
                let p = dirs[di].1;
                let ci = children[p]
                    .iter()
                    .position(|c| c.dir == Some(di))
                    .unwrap_or(0);
                iso[p][ci].as_bytes().to_vec()
            };
            t.push(id.len() as u8);
            t.push(0);
            let e = extents.get(di).copied().unwrap_or(0) as u32;
            let p = (*parent + 1) as u16;
            if big {
                t.extend_from_slice(&e.to_be_bytes());
                t.extend_from_slice(&p.to_be_bytes());
            } else {
                t.extend_from_slice(&e.to_le_bytes());
                t.extend_from_slice(&p.to_le_bytes());
            }
            t.extend_from_slice(&id);
            if id.len() % 2 == 1 {
                t.push(0);
            }
        }
        t
    };
    let pt_len = path_table(false, false, &[])
        .len()
        .max(path_table(true, false, &[]).len());
    let pt_sectors = (pt_len as u64).div_ceil(SECTOR).max(1);
    let mut next = 16 + n_desc;
    let mut alloc = |n: u64| {
        let at = next;
        next += n;
        at
    };
    let tables: Vec<u64> = (0..if opts.joliet { 4 } else { 2 })
        .map(|_| alloc(pt_sectors))
        .collect();
    let p_ext: Vec<u64> = p_sectors.iter().map(|&n| alloc(n)).collect();
    let j_ext: Vec<u64> = j_sectors.iter().map(|&n| alloc(n)).collect();
    // Files: (folder, child) -> (data extent, rsrc extent).
    let mut file_at = std::collections::HashMap::new();
    for (di, cs) in children.iter().enumerate() {
        for (ci, c) in cs.iter().enumerate() {
            if let Some(f) = c.file {
                let d = alloc((f.data.len() as u64).div_ceil(SECTOR));
                let r = if opts.apple && !f.rsrc.is_empty() {
                    alloc((f.rsrc.len() as u64).div_ceil(SECTOR))
                } else {
                    0
                };
                file_at.insert((di, ci), (d, r));
            }
        }
    }
    let total = next;
    let mut img = vec![0u8; (total * SECTOR) as usize];
    img[..system.len().min(DESCRIPTORS as usize)]
        .copy_from_slice(&system[..system.len().min(DESCRIPTORS as usize)]);
    // Directories.
    let write_dirs = |img: &mut Vec<u8>, joliet: bool, ext: &[u64], sectors: &[u64]| {
        for (di, cs) in children.iter().enumerate() {
            let parent = dirs[di].1;
            let mut recs = vec![
                record(
                    ext[di] as u32,
                    (sectors[di] * SECTOR) as u32,
                    2,
                    &[0],
                    if di == 0 && !joliet { &root_su } else { &[] },
                ),
                record(
                    ext[parent] as u32,
                    (sectors[parent] * SECTOR) as u32,
                    2,
                    &[1],
                    &[],
                ),
            ];
            for (ci, c) in cs.iter().enumerate() {
                let name: Vec<u8> = if joliet {
                    joliet_name(&c.name, c.dir.is_some())
                } else if c.dir.is_some() {
                    iso[di][ci].as_bytes().to_vec()
                } else {
                    format!("{};1", iso[di][ci]).into_bytes()
                };
                let su = if joliet { Vec::new() } else { su_of(c) };
                match (c.dir, c.file) {
                    (Some(sub), _) => recs.push(record(
                        ext[sub] as u32,
                        (sectors[sub] * SECTOR) as u32,
                        2,
                        &name,
                        &su,
                    )),
                    (None, Some(f)) => {
                        let (d, r) = file_at[&(di, ci)];
                        if r != 0 && !joliet {
                            recs.push(record(r as u32, f.rsrc.len() as u32, 4, &name, &su));
                        }
                        recs.push(record(d as u32, f.data.len() as u32, 0, &name, &su));
                    }
                    _ => {}
                }
            }
            let mut at = (ext[di] * SECTOR) as usize;
            let mut used = 0;
            for r in recs {
                if used + r.len() > SECTOR as usize {
                    at += SECTOR as usize - used;
                    used = 0;
                }
                img[at..at + r.len()].copy_from_slice(&r);
                at += r.len();
                used += r.len();
            }
        }
    };
    write_dirs(&mut img, false, &p_ext, &p_sectors);
    if opts.joliet {
        write_dirs(&mut img, true, &j_ext, &j_sectors);
    }
    for (di, cs) in children.iter().enumerate() {
        for (ci, c) in cs.iter().enumerate() {
            if let Some(f) = c.file {
                let (d, r) = file_at[&(di, ci)];
                let d = (d * SECTOR) as usize;
                img[d..d + f.data.len()].copy_from_slice(&f.data);
                if r != 0 {
                    let r = (r * SECTOR) as usize;
                    img[r..r + f.rsrc.len()].copy_from_slice(&f.rsrc);
                }
            }
        }
    }
    // Path tables and descriptors.
    let descriptor = |img: &mut Vec<u8>, n: u64, joliet: bool| {
        let (ext, sectors, t) = if joliet {
            (&j_ext, &j_sectors, &tables[2..4])
        } else {
            (&p_ext, &p_sectors, &tables[0..2])
        };
        let l = path_table(joliet, false, ext);
        let m = path_table(joliet, true, ext);
        let at = (t[0] * SECTOR) as usize;
        img[at..at + l.len()].copy_from_slice(&l);
        let at = (t[1] * SECTOR) as usize;
        img[at..at + m.len()].copy_from_slice(&m);
        let o = ((16 + n) * SECTOR) as usize;
        let d = &mut img[o..o + SECTOR as usize];
        d[0] = if joliet { 2 } else { 1 };
        d[1..6].copy_from_slice(b"CD001");
        d[6] = 1;
        d[8..40].fill(b' ');
        d[40..72].fill(b' ');
        if joliet {
            // UCS-2 spaces.
            for i in (40..72).step_by(2) {
                d[i] = 0;
            }
            for (i, u) in name.encode_utf16().take(16).enumerate() {
                d[40 + i * 2..42 + i * 2].copy_from_slice(&u.to_be_bytes());
            }
            d[88..91].copy_from_slice(b"%/E");
        } else {
            let v: String = name
                .chars()
                .map(|c| c.to_ascii_uppercase())
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .take(32)
                .collect();
            d[40..40 + v.len()].copy_from_slice(v.as_bytes());
        }
        both32(d, 80, total as u32);
        both16(d, 120, 1);
        both16(d, 124, 1);
        both16(d, 128, SECTOR as u16);
        both32(d, 132, l.len() as u32);
        d[140..144].copy_from_slice(&(t[0] as u32).to_le_bytes());
        d[148..152].copy_from_slice(&(t[1] as u32).to_be_bytes());
        let root = record(ext[0] as u32, (sectors[0] * SECTOR) as u32, 2, &[0], &[]);
        d[156..156 + 34].copy_from_slice(&root[..34]);
        for o in [813, 830] {
            d[o..o + 16].copy_from_slice(b"2000010100000000");
        }
        d[881] = 1;
    };
    descriptor(&mut img, 0, false);
    if opts.joliet {
        descriptor(&mut img, 1, true);
    }
    let o = ((16 + n_desc - 1) * SECTOR) as usize;
    img[o] = 255;
    img[o + 1..o + 6].copy_from_slice(b"CD001");
    img[o + 6] = 1;
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> TreeDir {
        TreeDir {
            name: String::new(),
            files: vec![
                TreeFile {
                    name: "Read Me.txt".into(),
                    file_type: *b"TEXT",
                    creator: *b"ttxt",
                    data: b"Hello from the CD".to_vec(),
                    ..Default::default()
                },
                TreeFile {
                    name: "Game".into(),
                    file_type: *b"APPL",
                    creator: *b"GAME",
                    data: vec![7; 5000],
                    rsrc: vec![9; 3000],
                    ..Default::default()
                },
            ],
            dirs: vec![TreeDir {
                name: "Long Folder Name, Mixed Case".into(),
                files: (0..60)
                    .map(|i| TreeFile {
                        name: format!("file number {i:02}.dat"),
                        data: vec![i as u8; 100 + i],
                        ..Default::default()
                    })
                    .collect(),
                dirs: Vec::new(),
            }],
        }
    }

    fn names(v: &IsoVolume, parent: u32) -> Vec<String> {
        let mut n: Vec<String> = v
            .entries
            .iter()
            .filter(|e| e.parent == parent && e.id != parent)
            .map(|e| e.name.clone())
            .collect();
        n.sort();
        n
    }

    fn data(img: &[u8], e: &IsoEntry, rsrc: bool) -> Vec<u8> {
        let ext = if rsrc { &e.rsrc } else { &e.extents };
        ext.iter()
            .flat_map(|&(b, n)| img[(b * SECTOR) as usize..(b * SECTOR + n) as usize].to_vec())
            .collect()
    }

    /// A DVD: files whose extents lie beyond 2 GiB and 4 GiB are found
    /// and read from there (a sector number times 2048 in 64 bits).
    #[test]
    fn files_beyond_2_and_4_gib_of_a_dvd_are_read_from_where_they_are() {
        use crate::partition::tests::Far;
        let small = build(
            "Tiger",
            &sample(),
            Options {
                rock_ridge: true,
                joliet: true,
                apple: false,
            },
            &[],
        );
        let v = read(&small, 0).unwrap();
        let find = |v: &IsoVolume, name: &str| -> IsoEntry {
            v.entries.iter().find(|e| e.name == name).unwrap().clone()
        };
        // Move two files' data far out: every directory record that
        // names the old extent (both byte orders, one after the other) is
        // changed to the new one.
        let moves = [
            ("Read Me.txt", 1_100_000u32),
            ("file number 59.dat", 2_200_000u32),
        ];
        let mut img = small.clone();
        let mut pieces = Vec::new();
        for (name, to) in moves {
            let e = find(&v, name);
            let (from, len) = e.extents[0];
            let old: Vec<u8> = (from as u32)
                .to_le_bytes()
                .into_iter()
                .chain((from as u32).to_be_bytes())
                .collect();
            let new: Vec<u8> = to
                .to_le_bytes()
                .into_iter()
                .chain(to.to_be_bytes())
                .collect();
            let mut changed = 0;
            for at in 0..img.len() - 8 {
                if img[at..at + 8] == old[..] {
                    img[at..at + 8].copy_from_slice(&new);
                    changed += 1;
                }
            }
            assert!(changed >= 1, "{name}");
            let at = (from * SECTOR) as usize;
            pieces.push((u64::from(to) * SECTOR, img[at..at + len as usize].to_vec()));
            img[at..at + len as usize].fill(0xEE);
        }
        pieces.push((0, img));
        let dvd = Far {
            size: 5 << 30,
            pieces,
        };
        assert!(is_iso(&dvd, 0));
        let v = read(&dvd, 0).unwrap();
        assert_eq!(v.names, Names::RockRidge);
        let get = |name: &str| -> (u64, Vec<u8>) {
            let e = find(&v, name);
            let (b, n) = e.extents[0];
            (b, dvd.read(b * v.block_size, n as usize).unwrap())
        };
        let (at, text) = get("Read Me.txt");
        assert_eq!(
            (at, text.as_slice()),
            (1_100_000, &b"Hello from the CD"[..])
        );
        assert!(at * SECTOR > 2 << 30);
        let (at, bytes) = get("file number 59.dat");
        assert_eq!((at, bytes), (2_200_000, vec![59u8; 159]));
        assert!(at * SECTOR > 4 << 30);
        // A file that stayed is still where it was.
        let (at, bytes) = get("file number 58.dat");
        assert!(at < 1000);
        assert_eq!(bytes, vec![58u8; 158]);
    }

    #[test]
    fn plain_joliet_and_rock_ridge_names() {
        let tree = sample();
        let plain = build(
            "Test CD",
            &tree,
            Options {
                rock_ridge: false,
                joliet: false,
                apple: false,
            },
            &[],
        );
        assert!(is_iso(&plain, 0));
        let v = read(&plain, 0).unwrap();
        assert_eq!((v.names, v.name.as_str()), (Names::Iso, "TEST_CD"));
        assert_eq!(
            names(&v, 2),
            ["GAME", "LONG_FOLDER_NAME__MIXED_CA", "READ_ME.TXT"]
        );
        let joliet = build(
            "Test CD",
            &tree,
            Options {
                rock_ridge: false,
                joliet: true,
                apple: false,
            },
            &[],
        );
        let v = read(&joliet, 0).unwrap();
        assert_eq!((v.names, v.name.as_str()), (Names::Joliet, "Test CD"));
        assert_eq!(
            names(&v, 2),
            ["Game", "Long Folder Name, Mixed Case", "Read Me.txt"]
        );
        let rr = build(
            "Test CD",
            &tree,
            Options {
                rock_ridge: true,
                joliet: true,
                apple: false,
            },
            &[],
        );
        let v = read(&rr, 0).unwrap();
        assert_eq!(v.names, Names::RockRidge);
        let folder = v.entries.iter().find(|e| e.dir && e.id != 2).unwrap();
        assert_eq!(folder.name, "Long Folder Name, Mixed Case");
        // 60 files: the folder takes more than one sector.
        let files = names(&v, folder.id);
        assert_eq!(files.len(), 60);
        assert_eq!(files[59], "file number 59.dat");
        let f = v
            .entries
            .iter()
            .find(|e| e.name == "file number 59.dat")
            .unwrap();
        assert_eq!(data(&rr, f, false), vec![59u8; 159]);
        let readme = v.entries.iter().find(|e| e.name == "Read Me.txt").unwrap();
        assert_eq!(data(&rr, readme, false), b"Hello from the CD");
        assert_eq!(readme.modified, 946_684_800, "2000-01-01");
    }

    #[test]
    fn apple_extensions_give_types_and_resource_forks() {
        let tree = sample();
        let img = build(
            "Mac CD",
            &tree,
            Options {
                rock_ridge: true,
                joliet: true,
                apple: true,
            },
            &[],
        );
        let v = read(&img, 0).unwrap();
        let game = v.entries.iter().find(|e| e.name == "Game").unwrap();
        assert_eq!((&game.file_type, &game.creator), (b"APPL", b"GAME"));
        assert_eq!((game.size, game.rsrc_size), (5000, 3000));
        assert_eq!(data(&img, game, true), vec![9; 3000]);
        assert_eq!(data(&img, game, false), vec![7; 5000]);
        // Without Rock Ridge the Apple tree is still preferred to Joliet.
        let img = build(
            "Mac CD",
            &tree,
            Options {
                rock_ridge: false,
                joliet: true,
                apple: true,
            },
            &[],
        );
        let v = read(&img, 0).unwrap();
        assert_eq!(v.names, Names::Iso);
        assert!(v
            .entries
            .iter()
            .any(|e| e.name == "GAME" && e.rsrc_size == 3000));
    }

    #[test]
    fn dates_and_damage() {
        assert_eq!(record_time(&[100, 1, 1, 0, 0, 0, 0]), 946_684_800);
        // 01:00 at GMT+1 is midnight GMT.
        assert_eq!(record_time(&[100, 1, 1, 1, 0, 0, 4]), 946_684_800);
        assert_eq!(descriptor_time(b"2000010100000000\0"), 946_684_800);
        assert!(read(&vec![0u8; 40_000], 0).is_err());
        assert!(!is_iso(&vec![0u8; 100], 0));
    }
}
