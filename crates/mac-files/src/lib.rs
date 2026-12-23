//! Macintosh disk images as editable volumes: the library under the disk
//! manager (and, later, the emulator's Disk Explorer).
//!
//! - [`model`]: a volume's folders and files with all their metadata, and
//!   the operations on them (create folder, add, delete, rename, move, edit
//!   Finder info); written again whole through `mac_core::hfs_build`.
//! - [`document`]: an image file (raw, Disk Copy 4.2, sparse; bare or
//!   partitioned) opened on one volume, saved through a verified copy with a
//!   `.bak` backup, refusing to overwrite changes made by another program.
//! - [`blank`]: new, empty floppy and partitioned hard disk images.
//! - [`transfer`]: image to image, image to host (MacBinary II/III, BinHex,
//!   AppleDouble, data fork) and host to image (all of those recognised).
//!
//! The formats themselves (partition maps, HFS/HFS Plus/MFS reading, the
//! HFS writer, MacBinary, BinHex, StuffIt) are in `mac-core`.

pub mod archive;
pub mod blank;
pub mod document;
pub mod model;
pub mod picture;
pub mod preview;
pub mod resource;
pub mod transfer;

pub use document::{partitions, Container, Document, Saved};
pub use model::{fit_name, fit_raw, Error, FileStamp, Fork, ItemInfo, NewFile, Node, VolumeModel};
pub use transfer::{Encoding, ImportOptions, Report};

/// Seconds since 1970, now.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Mac time (seconds since 1904), now.
pub fn mac_now() -> u32 {
    (unix_now() + 2_082_844_800) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mac-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn file(name: &str, data: &[u8], rsrc: &[u8]) -> NewFile {
        NewFile {
            name: name.into(),
            file_type: *b"APPL",
            creator: *b"TEST",
            data: data.to_vec(),
            rsrc: rsrc.to_vec(),
            ..NewFile::default()
        }
    }

    /// Nested folders are made, filled, saved, read back, then a branch is
    /// deleted and its space comes back.
    #[test]
    fn nested_folders_are_created_and_deleted() {
        let dir = temp("nested");
        let path = dir.join("Test.dsk");
        let mut m = VolumeModel::blank("Test", 1440 * 1024).unwrap();
        let a = m.make_folder(2, "Games", 1).unwrap();
        let b = m.make_folder(a, "Arcade", 1).unwrap();
        let c = m.make_folder(b, "Old • Café", 1).unwrap();
        let big: Vec<u8> = (0..200_000u32).map(|i| (i * 7) as u8).collect();
        m.add_file(c, file("Blaster™", &big, b"RSRC"), 1).unwrap();
        m.add_file(a, file("Read Me", b"hello", &[]), 1).unwrap();
        assert_eq!(
            m.make_folder(a, "ARCADE", 1),
            Err(Error::Exists("ARCADE".into()))
        );
        assert!(matches!(m.make_folder(a, "a:b", 1), Err(Error::BadName(_))));
        document::create(&path, &m, 0).unwrap();

        let mut doc = Document::open(&path, None).unwrap();
        assert_eq!(doc.model.name(), "Test");
        assert_eq!(doc.model.counts(), (2, 3));
        let blaster = doc
            .model
            .lookup(&["Games", "Arcade", "Old • Café", "Blaster™"])
            .unwrap()
            .clone();
        let disk = mac_core::hfs_read::open_file(&path).unwrap();
        assert_eq!(blaster.data.read(&*disk).unwrap(), big);
        assert_eq!(blaster.rsrc.read(&*disk).unwrap(), b"RSRC");
        assert_eq!(&blaster.file_type(), b"APPL");
        drop(disk);
        let free_before = doc.model.info.free_blocks;

        let arcade = doc.model.lookup(&["Games", "Arcade"]).unwrap().cnid;
        assert_eq!(doc.model.delete(arcade, 5).unwrap(), 3);
        doc.save(0).unwrap();
        assert_eq!(doc.model.counts(), (1, 1));
        assert!(doc.model.lookup(&["Games", "Arcade"]).is_none());
        assert!(doc.model.info.free_blocks > free_before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Renames and moves keep IDs, refuse a folder inside itself, and survive
    /// a save.
    #[test]
    fn rename_and_move() {
        let dir = temp("move");
        let path = dir.join("M.dsk");
        let mut m = VolumeModel::blank("M", 800 * 1024).unwrap();
        let a = m.make_folder(2, "A", 1).unwrap();
        let b = m.make_folder(a, "B", 1).unwrap();
        let f = m.add_file(2, file("F", b"x", &[]), 1).unwrap();
        assert_eq!(m.move_to(a, b, 1), Err(Error::Loop));
        assert_eq!(m.move_to(a, a, 1), Err(Error::Loop));
        m.move_to(f, b, 1).unwrap();
        m.rename(f, "Renamed", 1).unwrap();
        m.move_to(b, 2, 1).unwrap();
        assert_eq!(m.rename(2, "x", 1), Err(Error::Root));
        m.set_volume_name("Moved").unwrap();
        document::create(&path, &m, 0).unwrap();
        let doc = Document::open(&path, None).unwrap();
        assert_eq!(doc.model.name(), "Moved");
        let n = doc.model.lookup(&["B", "Renamed"]).unwrap();
        assert_eq!(n.cnid, f);
        assert_eq!(doc.model.lookup(&["B"]).unwrap().cnid, b);
        assert!(doc.model.children(a).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save keeps the previous file as `.bak`, leaves no `.tmp`, and is
    /// refused when another program changed the file.
    #[test]
    fn saving_keeps_a_backup_and_refuses_changes_made_elsewhere() {
        let dir = temp("bak");
        let path = dir.join("B.dsk");
        let mut m = VolumeModel::blank("B", 800 * 1024).unwrap();
        m.add_file(2, file("One", b"1", &[]), 1).unwrap();
        document::create(&path, &m, 0).unwrap();
        let before = std::fs::read(&path).unwrap();
        let mut doc = Document::open(&path, None).unwrap();
        doc.model.add_file(2, file("Two", b"2", &[]), 2).unwrap();
        let saved = doc.save(0).unwrap();
        assert_eq!(saved.files, 2);
        assert_eq!(std::fs::read(&saved.backup).unwrap(), before);
        assert!(!dir.join("B.dsk.tmp").exists());
        // Someone else writes to the image.
        let mut other = std::fs::read(&path).unwrap();
        other[0] = 0x55;
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&path, &other).unwrap();
        doc.model.add_file(2, file("Three", b"3", &[]), 3).unwrap();
        assert!(doc.changed_on_disk());
        assert_eq!(doc.save(0), Err(Error::ChangedOnDisk));
        assert_eq!(std::fs::read(&path).unwrap(), other, "left alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sparse image is saved through its chunk table and stays sparse.
    #[test]
    fn a_sparse_image_is_saved() {
        let dir = temp("sparse");
        let path = dir.join("S.hda");
        let size = 64u64 << 20;
        let mut img = mac_core::sparse::SparseImage::create(&path, size).unwrap();
        let vol = mac_core::hfs_build::build_in_memory(
            &{
                let mut spec = mac_core::hfs_build::VolumeSpec {
                    name: b"Sparse".to_vec(),
                    ..Default::default()
                };
                spec.files.push(mac_core::hfs_build::FileSpec {
                    cnid: 16,
                    parent: 2,
                    name: b"Inside".to_vec(),
                    data_len: 5000,
                    rsrc_len: 1,
                    ..Default::default()
                });
                spec
            },
            size,
            0,
            &[(&[7; 5000], b"R")],
        )
        .unwrap();
        img.write_at(0, &vol).unwrap();
        img.flush().unwrap();
        drop(img);
        let mut doc = Document::open(&path, None).unwrap();
        assert_eq!(doc.container, Container::Sparse);
        let f = doc.model.make_folder(2, "Added", 2).unwrap();
        doc.model.add_file(f, file("New", b"new", &[]), 2).unwrap();
        doc.save(0).unwrap();
        assert_eq!(doc.container, Container::Sparse);
        let disk = mac_core::hfs_read::open_file(&path).unwrap();
        let inside = doc.model.lookup(&["Inside"]).unwrap();
        assert_eq!(inside.data.read(&*disk).unwrap(), vec![7; 5000]);
        let new = doc.model.lookup(&["Added", "New"]).unwrap();
        assert_eq!(new.data.read(&*disk).unwrap(), b"new");
        drop(disk);
        assert!(
            std::fs::metadata(&path).unwrap().len() < size / 4,
            "still sparse"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dc42_checksum_matches_a_known_value() {
        // Words 0x0001, 0x0002: ((0 + 1) ror 1) = 0x80000000, + 2 = 0x80000002, ror 1.
        assert_eq!(document::dc42_checksum(&[0, 1, 0, 2]), 0x4000_0001);
    }
}
