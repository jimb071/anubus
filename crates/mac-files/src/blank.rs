//! New, empty disk images: floppies (400K in MFS or HFS, 800K, 1.44 MB; raw `.dsk` or
//! Disk Copy 4.2 `.image`) and Apple-partitioned hard disks (`.hda`/`.img`)
//! of any size, these holding a freshly initialized HFS volume. The ROM of
//! the Macintosh 128K and 512K reads MFS only, and 400K disks only.
//!
//! A hard disk gets the layout `mac_core::hda` makes for the emulator: the
//! driver descriptor map, a partition map (the map, the driver, the
//! volume) and the driver. The driver is Apple's code, not something this
//! program writes: it is taken from a driver file or from any partitioned
//! image that has one ([`driver_from_file`]). Without one the map holds
//! only itself and the volume: the disk manager reads it, but a 68k Mac
//! neither boots from nor mounts it until a driver is installed.
//!
//! The file is written as `<file>.tmp`, read back, then renamed, so a
//! failed creation leaves nothing behind.

use std::fs;
use std::path::Path;

use crate::document::{dc42_checksum, Document};
use crate::model::{Error, VolumeModel};

/// What kind of disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 400K single-sided floppy in MFS, for the Macintosh 128K and 512K.
    Floppy400,
    /// The same size in HFS, for the Plus and later.
    Floppy400Hfs,
    /// 800K double-sided floppy.
    Floppy800,
    /// 1.44 MB high-density floppy.
    Floppy1440,
    /// A partitioned hard disk whose volume has this many megabytes.
    HardDisk(u32),
}

impl Kind {
    /// The floppies, then the usual hard disk sizes (400K in MFS).
    pub const PRESETS: [Kind; 10] = [
        Kind::Floppy400,
        Kind::Floppy800,
        Kind::Floppy1440,
        Kind::HardDisk(20),
        Kind::HardDisk(40),
        Kind::HardDisk(80),
        Kind::HardDisk(250),
        Kind::HardDisk(500),
        Kind::HardDisk(1024),
        Kind::HardDisk(2000),
    ];

    pub fn is_floppy(self) -> bool {
        !matches!(self, Kind::HardDisk(_))
    }

    /// The volume's size in bytes.
    pub fn volume_bytes(self) -> u64 {
        match self {
            Kind::Floppy400 | Kind::Floppy400Hfs => 400 * 1024,
            Kind::Floppy800 => 800 * 1024,
            Kind::Floppy1440 => 1440 * 1024,
            Kind::HardDisk(mb) => u64::from(mb) << 20,
        }
    }

    pub fn label(self) -> String {
        match self {
            Kind::Floppy400 => "400K floppy (single-sided)".into(),
            Kind::Floppy400Hfs => "400K HFS floppy (single-sided)".into(),
            Kind::Floppy800 => "800K floppy (double-sided)".into(),
            Kind::Floppy1440 => "1.44 MB floppy (high density)".into(),
            Kind::HardDisk(mb) if mb >= 1024 && mb % 1024 == 0 => {
                format!("{} GB hard disk", mb / 1024)
            }
            Kind::HardDisk(mb) => format!("{mb} MB hard disk"),
        }
    }

    /// Which Macs the disk is for, and which it is not.
    pub fn suits(self) -> &'static str {
        match self {
            Kind::Floppy400 => {
                "For the Macintosh 128K and 512K. It has no folders. Later Macs read it too, \
                 up to System 7."
            }
            Kind::Floppy400Hfs | Kind::Floppy800 => {
                "For the Macintosh Plus and later. Not for the 128K or 512K: they need 400K MFS."
            }
            Kind::Floppy1440 => {
                "For the Macintosh Classic, SE FDHD and later. Not for the 128K or 512K \
                 (they need 400K MFS), nor the Plus or SE (800K)."
            }
            Kind::HardDisk(_) => {
                "For the Macintosh Plus and later. Not for the 128K or 512K, which have no \
                 hard disk port: they need a 400K MFS floppy."
            }
        }
    }

    /// Disk Copy 4.2's `diskFormat` and `formatByte`.
    fn dc42_format(self) -> (u8, u8) {
        match self {
            Kind::Floppy400 | Kind::Floppy400Hfs => (0, 0x12),
            Kind::Floppy800 => (1, 0x22),
            _ => (3, 0x22),
        }
    }
}

/// The smallest and largest hard disk volumes, in MB (HFS addresses at
/// most 65,535 allocation blocks; past 2 GB the blocks pass 32 KB, which
/// classic Mac OS before 7.5 can't use).
pub const MIN_MB: u32 = 1;
pub const MAX_MB: u32 = 2000;

/// How a floppy's sectors are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloppyFormat {
    /// The sectors alone (`.dsk`).
    Raw,
    /// Disk Copy 4.2 (`.image`): an 84-byte header with the name and a
    /// checksum.
    DiskCopy42,
}

/// A new image.
#[derive(Clone, Debug)]
pub struct Spec {
    /// The volume's name (and the hard disk partition's).
    pub name: String,
    pub kind: Kind,
    /// For floppies.
    pub floppy: FloppyFormat,
    /// For hard disks: the driver's code, if there is one.
    pub driver: Option<Vec<u8>>,
}

impl Spec {
    /// The usual file extension.
    pub fn extension(&self) -> &'static str {
        match (self.kind.is_floppy(), self.floppy) {
            (true, FloppyFormat::Raw) => "dsk",
            (true, FloppyFormat::DiskCopy42) => "image",
            (false, _) => "hda",
        }
    }

    /// Check the name and size before asking where to save.
    pub fn check(&self) -> Result<(), Error> {
        crate::model::mac_name(&self.name, 27)?;
        if let Kind::HardDisk(mb) = self.kind {
            if !(MIN_MB..=MAX_MB).contains(&mb) {
                return Err(Error::Io(format!(
                    "a hard disk volume is {MIN_MB} to {MAX_MB} MB"
                )));
            }
        }
        Ok(())
    }
}

/// The driver to put on a new hard disk, from `path`: a partitioned image
/// (its `Apple_Driver*` partition, as long as its entry's boot size says,
/// or as the descriptor map's first driver), or a file holding a driver's
/// code alone (at most 256 KB).
pub fn driver_from_file(path: &Path) -> Result<Vec<u8>, Error> {
    let disk = mac_core::hfs_read::open_file(path)?;
    let parts = mac_core::partition::list(&*disk);
    if !parts.is_empty() {
        let p = parts
            .iter()
            .find(|p| p.kind.starts_with("Apple_Driver"))
            .ok_or_else(|| Error::Io("that disk has no driver partition".into()))?;
        // The entry's pmBootSize (bytes) when it is set.
        let entry = disk
            .read(p.index as u64 * 512, 512)
            .ok_or_else(|| Error::Io("the partition map is cut short".into()))?;
        let boot = u64::from(u32::from_be_bytes([
            entry[96], entry[97], entry[98], entry[99],
        ]));
        let len = if boot > 0 && boot <= p.len {
            boot
        } else {
            p.len
        };
        return disk
            .read(p.start, len as usize)
            .ok_or_else(|| Error::Io("the driver partition is cut short".into()));
    }
    let data = fs::read(path)?;
    if data.is_empty() || data.len() > 256 * 1024 {
        return Err(Error::Io(
            "not a driver (a driver file is under 256 KB) nor a partitioned disk".into(),
        ));
    }
    Ok(data)
}

/// Where Apple's SCSI driver usually is (the emulator's
/// `disks/apple_scsi_driver.bin`), looked for beside `dirs`.
pub fn find_driver(dirs: &[&Path]) -> Option<std::path::PathBuf> {
    dirs.iter()
        .flat_map(|d| {
            d.ancestors()
                .map(|a| a.join("disks").join("apple_scsi_driver.bin"))
        })
        .find(|p| p.is_file())
}

/// A partition name from a volume name: ASCII, at most 31 characters.
fn partition_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .take(31)
        .collect()
}

/// Create the image at `path` (which must not exist) and return it opened.
pub fn create(path: &Path, spec: &Spec, now_unix: u64) -> Result<Document, Error> {
    spec.check()?;
    if path.exists() {
        return Err(Error::Exists(path.display().to_string()));
    }
    let size = spec.kind.volume_bytes();
    let model = if spec.kind == Kind::Floppy400 {
        VolumeModel::blank_mfs(&spec.name)?
    } else {
        VolumeModel::blank(&spec.name, size)?
    };
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    // A copy left by a creation that was cut short.
    let _ = fs::remove_file(&tmp);
    let result = write(&tmp, spec, &model, now_unix).and_then(|()| {
        // Read it back before it takes the name.
        let doc = Document::open(&tmp, None)?;
        if doc.model.name() != model.name() || doc.model.counts() != (0, 0) {
            return Err(Error::Verify("the new volume did not read back".into()));
        }
        Ok(())
    });
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path)?;
    Document::open(path, None)
}

fn write(tmp: &Path, spec: &Spec, model: &VolumeModel, now_unix: u64) -> Result<(), Error> {
    use std::io::{Seek, SeekFrom, Write};
    let size = model.info.len;
    let empty: Vec<u8> = Vec::new();
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(tmp)?;
    let base = if spec.kind.is_floppy() {
        if spec.floppy == FloppyFormat::DiskCopy42 {
            84
        } else {
            0
        }
    } else {
        let blocks = size.div_ceil(512) as u32;
        let head = mac_core::hda::hda_head_for(
            spec.driver.as_deref(),
            blocks,
            &partition_name(&spec.name),
        );
        file.write_all(&head)?;
        head.len() as u64
    };
    file.set_len(base + size)?;
    let mut sink = Sink { file, base };
    model.write(size, now_unix, &empty, &mut sink)?;
    let mut file = sink.file;
    if base == 84 {
        // The Disk Copy 4.2 header: the name, the data's length and
        // checksum, no tags, the format, and the private word $0100.
        file.seek(SeekFrom::Start(84))?;
        let mut data = vec![0u8; size as usize];
        std::io::Read::read_exact(&mut file, &mut data)?;
        let mut h = [0u8; 84];
        let raw = crate::model::mac_name(&spec.name, 63)?;
        h[0] = raw.len() as u8;
        h[1..1 + raw.len()].copy_from_slice(&raw);
        h[64..68].copy_from_slice(&(size as u32).to_be_bytes());
        h[72..76].copy_from_slice(&dc42_checksum(&data).to_be_bytes());
        let (format, byte) = spec.kind.dc42_format();
        h[80] = format;
        h[81] = byte;
        h[82..84].copy_from_slice(&[1, 0]);
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&h)?;
    }
    file.sync_all()?;
    Ok(())
}

struct Sink {
    file: fs::File,
    base: u64,
}

impl mac_core::hfs_build::Sink for Sink {
    fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        self.file.seek(SeekFrom::Start(self.base + off))?;
        self.file.write_all(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NewFile;

    fn temp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mf-blank-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn floppies_are_made_raw_and_as_disk_copy() {
        let dir = temp("floppy");
        for kind in [
            Kind::Floppy400,
            Kind::Floppy400Hfs,
            Kind::Floppy800,
            Kind::Floppy1440,
        ] {
            for floppy in [FloppyFormat::Raw, FloppyFormat::DiskCopy42] {
                let spec = Spec {
                    name: "Blank Disk".into(),
                    kind,
                    floppy,
                    driver: None,
                };
                let path = dir.join(format!("{kind:?}.{}", spec.extension()));
                let mut doc = create(&path, &spec, 1_700_000_000).unwrap();
                let len = fs::metadata(&path).unwrap().len();
                let dc = floppy == FloppyFormat::DiskCopy42;
                assert_eq!(len, kind.volume_bytes() + if dc { 84 } else { 0 });
                assert_eq!(doc.model.name(), "Blank Disk");
                assert!(doc.read_only.is_none());
                if dc {
                    let b = fs::read(&path).unwrap();
                    assert_eq!(&b[1..11], b"Blank Disk");
                    assert_eq!(b[80], kind.dc42_format().0);
                    let sum = u32::from_be_bytes(b[72..76].try_into().unwrap());
                    assert_eq!(sum, dc42_checksum(&b[84..]));
                    assert_eq!(doc.container, crate::Container::DiskCopy42);
                }
                // Files go in, and are there when it is opened again.
                doc.model
                    .add_file(
                        2,
                        NewFile {
                            name: "Hello".into(),
                            file_type: *b"TEXT",
                            creator: *b"ttxt",
                            data: b"hi".to_vec(),
                            ..NewFile::default()
                        },
                        0,
                    )
                    .unwrap();
                doc.save(1_700_000_100).unwrap();
                let again = Document::open(&path, None).unwrap();
                assert!(again.model.find(2, "Hello").is_some());
                if dc {
                    let b = fs::read(&path).unwrap();
                    let sum = u32::from_be_bytes(b[72..76].try_into().unwrap());
                    assert_eq!(sum, dc42_checksum(&b[84..]), "checksum kept right");
                }
            }
        }
        // It never writes over a file.
        let spec = Spec {
            name: "X".into(),
            kind: Kind::Floppy800,
            floppy: FloppyFormat::Raw,
            driver: None,
        };
        assert!(matches!(
            create(&dir.join("Floppy800.dsk"), &spec, 0),
            Err(Error::Exists(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hard_disks_are_partitioned_with_or_without_a_driver() {
        let dir = temp("hd");
        let driver: Vec<u8> = (0..9000u32).map(|i| (i * 7) as u8).collect();
        let with = Spec {
            name: "Work Disk".into(),
            kind: Kind::HardDisk(20),
            floppy: FloppyFormat::Raw,
            driver: Some(driver.clone()),
        };
        let path = dir.join("work.hda");
        let mut doc = create(&path, &with, 1_700_000_000).unwrap();
        let parts = crate::partitions(&path).unwrap();
        let kinds: Vec<&str> = parts.iter().map(|p| p.kind.as_str()).collect();
        assert_eq!(kinds, ["Apple_partition_map", "Apple_Driver", "Apple_HFS"]);
        assert_eq!(parts[2].name, "Work Disk");
        assert_eq!(parts[2].len, 20 << 20);
        assert_eq!(doc.partition.as_ref().map(|p| p.index), Some(3));
        // The descriptor map lists the driver; the driver reads back out.
        let b = fs::read(&path).unwrap();
        assert_eq!(&b[0..2], b"ER");
        assert_eq!(u16::from_be_bytes([b[16], b[17]]), 1);
        assert_eq!(driver_from_file(&path).unwrap(), driver);
        // Files go in.
        doc.model
            .add_file(
                2,
                NewFile {
                    name: "Notes".into(),
                    file_type: *b"TEXT",
                    data: vec![b'x'; 100_000],
                    ..NewFile::default()
                },
                0,
            )
            .unwrap();
        doc.save(1_700_000_100).unwrap();
        let again = Document::open(&path, None).unwrap();
        assert_eq!(again.model.counts(), (1, 0));
        assert_eq!(driver_from_file(&path).unwrap(), driver, "kept on saving");
        // Without a driver: the map and the volume only.
        let without = Spec {
            driver: None,
            kind: Kind::HardDisk(40),
            ..with.clone()
        };
        let path = dir.join("bare.img");
        create(&path, &without, 0).unwrap();
        let kinds: Vec<String> = crate::partitions(&path)
            .unwrap()
            .into_iter()
            .map(|p| p.kind)
            .collect();
        assert_eq!(kinds, ["Apple_partition_map", "Apple_HFS"]);
        assert!(driver_from_file(&path).is_err());
        // A driver file alone.
        let drv = dir.join("driver.bin");
        fs::write(&drv, &driver).unwrap();
        assert_eq!(driver_from_file(&drv).unwrap(), driver);
        // Sizes out of range are refused before anything is written.
        let huge = Spec {
            kind: Kind::HardDisk(MAX_MB + 1),
            ..without.clone()
        };
        assert!(create(&dir.join("huge.hda"), &huge, 0).is_err());
        assert!(!dir.join("huge.hda").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// The big presets are written quickly (only the volume's metadata is
    /// written; the rest of the file is set by its length).
    #[test]
    fn a_one_gigabyte_disk_is_made() {
        let dir = temp("gb");
        let spec = Spec {
            name: "Big".into(),
            kind: Kind::HardDisk(1024),
            floppy: FloppyFormat::Raw,
            driver: None,
        };
        let path = dir.join("big.hda");
        let doc = create(&path, &spec, 0).unwrap();
        assert!(doc.model.info.free_blocks * doc.model.info.block_size > 1000 << 20);
        drop(doc);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A 400K floppy is MFS unless HFS is asked for; files go in, come out
    /// and are saved, and folders are refused.
    #[test]
    fn a_400k_mfs_floppy_is_edited_and_saved() {
        use mac_core::hfs_read::Format;
        let dir = temp("mfs");
        let spec = |kind| Spec {
            name: "Old Mac".into(),
            kind,
            floppy: FloppyFormat::Raw,
            driver: None,
        };
        let hfs = create(&dir.join("h.dsk"), &spec(Kind::Floppy400Hfs), 1).unwrap();
        assert_eq!(hfs.model.format, Format::Hfs);
        let mut doc = create(&dir.join("m.dsk"), &spec(Kind::Floppy400), 1).unwrap();
        assert_eq!(doc.model.format, Format::Mfs);
        let file = |name: &str, len: usize| NewFile {
            name: name.into(),
            file_type: *b"TEXT",
            creator: *b"ttxt",
            data: vec![name.as_bytes()[0]; len],
            rsrc: vec![7; len / 2],
            ..NewFile::default()
        };
        for (n, len) in [("Alpha", 3000), ("Beta", 1), ("Gamma", 9000)] {
            doc.model.add_file(2, file(n, len), 5).unwrap();
        }
        assert_eq!(doc.model.make_folder(2, "F", 5), Err(Error::NoFolders));
        assert_eq!(doc.model.add_folder(2, b"F", 5), Err(Error::NoFolders));
        let mut other = VolumeModel::blank("Src", 800 * 1024).unwrap();
        let folder = other.make_folder(2, "Folder", 5).unwrap();
        assert_eq!(
            doc.model.copy_from(&other, &[folder], 2, 5, &|f| f.clone()),
            Err(Error::NoFolders)
        );
        doc.save(2).unwrap();
        // Without the first file the others get other IDs when read back.
        let first = doc.model.find(2, "Alpha").unwrap().cnid;
        doc.model.delete(first, 6).unwrap();
        doc.save(3).unwrap();
        doc.model.set_volume_name("New Name").unwrap();
        doc.save(4).unwrap();
        let doc = Document::open(&doc.path, None).unwrap();
        assert_eq!(
            (doc.model.name(), doc.model.counts()),
            ("New Name".into(), (2, 0))
        );
        let disk = mac_core::hfs_read::open_file(&doc.path).unwrap();
        let g = doc.model.find(2, "Gamma").unwrap().cnid;
        let f = doc.model.mac_file(g, &*disk).unwrap();
        assert_eq!((f.data, f.rsrc), (vec![b'G'; 9000], vec![7; 4500]));
        // Too much for the disk: refused, and the file stays as it was.
        let mut doc = doc;
        doc.model.add_file(2, file("Big", 390 * 1024), 7).unwrap();
        assert!(doc.save(5).is_err());
        assert_eq!(
            Document::open(&doc.path, None).unwrap().model.counts(),
            (2, 0)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
