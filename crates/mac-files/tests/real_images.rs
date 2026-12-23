//! Volumes written again without a change come back the same: every file
//! and folder with its ID, name, Finder info, catalog flags, dates and both
//! forks byte for byte, the volume's boot blocks, `drFndrInfo`, dates and
//! next ID, and everything in the image outside the volume (partition map,
//! drivers).
//!
//! The `generated_*` tests make their images here (a raw floppy with boot
//! blocks, a Disk Copy 4.2 floppy, a partitioned hard disk with a driver)
//! and always run. The others take real system disks from `roms/` and
//! `disks/` (Apple's files, which the repository cannot ship): each is
//! copied first, never written where it lies; a missing image is skipped.

use mac_core::fixtures::ScratchDir;
use mac_core::hfs_tree::{TreeDir, TreeFile};
use mac_files::blank::{create, FloppyFormat, Kind, Spec};
use mac_files::{Document, VolumeModel};
use std::path::{Path, PathBuf};

fn repo(rel: &str) -> PathBuf {
    mac_core::fixtures::locate(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

fn copy(rel: &str, tag: &str) -> Option<(ScratchDir, PathBuf)> {
    let src = repo(rel);
    if !mac_core::fixtures::exists(&src) {
        return None;
    }
    let dir = ScratchDir::new(&format!("mac-files-real-{tag}"));
    let to = dir.path().join(src.file_name().unwrap());
    mac_core::fixtures::copy(&src, &to).unwrap();
    Some((dir, to))
}

/// (ID, parent, name, dir, catalog flags, Finder info, ext info, dates,
/// data, rsrc) of every item.
type Item = (
    u32,
    u32,
    Vec<u8>,
    bool,
    u16,
    [u8; 16],
    [u8; 16],
    [u32; 3],
    Vec<u8>,
    Vec<u8>,
);

fn items(m: &VolumeModel, path: &Path) -> Vec<Item> {
    let disk = mac_core::hfs_read::open_file(path).unwrap();
    let mut v: Vec<Item> = m
        .nodes()
        .map(|n| {
            (
                n.cnid,
                n.parent,
                n.name.clone(),
                n.dir,
                // The writer sets a file record's in-use bit.
                if n.dir {
                    n.cat_flags
                } else {
                    n.cat_flags | 0x80
                },
                n.finder_info,
                n.ext_info,
                [n.created, n.modified, n.backup],
                n.data.read(&*disk).unwrap(),
                n.rsrc.read(&*disk).unwrap(),
            )
        })
        .collect();
    v.sort_by_key(|i| i.0);
    v
}

fn rewrite_unchanged(rel: &str, tag: &str) {
    let Some((_dir, path)) = copy(rel, tag) else {
        return;
    };
    rewrite_copy(rel, &path);
}

/// Open the image at `path` (a copy), save it unchanged and compare.
fn rewrite_copy(rel: &str, path: &Path) {
    let path = path.to_path_buf();
    let original = std::fs::read(&path).unwrap();
    let mut doc = Document::open(&path, None).unwrap();
    let before = items(&doc.model, &path);
    let info = doc.model.info.clone();
    let container = doc.container;
    doc.save(1_700_000_000)
        .unwrap_or_else(|e| panic!("{rel}: {e}"));
    let after = items(&doc.model, &path);
    assert_eq!(before.len(), after.len(), "{rel}");
    for (b, a) in before.iter().zip(&after) {
        assert_eq!(b, a, "{rel}: {}", mac_core::hfs_read::mac_roman(&b.2));
    }
    let new = &doc.model.info;
    assert_eq!(new.boot_blocks, info.boot_blocks, "{rel}: boot blocks");
    assert_eq!(new.finder_info, info.finder_info, "{rel}: drFndrInfo");
    assert_eq!(new.raw_name, info.raw_name);
    assert_eq!((new.created, new.backup), (info.created, info.backup));
    assert_eq!(
        new.modified, info.modified,
        "unchanged: the modification date stays"
    );
    assert_eq!(new.write_count, info.write_count.wrapping_add(1));
    assert!(new.next_id >= info.next_id);
    assert_eq!((new.start, new.len), (info.start, info.len));
    // Outside the volume nothing moved.
    let saved = std::fs::read(&path).unwrap();
    assert_eq!(saved.len(), original.len());
    let offset = if container == mac_files::Container::DiskCopy42 {
        84
    } else {
        0
    };
    let start = (info.start + offset) as usize;
    let end = start + info.len as usize;
    assert_eq!(
        saved[..start.min(64)],
        original[..start.min(64)],
        "{rel}: header"
    );
    if container == mac_files::Container::DiskCopy42 {
        assert_eq!(saved[..72], original[..72]);
        let sum = u32::from_be_bytes(saved[72..76].try_into().unwrap());
        let len = u32::from_be_bytes(saved[64..68].try_into().unwrap()) as usize;
        assert_eq!(
            sum,
            mac_files::document::dc42_checksum(&saved[84..84 + len])
        );
        assert_eq!(saved[76..84], original[76..84]);
    } else {
        assert_eq!(
            saved[..start],
            original[..start],
            "{rel}: partition map and drivers"
        );
    }
    assert_eq!(saved[end..], original[end..], "{rel}: after the volume");
    assert_eq!(std::fs::read(doc.backup_path()).unwrap(), original);
    eprintln!("{rel}: {} items rewritten identically", after.len());
}

/// Files and folders with what a real System disk has: both forks, Finder
/// flags, dates, names with Mac Roman accents, a folder in a folder, an
/// empty fork.
fn sample_tree() -> TreeDir {
    let file = |name: &str, ty: &[u8; 4], data: Vec<u8>, rsrc: Vec<u8>| TreeFile {
        name: name.into(),
        file_type: *ty,
        creator: *b"MACS",
        flags: 0x0100,
        created: 2_900_000_000,
        modified: 2_950_000_000,
        data,
        rsrc,
    };
    TreeDir {
        name: String::new(),
        files: vec![
            file("Read Me", b"ttro", b"Hello".repeat(300), Vec::new()),
            file("Caf\u{e9} Menu", b"TEXT", vec![0xA5; 9000], vec![1; 700]),
        ],
        dirs: vec![TreeDir {
            name: "System Folder".into(),
            files: vec![
                file(
                    "System",
                    b"zsys",
                    Vec::new(),
                    (0..60_000u32).map(|i| i as u8).collect(),
                ),
                file("Finder", b"FNDR", Vec::new(), vec![0x4E; 30_000]),
            ],
            dirs: vec![TreeDir {
                name: "Preferences".into(),
                files: vec![file("Finder Prefs", b"pref", vec![7; 10], vec![9; 300])],
                dirs: Vec::new(),
            }],
        }],
    }
}

/// A new image of `spec` at `path` holding [`sample_tree`].
fn generated(dir: &ScratchDir, spec: &Spec, file: &str) -> PathBuf {
    let src = dir.join("source.dsk");
    std::fs::write(
        &src,
        mac_core::hfs_tree::build_tree("Source", &sample_tree(), 1440 * 1024, 0).unwrap(),
    )
    .unwrap();
    let from = Document::open(&src, None).unwrap();
    let path = dir.join(file);
    let mut doc = create(&path, spec, 1_700_000_000).unwrap();
    let ids: Vec<u32> = from.model.children(2).iter().map(|n| n.cnid).collect();
    mac_files::transfer::copy_between(&from, &ids, &mut doc.model, 2, 0).unwrap();
    doc.save(1_700_000_000).unwrap();
    path
}

fn spec(kind: Kind, floppy: FloppyFormat) -> Spec {
    Spec {
        name: "Generated".into(),
        kind,
        floppy,
        driver: (!kind.is_floppy()).then(|| (0..9000u32).map(|i| (i * 7) as u8).collect()),
    }
}

#[test]
fn a_generated_floppy_with_boot_blocks_rewrites_unchanged() {
    let dir = ScratchDir::new("mac-files-gen-floppy");
    let path = generated(&dir, &spec(Kind::Floppy800, FloppyFormat::Raw), "gen.dsk");
    // Boot blocks as a System disk has them: they must come through.
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[..2].copy_from_slice(b"LK");
    for (i, b) in bytes[2..1024].iter_mut().enumerate() {
        *b = (i * 13) as u8;
    }
    std::fs::write(&path, &bytes).unwrap();
    rewrite_copy("generated 800K floppy", &path);
}

#[test]
fn a_generated_disk_copy_image_rewrites_unchanged() {
    let dir = ScratchDir::new("mac-files-gen-dc42");
    let path = generated(
        &dir,
        &spec(Kind::Floppy1440, FloppyFormat::DiskCopy42),
        "gen.image",
    );
    rewrite_copy("generated Disk Copy 4.2 floppy", &path);
}

#[test]
fn a_generated_partitioned_hard_disk_rewrites_unchanged() {
    let dir = ScratchDir::new("mac-files-gen-hda");
    let path = generated(
        &dir,
        &spec(Kind::HardDisk(20), FloppyFormat::Raw),
        "gen.hda",
    );
    rewrite_copy("generated 20 MB hard disk", &path);
}

#[test]
fn a_floppy_rewrites_unchanged() {
    rewrite_unchanged("disks/System_6.0.8.dsk", "608");
}

#[test]
fn a_disk_copy_image_rewrites_unchanged() {
    rewrite_unchanged("disks/System_7.0.1_dc42.img", "dc42");
}

#[test]
fn a_partitioned_hard_disk_rewrites_unchanged() {
    rewrite_unchanged("disks/System_7.0.1.hda", "hda");
}

#[test]
fn a_big_system_volume_rewrites_unchanged() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    rewrite_unchanged("disks/Macintosh/Volumes/Mac OS 8.1.hfv", "81");
    rewrite_unchanged("disks/Macintosh/Volumes/System Installers.hfv", "inst");
}

/// Every picture resource (icons, `cicn`, `PICT`) in the resource forks of
/// real System volumes decodes; PICTs may carry a note about what isn't
/// drawn; System 7's compressed resources are recognised (not decoded);
/// none may fail.
#[test]
fn real_resources_decode() {
    let mut images = vec![
        "disks/System_6.0.8.dsk",
        "disks/System_7.0.1.hda",
        "disks/games/CapnMagneto2168k-expanded.dsk",
    ];
    if !cfg!(debug_assertions) {
        images.push("disks/Macintosh/Volumes/Mac OS 8.1.hfv");
    }
    for rel in images {
        let path = repo(rel);
        if !mac_core::fixtures::exists(&path) {
            continue;
        }
        let disk = mac_core::hfs_read::open_file(&path).unwrap();
        let vol = mac_core::hfs_read::Volume::open(&*disk).unwrap();
        let (mut ok, mut noted, mut packed, mut kinds) =
            (0, 0, 0, std::collections::BTreeMap::new());
        let mut failed = Vec::new();
        for e in vol.entries().iter().filter(|e| !e.dir && e.rsrc_len > 0) {
            let Ok(res) = mac_files::resource::parse(&vol.read(e, true).unwrap()) else {
                failed.push(format!("{}: resource map", e.name));
                continue;
            };
            for r in &res {
                match mac_files::picture::resource_picture(r, &res) {
                    Some(Ok((p, note))) => {
                        assert!(p.width > 0 && p.height > 0);
                        ok += 1;
                        noted += usize::from(note.is_some());
                        *kinds.entry(r.kind_text()).or_insert(0) += 1;
                    }
                    Some(Err(_)) if r.compressed().is_some() => packed += 1,
                    Some(Err(err)) => {
                        failed.push(format!("{} {} {}: {err}", e.name, r.kind_text(), r.id))
                    }
                    None => {}
                }
            }
        }
        eprintln!(
            "{rel}: {ok} pictures ({noted} with notes) {kinds:?}; {packed} compressed; {} failed",
            failed.len()
        );
        for f in failed.iter().take(10) {
            eprintln!("   {f}");
        }
        assert!(failed.is_empty(), "{rel}: {failed:?}");
    }
}

/// Disk Copy 6 self-mounting images (NDIF in MacBinary) and CD images: each
/// volume listed and every file's forks found. Read where they lie (they are
/// only read).
#[test]
fn real_ndif_and_cd_images_list() {
    let images = [
        "disks/Macintosh/System Software/Disk Copy/Disk_Copy_6.3.3.smi.bin",
        "disks/Macintosh/System Software/Disk First Aid/Disk_First_Aid_8.2.smi.bin",
        "disks/Macintosh/System Software/Disk First Aid/Disk_First_Aid_8.6.1.smi.bin",
        "disks/Macintosh/System Software/Startup Disk 9.2.1/Startup_Disk_9.2.1.smi.bin",
        "disks/Macintosh/Games/Quake2-Mac-1999/Quake2.iso",
        "disks/Macintosh/Games/PowerPC/AlphaCentauri.toast",
        "disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso",
    ];
    for rel in images {
        let path = repo(rel);
        if !mac_core::fixtures::exists(&path) {
            continue;
        }
        let parts = mac_files::partitions(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let vols: Vec<_> = parts.iter().filter(|p| p.is_volume()).collect();
        let mut indexes: Vec<Option<usize>> = vols.iter().map(|p| Some(p.index)).collect();
        if indexes.is_empty() {
            indexes.push(None);
        }
        for index in indexes {
            let doc =
                Document::open(&path, index).unwrap_or_else(|e| panic!("{rel} {index:?}: {e}"));
            let (files, folders) = doc.model.counts();
            let disk = mac_core::hfs_read::open_file(&path).unwrap();
            // Every fork of the first files reads.
            let mut read = 0;
            for n in doc.model.nodes().filter(|n| !n.dir).take(200) {
                let f = doc
                    .model
                    .mac_file(n.cnid, &*disk)
                    .unwrap_or_else(|e| panic!("{rel}: \"{}\": {e}", n.name()));
                assert_eq!(f.data.len() as u64, n.data.len());
                read += 1;
            }
            eprintln!(
                "{rel} {index:?}: {:?} \"{}\", {files} files, {folders} folders ({read} read); {}",
                doc.model.format,
                doc.model.name(),
                doc.read_only.as_deref().unwrap_or("writable")
            );
            assert!(files > 0, "{rel}");
        }
    }
}
