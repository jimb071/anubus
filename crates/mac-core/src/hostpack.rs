//! Pack a host folder into an Apple-partitioned HFS disk image: every file
//! becomes a file on the volume, sub-folders become folders, and MacBinary
//! (`.bin`) files are decoded so the data fork, the resource fork, the Finder
//! type and creator, flags and dates arrive intact. Other files are copied as
//! raw data forks with a type guessed from the extension.

use crate::hfs_tree::{build_tree_free, TreeDir, TreeFile};
use crate::macbinary;
use std::path::Path;

/// What was packed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    /// The partitioned disk image (`.hda`).
    pub hda: Vec<u8>,
    pub files: usize,
    pub folders: usize,
    /// How many files were decoded from MacBinary.
    pub macbinary: usize,
    pub volume: String,
    /// Which host file became which Mac file: (path of names below the
    /// volume's root, host path).
    pub map: Vec<(Vec<String>, std::path::PathBuf)>,
}

/// Where host files went on the volume.
type Map = Vec<(Vec<String>, std::path::PathBuf)>;

/// A file's catalog entry as far as [`sync_back_since`] looks at it: the
/// fork lengths, the modification date, type and creator. The Mac OS sets
/// the modification date whenever it writes a fork.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSig {
    pub data_len: u64,
    pub rsrc_len: u64,
    pub modified: u32,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
}

/// Every file of a volume by its path of names, with its [`FileSig`]: read
/// from the catalog only, so taking one is cheap on a disk of any size.
pub type Snapshot = std::collections::HashMap<Vec<String>, FileSig>;

/// The [`Snapshot`] of `vol` as it is now.
pub fn snapshot(vol: &crate::hfs_read::Volume<'_>) -> Snapshot {
    vol.entries()
        .iter()
        .filter(|e| !e.dir)
        .map(|e| {
            (
                vol.path(e),
                FileSig {
                    data_len: e.data_len,
                    rsrc_len: e.rsrc_len,
                    modified: e.modified,
                    file_type: e.file_type,
                    creator: e.creator,
                },
            )
        })
        .collect()
}

/// A Mac-safe ASCII name of at most `max` bytes: `:` becomes `-` and anything
/// outside printable ASCII becomes `_`.
pub fn mac_name(raw: &[u8], max: usize) -> String {
    let s: String = raw
        .iter()
        .map(|&b| match b {
            b':' => '-',
            0x20..=0x7E => char::from(b),
            _ => '_',
        })
        .collect();
    let s = s.trim().to_string();
    let s: String = s.chars().take(max).collect();
    if s.is_empty() {
        "Untitled".into()
    } else {
        s
    }
}

/// `name`, or `name 2`, `name 3` ... when a name in the folder (compared
/// without case) is taken; the result keeps within 31 characters.
fn unique(name: String, taken: &mut std::collections::BTreeSet<String>) -> String {
    let mut n = 1;
    let mut candidate = name.clone();
    while !taken.insert(candidate.to_ascii_uppercase()) {
        n += 1;
        let suffix = format!(" {n}");
        let keep = 31 - suffix.len();
        candidate = format!("{}{suffix}", name.chars().take(keep).collect::<String>());
    }
    candidate
}

/// Finder type and creator for a plain host file, by extension.
pub fn guess_type(name: &str) -> ([u8; 4], [u8; 4]) {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "sit" => (*b"SIT!", *b"SIT!"),
        "hqx" => (*b"TEXT", *b"SITx"),
        "cpt" => (*b"PACT", *b"CPCT"),
        "txt" | "text" | "c" | "h" | "md" => (*b"TEXT", *b"ttxt"),
        _ => (*b"????", *b"????"),
    }
}

fn file_from_host(path: &Path, bytes: Vec<u8>, count_mb: &mut usize) -> TreeFile {
    let host_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_bin = host_name.to_ascii_lowercase().ends_with(".bin")
        || host_name.to_ascii_lowercase().ends_with(".macbin");
    if let Some(m) = macbinary::decode(&bytes, is_bin) {
        *count_mb += 1;
        return TreeFile {
            name: mac_name(&m.name, 31),
            file_type: m.file_type,
            creator: m.creator,
            flags: m.flags,
            created: m.created,
            modified: m.modified,
            data: m.data,
            rsrc: m.rsrc,
        };
    }
    let (file_type, creator) = guess_type(&host_name);
    TreeFile {
        name: mac_name(host_name.as_bytes(), 31),
        file_type,
        creator,
        data: bytes,
        ..TreeFile::default()
    }
}

fn load(
    dir: &Path,
    name: String,
    count_mb: &mut usize,
    depth: usize,
    prefix: &[String],
    map: &mut Map,
    read: &mut dyn FnMut(u64) -> bool,
) -> Result<TreeDir, String> {
    if depth > 16 {
        return Err(format!("{}: folders nested too deeply", dir.display()));
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    let mut out = TreeDir {
        name,
        ..TreeDir::default()
    };
    let mut taken = std::collections::BTreeSet::new();
    for e in entries {
        let path = e.path();
        let kind = e
            .file_type()
            .map_err(|er| format!("{}: {er}", path.display()))?;
        if kind.is_dir() {
            let nm = unique(
                mac_name(e.file_name().to_string_lossy().as_bytes(), 31),
                &mut taken,
            );
            let mut sub = prefix.to_vec();
            sub.push(nm.clone());
            out.dirs
                .push(load(&path, nm, count_mb, depth + 1, &sub, map, read)?);
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).map_err(|er| format!("{}: {er}", path.display()))?;
            if !read(bytes.len() as u64) {
                return Err(CANCELLED.into());
            }
            let mut f = file_from_host(&path, bytes, count_mb);
            f.name = unique(f.name, &mut taken);
            let mut at = prefix.to_vec();
            at.push(f.name.clone());
            map.push((at, path.clone()));
            out.files.push(f);
        }
    }
    Ok(out)
}

/// Read a host folder into a tree (without building a volume).
pub fn load_folder(dir: &Path) -> Result<(TreeDir, usize), String> {
    let mut mb = 0;
    let name = mac_name(
        dir.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
            .as_bytes(),
        27,
    );
    let tree = load(dir, name, &mut mb, 0, &[], &mut Vec::new(), &mut |_| true)?;
    Ok((tree, mb))
}

/// Pack `dir` into a partitioned disk image: an HFS volume named `volume`
/// (default: the folder name) sized to fit the contents, wrapped with the
/// Apple SCSI `driver` so the ROM can boot or mount it.
pub fn pack_folder(
    dir: &Path,
    volume: Option<&str>,
    driver: &[u8],
    now_unix: u64,
) -> Result<Packed, String> {
    pack_with(dir, volume, now_unix, 0, |hfs, _| {
        Ok(crate::hda::build_hda(driver, hfs))
    })
}

/// Free space left on a host folder disk for the Mac to write into: the
/// contents' size again, at least 64 MB, at most 1 GB.
pub fn folder_disk_free(payload: usize) -> usize {
    payload.clamp(64 << 20, 1 << 30)
}

/// A host folder disk: `pack_folder` with room for the Mac to add files
/// ([`folder_disk_free`]); `ata_head` (the Beige G3 and G4) puts the
/// volume behind Apple's ATA driver partitions instead of the SCSI driver.
pub fn pack_folder_disk(
    dir: &Path,
    driver: &[u8],
    ata_head: Option<&[u8]>,
    now_unix: u64,
) -> Result<Packed, String> {
    pack_folder_disk_with(dir, driver, ata_head, now_unix, &mut |_| true)
}

/// How far [`pack_folder_disk_with`] has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackProgress {
    /// A file was read: the files and bytes (as stored on the host) read
    /// so far.
    Read { files: usize, bytes: u64 },
    /// Every file is read; the volume is being built in memory.
    Building,
}

/// The error [`pack_folder_disk_with`] returns when its hook stopped it.
pub const CANCELLED: &str = "packing cancelled";

/// [`pack_folder_disk`] that tells `progress` after each file it reads and
/// before it builds the volume. The folder is read once. When `progress`
/// returns false the pack stops with the error [`CANCELLED`] (checked after
/// each file and before the volume is built).
pub fn pack_folder_disk_with(
    dir: &Path,
    driver: &[u8],
    ata_head: Option<&[u8]>,
    now_unix: u64,
    progress: &mut dyn FnMut(PackProgress) -> bool,
) -> Result<Packed, String> {
    let (mut files, mut bytes) = (0usize, 0u64);
    let loaded = load_root(dir, &mut |len| {
        files += 1;
        bytes += len;
        progress(PackProgress::Read { files, bytes })
    })?;
    if !progress(PackProgress::Building) {
        return Err(CANCELLED.into());
    }
    let free = folder_disk_free(loaded.tree.payload());
    match ata_head {
        Some(head) => pack_tree(loaded, None, now_unix, free, |hfs, name| {
            crate::hda::build_hda_on_head(head, hfs, name)
        }),
        None => pack_tree(loaded, None, now_unix, free, |hfs, _| {
            Ok(crate::hda::build_hda(driver, hfs))
        }),
    }
}

/// What [`sync_back`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Synced {
    /// Files written to the host folder (new or changed in the Mac).
    pub written: Vec<std::path::PathBuf>,
    /// Folders created.
    pub folders: usize,
    /// Host files whose Mac copy is gone (left in place on the host).
    pub removed_in_guest: usize,
    /// Those files: the Mac path each had and the host file. Deleted,
    /// renamed or moved in the Mac (a renamed or moved file is also in
    /// `written` under its new name). The caller decides what becomes of
    /// the host files.
    pub removed: Map,
    pub errors: Vec<String>,
    /// Files new in the Mac, with the host file each became: for the map,
    /// so that the next sync knows them.
    pub added: Map,
}

/// The two forks, type and creator of a host file as packing reads it.
fn host_forks(path: &Path) -> Option<TreeFile> {
    let bytes = std::fs::read(path).ok()?;
    let mut n = 0;
    Some(file_from_host(path, bytes, &mut n))
}

/// Copy what the Mac changed on a host folder disk back into the folder:
/// every file of the volume whose forks differ from the host file it was
/// packed from (`map`), or that is new, is written (a file with a resource
/// fork as MacBinary, `name.bin`); folders are created as needed. Files
/// deleted in the Mac are left on the host (counted).
pub fn sync_back(vol: &crate::hfs_read::Volume<'_>, folder: &Path, map: &Map) -> Synced {
    sync_back_since(vol, folder, map, None)
}

/// [`sync_back`] that skips every file whose catalog entry is the same as in
/// `since` (a [`snapshot`] taken when the volume and the folder last
/// agreed): such a file is neither read from the volume nor compared with
/// its host file, so a sync of a large folder reads only what the Mac
/// changed. A host file changed on the host meanwhile is left alone too
/// unless the Mac changed its copy.
pub fn sync_back_since(
    vol: &crate::hfs_read::Volume<'_>,
    folder: &Path,
    map: &Map,
    since: Option<&Snapshot>,
) -> Synced {
    use crate::hfs_read::{export_bytes, host_name};
    let mut out = Synced::default();
    let known: std::collections::HashMap<&[String], &std::path::PathBuf> =
        map.iter().map(|(k, v)| (k.as_slice(), v)).collect();
    let mut seen = std::collections::HashSet::new();
    for e in vol.entries().iter().filter(|e| !e.dir) {
        let at = vol.path(e);
        if housekeeping(&at) {
            continue;
        }
        let known_path = known.contains_key(at.as_slice());
        // Still there, whatever happens to it below (a read that fails
        // must not count as a deletion).
        if known_path {
            seen.insert(at.clone());
        }
        if let Some(before) = since.and_then(|s| s.get(&at)) {
            let now = FileSig {
                data_len: e.data_len,
                rsrc_len: e.rsrc_len,
                modified: e.modified,
                file_type: e.file_type,
                creator: e.creator,
            };
            if *before == now {
                continue;
            }
        }
        let (Some(data), Some(rsrc)) = (vol.read(e, false), vol.read(e, true)) else {
            out.errors.push(format!("{}: cannot read", at.join("/")));
            continue;
        };
        let target = match known.get(at.as_slice()) {
            Some(p) => {
                if host_forks(p).is_some_and(|h| {
                    h.data == data
                        && h.rsrc == rsrc
                        && (rsrc.is_empty() || (h.file_type, h.creator) == (e.file_type, e.creator))
                }) {
                    continue;
                }
                (*p).clone()
            }
            None => {
                let mut p = folder.to_path_buf();
                for d in &at[..at.len() - 1] {
                    p.push(host_name(d));
                }
                if let Err(err) = std::fs::create_dir_all(&p) {
                    out.errors.push(format!("{}: {err}", p.display()));
                    continue;
                }
                let Some((name, _)) = export_bytes(vol, e) else {
                    continue;
                };
                p.push(name);
                out.added.push((at.clone(), p.clone()));
                p
            }
        };
        let Some((_, bytes)) = export_bytes(vol, e) else {
            continue;
        };
        // A host file that was plain data stays plain data when the Mac
        // gave it no resource fork; MacBinary otherwise.
        match std::fs::write(&target, &bytes) {
            Ok(()) => out.written.push(target),
            Err(err) => out.errors.push(format!("{}: {err}", target.display())),
        }
    }
    out.removed = map
        .iter()
        .filter(|(k, _)| !seen.contains(k) && !housekeeping(k))
        .cloned()
        .collect();
    out.removed_in_guest = out.removed.len();
    out
}

/// Files the Mac OS keeps for itself on a volume, which stay out of the
/// host folder: the Finder's desktop database (System 7 to Mac OS 9) and
/// settings, and Mac OS X's trash, Finder (`.DS_Store`) and index files.
pub fn housekeeping(at: &[String]) -> bool {
    let Some(first) = at.first() else {
        return false;
    };
    let top_file = at.len() == 1
        && matches!(
            first.as_str(),
            "Desktop DB" | "Desktop DF" | "Desktop" | ".VolumeIcon.icns" | ".hidden"
        );
    let top_folder = at.len() > 1
        && matches!(
            first.as_str(),
            "TheVolumeSettingsFolder"
                | "TheFindByContentFolder"
                | "Trash"
                | "Temporary Items"
                | "Network Trash Folder"
                | ".Trashes"
                | ".TemporaryItems"
                | ".fseventsd"
                | ".Spotlight-V100"
        );
    let finder = at.last().is_some_and(|n| n == ".DS_Store");
    top_file || top_folder || finder
}

/// Like `pack_folder`, for an ATA disk (the Beige G3): the volume follows
/// `ata_head`, the driver partitions of a disk Drive Setup initialized
/// (`hda::ata_driver_head`), since the Mac OS mounts an ATA disk only
/// through Apple's ATA driver on the disk itself.
pub fn pack_folder_ata(
    dir: &Path,
    volume: Option<&str>,
    ata_head: &[u8],
    now_unix: u64,
) -> Result<Packed, String> {
    pack_with(dir, volume, now_unix, 0, |hfs, name| {
        crate::hda::build_hda_on_head(ata_head, hfs, name)
    })
}

/// A host folder read into a tree, with what packing reports.
struct Loaded {
    tree: TreeDir,
    macbinary: usize,
    map: Map,
}

/// Read `dir` (named after itself), telling `read` each file's length.
fn load_root(dir: &Path, read: &mut dyn FnMut(u64) -> bool) -> Result<Loaded, String> {
    let name = mac_name(
        dir.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
            .as_bytes(),
        27,
    );
    let mut map = Vec::new();
    let mut macbinary = 0;
    let tree = load(dir, name, &mut macbinary, 0, &[], &mut map, read)?;
    Ok(Loaded {
        tree,
        macbinary,
        map,
    })
}

fn pack_with(
    dir: &Path,
    volume: Option<&str>,
    now_unix: u64,
    free: usize,
    wrap: impl FnOnce(&[u8], &str) -> Result<Vec<u8>, String>,
) -> Result<Packed, String> {
    pack_tree(load_root(dir, &mut |_| true)?, volume, now_unix, free, wrap)
}

fn pack_tree(
    loaded: Loaded,
    volume: Option<&str>,
    now_unix: u64,
    free: usize,
    wrap: impl FnOnce(&[u8], &str) -> Result<Vec<u8>, String>,
) -> Result<Packed, String> {
    let Loaded {
        tree,
        macbinary,
        map,
    } = loaded;
    let volume = mac_name(volume.unwrap_or(&tree.name).as_bytes(), 27);
    let hfs = build_tree_free(&volume, &tree, now_unix, free).map_err(|e| e.to_string())?;
    let (files, folders) = tree.counts();
    Ok(Packed {
        hda: wrap(&hfs, &volume)?,
        files,
        folders,
        macbinary,
        volume,
        map,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macbinary::{encode, MacBinary};

    fn temp(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("hostpack-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn a_folder_with_macbinary_plain_and_nested_files_becomes_a_volume() {
        let root = temp("tree");
        let mb = MacBinary {
            name: b"Disk 01".to_vec(),
            file_type: *b"dImg",
            creator: *b"ddsk",
            flags: 0x0100,
            created: 0,
            modified: 0,
            data: vec![7; 3000],
            rsrc: vec![9; 700],
            version: 2,
            ..Default::default()
        };
        std::fs::write(root.join("Install.part01.bin"), encode(&mb)).unwrap();
        std::fs::write(root.join("ReadMe.txt"), b"hello").unwrap();
        std::fs::write(root.join("Stuff.sit"), vec![1u8; 100]).unwrap();
        std::fs::write(root.join(".DS_Store"), b"junk").unwrap();
        std::fs::create_dir(root.join("Extras")).unwrap();
        std::fs::write(root.join("Extras").join("data.bin"), b"not macbinary").unwrap();
        let driver = [0x4E, 0x75];
        let p = pack_folder(&root, Some("Parts"), &driver, 0).unwrap();
        assert_eq!((p.files, p.folders, p.macbinary), (4, 1, 1));
        assert_eq!(p.volume, "Parts");
        assert!(crate::hda::is_partitioned(&p.hda));
        // Find the HFS volume inside the partitioned image and read it back.
        let hfs = hfs_of(&p.hda);
        let rows = crate::hfs_tree::reader::rows(&hfs);
        let by = |n: &str| {
            rows.iter()
                .find(|r| r.1 == n)
                .unwrap_or_else(|| panic!("{n}"))
        };
        let dimg = by("Disk 01");
        assert_eq!((&dimg.3, &dimg.4), (b"dImg", b"ddsk"));
        assert_eq!(dimg.5, vec![7; 3000]);
        assert_eq!(dimg.6, vec![9; 700]);
        let txt = by("ReadMe.txt");
        assert_eq!(
            (&txt.3, &txt.4, &txt.5[..]),
            (b"TEXT", b"ttxt", &b"hello"[..])
        );
        let sit = by("Stuff.sit");
        assert_eq!((&sit.3, &sit.4), (b"SIT!", b"SIT!"));
        assert!(rows.iter().all(|r| r.1 != ".DS_Store"));
        let extras = by("Extras");
        assert!(extras.2);
        let inner = by("data.bin");
        assert_eq!(inner.0, 19, "inside the Extras folder (ID 19)");
        assert_eq!(inner.5, b"not macbinary");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The HFS volume of a partitioned image: the `Apple_HFS` partition.
    fn hfs_of(hda: &[u8]) -> Vec<u8> {
        for blk in 1..16 {
            let o = blk * 512;
            if &hda[o..o + 2] == b"PM" && hda[o + 48..o + 58].starts_with(b"Apple_HFS") {
                let start = u32::from_be_bytes(hda[o + 8..o + 12].try_into().unwrap()) as usize;
                let len = u32::from_be_bytes(hda[o + 12..o + 16].try_into().unwrap()) as usize;
                return hda[start * 512..(start + len) * 512].to_vec();
            }
        }
        panic!("no Apple_HFS partition");
    }

    #[test]
    fn names_are_made_safe_and_unique() {
        assert_eq!(mac_name(b"a:b\xC3\xA9.txt", 31), "a-b__.txt");
        assert_eq!(mac_name(b"", 31), "Untitled");
        assert_eq!(mac_name(&[b'x'; 40], 31).len(), 31);
        let mut taken = std::collections::BTreeSet::new();
        assert_eq!(unique("File".into(), &mut taken), "File");
        assert_eq!(unique("FILE".into(), &mut taken), "FILE 2");
        assert_eq!(unique("file".into(), &mut taken), "file 3");
    }

    /// With a snapshot of the volume as packed, a sync reads only the files
    /// the Mac changed: an unchanged file is skipped even when its host copy
    /// changed meanwhile (the host's edit is kept), a changed one and a new
    /// one are written, and the new one is reported for the map.
    #[test]
    fn deleted_files_are_reported_and_mac_os_x_housekeeping_stays_out() {
        use crate::hfs_tree::{build_tree, TreeDir, TreeFile};
        let dir = std::env::temp_dir().join(format!("folder-removed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["keep.txt", "gone.sit", "renamed.txt"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let map: Map = ["keep.txt", "gone.sit", "renamed.txt"]
            .iter()
            .map(|n| (vec![n.to_string()], dir.join(n)))
            .collect();
        let file = |name: &str| TreeFile {
            name: name.into(),
            file_type: *b"TEXT",
            creator: *b"ttxt",
            data: b"x".to_vec(),
            ..TreeFile::default()
        };
        let folder = |name: &str, files: Vec<TreeFile>, dirs: Vec<TreeDir>| TreeDir {
            name: name.into(),
            files,
            dirs,
        };
        // gone.sit deleted, renamed.txt renamed, and what Mac OS X leaves.
        let root = folder(
            "",
            vec![file("keep.txt"), file("new name.txt"), file(".DS_Store")],
            vec![
                folder(
                    ".Trashes",
                    vec![],
                    vec![folder("501", vec![file("gone.sit")], vec![])],
                ),
                folder("Sub", vec![file(".DS_Store")], vec![]),
            ],
        );
        let img = build_tree("Folder", &root, 1440 * 1024, 0).unwrap();
        let vol = crate::hfs_read::Volume::open(&img).unwrap();
        let r = sync_back_since(&vol, &dir, &map, None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let mut removed: Vec<_> = r.removed.iter().map(|(k, _)| k.join("/")).collect();
        removed.sort();
        assert_eq!(removed, ["gone.sit", "renamed.txt"]);
        assert_eq!(r.removed_in_guest, 2);
        assert_eq!(r.written, vec![dir.join("new name.txt")]);
        assert!(!dir.join(".Trashes").exists() && !dir.join(".DS_Store").exists());
        assert!(!dir.join("Sub").join(".DS_Store").exists());
        assert!(dir.join("gone.sit").exists(), "the caller decides");
        assert!(housekeeping(&[
            "TheVolumeSettingsFolder".into(),
            "x".into()
        ]));
        assert!(
            !housekeeping(&["Trash".into()]),
            "a file named so is the user's"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sync_since_a_snapshot_touches_only_what_the_mac_changed() {
        use crate::hfs_tree::{build_tree, TreeDir, TreeFile};
        let dir = std::env::temp_dir().join(format!("folder-since-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"one").unwrap();
        std::fs::write(dir.join("b.txt"), b"two").unwrap();
        let map: Map = vec![
            (vec!["a.txt".into()], dir.join("a.txt")),
            (vec!["b.txt".into()], dir.join("b.txt")),
        ];
        let txt = |name: &str, data: &[u8], modified: u32| TreeFile {
            name: name.into(),
            file_type: *b"TEXT",
            creator: *b"ttxt",
            modified,
            data: data.to_vec(),
            ..TreeFile::default()
        };
        let tree = |files: Vec<TreeFile>| TreeDir {
            name: String::new(),
            files,
            dirs: Vec::new(),
        };
        let before = build_tree(
            "Folder",
            &tree(vec![txt("a.txt", b"one", 100), txt("b.txt", b"two", 100)]),
            1440 * 1024,
            0,
        )
        .unwrap();
        let since = snapshot(&crate::hfs_read::Volume::open(&before).unwrap());
        assert_eq!(since.len(), 2);
        // The host edits b.txt; the Mac edits a.txt and adds c.txt.
        std::fs::write(dir.join("b.txt"), b"host edit").unwrap();
        let after = build_tree(
            "Folder",
            &tree(vec![
                txt("a.txt", b"ONE", 200),
                txt("b.txt", b"two", 100),
                txt("c.txt", b"new", 200),
            ]),
            1440 * 1024,
            0,
        )
        .unwrap();
        let vol = crate::hfs_read::Volume::open(&after).unwrap();
        let r = sync_back_since(&vol, &dir, &map, Some(&since));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"ONE");
        assert_eq!(std::fs::read(dir.join("b.txt")).unwrap(), b"host edit");
        assert_eq!(std::fs::read(dir.join("c.txt")).unwrap(), b"new");
        assert_eq!(r.written.len(), 2, "{:?}", r.written);
        assert_eq!(
            r.added,
            vec![(vec!["c.txt".to_string()], dir.join("c.txt"))]
        );
        assert_eq!(r.removed_in_guest, 0, "b.txt is still there");
        // Without the snapshot the Mac's unchanged copy overwrites the host
        // edit, as a plain sync_back does.
        let r = sync_back(&vol, &dir, &map);
        assert!(r.written.contains(&dir.join("b.txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The progress hook hears of every file with the running byte count
    /// (in the order packing reads them: `Sub` sorts before `a.txt`), then
    /// of the build; the result is the plain pack's. A hook that says
    /// stop ends the pack with `CANCELLED`.
    #[test]
    fn a_pack_reports_its_progress_and_can_be_stopped() {
        let dir = crate::fixtures::ScratchDir::new("hostpack-progress");
        let root = dir.join("Folder");
        std::fs::create_dir_all(root.join("Sub")).unwrap();
        std::fs::write(root.join("a.txt"), vec![1u8; 1000]).unwrap();
        std::fs::write(root.join("Sub").join("b.txt"), vec![2u8; 3000]).unwrap();
        std::fs::write(root.join(".hidden"), b"skipped").unwrap();
        let mut seen = Vec::new();
        let packed = pack_folder_disk_with(&root, &[0u8; 512], None, 0, &mut |p| {
            seen.push(p);
            true
        })
        .unwrap();
        assert_eq!(
            seen,
            [
                PackProgress::Read {
                    files: 1,
                    bytes: 3000
                },
                PackProgress::Read {
                    files: 2,
                    bytes: 4000
                },
                PackProgress::Building,
            ]
        );
        assert_eq!(
            packed,
            pack_folder_disk(&root, &[0u8; 512], None, 0).unwrap()
        );
        let mut calls = 0;
        let stopped = pack_folder_disk_with(&root, &[0u8; 512], None, 0, &mut |_| {
            calls += 1;
            calls < 2
        });
        assert_eq!(stopped, Err(CANCELLED.to_string()));
        assert_eq!(calls, 2, "stopped at the second file");
    }

    /// A host folder disk round trip: packed with room to spare, then the
    /// Mac's changes (one file edited, one added with a resource fork, one
    /// deleted) come back into the folder.
    #[test]
    fn a_host_folder_disk_takes_the_mac_s_changes_back() {
        use crate::hfs_tree::{build_tree, TreeDir, TreeFile};
        let dir = std::env::temp_dir().join(format!("folder-disk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Docs")).unwrap();
        std::fs::write(dir.join("notes.txt"), b"first draft").unwrap();
        std::fs::write(dir.join("Docs").join("keep.txt"), b"unchanged").unwrap();
        std::fs::write(dir.join("gone.txt"), b"deleted in the Mac").unwrap();
        let packed = pack_folder_disk(&dir, &[0u8; 1024], None, 0).expect("pack");
        assert!(packed.hda.len() > 64 << 20, "room for the Mac to write");
        assert_eq!(packed.map.len(), 3);
        let vol = crate::hfs_read::Volume::open(&packed.hda).expect("volume");
        // Nothing changed yet: nothing written.
        let none = sync_back(&vol, &dir, &packed.map);
        assert!(
            none.written.is_empty() && none.errors.is_empty(),
            "{none:?}"
        );
        // The volume as the Mac left it.
        let txt = |name: &str, data: &[u8]| TreeFile {
            name: name.into(),
            file_type: *b"TEXT",
            creator: *b"ttxt",
            data: data.to_vec(),
            ..TreeFile::default()
        };
        let after = TreeDir {
            name: String::new(),
            files: vec![
                txt("notes.txt", b"second draft"),
                TreeFile {
                    name: "New App".into(),
                    file_type: *b"APPL",
                    creator: *b"NEWA",
                    data: vec![1, 2],
                    rsrc: vec![3, 4, 5],
                    ..TreeFile::default()
                },
            ],
            dirs: vec![TreeDir {
                name: "Docs".into(),
                files: vec![txt("keep.txt", b"unchanged")],
                dirs: Vec::new(),
            }],
        };
        let img = build_tree("Folder", &after, 1440 * 1024, 0).unwrap();
        let vol = crate::hfs_read::Volume::open(&img).unwrap();
        let r = sync_back(&vol, &dir, &packed.map);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.written.len(), 2, "{:?}", r.written);
        assert_eq!(
            std::fs::read(dir.join("notes.txt")).unwrap(),
            b"second draft"
        );
        let bin = std::fs::read(dir.join("New App.bin")).unwrap();
        let mb = crate::macbinary::decode(&bin, true).unwrap();
        assert_eq!(
            (&mb.file_type, mb.rsrc.as_slice()),
            (b"APPL", &[3u8, 4, 5][..])
        );
        assert_eq!(r.removed_in_guest, 1);
        assert!(
            dir.join("gone.txt").exists(),
            "deletions are not carried over"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
