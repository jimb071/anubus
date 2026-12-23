//! New HFS volumes from a folder tree: any number of files (data and
//! resource forks, Finder type, creator and flags) in nested folders. The
//! volume is laid out by [`crate::hfs_build`] (see there for the layout):
//! this module gives the tree's folders and files their IDs, blesses a root
//! System Folder and picks a volume size.
//!
//! Names are Unicode that Mac Roman can hold (31 bytes, no `:`), unique in
//! their folder as HFS compares names; boot blocks are zeroed.

use crate::hfs_build::{BuildError, DirSpec, FileSpec, VolumeSpec};
use crate::hfs_write::HfsError;

#[cfg(test)]
const BLOCK: usize = 512;
#[cfg(test)]
const NODE: usize = 512;

/// A file to place on the volume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeFile {
    pub name: String,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    /// Finder flags (`fdFlags`).
    pub flags: u16,
    /// Creation and modification dates in Mac time (seconds since 1904);
    /// zero means "now".
    pub created: u32,
    pub modified: u32,
    pub data: Vec<u8>,
    pub rsrc: Vec<u8>,
}

/// A folder: its files and sub-folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeDir {
    pub name: String,
    pub files: Vec<TreeFile>,
    pub dirs: Vec<TreeDir>,
}

impl TreeDir {
    /// Files and folders in this folder and below (not counting this one).
    pub fn counts(&self) -> (usize, usize) {
        self.dirs
            .iter()
            .fold((self.files.len(), self.dirs.len()), |a, d| {
                let (f, n) = d.counts();
                (a.0 + f, a.1 + n)
            })
    }

    /// Total bytes of all forks.
    pub fn payload(&self) -> usize {
        self.files
            .iter()
            .map(|f| f.data.len() + f.rsrc.len())
            .sum::<usize>()
            + self.dirs.iter().map(TreeDir::payload).sum::<usize>()
    }
}

#[cfg(test)]
fn fold(name: &str) -> Vec<u8> {
    name.bytes().map(|b| b.to_ascii_uppercase()).collect()
}

fn mac_name_bytes(name: &str, max: usize) -> Result<Vec<u8>, HfsError> {
    let raw = crate::hfs_read::to_mac_roman(name).ok_or(HfsError::BadName)?;
    if crate::hfs_build::valid_name(&raw, max) {
        Ok(raw)
    } else {
        Err(HfsError::BadName)
    }
}

/// The tree as the writer's folder and file lists: IDs from 16, depth
/// first (a folder's files, then its folders), Finder flags without "has
/// been inited" (the Finder places the icons), a root "System Folder"
/// holding a `zsys` file blessed.
fn spec<'a>(volume: &str, root: &'a TreeDir) -> Result<(VolumeSpec, Vec<&'a TreeFile>), HfsError> {
    fn walk<'a>(
        dir: &'a TreeDir,
        id: u32,
        next: &mut u32,
        spec: &mut VolumeSpec,
        files: &mut Vec<&'a TreeFile>,
    ) -> Result<(), HfsError> {
        for f in &dir.files {
            let mut fi = [0u8; 16];
            fi[0..4].copy_from_slice(&f.file_type);
            fi[4..8].copy_from_slice(&f.creator);
            fi[8..10].copy_from_slice(&(f.flags & !0x0100).to_be_bytes());
            spec.files.push(FileSpec {
                cnid: *next,
                parent: id,
                name: mac_name_bytes(&f.name, 31)?,
                finder_info: fi,
                created: f.created,
                modified: f.modified,
                data_len: f.data.len() as u64,
                rsrc_len: f.rsrc.len() as u64,
                ..FileSpec::default()
            });
            files.push(f);
            *next += 1;
        }
        for d in &dir.dirs {
            let did = *next;
            *next += 1;
            // A System Folder in the root with a System file in it is the
            // volume's start-up folder.
            if id == 2
                && d.name == "System Folder"
                && d.files.iter().any(|f| &f.file_type == b"zsys")
            {
                spec.finder_info[0..4].copy_from_slice(&did.to_be_bytes());
            }
            spec.dirs.push(DirSpec {
                cnid: did,
                parent: id,
                name: mac_name_bytes(&d.name, 31)?,
                ..DirSpec::default()
            });
            walk(d, did, next, spec, files)?;
        }
        Ok(())
    }
    let mut spec = VolumeSpec {
        name: mac_name_bytes(volume, 27)?,
        ..VolumeSpec::default()
    };
    let mut files = Vec::new();
    let mut next = 16;
    walk(root, 2, &mut next, &mut spec, &mut files)?;
    spec.next_id = next;
    Ok((spec, files))
}

/// Build a volume of exactly `size` bytes (a multiple of 512, at least 400K)
/// named `volume` holding `root`.
pub fn build_tree(
    volume: &str,
    root: &TreeDir,
    size: usize,
    now_unix: u64,
) -> Result<Vec<u8>, HfsError> {
    let (spec, files) = spec(volume, root)?;
    let forks: Vec<(&[u8], &[u8])> = files
        .iter()
        .map(|f| (f.data.as_slice(), f.rsrc.as_slice()))
        .collect();
    crate::hfs_build::build_in_memory(&spec, size as u64, now_unix, &forks).map_err(|e| match e {
        BuildError::BadName(_) | BuildError::Duplicate(_) => HfsError::BadName,
        _ => HfsError::TooLarge,
    })
}

/// Build the smallest standard-size volume that holds `root`: an 800K or
/// 1440K floppy, else whole mebibytes with room for the catalog and the
/// allocation-block rounding of every fork.
pub fn build_tree_auto(volume: &str, root: &TreeDir, now_unix: u64) -> Result<Vec<u8>, HfsError> {
    build_tree_free(volume, root, now_unix, 0)
}

/// Like [`build_tree_auto`], with at least `free` bytes left over for the
/// Mac to write into (a host folder disk), the volume at most 2 GB.
pub fn build_tree_free(
    volume: &str,
    root: &TreeDir,
    now_unix: u64,
    free: usize,
) -> Result<Vec<u8>, HfsError> {
    let (nfiles, ndirs) = root.counts();
    let mut size = {
        let need = root.payload() + 24 * 1024 + (nfiles + ndirs) * 600 + nfiles * 2 * 1024 + free;
        let mut s = 0;
        for floppy in [800 * 1024, 1440 * 1024] {
            if need <= floppy {
                s = floppy;
                break;
            }
        }
        if s == 0 {
            s = need.div_ceil(1 << 20) << 20;
        }
        s
    };
    loop {
        match build_tree(volume, root, size, now_unix) {
            Err(HfsError::TooLarge) if size < (2usize << 30) => {
                size = (size + size / 8).next_multiple_of(1 << 20);
            }
            other => return other,
        }
    }
}

/// An independent reader of volumes made here (and by `hfs_write`): walks the
/// catalog leaves through their forward links and lists every record as
/// (parent ID, name, is folder, file type, creator, data fork, resource fork).
#[cfg(test)]
pub(crate) mod reader {
    use super::*;

    pub type Row = (u32, String, bool, [u8; 4], [u8; 4], Vec<u8>, Vec<u8>);

    fn rd16(b: &[u8], o: usize) -> usize {
        usize::from(u16::from_be_bytes([b[o], b[o + 1]]))
    }
    fn rd32(b: &[u8], o: usize) -> usize {
        u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize
    }

    pub fn rows(img: &[u8]) -> Vec<Row> {
        let mdb = &img[1024..];
        assert_eq!(rd16(mdb, 0), 0x4244);
        let al_size = rd32(mdb, 20);
        let al_start = rd16(mdb, 28);
        let ct = al_start * BLOCK + rd16(mdb, 150) * al_size;
        let hdr = &img[ct..ct + NODE];
        let mut leaf = rd32(hdr, 14 + 10);
        let mut out = Vec::new();
        let fork = |first: usize, len: usize| -> Vec<u8> {
            let at = al_start * BLOCK + first * al_size;
            img[at..at + len].to_vec()
        };
        while leaf != 0 {
            let n = &img[ct + leaf * NODE..ct + (leaf + 1) * NODE];
            assert_eq!(n[8], 0xFF);
            for r in 0..rd16(n, 10) {
                let off = rd16(n, NODE - 2 * (r + 1));
                let klen = usize::from(n[off]);
                let parent = rd32(n, off + 2) as u32;
                let nl = usize::from(n[off + 6]);
                let name = String::from_utf8(n[off + 7..off + 7 + nl].to_vec()).unwrap();
                let mut rec = off + 1 + klen;
                if rec % 2 == 1 {
                    rec += 1;
                }
                match n[rec] {
                    1 => out.push((parent, name, true, [0; 4], [0; 4], vec![], vec![])),
                    2 => {
                        let ft = n[rec + 4..rec + 8].try_into().unwrap();
                        let cr = n[rec + 8..rec + 12].try_into().unwrap();
                        let dlen = rd32(n, rec + 26);
                        let rlen = rd32(n, rec + 36);
                        let data = if dlen > 0 {
                            fork(rd16(n, rec + 74), dlen)
                        } else {
                            vec![]
                        };
                        let rsrc = if rlen > 0 {
                            fork(rd16(n, rec + 86), rlen)
                        } else {
                            vec![]
                        };
                        out.push((parent, name, false, ft, cr, data, rsrc));
                    }
                    _ => {}
                }
            }
            leaf = rd32(n, 0);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::reader::rows;
    use super::*;

    fn file(name: &str, n: usize, fill: u8) -> TreeFile {
        TreeFile {
            name: name.into(),
            file_type: *b"TEXT",
            creator: *b"ttxt",
            data: vec![fill; n],
            ..TreeFile::default()
        }
    }

    /// A System Folder in the root holding a System file is blessed: its
    /// folder ID is in the MDB's `drFndrInfo[0]` (offset 92).
    #[test]
    fn a_system_folder_in_the_root_is_blessed() {
        let file = |name: &str, kind: &[u8; 4]| TreeFile {
            name: name.into(),
            file_type: *kind,
            creator: *b"MACS",
            flags: 0,
            created: 0,
            modified: 0,
            data: vec![1; 10],
            rsrc: Vec::new(),
        };
        let system = TreeDir {
            name: "System Folder".into(),
            files: vec![file("System", b"zsys"), file("Finder", b"FNDR")],
            dirs: Vec::new(),
        };
        let other = TreeDir {
            name: "Documents".into(),
            files: Vec::new(),
            dirs: Vec::new(),
        };
        let root = TreeDir {
            name: String::new(),
            files: vec![file("Read Me", b"TEXT")],
            dirs: vec![other, system],
        };
        let img = build_tree_auto("Boot", &root, 0).unwrap();
        let mdb = &img[1024..1536];
        // IDs: the root's file 16, Documents 17, System Folder 18.
        assert_eq!(u32::from_be_bytes(mdb[92..96].try_into().unwrap()), 18);
        // Without a System file nothing is blessed.
        let mut plain = root.clone();
        plain.dirs[1].files.retain(|f| &f.file_type != b"zsys");
        let img = build_tree_auto("Plain", &plain, 0).unwrap();
        assert_eq!(
            u32::from_be_bytes(img[1024 + 92..1024 + 96].try_into().unwrap()),
            0
        );
    }

    #[test]
    fn many_files_and_folders_round_trip_through_a_multi_level_catalog() {
        let mut root = TreeDir::default();
        for i in 0..120 {
            let mut f = file(&format!("File {i:03}"), 100 + i * 37, i as u8);
            if i % 5 == 0 {
                f.rsrc = vec![0xAA; 50 + i];
            }
            root.files.push(f);
        }
        let mut sub = TreeDir {
            name: "Sub".into(),
            ..TreeDir::default()
        };
        for i in 0..40 {
            sub.files
                .push(file(&format!("Inner {i}"), 600, 0x70 + i as u8));
        }
        sub.dirs.push(TreeDir {
            name: "Deeper".into(),
            files: vec![file("Leaf", 5, 9)],
            dirs: vec![],
        });
        root.dirs.push(sub);
        let img = build_tree_auto("Pack", &root, 1_700_000_000).unwrap();
        assert!(crate::hda::is_bare_hfs(&img));
        let got = rows(&img);
        // 120 + 40 + 1 files, 2 folders.
        assert_eq!(got.iter().filter(|r| !r.2).count(), 161);
        assert_eq!(got.iter().filter(|r| r.2).count(), 3, "root, Sub, Deeper");
        for f in &root.files {
            let r = got
                .iter()
                .find(|r| r.1 == f.name && r.0 == 2)
                .expect(&f.name);
            assert_eq!((&r.3, &r.4), (b"TEXT", b"ttxt"));
            assert_eq!(r.5, f.data);
            assert_eq!(r.6, f.rsrc);
        }
        let sub_id = got.iter().find(|r| r.1 == "Sub").map(|r| r.0).unwrap();
        assert_eq!(sub_id, 2, "listed under the root");
        // Keys come out sorted: within the whole leaf chain the order never goes back.
        let keys: Vec<(u32, Vec<u8>)> = got.iter().map(|r| (r.0, fold(&r.1))).collect();
        assert!(
            keys.windows(2).all(|w| w[0] <= w[1]),
            "leaf records are sorted"
        );
        // The MDB counts agree.
        let mdb = &img[1024..];
        assert_eq!(u16::from_be_bytes([mdb[12], mdb[13]]), 120);
        assert_eq!(u32::from_be_bytes(mdb[84..88].try_into().unwrap()), 161);
        assert_eq!(u32::from_be_bytes(mdb[88..92].try_into().unwrap()), 2);
        // Bitmap and free count agree.
        let n_al = usize::from(u16::from_be_bytes([mdb[18], mdb[19]]));
        let free = usize::from(u16::from_be_bytes([mdb[34], mdb[35]]));
        let set: usize = img[1536..1536 + n_al.div_ceil(8)]
            .iter()
            .map(|b| b.count_ones() as usize)
            .sum();
        assert_eq!(set + free, n_al);
    }

    #[test]
    fn index_nodes_point_at_their_children() {
        // Thirty files make about eight leaves: one index node above them.
        let mut root = TreeDir::default();
        for i in 0..30 {
            root.files.push(file(&format!("F{i:02}"), 10, 1));
        }
        let img = build_tree_auto("Idx", &root, 0).unwrap();
        let mdb = &img[1024..];
        let al_size = u32::from_be_bytes(mdb[20..24].try_into().unwrap()) as usize;
        let al_start = usize::from(u16::from_be_bytes([mdb[28], mdb[29]]));
        let ct = al_start * BLOCK + usize::from(u16::from_be_bytes([mdb[150], mdb[151]])) * al_size;
        let hdr = &img[ct..ct + NODE];
        let depth = u16::from_be_bytes([hdr[14], hdr[15]]);
        let root_no = u32::from_be_bytes(hdr[16..20].try_into().unwrap()) as usize;
        assert_eq!(depth, 2);
        let idx = &img[ct + root_no * NODE..ct + (root_no + 1) * NODE];
        assert_eq!(idx[8], 0, "an index node");
        let n = usize::from(u16::from_be_bytes([idx[10], idx[11]]));
        assert!(n >= 2);
        for r in 0..n {
            let off = usize::from(u16::from_be_bytes([
                idx[NODE - 2 * (r + 1)],
                idx[NODE - 2 * (r + 1) + 1],
            ]));
            let child = u32::from_be_bytes(idx[off + 38..off + 42].try_into().unwrap()) as usize;
            let leaf = &img[ct + child * NODE..ct + (child + 1) * NODE];
            assert_eq!(leaf[8], 0xFF);
            // The index key equals the child's first record key.
            let loff = 14;
            let klen = usize::from(leaf[loff]) + 1;
            // (Index keys carry the full key length, 37, in their first byte.)
            assert_eq!(idx[off], 37);
            assert_eq!(idx[off + 1..off + klen], leaf[loff + 1..loff + klen]);
        }
    }

    #[test]
    fn names_and_sizes_are_checked() {
        let mut root = TreeDir::default();
        root.files.push(file("a:b", 1, 0));
        assert_eq!(
            build_tree_auto("V", &root, 0).unwrap_err(),
            HfsError::BadName
        );
        let mut root = TreeDir::default();
        root.files.push(file("Same", 1, 0));
        root.files.push(file("SAME", 1, 0));
        assert_eq!(
            build_tree_auto("V", &root, 0).unwrap_err(),
            HfsError::BadName
        );
        let root = TreeDir {
            files: vec![file("Big", 900 * 1024, 0)],
            ..TreeDir::default()
        };
        assert_eq!(
            build_tree("V", &root, 800 * 1024, 0).unwrap_err(),
            HfsError::TooLarge
        );
        // The automatic size grows past a floppy.
        let img = build_tree_auto("V", &root, 0).unwrap();
        assert_eq!(img.len(), 1440 * 1024);
    }
}
