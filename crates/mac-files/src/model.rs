//! A volume as an editable set of folders and files.
//!
//! [`VolumeModel::from_volume`] takes everything [`mac_core::hfs_read`]
//! reads: file and folder IDs, Mac Roman names, Finder info and extended
//! Finder info (type, creator, flags, icon positions, windows), catalog
//! flags, dates, and the volume's own fields and boot blocks. A file's forks
//! stay where they are in the image ([`Fork::Image`]) until the volume is
//! written, so opening a 2 GB disk reads its catalog, not its contents.
//! Edits change the model only; [`VolumeModel::write`] lays the whole volume
//! out again through [`mac_core::hfs_build`], streaming the forks from the
//! original image. Only HFS volumes and 400K MFS floppies can be written: HFS Plus is
//! read-only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use mac_core::hfs_build::{self, compare_names, BuildError, Built, DirSpec, FileSpec, VolumeSpec};
use mac_core::hfs_read::{Disk, Format, Volume, VolumeInfo};
use mac_core::mfs_build;

/// What a file looked like (length, modification time), to notice
/// another program's changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

impl FileStamp {
    pub fn of(path: &Path) -> std::io::Result<FileStamp> {
        let m = std::fs::metadata(path)?;
        Ok(FileStamp {
            len: m.len(),
            modified: m.modified().ok(),
        })
    }
}

/// Where a fork's bytes are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fork {
    /// (byte offset, length) runs in the image the model was read from.
    Image {
        ranges: Vec<(u64, u64)>,
        len: u64,
    },
    /// Runs in another image file (a file copied from another volume),
    /// read when the volume is written; refused if that file has changed
    /// since (it was saved and its forks moved).
    File {
        path: Arc<PathBuf>,
        stamp: FileStamp,
        ranges: Vec<(u64, u64)>,
        len: u64,
    },
    Bytes(Arc<Vec<u8>>),
}

impl Default for Fork {
    fn default() -> Fork {
        Fork::Bytes(Arc::new(Vec::new()))
    }
}

impl Fork {
    pub fn len(&self) -> u64 {
        match self {
            Fork::Image { len, .. } | Fork::File { len, .. } => *len,
            Fork::Bytes(b) => b.len() as u64,
        }
    }

    /// The same fork as seen from another volume: runs in `path` (the image
    /// this one was read from, as it was at `stamp`).
    pub fn elsewhere(&self, path: &Path, stamp: FileStamp) -> Fork {
        match self {
            Fork::Image { ranges, len } => Fork::File {
                path: Arc::new(path.to_path_buf()),
                stamp,
                ranges: ranges.clone(),
                len: *len,
            },
            other => other.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The fork's bytes, in chunks of at most 1 MB, from `source` (the
    /// image the model was read from) or memory.
    pub fn stream(
        &self,
        source: &dyn Disk,
        out: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        fn runs(
            disk: &dyn Disk,
            ranges: &[(u64, u64)],
            out: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
        ) -> std::io::Result<()> {
            const CHUNK: u64 = 1 << 20;
            for &(at, n) in ranges {
                let mut done = 0;
                while done < n {
                    let len = (n - done).min(CHUNK) as usize;
                    let bytes = disk.read(at + done, len).ok_or_else(|| {
                        std::io::Error::other("the image is shorter than its catalog says")
                    })?;
                    out(&bytes)?;
                    done += len as u64;
                }
            }
            Ok(())
        }
        match self {
            Fork::Bytes(b) => out(b),
            Fork::Image { ranges, .. } => runs(source, ranges, out),
            Fork::File {
                path,
                stamp,
                ranges,
                ..
            } => {
                if FileStamp::of(path)? != *stamp {
                    return Err(std::io::Error::other(format!(
                        "{} changed since files were copied from it: copy them again",
                        path.display()
                    )));
                }
                let disk = mac_core::hfs_read::open_file(path)?;
                runs(&*disk, ranges, out)
            }
        }
    }

    /// The whole fork in memory.
    pub fn read(&self, source: &dyn Disk) -> std::io::Result<Vec<u8>> {
        let mut v = Vec::with_capacity(self.len() as usize);
        self.stream(source, &mut |c| {
            v.extend_from_slice(c);
            Ok(())
        })?;
        Ok(v)
    }
}

/// A folder or file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub cnid: u32,
    pub parent: u32,
    /// Mac Roman.
    pub name: Vec<u8>,
    pub dir: bool,
    /// HFS `filFlags` / `dirFlags`.
    pub cat_flags: u16,
    /// `FInfo` / `DInfo` and `FXInfo` / `DXInfo`.
    pub finder_info: [u8; 16],
    pub ext_info: [u8; 16],
    pub created: u32,
    pub modified: u32,
    pub backup: u32,
    pub data: Fork,
    pub rsrc: Fork,
}

impl Node {
    pub fn name(&self) -> String {
        mac_core::hfs_read::mac_roman(&self.name)
    }

    pub fn file_type(&self) -> [u8; 4] {
        self.finder_info[0..4].try_into().unwrap_or([0; 4])
    }

    pub fn creator(&self) -> [u8; 4] {
        self.finder_info[4..8].try_into().unwrap_or([0; 4])
    }

    /// Finder flags (in `FInfo` for files and `DInfo` for folders).
    pub fn finder_flags(&self) -> u16 {
        u16::from_be_bytes([self.finder_info[8], self.finder_info[9]])
    }
}

/// What can go wrong editing or writing a volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The volume can't be changed (HFS Plus, a CD image).
    ReadOnly(String),
    /// An MFS disk has no folders.
    NoFolders,
    BadName(String),
    /// An item of that name is already in the folder.
    Exists(String),
    NotFound(u32),
    NotAFolder(u32),
    /// A folder can't go inside itself.
    Loop,
    /// The root folder can't be deleted, renamed or moved here (the
    /// volume's name is changed with [`VolumeModel::set_volume_name`]).
    Root,
    Build(BuildError),
    Io(String),
    /// The image file changed on disk since it was opened.
    ChangedOnDisk,
    /// The written volume did not read back as the model.
    Verify(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::ReadOnly(why) => write!(f, "the volume is read-only: {why}"),
            Error::NoFolders => write!(
                f,
                "a 400K MFS disk (for the Macintosh 128K and 512K) has no folders: copy the files themselves"
            ),
            Error::BadName(n) => write!(
                f,
                "\"{n}\" can't be a Mac name (1 to 31 Mac Roman characters, no colon)"
            ),
            Error::Exists(n) => write!(f, "an item named \"{n}\" is already there"),
            Error::NotFound(id) => write!(f, "no item with ID {id}"),
            Error::NotAFolder(id) => write!(f, "item {id} is not a folder"),
            Error::Loop => write!(f, "a folder can't go inside itself"),
            Error::Root => write!(f, "that can't be done to the volume's root folder"),
            Error::Build(e) => write!(f, "{e}"),
            Error::Io(e) => write!(f, "{e}"),
            Error::ChangedOnDisk => write!(
                f,
                "the image file was changed by another program since it was opened"
            ),
            Error::Verify(e) => write!(f, "the written volume didn't check out: {e}"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e.to_string())
    }
}

impl From<BuildError> for Error {
    fn from(e: BuildError) -> Error {
        Error::Build(e)
    }
}

/// A Mac name from Unicode: Mac Roman, 1 to `max` bytes, no colon.
pub fn mac_name(name: &str, max: usize) -> Result<Vec<u8>, Error> {
    mac_core::hfs_read::to_mac_roman(name)
        .filter(|n| hfs_build::valid_name(n, max))
        .ok_or_else(|| Error::BadName(name.to_string()))
}

/// A new file's metadata ([`VolumeModel::add_file`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewFile {
    pub name: String,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    pub finder_flags: u16,
    /// Mac times; 0 for "now" when written.
    pub created: u32,
    pub modified: u32,
    pub data: Vec<u8>,
    pub rsrc: Vec<u8>,
}

/// The folders and files of a volume, editable.
#[derive(Clone, Debug)]
pub struct VolumeModel {
    pub format: Format,
    /// The volume's own fields as read (dates, attributes, boot blocks,
    /// `drFndrInfo`, place and size in the image).
    pub info: VolumeInfo,
    nodes: BTreeMap<u32, Node>,
    next_id: u32,
    /// Changed since it was read or written.
    pub dirty: bool,
}

impl VolumeModel {
    /// Everything the reader found on `vol`.
    pub fn from_volume(vol: &Volume<'_>) -> Result<VolumeModel, Error> {
        let mut nodes = BTreeMap::new();
        for e in vol.entries() {
            let fork = |rsrc: bool| -> Result<Fork, Error> {
                if e.dir {
                    return Ok(Fork::default());
                }
                let len = if rsrc { e.rsrc_len } else { e.data_len };
                let ranges = vol.fork_ranges(e, rsrc).ok_or_else(|| {
                    Error::Io(format!("\"{}\": a fork's blocks can't be found", e.name))
                })?;
                Ok(Fork::Image { ranges, len })
            };
            let node = Node {
                cnid: e.id,
                parent: e.parent,
                name: e.raw_name.clone(),
                dir: e.dir,
                cat_flags: e.cat_flags,
                finder_info: e.finder_info,
                ext_info: e.ext_info,
                created: e.created,
                modified: e.modified,
                backup: e.backup,
                data: fork(false)?,
                rsrc: fork(true)?,
            };
            nodes.insert(e.id, node);
        }
        if !nodes.get(&2).is_some_and(|n| n.dir) {
            return Err(Error::Io("the volume has no root folder".into()));
        }
        let max = nodes.keys().copied().max().unwrap_or(15);
        Ok(VolumeModel {
            format: vol.format,
            next_id: vol.info.next_id.max(max + 1).max(16),
            info: vol.info.clone(),
            nodes,
            dirty: false,
        })
    }

    /// An empty 400K MFS volume named `name`, to be written.
    pub fn blank_mfs(name: &str) -> Result<VolumeModel, Error> {
        let mut m = Self::blank(name, mfs_build::SIZE)?;
        m.format = Format::Mfs;
        Ok(m)
    }

    /// An empty HFS volume named `name`, `size` bytes, to be written.
    pub fn blank(name: &str, size: u64) -> Result<VolumeModel, Error> {
        let raw = mac_name(name, 27)?;
        let mut nodes = BTreeMap::new();
        nodes.insert(
            2,
            Node {
                cnid: 2,
                parent: 1,
                name: raw.clone(),
                dir: true,
                ..Node::default()
            },
        );
        Ok(VolumeModel {
            format: Format::Hfs,
            info: VolumeInfo {
                len: size,
                raw_name: raw,
                ..VolumeInfo::default()
            },
            nodes,
            next_id: 16,
            dirty: true,
        })
    }

    /// Can the volume be changed? Only HFS volumes and 400K MFS floppies
    /// can be written.
    pub fn writable(&self) -> Result<(), Error> {
        match self.format {
            Format::Hfs => Ok(()),
            Format::HfsPlus => Err(Error::ReadOnly("HFS Plus volumes are read-only".into())),
            Format::Mfs if self.info.len == mfs_build::SIZE => Ok(()),
            Format::Mfs => Err(Error::ReadOnly(
                "MFS volumes other than 400K floppies are read-only".into(),
            )),
            Format::Iso9660 => Err(Error::ReadOnly("ISO 9660 volumes are read-only".into())),
        }
    }

    pub fn name(&self) -> String {
        mac_core::hfs_read::mac_roman(&self.info.raw_name)
    }

    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(&id)
    }

    /// Does a fork of this volume still come from the image file `path`
    /// (files copied from it and not yet saved here)? That image must not
    /// be saved before this one.
    pub fn refers_to(&self, path: &Path) -> bool {
        self.nodes.values().any(|n| {
            [&n.data, &n.rsrc]
                .iter()
                .any(|f| matches!(f, Fork::File { path: p, .. } if p.as_path() == path))
        })
    }

    /// Every folder and file, the root folder (2) among them.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.values()
    }

    /// The items in folder `dir`, in the File Manager's name order.
    pub fn children(&self, dir: u32) -> Vec<&Node> {
        let mut v: Vec<&Node> = self
            .nodes
            .values()
            .filter(|n| n.parent == dir && n.cnid != dir)
            .collect();
        v.sort_by(|a, b| compare_names(&a.name, &b.name));
        v
    }

    /// The item named `name` in folder `dir` (as HFS compares names).
    pub fn find(&self, dir: u32, name: &str) -> Option<&Node> {
        let raw = mac_core::hfs_read::to_mac_roman_lossy(name);
        self.nodes
            .values()
            .find(|n| n.parent == dir && n.cnid != 2 && compare_names(&n.name, &raw).is_eq())
    }

    /// The item at a path of names from the root.
    pub fn lookup(&self, path: &[&str]) -> Option<&Node> {
        let mut at = self.node(2)?;
        for name in path {
            at = self.find(at.cnid, name)?;
        }
        Some(at)
    }

    /// Names from the root down to `id` (the root itself not included).
    pub fn path(&self, id: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = id;
        while at != 2 {
            let Some(n) = self.node(at) else {
                break;
            };
            out.push(n.name());
            at = n.parent;
            if out.len() > 1000 {
                break;
            }
        }
        out.reverse();
        out
    }

    /// File and folder counts (the root not counted).
    pub fn counts(&self) -> (usize, usize) {
        let files = self.nodes.values().filter(|n| !n.dir).count();
        (files, self.nodes.len() - files - 1)
    }

    /// Bytes in all forks.
    pub fn payload(&self) -> u64 {
        self.nodes
            .values()
            .map(|n| n.data.len() + n.rsrc.len())
            .sum()
    }

    fn folder(&self, id: u32) -> Result<&Node, Error> {
        let n = self.node(id).ok_or(Error::NotFound(id))?;
        if n.dir {
            Ok(n)
        } else {
            Err(Error::NotAFolder(id))
        }
    }

    /// MFS keeps every file in one list.
    fn takes_folders(&self) -> Result<(), Error> {
        if self.format == Format::Mfs {
            Err(Error::NoFolders)
        } else {
            Ok(())
        }
    }

    /// A file new to an MFS disk is in the disk's own window: `fdFldr` is
    /// the number of a folder the old Finder shows it in, on that disk.
    fn place(&self, n: &mut Node) {
        if self.format == Format::Mfs {
            n.finder_info[14..16].fill(0);
        }
    }

    fn check_free_name(&self, dir: u32, name: &[u8], except: u32) -> Result<(), Error> {
        let taken = self.nodes.values().any(|n| {
            n.parent == dir
                && n.cnid != except
                && n.cnid != 2
                && compare_names(&n.name, name).is_eq()
        });
        if taken {
            Err(Error::Exists(mac_core::hfs_read::mac_roman(name)))
        } else {
            Ok(())
        }
    }

    fn take_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// A new, empty folder in `parent`; returns its ID.
    pub fn make_folder(&mut self, parent: u32, name: &str, now: u32) -> Result<u32, Error> {
        self.writable()?;
        self.takes_folders()?;
        self.folder(parent)?;
        let raw = mac_name(name, 31)?;
        self.check_free_name(parent, &raw, 0)?;
        let id = self.take_id();
        self.nodes.insert(
            id,
            Node {
                cnid: id,
                parent,
                name: raw,
                dir: true,
                created: now,
                modified: now,
                ..Node::default()
            },
        );
        self.touch(parent, now);
        Ok(id)
    }

    /// A new file in `parent`; returns its ID.
    pub fn add_file(&mut self, parent: u32, f: NewFile, now: u32) -> Result<u32, Error> {
        self.writable()?;
        self.folder(parent)?;
        let raw = mac_name(&f.name, 31)?;
        self.check_free_name(parent, &raw, 0)?;
        let id = self.take_id();
        let mut fi = [0u8; 16];
        fi[0..4].copy_from_slice(&f.file_type);
        fi[4..8].copy_from_slice(&f.creator);
        // Without "has been inited": the Finder gives the icon a place.
        fi[8..10].copy_from_slice(&(f.finder_flags & !0x0100).to_be_bytes());
        let created = if f.created == 0 { now } else { f.created };
        self.nodes.insert(
            id,
            Node {
                cnid: id,
                parent,
                name: raw,
                dir: false,
                finder_info: fi,
                created,
                modified: if f.modified == 0 { created } else { f.modified },
                data: Fork::Bytes(Arc::new(f.data)),
                rsrc: Fork::Bytes(Arc::new(f.rsrc)),
                ..Node::default()
            },
        );
        self.touch(parent, now);
        Ok(id)
    }

    /// Delete an item, and everything in it if it is a folder; returns how
    /// many items went.
    pub fn delete(&mut self, id: u32, now: u32) -> Result<usize, Error> {
        self.writable()?;
        if id == 2 {
            return Err(Error::Root);
        }
        let parent = self.node(id).ok_or(Error::NotFound(id))?.parent;
        let mut gone = vec![id];
        let mut i = 0;
        while i < gone.len() {
            let d = gone[i];
            gone.extend(
                self.nodes
                    .values()
                    .filter(|n| n.parent == d)
                    .map(|n| n.cnid),
            );
            i += 1;
        }
        for g in &gone {
            self.nodes.remove(g);
        }
        // A deleted System Folder is no longer the blessed one.
        let blessed = u32::from_be_bytes(self.info.finder_info[0..4].try_into().unwrap_or([0; 4]));
        if gone.contains(&blessed) {
            self.info.finder_info[0..4].fill(0);
        }
        self.touch(parent, now);
        Ok(gone.len())
    }

    /// Rename an item (not the root: see [`Self::set_volume_name`]).
    pub fn rename(&mut self, id: u32, name: &str, now: u32) -> Result<(), Error> {
        self.writable()?;
        if id == 2 {
            return Err(Error::Root);
        }
        let raw = mac_name(name, 31)?;
        let parent = self.node(id).ok_or(Error::NotFound(id))?.parent;
        self.check_free_name(parent, &raw, id)?;
        if let Some(n) = self.nodes.get_mut(&id) {
            n.name = raw;
        }
        self.touch(parent, now);
        Ok(())
    }

    pub fn set_volume_name(&mut self, name: &str) -> Result<(), Error> {
        self.writable()?;
        let raw = mac_name(name, 27)?;
        self.info.raw_name = raw.clone();
        if let Some(root) = self.nodes.get_mut(&2) {
            root.name = raw;
        }
        self.dirty = true;
        Ok(())
    }

    /// Move an item into folder `to`.
    pub fn move_to(&mut self, id: u32, to: u32, now: u32) -> Result<(), Error> {
        self.writable()?;
        if id == 2 {
            return Err(Error::Root);
        }
        self.folder(to)?;
        let node = self.node(id).ok_or(Error::NotFound(id))?;
        let (from, name) = (node.parent, node.name.clone());
        // Not into itself or anything inside it.
        let mut at = to;
        while at != 2 {
            if at == id {
                return Err(Error::Loop);
            }
            at = self.node(at).map_or(2, |n| n.parent);
        }
        self.check_free_name(to, &name, id)?;
        if let Some(n) = self.nodes.get_mut(&id) {
            n.parent = to;
        }
        self.touch(from, now);
        self.touch(to, now);
        Ok(())
    }

    /// Change an item's metadata in place (Get Info): `edit` gets the node;
    /// its ID, parent and name are restored afterwards (use the other
    /// operations for those).
    pub fn edit(&mut self, id: u32, edit: impl FnOnce(&mut Node)) -> Result<(), Error> {
        self.writable()?;
        let n = self.nodes.get_mut(&id).ok_or(Error::NotFound(id))?;
        let (cnid, parent, name, dir) = (n.cnid, n.parent, n.name.clone(), n.dir);
        edit(n);
        n.cnid = cnid;
        n.parent = parent;
        n.name = name;
        n.dir = dir;
        self.dirty = true;
        Ok(())
    }

    /// A folder's contents changed: its modification date and the volume's.
    fn touch(&mut self, dir: u32, now: u32) {
        if let Some(d) = self.nodes.get_mut(&dir) {
            d.modified = now;
        }
        self.dirty = true;
    }

    /// The model as the writer's description, with the files in the order
    /// `forks` indexes them.
    fn spec(&self, now: u32) -> (VolumeSpec, Vec<&Node>) {
        let dir_spec = |n: &Node| DirSpec {
            cnid: n.cnid,
            parent: n.parent,
            name: n.name.clone(),
            flags: n.cat_flags,
            created: n.created,
            modified: n.modified,
            backup: n.backup,
            finder_info: n.finder_info,
            ext_info: n.ext_info,
        };
        let root = self.nodes.get(&2).map(dir_spec).unwrap_or_default();
        let files: Vec<&Node> = self.nodes.values().filter(|n| !n.dir).collect();
        let spec = VolumeSpec {
            keep_dates: true,
            name: self.info.raw_name.clone(),
            created: self.info.created,
            modified: if self.dirty || self.info.modified == 0 {
                now
            } else {
                self.info.modified
            },
            backup: self.info.backup,
            attributes: self.info.attributes as u16,
            seq: self.info.seq,
            write_count: self.info.write_count.wrapping_add(1),
            next_id: self.next_id,
            finder_info: self.info.finder_info,
            boot_blocks: self.info.boot_blocks.clone(),
            root,
            dirs: self
                .nodes
                .values()
                .filter(|n| n.dir && n.cnid != 2)
                .map(dir_spec)
                .collect(),
            files: files
                .iter()
                .map(|n| FileSpec {
                    cnid: n.cnid,
                    parent: n.parent,
                    name: n.name.clone(),
                    // The in-use bit is the writer's.
                    cat_flags: (n.cat_flags & 0x7F) as u8,
                    finder_info: n.finder_info,
                    ext_info: n.ext_info,
                    created: n.created,
                    modified: n.modified,
                    backup: n.backup,
                    data_len: n.data.len(),
                    rsrc_len: n.rsrc.len(),
                })
                .collect(),
        };
        (spec, files)
    }

    /// Write the whole volume, `size` bytes, through `sink`, reading the
    /// forks still in the image from `source`.
    pub fn write(
        &self,
        size: u64,
        now_unix: u64,
        source: &dyn Disk,
        sink: &mut dyn hfs_build::Sink,
    ) -> Result<Built, Error> {
        self.writable()?;
        let now = (now_unix + 2_082_844_800) as u32;
        let (spec, files) = self.spec(now);
        let build = if self.format == Format::Mfs {
            mfs_build::build
        } else {
            hfs_build::build
        };
        let built = build(&spec, size, now_unix, sink, &mut |i, rsrc, out| {
            let n = files[i];
            if rsrc {
                n.rsrc.stream(source, out)
            } else {
                n.data.stream(source, out)
            }
        })?;
        Ok(built)
    }
}

/// What Get Info shows and edits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemInfo {
    /// Files only (folders have none).
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    /// Finder flags (`mac_core::macfile::flags`).
    pub flags: u16,
    /// The icon's position in its window (vertical, horizontal).
    pub location: (i16, i16),
    /// Files only: the catalog's lock (`filFlags` bit 0).
    pub locked: bool,
    pub created: u32,
    pub modified: u32,
    pub backup: u32,
}

impl ItemInfo {
    /// The label (colour) number, 0-7.
    pub fn label(&self) -> u8 {
        ((self.flags & mac_core::macfile::flags::LABEL_MASK) >> 1) as u8
    }

    pub fn set_label(&mut self, label: u8) {
        self.flags =
            (self.flags & !mac_core::macfile::flags::LABEL_MASK) | (u16::from(label & 7) << 1);
    }

    pub fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    pub fn set(&mut self, flag: u16, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }
}

/// A Mac Roman name that fits HFS: unmappable characters as `_`, `:` as
/// `-`, control characters dropped, at most 31 bytes (an extension of up to
/// 8 bytes is kept when the name is cut), "Untitled" if nothing is left.
pub fn fit_raw(raw: &[u8], max: usize) -> Vec<u8> {
    let cleaned: Vec<u8> = raw
        .iter()
        .filter(|&&b| b >= 0x20 && b != 0x7F)
        .map(|&b| if b == b':' { b'-' } else { b })
        .collect();
    let start = cleaned
        .iter()
        .position(|&b| b != b' ')
        .unwrap_or(cleaned.len());
    let end = cleaned
        .iter()
        .rposition(|&b| b != b' ')
        .map_or(start, |e| e + 1);
    let mut n = cleaned[start..end].to_vec();
    if n.is_empty() {
        return b"Untitled".to_vec();
    }
    if n.len() > max {
        let ext = n
            .iter()
            .rposition(|&b| b == b'.')
            .filter(|&i| i > 0 && n.len() - i <= 8)
            .map(|i| n[i..].to_vec())
            .unwrap_or_default();
        n.truncate(max - ext.len());
        n.extend_from_slice(&ext);
    }
    n
}

/// [`fit_raw`] for Unicode.
pub fn fit_name(name: &str, max: usize) -> Vec<u8> {
    let raw: Vec<u8> = name
        .chars()
        .map(|c| {
            mac_core::hfs_read::to_mac_roman(c.encode_utf8(&mut [0; 4])).map_or(b'_', |v| v[0])
        })
        .collect();
    fit_raw(&raw, max)
}

/// `base` with `suffix` added, the base cut so the whole fits 31 bytes.
fn with_suffix(base: &[u8], suffix: &str) -> Vec<u8> {
    let keep = base.len().min(31 - suffix.len());
    let mut n = base[..keep].to_vec();
    n.extend_from_slice(suffix.as_bytes());
    n
}

impl VolumeModel {
    /// Get Info.
    pub fn get_info(&self, id: u32) -> Option<ItemInfo> {
        let n = self.node(id)?;
        let fi = &n.finder_info;
        Some(ItemInfo {
            file_type: if n.dir { [0; 4] } else { n.file_type() },
            creator: if n.dir { [0; 4] } else { n.creator() },
            flags: n.finder_flags(),
            location: (
                i16::from_be_bytes([fi[10], fi[11]]),
                i16::from_be_bytes([fi[12], fi[13]]),
            ),
            locked: !n.dir && n.cat_flags & 1 != 0,
            created: n.created,
            modified: n.modified,
            backup: n.backup,
        })
    }

    /// Change what Get Info shows. A folder has no type, creator or lock
    /// (those are left alone).
    pub fn set_info(&mut self, id: u32, info: &ItemInfo) -> Result<(), Error> {
        self.edit(id, |n| {
            if !n.dir {
                n.finder_info[0..4].copy_from_slice(&info.file_type);
                n.finder_info[4..8].copy_from_slice(&info.creator);
                n.cat_flags = (n.cat_flags & !1) | u16::from(info.locked);
            }
            n.finder_info[8..10].copy_from_slice(&info.flags.to_be_bytes());
            n.finder_info[10..12].copy_from_slice(&info.location.0.to_be_bytes());
            n.finder_info[12..14].copy_from_slice(&info.location.1.to_be_bytes());
            n.created = info.created;
            n.modified = info.modified;
            n.backup = info.backup;
        })
    }

    /// A name for a new item in `dir`: `raw` fitted to HFS ([`fit_raw`]),
    /// then `name 2`, `name 3`... while one like it is there.
    pub fn free_name(&self, dir: u32, raw: &[u8]) -> Vec<u8> {
        let base = fit_raw(raw, 31);
        let taken = |n: &[u8]| self.check_free_name(dir, n, 0).is_err();
        if !taken(&base) {
            return base;
        }
        (2..)
            .map(|i| with_suffix(&base, &format!(" {i}")))
            .find(|n| !taken(n))
            .unwrap_or(base)
    }

    fn insert_copy(&mut self, from: &Node, parent: u32, name: Vec<u8>) -> u32 {
        let id = self.take_id();
        let mut n = from.clone();
        n.cnid = id;
        n.parent = parent;
        n.name = name;
        // No file thread for the new ID (the writer adds one if asked).
        n.cat_flags &= !0x02;
        self.place(&mut n);
        self.nodes.insert(id, n);
        id
    }

    /// Copy items (folders with their contents) from `src` into folder `to`
    /// of this volume; returns the new IDs. Names that are taken get a
    /// number. `fork` gives each fork as this volume should hold it.
    pub fn copy_from(
        &mut self,
        src: &VolumeModel,
        ids: &[u32],
        to: u32,
        now: u32,
        fork: &dyn Fn(&Fork) -> Fork,
    ) -> Result<Vec<u32>, Error> {
        self.writable()?;
        self.folder(to)?;
        let mut out = Vec::new();
        for &id in ids {
            if id == 2 {
                return Err(Error::Root);
            }
            let top = src.node(id).ok_or(Error::NotFound(id))?.clone();
            if top.dir {
                self.takes_folders()?;
            }
            let name = self.free_name(to, &top.name);
            let mut stack = vec![(top, to, name)];
            let mut first = None;
            while let Some((node, parent, name)) = stack.pop() {
                let mut copy = node.clone();
                copy.data = fork(&node.data);
                copy.rsrc = fork(&node.rsrc);
                let new = self.insert_copy(&copy, parent, name);
                first.get_or_insert(new);
                if node.dir {
                    for child in src.children(node.cnid) {
                        stack.push((child.clone(), new, child.name.clone()));
                    }
                }
            }
            out.extend(first);
            self.touch(to, now);
        }
        Ok(out)
    }

    /// Duplicate an item beside itself, as the Finder does: "name copy",
    /// then "name copy 2"...; returns the copy's ID.
    pub fn duplicate(&mut self, id: u32, now: u32) -> Result<u32, Error> {
        self.writable()?;
        let n = self.node(id).ok_or(Error::NotFound(id))?;
        if id == 2 {
            return Err(Error::Root);
        }
        let parent = n.parent;
        let base = n.name.clone();
        let taken = |m: &VolumeModel, name: &[u8]| m.check_free_name(parent, name, 0).is_err();
        let name = std::iter::once(with_suffix(&base, " copy"))
            .chain((2..).map(|i| with_suffix(&base, &format!(" copy {i}"))))
            .find(|c| !taken(self, c))
            .unwrap_or_default();
        let src = self.clone();
        let ids = self.copy_from(&src, &[id], parent, now, &|f| f.clone())?;
        let new = ids[0];
        if let Some(n) = self.nodes.get_mut(&new) {
            n.name = name;
        }
        Ok(new)
    }

    /// A file as a [`mac_core::macfile::MacFile`] (forks read from
    /// `source`, the image the model was read from).
    pub fn mac_file(
        &self,
        id: u32,
        source: &dyn Disk,
    ) -> Result<mac_core::macfile::MacFile, Error> {
        let n = self.node(id).ok_or(Error::NotFound(id))?;
        if n.dir {
            return Err(Error::NotFound(id));
        }
        Ok(mac_core::macfile::MacFile {
            name: n.name.clone(),
            finder_info: n.finder_info,
            ext_info: n.ext_info,
            created: n.created,
            modified: n.modified,
            backup: n.backup,
            locked: n.cat_flags & 1 != 0,
            data: n.data.read(source)?,
            rsrc: n.rsrc.read(source)?,
        })
    }

    /// Add a [`mac_core::macfile::MacFile`] to folder `dir` with all its
    /// metadata; its name is fitted and numbered if taken
    /// ([`Self::free_name`]). Returns the new ID.
    pub fn add_mac_file(
        &mut self,
        dir: u32,
        f: mac_core::macfile::MacFile,
        now: u32,
    ) -> Result<u32, Error> {
        self.writable()?;
        self.folder(dir)?;
        let name = self.free_name(dir, &f.name);
        let id = self.take_id();
        let mut node = Node {
            cnid: id,
            parent: dir,
            name,
            dir: false,
            cat_flags: u16::from(f.locked),
            finder_info: f.finder_info,
            ext_info: f.ext_info,
            created: if f.created == 0 { now } else { f.created },
            modified: if f.modified == 0 { now } else { f.modified },
            backup: f.backup,
            data: Fork::Bytes(Arc::new(f.data)),
            rsrc: Fork::Bytes(Arc::new(f.rsrc)),
        };
        self.place(&mut node);
        self.nodes.insert(id, node);
        self.touch(dir, now);
        Ok(id)
    }

    /// A new folder in `dir` whose name is fitted and numbered if taken.
    pub fn add_folder(&mut self, dir: u32, raw: &[u8], now: u32) -> Result<u32, Error> {
        self.writable()?;
        self.takes_folders()?;
        self.folder(dir)?;
        let name = self.free_name(dir, raw);
        let id = self.take_id();
        self.nodes.insert(
            id,
            Node {
                cnid: id,
                parent: dir,
                name,
                dir: true,
                created: now,
                modified: now,
                ..Node::default()
            },
        );
        self.touch(dir, now);
        Ok(id)
    }
}
