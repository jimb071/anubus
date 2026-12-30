//! The HFS volume writer: lays out a whole volume from a list of folders and
//! files, writing it through a [`Sink`] and taking each fork's bytes from a
//! callback as it goes, so a volume of any size is written without holding
//! its contents in memory.
//!
//! Everything the Mac keeps about a file or folder is written as given:
//! file and folder IDs (CNIDs, which aliases and the desktop database refer
//! to), Mac Roman names, `FInfo`/`DInfo` (type, creator, Finder flags, icon
//! position, window), `FXInfo`/`DXInfo`, catalog flags (locked, a file
//! thread exists), creation, modification and backup dates, and the
//! volume's own dates, attributes, write count, next ID, `drFndrInfo` (the
//! blessed folder) and boot blocks. [`crate::hfs_tree`] (new volumes from a
//! folder tree) and the disk manager's rewrite of an existing volume both
//! go through here.
//!
//! Layout (512-byte blocks): boot blocks 0-1, the master directory block at
//! 2, the volume bitmap from 3, then the allocation blocks: the extents
//! B-tree (a header node only: every fork is one contiguous extent), the
//! catalog B-tree, then the forks in catalog order; the alternate MDB in the
//! second to last block. The catalog has leaf nodes, index nodes above them
//! and, past 2048 nodes, map nodes chained from the header node. Catalog
//! keys are ordered as the Mac's File Manager orders them: by parent ID,
//! then by name through [`ORDER`] (case-insensitive, accented letters next
//! to their base letters), then by length.

use std::cmp::Ordering;
use std::io;

const BLOCK: u64 = 512;
const NODE: usize = 512;
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;
/// Nodes the header node's map record covers (256 bytes).
const HEADER_MAP_NODES: usize = 2048;
/// Nodes one map node covers (a 494-byte record).
const MAP_NODE_NODES: usize = (NODE - 14 - 4) * 8;

/// The HFS sort order of Mac Roman characters: names compare character by
/// character through this table, then by length; names equal under it are
/// the same name. (The table is the one the File Manager uses; it is also in
/// Linux's HFS driver.)
pub static ORDER: [u8; 256] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F,
    0x20, 0x22, 0x23, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36,
    0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46,
    0x47, 0x48, 0x57, 0x59, 0x5D, 0x5F, 0x66, 0x68, 0x6A, 0x6C, 0x72, 0x74, 0x76, 0x78, 0x7A, 0x7E,
    0x8C, 0x8E, 0x90, 0x92, 0x95, 0x97, 0x9E, 0xA0, 0xA2, 0xA4, 0xA7, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD,
    0x4E, 0x48, 0x57, 0x59, 0x5D, 0x5F, 0x66, 0x68, 0x6A, 0x6C, 0x72, 0x74, 0x76, 0x78, 0x7A, 0x7E,
    0x8C, 0x8E, 0x90, 0x92, 0x95, 0x97, 0x9E, 0xA0, 0xA2, 0xA4, 0xA7, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3,
    0x4A, 0x4C, 0x5A, 0x60, 0x7B, 0x7F, 0x98, 0x4F, 0x49, 0x51, 0x4A, 0x4B, 0x4C, 0x5A, 0x60, 0x63,
    0x64, 0x65, 0x6E, 0x6F, 0x70, 0x71, 0x7B, 0x84, 0x85, 0x86, 0x7F, 0x80, 0x9A, 0x9B, 0x9C, 0x98,
    0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0x94, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0x4D, 0x81,
    0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xCB, 0x55, 0x8A, 0xCC, 0x4D, 0x81,
    0xCD, 0xCE, 0xCF, 0xD0, 0xD1, 0xD2, 0xD3, 0x26, 0x27, 0xD4, 0x20, 0x49, 0x4B, 0x80, 0x82, 0x82,
    0xD5, 0xD6, 0x24, 0x25, 0x2D, 0x2E, 0xD7, 0xD8, 0xA6, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF,
    0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF,
    0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

/// Compare two Mac Roman names as HFS orders them.
pub fn compare_names(a: &[u8], b: &[u8]) -> Ordering {
    a.iter()
        .zip(b)
        .map(|(x, y)| ORDER[usize::from(*x)].cmp(&ORDER[usize::from(*y)]))
        .find(|o| o.is_ne())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// Is `name` a valid HFS file or folder name (1 to `max` bytes, no colon)?
pub fn valid_name(name: &[u8], max: usize) -> bool {
    !name.is_empty() && name.len() <= max && !name.contains(&b':')
}

/// A folder to write. The root folder is ID 2 (parent 1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirSpec {
    pub cnid: u32,
    pub parent: u32,
    /// Mac Roman, at most 31 bytes.
    pub name: Vec<u8>,
    /// `dirFlags`.
    pub flags: u16,
    /// Mac times; 0 for "now".
    pub created: u32,
    pub modified: u32,
    pub backup: u32,
    /// `DInfo` and `DXInfo`.
    pub finder_info: [u8; 16],
    pub ext_info: [u8; 16],
}

/// A file to write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileSpec {
    pub cnid: u32,
    pub parent: u32,
    pub name: Vec<u8>,
    /// `filFlags`: bit 0 locked, bit 1 a file thread record exists (it is
    /// written). The "record in use" bit is added.
    pub cat_flags: u8,
    /// `FInfo` (type, creator, Finder flags, location, folder) and `FXInfo`.
    pub finder_info: [u8; 16],
    pub ext_info: [u8; 16],
    pub created: u32,
    pub modified: u32,
    pub backup: u32,
    pub data_len: u64,
    pub rsrc_len: u64,
}

/// A whole volume.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeSpec {
    /// The items' dates are a volume's own: 0 is written as 0 (the Finder
    /// of System 6 leaves its `Desktop` file without a modification date),
    /// not as "now".
    pub keep_dates: bool,
    /// Mac Roman, at most 27 bytes.
    pub name: Vec<u8>,
    pub created: u32,
    pub modified: u32,
    pub backup: u32,
    /// `drAtrb`; "unmounted cleanly" (bit 8) is added.
    pub attributes: u16,
    /// `drVSeqNum` (16 bits).
    pub seq: u32,
    pub write_count: u32,
    /// At least one more than the highest ID in use (raised if not).
    pub next_id: u32,
    /// `drFndrInfo`; the first word, the blessed folder, is cleared if no
    /// such folder is written.
    pub finder_info: [u8; 32],
    /// The boot blocks (1024 bytes), or empty for zeros.
    pub boot_blocks: Vec<u8>,
    /// The root folder's own Finder info and dates (its ID, parent and name
    /// are the volume's).
    pub root: DirSpec,
    pub dirs: Vec<DirSpec>,
    pub files: Vec<FileSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// A name is empty, too long, or has a colon.
    BadName(String),
    /// Two items in one folder have the same name (as HFS compares names).
    Duplicate(String),
    /// The contents do not fit the volume.
    TooLarge,
    /// The folders and files are not a tree (an unknown parent, a repeated
    /// ID, a loop) or a fork's bytes did not match its length.
    Invalid(String),
    Io(String),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::BadName(n) => write!(f, "\"{n}\" is not a valid HFS name"),
            BuildError::Duplicate(n) => write!(f, "two items in one folder are named \"{n}\""),
            BuildError::TooLarge => write!(f, "the files do not fit the volume"),
            BuildError::Invalid(s) => write!(f, "{s}"),
            BuildError::Io(s) => write!(f, "{s}"),
        }
    }
}

impl From<io::Error> for BuildError {
    fn from(e: io::Error) -> BuildError {
        BuildError::Io(e.to_string())
    }
}

/// Where the volume is written: `off` is from the volume's first byte.
pub trait Sink {
    fn write_at(&mut self, off: u64, data: &[u8]) -> io::Result<()>;
}

impl Sink for Vec<u8> {
    fn write_at(&mut self, off: u64, data: &[u8]) -> io::Result<()> {
        let at = usize::try_from(off).map_err(|_| io::Error::other("offset too large"))?;
        let end = at + data.len();
        if self.len() < end {
            self.resize(end, 0);
        }
        self[at..end].copy_from_slice(data);
        Ok(())
    }
}

/// Gives a fork's bytes, in order, to `out`: `(file index, resource fork)`.
pub type Forks<'a> =
    dyn FnMut(usize, bool, &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> + 'a;

/// What [`build`] made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    pub al_size: u64,
    pub total_blocks: u64,
    pub free_blocks: u64,
    pub catalog_nodes: u32,
    pub next_id: u32,
}

fn put16(v: &mut [u8], o: usize, x: u16) {
    v[o..o + 2].copy_from_slice(&x.to_be_bytes());
}

fn put32(v: &mut [u8], o: usize, x: u32) {
    v[o..o + 4].copy_from_slice(&x.to_be_bytes());
}

fn key(parent: u32, name: &[u8]) -> Vec<u8> {
    let mut k = vec![(6 + name.len()) as u8, 0];
    k.extend_from_slice(&parent.to_be_bytes());
    k.push(name.len() as u8);
    k.extend_from_slice(name);
    if k.len() % 2 == 1 {
        k.push(0);
    }
    k
}

fn str31(name: &[u8]) -> [u8; 32] {
    let mut p = [0u8; 32];
    p[0] = name.len() as u8;
    p[1..=name.len()].copy_from_slice(name);
    p
}

fn lossy(name: &[u8]) -> String {
    crate::hfs_read::mac_roman(name)
}

/// One catalog record before encoding.
enum Rec<'a> {
    Dir(&'a DirSpec, u16),
    /// A thread record (folder `3` or file `4`): the parent and name of
    /// the item it is keyed by.
    Thread(u8, u32, &'a [u8]),
    File(usize, &'a FileSpec),
}

/// Where each file's forks sit (allocation block numbers).
#[derive(Clone, Copy, Default)]
struct Place {
    data: (u64, u64),
    rsrc: (u64, u64),
}

/// A B-tree node with sibling links.
fn node(kind: u8, height: u8, flink: u32, blink: u32, records: &[&[u8]]) -> Vec<u8> {
    let mut n = vec![0u8; NODE];
    put32(&mut n, 0, flink);
    put32(&mut n, 4, blink);
    n[8] = kind;
    n[9] = height;
    put16(&mut n, 10, records.len() as u16);
    let mut off = 14;
    for (i, r) in records.iter().enumerate() {
        n[off..off + r.len()].copy_from_slice(r);
        put16(&mut n, NODE - 2 * (i + 1), off as u16);
        off += r.len();
    }
    put16(&mut n, NODE - 2 * (records.len() + 1), off as u16);
    n
}

fn set_bits(map: &mut [u8], from: usize, to: usize, used: usize) {
    for i in from..to.min(from + map.len() * 8) {
        if i < used {
            map[(i - from) / 8] |= 0x80 >> ((i - from) % 8);
        }
    }
}

/// The nodes of a B-tree file: the header node, the tree's nodes and any
/// map nodes, then free nodes up to `total`.
fn btree_file(
    tree: &[Vec<u8>],
    depth: u16,
    root: u32,
    records: u32,
    leaves: u32,
    total: usize,
    max_key: u16,
) -> Vec<Vec<u8>> {
    let map_nodes = total
        .saturating_sub(HEADER_MAP_NODES)
        .div_ceil(MAP_NODE_NODES);
    let used = 1 + tree.len() + map_nodes;
    let first_map = 1 + tree.len();
    let mut hdr = vec![0u8; 106];
    put16(&mut hdr, 0, depth);
    put32(&mut hdr, 2, root);
    put32(&mut hdr, 6, records);
    put32(&mut hdr, 10, u32::from(leaves > 0));
    put32(&mut hdr, 14, leaves);
    put16(&mut hdr, 18, NODE as u16);
    put16(&mut hdr, 20, max_key);
    put32(&mut hdr, 22, total as u32);
    put32(&mut hdr, 26, (total - used) as u32);
    let mut map = vec![0u8; HEADER_MAP_NODES / 8];
    set_bits(&mut map, 0, HEADER_MAP_NODES, used);
    let flink = if map_nodes > 0 { first_map as u32 } else { 0 };
    let mut out = vec![node(1, 0, flink, 0, &[&hdr, &[0u8; 128], &map])];
    out.extend(tree.iter().cloned());
    for m in 0..map_nodes {
        let from = HEADER_MAP_NODES + m * MAP_NODE_NODES;
        let mut rec = vec![0u8; MAP_NODE_NODES / 8];
        set_bits(&mut rec, from, from + MAP_NODE_NODES, used);
        let next = if m + 1 < map_nodes {
            (first_map + m + 1) as u32
        } else {
            0
        };
        out.push(node(2, 0, next, 0, &[&rec]));
    }
    out.resize(total, vec![0u8; NODE]);
    out
}

/// Pack sorted leaf records into leaf nodes and index nodes above them.
/// Returns the nodes (numbered from 1), the depth, the root node and the
/// number of leaves.
fn build_btree(records: &[Vec<u8>]) -> (Vec<Vec<u8>>, u16, u32, u32) {
    if records.is_empty() {
        return (Vec::new(), 0, 0, 0);
    }
    let mut groups: Vec<Vec<&[u8]>> = vec![Vec::new()];
    let mut used = 14 + 2;
    for r in records {
        if used + r.len() + 2 > NODE {
            groups.push(Vec::new());
            used = 14 + 2;
        }
        groups.last_mut().expect("a group").push(r);
        used += r.len() + 2;
    }
    let leaves = groups.len();
    let mut nodes = Vec::new();
    let mut level: Vec<(Vec<u8>, u32)> = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        let no = (i + 1) as u32;
        let fl = if i + 1 < leaves { no + 1 } else { 0 };
        let bl = if i > 0 { no - 1 } else { 0 };
        nodes.push(node(0xFF, 1, fl, bl, g));
        let k = g[0];
        level.push((k[..(usize::from(k[0]) + 1).min(k.len())].to_vec(), no));
    }
    let mut depth = 1u16;
    let mut next = leaves as u32 + 1;
    while level.len() > 1 {
        depth += 1;
        // An index record: the key padded to 38 bytes, then the child.
        let per = (NODE - 14 - 2) / (38 + 4 + 2);
        let count = level.len().div_ceil(per);
        let first = next;
        let mut upper = Vec::new();
        for (i, chunk) in level.chunks(per).enumerate() {
            let no = first + i as u32;
            let recs: Vec<Vec<u8>> = chunk
                .iter()
                .map(|(k, child)| {
                    let mut r = k.clone();
                    r.resize(38, 0);
                    r[0] = 37;
                    r.extend_from_slice(&child.to_be_bytes());
                    r
                })
                .collect();
            let refs: Vec<&[u8]> = recs.iter().map(Vec::as_slice).collect();
            let fl = if i + 1 < count { no + 1 } else { 0 };
            let bl = if i > 0 { no - 1 } else { 0 };
            nodes.push(node(0, depth as u8, fl, bl, &refs));
            upper.push((chunk[0].0.clone(), no));
        }
        next += count as u32;
        level = upper;
    }
    (nodes, depth, level[0].1, leaves as u32)
}

/// Check that the folders and files make a tree with valid, unique names;
/// returns each folder's valence.
fn check(spec: &VolumeSpec) -> Result<std::collections::HashMap<u32, u32>, BuildError> {
    use std::collections::HashMap;
    if !valid_name(&spec.name, 27) {
        return Err(BuildError::BadName(lossy(&spec.name)));
    }
    let mut parent_of: HashMap<u32, u32> = HashMap::new();
    parent_of.insert(2, 1);
    for d in &spec.dirs {
        if d.cnid < 16 || parent_of.insert(d.cnid, d.parent).is_some() {
            return Err(BuildError::Invalid(format!(
                "folder ID {} is reserved or used twice",
                d.cnid
            )));
        }
    }
    let mut ids: std::collections::HashSet<u32> = parent_of.keys().copied().collect();
    for f in &spec.files {
        if f.cnid < 16 || !ids.insert(f.cnid) {
            return Err(BuildError::Invalid(format!(
                "file ID {} is reserved or used twice",
                f.cnid
            )));
        }
    }
    // Every folder reaches the root.
    for &start in parent_of.keys() {
        let mut at = start;
        let mut steps = 0;
        while at != 2 {
            at = *parent_of.get(&at).ok_or_else(|| {
                BuildError::Invalid(format!("folder {start} is in a folder that isn't there"))
            })?;
            steps += 1;
            if steps > parent_of.len() {
                return Err(BuildError::Invalid(format!(
                    "folder {start} is inside itself"
                )));
            }
        }
    }
    let mut children: Vec<(u32, &[u8])> = Vec::new();
    let mut valence: HashMap<u32, u32> = HashMap::new();
    for (parent, name) in spec
        .dirs
        .iter()
        .map(|d| (d.parent, d.name.as_slice()))
        .chain(spec.files.iter().map(|f| (f.parent, f.name.as_slice())))
    {
        if !parent_of.contains_key(&parent) {
            return Err(BuildError::Invalid(format!(
                "\"{}\" is in a folder that isn't there",
                lossy(name)
            )));
        }
        if !valid_name(name, 31) {
            return Err(BuildError::BadName(lossy(name)));
        }
        children.push((parent, name));
        *valence.entry(parent).or_default() += 1;
    }
    children.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| compare_names(a.1, b.1)));
    if let Some(w) = children
        .windows(2)
        .find(|w| w[0].0 == w[1].0 && compare_names(w[0].1, w[1].1).is_eq())
    {
        return Err(BuildError::Duplicate(lossy(w[1].1)));
    }
    if valence.values().any(|&v| v > 0xFFFF) {
        return Err(BuildError::TooLarge);
    }
    Ok(valence)
}

/// Write `spec` as a volume of `size` bytes (a multiple of 512, at least
/// 400K) through `sink`, asking `forks` for each fork's bytes.
pub fn build(
    spec: &VolumeSpec,
    size: u64,
    now_unix: u64,
    sink: &mut dyn Sink,
    forks: &mut Forks<'_>,
) -> Result<Built, BuildError> {
    let valence = check(spec)?;
    if !size.is_multiple_of(BLOCK) || size < 400 * 1024 {
        return Err(BuildError::TooLarge);
    }
    let now = (now_unix + MAC_EPOCH_OFFSET) as u32;
    let or_now = |t: u32| if t == 0 { now } else { t };
    let total_blocks = size / BLOCK;
    let units = total_blocks.div_ceil(65_535);
    let al = units * BLOCK;
    let alu = al as usize;
    let mut bitmap_blocks = 1;
    let (mut n_al, mut al_start);
    loop {
        al_start = 3 + bitmap_blocks;
        n_al = (total_blocks - 2 - al_start) / units;
        let need = n_al.div_ceil(8 * BLOCK);
        if need <= bitmap_blocks {
            break;
        }
        bitmap_blocks = need;
    }

    // The catalog's records in key order.
    let root_val = valence.get(&2).copied().unwrap_or(0) as u16;
    let mut recs: Vec<(u32, &[u8], Rec<'_>)> = vec![
        (1, spec.name.as_slice(), Rec::Dir(&spec.root, root_val)),
        (2, &[], Rec::Thread(3, 1, spec.name.as_slice())),
    ];
    for d in &spec.dirs {
        let v = valence.get(&d.cnid).copied().unwrap_or(0) as u16;
        recs.push((d.parent, d.name.as_slice(), Rec::Dir(d, v)));
        recs.push((d.cnid, &[], Rec::Thread(3, d.parent, d.name.as_slice())));
    }
    for (i, f) in spec.files.iter().enumerate() {
        recs.push((f.parent, f.name.as_slice(), Rec::File(i, f)));
        if f.cat_flags & 0x02 != 0 {
            recs.push((f.cnid, &[], Rec::Thread(4, f.parent, f.name.as_slice())));
        }
    }
    recs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| compare_names(a.1, b.1)));

    let dates = |created: u32, modified: u32| {
        if spec.keep_dates {
            return (created, modified);
        }
        let created = or_now(created);
        (created, if modified == 0 { created } else { modified })
    };
    let encode = |places: &[Place]| -> Vec<Vec<u8>> {
        recs.iter()
            .map(|(parent, name, rec)| {
                let mut r = key(*parent, name);
                match rec {
                    Rec::Dir(d, val) => {
                        let mut b = vec![0u8; 70];
                        b[0] = 1;
                        put16(&mut b, 2, d.flags);
                        put16(&mut b, 4, *val);
                        let id = if std::ptr::eq(*d, &spec.root) {
                            2
                        } else {
                            d.cnid
                        };
                        put32(&mut b, 6, id);
                        let (created, modified) = dates(d.created, d.modified);
                        put32(&mut b, 10, created);
                        put32(&mut b, 14, modified);
                        put32(&mut b, 18, d.backup);
                        b[22..38].copy_from_slice(&d.finder_info);
                        b[38..54].copy_from_slice(&d.ext_info);
                        r.extend_from_slice(&b);
                    }
                    Rec::Thread(kind, parent, name) => {
                        let mut b = vec![0u8; 46];
                        b[0] = *kind;
                        put32(&mut b, 10, *parent);
                        b[14..46].copy_from_slice(&str31(name));
                        r.extend_from_slice(&b);
                    }
                    Rec::File(i, f) => {
                        let p = places.get(*i).copied().unwrap_or_default();
                        let mut b = vec![0u8; 102];
                        b[0] = 2;
                        b[2] = f.cat_flags | 0x80;
                        b[4..20].copy_from_slice(&f.finder_info);
                        put32(&mut b, 20, f.cnid);
                        put16(&mut b, 24, p.data.0 as u16);
                        put32(&mut b, 26, f.data_len as u32);
                        put32(&mut b, 30, (p.data.1 * al) as u32);
                        put16(&mut b, 34, p.rsrc.0 as u16);
                        put32(&mut b, 36, f.rsrc_len as u32);
                        put32(&mut b, 40, (p.rsrc.1 * al) as u32);
                        let (created, modified) = dates(f.created, f.modified);
                        put32(&mut b, 44, created);
                        put32(&mut b, 48, modified);
                        put32(&mut b, 52, f.backup);
                        b[56..72].copy_from_slice(&f.ext_info);
                        put16(&mut b, 72, (al * 4).min(0xFFFF) as u16);
                        if p.data.1 > 0 {
                            put16(&mut b, 74, p.data.0 as u16);
                            put16(&mut b, 76, p.data.1 as u16);
                        }
                        if p.rsrc.1 > 0 {
                            put16(&mut b, 86, p.rsrc.0 as u16);
                            put16(&mut b, 88, p.rsrc.1 as u16);
                        }
                        r.extend_from_slice(&b);
                    }
                }
                r
            })
            .collect()
    };

    // The catalog's size: the tree's nodes, map nodes past 2048, and a
    // quarter again for the Mac to add files.
    let (probe, ..) = build_btree(&encode(&[]));
    let mut ct_nodes = 0usize;
    for _ in 0..4 {
        let map = ct_nodes
            .saturating_sub(HEADER_MAP_NODES)
            .div_ceil(MAP_NODE_NODES);
        let want = (1 + probe.len() + map) * 5 / 4;
        let bytes = (want * NODE).max(8192);
        ct_nodes = bytes.div_ceil(alu) * alu / NODE;
    }
    // A blank hard disk (nothing in it) gives each B-tree file 1/128 of
    // the volume, as the Mac's Erase Disk does (655,872 bytes each on
    // 80 MB), at most the nodes the header node's map covers; see
    // `hfs_write`, which makes blank disks the same way.
    let share = if spec.files.is_empty() && spec.dirs.is_empty() && size > 1440 * 1024 {
        (size / 128)
            .div_ceil(al)
            .min((HEADER_MAP_NODES * NODE) as u64 / al)
    } else {
        0
    };
    let ct_blocks = ((ct_nodes * NODE / alu) as u64).max(share);
    let ct_nodes = (ct_blocks * al) as usize / NODE;
    let xt_blocks = 4096u64.div_ceil(al).max(share);
    let xt_nodes = (xt_blocks * al) as usize / NODE;

    // Every fork in one contiguous extent, in catalog order.
    let mut places = vec![Place::default(); spec.files.len()];
    let mut cursor = xt_blocks + ct_blocks;
    for (_, _, rec) in &recs {
        if let Rec::File(i, f) = rec {
            let d = f.data_len.div_ceil(al);
            let r = f.rsrc_len.div_ceil(al);
            if d > 0xFFFF
                || r > 0xFFFF
                || f.data_len > u64::from(u32::MAX)
                || f.rsrc_len > u64::from(u32::MAX)
            {
                return Err(BuildError::TooLarge);
            }
            places[*i] = Place {
                data: (cursor, d),
                rsrc: (cursor + d, r),
            };
            cursor += d + r;
        }
    }
    let used = cursor;
    if used > n_al {
        return Err(BuildError::TooLarge);
    }
    let records = encode(&places);
    let (tree, depth, root_node, leaves) = build_btree(&records);
    let catalog = btree_file(
        &tree,
        depth,
        root_node,
        records.len() as u32,
        leaves,
        ct_nodes,
        37,
    );
    let extents = btree_file(&[], 0, 0, 0, 0, xt_nodes, 7);

    // The master directory block.
    let max_id = spec
        .dirs
        .iter()
        .map(|d| d.cnid)
        .chain(spec.files.iter().map(|f| f.cnid))
        .max()
        .unwrap_or(15);
    let next_id = spec.next_id.max(max_id + 1).max(16);
    let root_files = spec.files.iter().filter(|f| f.parent == 2).count() as u16;
    let root_dirs = spec.dirs.iter().filter(|d| d.parent == 2).count() as u16;
    let mut finder_info = spec.finder_info;
    let blessed = u32::from_be_bytes(finder_info[0..4].try_into().unwrap_or([0; 4]));
    if blessed != 0 && blessed != 2 && !spec.dirs.iter().any(|d| d.cnid == blessed) {
        finder_info[0..4].fill(0);
    }
    let mut mdb = vec![0u8; 512];
    put16(&mut mdb, 0, 0x4244);
    put32(&mut mdb, 2, or_now(spec.created));
    put32(&mut mdb, 6, or_now(spec.modified));
    put16(&mut mdb, 10, spec.attributes | 0x0100);
    put16(&mut mdb, 12, root_files);
    put16(&mut mdb, 14, 3);
    put16(&mut mdb, 18, n_al as u16);
    put32(&mut mdb, 20, al as u32);
    put32(&mut mdb, 24, (al * 4) as u32);
    put16(&mut mdb, 28, al_start as u16);
    put32(&mut mdb, 30, next_id);
    put16(&mut mdb, 34, (n_al - used) as u16);
    mdb[36..64].copy_from_slice(&str31(&spec.name)[..28]);
    put32(&mut mdb, 64, spec.backup);
    put16(&mut mdb, 68, spec.seq as u16);
    put32(&mut mdb, 70, spec.write_count);
    put32(&mut mdb, 74, (xt_blocks * al) as u32);
    put32(&mut mdb, 78, (ct_blocks * al) as u32);
    put16(&mut mdb, 82, root_dirs);
    put32(&mut mdb, 84, spec.files.len() as u32);
    put32(&mut mdb, 88, spec.dirs.len() as u32);
    mdb[92..124].copy_from_slice(&finder_info);
    put32(&mut mdb, 130, (xt_blocks * al) as u32);
    put16(&mut mdb, 136, xt_blocks as u16);
    put32(&mut mdb, 146, (ct_blocks * al) as u32);
    put16(&mut mdb, 150, xt_blocks as u16);
    put16(&mut mdb, 152, ct_blocks as u16);

    // Write it all.
    let mut boot = spec.boot_blocks.clone();
    boot.resize(1024, 0);
    sink.write_at(0, &boot)?;
    sink.write_at(1024, &mdb)?;
    let mut bitmap = vec![0u8; (bitmap_blocks * BLOCK) as usize];
    for i in 0..used as usize {
        bitmap[i / 8] |= 0x80 >> (i % 8);
    }
    sink.write_at(3 * BLOCK, &bitmap)?;
    let al_off = |blk: u64| al_start * BLOCK + blk * al;
    sink.write_at(al_off(0), &extents.concat())?;
    sink.write_at(al_off(xt_blocks), &catalog.concat())?;
    for (i, f) in spec.files.iter().enumerate() {
        for (rsrc, (start, blocks), len) in [
            (false, places[i].data, f.data_len),
            (true, places[i].rsrc, f.rsrc_len),
        ] {
            if blocks == 0 {
                continue;
            }
            let base = al_off(start);
            let mut written = 0u64;
            forks(i, rsrc, &mut |chunk: &[u8]| {
                if written + chunk.len() as u64 > len {
                    return Err(io::Error::other("a fork is longer than its length"));
                }
                sink.write_at(base + written, chunk)?;
                written += chunk.len() as u64;
                Ok(())
            })?;
            if written != len {
                return Err(BuildError::Invalid(format!(
                    "\"{}\": its {} fork gave {written} of {len} bytes",
                    lossy(&f.name),
                    if rsrc { "resource" } else { "data" }
                )));
            }
            // Zeros to the end of the last block.
            let pad = (blocks * al - len) as usize;
            if pad > 0 {
                sink.write_at(base + len, &vec![0u8; pad])?;
            }
        }
    }
    sink.write_at(size - 1024, &mdb)?;
    sink.write_at(size - 512, &[0u8; 512])?;
    Ok(Built {
        al_size: al,
        total_blocks: n_al,
        free_blocks: n_al - used,
        catalog_nodes: ct_nodes as u32,
        next_id,
    })
}

/// [`build`] into memory, forks from memory: `(data, rsrc)` per file.
pub fn build_in_memory(
    spec: &VolumeSpec,
    size: u64,
    now_unix: u64,
    forks: &[(&[u8], &[u8])],
) -> Result<Vec<u8>, BuildError> {
    let mut img = vec![0u8; usize::try_from(size).map_err(|_| BuildError::TooLarge)?];
    build(spec, size, now_unix, &mut img, &mut |i, rsrc, out| {
        let (d, r) = forks.get(i).copied().unwrap_or((&[], &[]));
        out(if rsrc { r } else { d })
    })?;
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hfs_read::Volume;

    fn finfo(ty: &[u8; 4], cr: &[u8; 4], flags: u16, loc: (i16, i16)) -> [u8; 16] {
        let mut f = [0u8; 16];
        f[0..4].copy_from_slice(ty);
        f[4..8].copy_from_slice(cr);
        f[8..10].copy_from_slice(&flags.to_be_bytes());
        f[10..12].copy_from_slice(&loc.0.to_be_bytes());
        f[12..14].copy_from_slice(&loc.1.to_be_bytes());
        f
    }

    #[test]
    fn the_order_puts_accents_beside_their_letters_and_ignores_case() {
        assert!(compare_names(b"apple", b"APPLE").is_eq());
        assert!(compare_names(b"a", b"b").is_lt());
        // a-umlaut (0x8A) after a and before b.
        assert!(compare_names(b"a", &[0x8A]).is_lt());
        assert!(compare_names(&[0x8A], b"b").is_lt());
        assert!(compare_names(b"ab", b"abc").is_lt());
    }

    /// A file without a modification date (System 6's `Desktop`) keeps none
    /// when a volume is rewritten; a new file gets its creation date.
    #[test]
    fn an_empty_date_is_kept_when_asked() {
        for (keep_dates, modified) in [(true, 0), (false, 20)] {
            let spec = VolumeSpec {
                keep_dates,
                name: b"Disk".to_vec(),
                next_id: 17,
                files: vec![FileSpec {
                    cnid: 16,
                    parent: 2,
                    name: b"Desktop".to_vec(),
                    created: 20,
                    ..Default::default()
                }],
                ..Default::default()
            };
            let img = build_in_memory(&spec, 800 * 1024, 0, &[(&[], &[])]).unwrap();
            let v = Volume::open(&img).unwrap();
            let f = v.entry(16).unwrap();
            assert_eq!((f.created, f.modified), (20, modified));
        }
    }

    /// Everything written comes back through the reader: IDs, names with
    /// Mac Roman characters, Finder info, catalog flags, dates, boot blocks
    /// and the volume's own fields.
    #[test]
    fn metadata_round_trips_through_the_reader() {
        let mut boot = vec![0u8; 1024];
        boot[0..2].copy_from_slice(b"LK");
        let mut finder = [0u8; 32];
        finder[0..4].copy_from_slice(&40u32.to_be_bytes());
        let name_tm = b"Game\xAA".to_vec(); // "Game™"
        let spec = VolumeSpec {
            keep_dates: false,
            name: b"Disk".to_vec(),
            created: 1000,
            modified: 2000,
            backup: 3000,
            attributes: 0x8000,
            seq: 4,
            write_count: 77,
            next_id: 500,
            finder_info: finder,
            boot_blocks: boot.clone(),
            root: DirSpec {
                finder_info: [1; 16],
                created: 5,
                modified: 6,
                ..Default::default()
            },
            dirs: vec![DirSpec {
                cnid: 40,
                parent: 2,
                name: b"System Folder".to_vec(),
                flags: 0,
                created: 10,
                modified: 11,
                backup: 12,
                finder_info: finfo(&[0; 4], &[0; 4], 0x0400, (30, 40)),
                ext_info: [7; 16],
            }],
            files: vec![
                FileSpec {
                    cnid: 300,
                    parent: 40,
                    name: name_tm.clone(),
                    cat_flags: 0x03,
                    finder_info: finfo(b"APPL", b"GAME", 0x2100, (-5, 64)),
                    ext_info: [9; 16],
                    created: 20,
                    modified: 21,
                    backup: 22,
                    data_len: 3,
                    rsrc_len: 700,
                },
                FileSpec {
                    cnid: 301,
                    parent: 2,
                    name: b"Empty".to_vec(),
                    finder_info: finfo(b"TEXT", b"ttxt", 0, (0, 0)),
                    ..Default::default()
                },
            ],
        };
        let rsrc: Vec<u8> = (0..700).map(|i| i as u8).collect();
        let img = build_in_memory(&spec, 800 * 1024, 0, &[(b"abc", &rsrc), (&[], &[])]).unwrap();
        let v = Volume::open(&img).unwrap();
        assert_eq!(v.info.boot_blocks, boot);
        assert_eq!(v.info.raw_name, b"Disk");
        assert_eq!(
            (v.info.created, v.info.modified, v.info.backup),
            (1000, 2000, 3000)
        );
        assert_eq!(v.info.attributes, 0x8100);
        assert_eq!(
            (v.info.seq, v.info.write_count, v.info.next_id),
            (4, 77, 500)
        );
        assert_eq!(v.blessed, 40);
        let root = v.entry(2).unwrap();
        assert_eq!(root.finder_info, [1; 16]);
        assert_eq!((root.created, root.modified), (5, 6));
        let sys = v.entry(40).unwrap();
        assert_eq!(sys.location(), (30, 40));
        assert_eq!(sys.ext_info, [7; 16]);
        assert_eq!((sys.created, sys.modified, sys.backup), (10, 11, 12));
        let f = v.entry(300).unwrap();
        assert_eq!(f.parent, 40);
        assert_eq!(f.raw_name, name_tm);
        assert_eq!(f.name, "Game™");
        assert_eq!(f.flags, 0x2100);
        assert_eq!(f.location(), (-5, 64));
        assert_eq!(f.cat_flags & 0x03, 0x03);
        assert_eq!((f.created, f.modified, f.backup), (20, 21, 22));
        assert_eq!(f.ext_info, [9; 16]);
        assert_eq!(v.read(f, false).unwrap(), b"abc");
        assert_eq!(v.read(f, true).unwrap(), rsrc);
        assert_eq!(v.read(v.entry(301).unwrap(), false).unwrap(), b"");
    }

    #[test]
    fn bad_trees_and_names_are_refused() {
        let file = |cnid, parent, name: &[u8]| FileSpec {
            cnid,
            parent,
            name: name.to_vec(),
            ..Default::default()
        };
        let base = VolumeSpec {
            name: b"V".to_vec(),
            ..Default::default()
        };
        let try_build = |spec: &VolumeSpec| build_in_memory(spec, 800 * 1024, 0, &[]);
        let mut s = base.clone();
        s.files = vec![file(20, 2, b"a"), file(21, 2, b"A")];
        assert_eq!(try_build(&s), Err(BuildError::Duplicate("A".into())));
        s.files = vec![file(20, 99, b"a")];
        assert!(matches!(try_build(&s), Err(BuildError::Invalid(_))));
        s.files = vec![file(20, 2, b"a:b")];
        assert!(matches!(try_build(&s), Err(BuildError::BadName(_))));
        s.files = vec![file(20, 2, b"a"), file(20, 2, b"b")];
        assert!(matches!(try_build(&s), Err(BuildError::Invalid(_))));
        let mut s = base.clone();
        s.dirs = vec![
            DirSpec {
                cnid: 20,
                parent: 21,
                name: b"x".to_vec(),
                ..Default::default()
            },
            DirSpec {
                cnid: 21,
                parent: 20,
                name: b"y".to_vec(),
                ..Default::default()
            },
        ];
        assert!(matches!(try_build(&s), Err(BuildError::Invalid(_))));
        // A fork shorter than its length.
        let mut s = base;
        s.files = vec![FileSpec {
            data_len: 10,
            ..file(20, 2, b"a")
        }];
        assert!(matches!(
            build_in_memory(&s, 800 * 1024, 0, &[(b"abc", &[])]),
            Err(BuildError::Invalid(_))
        ));
    }

    /// A blank hard disk's B-tree files are the size the Mac's Erase Disk
    /// gives them; a volume with files in it keeps a catalog sized to them.
    #[test]
    fn a_blank_hard_disk_gets_b_trees_the_size_the_mac_makes() {
        use crate::hfs_tree::{build_tree, TreeDir, TreeFile};
        let be32 = |b: &[u8], o: usize| u32::from_be_bytes(b[o..o + 4].try_into().unwrap());
        let blank = build_tree("Untitled", &TreeDir::default(), 80 << 20, 0).unwrap();
        let m = &blank[1024..];
        assert_eq!((be32(m, 130), be32(m, 146)), (655_872, 655_872));
        assert_eq!((be32(m, 74), be32(m, 78)), (655_872, 655_872), "clumps");
        assert!(Volume::open(&blank.as_slice()).is_ok());
        let root = TreeDir {
            files: vec![TreeFile {
                name: "Notes".into(),
                data: vec![1; 10],
                ..TreeFile::default()
            }],
            ..TreeDir::default()
        };
        let full = build_tree("Data", &root, 80 << 20, 0).unwrap();
        assert!(be32(&full[1024..], 146) < 16 * 1024);
    }

    /// More than 2048 catalog nodes need map nodes; the reader still finds
    /// every file, in the File Manager's order.
    #[test]
    fn a_big_catalog_gets_map_nodes() {
        let mut spec = VolumeSpec {
            name: b"Big".to_vec(),
            ..Default::default()
        };
        for d in 0..40u32 {
            spec.dirs.push(DirSpec {
                cnid: 16 + d,
                parent: 2,
                name: format!("Folder {d}").into_bytes(),
                ..Default::default()
            });
        }
        let mut id = 100;
        for d in 0..40u32 {
            for f in 0..250u32 {
                spec.files.push(FileSpec {
                    cnid: id,
                    parent: 16 + d,
                    name: format!("File number {f:04}").into_bytes(),
                    ..Default::default()
                });
                id += 1;
            }
        }
        let mut img = Vec::new();
        let built = build(&spec, 64 << 20, 0, &mut img, &mut |_, _, _| Ok(())).unwrap();
        assert!(built.catalog_nodes as usize > HEADER_MAP_NODES);
        let v = Volume::open(&img).unwrap();
        assert_eq!(v.entries().iter().filter(|e| !e.dir).count(), 10_000);
        assert_eq!(v.children(16 + 39).count(), 250);
        // The header node links to the first map node.
        let mdb = &img[1024..];
        let al = u64::from(u32::from_be_bytes(mdb[20..24].try_into().unwrap()));
        let al_start = u64::from(u16::from_be_bytes([mdb[28], mdb[29]]));
        let ct =
            (al_start * 512 + u64::from(u16::from_be_bytes([mdb[150], mdb[151]])) * al) as usize;
        let flink = u32::from_be_bytes(img[ct..ct + 4].try_into().unwrap()) as usize;
        assert!(flink > 0);
        assert_eq!(img[ct + flink * NODE + 8], 2, "a map node");
    }

    /// The Mac's own catalogs (volumes the File Manager wrote) are in
    /// [`compare_names`] order, names with accented and special characters
    /// included.
    #[test]
    fn real_catalogs_are_in_this_order() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut checked = 0;
        let mut special = 0;
        for name in [
            "disks/System_6.0.8.dsk",
            "disks/System_7.0.1.hda",
            "disks/System_7.0.1_Disk_Tools.img",
            "disks/NetworkAccess_7.5.dsk",
            "disks/20MB_Test.hda",
            "disks/Quadra_2047MB_ID1.hda",
            "disks/PowerPC_ID1.hda",
            "disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso",
            "disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv",
            "disks/Macintosh/System Software/Startup Volumes/Startup 7.6.hfv",
            "disks/Macintosh/System Software/Startup Volumes/Startup 8.0.hfv",
            "disks/Macintosh/Volumes/Mac OS 8.1.hfv",
            "disks/Macintosh/Volumes/System Installers.hfv",
            "disks/Macintosh/Games/Quake2-Mac-1999/Quake2.iso",
            "disks/Macintosh/Mac-On-Stick/Main.hfv",
        ] {
            let path = crate::fixtures::locate(root.join(name));
            if !crate::fixtures::exists(&path) {
                continue;
            }
            let disk = crate::hfs_read::open_file(&path).unwrap();
            let v = match Volume::open(&*disk) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("{name}: {e}");
                    continue;
                }
            };
            let keys = v.catalog_keys();
            eprintln!("{name}: {:?}, {} keys", v.format, keys.len());
            for w in keys.windows(2) {
                let o = w[0]
                    .0
                    .cmp(&w[1].0)
                    .then_with(|| compare_names(&w[0].1, &w[1].1));
                assert!(
                    o.is_lt(),
                    "{name}: {:?} before {:?}",
                    crate::hfs_read::mac_roman(&w[0].1),
                    crate::hfs_read::mac_roman(&w[1].1)
                );
            }
            special += keys
                .iter()
                .filter(|k| {
                    k.1.iter()
                        .any(|&b| b >= 0x80 || !b.is_ascii_alphanumeric() && b != b' ')
                })
                .count();
            checked += keys.len();
        }
        eprintln!("{checked} catalog keys in order, {special} with non-alphanumeric characters");
    }
}
