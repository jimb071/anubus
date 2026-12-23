//! Mac archives expanded on the host: StuffIt (`.sit`, and the archive in a
//! StuffIt self-extracting `.sea`'s data fork) and BinHex (`.hqx`, itself
//! often holding a `.sit`). The result is a folder tree ready to become a
//! disk image ([`to_image`]), so a game that arrives as a floppy with only
//! a `.sit` on it can be booted or mounted without StuffIt on the Mac.

use crate::hfs_tree::{TreeDir, TreeFile};

/// Can [`expand`] open this file (its data fork)?
pub fn is_archive(data: &[u8]) -> bool {
    crate::stuffit::is_stuffit(data) || crate::binhex::is_binhex(data)
}

/// Expand an archive's data fork. A BinHex file holding a StuffIt archive
/// is expanded through both; one holding anything else gives that file.
pub fn expand(data: &[u8]) -> Result<TreeDir, String> {
    if crate::stuffit::is_stuffit(data) {
        return crate::stuffit::expand(data);
    }
    if crate::binhex::is_binhex(data) {
        let f = crate::binhex::decode(data)?;
        if crate::stuffit::is_stuffit(&f.data) {
            return crate::stuffit::expand(&f.data);
        }
        return Ok(TreeDir {
            name: String::new(),
            files: vec![f],
            dirs: Vec::new(),
        });
    }
    Err("not a StuffIt or BinHex archive".into())
}

/// The folders and files in an archive (or a wrapped file), with raw Mac
/// Roman names and Finder flags, for extracting into a volume or onto the
/// host: a StuffIt archive (`.sit`, or a StuffIt `.sea`'s data fork),
/// BinHex or MacBinary holding one (`.sit.hqx`, `.sit.bin`), or BinHex or
/// MacBinary holding any other file (that file alone).
pub fn items(data: &[u8]) -> Result<Vec<crate::stuffit::Item>, String> {
    let inner = |f: crate::macfile::MacFile| {
        if crate::stuffit::is_stuffit(&f.data) {
            crate::stuffit::read(&f.data)
        } else {
            Ok(vec![crate::stuffit::Item {
                folders: Vec::new(),
                dir: false,
                file: f,
            }])
        }
    };
    if crate::stuffit::is_stuffit(data) {
        return crate::stuffit::read(data);
    }
    if crate::binhex::is_binhex(&data[..data.len().min(4096)]) {
        return inner(crate::binhex::decode_file(data)?);
    }
    if let Some(m) = crate::macbinary::decode(data, true) {
        return inner(m.to_file());
    }
    Err("not a StuffIt, BinHex or MacBinary file".into())
}

/// How a new archive travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    /// The `.sit` itself (type `SIT!` where the host keeps types).
    None,
    /// MacBinary II (`.sit.bin`): type and creator kept on any host.
    MacBinary,
    /// BinHex 4.0 (`.sit.hqx`): 7-bit text, for mail and the web.
    BinHex,
}

impl Wrap {
    pub const ALL: [Wrap; 3] = [Wrap::None, Wrap::MacBinary, Wrap::BinHex];

    pub fn label(self) -> &'static str {
        match self {
            Wrap::None => ".sit",
            Wrap::MacBinary => ".sit.bin (MacBinary)",
            Wrap::BinHex => ".sit.hqx (BinHex)",
        }
    }

    /// The file name for an archive named `name` (`name.sit`...).
    pub fn file_name(self, stem: &str) -> String {
        match self {
            Wrap::None => format!("{stem}.sit"),
            Wrap::MacBinary => format!("{stem}.sit.bin"),
            Wrap::BinHex => format!("{stem}.sit.hqx"),
        }
    }

    /// The bytes of `sit` (an archive whose Mac name is `name`) as this
    /// wrap writes them.
    pub fn bytes(self, sit: Vec<u8>, name: &[u8]) -> Vec<u8> {
        let f = crate::sit_write::as_file(sit, name);
        match self {
            Wrap::None => f.data,
            Wrap::MacBinary => {
                crate::macbinary::encode(&crate::macbinary::MacBinary::from_file(&f, 2))
            }
            Wrap::BinHex => crate::binhex::encode(&f),
        }
    }
}

/// A volume name from an archive's file name: without `.sit`, `.hqx` or
/// `.sea` (and a `.sit` under a `.hqx`), at most 27 characters.
pub fn volume_name(file_name: &str) -> String {
    let mut n = file_name.to_string();
    loop {
        let lower = n.to_ascii_lowercase();
        match [".sit", ".hqx", ".sea", ".bin"]
            .iter()
            .find(|e| lower.ends_with(*e))
        {
            Some(e) => n.truncate(n.len() - e.len()),
            None => break,
        }
    }
    crate::hostpack::mac_name(n.trim().as_bytes(), 27)
}

/// When the archive holds a single folder, that folder becomes the volume
/// (its files at the top of the disk, as on the original floppy).
pub fn lift_single_folder(root: TreeDir) -> TreeDir {
    if root.files.is_empty() && root.dirs.len() == 1 {
        root.dirs.into_iter().next().unwrap_or_default()
    } else {
        root
    }
}

/// What [`to_image`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// The disk image: a bare HFS volume (an 800K or 1440K floppy, or
    /// larger), or the disk image the archive carried ([`Image::inner`]).
    pub bytes: Vec<u8>,
    pub volume: String,
    pub files: usize,
    pub folders: usize,
    /// The name of the disk image file the archive held, when that is
    /// what came out (a Disk Copy image, as many archives carry a floppy).
    pub inner: Option<String>,
}

impl Image {
    /// Does the disk fit a floppy drive?
    pub fn is_floppy(&self) -> bool {
        let sectors = match &self.inner {
            Some(_) => {
                crate::DiskImage::from_bytes(&self.bytes).map_or(usize::MAX, |d| d.data.len())
            }
            None => self.bytes.len(),
        };
        sectors <= 1440 * 1024
    }
}

/// The one disk image file in the tree (a Disk Copy 4.2 image, or a file
/// of type `dImg` that holds an HFS volume), if there is exactly one.
fn single_disk_image(tree: &TreeDir) -> Option<TreeFile> {
    let mut found = Vec::new();
    walk(tree, &mut |_, f| {
        let Ok(d) = crate::DiskImage::from_bytes(&f.data) else {
            return;
        };
        let hfs = crate::hfs_read::Volume::open(&d.data).is_ok();
        if (d.format == crate::DiskFormat::DiskCopy42 || &f.file_type == b"dImg") && hfs {
            found.push(f.clone());
        }
    });
    if found.len() == 1 {
        found.pop()
    } else {
        None
    }
}

/// Expand `data` (an archive named `file_name`) into a disk image: the disk
/// image inside it when it carries one (and nothing but notes beside it),
/// else an HFS volume of the smallest standard size holding its files, a
/// floppy when they fit.
pub fn to_image(file_name: &str, data: &[u8], now_unix: u64) -> Result<Image, String> {
    let tree = expand(data)?;
    let (files, folders) = tree.counts();
    if files == 0 {
        return Err("the archive is empty".into());
    }
    if let Some(f) = single_disk_image(&tree) {
        let volume = crate::DiskImage::from_bytes(&f.data)
            .ok()
            .and_then(|d| d.name)
            .unwrap_or_else(|| f.name.clone());
        return Ok(Image {
            bytes: f.data,
            volume,
            files,
            folders,
            inner: Some(f.name),
        });
    }
    let volume = volume_name(file_name);
    let mut root = lift_single_folder(tree);
    root.name = volume.clone();
    let hfs = crate::hfs_tree::build_tree_auto(&volume, &root, now_unix)
        .map_err(|e| format!("the expanded files don't fit a disk image: {e:?}"))?;
    Ok(Image {
        bytes: hfs,
        volume,
        files,
        folders,
        inner: None,
    })
}

/// A file of the tree, for callers that list what came out.
pub fn walk(d: &TreeDir, f: &mut impl FnMut(&[String], &TreeFile)) {
    fn go(d: &TreeDir, path: &mut Vec<String>, f: &mut impl FnMut(&[String], &TreeFile)) {
        for x in &d.files {
            f(path, x);
        }
        for s in &d.dirs {
            path.push(s.name.clone());
            go(s, path, f);
            path.pop();
        }
    }
    go(d, &mut Vec::new(), f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_names_drop_archive_suffixes() {
        assert_eq!(volume_name("CapnMagneto2168k.sit"), "CapnMagneto2168k");
        assert_eq!(volume_name("Game.sit.hqx"), "Game");
        assert_eq!(volume_name("CannonFodder.SIT"), "CannonFodder");
        assert_eq!(volume_name(".sit"), "Untitled");
    }

    #[test]
    fn a_single_folder_becomes_the_volume() {
        let inner = TreeDir {
            name: "Game".into(),
            files: vec![TreeFile {
                name: "App".into(),
                ..Default::default()
            }],
            dirs: Vec::new(),
        };
        let root = TreeDir {
            name: String::new(),
            files: Vec::new(),
            dirs: vec![inner.clone()],
        };
        assert_eq!(lift_single_folder(root), inner);
    }

    /// Every archive on the games floppies becomes a floppy image whose
    /// files read back through the HFS reader, resource forks intact.
    #[test]
    fn the_games_floppies_expand_to_floppy_images() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../disks/games");
        for image in [
            "CannonFodder.dsk",
            "Continuum.dsk",
            "CapnMagneto2168k.dsk",
            "ImageWriter.dsk",
            "SSW-7.1-Printing-disk-sit.dsk",
        ] {
            let Ok(bytes) = crate::fixtures::read(dir.join(image)) else {
                continue;
            };
            let vol = crate::hfs_read::Volume::open(&bytes).expect(image);
            let e = vol
                .entries()
                .iter()
                .find(|e| !e.dir && is_archive(&vol.read(e, false).unwrap_or_default()))
                .expect("an archive");
            let out = to_image(&e.name, &vol.read(e, false).unwrap(), 0)
                .unwrap_or_else(|x| panic!("{image}: {x}"));
            assert!(out.is_floppy(), "{image}: {} bytes", out.bytes.len());
            let disk = crate::DiskImage::from_bytes(&out.bytes).unwrap();
            let back = crate::hfs_read::Volume::open(&disk.data).unwrap();
            assert_eq!(back.name, out.volume);
            let files: Vec<_> = back.entries().iter().filter(|e| !e.dir).collect();
            if image.starts_with("SSW") {
                // The archive carries a Disk Copy image of the disk.
                assert_eq!(out.inner.as_deref(), Some("Printing.image"));
                continue;
            }
            assert_eq!(out.inner, None);
            assert_eq!(files.len(), out.files, "{image}");
            for f in files {
                if f.rsrc_len > 0 {
                    // A resource fork starts with its data offset, 256.
                    let r = back.read(f, true).unwrap();
                    assert_eq!(&r[..4], &[0, 0, 1, 0], "{image}: {}", f.name);
                }
            }
        }
    }

    /// A new archive, bare and wrapped, reads back through `items`.
    #[test]
    fn wrapped_archives_read_back() {
        use crate::sit_write::{write, Entry, Method};
        let mut f = crate::macfile::MacFile::new(b"Caf\x8E", *b"TEXT", *b"ttxt");
        f.data = b"hello hello hello".to_vec();
        f.rsrc = vec![1, 2, 3];
        let sit = write(&[Entry::File(f.clone())], Method::Lzw).unwrap();
        for w in Wrap::ALL {
            let bytes = w.bytes(sit.clone(), b"Archive.sit");
            let got = items(&bytes).unwrap();
            assert_eq!(got.len(), 1, "{w:?}");
            assert_eq!(
                (
                    got[0].file.name.as_slice(),
                    &got[0].file.data,
                    &got[0].file.rsrc
                ),
                (&b"Caf\x8E"[..], &f.data, &f.rsrc)
            );
        }
        assert_eq!(Wrap::BinHex.file_name("Stuff"), "Stuff.sit.hqx");
        // A wrapped file that isn't an archive is that file.
        let bin = crate::macbinary::encode(&crate::macbinary::MacBinary::from_file(&f, 2));
        assert_eq!(items(&bin).unwrap()[0].file.data, f.data);
        assert!(items(b"plain").is_err());
    }
}
