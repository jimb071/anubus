//! An image file opened on one of its volumes, and saving it safely.
//!
//! [`Document::save`] never writes into the image itself:
//!
//! 1. The file must be as it was when opened (same length and modification
//!    time), else [`Error::ChangedOnDisk`]: another program (the emulator)
//!    has it.
//! 2. The image is copied to `<file>.tmp`, so the partition map, drivers and
//!    other partitions stay as they are, and the volume is written again
//!    into the copy, forks streamed from the original. A Disk Copy 4.2
//!    image gets its data checksum recomputed; a sparse image is written
//!    through its chunk table.
//! 3. The copy is read back: the same folders and files, names, types and
//!    fork lengths as the model, or [`Error::Verify`] and the copy is
//!    deleted.
//! 4. The original becomes `<file>.bak` (replacing an older one) and the
//!    copy takes its name, by renaming. If that second rename fails the
//!    backup is put back.
//!
//! The model is then read again from the saved file.

use std::fs;
use std::path::{Path, PathBuf};

use mac_core::hfs_build::Sink;
use mac_core::hfs_read::{open_file, Volume};
use mac_core::partition::Partition;

use crate::model::{Error, FileStamp, VolumeModel};

/// How the image file stores its sectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Raw,
    /// Disk Copy 4.2: an 84-byte header with a checksum of the data.
    DiskCopy42,
    /// `MCSPARSE` chunks (`mac_core::sparse`).
    Sparse,
    /// Wrapped in MacBinary, BinHex or with an AppleDouble file, perhaps a
    /// Disk Copy 6 (NDIF) image (`mac_core::ndif`): decoded in memory and
    /// read-only.
    Wrapped,
}

type Stamp = FileStamp;

fn stamp(path: &Path) -> Result<Stamp, Error> {
    Ok(FileStamp::of(path)?)
}

/// How the image file at `path` stores its sectors (read from its first
/// bytes; a Disk Copy 6 image is recognised by its resource fork or header).
pub fn container_of(path: &Path) -> Result<Container, Error> {
    container(path)
}

fn container(path: &Path) -> Result<Container, Error> {
    use std::io::Read;
    if mac_core::ndif::open_wrapped(path).is_some() {
        return Ok(Container::Wrapped);
    }
    let mut head = [0u8; 84];
    let mut f = fs::File::open(path)?;
    let n = f.read(&mut head)?;
    let len = fs::metadata(path)?.len();
    if n >= 8 && &head[0..8] == b"MCSPARSE" {
        return Ok(Container::Sparse);
    }
    let data = u64::from(u32::from_be_bytes([head[64], head[65], head[66], head[67]]));
    if n == 84 && head[0x52..0x54] == [1, 0] && head[0] < 64 && data > 0 && data + 84 <= len {
        return Ok(Container::DiskCopy42);
    }
    Ok(Container::Raw)
}

/// The Disk Copy 4.2 checksum: each big-endian 16-bit word added, then the
/// sum rotated right by one.
pub fn dc42_checksum(data: &[u8]) -> u32 {
    data.chunks(2).fold(0u32, |sum, w| {
        let word = u32::from(u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0)]));
        sum.wrapping_add(word).rotate_right(1)
    })
}

/// CD images are opened read-only.
fn is_cd(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["iso", "toast", "cdr"].contains(&e.to_ascii_lowercase().as_str()))
}

/// The volumes of an image file: its partitions, and a CD's ISO 9660
/// volume (`mac_core::partition::volumes`); empty for a bare volume.
pub fn partitions(path: &Path) -> Result<Vec<Partition>, Error> {
    let disk = open_file(path)?;
    Ok(mac_core::partition::volumes(&*disk))
}

/// `name.ext` -> `name.ext.<suffix>`.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".");
    s.push(suffix);
    PathBuf::from(s)
}

/// What [`Document::verify`] compares: ID, parent, name, folder, Finder
/// info and both fork lengths.
type Checked = (u32, u32, Vec<u8>, bool, [u8; 16], u64, u64);

/// An image file and the volume opened on it.
pub struct Document {
    pub path: PathBuf,
    pub container: Container,
    /// The partition the volume is on, `None` for a bare volume.
    pub partition: Option<Partition>,
    pub model: VolumeModel,
    /// Why the volume can't be saved, if it can't.
    pub read_only: Option<String>,
    stamp: Stamp,
}

/// What [`Document::save`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub files: usize,
    pub folders: usize,
    pub free_bytes: u64,
    pub backup: PathBuf,
}

impl Document {
    /// Open the volume on partition `index` (1-based, from [`partitions`]),
    /// or the first volume partition (or the whole image) when `None`.
    pub fn open(path: &Path, index: Option<usize>) -> Result<Document, Error> {
        let stamp = stamp(path)?;
        let container = container(path)?;
        let disk = open_file(path)?;
        let parts = mac_core::partition::volumes(&*disk);
        let partition = match index {
            Some(i) => Some(
                parts
                    .iter()
                    .find(|p| p.index == i)
                    .cloned()
                    .ok_or_else(|| Error::Io(format!("no partition {i}")))?,
            ),
            None => parts.iter().find(|p| p.is_volume()).cloned(),
        };
        let (start, len) = partition
            .as_ref()
            .map_or((0, disk.size()), |p| (p.start, p.len));
        let vol = if partition.as_ref().is_some_and(Partition::is_iso) {
            Volume::open_iso_at(&*disk, start, len)
        } else {
            Volume::open_at(&*disk, start, len)
        }
        .map_err(Error::Io)?;
        let model = VolumeModel::from_volume(&vol)?;
        let read_only = if container == Container::Wrapped {
            let how = mac_core::ndif::open_wrapped(path)
                .and_then(Result::ok)
                .map_or("a wrapped disk image".to_string(), |(_, u)| u.describe());
            Some(format!("{how}: read-only"))
        } else if is_cd(path) {
            Some("CD images are opened read-only".to_string())
        } else {
            model.writable().err().map(|e| e.to_string())
        };
        Ok(Document {
            path: path.to_path_buf(),
            container,
            partition,
            model,
            read_only,
            stamp,
        })
    }

    /// Has another program changed the file since it was opened or saved?
    pub fn changed_on_disk(&self) -> bool {
        stamp(&self.path) != Ok(self.stamp)
    }

    /// The file as it was when opened or last saved (for forks copied from
    /// this image into another volume).
    pub fn stamp(&self) -> FileStamp {
        self.stamp
    }

    /// The backup [`Document::save`] keeps: `<file>.bak`.
    pub fn backup_path(&self) -> PathBuf {
        sibling(&self.path, "bak")
    }

    /// Write the volume back (see the module documentation).
    pub fn save(&mut self, now_unix: u64) -> Result<Saved, Error> {
        if let Some(why) = &self.read_only {
            return Err(Error::ReadOnly(why.clone()));
        }
        if self.changed_on_disk() {
            return Err(Error::ChangedOnDisk);
        }
        let tmp = sibling(&self.path, "tmp");
        let result = self.write_copy(&tmp, now_unix);
        if let Err(e) = result {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        let bak = self.backup_path();
        let _ = fs::remove_file(&bak);
        fs::rename(&self.path, &bak)?;
        if let Err(e) = fs::rename(&tmp, &self.path) {
            let _ = fs::rename(&bak, &self.path);
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        // Read the saved volume again: the forks are somewhere else now.
        let index = self.partition.as_ref().map(|p| p.index);
        let fresh = Document::open(&self.path, index)?;
        *self = fresh;
        let (files, folders) = self.model.counts();
        Ok(Saved {
            files,
            folders,
            free_bytes: self.model.info.free_blocks * self.model.info.block_size,
            backup: bak,
        })
    }

    fn write_copy(&self, tmp: &Path, now_unix: u64) -> Result<(), Error> {
        fs::copy(&self.path, tmp)?;
        let (start, len) = (self.model.info.start, self.model.info.len);
        {
            let source = open_file(&self.path)?;
            match self.container {
                Container::Wrapped => {
                    return Err(Error::ReadOnly("wrapped images are read-only".into()))
                }
                Container::Sparse => {
                    let mut img = mac_core::sparse::SparseImage::open(tmp)?;
                    let mut sink = SparseSink {
                        img: &mut img,
                        base: start,
                    };
                    self.model.write(len, now_unix, &*source, &mut sink)?;
                    img.flush()?;
                }
                Container::Raw | Container::DiskCopy42 => {
                    let base = start
                        + if self.container == Container::DiskCopy42 {
                            84
                        } else {
                            0
                        };
                    let file = fs::OpenOptions::new().write(true).open(tmp)?;
                    let mut sink = FileSink { file, base };
                    self.model.write(len, now_unix, &*source, &mut sink)?;
                    sink.file.sync_all()?;
                }
            }
        }
        if self.container == Container::DiskCopy42 {
            fix_dc42_checksum(tmp)?;
        }
        self.verify(tmp)
    }

    /// The written copy holds what the model holds.
    fn verify(&self, tmp: &Path) -> Result<(), Error> {
        let disk = open_file(tmp)?;
        let vol = Volume::open_at(&*disk, self.model.info.start, self.model.info.len)
            .map_err(Error::Verify)?;
        let mut got: Vec<Checked> = vol
            .entries()
            .iter()
            .map(|e| {
                (
                    e.id,
                    e.parent,
                    e.raw_name.clone(),
                    e.dir,
                    e.finder_info,
                    e.data_len,
                    e.rsrc_len,
                )
            })
            .collect();
        let mut want: Vec<Checked> = self
            .model
            .nodes()
            .map(|n| {
                (
                    n.cnid,
                    n.parent,
                    n.name.clone(),
                    n.dir,
                    n.finder_info,
                    n.data.len(),
                    n.rsrc.len(),
                )
            })
            .collect();
        got.sort_by_key(|g| g.0);
        want.sort_by_key(|w| w.0);
        if vol.format == mac_core::hfs_read::Format::Mfs {
            // MFS files have no lasting IDs: the reader numbers them from
            // 16 in the directory's order, which is the model's.
            for (id, w) in (16..).zip(want.iter_mut().filter(|w| !w.3)) {
                w.0 = id;
            }
        }
        if got.len() != want.len() {
            return Err(Error::Verify(format!(
                "{} items written, {} read back",
                want.len(),
                got.len()
            )));
        }
        if let Some((w, g)) = want.iter().zip(&got).find(|(w, g)| w != g) {
            return Err(Error::Verify(format!(
                "\"{}\" (ID {}) did not read back the same (got \"{}\", ID {})",
                mac_core::hfs_read::mac_roman(&w.2),
                w.0,
                mac_core::hfs_read::mac_roman(&g.2),
                g.0
            )));
        }
        Ok(())
    }
}

fn fix_dc42_checksum(path: &Path) -> Result<(), Error> {
    use std::io::{Seek, SeekFrom, Write};
    let bytes = fs::read(path)?;
    let data_len = u32::from_be_bytes(bytes[64..68].try_into().unwrap_or([0; 4])) as usize;
    let sum = dc42_checksum(
        bytes
            .get(84..84 + data_len)
            .ok_or(Error::Verify("short Disk Copy image".into()))?,
    );
    let mut f = fs::OpenOptions::new().write(true).open(path)?;
    f.seek(SeekFrom::Start(72))?;
    f.write_all(&sum.to_be_bytes())?;
    f.sync_all()?;
    Ok(())
}

struct FileSink {
    file: fs::File,
    base: u64,
}

impl Sink for FileSink {
    fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        self.file.seek(SeekFrom::Start(self.base + off))?;
        self.file.write_all(data)
    }
}

struct SparseSink<'a> {
    img: &'a mut mac_core::sparse::SparseImage,
    base: u64,
}

impl Sink for SparseSink<'_> {
    fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
        self.img.write_at(self.base + off, data)
    }
}

/// Make a new image file holding `model` (a blank or built-up volume): a
/// bare HFS volume of `model.info.len` bytes, written safely the same way.
pub fn create(path: &Path, model: &VolumeModel, now_unix: u64) -> Result<(), Error> {
    let tmp = sibling(path, "tmp");
    let empty: Vec<u8> = Vec::new();
    let result = (|| -> Result<(), Error> {
        let file = fs::File::create(&tmp)?;
        file.set_len(model.info.len)?;
        let mut sink = FileSink { file, base: 0 };
        model.write(model.info.len, now_unix, &empty, &mut sink)?;
        sink.file.sync_all()?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}
