//! Disk Copy 6 (NDIF) images arriving in MacBinary, BinHex or with an
//! AppleDouble file; ISO 9660 CDs and Mac/PC hybrids; blank images with
//! files copied in. All made here, no fixtures needed.

use std::path::{Path, PathBuf};

use mac_core::hfs_tree::{TreeDir, TreeFile};
use mac_core::iso9660::{self, Options};
use mac_core::macfile::MacFile;
use mac_files::{document, Document, Encoding};

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mf-formats-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn tree() -> TreeDir {
    TreeDir {
        name: String::new(),
        files: vec![
            TreeFile {
                name: "Read Me".into(),
                file_type: *b"TEXT",
                creator: *b"ttxt",
                data: b"Hello from the disk".to_vec(),
                ..Default::default()
            },
            TreeFile {
                name: "Game".into(),
                file_type: *b"APPL",
                creator: *b"GAME",
                // Something ADC packs, not all one byte.
                data: (0..40_000u32).map(|i| (i % 97) as u8).collect(),
                rsrc: vec![0x42; 2500],
                ..Default::default()
            },
        ],
        dirs: vec![TreeDir {
            name: "Levels".into(),
            files: vec![TreeFile {
                name: "Level 1".into(),
                data: vec![1; 3000],
                ..Default::default()
            }],
            dirs: Vec::new(),
        }],
    }
}

/// The volume's file names, sorted, with each data fork's length.
fn listing(doc: &Document) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = doc
        .model
        .nodes()
        .filter(|n| !n.dir)
        .map(|n| (n.name(), n.data.len()))
        .collect();
    v.sort();
    v
}

fn read_fork(path: &Path, doc: &Document, name: &str, rsrc: bool) -> Vec<u8> {
    let n = doc.model.nodes().find(|n| n.name() == name).unwrap();
    let disk = mac_core::hfs_read::open_file(path).unwrap();
    let f = doc.model.mac_file(n.cnid, &*disk).unwrap();
    if rsrc {
        f.rsrc
    } else {
        f.data
    }
}

#[test]
fn ndif_images_open_from_macbinary_binhex_and_appledouble() {
    let dir = temp("ndif");
    let hfs = mac_core::hfs_tree::build_tree("Game Disk", &tree(), 800 * 1024, 0).unwrap();
    for adc in [true, false] {
        let (data, rsrc) = mac_core::ndif::encode(&hfs, "Game Disk", 40, adc);
        if adc {
            assert!(data.len() < hfs.len() / 4, "ADC packs it: {}", data.len());
        }
        let mut f = MacFile::new(b"Game Disk.img", *b"rohd", *b"ddsk");
        f.data = data;
        f.rsrc = rsrc;
        let bin = dir.join(format!("Game Disk {adc}.img.bin"));
        let m = mac_core::macbinary::MacBinary::from_file(&f, 2);
        std::fs::write(&bin, mac_core::macbinary::encode(&m)).unwrap();
        let hqx = dir.join(format!("Game Disk {adc}.img.hqx"));
        std::fs::write(&hqx, mac_core::binhex::encode(&f)).unwrap();
        let plain = dir.join(format!("Game Disk {adc}.img"));
        std::fs::write(&plain, &f.data).unwrap();
        std::fs::write(
            dir.join(format!("._Game Disk {adc}.img")),
            mac_core::appledouble::encode_header(&f),
        )
        .unwrap();
        for (path, wrapper) in [
            (&bin, "MacBinary"),
            (&hqx, "BinHex"),
            (&plain, "AppleDouble"),
        ] {
            let doc = Document::open(path, None).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            assert_eq!(doc.model.name(), "Game Disk");
            assert_eq!(doc.container, mac_files::Container::Wrapped);
            let why = doc.read_only.clone().expect("read-only");
            assert!(why.contains("NDIF") && why.contains(wrapper), "{why}");
            assert!(
                why.contains(if adc { "ADC" } else { "uncompressed" }),
                "{why}"
            );
            assert_eq!(
                listing(&doc),
                [
                    ("Game".to_string(), 40_000),
                    ("Level 1".to_string(), 3000),
                    ("Read Me".to_string(), 19)
                ]
            );
            assert_eq!(
                read_fork(path, &doc, "Read Me", false),
                b"Hello from the disk"
            );
            assert_eq!(read_fork(path, &doc, "Game", true), vec![0x42; 2500]);
            // Saving is refused.
            let mut doc = doc;
            assert!(doc.save(0).is_err());
        }
    }
    // A plain image beside an AppleDouble file without an NDIF map (as
    // macOS leaves on other disks) is read where it lies.
    let dsk = dir.join("plain.dsk");
    std::fs::write(&dsk, &hfs).unwrap();
    let mut f = MacFile::new(b"plain.dsk", *b"dImg", *b"dCpy");
    f.rsrc = mac_core::ndif::fork_with(b"STR ", 1, b"\x02hi");
    std::fs::write(
        dir.join("._plain.dsk"),
        mac_core::appledouble::encode_header(&f),
    )
    .unwrap();
    let doc = Document::open(&dsk, None).unwrap();
    assert_eq!(doc.container, mac_files::Container::Raw);
    assert!(doc.read_only.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// An APM hybrid: the partition map in the ISO system area, the ISO volume,
/// then the HFS partition.
fn hybrid() -> Vec<u8> {
    let hfs = mac_core::hfs_tree::build_tree("Mac Side", &tree(), 800 * 1024, 0).unwrap();
    let opts = Options {
        rock_ridge: false,
        joliet: true,
        apple: false,
    };
    // The ISO's length doesn't depend on the system area.
    let len = iso9660::build("PC SIDE", &tree(), opts, &[]).len();
    let hfs_block = (len / 512) as u32;
    let hfs_blocks = (hfs.len() / 512) as u32;
    let mut map = vec![0u8; 3 * 512];
    map[0..2].copy_from_slice(b"ER");
    map[2..4].copy_from_slice(&512u16.to_be_bytes());
    for (i, (start, blocks, name, kind)) in [
        (1u32, 2u32, "Apple", "Apple_partition_map"),
        (hfs_block, hfs_blocks, "Mac Side", "Apple_HFS"),
    ]
    .into_iter()
    .enumerate()
    {
        let e = &mut map[512 * (1 + i)..512 * (2 + i)];
        e[0..2].copy_from_slice(b"PM");
        e[4..8].copy_from_slice(&2u32.to_be_bytes());
        e[8..12].copy_from_slice(&start.to_be_bytes());
        e[12..16].copy_from_slice(&blocks.to_be_bytes());
        e[16..16 + name.len()].copy_from_slice(name.as_bytes());
        e[48..48 + kind.len()].copy_from_slice(kind.as_bytes());
        e[84..88].copy_from_slice(&blocks.to_be_bytes());
    }
    let mut img = iso9660::build("PC SIDE", &tree(), opts, &map);
    assert_eq!(img.len(), len);
    img.extend_from_slice(&hfs);
    img
}

#[test]
fn iso_cds_and_both_sides_of_a_hybrid() {
    let dir = temp("iso");
    // A pure ISO with Rock Ridge and Apple's extensions.
    let iso = dir.join("pure.iso");
    std::fs::write(
        &iso,
        iso9660::build(
            "Pure CD",
            &tree(),
            Options {
                rock_ridge: true,
                joliet: true,
                apple: true,
            },
            &[],
        ),
    )
    .unwrap();
    let parts = document::partitions(&iso).unwrap();
    assert_eq!(parts.len(), 1);
    assert!(parts[0].is_iso());
    let doc = Document::open(&iso, None).unwrap();
    assert_eq!(doc.model.format, mac_core::hfs_read::Format::Iso9660);
    assert_eq!(doc.model.name(), "Pure CD", "the Joliet volume name");
    assert!(doc.read_only.is_some());
    assert_eq!(read_fork(&iso, &doc, "Game", true), vec![0x42; 2500]);
    let game = doc.model.nodes().find(|n| n.name() == "Game").unwrap();
    assert_eq!((&game.file_type(), &game.creator()), (b"APPL", b"GAME"));
    // Exported to the host, MacBinary keeps the resource fork.
    let out = dir.join("out");
    let disk = mac_core::hfs_read::open_file(&iso).unwrap();
    let r =
        mac_files::transfer::export(&doc.model, &*disk, &[2], &out, Encoding::MacBinaryII).unwrap();
    assert_eq!((r.files, r.errors.len()), (3, 0));
    let bin = std::fs::read(out.join("Game.bin")).unwrap();
    let m = mac_core::macbinary::decode(&bin, true).unwrap();
    assert_eq!(m.rsrc, vec![0x42; 2500]);
    // The hybrid: the HFS partition first, the ISO side after it.
    let cd = dir.join("hybrid.toast");
    std::fs::write(&cd, hybrid()).unwrap();
    let parts = document::partitions(&cd).unwrap();
    let kinds: Vec<&str> = parts.iter().map(|p| p.kind.as_str()).collect();
    assert_eq!(kinds, ["Apple_partition_map", "Apple_HFS", "ISO 9660"]);
    assert_eq!(parts[2].name, "PC SIDE");
    assert!(parts[2].is_volume() && parts[2].is_iso());
    let mac = Document::open(&cd, None).unwrap();
    assert_eq!(mac.model.format, mac_core::hfs_read::Format::Hfs);
    assert_eq!(mac.model.name(), "Mac Side");
    let pc = Document::open(&cd, Some(mac_core::partition::ISO_INDEX)).unwrap();
    assert_eq!(pc.model.format, mac_core::hfs_read::Format::Iso9660);
    assert_eq!(pc.model.name(), "PC SIDE");
    // Joliet names on the PC side; the same bytes on both sides.
    assert_eq!(listing(&pc), listing(&mac));
    assert_eq!(read_fork(&cd, &pc, "Level 1", false), vec![1; 3000]);
    assert_eq!(read_fork(&cd, &mac, "Level 1", false), vec![1; 3000]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn blank_images_take_files_from_another_image() {
    use mac_files::blank::{create, FloppyFormat, Kind, Spec};
    let dir = temp("blank");
    let src = dir.join("src.dsk");
    std::fs::write(
        &src,
        mac_core::hfs_tree::build_tree("Source", &tree(), 800 * 1024, 0).unwrap(),
    )
    .unwrap();
    let from = Document::open(&src, None).unwrap();
    for (kind, floppy, ext) in [
        (Kind::Floppy400Hfs, FloppyFormat::Raw, "dsk"),
        (Kind::Floppy800, FloppyFormat::DiskCopy42, "image"),
        (Kind::Floppy1440, FloppyFormat::Raw, "dsk"),
        (Kind::HardDisk(20), FloppyFormat::Raw, "hda"),
    ] {
        let path = dir.join(format!("{kind:?}.{ext}"));
        let spec = Spec {
            name: "New".into(),
            kind,
            floppy,
            driver: (!kind.is_floppy()).then(|| vec![0x60; 4096]),
        };
        let mut doc = create(&path, &spec, 0).unwrap();
        let ids: Vec<u32> = from.model.children(2).iter().map(|n| n.cnid).collect();
        mac_files::transfer::copy_between(&from, &ids, &mut doc.model, 2, 0).unwrap();
        doc.save(0).unwrap();
        let again = Document::open(&path, None).unwrap();
        assert_eq!(listing(&again), listing(&from), "{kind:?}");
        assert_eq!(read_fork(&path, &again, "Game", true), vec![0x42; 2500]);
    }
    // A 400K MFS disk holds files, not folders.
    let path = dir.join("mfs.dsk");
    let spec = Spec {
        name: "New".into(),
        kind: Kind::Floppy400,
        floppy: FloppyFormat::Raw,
        driver: None,
    };
    let mut doc = create(&path, &spec, 0).unwrap();
    let (folders, files): (Vec<_>, Vec<_>) = from.model.children(2).iter().partition(|n| n.dir);
    let ids = |v: &[&mac_files::model::Node]| v.iter().map(|n| n.cnid).collect::<Vec<u32>>();
    assert!(!folders.is_empty() && !files.is_empty());
    let copy = |i: &[u32], d: &mut Document| {
        mac_files::transfer::copy_between(&from, i, &mut d.model, 2, 0)
    };
    assert_eq!(
        copy(&ids(&folders), &mut doc),
        Err(mac_files::model::Error::NoFolders)
    );
    copy(&ids(&files), &mut doc).unwrap();
    doc.save(0).unwrap();
    let again = Document::open(&path, None).unwrap();
    assert_eq!(again.model.format, mac_core::hfs_read::Format::Mfs);
    assert_eq!(again.model.children(2).len(), files.len());
    let _ = std::fs::remove_dir_all(&dir);
}
