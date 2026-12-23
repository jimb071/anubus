//! Archives in and out of volumes: extracting a StuffIt archive (or a
//! BinHex or MacBinary file, which may hold one) into a folder of a volume
//! or onto the host, and packing files and folders from a volume or the host
//! into a classic StuffIt archive (`mac_core::sit_write`), bare or wrapped
//! as MacBinary or BinHex.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use mac_core::archive::Wrap;
use mac_core::hfs_read::Disk;
use mac_core::macfile::MacFile;
use mac_core::sit_write::{Entry, Method};
use mac_core::stuffit::Item;

use crate::model::{Error, VolumeModel};
use crate::transfer::{self, Encoding, ImportOptions, Report};

/// Put an archive's items into folder `dir`: folders and files with their
/// names (fitted to HFS; a name taken at the top gets a number), Finder
/// flags, dates and forks. Returns the IDs of what landed at the top.
pub fn extract_into(
    model: &mut VolumeModel,
    dir: u32,
    items: Vec<Item>,
    now: u32,
) -> Result<Vec<u32>, Error> {
    model.writable()?;
    let mut made: HashMap<Vec<Vec<u8>>, u32> = HashMap::new();
    let mut top = Vec::new();
    for it in items {
        // The folder it goes in (made if the archive skipped it).
        let mut parent = dir;
        for depth in 1..=it.folders.len() {
            let key = it.folders[..depth].to_vec();
            parent = match made.get(&key) {
                Some(&id) => id,
                None => {
                    let id = model.add_folder(parent, &it.folders[depth - 1], now)?;
                    if depth == 1 {
                        top.push(id);
                    }
                    made.insert(key, id);
                    id
                }
            };
        }
        if it.dir {
            let mut key = it.folders.clone();
            key.push(it.file.name.clone());
            if made.contains_key(&key) {
                continue;
            }
            let id = model.add_folder(parent, &it.file.name, now)?;
            let f = &it.file;
            model.edit(id, |n| {
                n.finder_info[8..10].copy_from_slice(&f.flags().to_be_bytes());
                if f.created != 0 {
                    n.created = f.created;
                }
                if f.modified != 0 {
                    n.modified = f.modified;
                }
            })?;
            if it.folders.is_empty() {
                top.push(id);
            }
            made.insert(key, id);
        } else {
            let id = model.add_mac_file(parent, it.file, now)?;
            if it.folders.is_empty() {
                top.push(id);
            }
        }
    }
    Ok(top)
}

/// Write an archive's items into the host folder `dest`: folders as host
/// folders, files in `enc` (MacBinary, BinHex, AppleDouble, data fork).
pub fn extract_to_host(items: &[Item], dest: &Path, enc: Encoding) -> Result<Report, Error> {
    std::fs::create_dir_all(dest)?;
    let mut r = Report::default();
    let host_dir = |folders: &[Vec<u8>]| -> PathBuf {
        let mut p = dest.to_path_buf();
        for f in folders {
            p.push(transfer::host_name(&mac_core::hfs_read::mac_roman(f)));
        }
        p
    };
    for it in items {
        let at = host_dir(&it.folders);
        if it.dir {
            let d = at.join(transfer::host_name(&it.file.name_text()));
            match std::fs::create_dir_all(&d) {
                Ok(()) => r.folders += 1,
                Err(e) => r.errors.push(format!("{}: {e}", d.display())),
            }
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(&at) {
            r.errors.push(format!("{}: {e}", at.display()));
            continue;
        }
        if enc == Encoding::DataFork && !it.file.rsrc.is_empty() {
            r.lost_forks += 1;
        }
        match transfer::write_set(&at, &transfer::encode_file(&it.file, enc)) {
            Ok(true) => r.files += 1,
            Ok(false) => r.unchanged += 1,
            Err(e) => r.errors.push(format!("{}: {e}", it.file.name_text())),
        }
    }
    Ok(r)
}

/// Archive entries for items of a volume (folders with everything in them),
/// forks read from `source`.
pub fn entries_from_volume(
    model: &VolumeModel,
    source: &dyn Disk,
    ids: &[u32],
) -> Result<Vec<Entry>, Error> {
    ids.iter()
        .map(|&id| {
            let n = model.node(id).ok_or(Error::NotFound(id))?;
            if n.dir {
                let mut f = MacFile {
                    name: n.name.clone(),
                    created: n.created,
                    modified: n.modified,
                    ..MacFile::default()
                };
                f.set_flags(n.finder_flags());
                let children: Vec<u32> = model.children(id).iter().map(|c| c.cnid).collect();
                Ok(Entry::Folder(
                    f,
                    entries_from_volume(model, source, &children)?,
                ))
            } else {
                Ok(Entry::File(model.mac_file(id, source)?))
            }
        })
        .collect()
}

/// Archive entries for host files and folders (MacBinary, BinHex and
/// AppleDouble read as the Mac files they hold, other files typed as
/// `opts` says).
pub fn entries_from_host(paths: &[PathBuf], opts: &ImportOptions) -> Result<Vec<Entry>, Error> {
    let mut out = Vec::new();
    let names: Vec<String> = paths
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    for p in paths {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if transfer::SKIP.contains(&name.as_str()) {
            continue;
        }
        if let Some(main) = name.strip_prefix("._") {
            if names.iter().any(|n| n == main) {
                continue;
            }
        }
        let meta = std::fs::metadata(p)?;
        let raw = mac_core::hfs_read::to_mac_roman_lossy(&name);
        let modified = meta.modified().map_or(0, transfer::mac_time);
        if meta.is_dir() {
            let mut kids: Vec<PathBuf> = std::fs::read_dir(p)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .collect();
            kids.sort();
            let f = MacFile {
                name: crate::model::fit_raw(&raw, 31),
                created: modified,
                modified,
                ..MacFile::default()
            };
            out.push(Entry::Folder(f, entries_from_host(&kids, opts)?));
            continue;
        }
        let bytes = std::fs::read(p)?;
        let side = p.with_file_name(mac_core::appledouble::header_name(&name));
        let companion = std::fs::read(&side).ok();
        let (mut f, _) =
            transfer::decode_host_file(&name, bytes, companion.as_deref(), opts, modified);
        f.name = crate::model::fit_raw(&f.name, 31);
        out.push(Entry::File(f));
    }
    Ok(out)
}

/// A finished archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// The host file name (`name.sit`, `.sit.bin`, `.sit.hqx`).
    pub file_name: String,
    /// The file's bytes, wrapped as asked.
    pub bytes: Vec<u8>,
    /// The archive as a Mac file for a volume: the `.sit` with type and
    /// creator `SIT!`, or the wrapped file typed by its extension.
    pub mac: MacFile,
    /// Items in it, and its size unwrapped.
    pub items: usize,
    pub sit_len: usize,
}

/// Pack `entries` as a StuffIt archive named `stem` (checked by reading it
/// back), wrapped as `wrap`.
pub fn make(entries: &[Entry], stem: &str, method: Method, wrap: Wrap) -> Result<Made, Error> {
    fn count(e: &[Entry]) -> usize {
        e.iter()
            .map(|e| match e {
                Entry::File(_) => 1,
                Entry::Folder(_, c) => 1 + count(c),
            })
            .sum()
    }
    let sit = mac_core::sit_write::write(entries, method).map_err(Error::Io)?;
    let sit_len = sit.len();
    let file_name = wrap.file_name(stem);
    let mac_name = crate::model::fit_name(&file_name, 31);
    let bytes = wrap.bytes(sit, &crate::model::fit_name(&format!("{stem}.sit"), 31));
    let mac = match wrap {
        Wrap::None => mac_core::sit_write::as_file(bytes.clone(), &mac_name),
        _ => {
            let (t, c) = mac_core::hostpack::guess_type(&file_name);
            let mut f = MacFile::new(&mac_name, t, c);
            f.data = bytes.clone();
            f
        }
    };
    Ok(Made {
        file_name,
        bytes,
        mac,
        items: count(entries),
        sit_len,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{document, Document};

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mac-files-a-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A folder of a volume packed, wrapped three ways, and extracted into
    /// another volume and onto the host: names (Mac Roman), types, flags,
    /// dates, both forks and the nesting all come back.
    #[test]
    fn volume_to_archive_to_volume_and_host() {
        let dir = temp("round");
        let path = dir.join("Src.dsk");
        let mut m = VolumeModel::blank("Src", 1440 * 1024).unwrap();
        let games = m.make_folder(2, "Jeux • Café", 1).unwrap();
        let inner = m.make_folder(games, "Données", 1).unwrap();
        let mut f = MacFile::new(
            &mac_core::hfs_read::to_mac_roman("Résumé™").unwrap(),
            *b"APPL",
            *b"GAME",
        );
        f.set_flags(0x2100);
        f.created = 3_000_000_000;
        f.modified = 3_100_000_000;
        f.data = b"code ".repeat(3000);
        f.rsrc = (0..2000u32).map(|i| (i % 251) as u8).collect();
        m.add_mac_file(inner, f.clone(), 1).unwrap();
        m.add_mac_file(games, MacFile::new(b"Read Me", *b"TEXT", *b"ttxt"), 1)
            .unwrap();
        m.edit(games, |n| {
            n.finder_info[8..10].copy_from_slice(&0x0400u16.to_be_bytes())
        })
        .unwrap();
        document::create(&path, &m, 0).unwrap();
        let src = Document::open(&path, None).unwrap();
        let disk = mac_core::hfs_read::open_file(&path).unwrap();
        let games = src.model.find(2, "Jeux • Café").unwrap().cnid;
        let entries = entries_from_volume(&src.model, &*disk, &[games]).unwrap();

        for (method, wrap) in [
            (Method::Lzw, Wrap::None),
            (Method::Stored, Wrap::MacBinary),
            (Method::Lzw, Wrap::BinHex),
        ] {
            let made = make(&entries, "Jeux", method, wrap).unwrap();
            assert_eq!(made.items, 4);
            let items = mac_core::archive::items(&made.bytes).unwrap();
            // Into a volume.
            let mut dst = VolumeModel::blank("Dst", 1440 * 1024).unwrap();
            dst.add_mac_file(
                2,
                MacFile::new(
                    &mac_core::hfs_read::to_mac_roman("Jeux • Café").unwrap(),
                    *b"TEXT",
                    *b"ttxt",
                ),
                1,
            )
            .unwrap();
            let top = extract_into(&mut dst, 2, items.clone(), 7).unwrap();
            assert_eq!(top.len(), 1);
            // The name was taken at the top: numbered.
            assert_eq!(dst.node(top[0]).unwrap().name(), "Jeux • Café 2");
            assert_eq!(dst.node(top[0]).unwrap().finder_flags(), 0x0400);
            let r = dst
                .lookup(&["Jeux • Café 2", "Données", "Résumé™"])
                .unwrap();
            let empty: Vec<u8> = Vec::new();
            assert_eq!(r.data.read(&empty).unwrap(), f.data, "{wrap:?}");
            assert_eq!(r.rsrc.read(&empty).unwrap(), f.rsrc);
            assert_eq!(
                (r.file_type(), r.creator(), r.finder_flags()),
                (*b"APPL", *b"GAME", 0x2100)
            );
            assert_eq!((r.created, r.modified), (f.created, f.modified));
            // Onto the host, as AppleDouble.
            let host = dir.join(format!("host-{wrap:?}"));
            let rep = extract_to_host(&items, &host, Encoding::AppleDouble).unwrap();
            assert_eq!((rep.files, rep.folders), (2, 2), "{rep:?}");
            let file = host.join("Jeux • Café").join("Données").join("Résumé™");
            assert_eq!(std::fs::read(&file).unwrap(), f.data);
            assert!(host
                .join("Jeux • Café")
                .join("Données")
                .join("._Résumé™")
                .exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_files_are_packed() {
        let dir = temp("hostpack");
        let tree = dir.join("Stuff");
        std::fs::create_dir_all(tree.join("Sub")).unwrap();
        std::fs::write(tree.join("a.txt"), b"text").unwrap();
        std::fs::write(tree.join("Sub").join("b.sit"), b"SIT").unwrap();
        std::fs::write(tree.join(".DS_Store"), b"x").unwrap();
        let mut mb = MacFile::new(b"Forked", *b"APPL", *b"MOOF");
        mb.rsrc = vec![9; 100];
        std::fs::write(
            tree.join("Forked.bin"),
            mac_core::macbinary::encode(&mac_core::macbinary::MacBinary::from_file(&mb, 2)),
        )
        .unwrap();
        let e = entries_from_host(std::slice::from_ref(&tree), &ImportOptions::default()).unwrap();
        let made = make(&e, "Stuff", Method::Lzw, Wrap::None).unwrap();
        let items = mac_core::archive::items(&made.bytes).unwrap();
        let names: Vec<String> = items.iter().map(|i| i.file.name_text()).collect();
        assert_eq!(names, ["Stuff", "Forked", "Sub", "b.sit", "a.txt"]);
        let forked = items.iter().find(|i| i.file.name == b"Forked").unwrap();
        assert_eq!(
            (forked.file.creator(), forked.file.rsrc.len()),
            (*b"MOOF", 100)
        );
        assert_eq!(
            items
                .iter()
                .find(|i| i.file.name == b"a.txt")
                .unwrap()
                .file
                .file_type(),
            *b"TEXT"
        );
        assert_eq!(
            (&made.mac.file_type(), made.file_name.as_str()),
            (b"SIT!", "Stuff.sit")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
