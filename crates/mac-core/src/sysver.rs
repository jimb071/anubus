//! Which Mac OS a boot volume holds: the version of the `System` file in
//! its System Folder (its `'vers'` resource), read from a disk image
//! without running anything.
//!
//! The image may be an Apple-partitioned disk (the first `Apple_HFS`
//! partition is used) or a bare volume (a floppy, an `.hfv`). On an HFS
//! volume the System Folder is the blessed folder (`drFndrInfo[0]` of the
//! master directory block) or, failing that, a folder called
//! "System Folder" at the root; the catalog B-tree's leaf nodes are walked
//! (the catalog's first three extents only) for the folder and the file
//! `System` of type `zsys` (`ZSYS` in System 6) in it, whose resource fork (first three extents)
//! holds `'vers'` ID 1 and ID 2 (the newer is taken; else any `'vers'`):
//! byte 0 the major version, byte 1 the minor and bug-fix digits (BCD).
//!
//! An HFS Plus volume (signature `H+`/`HX`, or an HFS wrapper embedding
//! one) is reported as such without reading further: HFS Plus came with
//! Mac OS 8.1, so the system on it is 8.1 or later.

/// A system version, as `'vers'` gives it (7.5.5 = 7, 5, 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u8,
    pub minor: u8,
    pub bug: u8,
}

impl Version {
    pub const fn new(major: u8, minor: u8, bug: u8) -> Version {
        Version { major, minor, bug }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.bug == 0 {
            write!(f, "{}.{}", self.major, self.minor)
        } else {
            write!(f, "{}.{}.{}", self.major, self.minor, self.bug)
        }
    }
}

/// What a boot volume holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootSystem {
    /// An HFS volume whose System file says this version.
    Hfs(Version),
    /// An HFS Plus volume: Mac OS 8.1 or later.
    HfsPlus,
}

impl BootSystem {
    /// The oldest version the volume can hold.
    pub fn at_least(&self) -> Version {
        match self {
            BootSystem::Hfs(v) => *v,
            BootSystem::HfsPlus => Version::new(8, 1, 0),
        }
    }
}

impl std::fmt::Display for BootSystem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BootSystem::Hfs(v) if v.major >= 8 => write!(f, "Mac OS {v}"),
            BootSystem::Hfs(v) => write!(f, "System {v}"),
            BootSystem::HfsPlus => write!(f, "an HFS Plus volume (Mac OS 8.1 or later)"),
        }
    }
}

fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// The volume inside an image: the first `Apple_HFS` partition of a
/// partitioned disk, else the image itself.
pub fn volume(image: &[u8]) -> &[u8] {
    if image.get(0..2) == Some(b"ER") && image.get(512..514) == Some(b"PM") {
        let count = be32(image, 512 + 4).unwrap_or(0).min(64) as usize;
        for i in 0..count {
            let e = 512 * (1 + i);
            if image.get(e..e + 2) != Some(b"PM") {
                break;
            }
            let kind = image.get(e + 48..e + 80).unwrap_or(&[]);
            let kind = &kind[..kind.iter().position(|&c| c == 0).unwrap_or(kind.len())];
            if kind == b"Apple_HFS" {
                let start = be32(image, e + 8).unwrap_or(0) as usize * 512;
                let len = be32(image, e + 12).unwrap_or(0) as usize * 512;
                return image
                    .get(start..(start + len).min(image.len()))
                    .unwrap_or(&[]);
            }
        }
    }
    image
}

/// The system on a boot volume, if it can be told: `None` for a volume
/// without a System Folder or System file (a data disk), or one this
/// reader cannot follow.
pub fn boot_system(image: &[u8]) -> Option<BootSystem> {
    let vol = volume(image);
    let mdb = vol.get(0x400..0x600)?;
    match &mdb[0..2] {
        b"H+" | b"HX" => return Some(BootSystem::HfsPlus),
        b"BD" => {}
        _ => return None,
    }
    // An HFS wrapper around an HFS Plus volume.
    if &mdb[0x7C..0x7E] == b"H+" {
        return Some(BootSystem::HfsPlus);
    }
    Hfs::new(vol)?.system_version().map(BootSystem::Hfs)
}

struct Hfs<'a> {
    vol: &'a [u8],
    block: usize,
    first: usize,
    catalog: Vec<u8>,
    /// The extents overflow file (more extents of fragmented forks).
    overflow: Vec<u8>,
    blessed: u32,
}

impl<'a> Hfs<'a> {
    fn new(vol: &'a [u8]) -> Option<Hfs<'a>> {
        let m = 0x400;
        let block = be32(vol, m + 0x14)? as usize;
        let first = be16(vol, m + 0x1C)? as usize * 512;
        let blessed = be32(vol, m + 0x5C)?;
        if block == 0 || !block.is_multiple_of(512) {
            return None;
        }
        let mut h = Hfs {
            vol,
            block,
            first,
            catalog: Vec::new(),
            overflow: Vec::new(),
            blessed,
        };
        let xsize = be32(vol, m + 0x82)? as usize;
        h.overflow = h.extents(vol.get(m + 0x86..m + 0x92)?, xsize, None)?;
        let size = be32(vol, m + 0x92)? as usize;
        // The catalog (file 4) also continues in the overflow file once it
        // has grown in more than three pieces.
        h.catalog = h.extents(vol.get(m + 0x96..m + 0xA2)?, size, Some((4, 0)))?;
        Some(h)
    }

    /// Bytes of a fork: its first three extents (start, count pairs), then
    /// for a fork of `(file ID, fork type)` the further extents in the
    /// extents overflow file, in order of their first allocation block.
    fn extents(&self, rec: &[u8], len: usize, file: Option<(u32, u8)>) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        let take = |out: &mut Vec<u8>, rec: &[u8]| -> Option<()> {
            for k in 0..3 {
                let start = be16(rec, 4 * k)? as usize;
                let count = be16(rec, 4 * k + 2)? as usize;
                let at = self.first + start * self.block;
                out.extend_from_slice(self.vol.get(at..at + count * self.block)?);
            }
            Some(())
        };
        take(&mut out, rec)?;
        if let Some((id, fork)) = file {
            let mut more: Vec<(u16, &[u8])> = Vec::new();
            for (key, data) in leaf_records(&self.overflow) {
                if key.get(1) == Some(&fork) && be32(key, 2) == Some(id) {
                    more.push((be16(key, 6)?, data));
                }
            }
            more.sort_by_key(|m| m.0);
            for (_, rec) in more {
                if out.len() >= len {
                    break;
                }
                take(&mut out, rec)?;
            }
        }
        if out.len() < len {
            return None;
        }
        out.truncate(len);
        Some(out)
    }

    /// Every catalog leaf record: (parent ID, name, record data).
    fn leaves(&self) -> Vec<(u32, &[u8], &[u8])> {
        leaf_records(&self.catalog)
            .into_iter()
            .filter_map(|(key, data)| {
                let par = be32(key, 2)?;
                let nlen = usize::from(*key.get(6)?);
                Some((par, key.get(7..7 + nlen).unwrap_or(&[]), data))
            })
            .collect()
    }

    fn system_version(&self) -> Option<Version> {
        let leaves = self.leaves();
        let folder = if self.blessed != 0 {
            self.blessed
        } else {
            leaves
                .iter()
                .find(|(par, name, d)| {
                    *par == 2
                        && d.first() == Some(&1)
                        && name.eq_ignore_ascii_case(b"System Folder")
                })
                .and_then(|(_, _, d)| be32(d, 6))?
        };
        let (_, _, f) = leaves.iter().find(|(par, name, d)| {
            *par == folder
                && d.first() == Some(&2)
                && name.eq_ignore_ascii_case(b"System")
                && matches!(d.get(4..8), Some(b"zsys" | b"ZSYS"))
        })?;
        let rlen = be32(f, 36)? as usize;
        let id = be32(f, 20)?;
        let rsrc = self.extents(f.get(86..98)?, rlen, Some((id, 0xFF)))?;
        vers(&rsrc)
    }
}

/// The system on the boot volume in an image file: raw, Disk Copy 4.2,
/// Apple-partitioned or a bare volume, or a sparse (`MCSPARSE`) image. Only
/// the first 64 MB are read (the partition map and, on installed systems,
/// the catalog); `None` when nothing can be told.
pub fn boot_system_file(path: &std::path::Path) -> Option<BootSystem> {
    use std::io::Read;
    const PREFIX: usize = 64 << 20;
    let bytes = match crate::sparse::SparseImage::open_read_only(path) {
        Ok(s) => {
            let mut buf = vec![0u8; (s.len() as usize).min(PREFIX)];
            s.read_at(0, &mut buf).ok()?;
            buf
        }
        Err(_) => {
            let mut buf = Vec::new();
            std::fs::File::open(path)
                .ok()?
                .take(PREFIX as u64)
                .read_to_end(&mut buf)
                .ok()?;
            match crate::DiskImage::from_bytes(&buf) {
                Ok(d) if d.data.len() < buf.len() => d.data,
                _ => buf,
            }
        }
    };
    boot_system(&bytes)
}

/// Every leaf record of an HFS B-tree file, following the leaf chain:
/// (key from its length byte on, record data).
fn leaf_records(tree: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    let Some(node_size) = be16(tree, 14 + 18).map(usize::from) else {
        return out;
    };
    let Some(mut node) = be32(tree, 14 + 10) else {
        return out;
    };
    let mut guard = 0;
    while node != 0 && guard < 100_000 && node_size >= 512 {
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
                let Some(key_len) = n.get(off).map(|&k| usize::from(k)) else {
                    continue;
                };
                let data_at = off + ((key_len + 2) & !1);
                if let (Some(key), Some(data)) = (n.get(off..off + key_len + 1), n.get(data_at..)) {
                    out.push((key, data));
                }
            }
        }
        node = be32(n, 0).unwrap_or(0);
    }
    out
}

/// The version in a resource fork's `'vers'` resources: the newer of ID 1
/// (the file's own version) and ID 2 (the release it belongs to), else the
/// first one. A System file an update changed keeps its own: the System
/// 7.5.3 CD's System file says 7.5 in ID 1 and 7.5.3 in ID 2.
pub fn vers(rsrc: &[u8]) -> Option<Version> {
    let data_off = be32(rsrc, 0)? as usize;
    let map = be32(rsrc, 4)? as usize;
    let types = map + be16(rsrc, map + 24)? as usize;
    let ntypes = be16(rsrc, types)?.wrapping_add(1) as usize;
    let read = |off: usize| {
        let at = data_off + off + 4;
        let (major, minor) = (*rsrc.get(at)?, *rsrc.get(at + 1)?);
        let bcd = |b: u8| (b >> 4) * 10 + (b & 0xF);
        Some(Version::new(bcd(major), minor >> 4, minor & 0xF))
    };
    for t in 0..ntypes {
        let e = types + 2 + 8 * t;
        if rsrc.get(e..e + 4)? != b"vers" {
            continue;
        }
        let count = be16(rsrc, e + 4)? as usize + 1;
        let refs = types + be16(rsrc, e + 6)? as usize;
        let (mut first, mut best) = (None, None);
        for r in 0..count {
            let re = refs + 12 * r;
            let id = be16(rsrc, re)? as i16;
            let off = (be32(rsrc, re + 4)? & 0x00FF_FFFF) as usize;
            first = first.or(Some(off));
            if matches!(id, 1 | 2) {
                best = best.max(read(off));
            }
        }
        return best.or_else(|| first.and_then(read));
    }
    None
}

/// A resource fork holding one `'vers'` resource (ID 1) for `v`, as a
/// System file carries it (for tests and tools).
pub fn vers_fork(v: Version) -> Vec<u8> {
    vers_fork_ids(&[(1, v)])
}

/// A resource fork holding a `'vers'` resource for each `(ID, version)`.
pub fn vers_fork_ids(list: &[(i16, Version)]) -> Vec<u8> {
    let bcd = |n: u8| (n / 10) << 4 | (n % 10);
    let mut data = Vec::new();
    let mut offsets = Vec::new();
    for (_, v) in list {
        let short = format!("{v}");
        let mut res = vec![bcd(v.major), v.minor << 4 | v.bug, 0x80, 0, 0, 0];
        res.push(short.len() as u8);
        res.extend_from_slice(short.as_bytes());
        res.push(0);
        offsets.push(data.len() as u32);
        data.extend_from_slice(&(res.len() as u32).to_be_bytes());
        data.extend_from_slice(&res);
    }
    let data_off = 256usize;
    // Map: 16 header copy + 4 handle + 2 file ref + 2 attrs + 2 type list
    // offset + 2 name list offset; type list: count-1, one entry; the refs.
    let mut map = vec![0u8; 28];
    map[24..26].copy_from_slice(&28u16.to_be_bytes());
    let name_list = 28 + 2 + 8 + 12 * list.len();
    map[26..28].copy_from_slice(&(name_list as u16).to_be_bytes());
    map.extend_from_slice(&0u16.to_be_bytes());
    map.extend_from_slice(b"vers");
    map.extend_from_slice(&(list.len() as u16 - 1).to_be_bytes());
    map.extend_from_slice(&10u16.to_be_bytes());
    for ((id, _), off) in list.iter().zip(offsets) {
        map.extend_from_slice(&id.to_be_bytes());
        map.extend_from_slice(&0xFFFFu16.to_be_bytes());
        map.extend_from_slice(&off.to_be_bytes());
        map.extend_from_slice(&0u32.to_be_bytes());
    }
    let map_off = data_off + data.len();
    let mut fork = vec![0u8; data_off];
    fork[0..4].copy_from_slice(&(data_off as u32).to_be_bytes());
    fork[4..8].copy_from_slice(&(map_off as u32).to_be_bytes());
    fork[8..12].copy_from_slice(&(data.len() as u32).to_be_bytes());
    fork[12..16].copy_from_slice(&(map.len() as u32).to_be_bytes());
    fork.extend_from_slice(&data);
    fork.extend_from_slice(&map);
    fork
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hfs_tree::{build_tree, TreeDir, TreeFile};

    fn system_volume(v: Version) -> Vec<u8> {
        let system = TreeFile {
            name: "System".into(),
            file_type: *b"zsys",
            creator: *b"MACS",
            rsrc: vers_fork(v),
            ..TreeFile::default()
        };
        let finder = TreeFile {
            name: "Finder".into(),
            file_type: *b"FNDR",
            creator: *b"MACS",
            data: vec![0; 100],
            ..TreeFile::default()
        };
        let root = TreeDir {
            name: String::new(),
            files: vec![TreeFile {
                name: "Read Me".into(),
                file_type: *b"TEXT",
                creator: *b"ttxt",
                data: b"hello".to_vec(),
                ..TreeFile::default()
            }],
            dirs: vec![
                TreeDir {
                    name: "Applications".into(),
                    ..TreeDir::default()
                },
                TreeDir {
                    name: "System Folder".into(),
                    files: vec![finder, system],
                    dirs: Vec::new(),
                },
            ],
        };
        build_tree("Boot", &root, 800 * 1024, 0).expect("volume")
    }

    /// ID 2, the release, counts when it is newer than the file's own ID 1
    /// (the System 7.5.3 CD); other IDs only when neither is there.
    #[test]
    fn the_newer_of_vers_1_and_2_is_the_system_s_version() {
        let v = Version::new;
        assert_eq!(
            vers(&vers_fork_ids(&[(1, v(7, 5, 0)), (2, v(7, 5, 3))])),
            Some(v(7, 5, 3))
        );
        assert_eq!(
            vers(&vers_fork_ids(&[(2, v(7, 5, 0)), (1, v(7, 5, 5))])),
            Some(v(7, 5, 5))
        );
        assert_eq!(
            vers(&vers_fork_ids(&[(1, v(7, 1, 0)), (3, v(9, 0, 0))])),
            Some(v(7, 1, 0))
        );
        assert_eq!(vers(&vers_fork_ids(&[(5, v(6, 0, 8))])), Some(v(6, 0, 8)));
    }

    #[test]
    fn the_system_file_s_vers_resource_gives_the_version() {
        for v in [
            Version::new(6, 0, 8),
            Version::new(7, 1, 0),
            Version::new(7, 5, 5),
            Version::new(9, 2, 2),
        ] {
            assert_eq!(vers(&vers_fork(v)), Some(v));
            let vol = system_volume(v);
            assert_eq!(boot_system(&vol), Some(BootSystem::Hfs(v)), "{v}");
            // The same volume inside an Apple partition map.
            let disk = crate::hda::build_hda(&[0u8; 1024], &vol);
            assert_eq!(
                boot_system(&disk),
                Some(BootSystem::Hfs(v)),
                "{v} partitioned"
            );
        }
        assert_eq!(format!("{}", Version::new(7, 5, 5)), "7.5.5");
        assert_eq!(
            format!("{}", BootSystem::Hfs(Version::new(8, 1, 0))),
            "Mac OS 8.1"
        );
    }

    /// A catalog that grew in more than three pieces continues in the
    /// extents overflow file (as on a disk the System 7.5.3 Installer
    /// filled): its version is still read.
    #[test]
    fn a_catalog_continued_in_the_overflow_file_is_read() {
        let v = Version::new(7, 5, 3);
        let mut vol = system_volume(v);
        let rd16 = |b: &[u8], o: usize| usize::from(u16::from_be_bytes([b[o], b[o + 1]]));
        let (al, first) = (be32(&vol, 0x414).unwrap() as usize, rd16(&vol, 0x41C) * 512);
        let (ct_start, ct_count) = (rd16(&vol, 0x496), rd16(&vol, 0x498));
        assert!(ct_count > 1);
        // The MDB keeps the first block; the rest moves to the overflow file.
        vol[0x498..0x49A].copy_from_slice(&1u16.to_be_bytes());
        let xt = first + rd16(&vol, 0x486) * al;
        let hdr = xt + 14;
        vol[hdr..hdr + 2].copy_from_slice(&1u16.to_be_bytes()); // depth
        for (at, x) in [(2, 1u32), (6, 1), (10, 1), (14, 1)] {
            // root, records, first leaf, last leaf
            vol[hdr + at..hdr + at + 4].copy_from_slice(&x.to_be_bytes());
        }
        let leaf = xt + 512;
        vol[leaf..leaf + 512].fill(0);
        vol[leaf + 8] = 0xFF;
        vol[leaf + 9] = 1;
        vol[leaf + 10..leaf + 12].copy_from_slice(&1u16.to_be_bytes());
        // Key: length 7, data fork, file 4 (the catalog), from block 1.
        vol[leaf + 14..leaf + 22].copy_from_slice(&[7, 0, 0, 0, 0, 4, 0, 1]);
        vol[leaf + 22..leaf + 24].copy_from_slice(&(ct_start as u16 + 1).to_be_bytes());
        vol[leaf + 24..leaf + 26].copy_from_slice(&(ct_count as u16 - 1).to_be_bytes());
        vol[leaf + 510..leaf + 512].copy_from_slice(&14u16.to_be_bytes());
        vol[leaf + 508..leaf + 510].copy_from_slice(&34u16.to_be_bytes());
        assert_eq!(boot_system(&vol), Some(BootSystem::Hfs(v)));
    }

    #[test]
    fn data_disks_and_hfs_plus_are_told_apart() {
        // No System Folder: nothing to say.
        let root = TreeDir {
            name: String::new(),
            files: vec![TreeFile {
                name: "Notes".into(),
                file_type: *b"TEXT",
                creator: *b"ttxt",
                data: vec![1; 10],
                ..TreeFile::default()
            }],
            dirs: Vec::new(),
        };
        let data = build_tree("Data", &root, 800 * 1024, 0).unwrap();
        assert_eq!(boot_system(&data), None);
        // HFS Plus: 8.1 or later, bare or inside an HFS wrapper.
        let mut plus = vec![0u8; 4096];
        plus[0x400..0x402].copy_from_slice(b"H+");
        assert_eq!(boot_system(&plus), Some(BootSystem::HfsPlus));
        let mut wrapped = data.clone();
        wrapped[0x47C..0x47E].copy_from_slice(b"H+");
        assert_eq!(boot_system(&wrapped), Some(BootSystem::HfsPlus));
        assert_eq!(BootSystem::HfsPlus.at_least(), Version::new(8, 1, 0));
        assert_eq!(boot_system(&[0; 100]), None);
    }
}
