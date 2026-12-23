//! Minimal HFS volume writer: builds a clean volume holding one file in the
//! root folder (data fork plus optional resource fork).
//!
//! It exists to carry archives (`.sit`, `.hqx`) into an emulated Mac as a
//! "transfer volume": StuffIt Expander inside the emulated Mac then expands
//! them, so resource forks and Finder info are created by the Mac itself
//! instead of being lost on the host file system.
//!
//! Layout (512-byte blocks): boot blocks 0-1 (zeroed, so the volume is not
//! bootable), master directory block at 2, volume bitmap from 3, then the
//! allocation blocks (extents B-tree, catalog B-tree, file forks), and the
//! alternate MDB in the second to last block.

use be::{be16, be32};

/// Seconds between the Mac epoch (1904-01-01) and the Unix epoch.
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;
const BLOCK: usize = 512;
const NODE: usize = 512;

/// The file to place on the volume.
#[derive(Debug, Clone)]
pub struct HfsFile {
    /// Mac file name (at most 31 bytes, no `:`).
    pub name: String,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    pub data: Vec<u8>,
    pub rsrc: Vec<u8>,
}

/// Reasons a volume cannot be built.
#[derive(Debug, PartialEq, Eq)]
pub enum HfsError {
    BadName,
    TooLarge,
}

impl std::fmt::Display for HfsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HfsError::BadName => write!(f, "file or volume name is empty, too long or has ':'"),
            HfsError::TooLarge => write!(f, "the file does not fit the volume"),
        }
    }
}

impl std::error::Error for HfsError {}

mod be {
    pub fn be16(v: &mut [u8], o: usize, x: u16) {
        v[o..o + 2].copy_from_slice(&x.to_be_bytes());
    }
    pub fn be32(v: &mut [u8], o: usize, x: u32) {
        v[o..o + 4].copy_from_slice(&x.to_be_bytes());
    }
}

fn ceil_div(a: usize, b: usize) -> usize {
    a.div_ceil(b)
}

fn valid_name(name: &str, max: usize) -> bool {
    !name.is_empty() && name.len() <= max && name.is_ascii() && !name.contains(':')
}

/// Smallest standard size that holds `payload` bytes plus file system
/// overhead: an 800K or 1440K floppy, else whole mebibytes.
pub fn volume_size_for(payload: usize) -> usize {
    const OVERHEAD: usize = 24 * 1024;
    let need = payload + OVERHEAD;
    for size in [800 * 1024, 1440 * 1024] {
        if need <= size {
            return size;
        }
    }
    ceil_div(need, 1 << 20) << 20
}

/// A catalog key: key length, reserved, parent ID, Pascal name (padded to an
/// even length).
fn catalog_key(parent: u32, name: &str) -> Vec<u8> {
    let mut k = vec![(6 + name.len()) as u8, 0];
    k.extend_from_slice(&parent.to_be_bytes());
    k.push(name.len() as u8);
    k.extend_from_slice(name.as_bytes());
    if k.len() % 2 == 1 {
        k.push(0);
    }
    k
}

fn pascal32(name: &str) -> [u8; 32] {
    let mut p = [0u8; 32];
    p[0] = name.len() as u8;
    p[1..=name.len()].copy_from_slice(name.as_bytes());
    p
}

/// A B-tree node of `NODE` bytes holding `records` (already ordered).
fn node(kind: u8, height: u8, records: &[&[u8]]) -> Vec<u8> {
    let mut n = vec![0u8; NODE];
    n[8] = kind;
    n[9] = height;
    be16(&mut n, 10, records.len() as u16);
    let mut off = 14;
    for (i, r) in records.iter().enumerate() {
        n[off..off + r.len()].copy_from_slice(r);
        be16(&mut n, NODE - 2 * (i + 1), off as u16);
        off += r.len();
    }
    be16(&mut n, NODE - 2 * (records.len() + 1), off as u16);
    n
}

/// Header node of a B-tree file of `nodes` nodes of which `used` are in use.
#[allow(clippy::too_many_arguments)] // mirrors the on-disk header record
fn header_node(
    depth: u16,
    root: u32,
    records: u32,
    first_leaf: u32,
    last_leaf: u32,
    key_len: u16,
    nodes: u32,
    used: u32,
) -> Vec<u8> {
    let mut hdr = vec![0u8; 106];
    be16(&mut hdr, 0, depth);
    be32(&mut hdr, 2, root);
    be32(&mut hdr, 6, records);
    be32(&mut hdr, 10, first_leaf);
    be32(&mut hdr, 14, last_leaf);
    be16(&mut hdr, 18, NODE as u16);
    be16(&mut hdr, 20, key_len);
    be32(&mut hdr, 22, nodes);
    be32(&mut hdr, 26, nodes - used);
    // The header node's records, in the order the File Manager reads them:
    // the header, 128 bytes of user data, then the node map (256 bytes, to
    // the end of the node). With the map second, the Mac read the zeroed
    // user record as the map, so every node looked free, the header node
    // included: the System 7.5.3 Installer stopped at once with error -127
    // (fsDSIntErr) on a blank disk made here.
    let mut map = vec![0u8; 256];
    for i in 0..used as usize {
        map[i / 8] |= 0x80 >> (i % 8);
    }
    let user = vec![0u8; 128];
    node(1, 0, &[&hdr, &user, &map])
}

/// Build an HFS volume of `size` bytes (a multiple of 512, at least 400K)
/// named `volume` containing `file` in its root folder. `now_unix` stamps
/// the creation/modification dates.
pub fn build_volume(
    volume: &str,
    file: &HfsFile,
    size: usize,
    now_unix: u64,
) -> Result<Vec<u8>, HfsError> {
    build_vec(volume, Some(file), size, now_unix)
}

/// Build an empty, formatted HFS volume (a blank disk) of `size` bytes.
pub fn build_empty_volume(volume: &str, size: usize, now_unix: u64) -> Result<Vec<u8>, HfsError> {
    build_vec(volume, None, size, now_unix)
}

/// Somewhere a volume's pieces can be written at byte offsets: a `Vec` for an
/// in-memory image, or a sparse file for a huge one.
pub trait Sink {
    fn put(&mut self, off: usize, data: &[u8]);
}

impl Sink for Vec<u8> {
    fn put(&mut self, off: usize, data: &[u8]) {
        self[off..off + data.len()].copy_from_slice(data);
    }
}

/// Build an empty, formatted volume of `size` bytes into `sink` starting at
/// byte `base`; only the metadata is written (the rest stays zero).
pub fn build_empty_volume_into(
    sink: &mut dyn Sink,
    base: usize,
    volume: &str,
    size: usize,
    now_unix: u64,
) -> Result<(), HfsError> {
    build(sink, base, volume, None, size, now_unix)
}

fn build_vec(
    volume: &str,
    file: Option<&HfsFile>,
    size: usize,
    now_unix: u64,
) -> Result<Vec<u8>, HfsError> {
    let mut img = vec![0u8; size.max(1)];
    img.truncate(size);
    build(&mut img, 0, volume, file, size, now_unix)?;
    Ok(img)
}

fn build(
    img: &mut dyn Sink,
    base: usize,
    volume: &str,
    file: Option<&HfsFile>,
    size: usize,
    now_unix: u64,
) -> Result<(), HfsError> {
    if !valid_name(volume, 27) || file.is_some_and(|f| !valid_name(&f.name, 31)) {
        return Err(HfsError::BadName);
    }
    let (data, rsrc): (&[u8], &[u8]) = file.map_or((&[], &[]), |f| (&f.data, &f.rsrc));
    let nfiles = usize::from(file.is_some());
    if !size.is_multiple_of(BLOCK) || size < 400 * 1024 {
        return Err(HfsError::TooLarge);
    }
    let total_blocks = size / BLOCK;
    // Allocation block size: at most 65535 allocation blocks.
    let units = ceil_div(total_blocks, 65_535);
    let al_size = units * BLOCK;
    let (mut bitmap_blocks, mut n_al, mut al_start);
    bitmap_blocks = 1;
    loop {
        al_start = 3 + bitmap_blocks;
        n_al = (total_blocks - 2 - al_start) / units;
        let need = ceil_div(n_al, 8 * BLOCK);
        if need <= bitmap_blocks {
            break;
        }
        bitmap_blocks = need;
    }
    // B-tree files: extents (4K) and catalog (8K), rounded to allocation
    // blocks. A blank hard disk gives each 1/128 of the volume, as the
    // Mac's Erase Disk does (655,872 bytes each on 80 MB): a small catalog
    // grows in small pieces, those past three go in the extents file, and
    // the extents file cannot itself grow past three. At most the 2048
    // nodes the header node's map covers (this writer makes no map nodes).
    let share = if file.is_none() && size > 1440 * 1024 {
        ceil_div(size / 128, al_size).min(2048 * NODE / al_size)
    } else {
        0
    };
    let xt_blocks = ceil_div(4096, al_size).max(share);
    let ct_blocks = ceil_div(8192, al_size).max(share);
    let data_blocks = ceil_div(data.len(), al_size);
    let rsrc_blocks = ceil_div(rsrc.len(), al_size);
    let used = xt_blocks + ct_blocks + data_blocks + rsrc_blocks;
    if used > n_al || data_blocks > 0xFFFF || rsrc_blocks > 0xFFFF {
        return Err(HfsError::TooLarge);
    }
    let xt_start = 0usize;
    let ct_start = xt_blocks;
    let data_start = ct_start + ct_blocks;
    let rsrc_start = data_start + data_blocks;
    let mac_now = (now_unix + MAC_EPOCH_OFFSET) as u32;

    // Master directory block.
    let mut mdb = vec![0u8; 162];
    be16(&mut mdb, 0, 0x4244);
    be32(&mut mdb, 2, mac_now);
    be32(&mut mdb, 6, mac_now);
    be16(&mut mdb, 10, 0x0100); // unmounted cleanly
    be16(&mut mdb, 12, nfiles as u16); // files in the root folder
    be16(&mut mdb, 14, 3); // volume bitmap start
    be16(&mut mdb, 16, 0);
    be16(&mut mdb, 18, n_al as u16);
    be32(&mut mdb, 20, al_size as u32);
    be32(&mut mdb, 24, (al_size * 4) as u32); // default clump
    be16(&mut mdb, 28, al_start as u16);
    be32(&mut mdb, 30, 17); // next catalog node ID
    be16(&mut mdb, 34, (n_al - used) as u16);
    mdb[36..64].copy_from_slice(&pascal32(volume)[..28]);
    be16(&mut mdb, 68, 0);
    be32(&mut mdb, 70, 1);
    be32(&mut mdb, 74, (xt_blocks * al_size) as u32);
    be32(&mut mdb, 78, (ct_blocks * al_size) as u32);
    be16(&mut mdb, 82, 0); // folders in the root
    be32(&mut mdb, 84, nfiles as u32); // files
    be32(&mut mdb, 88, 0); // folders
    be32(&mut mdb, 130, (xt_blocks * al_size) as u32);
    be16(&mut mdb, 134, xt_start as u16);
    be16(&mut mdb, 136, xt_blocks as u16);
    be32(&mut mdb, 146, (ct_blocks * al_size) as u32);
    be16(&mut mdb, 150, ct_start as u16);
    be16(&mut mdb, 152, ct_blocks as u16);
    img.put(base + 1024, &mdb);
    let alt = (total_blocks - 2) * BLOCK;
    img.put(base + alt, &mdb);

    // Volume bitmap: the first `used` allocation blocks are in use.
    let bm = 3 * BLOCK;
    let mut bitmap = vec![0u8; used.div_ceil(8)];
    for i in 0..used {
        bitmap[i / 8] |= 0x80 >> (i % 8);
    }
    img.put(base + bm, &bitmap);

    let al_off = |blk: usize| al_start * BLOCK + blk * al_size;

    // Extents B-tree: empty.
    let xt_nodes = (xt_blocks * al_size / NODE) as u32;
    let xt = header_node(0, 0, 0, 0, 0, 7, xt_nodes, 1);
    img.put(base + al_off(xt_start), &xt);

    // Catalog B-tree: header node and one leaf.
    let ct_nodes = (ct_blocks * al_size / NODE) as u32;
    let ct_header = header_node(1, 1, 2 + nfiles as u32, 1, 1, 37, ct_nodes, 2);

    // Root folder record (key: parent 1, volume name).
    let mut dir = vec![0u8; 70];
    dir[0] = 1;
    be16(&mut dir, 4, nfiles as u16); // valence
    be32(&mut dir, 6, 2); // folder ID
    be32(&mut dir, 10, mac_now);
    be32(&mut dir, 14, mac_now);
    let mut rec_dir = catalog_key(1, volume);
    rec_dir.extend_from_slice(&dir);

    // Root folder thread (key: parent 2, empty name).
    let mut thread = vec![0u8; 46];
    thread[0] = 3;
    be32(&mut thread, 10, 1); // parent of the root
    thread[14..46].copy_from_slice(&pascal32(volume));
    let mut rec_thread = catalog_key(2, "");
    rec_thread.extend_from_slice(&thread);

    // File record (key: parent 2, file name).
    let rec_file = file.map(|file| {
        let mut f = vec![0u8; 102];
        f[0] = 2;
        f[4..8].copy_from_slice(&file.file_type);
        f[8..12].copy_from_slice(&file.creator);
        be32(&mut f, 20, 16); // file ID
        be16(&mut f, 24, data_start as u16);
        be32(&mut f, 26, data.len() as u32);
        be32(&mut f, 30, (data_blocks * al_size) as u32);
        be16(&mut f, 34, rsrc_start as u16);
        be32(&mut f, 36, rsrc.len() as u32);
        be32(&mut f, 40, (rsrc_blocks * al_size) as u32);
        be32(&mut f, 44, mac_now);
        be32(&mut f, 48, mac_now);
        be16(&mut f, 72, (al_size * 4).min(0xFFFF) as u16);
        if data_blocks > 0 {
            be16(&mut f, 74, data_start as u16);
            be16(&mut f, 76, data_blocks as u16);
        }
        if rsrc_blocks > 0 {
            be16(&mut f, 86, rsrc_start as u16);
            be16(&mut f, 88, rsrc_blocks as u16);
        }
        let mut rec_file = catalog_key(2, &file.name);
        rec_file.extend_from_slice(&f);
        rec_file
    });
    let mut recs: Vec<&[u8]> = vec![&rec_dir, &rec_thread];
    if let Some(r) = &rec_file {
        recs.push(r);
    }
    let leaf = node(0xFF, 1, &recs);
    let ct = al_off(ct_start);
    img.put(base + ct, &ct_header);
    img.put(base + ct + NODE, &leaf);

    // File forks.
    img.put(base + al_off(data_start), data);
    img.put(base + al_off(rsrc_start), rsrc);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rd16(b: &[u8], o: usize) -> usize {
        usize::from(u16::from_be_bytes([b[o], b[o + 1]]))
    }
    fn rd32(b: &[u8], o: usize) -> usize {
        u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize
    }

    fn sample() -> HfsFile {
        HfsFile {
            name: "Game.sit".into(),
            file_type: *b"SIT!",
            creator: *b"SIT!",
            data: (0..5000u32).map(|i| (i * 7) as u8).collect(),
            rsrc: Vec::new(),
        }
    }

    /// Independent reader: find the file record by walking the catalog leaf
    /// and return (type, creator, data fork).
    fn read_back(img: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>, String) {
        let mdb = &img[1024..];
        assert_eq!(rd16(mdb, 0), 0x4244);
        let al_size = rd32(mdb, 20);
        let al_start = rd16(mdb, 28);
        let name_len = usize::from(mdb[36]);
        let vol = String::from_utf8(mdb[37..37 + name_len].to_vec()).unwrap();
        let ct_start = rd16(mdb, 150);
        let cat = al_start * BLOCK + ct_start * al_size;
        let hdr = &img[cat..cat + NODE];
        assert_eq!(hdr[8], 1, "header node");
        assert_eq!(rd32(hdr, 14 + 2), 1, "root node");
        let leaf = &img[cat + NODE..cat + 2 * NODE];
        assert_eq!(leaf[8], 0xFF);
        let n = rd16(leaf, 10);
        for r in 0..n {
            let off = rd16(leaf, NODE - 2 * (r + 1));
            let klen = usize::from(leaf[off]);
            let mut rec = off + 1 + klen;
            if rec % 2 == 1 {
                rec += 1;
            }
            if leaf[rec] == 2 {
                let ft = leaf[rec + 4..rec + 8].to_vec();
                let cr = leaf[rec + 8..rec + 12].to_vec();
                let len = rd32(leaf, rec + 26);
                let first = rd16(leaf, rec + 74);
                let data_off = al_start * BLOCK + first * al_size;
                return (ft, cr, img[data_off..data_off + len].to_vec(), vol);
            }
        }
        panic!("no file record");
    }

    #[test]
    fn floppy_volume_round_trips_the_file() {
        let f = sample();
        let img = build_volume("Transfer", &f, 1440 * 1024, 1_700_000_000).unwrap();
        assert_eq!(img.len(), 1440 * 1024);
        let (ft, cr, data, vol) = read_back(&img);
        assert_eq!((&ft[..], &cr[..]), (&b"SIT!"[..], &b"SIT!"[..]));
        assert_eq!(data, f.data);
        assert_eq!(vol, "Transfer");
        // Alternate MDB matches the primary one.
        let alt = (img.len() / BLOCK - 2) * BLOCK;
        assert_eq!(img[alt..alt + 162], img[1024..1024 + 162]);
        // The volume is recognised as bare HFS.
        assert!(crate::hda::is_bare_hfs(&img));
    }

    #[test]
    fn empty_volume_is_a_formatted_blank_disk() {
        for size in [800 * 1024, 1440 * 1024, 40 << 20] {
            let img = build_empty_volume("Untitled", size, 0).unwrap();
            assert!(crate::hda::is_bare_hfs(&img));
            let mdb = &img[1024..];
            assert_eq!(rd16(mdb, 12), 0, "no files");
            assert_eq!(rd32(mdb, 84), 0);
            let n_al = rd16(mdb, 18);
            let used: usize = img[3 * BLOCK..3 * BLOCK + n_al.div_ceil(8)]
                .iter()
                .map(|b| b.count_ones() as usize)
                .sum();
            assert_eq!(used + rd16(mdb, 34), n_al);
            assert!(rd16(mdb, 34) * rd32(mdb, 20) > size * 9 / 10, "mostly free");
        }
    }

    /// The header node holds the header record, 128 bytes of user data and
    /// the node map, in that order (the Mac reads record 2 as the map), and
    /// the map marks as many nodes in use as the header's free count leaves.
    #[test]
    fn btree_header_nodes_put_the_map_third() {
        let img = build_volume("T", &sample(), 40 << 20, 0).unwrap();
        let mdb = &img[1024..];
        let (al, al_start) = (rd32(mdb, 20), rd16(mdb, 28));
        for ext in [134, 150] {
            let at = al_start * BLOCK + rd16(mdb, ext) * al;
            let n = &img[at..at + NODE];
            assert_eq!((n[8], rd16(n, 10)), (1, 3), "a header node of 3 records");
            let rec = |i: usize| rd16(n, NODE - 2 * (i + 1));
            assert_eq!([rec(0), rec(1), rec(2), rec(3)], [14, 120, 248, 504]);
            assert!(n[120..248].iter().all(|&b| b == 0), "user data");
            let marked: usize = n[248..504].iter().map(|b| b.count_ones() as usize).sum();
            let (total, free) = (rd32(n, 14 + 22), rd32(n, 14 + 26));
            assert_eq!(marked, total - free);
            assert_eq!(n[248] & 0x80, 0x80, "the header node itself is in use");
        }
    }

    /// A blank hard disk's B-tree files are the size the Mac's Erase Disk
    /// gives them, at most the 2048 nodes one header map covers; floppies
    /// and transfer volumes keep the small ones.
    #[test]
    fn blank_hard_disks_get_b_trees_the_size_the_mac_makes() {
        let sizes = |mdb: &[u8]| (rd32(mdb, 130), rd32(mdb, 146), rd32(mdb, 74), rd32(mdb, 78));
        let img = build_empty_volume("Untitled", 80 << 20, 0).unwrap();
        assert_eq!(sizes(&img[1024..]), (655_872, 655_872, 655_872, 655_872));
        let floppy = build_empty_volume("Untitled", 1440 * 1024, 0).unwrap();
        assert_eq!(sizes(&floppy[1024..]).1, 8192);
        let transfer = build_volume("T", &sample(), 80 << 20, 0).unwrap();
        assert_eq!(sizes(&transfer[1024..]).1, 9216, "8K in 1536-byte blocks");
        // 1 GB, keeping only the master directory block.
        struct Mdb(Vec<u8>);
        impl Sink for Mdb {
            fn put(&mut self, off: usize, data: &[u8]) {
                if off == 1024 {
                    self.0 = data.to_vec();
                }
            }
        }
        let mut mdb = Mdb(Vec::new());
        build_empty_volume_into(&mut mdb, 0, "Big", 1 << 30, 0).unwrap();
        let (xt, ct, ..) = sizes(&mdb.0);
        assert!(ct <= 2048 * NODE && ct > 2040 * NODE, "{ct}");
        assert_eq!(xt, ct);
    }

    #[test]
    fn bitmap_and_free_count_agree() {
        let f = sample();
        let img = build_volume("T", &f, 800 * 1024, 0).unwrap();
        let mdb = &img[1024..];
        let n_al = rd16(mdb, 18);
        let free = rd16(mdb, 34);
        let set: usize = img[3 * BLOCK..3 * BLOCK + n_al.div_ceil(8)]
            .iter()
            .map(|b| b.count_ones() as usize)
            .sum();
        assert_eq!(set + free, n_al);
    }

    #[test]
    fn large_volumes_use_bigger_allocation_blocks() {
        let mut f = sample();
        f.data = vec![0xAB; 3 << 20];
        let size = volume_size_for(f.data.len());
        assert_eq!(size, 4 << 20);
        let img = build_volume("Big", &f, 64 << 20, 0).unwrap();
        let mdb = &img[1024..];
        assert!(
            rd32(mdb, 20) >= 1024,
            "64 MB needs >512-byte allocation blocks"
        );
        assert!(rd16(mdb, 18) <= 65_535);
        assert_eq!(read_back(&img).2, f.data);
    }

    #[test]
    fn rejects_bad_names_and_oversized_files() {
        let mut f = sample();
        f.name = "a:b".into();
        assert_eq!(
            build_volume("V", &f, 800 * 1024, 0).unwrap_err(),
            HfsError::BadName
        );
        let mut f = sample();
        f.data = vec![0; 900 * 1024];
        assert_eq!(
            build_volume("V", &f, 800 * 1024, 0).unwrap_err(),
            HfsError::TooLarge
        );
    }

    #[test]
    fn size_selection_prefers_floppies() {
        assert_eq!(volume_size_for(100_000), 800 * 1024);
        assert_eq!(volume_size_for(1_000_000), 1440 * 1024);
        assert_eq!(volume_size_for(1_480_000), 2 << 20);
    }
}
