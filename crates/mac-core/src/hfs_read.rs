//! Read HFS, HFS Plus and MFS volumes in disk images: list their folders
//! and files (names, Finder type and creator, Finder info with icon
//! positions, catalog flags, dates, fork sizes, file and folder IDs) and
//! read either fork, or find where a fork lies in the image (for streaming
//! it into a rewritten volume). For the disk explorer, the disk manager and
//! for copying files out of the emulated Mac.
//!
//! Any partition of an Apple-partitioned disk can be opened
//! ([`Volume::open_at`] with a [`crate::partition::Partition`]); plain
//! [`Volume::open`] takes the first volume partition, or the whole image.
//!
//! The image is read through [`Disk`] (a byte slice, or a sparse image read
//! in place), so a 2 GB disk is not loaded whole: only the catalog, the
//! extents overflow file and the forks asked for are read.
//!
//! Layouts (Inside Macintosh: Files, and Technical Note TN1150):
//! - HFS: master directory block at volume offset 1024 (`BD`): allocation
//!   block size `+0x14`, first allocation block `+0x1C` (512-byte sectors),
//!   volume name `+0x24`, blessed folder `+0x5C`, extents overflow file
//!   size and extents `+0x82`/`+0x86`, catalog `+0x92`/`+0x96`; three
//!   extents per fork (16-bit start, count). Catalog keys: length byte,
//!   reserved byte, parent ID, Pascal name (Mac Roman).
//! - HFS Plus: volume header at 1024 (`H+`/`HX`, or embedded in an HFS
//!   wrapper at `drEmbedExtent`): block size `+40`, Finder info `+80` (the
//!   blessed folder first), fork data of the extents file `+192` and of
//!   the catalog `+272`; eight extents per fork (32-bit). Catalog keys:
//!   16-bit length, parent ID, UTF-16 name.
//! - Both: B-tree nodes with a 14-byte descriptor, the header record's
//!   first leaf node and node size; leaf records walked along the chain.
//!   A fork beyond its first extents continues in the extents overflow
//!   file (key: fork type `0x00` data / `0xFF` resource, file ID, first
//!   allocation block).

use std::collections::HashMap;

/// Somewhere a disk image's bytes can be read from.
pub trait Disk {
    /// `len` bytes at `off`, or `None` past the end.
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>>;
    fn size(&self) -> u64;
}

impl Disk for [u8] {
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        let o = usize::try_from(off).ok()?;
        self.get(o..o.checked_add(len)?).map(<[u8]>::to_vec)
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

impl Disk for &[u8] {
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        (**self).read(off, len)
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

impl Disk for Vec<u8> {
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        self.as_slice().read(off, len)
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

impl Disk for crate::sparse::SparseImage {
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        if off.checked_add(len as u64)? > self.len() {
            return None;
        }
        let mut buf = vec![0; len];
        self.read_at(off, &mut buf).ok()?;
        Some(buf)
    }
    fn size(&self) -> u64 {
        self.len()
    }
}

/// An image file read where it lies (a 650 MB CD image is not loaded
/// whole); a Disk Copy 4.2 header is skipped.
pub struct FileDisk {
    file: std::sync::Mutex<std::fs::File>,
    offset: u64,
    len: u64,
}

impl FileDisk {
    pub fn open(path: &std::path::Path) -> std::io::Result<FileDisk> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(path)?;
        let total = file.metadata()?.len();
        // Disk Copy 4.2: 84-byte header, data size at 0x40, magic 0x0100
        // at 0x52.
        let mut head = [0u8; 84];
        let mut offset = 0;
        let mut len = total;
        if total > 84 && file.read_exact(&mut head).is_ok() {
            let data = u64::from(u32::from_be_bytes([head[64], head[65], head[66], head[67]]));
            if head[0x52..0x54] == [1, 0] && head[0] < 64 && data > 0 && data + 84 <= total {
                offset = 84;
                len = data;
            }
        }
        file.seek(SeekFrom::Start(0))?;
        Ok(FileDisk {
            file: std::sync::Mutex::new(file),
            offset,
            len,
        })
    }
}

impl Disk for FileDisk {
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        if off.checked_add(len as u64)? > self.len {
            return None;
        }
        let mut f = self.file.lock().ok()?;
        f.seek(SeekFrom::Start(self.offset + off)).ok()?;
        let mut buf = vec![0; len];
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    }
    fn size(&self) -> u64 {
        self.len
    }
}

/// Open an image file for reading: a sparse (`MCSPARSE`) image in place,
/// a wrapped one (an NDIF Disk Copy 6 image, or any image, in MacBinary,
/// BinHex or with its AppleDouble file: [`crate::ndif::open_wrapped`])
/// decoded in memory, else the file itself.
pub fn open_file(path: &std::path::Path) -> std::io::Result<Box<dyn Disk>> {
    if let Ok(s) = crate::sparse::SparseImage::open_read_only(path) {
        return Ok(Box::new(s));
    }
    if let Some(w) = crate::ndif::open_wrapped(path) {
        let (img, _) = w.map_err(std::io::Error::other)?;
        return Ok(Box::new(crate::ndif::Shared(img)));
    }
    Ok(Box::new(FileDisk::open(path)?))
}

/// HFS, HFS Plus, or the flat MFS of 400K disks (every file
/// in the root folder).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Hfs,
    HfsPlus,
    Mfs,
    /// An ISO 9660 CD volume (`crate::iso9660`), read-only.
    Iso9660,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Fork {
    len: u64,
    /// (first allocation block, block count) from the catalog record.
    extents: Vec<(u64, u64)>,
}

/// A folder or file on the volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Folder or file ID (the root folder is 2).
    pub id: u32,
    pub parent: u32,
    pub name: String,
    pub dir: bool,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    /// Finder flags.
    pub flags: u16,
    /// Mac time (seconds since 1904).
    pub created: u32,
    pub modified: u32,
    pub data_len: u64,
    pub rsrc_len: u64,
    /// The name as stored: Mac Roman (HFS Plus names converted, `?` for
    /// what Mac Roman lacks).
    pub raw_name: Vec<u8>,
    /// `FInfo` (file: type, creator, flags, location, folder) or `DInfo`
    /// (folder: window rectangle, flags, location, view), 16 bytes.
    pub finder_info: [u8; 16],
    /// `FXInfo` or `DXInfo`, 16 bytes.
    pub ext_info: [u8; 16],
    /// Catalog flags: HFS `filFlags` (bit 0 locked, bit 1 a file thread
    /// exists) or `dirFlags`; HFS Plus record flags.
    pub cat_flags: u16,
    pub backup: u32,
    data: Fork,
    rsrc: Fork,
}

impl Entry {
    /// The icon's position in its folder's window (vertical, horizontal).
    pub fn location(&self) -> (i16, i16) {
        let f = &self.finder_info;
        (
            i16::from_be_bytes([f[10], f[11]]),
            i16::from_be_bytes([f[12], f[13]]),
        )
    }
}

/// What a volume says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeInfo {
    /// Byte offset and length of the volume in the image.
    pub start: u64,
    pub len: u64,
    pub raw_name: Vec<u8>,
    pub created: u32,
    pub modified: u32,
    pub backup: u32,
    /// `drAtrb` / HFS Plus attributes.
    pub attributes: u32,
    /// The next file or folder ID the volume would give out.
    pub next_id: u32,
    pub write_count: u32,
    /// `drVSeqNum` (HFS).
    pub seq: u32,
    /// `drFndrInfo`: the blessed folder first, 32 bytes.
    pub finder_info: [u8; 32],
    /// The first two blocks (the boot blocks, `LK` on a start-up disk).
    pub boot_blocks: Vec<u8>,
    pub block_size: u64,
    pub total_blocks: u64,
    pub free_blocks: u64,
}

/// An open volume.
pub struct Volume<'a> {
    disk: &'a dyn Disk,
    /// Byte offset of the volume in the image, and of allocation block 0.
    base: u64,
    block: u64,
    pub format: Format,
    pub name: String,
    /// The blessed (System) folder's ID, 0 if none.
    pub blessed: u32,
    pub info: VolumeInfo,
    overflow: Vec<u8>,
    catalog: Fork,
    entries: Vec<Entry>,
    by_id: HashMap<u32, usize>,
}

fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Mac Roman bytes 0x80-0xFF as Unicode.
const MAC_ROMAN: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{F8FF}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

/// Unicode as Mac Roman, or `None` if a character has no Mac Roman code.
pub fn to_mac_roman(s: &str) -> Option<Vec<u8>> {
    s.chars()
        .map(|c| {
            if c.is_ascii() {
                Some(c as u8)
            } else {
                MAC_ROMAN
                    .chars()
                    .position(|m| m == c)
                    .map(|i| 0x80 + i as u8)
            }
        })
        .collect()
}

/// Unicode as Mac Roman, `?` for what it lacks.
pub fn to_mac_roman_lossy(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| to_mac_roman(c.encode_utf8(&mut [0; 4])).map_or(b'?', |v| v[0]))
        .collect()
}

/// A Mac Roman string as Unicode.
pub fn mac_roman(bytes: &[u8]) -> String {
    let high: Vec<char> = MAC_ROMAN.chars().collect();
    bytes
        .iter()
        .map(|&b| {
            if b < 0x80 {
                char::from(b)
            } else {
                high.get(usize::from(b - 0x80)).copied().unwrap_or('?')
            }
        })
        .collect()
}

/// The volume inside an image: the first volume partition of an
/// Apple-partitioned disk (offset, length), else the whole image.
fn find_volume(disk: &dyn Disk) -> (u64, u64) {
    crate::partition::list(disk)
        .into_iter()
        .find(crate::partition::Partition::is_volume)
        .map_or((0, disk.size()), |p| (p.start, p.len))
}

/// Leaf records of a B-tree file: (key from its length field on, data).
/// `wide_keys`: HFS Plus (16-bit key length) rather than HFS (8-bit).
fn leaf_records(tree: &[u8], wide_keys: bool) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    let (Some(node_size), Some(mut node)) = (be16(tree, 32).map(usize::from), be32(tree, 24))
    else {
        return out;
    };
    if node_size < 512 {
        return out;
    }
    let mut guard = 0;
    while node != 0 && guard < 1_000_000 {
        guard += 1;
        let base = node as usize * node_size;
        let Some(n) = tree.get(base..base + node_size) else {
            break;
        };
        if n[8] as i8 == -1 {
            let recs = be16(n, 10).unwrap_or(0) as usize;
            for r in 0..recs {
                let Some(off) = be16(n, node_size - 2 * (r + 1)).map(usize::from) else {
                    continue;
                };
                let (key_end, data_at) = if wide_keys {
                    let Some(kl) = be16(n, off).map(usize::from) else {
                        continue;
                    };
                    (off + 2 + kl, off + 2 + kl)
                } else {
                    let Some(&kl) = n.get(off) else {
                        continue;
                    };
                    let kl = usize::from(kl);
                    (off + 1 + kl, off + ((kl + 2) & !1))
                };
                if let (Some(key), Some(data)) = (n.get(off..key_end), n.get(data_at..)) {
                    out.push((key, data));
                }
            }
        }
        node = be32(n, 0).unwrap_or(0);
    }
    out
}

fn hfs_extents(rec: &[u8]) -> Vec<(u64, u64)> {
    (0..3)
        .filter_map(|k| {
            Some((
                u64::from(be16(rec, 4 * k)?),
                u64::from(be16(rec, 4 * k + 2)?),
            ))
        })
        .filter(|e| e.1 > 0)
        .collect()
}

fn plus_extents(rec: &[u8]) -> Vec<(u64, u64)> {
    (0..8)
        .filter_map(|k| {
            Some((
                u64::from(be32(rec, 8 * k)?),
                u64::from(be32(rec, 8 * k + 4)?),
            ))
        })
        .filter(|e| e.1 > 0)
        .collect()
}

fn plus_fork(fd: &[u8]) -> Option<Fork> {
    Some(Fork {
        len: be64(fd, 0)?,
        extents: plus_extents(fd.get(16..80)?),
    })
}

fn mac_time_fields(b: &[u8], at: [usize; 3]) -> (u32, u32, u32) {
    (
        be32(b, at[0]).unwrap_or(0),
        be32(b, at[1]).unwrap_or(0),
        be32(b, at[2]).unwrap_or(0),
    )
}

fn arr16(b: &[u8], at: usize) -> [u8; 16] {
    b.get(at..at + 16)
        .and_then(|s| s.try_into().ok())
        .unwrap_or([0; 16])
}

impl<'a> Volume<'a> {
    /// Open the HFS, HFS Plus or MFS volume in an image: the first volume
    /// partition of a partitioned disk, else the whole image.
    pub fn open(disk: &'a dyn Disk) -> Result<Volume<'a>, String> {
        let (start, len) = find_volume(disk);
        Self::open_at(disk, start, len)
    }

    /// Open the volume of `len` bytes at byte `start` of the image (a
    /// partition from [`crate::partition::list`]).
    pub fn open_at(disk: &'a dyn Disk, start: u64, len: u64) -> Result<Volume<'a>, String> {
        let mdb = disk
            .read(start + 1024, 512)
            .ok_or("the image is too small for a volume")?;
        let mut v = match &mdb[0..2] {
            b"BD" if &mdb[0x7C..0x7E] == b"H+" => {
                // An HFS wrapper around an HFS Plus volume.
                let first = u64::from(be16(&mdb, 0x1C).unwrap_or(0)) * 512;
                let block = u64::from(be32(&mdb, 0x14).unwrap_or(0));
                let embed = u64::from(be16(&mdb, 0x7E).unwrap_or(0));
                Self::open_plus(disk, start + first + embed * block)
            }
            b"BD" => Self::open_hfs(disk, start, &mdb),
            b"H+" | b"HX" => Self::open_plus(disk, start),
            [0xD2, 0xD7] => Self::open_mfs(disk, start, &mdb),
            _ if crate::iso9660::is_iso(disk, start) => Self::open_iso(disk, start),
            _ => Err("no HFS, HFS Plus, MFS or ISO 9660 volume in this image".into()),
        }?;
        v.info.start = start;
        v.info.len = len;
        v.info.boot_blocks = disk.read(start, 1024).unwrap_or_default();
        Ok(v)
    }

    /// The image the volume is read from.
    pub fn disk(&self) -> &'a dyn Disk {
        self.disk
    }

    /// Where a file's fork lies in the image: (byte offset, length) runs
    /// in order, adding up to the fork's length.
    pub fn fork_ranges(&self, e: &Entry, rsrc: bool) -> Option<Vec<(u64, u64)>> {
        if e.dir {
            return None;
        }
        let (fork, kind) = if rsrc {
            (&e.rsrc, 0xFF)
        } else {
            (&e.data, 0x00)
        };
        self.ranges(fork, Some((e.id, kind)))
    }

    fn ranges(&self, fork: &Fork, file: Option<(u32, u8)>) -> Option<Vec<(u64, u64)>> {
        let mut extents = fork.extents.clone();
        let mut have: u64 = extents.iter().map(|e| e.1).sum();
        let need = fork.len.div_ceil(self.block);
        if have < need {
            if let Some((id, kind)) = file {
                let wide = self.format == Format::HfsPlus;
                let mut more: Vec<(u64, Vec<(u64, u64)>)> = Vec::new();
                for (key, data) in leaf_records(&self.overflow, wide) {
                    let (k, f, start) = if wide {
                        (*key.get(2)?, be32(key, 4)?, u64::from(be32(key, 8)?))
                    } else {
                        (*key.get(1)?, be32(key, 2)?, u64::from(be16(key, 6)?))
                    };
                    if k == kind && f == id {
                        let ext = if wide {
                            plus_extents(data)
                        } else {
                            hfs_extents(data)
                        };
                        more.push((start, ext));
                    }
                }
                more.sort_by_key(|m| m.0);
                for (_, ext) in more {
                    if have >= need {
                        break;
                    }
                    have += ext.iter().map(|e| e.1).sum::<u64>();
                    extents.extend(ext);
                }
            }
            if have < need {
                return None;
            }
        }
        let mut out = Vec::new();
        let mut got = 0u64;
        for (s, c) in extents {
            if got >= fork.len {
                break;
            }
            let want = (c * self.block).min(fork.len - got);
            match out.last_mut() {
                Some((at, n)) if *at + *n == self.base + s * self.block => *n += want,
                _ => out.push((self.base + s * self.block, want)),
            }
            got += want;
        }
        Some(out)
    }

    fn fork_bytes(&self, fork: &Fork, file: Option<(u32, u8)>) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(fork.len as usize);
        for (at, n) in self.ranges(fork, file)? {
            out.extend(self.disk.read(at, usize::try_from(n).ok()?)?);
        }
        Some(out)
    }

    fn open_hfs(disk: &'a dyn Disk, start: u64, mdb: &[u8]) -> Result<Volume<'a>, String> {
        let block = u64::from(be32(mdb, 0x14).unwrap_or(0));
        if block == 0 || block % 512 != 0 {
            return Err("bad HFS allocation block size".into());
        }
        let nlen = usize::from(mdb[0x24]).min(27);
        let (created, modified, backup) = mac_time_fields(mdb, [2, 6, 64]);
        let mut v = Volume {
            disk,
            base: start + u64::from(be16(mdb, 0x1C).unwrap_or(0)) * 512,
            block,
            format: Format::Hfs,
            name: mac_roman(&mdb[0x25..0x25 + nlen]),
            blessed: be32(mdb, 0x5C).unwrap_or(0),
            info: VolumeInfo {
                raw_name: mdb[0x25..0x25 + nlen].to_vec(),
                created,
                modified,
                backup,
                attributes: u32::from(be16(mdb, 10).unwrap_or(0)),
                next_id: be32(mdb, 30).unwrap_or(0),
                write_count: be32(mdb, 70).unwrap_or(0),
                seq: u32::from(be16(mdb, 68).unwrap_or(0)),
                finder_info: mdb[92..124].try_into().unwrap_or([0; 32]),
                block_size: block,
                total_blocks: u64::from(be16(mdb, 18).unwrap_or(0)),
                free_blocks: u64::from(be16(mdb, 34).unwrap_or(0)),
                ..VolumeInfo::default()
            },
            overflow: Vec::new(),
            catalog: Fork::default(),
            entries: Vec::new(),
            by_id: HashMap::new(),
        };
        let ov = Fork {
            len: u64::from(be32(mdb, 0x82).unwrap_or(0)),
            extents: hfs_extents(&mdb[0x86..0x92]),
        };
        v.overflow = v
            .fork_bytes(&ov, None)
            .ok_or("cannot read the extents file")?;
        let cat = Fork {
            len: u64::from(be32(mdb, 0x92).unwrap_or(0)),
            extents: hfs_extents(&mdb[0x96..0xA2]),
        };
        let catalog = v
            .fork_bytes(&cat, Some((4, 0)))
            .ok_or("cannot read the catalog")?;
        v.catalog = cat;
        for (key, d) in leaf_records(&catalog, false) {
            let (Some(parent), Some(&nl)) = (be32(key, 2), key.get(6)) else {
                continue;
            };
            let raw_name = key.get(7..7 + usize::from(nl)).unwrap_or(&[]).to_vec();
            let name = mac_roman(&raw_name);
            match d.first() {
                Some(1) => v.entries.push(Entry {
                    id: be32(d, 6).unwrap_or(0),
                    parent,
                    name,
                    dir: true,
                    file_type: [0; 4],
                    creator: [0; 4],
                    flags: be16(d, 30).unwrap_or(0),
                    created: be32(d, 10).unwrap_or(0),
                    modified: be32(d, 14).unwrap_or(0),
                    data_len: 0,
                    rsrc_len: 0,
                    raw_name,
                    finder_info: arr16(d, 22),
                    ext_info: arr16(d, 38),
                    cat_flags: be16(d, 2).unwrap_or(0),
                    backup: be32(d, 18).unwrap_or(0),
                    data: Fork::default(),
                    rsrc: Fork::default(),
                }),
                Some(2) if d.len() >= 98 => {
                    let data = Fork {
                        len: u64::from(be32(d, 26).unwrap_or(0)),
                        extents: hfs_extents(&d[74..86]),
                    };
                    let rsrc = Fork {
                        len: u64::from(be32(d, 36).unwrap_or(0)),
                        extents: hfs_extents(&d[86..98]),
                    };
                    v.entries.push(Entry {
                        id: be32(d, 20).unwrap_or(0),
                        parent,
                        name,
                        dir: false,
                        file_type: d[4..8].try_into().unwrap_or([0; 4]),
                        creator: d[8..12].try_into().unwrap_or([0; 4]),
                        flags: be16(d, 12).unwrap_or(0),
                        created: be32(d, 44).unwrap_or(0),
                        modified: be32(d, 48).unwrap_or(0),
                        data_len: data.len,
                        rsrc_len: rsrc.len,
                        raw_name,
                        finder_info: arr16(d, 4),
                        ext_info: arr16(d, 56),
                        cat_flags: u16::from(d[2]),
                        backup: be32(d, 52).unwrap_or(0),
                        data,
                        rsrc,
                    });
                }
                _ => {}
            }
        }
        v.index();
        Ok(v)
    }

    /// MFS: a flat file directory and a 12-bit allocation block map after
    /// the MDB (Inside Macintosh II, "The File Manager").
    /// The ISO 9660 volume at `start` (its descriptors 32 KB in), as a
    /// volume of 2 KB blocks: names from Rock Ridge, Joliet or ISO, types,
    /// creators and resource forks from Apple's extensions.
    pub fn open_iso_at(disk: &'a dyn Disk, start: u64, len: u64) -> Result<Volume<'a>, String> {
        let mut v = Self::open_iso(disk, start)?;
        v.info.start = start;
        v.info.len = len;
        Ok(v)
    }

    fn open_iso(disk: &'a dyn Disk, start: u64) -> Result<Volume<'a>, String> {
        let iso = crate::iso9660::read(disk, start)?;
        let bs = iso.block_size;
        let mac = |t: i64| (t + 2_082_844_800).clamp(0, i64::from(u32::MAX)) as u32;
        let fork = |ext: &[(u64, u64)], len: u64| Fork {
            len,
            extents: ext
                .iter()
                .map(|&(b, n)| (b, n.div_ceil(bs).max(1)))
                .collect(),
        };
        let raw_name = to_mac_roman_lossy(&iso.name);
        let entries: Vec<Entry> = iso
            .entries
            .iter()
            .map(|e| {
                let mut finder_info = [0u8; 16];
                finder_info[0..4].copy_from_slice(&e.file_type);
                finder_info[4..8].copy_from_slice(&e.creator);
                finder_info[8..10].copy_from_slice(&e.finder_flags.to_be_bytes());
                let t = mac(e.modified);
                Entry {
                    id: e.id,
                    parent: e.parent,
                    name: e.name.clone(),
                    dir: e.dir,
                    file_type: e.file_type,
                    creator: e.creator,
                    flags: e.finder_flags,
                    created: t,
                    modified: t,
                    data_len: e.size,
                    rsrc_len: e.rsrc_size,
                    raw_name: if e.id == 2 {
                        raw_name.clone()
                    } else {
                        to_mac_roman_lossy(&e.name)
                    },
                    finder_info: if e.dir { [0; 16] } else { finder_info },
                    ext_info: [0; 16],
                    cat_flags: 0,
                    backup: 0,
                    data: fork(&e.extents, e.size),
                    rsrc: fork(&e.rsrc, e.rsrc_size),
                }
            })
            .collect();
        let by_id = entries.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        let next_id = entries.iter().map(|e| e.id).max().unwrap_or(15) + 1;
        Ok(Volume {
            disk,
            base: start,
            block: bs,
            format: Format::Iso9660,
            name: iso.name.clone(),
            blessed: 0,
            info: VolumeInfo {
                raw_name,
                created: mac(iso.created),
                modified: mac(iso.modified),
                next_id,
                block_size: bs,
                total_blocks: iso.blocks,
                free_blocks: 0,
                ..VolumeInfo::default()
            },
            overflow: Vec::new(),
            catalog: Fork::default(),
            entries,
            by_id,
        })
    }

    fn open_mfs(disk: &'a dyn Disk, start: u64, mdb: &[u8]) -> Result<Volume<'a>, String> {
        let dir_start = u64::from(be16(mdb, 14).unwrap_or(0));
        let dir_blocks = u64::from(be16(mdb, 16).unwrap_or(0));
        let n_al = usize::from(be16(mdb, 18).unwrap_or(0));
        let block = u64::from(be32(mdb, 20).unwrap_or(0));
        let al_start = u64::from(be16(mdb, 28).unwrap_or(0));
        if block == 0 || block % 512 != 0 || n_al == 0 {
            return Err("bad MFS volume".into());
        }
        let map = disk
            .read(start + 1024 + 64, (n_al * 3).div_ceil(2))
            .ok_or("cannot read the MFS block map")?;
        // Entry for allocation block n (n >= 2), 12 bits each.
        let next = |n: u64| -> u64 {
            let i = (n as usize).wrapping_sub(2);
            if i >= n_al {
                return 0;
            }
            let at = i * 3 / 2;
            let w = u16::from_be_bytes([map[at], *map.get(at + 1).unwrap_or(&0)]);
            u64::from(if i.is_multiple_of(2) {
                w >> 4
            } else {
                w & 0xFFF
            })
        };
        let chain = |first: u64, len: u64| -> Fork {
            let mut extents: Vec<(u64, u64)> = Vec::new();
            let mut n = first;
            let mut guard = 0;
            while n >= 2 && guard <= n_al {
                guard += 1;
                match extents.last_mut() {
                    Some((s, c)) if *s + *c == n - 2 => *c += 1,
                    _ => extents.push((n - 2, 1)),
                }
                n = next(n);
                if n == 1 {
                    break;
                }
            }
            Fork { len, extents }
        };
        let nlen = usize::from(mdb[36]).min(27);
        let raw = mdb[37..37 + nlen].to_vec();
        let (created, _, backup) = mac_time_fields(mdb, [2, 2, 6]);
        let mut v = Volume {
            disk,
            base: start + al_start * 512,
            block,
            format: Format::Mfs,
            name: mac_roman(&raw),
            blessed: 0,
            info: VolumeInfo {
                raw_name: raw.clone(),
                created,
                modified: created,
                backup,
                attributes: u32::from(be16(mdb, 10).unwrap_or(0)),
                next_id: be32(mdb, 30).unwrap_or(0),
                boot_blocks: disk.read(start, 1024).unwrap_or_default(),
                block_size: block,
                total_blocks: n_al as u64,
                free_blocks: u64::from(be16(mdb, 34).unwrap_or(0)),
                ..VolumeInfo::default()
            },
            overflow: Vec::new(),
            catalog: Fork::default(),
            entries: Vec::new(),
            by_id: HashMap::new(),
        };
        v.entries.push(Entry {
            id: 2,
            parent: 1,
            name: v.name.clone(),
            dir: true,
            file_type: [0; 4],
            creator: [0; 4],
            flags: 0,
            created,
            modified: created,
            data_len: 0,
            rsrc_len: 0,
            raw_name: raw,
            finder_info: [0; 16],
            ext_info: [0; 16],
            cat_flags: 0,
            backup: 0,
            data: Fork::default(),
            rsrc: Fork::default(),
        });
        let dir = disk
            .read(start + dir_start * 512, (dir_blocks * 512) as usize)
            .ok_or("cannot read the MFS file directory")?;
        // Files get IDs from 16 in directory order (MFS file numbers can
        // collide with the root's 2).
        let mut id = 16;
        for blk in dir.chunks(512) {
            let mut at = 0;
            while at + 51 <= blk.len() && blk[at] & 0x80 != 0 {
                let e = &blk[at..];
                let nl = usize::from(e[50]);
                let Some(raw_name) = e.get(51..51 + nl).map(<[u8]>::to_vec) else {
                    break;
                };
                let data = chain(
                    u64::from(be16(e, 22).unwrap_or(0)),
                    u64::from(be32(e, 24).unwrap_or(0)),
                );
                let rsrc = chain(
                    u64::from(be16(e, 32).unwrap_or(0)),
                    u64::from(be32(e, 34).unwrap_or(0)),
                );
                let fi = arr16(e, 2);
                v.entries.push(Entry {
                    id,
                    parent: 2,
                    name: mac_roman(&raw_name),
                    dir: false,
                    file_type: fi[0..4].try_into().unwrap_or([0; 4]),
                    creator: fi[4..8].try_into().unwrap_or([0; 4]),
                    flags: u16::from_be_bytes([fi[8], fi[9]]),
                    created: be32(e, 42).unwrap_or(0),
                    modified: be32(e, 46).unwrap_or(0),
                    data_len: data.len,
                    rsrc_len: rsrc.len,
                    raw_name,
                    finder_info: fi,
                    ext_info: [0; 16],
                    cat_flags: u16::from(e[0]),
                    backup: 0,
                    data,
                    rsrc,
                });
                id += 1;
                at += (51 + nl + 1) & !1;
            }
        }
        v.index();
        Ok(v)
    }

    fn open_plus(disk: &'a dyn Disk, start: u64) -> Result<Volume<'a>, String> {
        let vh = disk
            .read(start + 1024, 512)
            .ok_or("no HFS Plus volume header")?;
        if !matches!(&vh[0..2], b"H+" | b"HX") {
            return Err("no HFS Plus volume header".into());
        }
        let block = u64::from(be32(&vh, 40).unwrap_or(0));
        if block < 512 {
            return Err("bad HFS Plus block size".into());
        }
        let (created, modified, backup) = mac_time_fields(&vh, [16, 20, 24]);
        let mut v = Volume {
            disk,
            base: start,
            block,
            format: Format::HfsPlus,
            name: String::new(),
            blessed: be32(&vh, 80).unwrap_or(0),
            info: VolumeInfo {
                created,
                modified,
                backup,
                attributes: be32(&vh, 4).unwrap_or(0),
                next_id: be32(&vh, 64).unwrap_or(0),
                write_count: be32(&vh, 68).unwrap_or(0),
                finder_info: vh[80..112].try_into().unwrap_or([0; 32]),
                block_size: block,
                total_blocks: u64::from(be32(&vh, 44).unwrap_or(0)),
                free_blocks: u64::from(be32(&vh, 48).unwrap_or(0)),
                ..VolumeInfo::default()
            },
            overflow: Vec::new(),
            catalog: Fork::default(),
            entries: Vec::new(),
            by_id: HashMap::new(),
        };
        let ov = plus_fork(&vh[192..272]).ok_or("bad extents file")?;
        v.overflow = v
            .fork_bytes(&ov, None)
            .ok_or("cannot read the extents file")?;
        let cat = plus_fork(&vh[272..352]).ok_or("bad catalog")?;
        let catalog = v
            .fork_bytes(&cat, Some((4, 0)))
            .ok_or("cannot read the catalog")?;
        for (key, d) in leaf_records(&catalog, true) {
            let (Some(parent), Some(nl)) = (be32(key, 2), be16(key, 6)) else {
                continue;
            };
            let units: Vec<u16> = (0..usize::from(nl))
                .filter_map(|i| be16(key, 8 + 2 * i))
                .collect();
            let name = String::from_utf16_lossy(&units).replace('\u{0}', "");
            let raw_name = to_mac_roman_lossy(&name);
            match be16(d, 0) {
                Some(1) => v.entries.push(Entry {
                    id: be32(d, 8).unwrap_or(0),
                    parent,
                    name,
                    dir: true,
                    file_type: [0; 4],
                    creator: [0; 4],
                    flags: be16(d, 56).unwrap_or(0),
                    created: be32(d, 12).unwrap_or(0),
                    modified: be32(d, 16).unwrap_or(0),
                    data_len: 0,
                    rsrc_len: 0,
                    raw_name,
                    finder_info: arr16(d, 48),
                    ext_info: arr16(d, 64),
                    cat_flags: be16(d, 2).unwrap_or(0),
                    backup: be32(d, 28).unwrap_or(0),
                    data: Fork::default(),
                    rsrc: Fork::default(),
                }),
                Some(2) if d.len() >= 248 => {
                    let data = plus_fork(&d[88..168]).unwrap_or_default();
                    let rsrc = plus_fork(&d[168..248]).unwrap_or_default();
                    v.entries.push(Entry {
                        id: be32(d, 8).unwrap_or(0),
                        parent,
                        name,
                        dir: false,
                        file_type: d[48..52].try_into().unwrap_or([0; 4]),
                        creator: d[52..56].try_into().unwrap_or([0; 4]),
                        flags: be16(d, 56).unwrap_or(0),
                        created: be32(d, 12).unwrap_or(0),
                        modified: be32(d, 16).unwrap_or(0),
                        data_len: data.len,
                        rsrc_len: rsrc.len,
                        raw_name,
                        finder_info: arr16(d, 48),
                        ext_info: arr16(d, 64),
                        cat_flags: be16(d, 2).unwrap_or(0),
                        backup: be32(d, 28).unwrap_or(0),
                        data,
                        rsrc,
                    });
                }
                _ => {}
            }
        }
        v.name = v
            .entries
            .iter()
            .find(|e| e.id == 2 && e.dir)
            .map(|e| e.name.clone())
            .unwrap_or_default();
        v.info.raw_name = to_mac_roman_lossy(&v.name);
        v.index();
        Ok(v)
    }

    fn index(&mut self) {
        self.entries.sort_by(|a, b| {
            (a.parent, !a.dir, a.name.to_lowercase()).cmp(&(
                b.parent,
                !b.dir,
                b.name.to_lowercase(),
            ))
        });
        self.by_id = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id, i))
            .collect();
    }

    /// The HFS catalog's leaf keys (parent ID, Mac Roman name) in the
    /// order the volume stores them.
    pub fn catalog_keys(&self) -> Vec<(u32, Vec<u8>)> {
        if self.format != Format::Hfs {
            return Vec::new();
        }
        let Some(catalog) = self.fork_bytes(&self.catalog, Some((4, 0))) else {
            return Vec::new();
        };
        leaf_records(&catalog, false)
            .into_iter()
            .filter_map(|(key, _)| {
                let nl = usize::from(*key.get(6)?);
                Some((be32(key, 2)?, key.get(7..7 + nl)?.to_vec()))
            })
            .collect()
    }

    /// Every folder and file (the root folder, ID 2, among them).
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, id: u32) -> Option<&Entry> {
        self.by_id.get(&id).map(|&i| &self.entries[i])
    }

    /// The folders and files directly in folder `dir`, folders first.
    pub fn children(&self, dir: u32) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(move |e| e.parent == dir && e.id != dir)
    }

    /// The names from the root folder down to `e` (the root itself not
    /// included).
    pub fn path(&self, e: &Entry) -> Vec<String> {
        let mut out = vec![e.name.clone()];
        let mut p = e.parent;
        let mut guard = 0;
        while p > 2 && guard < 256 {
            guard += 1;
            match self.entry(p) {
                Some(d) => {
                    out.push(d.name.clone());
                    p = d.parent;
                }
                None => break,
            }
        }
        out.reverse();
        out
    }

    /// A file's data fork (`rsrc` false) or resource fork.
    pub fn read(&self, e: &Entry, rsrc: bool) -> Option<Vec<u8>> {
        if e.dir {
            return None;
        }
        let (fork, kind) = if rsrc {
            (&e.rsrc, 0xFF)
        } else {
            (&e.data, 0x00)
        };
        if fork.len == 0 {
            return Some(Vec::new());
        }
        self.fork_bytes(fork, Some((e.id, kind)))
    }
}

/// A host-safe file name for a Mac name (Windows forbids `<>:"/\|?*` and
/// trailing dots and spaces).
pub fn host_name(mac: &str) -> String {
    let s: String = mac
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let s = s.trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        "Untitled".into()
    } else {
        s
    }
}

/// How a file is written to the host: its data fork as it is when it has
/// no resource fork, else MacBinary II (`name.bin`, both forks, type,
/// creator, flags and dates).
pub fn export_bytes(vol: &Volume<'_>, e: &Entry) -> Option<(String, Vec<u8>)> {
    let data = vol.read(e, false)?;
    let rsrc = vol.read(e, true)?;
    let name = host_name(&e.name);
    if rsrc.is_empty() {
        return Some((name, data));
    }
    let mb = crate::macbinary::MacBinary {
        name: e.raw_name.clone(),
        file_type: e.file_type,
        creator: e.creator,
        flags: e.flags,
        created: e.created,
        modified: e.modified,
        data,
        rsrc,
        version: 2,
        location: e.location(),
        folder: u16::from_be_bytes([e.finder_info[14], e.finder_info[15]]),
        locked: e.cat_flags & 1 != 0,
    };
    Some((format!("{name}.bin"), crate::macbinary::encode(&mb)))
}

/// What an export wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exported {
    pub files: usize,
    pub folders: usize,
    /// Files written as MacBinary.
    pub macbinary: usize,
    /// Files left alone because the host already had the same bytes.
    pub unchanged: usize,
    pub errors: Vec<String>,
}

/// Copy `ids` (files and whole folders) into the host folder `dest`. A
/// host file that already holds the same bytes is not written again.
pub fn export(vol: &Volume<'_>, ids: &[u32], dest: &std::path::Path) -> Exported {
    let mut out = Exported::default();
    for &id in ids {
        if let Some(e) = vol.entry(id) {
            export_one(vol, e, dest, &mut out, 0);
        }
    }
    out
}

fn export_one(
    vol: &Volume<'_>,
    e: &Entry,
    dest: &std::path::Path,
    out: &mut Exported,
    depth: usize,
) {
    if depth > 64 {
        return;
    }
    if e.dir {
        let dir = if e.id == 2 {
            dest.to_path_buf()
        } else {
            dest.join(host_name(&e.name))
        };
        if let Err(err) = std::fs::create_dir_all(&dir) {
            out.errors.push(format!("{}: {err}", dir.display()));
            return;
        }
        if e.id != 2 {
            out.folders += 1;
        }
        let kids: Vec<Entry> = vol.children(e.id).cloned().collect();
        for k in &kids {
            export_one(vol, k, &dir, out, depth + 1);
        }
        return;
    }
    let Some((name, bytes)) = export_bytes(vol, e) else {
        out.errors.push(format!("{}: cannot read the file", e.name));
        return;
    };
    let path = dest.join(&name);
    if std::fs::read(&path).ok().as_deref() == Some(&bytes[..]) {
        out.unchanged += 1;
        return;
    }
    match std::fs::write(&path, &bytes) {
        Ok(()) => {
            out.files += 1;
            if name.ends_with(".bin") && e.rsrc_len > 0 {
                out.macbinary += 1;
            }
        }
        Err(err) => out.errors.push(format!("{}: {err}", path.display())),
    }
}

/// A file type or creator as text (`????` for zeros or unprintable).
pub fn four_cc(b: &[u8; 4]) -> String {
    if b.iter().all(|c| (0x20..0x7F).contains(c)) {
        String::from_utf8_lossy(b).into_owned()
    } else {
        "????".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 400K MFS disk: a file whose data fork runs over two allocation
    /// blocks (2 then 5, through the 12-bit map) and a one-block resource
    /// fork, and a second, empty file.
    #[test]
    fn mfs_volumes_are_read() {
        let mut d = vec![0u8; 400 * 1024];
        let m = 1024;
        d[m..m + 2].copy_from_slice(&[0xD2, 0xD7]);
        d[m + 2..m + 6].copy_from_slice(&1000u32.to_be_bytes());
        d[m + 12..m + 14].copy_from_slice(&2u16.to_be_bytes());
        d[m + 14..m + 16].copy_from_slice(&4u16.to_be_bytes()); // directory at sector 4
        d[m + 16..m + 18].copy_from_slice(&12u16.to_be_bytes());
        d[m + 18..m + 20].copy_from_slice(&391u16.to_be_bytes());
        d[m + 20..m + 24].copy_from_slice(&1024u32.to_be_bytes());
        d[m + 28..m + 30].copy_from_slice(&16u16.to_be_bytes()); // blocks from sector 16
        d[m + 30..m + 34].copy_from_slice(&3u32.to_be_bytes());
        d[m + 36] = 7;
        d[m + 37..m + 44].copy_from_slice(b"Old Mac");
        // The map: block 2 -> 5, 5 -> end, 3 -> end.
        let mut set = |n: usize, v: u16| {
            let i = n - 2;
            let at = m + 64 + i * 3 / 2;
            if i.is_multiple_of(2) {
                d[at] = (v >> 4) as u8;
                d[at + 1] = (d[at + 1] & 0x0F) | ((v & 0xF) << 4) as u8;
            } else {
                d[at] = (d[at] & 0xF0) | (v >> 8) as u8;
                d[at + 1] = v as u8;
            }
        };
        set(2, 5);
        set(5, 1);
        set(3, 1);
        let block = |n: usize| 16 * 512 + (n - 2) * 1024;
        let data: Vec<u8> = (0..1500).map(|i| (i % 251) as u8).collect();
        d[block(2)..block(2) + 1024].copy_from_slice(&data[..1024]);
        d[block(5)..block(5) + 476].copy_from_slice(&data[1024..]);
        d[block(3)..block(3) + 10].copy_from_slice(b"RESOURCES!");
        let dir = 4 * 512;
        let mut entry =
            |at: usize, name: &[u8], fi: &[u8; 8], st: u16, len: u32, rst: u16, rlen: u32| {
                let e = &mut d[at..];
                e[0] = 0x80;
                e[2..10].copy_from_slice(fi);
                e[12..14].copy_from_slice(&100i16.to_be_bytes()); // location v
                e[22..24].copy_from_slice(&st.to_be_bytes());
                e[24..28].copy_from_slice(&len.to_be_bytes());
                e[32..34].copy_from_slice(&rst.to_be_bytes());
                e[34..38].copy_from_slice(&rlen.to_be_bytes());
                e[42..46].copy_from_slice(&2000u32.to_be_bytes());
                e[50] = name.len() as u8;
                e[51..51 + name.len()].copy_from_slice(name);
                (51 + name.len() + 1) & !1
            };
        let n = entry(dir, b"MacWrite Doc", b"WORDMACA", 2, 1500, 3, 10);
        entry(dir + n, b"Empty", b"TEXTttxt", 0, 0, 0, 0);
        let v = Volume::open(&d).unwrap();
        assert_eq!(v.format, Format::Mfs);
        assert_eq!(v.name, "Old Mac");
        let files: Vec<&Entry> = v.children(2).collect();
        assert_eq!(files.len(), 2);
        let doc = files.iter().find(|e| e.name == "MacWrite Doc").unwrap();
        assert_eq!((&doc.file_type, &doc.creator), (b"WORD", b"MACA"));
        assert_eq!(doc.location().0, 100);
        assert_eq!(doc.created, 2000);
        assert_eq!(v.read(doc, false).unwrap(), data);
        assert_eq!(v.read(doc, true).unwrap(), b"RESOURCES!");
        let empty = files.iter().find(|e| e.name == "Empty").unwrap();
        assert_eq!(v.read(empty, false).unwrap(), b"");
    }

    /// Every volume of a partitioned disk can be opened, not only the first.
    #[test]
    fn a_second_partition_opens() {
        let vol = |name: &str| {
            let root = crate::hfs_tree::TreeDir {
                files: vec![crate::hfs_tree::TreeFile {
                    name: format!("{name} file"),
                    data: name.as_bytes().to_vec(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            crate::hfs_tree::build_tree(name, &root, 800 * 1024, 0).unwrap()
        };
        let (a, b) = (vol("First"), vol("Second"));
        let mut d = vec![0u8; 64 * 512];
        d[0..2].copy_from_slice(b"ER");
        d[2..4].copy_from_slice(&512u16.to_be_bytes());
        for (i, (name, start)) in [("First", 64u32), ("Second", 64 + 1600)].iter().enumerate() {
            let e = &mut d[512 * (1 + i)..512 * (2 + i)];
            e[0..2].copy_from_slice(b"PM");
            e[4..8].copy_from_slice(&2u32.to_be_bytes());
            e[8..12].copy_from_slice(&start.to_be_bytes());
            e[12..16].copy_from_slice(&1600u32.to_be_bytes());
            e[16..16 + name.len()].copy_from_slice(name.as_bytes());
            e[48..57].copy_from_slice(b"Apple_HFS");
        }
        d.extend_from_slice(&a);
        d.extend_from_slice(&b);
        assert_eq!(Volume::open(&d).unwrap().name, "First");
        let parts = crate::partition::list(&d);
        let v = Volume::open_at(&d, parts[1].start, parts[1].len).unwrap();
        assert_eq!(v.name, "Second");
        assert_eq!(v.info.start, (64 + 1600) * 512);
        let f = v.children(2).next().unwrap();
        assert_eq!(v.read(f, false).unwrap(), b"Second");
        let ranges = v.fork_ranges(f, false).unwrap();
        assert_eq!(ranges.len(), 1);
        let (at, n) = ranges[0];
        assert_eq!(&d[at as usize..(at + n) as usize], b"Second");
    }
    use crate::hfs_tree::{build_tree, TreeDir, TreeFile};

    fn sample() -> Vec<u8> {
        let big: Vec<u8> = (0..200_000u32).map(|i| (i * 7) as u8).collect();
        let root = TreeDir {
            name: String::new(),
            files: vec![
                TreeFile {
                    name: "Read Me".into(),
                    file_type: *b"TEXT",
                    creator: *b"ttxt",
                    data: b"Hello from the guest.\r".to_vec(),
                    ..TreeFile::default()
                },
                TreeFile {
                    name: "App/odd?".into(),
                    file_type: *b"APPL",
                    creator: *b"Fred",
                    data: big.clone(),
                    rsrc: vec![1, 2, 3, 4, 5],
                    ..TreeFile::default()
                },
            ],
            dirs: vec![TreeDir {
                name: "Folder".into(),
                files: vec![TreeFile {
                    name: "Inner".into(),
                    file_type: *b"TEXT",
                    creator: *b"ttxt",
                    data: vec![9; 3000],
                    ..TreeFile::default()
                }],
                dirs: Vec::new(),
            }],
        };
        build_tree("Explorer", &root, 1440 * 1024, 0).expect("volume")
    }

    #[test]
    fn an_hfs_volume_lists_its_tree_and_reads_both_forks() {
        let img = sample();
        let vol = Volume::open(&img).expect("open");
        assert_eq!((vol.format, vol.name.as_str()), (Format::Hfs, "Explorer"));
        let names: Vec<&str> = vol.children(2).map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Folder", "App/odd?", "Read Me"], "folders first");
        let app = vol.children(2).find(|e| e.name.starts_with("App")).unwrap();
        assert_eq!((&app.file_type, &app.creator), (b"APPL", b"Fred"));
        assert_eq!((app.data_len, app.rsrc_len), (200_000, 5));
        let data = vol.read(app, false).unwrap();
        assert_eq!(data.len(), 200_000);
        assert_eq!(data[12345], (12345u32 * 7) as u8);
        assert_eq!(vol.read(app, true).unwrap(), vec![1, 2, 3, 4, 5]);
        let folder = vol.children(2).find(|e| e.dir).unwrap();
        let inner = vol.children(folder.id).next().unwrap();
        assert_eq!(vol.path(inner), ["Folder", "Inner"]);
        // The same volume behind a partition map.
        let disk = crate::hda::build_hda(&[0u8; 1024], &img);
        let vol = Volume::open(&disk).expect("partitioned");
        assert_eq!(vol.name, "Explorer");
    }

    #[test]
    fn export_writes_data_forks_plainly_and_resource_forks_as_macbinary() {
        let img = sample();
        let vol = Volume::open(&img).unwrap();
        let dir = std::env::temp_dir().join(format!("hfs-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = export(&vol, &[2], &dir);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!((r.files, r.folders, r.macbinary), (3, 1, 1));
        assert_eq!(
            std::fs::read(dir.join("Read Me")).unwrap(),
            b"Hello from the guest.\r"
        );
        assert_eq!(
            std::fs::read(dir.join("Folder").join("Inner")).unwrap(),
            vec![9; 3000]
        );
        let bin = std::fs::read(dir.join("App_odd_.bin")).unwrap();
        let mb = crate::macbinary::decode(&bin, true).expect("MacBinary");
        assert_eq!(
            (&mb.file_type, mb.rsrc.len(), mb.data.len()),
            (b"APPL", 5, 200_000)
        );
        // Again: nothing changed, nothing written.
        let again = export(&vol, &[2], &dir);
        assert_eq!((again.files, again.unchanged), (0, 3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_are_made_safe_for_the_host_and_mac_roman_is_decoded() {
        assert_eq!(host_name("a:b/c?"), "a_b_c_");
        assert_eq!(host_name("Trailing. "), "Trailing");
        assert_eq!(mac_roman(&[b'M', 0x8E, b't']), "Mét");
        assert_eq!(four_cc(b"APPL"), "APPL");
        assert_eq!(four_cc(&[0; 4]), "????");
        assert!(Volume::open(&vec![0u8; 4096]).is_err());
    }
}
