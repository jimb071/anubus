//! Apple Partition Maps: every partition of a partitioned disk (hard disk
//! images, hybrid CDs), so any of its volumes can be opened, not only the
//! first `Apple_HFS` one.
//!
//! Block 0 is the Driver Descriptor Map (`ER`, block size at offset 2);
//! the map's entries (`PM`) follow, one a block. Hard disks use 512-byte
//! blocks; some CDs use 2048-byte blocks for both the entries and the
//! start and size fields. Entry fields: `pmMapBlkCnt` +4 (entries in the
//! map), `pmPyPartStart` +8, `pmPartBlkCnt` +12, `pmPartName` +16 (32
//! bytes), `pmParType` +48 (32 bytes), `pmLgDataStart` +80 and
//! `pmDataCnt` +84 (where the file system starts and how long it is, in
//! blocks from the partition's start).

use crate::hfs_read::Disk;

/// One partition-map entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partition {
    /// 1-based position in the map (the map itself is usually 1).
    pub index: usize,
    pub name: String,
    /// `Apple_HFS`, `Apple_Driver43`, `Apple_partition_map`, `Apple_Free`...
    pub kind: String,
    /// Byte offset and length of the file system within the image.
    pub start: u64,
    pub len: u64,
}

/// The kind [`volumes`] gives an ISO 9660 volume (not a partition type).
pub const ISO9660: &str = "ISO 9660";
/// The kind [`volumes`] gives an HFS volume at the start of a disk with no
/// partition map, when the disk also has an ISO 9660 volume.
pub const WHOLE_DISK: &str = "Whole disk";
/// The index [`volumes`] gives the ISO 9660 volume (past any map's 256).
pub const ISO_INDEX: usize = 9660;

impl Partition {
    /// A partition that holds a volume (HFS, HFS Plus or MFS), or one of
    /// the volumes [`volumes`] adds.
    pub fn is_volume(&self) -> bool {
        self.kind.eq_ignore_ascii_case("Apple_HFS")
            || self.kind.eq_ignore_ascii_case("Apple_HFSX")
            || self.is_iso()
            || self.kind == WHOLE_DISK
    }

    pub fn is_iso(&self) -> bool {
        self.kind == ISO9660
    }
}

/// Every volume a disk offers: its partitions ([`list`]), and on a CD the
/// ISO 9660 volume (descriptors at 32 KB, from the start of the disk) last,
/// so a Mac/PC hybrid shows both. A hybrid without a map, whose HFS volume
/// starts the disk, gets that volume first as [`WHOLE_DISK`] (index 0).
/// Empty for a disk with neither a map nor an ISO volume.
pub fn volumes(disk: &dyn Disk) -> Vec<Partition> {
    let mut out = list(disk);
    if crate::iso9660::is_iso(disk, 0) {
        let name = crate::iso9660::read(disk, 0).map_or(String::new(), |v| v.name);
        if out.is_empty() && matches!(disk.read(1024, 2).as_deref(), Some(b"BD" | b"H+" | b"HX")) {
            out.push(Partition {
                index: 0,
                name: String::new(),
                kind: WHOLE_DISK.into(),
                start: 0,
                len: disk.size(),
            });
        }
        out.push(Partition {
            index: ISO_INDEX,
            name,
            kind: ISO9660.into(),
            start: 0,
            len: disk.size(),
        });
    }
    out
}

fn be16(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 2)
        .map_or(0, |s| u64::from(u16::from_be_bytes([s[0], s[1]])))
}

fn be32(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 4).map_or(0, |s| {
        u64::from(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    })
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    crate::hfs_read::mac_roman(&b[..end])
}

/// The partitions of an Apple-partitioned disk, in map order; empty when
/// the image has no partition map (a bare volume or a floppy).
pub fn list(disk: &dyn Disk) -> Vec<Partition> {
    let size = disk.size();
    let Some(head) = disk.read(0, 512) else {
        return Vec::new();
    };
    if head.get(0..2) != Some(b"ER") {
        return Vec::new();
    }
    // The entries are 512 bytes apart (hard disks, most CDs) or a
    // 2048-byte block apart, as the driver descriptor's block size says.
    let ddm_block = be16(&head, 2);
    let block = [512u64, 2048]
        .into_iter()
        .filter(|&b| b == 512 || b == ddm_block)
        .find(|&b| disk.read(b, 2).as_deref() == Some(b"PM"));
    let Some(block) = block else {
        return Vec::new();
    };
    let first = disk.read(block, 512).unwrap_or_default();
    let count = be32(&first, 4).clamp(1, 256);
    let mut out = Vec::new();
    for i in 0..count {
        let Some(e) = disk.read(block * (1 + i), 512) else {
            break;
        };
        if e.get(0..2) != Some(b"PM") {
            break;
        }
        let part_start = be32(&e, 8) * block;
        let part_len = be32(&e, 12) * block;
        let data_start = be32(&e, 80) * block;
        let data_len = match be32(&e, 84) * block {
            0 => part_len.saturating_sub(data_start),
            n => n,
        };
        let start = part_start + data_start;
        out.push(Partition {
            index: i as usize + 1,
            name: text(&e[16..48]),
            kind: text(&e[48..80]),
            start,
            len: data_len.min(size.saturating_sub(start)),
        });
    }
    out
}

/// A window onto part of a disk (a partition), itself a [`Disk`].
pub struct Slice<'a> {
    pub disk: &'a dyn Disk,
    pub start: u64,
    pub len: u64,
}

impl Disk for Slice<'_> {
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        if off.checked_add(len as u64)? > self.len {
            return None;
        }
        self.disk.read(self.start + off, len)
    }
    fn size(&self) -> u64 {
        self.len
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A disk with a map of `entries` (name, type, start, blocks), using
    /// `block`-byte blocks.
    pub(crate) fn mapped(block: usize, entries: &[(&str, &str, u32, u32)], size: usize) -> Vec<u8> {
        let mut d = vec![0u8; size];
        d[0..2].copy_from_slice(b"ER");
        d[2..4].copy_from_slice(&(block as u16).to_be_bytes());
        for (i, (name, kind, start, blocks)) in entries.iter().enumerate() {
            let e = &mut d[block * (1 + i)..block * (1 + i) + 512];
            e[0..2].copy_from_slice(b"PM");
            e[4..8].copy_from_slice(&(entries.len() as u32).to_be_bytes());
            e[8..12].copy_from_slice(&start.to_be_bytes());
            e[12..16].copy_from_slice(&blocks.to_be_bytes());
            e[16..16 + name.len()].copy_from_slice(name.as_bytes());
            e[48..48 + kind.len()].copy_from_slice(kind.as_bytes());
            e[84..88].copy_from_slice(&blocks.to_be_bytes());
        }
        d
    }

    #[test]
    fn every_partition_is_listed() {
        let d = mapped(
            512,
            &[
                ("Apple", "Apple_partition_map", 1, 63),
                ("Macintosh", "Apple_Driver43", 64, 32),
                ("One", "Apple_HFS", 96, 1000),
                ("Two", "Apple_HFS", 1096, 2000),
            ],
            3096 * 512,
        );
        let p = list(&d);
        assert_eq!(p.len(), 4);
        assert_eq!(p[2].name, "One");
        assert!(p[2].is_volume() && p[3].is_volume() && !p[1].is_volume());
        assert_eq!((p[3].start, p[3].len), (1096 * 512, 2000 * 512));
        let s = Slice {
            disk: &d,
            start: p[3].start,
            len: p[3].len,
        };
        assert_eq!(s.size(), 2000 * 512);
        assert!(s.read(2000 * 512 - 1, 2).is_none());
    }

    /// A disk known by the pieces written to it; the rest reads as
    /// zeros. For images larger than a test should hold in memory.
    pub(crate) struct Far {
        pub size: u64,
        pub pieces: Vec<(u64, Vec<u8>)>,
    }

    impl Disk for Far {
        fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
            if off.checked_add(len as u64)? > self.size {
                return None;
            }
            let mut out = vec![0u8; len];
            for (at, piece) in &self.pieces {
                let from = off.max(*at);
                let to = (off + len as u64).min(at + piece.len() as u64);
                if from < to {
                    out[(from - off) as usize..(to - off) as usize]
                        .copy_from_slice(&piece[(from - at) as usize..(to - at) as usize]);
                }
            }
            Some(out)
        }
        fn size(&self) -> u64 {
            self.size
        }
    }

    /// A DVD's partitions lie beyond 2 GiB and 4 GiB: their byte offsets
    /// are block numbers times the block size in 64 bits.
    #[test]
    fn partitions_beyond_4_gib_are_where_the_map_says() {
        const GIB: u64 = 1 << 30;
        // 2048-byte blocks: block 1,100,000 is at 2.1 GiB, block 2,200,000
        // at 4.2 GiB (the block number times 2048 no longer fits 32 bits).
        let map = mapped(
            2048,
            &[
                ("Apple", "Apple_partition_map", 1, 3),
                ("Low", "Apple_HFS", 1_100_000, 1_000),
                ("High", "Apple_HFS", 2_200_000, 300_000),
            ],
            4 * 2048,
        );
        let disk = Far {
            size: 6 * GIB,
            pieces: vec![
                (0, map),
                (1_100_000 * 2048, b"low partition".to_vec()),
                (2_200_000 * 2048, b"high partition".to_vec()),
                (2_499_999 * 2048 + 2040, b"its end.".to_vec()),
            ],
        };
        let p = list(&disk);
        assert_eq!(p.len(), 3);
        assert_eq!((p[1].start, p[1].len), (1_100_000 * 2048, 1_000 * 2048));
        assert_eq!((p[2].start, p[2].len), (2_200_000 * 2048, 300_000 * 2048));
        assert!(p[1].start > 2 * GIB && p[2].start > 4 * GIB);
        let slice = |n: usize| Slice {
            disk: &disk,
            start: p[n].start,
            len: p[n].len,
        };
        assert_eq!(slice(1).read(0, 13).unwrap(), b"low partition");
        assert_eq!(slice(2).read(0, 14).unwrap(), b"high partition");
        assert_eq!(slice(2).read(300_000 * 2048 - 8, 8).unwrap(), b"its end.");
        assert!(slice(2).read(300_000 * 2048 - 7, 8).is_none());
        // 512-byte blocks: block 9,000,000 is at 4.29 GiB.
        let map = mapped(
            512,
            &[
                ("Apple", "Apple_partition_map", 1, 63),
                ("Far", "Apple_HFS", 9_000_000, 2_000_000),
            ],
            64 * 512,
        );
        let disk = Far {
            size: 6 * GIB,
            pieces: vec![(0, map), (9_000_000 * 512, b"far".to_vec())],
        };
        let p = list(&disk);
        assert_eq!((p[1].start, p[1].len), (9_000_000 * 512, 2_000_000 * 512));
        assert_eq!(disk.read(p[1].start, 3).unwrap(), b"far");
        // A map that says more than the disk holds is cut to the disk.
        let disk = Far {
            size: 9_000_000 * 512 + 4096,
            pieces: disk.pieces,
        };
        assert_eq!(list(&disk)[1].len, 4096);
    }

    #[test]
    fn cd_maps_with_2048_byte_blocks_and_no_map() {
        let d = mapped(
            2048,
            &[
                ("Apple", "Apple_partition_map", 1, 2),
                ("CD", "Apple_HFS", 3, 100),
            ],
            103 * 2048,
        );
        let p = list(&d);
        assert_eq!((p[1].start, p[1].len), (3 * 2048, 100 * 2048));
        assert!(list(&vec![0u8; 4096]).is_empty());
    }
}
