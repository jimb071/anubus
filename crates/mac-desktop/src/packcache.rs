//! The record kept beside a host folder disk's image (`<image>.pack.toml`)
//! so that a folder that has not changed is not packed again at every
//! build. Packing reads every file of the folder and builds the whole image
//! in memory (1 to 2 minutes for a 9 GB folder), only to find the same
//! bytes, or bytes that differ only by what the Mac wrote to its own volume.
//!
//! # What the record holds
//!
//! The folder's path and a fingerprint of its listing (every name, size and
//! modification time, [`listing`]), a hash of the driver partitions the
//! volume was wrapped with, where the volume sits in the image (the disk's
//! size, the volume's offset and its signature, [`Layout`]), the map of
//! which host file became which Mac file, and the volume's catalog when the
//! folder and the volume last agreed (`since`, with the time, `agreed`).
//!
//! # When the image is used as it is
//!
//! The image is a sparse file the machine uses in place, so the Mac's own
//! writes (the Finder's desktop database, icon positions, a journal, a file
//! saved in the Mac) land in it as they happen, and a session that ends
//! without the app's last flush (a crash, a killed process) leaves them
//! there too. None of that is a reason to pack again: the image is reused
//! whatever its bytes, its file length (a sparse file grows as the Mac
//! writes) or its modification time. It is packed again only when
//! - the folder's listing differs from the recorded one (a file added,
//!   removed, renamed, or changed in size or modification time on the
//!   host), or the record says the host changed the folder during a session;
//! - the image is missing, no longer opens as a sparse image (its header or
//!   chunk table is damaged, or the file is truncated), has another size,
//!   or has no Apple partition map with an HFS volume at the recorded offset
//!   with the recorded signature (checked by reading a few blocks);
//! - the driver or the record's format changed (another [`VERSION`]).
//!
//! A record of version 1 (which also required the image's length and
//! modification time to be as written) is honoured when the folder, listing
//! and driver match and the image passes the checks above (its volume found
//! through the partition map); it has no catalog, so the build takes the
//! catalog as it finds it, as version 1 did. The app writes version 2 at
//! its next flush.
//!
//! # Keeping the Mac's changes
//!
//! The catalog recorded is the one of the last agreement (when the image
//! was packed, then after each sync), not the one of the last build. A
//! reused image starts its session with that catalog (`FolderDisk::since`),
//! so the first sync copies back what the Mac changed since the last
//! agreement, including what a session that never synced (an abnormal exit)
//! left in the image. Deletions are judged against the recorded `agreed`
//! time as before.
//!
//! Before a folder is packed again its old image, if the record and the
//! image are intact, gets the same sync ("salvage", `packjob`): the Mac's
//! unsynced changes are copied into the folder first, so packing again does
//! not lose them. (Deletions in the Mac are not carried over then; the host
//! files stay.) A sync that finds the folder changed on the host keeps the
//! record with an empty listing (no reuse, but the catalog for the salvage)
//! rather than dropping it.
//!
//! The app refreshes the record after each sync (`flush_hd`); a normal quit
//! and a crash both leave it valid, the crash with an older catalog, which
//! only means the next sync looks at more files.

use mac_core::hostpack::{FileSig, Snapshot};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Raised when the record's meaning changes. Version 1 is still read (see
/// the module's doc); anything else is ignored.
const VERSION: u32 = 2;

/// Where host files went on the volume (`mac_core::hostpack::Packed::map`).
pub(crate) type Map = Vec<(Vec<String>, PathBuf)>;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Record {
    version: u32,
    folder: String,
    /// [`listing`], hexadecimal (TOML integers are signed); empty once the
    /// host changed the folder during a session.
    listing: String,
    /// `config::fnv` of the driver bytes the volume was wrapped with.
    driver: String,
    /// The disk's size (the sparse image's, not the file's).
    #[serde(default)]
    disk_len: u64,
    /// The volume's byte offset in the disk.
    #[serde(default)]
    volume_at: u64,
    /// The volume's signature (`BD`, `H+`).
    #[serde(default)]
    signature: String,
    /// When the folder and the volume last agreed, nanoseconds since 1970.
    #[serde(default)]
    agreed: String,
    files: Vec<MapEntry>,
    /// The volume's catalog then.
    #[serde(default)]
    since: Vec<SinceEntry>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct MapEntry {
    mac: Vec<String>,
    host: String,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct SinceEntry {
    mac: Vec<String>,
    data: u64,
    rsrc: u64,
    modified: u32,
    /// Type and creator, hexadecimal (any bytes).
    kind: String,
}

/// The record's file for `image`.
pub(crate) fn record_path(image: &Path) -> PathBuf {
    let mut s = image.as_os_str().to_os_string();
    s.push(".pack.toml");
    PathBuf::from(s)
}

/// What [`listing`] found in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Listing {
    /// The fingerprint.
    pub(crate) hash: u64,
    /// Files and their bytes: what packing will read.
    pub(crate) files: u64,
    pub(crate) bytes: u64,
}

/// A fingerprint of everything packing reads from `dir` apart from the
/// bytes: each entry's path below `dir` and kind, and each file's size and
/// modification time, in the order packing visits them (names starting
/// with `.` are skipped, as packing skips them), with the files' count and
/// total size. `None` if the folder cannot be read.
pub(crate) fn listing(dir: &Path) -> Option<Listing> {
    let mut buf = Vec::new();
    let (mut files, mut bytes) = (0, 0);
    walk(dir, "", &mut buf, 0, &mut files, &mut bytes)?;
    Some(Listing {
        hash: crate::config::fnv(&buf),
        files,
        bytes,
    })
}

/// [`listing`]'s fingerprint.
pub(crate) fn folder_listing(dir: &Path) -> Option<u64> {
    listing(dir).map(|l| l.hash)
}

fn walk(
    dir: &Path,
    rel: &str,
    buf: &mut Vec<u8>,
    depth: usize,
    files: &mut u64,
    bytes: &mut u64,
) -> Option<()> {
    if depth > 32 {
        return None;
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        // The file's own metadata: on Windows the copy in the folder's
        // listing (`DirEntry::metadata`) is updated lazily.
        let meta = std::fs::metadata(e.path()).ok()?;
        let name = format!("{rel}/{}", e.file_name().to_string_lossy());
        buf.extend_from_slice(name.as_bytes());
        buf.push(0);
        buf.push(u8::from(meta.is_dir()));
        if meta.is_dir() {
            // A folder's own time is left out (Windows moves it lazily);
            // what changes inside it shows in its entries.
            walk(&e.path(), &name, buf, depth + 1, files, bytes)?;
        } else {
            buf.extend_from_slice(&meta.len().to_le_bytes());
            buf.extend_from_slice(&mtime_nanos(&meta).to_le_bytes());
            *files += 1;
            *bytes += meta.len();
        }
    }
    Some(())
}

fn mtime_nanos(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// Where a packed image keeps its volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The disk's size.
    pub(crate) disk_len: u64,
    /// The byte offset of the HFS partition's volume.
    pub(crate) volume_at: u64,
    /// The signature 1024 bytes into it (`BD`, `H+`, `HX`).
    pub(crate) signature: String,
}

/// The [`Layout`] of the sparse image at `image`, read from its partition
/// map (a few blocks): `None` when the file does not open as a sparse image
/// (missing, damaged header or table, truncated) or has no HFS partition
/// with a volume signature.
pub(crate) fn layout(image: &Path) -> Option<Layout> {
    use mac_core::hfs_read::Disk;
    let disk = mac_core::sparse::SparseImage::open_read_only(image).ok()?;
    let part = mac_core::partition::list(&disk)
        .into_iter()
        .find(mac_core::partition::Partition::is_volume)?;
    let sig = disk.read(part.start + 1024, 2)?;
    matches!(sig.as_slice(), b"BD" | b"H+" | b"HX").then(|| Layout {
        disk_len: disk.len(),
        volume_at: part.start,
        signature: String::from_utf8_lossy(&sig).into_owned(),
    })
}

fn read(image: &Path) -> Option<Record> {
    let text = std::fs::read_to_string(record_path(image)).ok()?;
    toml::from_str(&text).ok()
}

/// Whether the image still has the volume where `r` says (version 2) or
/// any intact volume (version 1, which did not record where).
fn intact(image: &Path, r: &Record) -> bool {
    let Some(now) = layout(image) else {
        return false;
    };
    r.version == 1
        || (now.disk_len == r.disk_len
            && now.volume_at == r.volume_at
            && now.signature == r.signature)
}

fn to_time(nanos: &str) -> Option<SystemTime> {
    let n: u128 = nanos.parse().ok()?;
    let secs = u64::try_from(n / 1_000_000_000).ok()?;
    UNIX_EPOCH.checked_add(Duration::new(secs, (n % 1_000_000_000) as u32))
}

fn map_of(r: &Record) -> Map {
    r.files
        .iter()
        .map(|e| (e.mac.clone(), PathBuf::from(&e.host)))
        .collect()
}

/// The catalog a version 2 record holds (`None` for version 1).
fn since_of(r: &Record) -> Option<Snapshot> {
    if r.version < 2 {
        return None;
    }
    r.since
        .iter()
        .map(|e| {
            let k = u64::from_str_radix(&e.kind, 16).ok()?.to_be_bytes();
            Some((
                e.mac.clone(),
                FileSig {
                    data_len: e.data,
                    rsrc_len: e.rsrc,
                    modified: e.modified,
                    file_type: [k[0], k[1], k[2], k[3]],
                    creator: [k[4], k[5], k[6], k[7]],
                },
            ))
        })
        .collect()
}

/// What a reusable record gives the build.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Reused {
    pub(crate) map: Map,
    /// The catalog when the folder and the volume last agreed (`None` from
    /// a version 1 record: take the volume's as it is).
    pub(crate) since: Option<Snapshot>,
    pub(crate) agreed: Option<SystemTime>,
}

/// The record of the image at `image`, if it says the image was made from
/// `folder` as it is now (`listing`) with the same `driver`, and the image
/// still holds its volume where it was put (see the module's doc: what the
/// Mac wrote to the image does not count).
pub(crate) fn reusable(image: &Path, folder: &Path, listing: u64, driver: u64) -> Option<Reused> {
    let r = read(image)?;
    let ok = matches!(r.version, 1 | VERSION)
        && r.folder == folder.to_string_lossy()
        && r.listing == format!("{listing:016x}")
        && r.driver == format!("{driver:016x}")
        && intact(image, &r);
    ok.then(|| Reused {
        map: map_of(&r),
        since: since_of(&r),
        agreed: to_time(&r.agreed),
    })
}

/// The map and catalog of the last agreement between `folder` and the
/// intact image at `image`, whatever the folder's listing now: what a
/// sync of the old image before packing it again needs (a version 2 record
/// only).
pub(crate) fn last_agreement(image: &Path, folder: &Path) -> Option<(Map, Snapshot)> {
    let r = read(image)?;
    if r.version != VERSION || r.folder != folder.to_string_lossy() || !intact(image, &r) {
        return None;
    }
    Some((map_of(&r), since_of(&r)?))
}

/// What [`save`] records.
pub(crate) struct State<'a> {
    pub(crate) folder: &'a Path,
    /// The folder's listing when it and the volume last agreed; `None` once
    /// the host changed it during a session (the image is then packed
    /// again, after a salvage).
    pub(crate) listing: Option<u64>,
    pub(crate) driver: u64,
    pub(crate) map: &'a Map,
    pub(crate) since: &'a Snapshot,
    pub(crate) agreed: SystemTime,
}

/// Record that the image at `image` holds the folder as `s` describes it.
/// An image without an intact volume gets no record.
pub(crate) fn save(image: &Path, s: &State<'_>) {
    let Some(at) = layout(image) else {
        forget(image);
        return;
    };
    let mut since: Vec<SinceEntry> = s
        .since
        .iter()
        .map(|(mac, sig)| {
            let mut k = [0u8; 8];
            k[..4].copy_from_slice(&sig.file_type);
            k[4..].copy_from_slice(&sig.creator);
            SinceEntry {
                mac: mac.clone(),
                data: sig.data_len,
                rsrc: sig.rsrc_len,
                modified: sig.modified,
                kind: format!("{:016x}", u64::from_be_bytes(k)),
            }
        })
        .collect();
    since.sort_by(|a, b| a.mac.cmp(&b.mac));
    let r = Record {
        version: VERSION,
        folder: s.folder.to_string_lossy().into_owned(),
        listing: s.listing.map_or(String::new(), |l| format!("{l:016x}")),
        driver: format!("{:016x}", s.driver),
        disk_len: at.disk_len,
        volume_at: at.volume_at,
        signature: at.signature,
        agreed: s
            .agreed
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
            .to_string(),
        files: s
            .map
            .iter()
            .map(|(mac, host)| MapEntry {
                mac: mac.clone(),
                host: host.to_string_lossy().into_owned(),
            })
            .collect(),
        since,
    };
    if let Ok(text) = toml::to_string(&r) {
        // Written beside it and renamed: a crash mid-write leaves the old
        // record, not half of one.
        let path = record_path(image);
        let mut tmp = path.clone().into_os_string();
        tmp.push(".partial");
        let tmp = PathBuf::from(tmp);
        if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path)) {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("host folder: {}: {e}", path.display());
        }
    }
}

/// Drop the record, so that the next build packs the folder again.
pub(crate) fn forget(image: &Path) {
    let _ = std::fs::remove_file(record_path(image));
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_core::fixtures::ScratchDir;

    /// A folder packed into a real sparse image (`write_sparse`), its
    /// record saved as the app saves it after packing.
    struct Packed {
        dir: ScratchDir,
        folder: PathBuf,
        image: PathBuf,
        map: Map,
        since: Snapshot,
        listing: u64,
    }

    fn packed(tag: &str) -> Packed {
        let dir = ScratchDir::new(tag);
        let folder = dir.join("Folder");
        std::fs::create_dir_all(folder.join("Sub")).unwrap();
        std::fs::write(folder.join("a.txt"), b"one").unwrap();
        std::fs::write(folder.join("Sub").join("b.txt"), b"two").unwrap();
        let image = dir.join("Folder.hda");
        let p = mac_core::hostpack::pack_folder_disk(&folder, &[0u8; 512], None, 0).unwrap();
        crate::builder::write_sparse(&image, &p.hda, &mut |_, _| true).unwrap();
        let since =
            mac_core::hostpack::snapshot(&mac_core::hfs_read::Volume::open(&p.hda).unwrap());
        let listing = folder_listing(&folder).unwrap();
        let out = Packed {
            dir,
            folder,
            image,
            map: p.map,
            since,
            listing,
        };
        out.save(Some(listing));
        out
    }

    impl Packed {
        fn save(&self, listing: Option<u64>) {
            save(
                &self.image,
                &State {
                    folder: &self.folder,
                    listing,
                    driver: 7,
                    map: &self.map,
                    since: &self.since,
                    agreed: UNIX_EPOCH + Duration::from_secs(1_700_000_000),
                },
            );
        }

        fn reused(&self) -> Option<Reused> {
            let now = folder_listing(&self.folder).unwrap();
            reusable(&self.image, &self.folder, now, 7)
        }

        /// Write `data` at `off` of the disk, as the Mac does.
        fn guest_write(&self, off: u64, data: &[u8]) {
            let mut img = mac_core::sparse::SparseImage::open(&self.image).unwrap();
            img.write_at(off, data).unwrap();
            img.flush().unwrap();
        }
    }

    #[test]
    fn the_listing_counts_what_packing_reads() {
        let p = packed("packcache-listing");
        let l = listing(&p.folder).unwrap();
        assert_eq!((l.files, l.bytes), (2, 6));
        assert_eq!(l.hash, p.listing);
        assert_eq!(folder_listing(&p.folder), Some(p.listing), "stable");
        // Hidden files are not packed and do not count.
        std::fs::write(p.folder.join(".DS_Store"), b"x").unwrap();
        assert_eq!(listing(&p.folder), Some(l));
    }

    /// What the Mac writes to the image (bytes in its free space and in
    /// the volume's own blocks, a later modification time, a longer
    /// sparse file) leaves the record valid, with the catalog and the time
    /// of the last agreement.
    #[test]
    fn guest_writes_to_the_image_keep_it_reusable() {
        let p = packed("packcache-guest");
        let first = p.reused().expect("reused as packed");
        assert_eq!(first.map, p.map);
        assert_eq!(first.since.as_ref(), Some(&p.since));
        assert_eq!(
            first.agreed,
            Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        );
        let at = layout(&p.image).unwrap();
        let file_len = std::fs::metadata(&p.image).unwrap().len();
        // The volume's bitmap and catalog area, and far into the free space.
        p.guest_write(at.volume_at + 3 * 512, &[0xA5; 512]);
        p.guest_write(at.disk_len - (8 << 20), &[0x5A; 4096]);
        assert!(
            std::fs::metadata(&p.image).unwrap().len() > file_len,
            "the sparse file grew"
        );
        let later = SystemTime::now() + Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&p.image)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(p.reused(), Some(first), "still reused");
    }

    #[test]
    fn a_change_on_the_host_packs_again() {
        type Change = fn(&Path);
        let changes: [(&str, Change); 4] = [
            ("added", |f| {
                std::fs::write(f.join("new.txt"), b"new").unwrap()
            }),
            ("resized", |f| {
                std::fs::write(f.join("a.txt"), b"one more").unwrap();
            }),
            ("touched", |f| {
                std::fs::File::options()
                    .write(true)
                    .open(f.join("Sub").join("b.txt"))
                    .unwrap()
                    .set_modified(SystemTime::now() + Duration::from_secs(60))
                    .unwrap();
            }),
            ("renamed", |f| {
                std::fs::rename(f.join("a.txt"), f.join("c.txt")).unwrap();
            }),
        ];
        for (what, change) in changes {
            let p = packed("packcache-host");
            assert!(p.reused().is_some());
            change(&p.folder);
            assert!(p.reused().is_none(), "{what}");
            // The last agreement is still there for the salvage.
            assert_eq!(
                last_agreement(&p.image, &p.folder),
                Some((p.map.clone(), p.since.clone())),
                "{what}"
            );
        }
        // Another driver, another folder, a session that saw the host
        // change the folder (no listing): packed again.
        let p = packed("packcache-other");
        assert!(reusable(&p.image, &p.folder, p.listing, 8).is_none());
        assert!(reusable(&p.image, &p.dir.join("Other"), p.listing, 7).is_none());
        p.save(None);
        assert!(p.reused().is_none());
        assert!(last_agreement(&p.image, &p.folder).is_some());
        forget(&p.image);
        assert!(reusable(&p.image, &p.folder, p.listing, 7).is_none());
    }

    #[test]
    fn a_missing_truncated_or_damaged_image_packs_again() {
        // Missing.
        let p = packed("packcache-missing");
        std::fs::remove_file(&p.image).unwrap();
        assert!(p.reused().is_none(), "missing");
        assert!(last_agreement(&p.image, &p.folder).is_none());
        // Truncated: its chunks past the end.
        let p = packed("packcache-truncated");
        let len = std::fs::metadata(&p.image).unwrap().len();
        std::fs::File::options()
            .write(true)
            .open(&p.image)
            .unwrap()
            .set_len(len - 4096)
            .unwrap();
        assert!(p.reused().is_none(), "truncated");
        // Cut into the header.
        let p = packed("packcache-cut");
        std::fs::File::options()
            .write(true)
            .open(&p.image)
            .unwrap()
            .set_len(100)
            .unwrap();
        assert!(p.reused().is_none(), "cut");
        // The volume header damaged.
        let p = packed("packcache-header");
        let at = layout(&p.image).unwrap();
        p.guest_write(at.volume_at + 1024, b"XX");
        assert!(p.reused().is_none(), "no volume signature");
        assert!(last_agreement(&p.image, &p.folder).is_none());
        // The partition map gone.
        let p = packed("packcache-map");
        p.guest_write(0, &[0; 1024]);
        assert!(p.reused().is_none(), "no partition map");
        // Another flat file in its place.
        let p = packed("packcache-flat");
        std::fs::write(&p.image, vec![0u8; 8192]).unwrap();
        assert!(p.reused().is_none(), "not a sparse image");
    }

    /// A version 1 record (image length and time, no layout or catalog) is
    /// honoured while the folder, driver and an intact image agree.
    #[test]
    fn a_version_1_record_is_checked_and_honoured() {
        let p = packed("packcache-v1");
        let v1 = format!(
            "version = 1\nfolder = {:?}\nlisting = \"{:016x}\"\ndriver = \"{:016x}\"\n\
             image_len = 1\nimage_mtime = \"2\"\n\n[[files]]\nmac = [\"a.txt\"]\nhost = {:?}\n",
            p.folder.to_string_lossy(),
            p.listing,
            7,
            p.folder.join("a.txt").to_string_lossy(),
        );
        std::fs::write(record_path(&p.image), v1).unwrap();
        let r = p.reused().expect("honoured");
        assert_eq!(r.map, vec![(vec!["a.txt".into()], p.folder.join("a.txt"))]);
        assert_eq!((r.since, r.agreed), (None, None));
        assert!(last_agreement(&p.image, &p.folder).is_none(), "no catalog");
        std::fs::write(p.folder.join("a.txt"), b"changed").unwrap();
        assert!(p.reused().is_none());
        let other = record_path(&p.image);
        let text = std::fs::read_to_string(&other)
            .unwrap()
            .replace("version = 1", "version = 9");
        std::fs::write(&other, text).unwrap();
        assert!(reusable(&p.image, &p.folder, p.listing, 7).is_none());
    }
}
