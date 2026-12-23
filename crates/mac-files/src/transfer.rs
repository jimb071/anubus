//! Moving files between volumes and the host.
//!
//! - **Image to image**: [`copy_between`] / [`move_between`] put files and
//!   folders (with their contents) from one open image into a folder of
//!   another, everything kept: both forks, type, creator, Finder flags,
//!   icon position, dates, lock. The forks stay in the source image until
//!   the destination is saved (`Fork::File`); if the source is saved first
//!   the destination's save is refused rather than written wrong.
//! - **Image to host**: [`export`] writes files in an [`Encoding`]:
//!   MacBinary II or III (`name.bin`), BinHex 4.0 (`name.hqx`), AppleDouble
//!   (`name` and `._name`), or the data fork alone. Folders become host
//!   folders. Names are made safe for Windows and Unix hosts; a host file
//!   already there with other contents is not overwritten (the new one gets
//!   ` (2)`), one with the same contents is left alone.
//! - **Host to image**: [`import`] reads host files and folders into a
//!   folder of the volume, recognising MacBinary (I only as `.bin`), BinHex
//!   and AppleDouble pairs (a lone `._name` gives a file with only a
//!   resource fork); other files get a type and creator from their
//!   extension or the defaults in [`ImportOptions`]. `.DS_Store`,
//!   `Thumbs.db` and `desktop.ini` are skipped. Names are fitted to HFS (31
//!   Mac Roman bytes, no colon) and numbered when taken.

use std::path::{Path, PathBuf};

use mac_core::hfs_read::Disk;
use mac_core::macfile::MacFile;

use crate::document::Document;
use crate::model::{Error, Fork, VolumeModel};

/// How files are written to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    MacBinaryII,
    MacBinaryIII,
    BinHex,
    AppleDouble,
    /// The data fork only (the resource fork and Finder info are lost).
    DataFork,
}

impl Encoding {
    pub const ALL: [Encoding; 5] = [
        Encoding::MacBinaryII,
        Encoding::MacBinaryIII,
        Encoding::BinHex,
        Encoding::AppleDouble,
        Encoding::DataFork,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Encoding::MacBinaryII => "MacBinary II (.bin)",
            Encoding::MacBinaryIII => "MacBinary III (.bin)",
            Encoding::BinHex => "BinHex 4.0 (.hqx)",
            Encoding::AppleDouble => "AppleDouble (name + ._name)",
            Encoding::DataFork => "Data fork only",
        }
    }
}

/// Defaults for host files that carry no Mac metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportOptions {
    /// Type and creator from the extension where one is known (`.txt`
    /// `TEXT`/`ttxt`, `.sit` `SIT!`/`SIT!`...).
    pub by_extension: bool,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
}

impl Default for ImportOptions {
    fn default() -> ImportOptions {
        ImportOptions {
            by_extension: true,
            file_type: *b"????",
            creator: *b"????",
        }
    }
}

/// What a transfer did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub files: usize,
    pub folders: usize,
    /// Host files left alone because they already held the same bytes.
    pub unchanged: usize,
    /// Files whose resource fork or Finder info could not go along.
    pub lost_forks: usize,
    /// (host file, what kind it was read as) for imports.
    pub decoded: Vec<(String, &'static str)>,
    pub errors: Vec<String>,
}

/// A host file name for a Mac name: Windows' forbidden characters and
/// control characters as `_`, no trailing dots or spaces, Windows' device
/// names (`CON`, `NUL`, `COM1`...) prefixed with `_`, at most 200 bytes.
pub fn host_name(mac: &str) -> String {
    let mut s = mac_core::hfs_read::host_name(mac);
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        s.insert(0, '_');
    }
    if s.starts_with("._") {
        s.replace_range(0..1, "_");
    }
    while s.len() > 200 {
        s.pop();
    }
    s
}

/// `name` numbered `i` before its extension: `name (2).ext`.
fn numbered(name: &str, i: u32) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(k) if k > 0 => (&name[..k], &name[k..]),
        _ => (name, ""),
    };
    format!("{stem} ({i}){ext}")
}

/// Write `files` (host name, bytes) into `dir` under the first of `name`,
/// `name (2)`, `name (3)`... that is free for the whole set (a `._name`
/// companion is numbered with its file); returns false when a set with the
/// same bytes is already there under one of those names.
pub(crate) fn write_set(dir: &Path, files: &[(String, Vec<u8>)]) -> std::io::Result<bool> {
    let main = &files[0].0;
    for i in 1u32.. {
        let candidate = if i == 1 {
            main.clone()
        } else {
            numbered(main, i)
        };
        let named: Vec<(PathBuf, &Vec<u8>)> = files
            .iter()
            .map(|(n, b)| (dir.join(rename_like(n, main, &candidate)), b))
            .collect();
        if named
            .iter()
            .all(|(p, b)| std::fs::read(p).is_ok_and(|have| have == **b))
        {
            return Ok(false);
        }
        if named.iter().all(|(p, _)| !p.exists()) {
            for (p, b) in named {
                std::fs::write(p, b)?;
            }
            return Ok(true);
        }
    }
    Ok(false)
}

/// `n` with `main` replaced by `chosen` (`._x` follows `x`).
fn rename_like(n: &str, main: &str, chosen: &str) -> String {
    if n == main {
        chosen.to_string()
    } else if let Some(rest) = n.strip_prefix("._") {
        if rest == main {
            format!("._{chosen}")
        } else {
            n.to_string()
        }
    } else {
        n.to_string()
    }
}

/// The host files for one Mac file in `enc`: (name, bytes), the main file
/// first.
pub fn encode_file(f: &MacFile, enc: Encoding) -> Vec<(String, Vec<u8>)> {
    let name = host_name(&f.name_text());
    match enc {
        Encoding::MacBinaryII | Encoding::MacBinaryIII => {
            let v = if enc == Encoding::MacBinaryIII { 3 } else { 2 };
            vec![(
                format!("{name}.bin"),
                mac_core::macbinary::encode(&mac_core::macbinary::MacBinary::from_file(f, v)),
            )]
        }
        Encoding::BinHex => vec![(format!("{name}.hqx"), mac_core::binhex::encode(f))],
        Encoding::AppleDouble => vec![
            (name.clone(), f.data.clone()),
            (
                mac_core::appledouble::header_name(&name),
                mac_core::appledouble::encode_header(f),
            ),
        ],
        Encoding::DataFork => vec![(name, f.data.clone())],
    }
}

/// Write items (files, and folders with their contents) of `model` into the
/// host folder `dest`, forks read from `source`.
pub fn export(
    model: &VolumeModel,
    source: &dyn Disk,
    ids: &[u32],
    dest: &Path,
    enc: Encoding,
) -> Result<Report, Error> {
    std::fs::create_dir_all(dest)?;
    let mut report = Report::default();
    for &id in ids {
        export_one(model, source, id, dest, enc, &mut report);
    }
    Ok(report)
}

fn export_one(
    model: &VolumeModel,
    source: &dyn Disk,
    id: u32,
    dest: &Path,
    enc: Encoding,
    r: &mut Report,
) {
    let Some(n) = model.node(id) else {
        r.errors.push(format!("no item {id}"));
        return;
    };
    if n.dir {
        let dir = if id == 2 {
            dest.to_path_buf()
        } else {
            dest.join(host_name(&n.name()))
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            r.errors.push(format!("{}: {e}", dir.display()));
            return;
        }
        if id != 2 {
            r.folders += 1;
        }
        for c in model.children(id) {
            export_one(model, source, c.cnid, &dir, enc, r);
        }
        return;
    }
    let f = match model.mac_file(id, source) {
        Ok(f) => f,
        Err(e) => {
            r.errors.push(format!("{}: {e}", n.name()));
            return;
        }
    };
    if enc == Encoding::DataFork && !f.rsrc.is_empty() {
        r.lost_forks += 1;
    }
    match write_set(dest, &encode_file(&f, enc)) {
        Ok(true) => r.files += 1,
        Ok(false) => r.unchanged += 1,
        Err(e) => r.errors.push(format!("{}: {e}", n.name())),
    }
}

pub(crate) const SKIP: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// A host file as a Mac file: MacBinary, BinHex, an AppleDouble pair, or
/// plain data with a type from the options. `companion` is the `._name`
/// file's bytes if there is one. Returns the file and what it was read as.
pub fn decode_host_file(
    host: &str,
    bytes: Vec<u8>,
    companion: Option<&[u8]>,
    opts: &ImportOptions,
    modified: u32,
) -> (MacFile, &'static str) {
    let lower = host.to_ascii_lowercase();
    let raw_name = mac_core::hfs_read::to_mac_roman_lossy(host);
    if let Some(h) = companion.filter(|h| mac_core::appledouble::is_apple_double(h)) {
        if let Ok(f) = mac_core::appledouble::decode(h, bytes.clone(), &raw_name) {
            return (f, "AppleDouble");
        }
    }
    let bin = lower.ends_with(".bin") || lower.ends_with(".macbin");
    if let Some(m) = mac_core::macbinary::decode(&bytes, bin) {
        return (
            m.to_file(),
            match m.version {
                3 => "MacBinary III",
                2 => "MacBinary II",
                _ => "MacBinary I",
            },
        );
    }
    let head = &bytes[..bytes.len().min(4096)];
    if lower.ends_with(".hqx") || mac_core::binhex::is_binhex(head) {
        if let Ok(f) = mac_core::binhex::decode_file(&bytes) {
            return (f, "BinHex");
        }
    }
    let (mut t, mut c) = (opts.file_type, opts.creator);
    if opts.by_extension {
        let (gt, gc) = mac_core::hostpack::guess_type(host);
        if &gt != b"????" {
            (t, c) = (gt, gc);
        }
    }
    let mut f = MacFile::new(&raw_name, t, c);
    f.created = modified;
    f.modified = modified;
    f.data = bytes;
    (f, "data")
}

pub(crate) fn mac_time(t: std::time::SystemTime) -> u32 {
    t.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() + 2_082_844_800) as u32)
}

/// Read host files and folders into folder `dir` of `model`. Returns the
/// report and the new items' IDs.
pub fn import(
    model: &mut VolumeModel,
    dir: u32,
    paths: &[PathBuf],
    opts: &ImportOptions,
    now: u32,
) -> Result<(Report, Vec<u32>), Error> {
    model.writable()?;
    let mut report = Report::default();
    let mut ids = Vec::new();
    // A `._name` beside `name` goes with it.
    let given: Vec<String> = paths
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    for p in paths {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(main) = name.strip_prefix("._") {
            if given.iter().any(|g| g == main) || p.with_file_name(main).exists() {
                continue;
            }
        }
        if let Some(id) = import_one(model, dir, p, opts, now, &mut report) {
            ids.push(id);
        }
    }
    Ok((report, ids))
}

fn import_one(
    model: &mut VolumeModel,
    dir: u32,
    path: &Path,
    opts: &ImportOptions,
    now: u32,
    r: &mut Report,
) -> Option<u32> {
    let host = path.file_name()?.to_string_lossy().into_owned();
    if SKIP.contains(&host.as_str()) {
        return None;
    }
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            r.errors.push(format!("{}: {e}", path.display()));
            return None;
        }
    };
    if meta.is_dir() {
        let raw = mac_core::hfs_read::to_mac_roman_lossy(&host);
        let id = match model.add_folder(dir, &raw, now) {
            Ok(id) => id,
            Err(e) => {
                r.errors.push(format!("{host}: {e}"));
                return None;
            }
        };
        r.folders += 1;
        let mut entries: Vec<PathBuf> = match std::fs::read_dir(path) {
            Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
            Err(e) => {
                r.errors.push(format!("{}: {e}", path.display()));
                return Some(id);
            }
        };
        entries.sort();
        let names: Vec<String> = entries
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        for p in &entries {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Some(main) = n.strip_prefix("._") {
                if names.iter().any(|g| g == main) {
                    continue;
                }
            }
            import_one(model, id, p, opts, now, r);
        }
        return Some(id);
    }
    let read = |p: &Path| std::fs::read(p);
    let (main_name, bytes, companion) = if let Some(main) = host.strip_prefix("._") {
        // A lone AppleDouble header: a file with no data fork.
        (main.to_string(), Vec::new(), read(path).ok())
    } else {
        let bytes = match read(path) {
            Ok(b) => b,
            Err(e) => {
                r.errors.push(format!("{}: {e}", path.display()));
                return None;
            }
        };
        let side = path.with_file_name(mac_core::appledouble::header_name(&host));
        (host.clone(), bytes, read(&side).ok())
    };
    let modified = meta.modified().map_or(now, mac_time);
    let (f, kind) = decode_host_file(&main_name, bytes, companion.as_deref(), opts, modified);
    match model.add_mac_file(dir, f, now) {
        Ok(id) => {
            r.files += 1;
            r.decoded.push((host, kind));
            Some(id)
        }
        Err(e) => {
            r.errors.push(format!("{host}: {e}"));
            None
        }
    }
}

/// Copy items from `src` into folder `to` of `dst` (another image). The
/// forks are read from `src`'s file when `dst` is saved.
pub fn copy_between(
    src: &Document,
    ids: &[u32],
    dst: &mut VolumeModel,
    to: u32,
    now: u32,
) -> Result<Vec<u32>, Error> {
    let (path, stamp) = (src.path.clone(), src.stamp());
    dst.copy_from(&src.model, ids, to, now, &|f: &Fork| {
        f.elsewhere(&path, stamp)
    })
}

/// Move items from `src` into folder `to` of `dst`: copied, then deleted
/// from `src`. Save `dst` first, then `src` (the forks are read from `src`'s
/// file as it is now).
pub fn move_between(
    src: &mut Document,
    ids: &[u32],
    dst: &mut VolumeModel,
    to: u32,
    now: u32,
) -> Result<Vec<u32>, Error> {
    src.model.writable()?;
    let new = copy_between(src, ids, dst, to, now)?;
    for &id in ids {
        src.model.delete(id, now)?;
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_are_safe() {
        assert_eq!(host_name("a/b:c?"), "a_b_c_");
        assert_eq!(host_name("CON"), "_CON");
        assert_eq!(host_name("com1.txt"), "_com1.txt");
        assert_eq!(host_name("Console"), "Console");
        assert_eq!(host_name("._hidden"), "__hidden");
        assert_eq!(host_name("dots..."), "dots");
        assert_eq!(numbered("a.bin", 3), "a (3).bin");
        assert_eq!(numbered("Read Me", 2), "Read Me (2)");
    }
}
