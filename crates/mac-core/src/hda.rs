//! Builder for Apple-partitioned SCSI hard disk images (`.hda`).
//!
//! Layout (512-byte blocks), as the Macintosh ROM's SCSI boot code expects:
//!
//! | block | contents |
//! |---|---|
//! | 0 | Driver Descriptor Map (`ER`) listing the driver(s) |
//! | 1..=3 | Apple Partition Map entries (`PM`): the map itself, the driver, the HFS volume |
//! | 4..63 | rest of the partition-map area (zero) |
//! | 64.. | `Apple_Driver43` partition holding the driver code |
//! | after | `Apple_HFS` partition holding the volume |
//!
//! The ROM validates the DDM, finds the `Apple_Driver` partition whose start
//! and size match the DDM entry, checks `pmBootCksum` over `pmBootSize` bytes
//! of the loaded driver, then *calls the driver's first byte* with A0 = the
//! partition map entry. The driver code itself is not something we can
//! produce: supply Apple's SCSI driver (or any driver) as `driver`.

pub const BLOCK: usize = 512;
/// Blocks reserved for the partition map (standard 63 + the DDM block).
const MAP_BLOCKS: u32 = 63;
const DRIVER_START: u32 = 64;

/// The ROM's driver checksum (`$40427C` in the SE/Classic ROM): for each
/// byte, `sum = ROL16(sum + byte)`; a result of zero is reported as `$FFFF`.
pub fn rom_boot_checksum(bytes: &[u8]) -> u16 {
    let mut sum: u16 = 0;
    for &b in bytes {
        sum = sum.wrapping_add(u16::from(b)).rotate_left(1);
    }
    if sum == 0 {
        0xFFFF
    } else {
        sum
    }
}

fn put16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_be_bytes());
}

fn put32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_be_bytes());
}

fn put_str(buf: &mut [u8], off: usize, s: &str) {
    buf[off..off + s.len()].copy_from_slice(s.as_bytes());
}

/// One partition-map entry block.
#[allow(clippy::too_many_arguments)]
fn map_entry(
    map_entries: u32,
    start: u32,
    blocks: u32,
    name: &str,
    kind: &str,
    status: u32,
    boot: Option<(u32, u16)>, // (boot size in bytes, checksum)
) -> [u8; BLOCK] {
    let mut b = [0u8; BLOCK];
    put16(&mut b, 0, 0x504D); // 'PM'
    put32(&mut b, 4, map_entries);
    put32(&mut b, 8, start);
    put32(&mut b, 12, blocks);
    put_str(&mut b, 16, name);
    put_str(&mut b, 48, kind);
    put32(&mut b, 80, 0); // pmLgDataStart
    put32(&mut b, 84, blocks); // pmDataCnt
    put32(&mut b, 88, status);
    if let Some((size, cksum)) = boot {
        put32(&mut b, 92, 0); // pmLgBootStart
        put32(&mut b, 96, size);
        put32(&mut b, 100, 0); // pmBootAddr
        put32(&mut b, 116, u32::from(cksum));
        put_str(&mut b, 120, "68000");
        // The driver's own mark, in the entry's padding, as Apple's tools
        // write it (the `Apple_Driver43` entries of the Mac OS 8.0 CD hold
        // the same four bytes). Apple's SCSI driver posts the event that
        // mounts a volume which is not the start-up disk only when it
        // finds this in its partition's entry: without it such a disk
        // never appeared beside another start-up disk on the Power Mac
        // 8500 or on the Beige G3's SCSI bus (docs/storage-and-hfs.md).
        put32(&mut b, DRIVER_MARK_AT, DRIVER_MARK);
    }
    b
}

/// Where a driver partition's map entry holds [`DRIVER_MARK`].
pub const DRIVER_MARK_AT: usize = 0x88;
/// What Apple's SCSI driver looks for in its own map entry.
pub const DRIVER_MARK: u32 = 0x0001_0600;

/// Partition status flags.
const STATUS_ALLOC: u32 = 1 << 0;
const STATUS_VALID: u32 = 1 << 1;
const STATUS_READABLE: u32 = 1 << 4;
const STATUS_WRITABLE: u32 = 1 << 5;
const STATUS_BOOTABLE: u32 = 1 << 3;
const STATUS_ALLOC_BOOT: u32 = STATUS_BOOTABLE | (1 << 2);

/// Round up to whole blocks.
fn blocks_for(bytes: usize) -> u32 {
    bytes.div_ceil(BLOCK) as u32
}

/// Build a bootable-layout image around an HFS volume and a driver.
///
/// * `driver`: the driver partition's code (its first byte is what the ROM
///   calls).
/// * `hfs`: the HFS volume (any length; padded to whole blocks).
pub fn build_hda(driver: &[u8], hfs: &[u8]) -> Vec<u8> {
    let hfs_blocks = blocks_for(hfs.len());
    let mut img = hda_head(driver, hfs_blocks);
    let h = img.len();
    img.resize(h + hfs_blocks as usize * BLOCK, 0);
    img[h..h + hfs.len()].copy_from_slice(hfs);
    img
}

/// The blocks in front of the HFS volume (driver descriptor map, partition
/// map and the driver) for a volume of `hfs_blocks` blocks; the volume
/// starts right after them.
pub fn hda_head(driver: &[u8], hfs_blocks: u32) -> Vec<u8> {
    assert!(!driver.is_empty(), "a driver is required");
    hda_head_for(Some(driver), hfs_blocks, "Macintosh HD")
}

/// [`hda_head`] with the volume's partition named `part_name`, and without
/// a driver when `driver` is `None`: the descriptor map then lists no
/// driver and the map holds only itself and the volume, which starts at
/// block 64. Such a disk is listed and read by the disk manager and by Mac
/// OS once a driver is installed (Drive Setup, HD SC Setup), but a 68k ROM
/// neither boots from nor mounts it.
pub fn hda_head_for(driver: Option<&[u8]>, hfs_blocks: u32, part_name: &str) -> Vec<u8> {
    let driver = driver.filter(|d| !d.is_empty());
    let driver_blocks = driver.map_or(0, |d| blocks_for(d.len()));
    let hfs_start = DRIVER_START + driver_blocks;
    let total = hfs_start + hfs_blocks;

    let mut img = vec![0u8; hfs_start as usize * BLOCK];

    // Block 0: Driver Descriptor Map.
    {
        let b = &mut img[..BLOCK];
        put16(b, 0, 0x4552); // 'ER'
        put16(b, 2, BLOCK as u16);
        put32(b, 4, total);
        put16(b, 8, 0); // sbDevType
        put16(b, 10, 0); // sbDevId
        put32(b, 12, 0); // sbData
        if driver.is_some() {
            put16(b, 16, 1); // sbDrvrCount
            put32(b, 18, DRIVER_START); // ddBlock
            put16(b, 22, driver_blocks as u16); // ddSize (blocks)
            put16(b, 24, 1); // ddType: Macintosh driver
        }
    }

    // Partition map: map, driver (when there is one), volume.
    let entries = if driver.is_some() { 3 } else { 2 };
    let mut map = vec![map_entry(
        entries,
        1,
        MAP_BLOCKS,
        "Apple",
        "Apple_partition_map",
        STATUS_ALLOC | STATUS_VALID,
        None,
    )];
    if let Some(driver) = driver {
        map.push(map_entry(
            entries,
            DRIVER_START,
            driver_blocks,
            "Macintosh",
            "Apple_Driver",
            STATUS_ALLOC | STATUS_VALID | STATUS_ALLOC_BOOT | STATUS_READABLE | STATUS_WRITABLE,
            Some((driver.len() as u32, rom_boot_checksum(driver))),
        ));
    }
    // A partition name has 32 bytes, the last a zero.
    let mut name = part_name.to_string();
    while name.len() > 31 {
        name.pop();
    }
    map.push(map_entry(
        entries,
        hfs_start,
        hfs_blocks,
        &name,
        "Apple_HFS",
        STATUS_ALLOC | STATUS_VALID | STATUS_READABLE | STATUS_WRITABLE,
        None,
    ));
    for (i, e) in map.iter().enumerate() {
        let off = (1 + i) * BLOCK;
        img[off..off + BLOCK].copy_from_slice(e);
    }

    if let Some(driver) = driver {
        let d = DRIVER_START as usize * BLOCK;
        img[d..d + driver.len()].copy_from_slice(driver);
    }
    img
}

/// Create a sparse disk image file of about `megabytes` MB (up to 4 GB):
/// partition map, driver and, when `formatted`, a freshly initialized HFS
/// volume named "Untitled". Only the metadata is written, so a 2 GB disk
/// takes a few KB on the host until the Mac fills it.
///
/// HFS volumes hold at most 65,535 allocation blocks, so a big volume uses
/// big allocation blocks (32 KB at 2 GB).
pub fn create_sparse_hda(
    path: &std::path::Path,
    driver: &[u8],
    megabytes: usize,
    formatted: bool,
) -> std::io::Result<crate::sparse::SparseImage> {
    let hfs_bytes = megabytes << 20;
    let hfs_blocks = blocks_for(hfs_bytes);
    let head = hda_head(driver, hfs_blocks);
    let total = head.len() as u64 + hfs_bytes as u64;
    let mut img = crate::sparse::SparseImage::create(path, total)?;
    img.write_at(0, &head)?;
    if formatted {
        struct Out<'a>(&'a mut crate::sparse::SparseImage);
        impl crate::hfs_write::Sink for Out<'_> {
            fn put(&mut self, off: usize, data: &[u8]) {
                // An error here surfaces as a failed `flush` below.
                let _ = self.0.write_at(off as u64, data);
            }
        }
        crate::hfs_write::build_empty_volume_into(
            &mut Out(&mut img),
            head.len(),
            "Untitled",
            hfs_bytes,
            0,
        )
        .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
    }
    img.flush()?;
    Ok(img)
}

/// Byte offset of the HFS volume inside an image made by [`build_hda`] with a
/// driver of `driver_len` bytes (used to write a wrapped volume back).
pub fn wrapped_hfs_offset(driver_len: usize) -> usize {
    (DRIVER_START as usize + blocks_for(driver_len) as usize) * BLOCK
}

/// A blank disk of about `megabytes` MB whose Apple_HFS partition holds a
/// freshly initialized, empty HFS volume named "Untitled": it mounts on the
/// Finder desktop as is.
pub fn blank_hda(driver: &[u8], megabytes: usize) -> Vec<u8> {
    match crate::hfs_write::build_empty_volume("Untitled", megabytes << 20, 0) {
        Ok(hfs) => build_hda(driver, &hfs),
        Err(_) => blank_hda_unformatted(driver, megabytes),
    }
}

/// A blank disk with an all-zero (unformatted) volume area: the Finder offers
/// to initialize it (for testing the "Initialize" dialog).
pub fn blank_hda_unformatted(driver: &[u8], megabytes: usize) -> Vec<u8> {
    let hfs = vec![0u8; megabytes * 1024 * 1024];
    build_hda(driver, &hfs)
}

/// True if `image` starts with an Apple driver descriptor map (`ER`) or a
/// partition map entry (`PM` in block 1).
pub fn is_partitioned(image: &[u8]) -> bool {
    image.starts_with(b"ER") || image.get(BLOCK..BLOCK + 2) == Some(b"PM")
}

/// True if `image` is a bare HFS volume (master directory block `BD` at
/// byte 1024).
pub fn is_bare_hfs(image: &[u8]) -> bool {
    image.get(1024..1026) == Some(&[0x42, 0x44])
}

/// Return `image` ready to attach as a SCSI disk. A partitioned image is
/// used as is; a bare HFS volume (optionally in a Disk Copy 4.2 wrapper) is
/// wrapped in memory with a partition map and `driver`.
pub fn ensure_partitioned(image: &[u8], driver: Option<&[u8]>) -> Result<Vec<u8>, String> {
    if is_partitioned(image) {
        return Ok(image.to_vec());
    }
    let hfs = crate::DiskImage::from_bytes(image)
        .map(|d| d.data)
        .unwrap_or_else(|_| image.to_vec());
    if !is_bare_hfs(&hfs) {
        return Err("not an Apple-partitioned disk or an HFS volume".into());
    }
    match driver {
        Some(d) if !d.is_empty() => Ok(build_hda(d, &hfs)),
        _ => Err("a bare HFS volume needs a SCSI driver to wrap it (--scsi-driver)".into()),
    }
}

/// Driver types in a driver descriptor map that the PowerPC Mac OS ROMs
/// load for an ATA disk (Drive Setup writes both).
const ATA_DRIVER_TYPES: [u16; 2] = [0x0701, 0xF8FF];

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// The partition map entries of `image` as (block, start, size, type).
fn map_entries(image: &[u8]) -> Vec<(usize, u32, u32, Vec<u8>)> {
    let mut out = Vec::new();
    let mut n = 1usize;
    loop {
        let off = n * BLOCK;
        let Some(e) = image.get(off..off + BLOCK) else {
            break;
        };
        if &e[..2] != b"PM" {
            break;
        }
        let ty = e[48..80].split(|&c| c == 0).next().unwrap_or(&[]).to_vec();
        out.push((n, be32(e, 8), be32(e, 12), ty));
        if n >= be32(e, 4) as usize || n > MAP_BLOCKS as usize {
            break;
        }
        n += 1;
    }
    out
}

/// Blocks needed from the start of a disk to read its ATA driver head:
/// whatever lies before its first `Apple_HFS` partition (0 when the first
/// blocks given are not enough to tell, or there is none).
pub fn ata_head_blocks(disk: &[u8]) -> u32 {
    map_entries(disk)
        .iter()
        .find(|e| e.3 == b"Apple_HFS")
        .map_or(0, |e| e.1)
}

/// The blocks in front of the first `Apple_HFS` partition of a disk that
/// Drive Setup initialized for ATA: the driver descriptor map with the ATA
/// drivers (`$0701`, `$F8FF`), the partition map and the driver, IOKit and
/// patch partitions. `None` when `disk` (at least its first
/// `ata_head_blocks` blocks) is not such a disk. Apple's ATA driver is not
/// something this emulator can write, so a disk the guest initialized is
/// where a new ATA image gets it from (see `build_hda_on_head`).
pub fn ata_driver_head(disk: &[u8]) -> Option<Vec<u8>> {
    if !disk.starts_with(b"ER") || disk.len() < BLOCK {
        return None;
    }
    let drivers = usize::from(be16(disk, 16)).min(61);
    let types: Vec<u16> = (0..drivers).map(|i| be16(disk, 24 + 8 * i)).collect();
    if !types.iter().any(|t| ATA_DRIVER_TYPES.contains(t)) {
        return None;
    }
    let head = ata_head_blocks(disk) as usize;
    if head <= MAP_BLOCKS as usize || disk.len() < head * BLOCK {
        return None;
    }
    // Every driver must lie in front of the volume.
    for i in 0..drivers {
        let (start, size) = (be32(disk, 18 + 8 * i), u32::from(be16(disk, 22 + 8 * i)));
        if (start + size) as usize > head {
            return None;
        }
    }
    Some(disk[..head * BLOCK].to_vec())
}

/// `ata_driver_head` of a disk image file, raw or sparse (`MCSPARSE`).
pub fn ata_driver_head_of_file(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let start = |blocks: usize| -> Option<Vec<u8>> {
        let want = (blocks * BLOCK) as u64;
        match crate::sparse::SparseImage::open_read_only(path) {
            Ok(image) => {
                let mut buf = vec![0u8; want.min(image.len()) as usize];
                image.read_at(0, &mut buf).ok()?;
                Some(buf)
            }
            Err(_) => {
                let mut buf = Vec::new();
                std::fs::File::open(path)
                    .ok()?
                    .take(want)
                    .read_to_end(&mut buf)
                    .ok()?;
                Some(buf)
            }
        }
    };
    let n = ata_head_blocks(&start(MAP_BLOCKS as usize + 1)?) as usize;
    if n == 0 || n > 1 << 16 {
        return None;
    }
    ata_driver_head(&start(n)?)
}

/// What of `head` (from `ata_driver_head`) a disk built on it holds
/// (`build_hda_on_head` with no volume): the drivers and their map
/// entries, without what belongs to the disk the head was copied from (its
/// size, its volume's size and name, its free space). Two disks Drive Setup
/// initialized with the same drivers give the same bytes, so this is what
/// tells whether a packed image would change.
pub fn ata_head_as_packed(head: &[u8]) -> Option<Vec<u8>> {
    build_hda_on_head(head, &[], "").ok()
}

/// An ATA disk image: `head` (from `ata_driver_head`) followed by the HFS
/// volume `hfs`, its partition named `name`. The map keeps the driver,
/// IOKit and patch partitions and the volume's entry (with Drive Setup's
/// flags), resized to the volume; free space entries are dropped.
pub fn build_hda_on_head(head: &[u8], hfs: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let h = head.len() / BLOCK;
    if h == 0 || !head.len().is_multiple_of(BLOCK) || ata_driver_head(head).is_none() {
        return Err("not the start of a disk with Apple's ATA driver".into());
    }
    let entries = map_entries(head);
    let hfs_blocks = blocks_for(hfs.len());
    let keep: Vec<_> = entries
        .iter()
        .filter(|e| (e.1 as usize) < h || (e.1 as usize == h && e.3 == b"Apple_HFS"))
        .collect();
    if !keep.iter().any(|e| e.3 == b"Apple_HFS") {
        return Err("the driver disk's partition map has no HFS volume".into());
    }
    let mut img = Vec::with_capacity(h * BLOCK + hfs_blocks as usize * BLOCK);
    img.extend_from_slice(head);
    let blocks: Vec<Vec<u8>> = keep
        .iter()
        .map(|e| head[e.0 * BLOCK..(e.0 + 1) * BLOCK].to_vec())
        .collect();
    for e in &entries {
        img[e.0 * BLOCK..(e.0 + 1) * BLOCK].fill(0);
    }
    let count = blocks.len() as u32;
    for (i, mut b) in blocks.into_iter().enumerate() {
        put32(&mut b, 4, count);
        if b[48..80].split(|&c| c == 0).next() == Some(b"Apple_HFS") {
            put32(&mut b, 12, hfs_blocks);
            put32(&mut b, 80, 0);
            put32(&mut b, 84, hfs_blocks);
            b[16..48].fill(0);
            let n = name.as_bytes();
            let n = &n[..n.len().min(31)];
            b[16..16 + n.len()].copy_from_slice(n);
        }
        img[(1 + i) * BLOCK..(2 + i) * BLOCK].copy_from_slice(&b);
    }
    put32(&mut img, 4, h as u32 + hfs_blocks);
    img.resize(h * BLOCK + hfs_blocks as usize * BLOCK, 0);
    img[h * BLOCK..h * BLOCK + hfs.len()].copy_from_slice(hfs);
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The driver's partition entry carries Apple's mark, and only that
    /// entry: the driver mounts a disk that is not the start-up disk only
    /// when it finds it.
    #[test]
    fn the_driver_partitions_entry_carries_apples_mark() {
        let image = blank_hda(&[0x4E, 0x75], 1);
        let mut marked = Vec::new();
        for block in 1..8 {
            let e = &image[block * BLOCK..(block + 1) * BLOCK];
            if !e.starts_with(b"PM") {
                continue;
            }
            let kind: Vec<u8> = e[48..80].iter().copied().take_while(|c| *c != 0).collect();
            let mark =
                u32::from_be_bytes(e[DRIVER_MARK_AT..DRIVER_MARK_AT + 4].try_into().unwrap());
            if mark == DRIVER_MARK {
                marked.push(String::from_utf8(kind).unwrap());
            } else {
                assert_eq!(mark, 0);
            }
        }
        assert_eq!(marked, ["Apple_Driver"]);
    }

    #[test]
    fn blank_disks_hold_a_formatted_volume_unless_asked_not_to() {
        let driver = [0x4E, 0x75];
        for mb in [1usize, 20, 250] {
            let img = blank_hda(&driver, mb);
            let hfs = DRIVER_START as usize * BLOCK + blocks_for(driver.len()) as usize * BLOCK;
            assert!(is_bare_hfs(&img[hfs..]), "{mb} MB volume is formatted");
            assert!(is_partitioned(&img));
        }
        let raw = blank_hda_unformatted(&driver, 1);
        let hfs = DRIVER_START as usize * BLOCK + blocks_for(driver.len()) as usize * BLOCK;
        assert!(!is_bare_hfs(&raw[hfs..]));
    }

    /// What the ROM's SCSI scan needs from a disk with nothing on it yet: a
    /// driver descriptor map, a partition map listing the map itself, the
    /// driver and an (empty) HFS partition, and the driver bytes in place.
    #[test]
    fn an_unformatted_disk_has_a_complete_partition_map() {
        let driver = [0x4E, 0x75, 0x4E, 0x71];
        let img = blank_hda_unformatted(&driver, 20);
        assert_eq!(be16(&img, 0), 0x4552, "driver descriptor map signature");
        assert_eq!(be32(&img, 4) as usize * BLOCK, img.len(), "block count");
        let mut types = Vec::new();
        for b in 1..=3 {
            let e = &img[b * BLOCK..(b + 1) * BLOCK];
            assert_eq!(be16(e, 0), 0x504D, "partition map entry {b}");
            assert_eq!(be32(e, 4), 3, "entry count");
            let ty = String::from_utf8_lossy(&e[48..80])
                .trim_end_matches(' ')
                .to_string();
            types.push(ty);
        }
        assert_eq!(types, ["Apple_partition_map", "Apple_Driver", "Apple_HFS"]);
        let hfs = DRIVER_START as usize * BLOCK + blocks_for(driver.len()) as usize * BLOCK;
        assert_eq!(&img[DRIVER_START as usize * BLOCK..][..4], &driver);
        assert!(img[hfs..].iter().all(|&b| b == 0), "volume area is blank");
        assert!(is_partitioned(&img) && !is_bare_hfs(&img[hfs..]));
    }

    /// A file of zeros is neither partitioned nor HFS: it must be refused
    /// rather than wrapped as if it held a volume.
    #[test]
    fn an_all_zero_file_is_not_mistaken_for_a_volume() {
        let zeros = vec![0u8; 20 << 20];
        assert!(!is_partitioned(&zeros) && !is_bare_hfs(&zeros));
        assert!(ensure_partitioned(&zeros, Some(&[0x4E, 0x75])).is_err());
    }

    #[test]
    fn wrapped_volume_sits_at_the_documented_offset() {
        let mut hfs = vec![0u8; 8192];
        hfs[1024] = 0x42;
        hfs[1025] = 0x44;
        hfs[5000] = 0x99;
        for driver_len in [2usize, 600, 5022] {
            let driver = vec![0x4Eu8; driver_len];
            let img = ensure_partitioned(&hfs, Some(&driver)).unwrap();
            let off = wrapped_hfs_offset(driver_len);
            assert_eq!(&img[off..off + hfs.len()], &hfs[..]);
        }
    }

    #[test]
    fn bare_hfs_is_wrapped_and_partitioned_images_pass_through() {
        let mut hfs = vec![0u8; 4096];
        hfs[1024] = 0x42;
        hfs[1025] = 0x44;
        let driver = [0x4E, 0x75];
        assert!(is_bare_hfs(&hfs) && !is_partitioned(&hfs));
        let wrapped = ensure_partitioned(&hfs, Some(&driver)).unwrap();
        assert!(is_partitioned(&wrapped));
        assert_eq!(ensure_partitioned(&wrapped, None).unwrap(), wrapped);
        assert!(ensure_partitioned(&hfs, None).is_err());
        assert!(ensure_partitioned(&[0u8; 2048], Some(&driver)).is_err());
    }

    #[test]
    fn checksum_matches_the_rom_routine() {
        // Hand-run of: d0 = rol16(d0 + b) per byte; 0 -> $FFFF.
        assert_eq!(rom_boot_checksum(&[1]), 2);
        assert_eq!(rom_boot_checksum(&[1, 1]), 6);
        assert_eq!(rom_boot_checksum(&[]), 0xFFFF);
        assert_eq!(rom_boot_checksum(&[0x80, 0x80]), 0x0300);
    }

    #[test]
    fn layout_satisfies_the_rom_boot_checks() {
        let driver = [0x31, 0xFC, 0xBE, 0xEF, 0x0F, 0x00, 0x4E, 0x75];
        let hfs = vec![0xAAu8; 3 * BLOCK + 17];
        let img = build_hda(&driver, &hfs);

        // DDM.
        assert_eq!(be16(&img, 0), 0x4552);
        assert_eq!(be16(&img, 2), 512);
        assert_eq!(be32(&img, 4) as usize * BLOCK, img.len());
        assert_eq!(be16(&img, 16), 1, "one driver");
        let (dd_block, dd_size, dd_type) = (be32(&img, 18), be16(&img, 22), be16(&img, 24));
        assert_eq!(dd_type, 1);

        // Partition map entry 2 is the driver: same start/size as the DDM,
        // name begins "Maci", type "Apple_Driver", checksum over pmBootSize.
        let pm = &img[2 * BLOCK..3 * BLOCK];
        assert_eq!(be16(pm, 0), 0x504D);
        assert_eq!(be32(pm, 8), dd_block);
        assert_eq!(be32(pm, 12), u32::from(dd_size));
        assert_eq!(&pm[16..20], b"Maci");
        assert_eq!(&pm[48..60], b"Apple_Driver");
        let size = be32(pm, 96) as usize;
        assert_eq!(size, driver.len());
        let d = dd_block as usize * BLOCK;
        assert_eq!(
            be32(pm, 116),
            u32::from(rom_boot_checksum(&img[d..d + size]))
        );
        assert_eq!(&img[d..d + driver.len()], &driver);

        // The map entries all agree on the entry count and the HFS volume
        // starts right after the driver.
        for i in 1..=3 {
            assert_eq!(be32(&img, i * BLOCK + 4), 3);
        }
        let hfs_pm = &img[3 * BLOCK..4 * BLOCK];
        assert_eq!(&hfs_pm[48..57], b"Apple_HFS");
        let h = be32(hfs_pm, 8) as usize * BLOCK;
        assert_eq!(&img[h..h + 4], &[0xAA; 4]);
        assert_eq!(be32(hfs_pm, 12), 4, "17 trailing bytes round up to a block");
    }

    #[test]
    fn blank_image_has_requested_size() {
        let img = blank_hda(&[0x4E, 0x75], 1);
        assert!(img.len() > 1024 * 1024);
        assert_eq!(img.len() % BLOCK, 0);
    }

    #[test]
    fn a_sparse_hda_equals_the_in_memory_one_and_scales_to_2gb() {
        let driver = vec![0x4Eu8; 700];
        let p = std::env::temp_dir().join(format!("mcsparse-hda-{}.hda", std::process::id()));
        let sp = create_sparse_hda(&p, &driver, 20, true).unwrap();
        let mem = blank_hda(&driver, 20);
        assert_eq!(sp.len() as usize, mem.len());
        let mut back = vec![0u8; mem.len()];
        sp.read_at(0, &mut back).unwrap();
        assert!(back == mem, "same bytes as blank_hda");
        assert!(sp.allocated_bytes() < 4 << 20, "{}", sp.allocated_bytes()); // a few 1 MiB chunks
        drop(sp);
        // 2 GB: a valid volume, a few KB on the host.
        let big = create_sparse_hda(&p, &driver, 2047, true).unwrap();
        assert!(big.len() > 2000 << 20);
        let head = hda_head(&driver, 2047 << 11).len() as u64;
        let mut mdb = [0u8; 40];
        big.read_at(head + 1024, &mut mdb).unwrap();
        assert_eq!(&mdb[..2], b"BD");
        let n_al = u16::from_be_bytes([mdb[18], mdb[19]]);
        let al_size = u32::from_be_bytes([mdb[20], mdb[21], mdb[22], mdb[23]]);
        assert!(n_al > 60_000 && al_size >= 32 * 1024, "{n_al} x {al_size}");
        assert!(big.allocated_bytes() < 4 << 20, "{}", big.allocated_bytes());
        assert!(std::fs::metadata(&p).unwrap().len() < 4 << 20);
        // An unformatted one has no volume.
        drop(big);
        let raw = create_sparse_hda(&p, &driver, 100, false).unwrap();
        let mut z = [1u8; 2];
        raw.read_at(head_of(&driver) + 1024, &mut z).unwrap();
        assert_eq!(z, [0, 0]);
        drop(raw);
        let _ = std::fs::remove_file(p);
    }

    fn head_of(driver: &[u8]) -> u64 {
        hda_head(driver, 100 << 11).len() as u64
    }

    /// A head like the one Drive Setup writes for an ATA disk: two ATA
    /// drivers in the DDM, driver, IOKit and patch partitions, the volume
    /// and free space at the end.
    fn drive_setup_head() -> Vec<u8> {
        let mut d = vec![0u8; 1216 * BLOCK + 4 * BLOCK];
        put16(&mut d, 0, 0x4552);
        put16(&mut d, 2, 512);
        put32(&mut d, 4, 4_192_329);
        put16(&mut d, 16, 2);
        put32(&mut d, 18, 64);
        put16(&mut d, 22, 21);
        put16(&mut d, 24, 0x0701);
        put32(&mut d, 26, 118);
        put16(&mut d, 30, 34);
        put16(&mut d, 32, 0xF8FF);
        let parts: [(u32, u32, &str, &str); 7] = [
            (1, 63, "Apple", "Apple_partition_map"),
            (64, 54, "Macintosh", "Apple_Driver_ATA"),
            (118, 74, "Macintosh", "Apple_Driver_ATA"),
            (192, 512, "Macintosh", "Apple_Driver_IOKit"),
            (704, 512, "Patch Partition", "Apple_Patches"),
            (1216, 4_191_097, "untitled", "Apple_HFS"),
            (4_192_313, 17, "Extra", "Apple_Free"),
        ];
        for (i, (start, size, name, ty)) in parts.iter().enumerate() {
            let e = map_entry(7, *start, *size, name, ty, 0x4400_037F, None);
            d[(1 + i) * BLOCK..(2 + i) * BLOCK].copy_from_slice(&e);
        }
        d[64 * BLOCK] = 0x60; // the driver's first bytes
        d
    }

    #[test]
    fn a_folder_volume_is_put_behind_the_ata_drivers_of_a_drive_setup_disk() {
        let disk = drive_setup_head();
        assert_eq!(ata_head_blocks(&disk), 1216);
        let head = ata_driver_head(&disk).expect("an ATA driver head");
        assert_eq!(head.len(), 1216 * BLOCK);
        // A SCSI disk of ours has no ATA driver.
        assert!(ata_driver_head(&build_hda(&[0x4E, 0x75], &[0; 4096])).is_none());

        let hfs: Vec<u8> = (0..10_000u32).map(|i| i as u8).collect();
        let img = build_hda_on_head(&head, &hfs, "Packed").unwrap();
        let blocks = blocks_for(hfs.len());
        assert_eq!(img.len(), (1216 + blocks as usize) * BLOCK);
        assert_eq!(be32(&img, 4), 1216 + blocks, "DDM block count");
        assert_eq!((be16(&img, 24), be16(&img, 32)), (0x0701, 0xF8FF));
        let map = map_entries(&img);
        assert_eq!(map.len(), 6, "the free space entry is gone");
        for e in &map {
            assert_eq!(be32(&img, e.0 * BLOCK + 4), 6, "map count in every entry");
        }
        let v = map.iter().find(|e| e.3 == b"Apple_HFS").unwrap();
        assert_eq!((v.1, v.2), (1216, blocks));
        let e = &img[v.0 * BLOCK..];
        assert_eq!(&e[16..23], b"Packed ");
        assert_eq!(
            (be32(e, 80), be32(e, 84), be32(e, 88)),
            (0, blocks, 0x4400_037F)
        );
        assert_eq!(&img[1216 * BLOCK..1216 * BLOCK + hfs.len()], &hfs[..]);
        assert_eq!(img[64 * BLOCK], 0x60, "driver kept");
        assert!(build_hda_on_head(&head[..512 * 70], &hfs, "x").is_err());
    }

    /// The head copied from a disk of another size, or with its volume
    /// named otherwise, packs to the same bytes; other drivers do not.
    #[test]
    fn a_head_as_packed_leaves_out_the_source_disk_s_size() {
        let disk = drive_setup_head();
        let head = ata_driver_head(&disk).unwrap();
        let mut other = disk.clone();
        put32(&mut other, 4, 16_777_216);
        let hfs = 6 * BLOCK;
        put32(&mut other, hfs + 12, 16_000_000);
        put32(&mut other, hfs + 84, 16_000_000);
        other[hfs + 16..hfs + 24].copy_from_slice(b"Big Disk");
        put32(&mut other, 7 * BLOCK + 8, 16_001_216);
        let other_head = ata_driver_head(&other).unwrap();
        assert_ne!(head, other_head);
        let packed = ata_head_as_packed(&head).unwrap();
        assert_eq!(ata_head_as_packed(&other_head).unwrap(), packed);
        let mut patched = head.clone();
        patched[64 * BLOCK + 1] = 0x42;
        assert_ne!(ata_head_as_packed(&patched).unwrap(), packed);
        assert_eq!(ata_head_as_packed(&head[..512 * 70]), None);
    }
}
