//! Building a machine from a profile, and the bookkeeping of what is in its
//! drives: tracked disk images for write-back, host folder disks, where a
//! dropped file goes, and what the panel's Apply can change in a running Mac.

use super::*;

/// A disk image file mounted in the machine, remembered so changes made by
/// the Mac can be written back.
pub(crate) struct Tracked {
    pub(crate) path: PathBuf,
    /// `config::fnv` of the bytes, or for a large disk the hash of its
    /// chunk hashes ([`disk_hashes`]).
    pub(crate) hash: u64,
    /// A large disk's hash per [`CHUNK`] bytes, so that write-back rewrites
    /// only the chunks the Mac changed (empty for a small image, which is
    /// written whole).
    pub(crate) chunks: Vec<u64>,
    /// The file is a plain raw image (safe to overwrite with the same layout).
    pub(crate) raw: bool,
    /// The file's bytes are `[offset, offset + len)` of the in-memory disk
    /// (a bare volume wrapped with a partition map sits after the driver).
    pub(crate) offset: usize,
    pub(crate) len: usize,
}

#[derive(Default)]
pub(crate) struct Media {
    pub(crate) floppy: [Option<Tracked>; 2],
    /// SCSI disks by ID.
    pub(crate) hd: Vec<(u8, Tracked)>,
    /// Host folder disks: what the Mac changes on them goes back to the
    /// folder (`flush_hd`).
    pub(crate) folders: Vec<FolderDisk>,
}

/// A host folder packed into the disk at a SCSI ID.
pub(crate) struct FolderDisk {
    pub(crate) id: u8,
    pub(crate) folder: PathBuf,
    /// The disk image file.
    pub(crate) image: PathBuf,
    /// Which host file became which file on the volume.
    pub(crate) map: Vec<(Vec<String>, PathBuf)>,
    /// The volume's catalog when it and the folder last agreed (at the
    /// build, then after each sync): files still as they were there are
    /// not read again by the next sync.
    pub(crate) since: mac_core::hostpack::Snapshot,
    /// The folder's `packcache::folder_listing` when it and the volume last
    /// agreed; `None` once something other than the sync changed the
    /// folder (the record then says so and the next build packs again).
    pub(crate) listing: Option<u64>,
    /// `config::fnv` of the driver bytes the volume is wrapped with.
    pub(crate) driver: u64,
    /// When the folder and the volume last agreed: a host file the Mac
    /// deleted goes to the Recycle Bin only if it was not changed on the
    /// host after this.
    pub(crate) agreed: std::time::SystemTime,
}

/// What the record of `f`'s image (`packcache`) is to say.
pub(crate) fn folder_state(f: &FolderDisk) -> packcache::State<'_> {
    packcache::State {
        folder: &f.folder,
        listing: f.listing,
        driver: f.driver,
        map: &f.map,
        since: &f.since,
        agreed: f.agreed,
    }
}

/// What `sync_folder_disks` did.
#[derive(Debug, Default)]
pub(crate) struct FolderSync {
    /// Files copied into the folders (new or changed in the Mac).
    pub(crate) written: usize,
    /// Host files whose Mac copy was deleted (or renamed or moved), sent
    /// to the host's Recycle Bin.
    pub(crate) trashed: Vec<PathBuf>,
    /// Such files left alone, having been changed on the host since.
    pub(crate) kept: Vec<PathBuf>,
    pub(crate) errors: Vec<String>,
}

/// Run `with` on the volume of host folder disk `f` as the Mac has it now:
/// the bytes the machine holds, or for a sparse image (used in place, so
/// the file is the disk) the file itself.
pub(crate) fn folder_volume<R>(
    mac: &Mac,
    f: &FolderDisk,
    with: impl FnOnce(&mac_core::hfs_read::Volume<'_>) -> R,
) -> Result<R, String> {
    if let Some(disk) = mac.hd_data(f.id) {
        return mac_core::hfs_read::Volume::open(&disk).map(|v| with(&v));
    }
    let image = mac_core::sparse::SparseImage::open(&f.image)
        .map_err(|e| format!("{}: {e}", f.image.display()))?;
    mac_core::hfs_read::Volume::open(&image).map(|v| with(&v))
}

/// The host files whose Mac copies are gone (`Synced::removed`): each is
/// handed to `remove` (the Recycle Bin) and leaves the map, unless the
/// host changed it after the folder and the volume last agreed, when it
/// stays (`FolderSync::kept`). One the Mac wrote again under another name
/// (a case change) or that is gone already only leaves the map.
pub(crate) fn settle_removed(
    f: &mut FolderDisk,
    removed: Vec<(Vec<String>, PathBuf)>,
    written: &[PathBuf],
    out: &mut FolderSync,
    remove: &mut dyn FnMut(&Path) -> Result<(), String>,
) {
    for (at, host) in removed {
        let changed = std::fs::metadata(&host)
            .and_then(|m| m.modified())
            .map_or(true, |t| t > f.agreed);
        if written.contains(&host) || !host.exists() {
            f.map.retain(|(k, _)| *k != at);
        } else if changed {
            out.kept.push(host);
        } else {
            match remove(&host) {
                Ok(()) => {
                    f.map.retain(|(k, _)| *k != at);
                    out.trashed.push(host);
                }
                Err(e) => out.errors.push(format!("{}: {e}", host.display())),
            }
        }
    }
}

/// Copy what the Mac changed on host folder disks back into the folders.
/// Only files whose catalog entry changed since the last sync are read
/// (`FolderDisk::since`). A file deleted in the Mac (renamed and moved
/// ones too, which are written under their new names) goes to the host's
/// Recycle Bin, unless the host changed it after the folder and the volume
/// last agreed (`FolderDisk::agreed`).
pub(crate) fn sync_folder_disks(mac: &Mac, folders: &mut [FolderDisk]) -> FolderSync {
    let mut out = FolderSync::default();
    for f in folders {
        if mac.hd_data(f.id).is_none() && !is_sparse_image(&f.image) {
            continue;
        }
        let before = packcache::folder_listing(&f.folder);
        let synced = folder_volume(mac, f, |vol| {
            let r = mac_core::hostpack::sync_back_since(vol, &f.folder, &f.map, Some(&f.since));
            (r, mac_core::hostpack::snapshot(vol))
        });
        match synced {
            Ok((r, now)) => {
                out.written += r.written.len();
                out.errors.extend(r.errors);
                f.map.extend(r.added);
                f.since = now;
                settle_removed(f, r.removed, &r.written, &mut out, &mut |p| {
                    trash::delete(p).map_err(|e| e.to_string())
                });
                f.agreed = std::time::SystemTime::now();
                // Changed on the host meanwhile: the image no longer holds
                // the folder, so the next build packs it again (the record
                // `flush_hd` writes says so, and keeps this sync's catalog
                // for the salvage before that pack).
                f.listing = if f.listing.is_some() && before == f.listing {
                    packcache::folder_listing(&f.folder)
                } else {
                    None
                };
            }
            Err(e) => out.errors.push(format!("{}: {e}", f.folder.display())),
        }
    }
    out
}

/// The size of a write-back chunk of a large disk.
pub(crate) const CHUNK: usize = 4 << 20;

/// `(hash, chunk hashes)` of a disk's bytes for [`Tracked`]: a disk of at
/// least 16 chunks is hashed per chunk (the hash then covers the chunk
/// hashes), a smaller one whole with no chunks.
pub(crate) fn disk_hashes(data: &[u8]) -> (u64, Vec<u64>) {
    if data.len() < 16 * CHUNK {
        return (config::fnv(data), Vec::new());
    }
    let chunks: Vec<u64> = data.chunks(CHUNK).map(config::fnv).collect();
    let bytes: Vec<u8> = chunks.iter().flat_map(|h| h.to_le_bytes()).collect();
    (config::fnv(&bytes), chunks)
}

impl Tracked {
    /// A disk image file whose bytes are `data` (at `offset` in the
    /// attached disk).
    pub(crate) fn disk(path: PathBuf, data: &[u8], raw: bool, offset: usize) -> Tracked {
        let (hash, chunks) = disk_hashes(data);
        Tracked {
            path,
            hash,
            chunks,
            raw,
            offset,
            len: data.len(),
        }
    }

    /// Write `data` (the disk now) to the file if it changed: only the
    /// changed chunks of a large disk whose file has the same size, the
    /// whole file otherwise. Whether the file now holds `data`.
    pub(crate) fn write_back(&mut self, data: &[u8]) -> bool {
        let (hash, chunks) = disk_hashes(data);
        if hash == self.hash {
            return true;
        }
        let result = if !chunks.is_empty() && chunks.len() == self.chunks.len() {
            write_chunks(&self.path, data, &self.chunks, &chunks)
        } else {
            std::fs::write(&self.path, data)
        };
        match result {
            Ok(()) => {
                (self.hash, self.chunks) = (hash, chunks);
                true
            }
            Err(e) => {
                eprintln!("cannot save {}: {e}", self.path.display());
                false
            }
        }
    }
}

/// Write the chunks of `data` whose hash differs from `old` into the file
/// at `path` (which must have `data`'s size; the whole file is written
/// otherwise).
fn write_chunks(path: &Path, data: &[u8], old: &[u64], new: &[u64]) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    let mut f = std::fs::OpenOptions::new().write(true).open(path)?;
    if f.metadata()?.len() != data.len() as u64 {
        drop(f);
        return std::fs::write(path, data);
    }
    for (i, _) in old.iter().zip(new).enumerate().filter(|(_, (a, b))| a != b) {
        let at = i * CHUNK;
        f.seek(SeekFrom::Start(at as u64))?;
        f.write_all(&data[at..(at + CHUNK).min(data.len())])?;
    }
    Ok(())
}

/// Where something dropped on the window goes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DropTarget {
    /// A folder: a host folder disk at this ID.
    Folder(u8),
    /// A CD image (.iso, .toast, .cdr): this CD drive.
    Cd(u8),
    /// A floppy-sized image: floppy drive 1.
    Floppy,
    /// Another image: a hard disk at this ID.
    Disk(u8),
    NoRoom,
}

/// A file or folder dropped on the window: a folder becomes a host folder
/// disk, a CD image goes in the CD drive in use (or a free ID; ID 3 on the
/// Power Macs' ATAPI drive), a floppy-sized image (at most 1.44 MB, plus a
/// Disk Copy 4.2 header) in floppy drive 1 (not on the G4, which has
/// none), anything else on the first free SCSI ID (0 and 1 on the Power
/// Macs).
pub(crate) fn drop_target(p: &Profile, path: &Path, is_dir: bool, len: u64) -> DropTarget {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ppc = p.is_g3() || p.is_g4();
    let ids: &[u8] = if ppc { &[0, 1] } else { &[0, 1, 2, 3, 4, 5, 6] };
    let free = ids
        .iter()
        .copied()
        .find(|&i| p.scsi_disk(i).is_none() && !p.scsi_cd.contains_key(&i.to_string()));
    if is_dir {
        return free.map_or(DropTarget::NoRoom, DropTarget::Folder);
    }
    if matches!(ext.as_str(), "iso" | "toast" | "cdr" | "cue") {
        let id = p
            .scsi_cds()
            .first()
            .map(|(i, _)| *i)
            // The CD-ROM drive (ID 3 on every machine) unless a hard disk
            // sits at that ID on a 68k Mac.
            .or(if ppc || p.scsi_disk(CD_DRIVE_ID).is_none() {
                Some(CD_DRIVE_ID)
            } else {
                free
            });
        return id.map_or(DropTarget::NoRoom, DropTarget::Cd);
    }
    // A `.bin` that is not an archive (`App::dropped` expands those first) is
    // taken for a disk image in MacBinary, as 1984 disks are kept.
    let floppy_ext = matches!(ext.as_str(), "dsk" | "img" | "image" | "dc42" | "bin" | "");
    if floppy_ext && len <= 1440 * 1024 + 84 + 256 && !p.is_g4() {
        return DropTarget::Floppy;
    }
    free.map_or(DropTarget::NoRoom, DropTarget::Disk)
}

/// A host folder of a profile, with what packing it needs.
#[derive(Debug, Clone)]
pub(crate) struct FolderSpec {
    pub(crate) id: u8,
    pub(crate) folder: PathBuf,
    /// The disk image file.
    pub(crate) image: PathBuf,
    /// The Apple SCSI driver (68k Macs), or empty.
    pub(crate) driver: Vec<u8>,
    /// Apple's ATA driver partitions (the Power Macs).
    pub(crate) ata: Option<Vec<u8>>,
    /// `config::fnv` of the driver bytes.
    pub(crate) driver_hash: u64,
}

/// Host folders a worker packed (`packjob`), or could not, for the build
/// that follows it.
#[derive(Default)]
pub(crate) struct Prepacked {
    pub(crate) done: Vec<FolderDisk>,
    /// The ID of each folder that could not be packed, and why.
    pub(crate) failed: Vec<(u8, String)>,
}

/// What a profile's host folders need before its machine can start.
#[derive(Default)]
pub(crate) struct FolderPlan {
    /// Ready: their images hold the folders (`packcache`), or were just
    /// packed.
    pub(crate) ready: Vec<FolderDisk>,
    /// IDs among them whose catalog is to be taken as the machine is built
    /// (a record without one).
    pub(crate) catalog_now: Vec<u8>,
    /// To be packed.
    pub(crate) todo: Vec<FolderSpec>,
}

/// The profile's host folders and their drivers. A folder that cannot be
/// packed on this machine is left out with a warning.
pub(crate) fn folder_specs(p: &Profile, warn: &mut Vec<String>) -> Vec<FolderSpec> {
    let mut out = Vec::new();
    for (id, folder) in &p.host_folders {
        let Ok(id) = id.parse::<u8>() else { continue };
        let Some(image) = p.scsi_disk(id) else {
            continue;
        };
        let folder = config::resolve(folder);
        let image = config::resolve(image);
        let ata = if p.is_g3() || p.is_g4() {
            match ata_driver_head(p) {
                Some(head) => Some(head),
                None => {
                    warn.push(format!(
                        "{}: a host folder disk on this Power Mac needs Apple's ATA driver, copied from a hard disk Drive Setup initialized (mount one at ID 0).",
                        folder.display()
                    ));
                    continue;
                }
            }
        } else {
            None
        };
        let driver = if ata.is_none() {
            match read_file(&p.driver_path()) {
                Ok(d) => d,
                Err(e) => {
                    warn.push(format!(
                        "The Apple SCSI driver is needed for a host folder disk: {e}"
                    ));
                    continue;
                }
            }
        } else {
            Vec::new()
        };
        // The ATA head as packing writes it: the head of the disk at ID 0
        // also records that disk's size, so two profiles sharing a folder
        // disk with the same drivers on disks of other sizes would each
        // find the other's record stale and pack the folder again.
        let driver_hash = match &ata {
            Some(head) => config::fnv(
                &mac_core::hda::ata_head_as_packed(head).unwrap_or_else(|| head.clone()),
            ),
            None => config::fnv(&driver),
        };
        out.push(FolderSpec {
            id,
            folder,
            image,
            driver,
            ata,
            driver_hash,
        });
    }
    out
}

/// Sort the profile's host folders into those ready (packed by `pre`, or
/// with an image the record says still holds the folder: a walk of the
/// folder's listing, no file read) and those to pack. A folder `pre` could
/// not pack is left out with its warning.
pub(crate) fn plan_host_folders(
    p: &Profile,
    mut pre: Prepacked,
    warn: &mut Vec<String>,
) -> FolderPlan {
    let mut plan = FolderPlan::default();
    for spec in folder_specs(p, warn) {
        if let Some(i) = pre.done.iter().position(|f| {
            (f.id, &f.folder, &f.image, f.driver)
                == (spec.id, &spec.folder, &spec.image, spec.driver_hash)
        }) {
            plan.ready.push(pre.done.swap_remove(i));
        } else if let Some((_, e)) = pre.failed.iter().find(|(id, _)| *id == spec.id) {
            warn.push(e.clone());
        } else if let Some((f, catalog)) = cached_folder(&spec) {
            if !catalog {
                plan.catalog_now.push(f.id);
            }
            plan.ready.push(f);
        } else {
            plan.todo.push(spec);
        }
    }
    plan
}

/// The host folder disk of `spec` when its image, as the record says,
/// still holds the folder as it is now (`packcache::reusable`), and whether
/// the record gave the catalog of the last agreement.
fn cached_folder(spec: &FolderSpec) -> Option<(FolderDisk, bool)> {
    let listing = packcache::folder_listing(&spec.folder)?;
    let r = packcache::reusable(&spec.image, &spec.folder, listing, spec.driver_hash)?;
    let catalog = r.since.is_some();
    Some((
        FolderDisk {
            id: spec.id,
            folder: spec.folder.clone(),
            image: spec.image.clone(),
            map: r.map,
            since: r.since.unwrap_or_default(),
            listing: Some(listing),
            driver: spec.driver_hash,
            agreed: r.agreed.unwrap_or_else(std::time::SystemTime::now),
        },
        catalog,
    ))
}

/// `p` without its host folder disks: the machine shown while they are
/// packed (it does not run).
pub(crate) fn without_host_folders(p: &Profile) -> Profile {
    let mut q = p.clone();
    let ids: Vec<u8> = q
        .host_folders
        .keys()
        .filter_map(|k| k.parse().ok())
        .collect();
    for id in ids {
        q.set_scsi_disk(id, None);
    }
    q.host_folders.clear();
    q
}

/// The latest modification time (Unix seconds) of `dir` and everything in
/// it: a file added, changed, renamed or removed moves it.
pub(crate) fn newest_change(dir: &Path) -> Option<u64> {
    let secs = |m: &std::fs::Metadata| {
        m.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    };
    let mut newest = secs(&std::fs::metadata(dir).ok()?)?;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let t = if meta.is_dir() {
            newest_change(&entry.path())
        } else {
            secs(&meta)
        };
        newest = newest.max(t.unwrap_or(0));
    }
    Some(newest)
}

/// Whether the file at `path` is a sparse image holding exactly `data`
/// (compared a chunk at a time). A flat file, even with the same bytes, is
/// not: a host folder disk is kept as a sparse image (`write_sparse`).
pub(crate) fn image_holds(path: &Path, data: &[u8]) -> bool {
    let Ok(image) = mac_core::sparse::SparseImage::open(path) else {
        return false;
    };
    if image.len() != data.len() as u64 {
        return false;
    }
    let mut buf = vec![0u8; 1 << 20];
    data.chunks(1 << 20).enumerate().all(|(i, want)| {
        let got = &mut buf[..want.len()];
        image.read_at((i as u64) << 20, got).is_ok() && got == want
    })
}

/// Write `data` (a disk image) to `path` as a sparse image: chunks of
/// zeros (a folder disk's free space) take no room, and the machine uses
/// the file in place instead of reading it into memory. Written beside it
/// and renamed when complete, and on the disk before the Mac starts.
/// `progress` hears the bytes written so far and the total after each
/// megabyte; when it returns false the write stops (`Interrupted`) and the
/// file at `path` is left as it was.
pub(crate) fn write_sparse(
    path: &Path,
    data: &[u8],
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".partial");
    let tmp = PathBuf::from(tmp);
    let total = data.len() as u64;
    let result = (|| {
        let mut image = mac_core::sparse::SparseImage::create(&tmp, total)?;
        for (i, chunk) in data.chunks(1 << 20).enumerate() {
            let at = (i as u64) << 20;
            if !progress(at, total) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    mac_core::hostpack::CANCELLED,
                ));
            }
            // Zeros into an untouched chunk store nothing.
            image.write_at(at, chunk)?;
        }
        image.flush()
    })();
    match result {
        Ok(()) => std::fs::rename(&tmp, path),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A CD-ROM image for a drive, and the audio tracks of the disc when it
/// has any: a cue sheet (`.cue`) gives its data track as 2048-byte blocks
/// and its audio tracks from the files it names; any other file is the
/// data alone.
pub(crate) fn read_cd(path: &Path) -> Result<(Vec<u8>, Option<mac_core::cdda::AudioDisc>), String> {
    if !mac_core::cdda::is_cue(path) {
        return read_file(path).map(|bytes| (bytes, None));
    }
    let disc = mac_core::cdda::load_cue(path)?;
    if disc.data.is_empty() {
        return Err(format!(
            "{}: a disc of audio tracks only (no data track) cannot be mounted yet",
            path.display()
        ));
    }
    Ok((disc.data, Some(disc.audio)))
}

/// A 16-bit PCM WAV file as mono samples (channels averaged) and its rate.
pub(crate) fn read_wav_mono(path: &Path) -> Option<(Vec<i16>, u32)> {
    let b = std::fs::read(path).ok()?;
    if b.len() < 44 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut channels, mut rate, mut bits) = (0usize, 0u32, 0u16);
    let mut pos = 12;
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = b.get(pos + 8..(pos + 8 + len).min(b.len()))?;
        if id == b"fmt " && body.len() >= 16 {
            if u16::from_le_bytes([body[0], body[1]]) != 1 {
                return None;
            }
            channels = usize::from(u16::from_le_bytes([body[2], body[3]]));
            rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" && channels > 0 && bits == 16 {
            let frames = body.len() / (2 * channels);
            let pcm = (0..frames)
                .map(|f| {
                    let sum: i32 = (0..channels)
                        .map(|c| {
                            let i = (f * channels + c) * 2;
                            i32::from(i16::from_le_bytes([body[i], body[i + 1]]))
                        })
                        .sum();
                    (sum / channels as i32) as i16
                })
                .collect();
            return Some((pcm, rate));
        }
        pos += 8 + len + (len & 1);
    }
    None
}

/// The file starts with the sparse-image magic.
/// Apple's ATA driver partitions, from the first disk of the profile that
/// Drive Setup initialized (SCSI ID 0 or 1, the G3's two ATA disks).
pub(crate) fn ata_driver_head(p: &Profile) -> Option<Vec<u8>> {
    [&p.scsi_hd, &p.scsi_hd2]
        .into_iter()
        .flatten()
        .find_map(|path| mac_core::hda::ata_driver_head_of_file(&config::resolve(path)))
}

/// The cards of `[slots.pci]`, each with its expansion ROM (see
/// `config::pci_card_rom`) and, on a SCSI card, its disks
/// (`[slots.pci_scsi]`, sparse images used in place). A card that cannot
/// start is left out with a warning.
fn pci_cards(
    p: &Profile,
    warn: &mut Vec<String>,
) -> Vec<(String, mac_devices::pci::Card, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    for (slot, name) in &p.slots.pci {
        let Some(mut card) = mac_devices::pci::Card::by_name(name) else {
            warn.push(format!("PCI slot {slot}: there is no card {name:?}."));
            continue;
        };
        let rom = match config::pci_card_rom(p, slot) {
            Ok(rom) => rom.map(|(_, bytes)| bytes),
            Err(e) => {
                warn.push(format!("PCI slot {slot}: {e}."));
                continue;
            }
        };
        if let (mac_devices::pci::Card::Anubus(c), Some(size)) = (&mut card, config::anubus_size(p))
        {
            match size {
                Ok((w, h)) if c.start_at(w, h) => {}
                Ok((w, h)) => warn.push(format!(
                    "PCI slot {slot}: the Anubus Virtual Display has no memory for {w}x{h}; it starts at 640x480."
                )),
                Err(e) => warn.push(format!("PCI slot {slot}: {e}; it starts at 640x480.")),
            }
        }
        if let mac_devices::pci::Card::Anubus(c) = &mut card {
            c.set_3d(config::anubus_3d(p));
            c.set_3d_texture_memory(config::anubus_3d_texture_mb(p));
            c.set_3d_pair(config::anubus_3d_pair(p));
        }
        match (&mut card, config::voodoo2_raster_wanted(p)) {
            (mac_devices::pci::Card::Voodoo2(v), Some(b)) => v.choose_raster(b),
            (mac_devices::pci::Card::Anubus(c), Some(b)) => {
                if let Some(v) = c.engine_mut() {
                    v.choose_raster(b);
                }
            }
            (mac_devices::pci::Card::Vsa(c), Some(b)) => c.choose_raster(b),
            _ => {}
        }
        if let Some(scsi) = card.scsi() {
            for (id, path) in p.slots.pci_scsi.get(slot).into_iter().flatten() {
                let Ok(id) = id.parse::<u8>() else { continue };
                let file = config::resolve(path);
                match mac_core::sparse::SparseImage::open(&file) {
                    Ok(img) => scsi
                        .targets
                        .attach_store(id, mac_core::sparse::DiskStore::Sparse(img)),
                    Err(e) => warn.push(format!(
                        "PCI slot {slot}, SCSI ID {id}: {}: {e}",
                        file.display()
                    )),
                }
            }
        }
        out.push((slot.clone(), card, rom));
    }
    out
}

/// Flat disk images at least this large get the Drives page's hint to
/// convert them (`large_flat_disk`).
pub(crate) const LARGE_FLAT_DISK: u64 = 256 << 20;

/// The size of the disk image at `path` if it is a flat (raw) file of at
/// least [`LARGE_FLAT_DISK`] bytes: one the machine reads whole into memory
/// at every build and writes back on flush, where a sparse copy would be
/// used in place.
pub(crate) fn large_flat_disk(path: &Path) -> Option<u64> {
    let len = std::fs::metadata(path).ok()?.len();
    (len >= LARGE_FLAT_DISK && !is_sparse_image(path)).then_some(len)
}

pub(crate) fn is_sparse_image(path: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && &magic == b"MCSPARSE"
}

/// The Power Macintosh 8500's VRAM in MB (`[video] vram_kb`: 0 or 2048 is
/// the standard 2 MB, 4096 both banks); `None` for another amount.
pub(crate) fn pm8500_vram_mb(p: &Profile) -> Option<usize> {
    match p.video.vram_kb {
        0 | 2048 => Some(2),
        4096 => Some(4),
        _ => None,
    }
}

/// The Power Macintosh 8500's ROM, RAM, monitor and VRAM, as the builder
/// takes them.
pub(crate) fn check_pm8500(p: &Profile, rom: &[u8]) -> Result<(), String> {
    if rom.len() != ppc_tnt::ROM_SIZE {
        return Err(format!(
            "{}: the Power Macintosh 8500 needs its 4 MB ROM (96CD923D or 9630C68B)",
            p.rom_path().display()
        ));
    }
    let mb = p.ram_kb / 1024;
    if !p.ram_kb.is_multiple_of(1024) || !crate::pm8500::RAM_MB.contains(&(mb as u32)) {
        return Err(format!(
            "Power Macintosh 8500 RAM must be one of {} MB",
            crate::pm8500::RAM_MB.map(|m| m.to_string()).join(", ")
        ));
    }
    if crate::pm8500::monitor_for(p.video.width, p.video.height).is_none() {
        return Err(format!(
            "the 8500's Control video drives the 12\" (512x384), 13\" (640x480) and 17\" (832x624) monitors here, not {}x{}",
            p.video.width, p.video.height
        ));
    }
    if pm8500_vram_mb(p).is_none() {
        return Err("Power Macintosh 8500 video RAM must be 2 or 4 MB".into());
    }
    Ok(())
}

/// The NuBus Power Macintoshes' ROM, RAM and monitor, as the builder takes
/// them.
pub(crate) fn check_pdm(p: &Profile, rom: &[u8]) -> Result<(), String> {
    let name = config::model_info(&p.model).map_or("Power Macintosh", |m| m.name);
    if rom.len() != ppc_pdm::ROM_SIZE {
        return Err(format!(
            "{}: the {name} needs its 4 MB ROM (9FEB69B3)",
            p.rom_path().display()
        ));
    }
    let mb = p.ram_kb / 1024;
    let sizes = crate::pdm::model_for(&p.model).map_or(&[][..], crate::pdm::ram_mb);
    if !p.ram_kb.is_multiple_of(1024) || !sizes.contains(&(mb as u32)) {
        let list: Vec<String> = sizes.iter().map(|m| m.to_string()).collect();
        return Err(format!("{name} RAM must be one of {} MB", list.join(", ")));
    }
    if !matches!((p.video.width, p.video.height), (0, 0) | (640, 480)) {
        return Err(format!(
            "the {name}'s on-board video drives the 13\" display (640x480) here, not {}x{}",
            p.video.width, p.video.height
        ));
    }
    Ok(())
}

/// Build a machine from a profile. Media that cannot be loaded are skipped
/// and described in the returned warnings; a missing ROM is an error.
/// The LC III's monitor (`mac_classic::mac2::sonora_monitor`) for the
/// profile's screen size (none set: the 13-inch, 640x480); `None` for a size
/// it has no monitor for, and for the other models.
pub(crate) fn lciii_monitor(p: &Profile) -> Option<u8> {
    if p.model != "lciii" {
        return None;
    }
    let (w, h) = match (p.video.width, p.video.height) {
        (0, 0) => (640, 480),
        size => size,
    };
    mac_classic::mac2::sonora_monitor::for_size(w, h)
}

/// The LC II's monitor (`mac_classic::mac2::v8_monitor`) for the profile's
/// screen size (none set: the 13-inch, 640x480); `None` for a size it has
/// no monitor for, and for the other models.
pub(crate) fn lcii_monitor(p: &Profile) -> Option<u8> {
    if p.model != "lcii" {
        return None;
    }
    let (w, h) = match (p.video.width, p.video.height) {
        (0, 0) => (640, 480),
        size => size,
    };
    mac_classic::mac2::v8_monitor::for_size(w, h)
}

/// Build a machine from a profile, packing its host folders first where
/// their images do not hold them (`packcache`): this waits for the packing,
/// which the app does not (see [`begin_build`]): the tests' build.
#[cfg(test)]
pub(crate) fn build_machine(p: &Profile) -> Result<(Mac, Media, Vec<String>), String> {
    let mut warn = Vec::new();
    let mut plan = plan_host_folders(p, Prepacked::default(), &mut warn);
    for spec in std::mem::take(&mut plan.todo) {
        match crate::packjob::pack_folder(&spec, &mut |_| true) {
            Ok(f) => plan.ready.push(f),
            Err(e) => warn.push(e),
        }
    }
    finish_build(p, plan, warn)
}

/// What [`begin_build`] made.
pub(crate) enum Begun {
    /// The machine, ready.
    Built(Mac, Media, Vec<String>),
    /// Host folders must be packed first: a machine without them to show
    /// (it is not to run), and the folders for a `packjob::PackJob`. Once
    /// they are packed, the build is made again with them (`Prepacked`).
    Packing {
        mac: Mac,
        media: Media,
        todo: Vec<FolderSpec>,
    },
}

/// Build a machine from a profile without packing a host folder: the
/// machine when every host folder's image is ready (or `pre` packed it),
/// else a stand-in and the folders to pack.
pub(crate) fn begin_build(p: &Profile, pre: Prepacked) -> Result<Begun, String> {
    let mut warn = Vec::new();
    let mut plan = plan_host_folders(p, pre, &mut warn);
    if plan.todo.is_empty() {
        let (mac, media, warn) = finish_build(p, plan, warn)?;
        return Ok(Begun::Built(mac, media, warn));
    }
    let (mac, media, _) = build_machine_inner(&without_host_folders(p))?;
    Ok(Begun::Packing {
        mac,
        media,
        todo: std::mem::take(&mut plan.todo),
    })
}

/// The machine with the host folders of `plan` (all ready).
fn finish_build(
    p: &Profile,
    plan: FolderPlan,
    folder_warn: Vec<String>,
) -> Result<(Mac, Media, Vec<String>), String> {
    let (mac, mut media, mut warn) = build_machine_inner(p)?;
    media.folders = plan.ready;
    // The catalogs as the Mac starts where no record kept the last
    // agreement's: the first sync reads only what it changes from here.
    for f in &mut media.folders {
        if plan.catalog_now.contains(&f.id) {
            if let Ok(since) = folder_volume(&mac, f, mac_core::hostpack::snapshot) {
                f.since = since;
            }
        }
    }
    warn.extend(folder_warn);
    Ok((mac, media, warn))
}

pub(crate) fn build_machine_inner(p: &Profile) -> Result<(Mac, Media, Vec<String>), String> {
    // A model that is not emulated is refused with what is missing, and a
    // boot volume whose system the model cannot start fails here (not as
    // a hang or a sad Mac).
    if !config::model_info(&p.model).is_some_and(|m| m.available) {
        let name = config::model_info(&p.model).map_or(p.model.as_str(), |m| m.name);
        let why = config::not_emulated_why(&p.model).unwrap_or("its logic board is not modelled");
        return Err(format!("The {name} is not emulated yet: {why}."));
    }
    compat::preflight(p)?;
    let rom = read_file(&p.rom_path()).map_err(|e| format!("cannot read the ROM: {e}"))?;
    if p.is_g3() {
        return build_g3(p, &rom);
    }
    if p.is_g4() {
        return build_g4(p, &rom);
    }
    if p.is_pm8500() || p.is_pdm() {
        // (Its ROM, RAM, monitor and video RAM are checked below.)
    } else if p.is_mac128k() {
        if rom.len() != 0x1_0000 {
            return Err(format!(
                "{}: the Macintosh 128K and 512K need their 64 KB ROM",
                p.rom_path().display()
            ));
        }
    } else if p.is_macplus() {
        if rom.len() != 0x2_0000 {
            return Err(format!(
                "{}: the Macintosh Plus needs its 128 KB ROM",
                p.rom_path().display()
            ));
        }
    } else if !matches!(rom.len(), 0x4_0000 | 0x8_0000 | 0x10_0000) {
        return Err(format!(
            "{}: not a 256 KB, 512 KB or 1 MB ROM",
            p.rom_path().display()
        ));
    }
    if p.is_pm8500() {
        check_pm8500(p, &rom)?;
    } else if p.is_pdm() {
        check_pdm(p, &rom)?;
    } else if p.is_quadra950() {
        // The 950's own ROM tells the machine by its board ID; the 700/900
        // ROM takes another record for that ID.
        if rom.len() != 0x10_0000 || rom[..4] != [0x3D, 0xC2, 0x78, 0x23] {
            return Err("the Macintosh Quadra 950 needs its 1 MB ROM (3DC27823)".into());
        }
        if !p.ram_kb.is_power_of_two() || !(4096..=262_144).contains(&p.ram_kb) {
            return Err("Quadra 950 RAM must be 4, 8, 16, 32, 64, 128 or 256 MB".into());
        }
    } else if p.is_quadra900() {
        if rom.len() != 0x10_0000 {
            return Err("the Macintosh Quadra 900 needs its 1 MB ROM (420DBFF3)".into());
        }
        if !p.ram_kb.is_power_of_two() || !(4096..=262_144).contains(&p.ram_kb) {
            return Err("Quadra 900 RAM must be 4, 8, 16, 32, 64, 128 or 256 MB".into());
        }
    } else if let Some(w) = p.wombat() {
        if rom.len() != 0x10_0000 {
            return Err(format!("the {} needs its 1 MB ROM (F1ACAD13)", w.name()));
        }
        if !p.ram_kb.is_multiple_of(1024)
            || mac_classic::quadra700::wombat_banks(w, p.ram_kb * 1024).is_none()
        {
            return Err(format!(
                "{} RAM must be {} MB on the board plus up to {} SIMMs of 4, 8, 16 or 32 MB ({} to {} MB)",
                w.name(),
                w.onboard() >> 20,
                w.simm_slots(),
                w.onboard() >> 20,
                w.max_ram() >> 20
            ));
        }
    } else if p.is_quadra() {
        if rom.len() != 0x10_0000 {
            return Err("the Macintosh Quadra 700 needs its 1 MB ROM".into());
        }
        if !matches!(p.ram_kb, 4096 | 8192 | 16384 | 69632) {
            return Err("Quadra 700 RAM must be 4, 8, 16 or 68 MB".into());
        }
    } else if p.is_lc580() {
        if rom.len() != 0x10_0000 || rom[..4] != [0x06, 0x68, 0x42, 0x14] {
            return Err("the Macintosh LC 580 needs its 1 MB ROM (06684214)".into());
        }
        if !matches!(p.ram_kb, 4096 | 8192 | 16384 | 32768) {
            return Err("LC 580 RAM must be 4, 8, 16 or 32 MB".into());
        }
    } else if p.is_iici() {
        if rom.len() != 0x8_0000 {
            return Err("the Macintosh IIci needs its 512 KB ROM".into());
        }
        if !p.ram_kb.is_multiple_of(1024) || !(1024..=128 * 1024).contains(&p.ram_kb) {
            return Err("IIci RAM must be a whole number of MB, 1 to 128".into());
        }
    } else if p.model == "iisi" {
        if rom.len() != 0x8_0000 {
            return Err("the Macintosh IIsi needs its 512 KB ROM (36B7FB6C)".into());
        }
        if !p.ram_kb.is_multiple_of(1024) || !(2048..=64 * 1024).contains(&p.ram_kb) {
            return Err("IIsi RAM must be a whole number of MB, 2 to 64".into());
        }
    } else if p.model == "classicii" {
        if rom.len() != 0x8_0000 {
            return Err("the Macintosh Classic II needs its 512 KB ROM (3193670E)".into());
        }
        if !p.ram_kb.is_multiple_of(1024)
            || !mac_classic::mac2::CLASSIC_II_RAM_MB.contains(&((p.ram_kb / 1024) as u32))
        {
            return Err(format!(
                "Classic II RAM must be one of {} MB",
                mac_classic::mac2::CLASSIC_II_RAM_MB
                    .map(|m| m.to_string())
                    .join(", ")
            ));
        }
    } else if p.model == "lcii" {
        if rom.len() != 0x8_0000 || rom[..4] != [0x35, 0xC2, 0x8F, 0x5F] {
            return Err("the Macintosh LC II needs its 512 KB ROM (35C28F5F)".into());
        }
        if !p.ram_kb.is_multiple_of(1024)
            || !mac_classic::mac2::LC_II_RAM_MB.contains(&((p.ram_kb / 1024) as u32))
        {
            return Err(format!(
                "LC II RAM must be one of {} MB",
                mac_classic::mac2::LC_II_RAM_MB
                    .map(|m| m.to_string())
                    .join(", ")
            ));
        }
        if lcii_monitor(p).is_none() {
            return Err(format!(
                "the LC II's video drives 512x384 or 640x480 monitors, not {}x{}",
                p.video.width, p.video.height
            ));
        }
    } else if p.model == "lciii" {
        if rom.len() != 0x10_0000 || rom[..4] != [0xEC, 0xBB, 0xC4, 0x1C] {
            return Err("the Macintosh LC III needs its 1 MB ROM (ECBBC41C)".into());
        }
        if !p.ram_kb.is_multiple_of(1024)
            || !mac_classic::mac2::LC_III_RAM_MB.contains(&((p.ram_kb / 1024) as u32))
        {
            return Err(format!(
                "LC III RAM must be one of {} MB",
                mac_classic::mac2::LC_III_RAM_MB
                    .map(|m| m.to_string())
                    .join(", ")
            ));
        }
        if lciii_monitor(p).is_none() {
            return Err(format!(
                "the LC III's video drives 512x384, 640x480, 640x870 or 832x624 monitors, not {}x{}",
                p.video.width, p.video.height
            ));
        }
    } else if let Some(board) = p.mac2_board() {
        let name = config::model_info(&p.model).map_or("this Macintosh", |m| m.name);
        if rom.len() != board.rom_size() {
            return Err(format!("the {name} needs its 256 KB ROM (97221136)"));
        }
        if !mac_classic::mac2::Board::RAM_MB.contains(&((p.ram_kb / 1024) as u32))
            || !p.ram_kb.is_multiple_of(1024)
        {
            return Err(format!(
                "{name} RAM must be one of {} MB",
                mac_classic::mac2::Board::RAM_MB
                    .map(|m| m.to_string())
                    .join(", ")
            ));
        }
    } else if p.is_macplus() || p.model == "sefdhd" {
        if !matches!(p.ram_kb, 1024 | 2048 | 2560 | 4096) {
            let name = if p.is_macplus() {
                "Macintosh Plus"
            } else {
                "Macintosh SE FDHD"
            };
            return Err(format!("{name} RAM must be 1, 2, 2.5 or 4 MB"));
        }
    } else if !p.ram_kb.is_power_of_two() || p.ram_kb > 4096 {
        return Err("RAM must be 1024, 2048 or 4096 KB".into());
    }
    let mut early_warn = Vec::new();
    let report = mac_core::rom_db::check(Some(&p.model), &rom);
    if !report.status.usable() && report.status != mac_core::rom_db::RomStatus::Unrecognized {
        early_warn.push(format!(
            "ROM check ({}): {} Header {:08X}, CRC32 {:08X}.",
            report.status.label(),
            report.detail,
            report.header.unwrap_or(0),
            report.crc32.unwrap_or(0)
        ));
    }
    let mut mac = if p.is_pm8500() {
        let monitor = crate::pm8500::monitor_for(p.video.width, p.video.height)
            .unwrap_or(ppc_tnt::control::Monitor::HIRES_13);
        let m = crate::pm8500::TntMachine::new(
            &rom,
            p.ram_kb / 1024,
            pm8500_vram_mb(p).unwrap_or(2),
            monitor,
        )
        .ok_or("the Power Macintosh 8500 needs its 4 MB ROM")?;
        Mac::Tnt(Box::new(m))
    } else if let Some(model) = crate::pdm::model_for(&p.model) {
        let m = crate::pdm::PdmMachine::new(&rom, model, p.ram_kb / 1024)
            .ok_or("the Power Macintosh needs its 4 MB ROM")?;
        Mac::Pdm(Box::new(m))
    } else if p.is_quadra950() {
        Mac::Quadra(Box::new(mac_classic::quadra700::Quadra700::new_quadra950(
            rom,
            p.ram_kb * 1024,
        )))
    } else if p.is_quadra900() {
        Mac::Quadra(Box::new(mac_classic::quadra700::Quadra700::new_quadra900(
            rom,
            p.ram_kb * 1024,
        )))
    } else if let Some(w) = p.wombat() {
        let mut m = mac_classic::quadra700::Quadra700::new_wombat(rom, p.ram_kb * 1024, w);
        // The built-in Sonic Ethernet, joined to the host's network.
        if p.network.ethernet {
            m.nat = Some(mac_devices::slirp::Nat::new());
        }
        Mac::Quadra(Box::new(m))
    } else if p.is_quadra() {
        Mac::Quadra(Box::new(mac_classic::quadra700::Quadra700::new(
            rom,
            p.ram_kb * 1024,
        )))
    } else if p.is_lc580() {
        Mac::Lc580(Box::new(mac_classic::q630::Quadra630::new_lc580(
            rom,
            p.ram_kb * 1024,
        )))
    } else if let Some(board) = p.mac2_board() {
        let mut m = mac_classic::mac2::MacIIci::new_board(board, rom, p.ram_kb * 1024);
        // The LC III's monitor, by its sense code, before the ROM reads it.
        if let Some(code) = lciii_monitor(p) {
            m.set_sonora_monitor(code);
        }
        // The LC II's, likewise.
        if let Some(code) = lcii_monitor(p) {
            m.set_v8_monitor(code);
        }
        Mac::Iici(Box::new(m))
    } else {
        Mac::Compact(Box::new(mac_classic::Mac68k::new(
            p.model(),
            rom,
            p.ram_kb * 1024,
        )))
    };
    if let Mac::Quadra(m) = &mut mac {
        // The video card's 2D engine (Display tab; `[video] no_accel`).
        m.accel = !p.video.no_accel;
        // The processor clock (CPU tab; `cpu_boost`), offered on the 700
        // only: the 900's and 950's IOPs and Egret are timed against the
        // real clock.
        m.cpu_boost = if p.is_quadra900() {
            1
        } else {
            p.cpu_boost.clamp(1, 4)
        };
        // The Quadra's start-up chime is hardware-compressed; a recording in
        // sounds/quadra_chime.wav (not shipped) stands in for it.
        if let Some((pcm, rate)) =
            read_wav_mono(&config::repo_root().join("sounds/quadra_chime.wav"))
        {
            m.bus.asc.set_startup_chime(&pcm, rate);
        }
        for (slot, card) in &p.slots.nubus {
            let vram = config::card_vram_kb(&p.video);
            if !m.install_card_sized(slot, card, vram, config::card_size(&p.video)) {
                early_warn.push(format!("NuBus slot ${slot}: cannot use {card:?} here."));
            }
        }
        // Asked for: the on-board video keeps its monitor beside the card.
        if config::nubus_video_card(p) && config::nubus_onboard_video(p) {
            m.keep_onboard_video();
        }
    }
    if let Mac::Iici(m) = &mut mac {
        for (slot, card) in &p.slots.nubus {
            let vram = config::card_vram_kb(&p.video);
            if !m.install_card_sized(slot, card, vram, config::card_size(&p.video)) {
                early_warn.push(format!("NuBus slot ${slot}: cannot use {card:?} here."));
            }
        }
        // Asked for: the on-board video keeps its monitor beside the card.
        if config::nubus_video_card(p) && config::nubus_onboard_video(p) {
            m.keep_onboard_video();
        }
    }
    mac.connect_external_drive();
    // The guest's clock starts at the host's local time (the Mac clock chip
    // keeps local time), so new files get real dates.
    mac.set_clock_unix(local_unix_now());
    // Control Panel settings persist between sessions.
    if let Some(pram) = config::load_pram(&p.model) {
        mac.set_pram(&pram);
    }
    set_host_time_zone(&mut mac);
    let mut media = Media::default();
    let mut warn = early_warn;

    let hard_disk = (0..7).any(|id| p.scsi_disk(id).is_some());
    let mut unread = Vec::new();
    let mut floppy =
        |slot: usize, path: &str, mac: &mut Mac, media: &mut Media| -> Result<(), String> {
            let path = config::resolve(path);
            let bytes = read_file(&path)?;
            let disk = mac_core::DiskImage::from_bytes(&bytes)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            // A disk in the internal drive at power-on that is not a
            // startup disk is ejected by the ROM (a real Mac does the same):
            // while a hard disk starts the machine, it goes in once the
            // Finder runs, like the external drive's disk.
            let ok = if slot == 0 && (disk.is_startup_disk() || !hard_disk) {
                mac.mount_floppy(bytes.clone(), false)
            } else if slot == 0 {
                mac.queue_floppy1(bytes.clone())
            } else {
                mac.queue_floppy2(bytes.clone())
            };
            if !ok {
                return Err(floppy_refused(p, &path, disk.data.len()));
            }
            if let Some(text) = unread_format(p, &path, &disk.data) {
                unread.push(text);
            }
            media.floppy[slot] = Some(Tracked {
                path,
                hash: config::fnv(&disk.data),
                chunks: Vec::new(),
                raw: disk.data.len() == bytes.len(),
                offset: 0,
                len: disk.data.len(),
            });
            Ok(())
        };
    for (slot, path) in [(0, &p.floppy1), (1, &p.floppy2)] {
        if let Some(path) = path {
            if let Err(e) = floppy(slot, path, &mut mac, &mut media) {
                warn.push(e);
            }
        }
    }
    warn.append(&mut unread);

    // The LC 580's internal ATA disk: raw images are read whole and written
    // back like the SCSI disks (under `ATA_HD_ID`), sparse ones used in place.
    if let (Some(path), Mac::Lc580(m)) = (&p.ata_hd, &mut mac) {
        match open_ata_disk(ATA_HD_ID, path, &mut media) {
            Ok(AtaImage::Sparse(image)) => m.attach_ata_sparse_disk(0, image),
            Ok(AtaImage::Flat(bytes)) => m.attach_ata_disk(0, bytes),
            Err(e) => warn.push(e),
        }
    }
    attach_scsi_disks(&mut mac, p, |_| true, &mut media, &mut warn);
    let driver = read_file(&p.driver_path()).ok();
    // CD-ROM images: read-only, so nothing is written back.
    for (id, path) in p.scsi_cds() {
        let path = config::resolve(&path);
        match read_cd(&path) {
            Ok((bytes, audio)) => {
                mac.scsi_mut()
                    .attach_cdrom(id, cd_image(bytes, driver.as_deref()));
                mac.scsi_mut().set_cd_audio(id, audio);
            }
            Err(e) => warn.push(e),
        }
    }
    // A CD-ROM drive is always there, empty if the configuration has no
    // disc for it, so a disc can go in while the Mac runs (its Apple CD-ROM
    // software finds the drive at start-up and then watches it).
    if p.scsi_disk(CD_DRIVE_ID).is_none() && !mac.scsi().is_cdrom(CD_DRIVE_ID) {
        mac.scsi_mut().attach_empty_cdrom(CD_DRIVE_ID);
    }
    if let Mac::Pdm(m) = &mut mac {
        // The 8100's external bus (Curio's): the IDs the profile puts
        // there move from the internal bus, where everything went.
        for &id in &p.scsi_external {
            m.move_to_external(id);
        }
    }
    if let Mac::Tnt(m) = &mut mac {
        // The 8500's second bus: the IDs the profile puts there move from
        // the internal bus, where the code above attached everything.
        for &id in &p.scsi_external {
            m.move_to_external(id);
        }
        // Open Firmware's variables and the extended PRAM from the last
        // session: the NVRAM image wins over the PRAM file loaded above.
        if let Ok(image) = std::fs::read(config::pm8500_nvram_path()) {
            m.load_nvram_image(&image);
        }
    }
    // The start-up disk chosen in the profile, over the guest's choice
    // (last: the Macs with two buses look where the disk is).
    if let Some(id) = p.startup_scsi_id.filter(|id| *id <= 6) {
        mac.set_startup_scsi_id(id);
    }
    Ok((mac, media, warn))
}

/// Attach the profile's SCSI hard disks at the IDs `ids` accepts to the
/// machine's bus (`Mac::scsi_mut`): a sparse image in place, a flat one read
/// whole, wrapped with the Apple SCSI driver when it is a bare volume, and
/// tracked in `media` for writing back.
fn attach_scsi_disks(
    mac: &mut Mac,
    p: &Profile,
    ids: impl Fn(u8) -> bool,
    media: &mut Media,
    warn: &mut Vec<String>,
) {
    let driver = read_file(&p.driver_path()).ok();
    for (id, path) in p.scsi_disks().into_iter().filter(|(id, _)| ids(*id)) {
        let path = config::resolve(&path);
        // A sparse image is used in place: nothing is read up front and
        // nothing needs writing back (the file is the disk).
        if is_sparse_image(&path) {
            match mac_core::sparse::SparseImage::open(&path) {
                Ok(img) => mac
                    .scsi_mut()
                    .attach_store(id, mac_core::sparse::DiskStore::Sparse(img)),
                Err(e) => warn.push(format!("{}: {e}", path.display())),
            }
            continue;
        }
        let result = read_file(&path).and_then(|bytes| {
            let partitioned = mac_core::hda::is_partitioned(&bytes);
            let plain =
                mac_core::DiskImage::from_bytes(&bytes).is_ok_and(|d| d.data.len() == bytes.len());
            let img =
                mac_core::hda::ensure_partitioned(&bytes, driver.as_deref()).map_err(|e| {
                    format!(
                        "{}: {e} (SCSI driver: {})",
                        path.display(),
                        p.driver_path().display()
                    )
                })?;
            // Where the file's bytes live inside the attached disk.
            let offset = if partitioned {
                0
            } else {
                mac_core::hda::wrapped_hfs_offset(driver.as_ref().map_or(0, Vec::len))
            };
            Ok((img, Tracked::disk(path.clone(), &bytes, plain, offset)))
        });
        match result {
            Ok((img, tracked)) => {
                mac.attach_scsi_disk(id, img);
                media.hd.push((id, tracked));
            }
            Err(e) => warn.push(e),
        }
    }
}

/// A hard disk image file as an ATA drive takes it.
enum AtaImage {
    /// A sparse image is the disk itself: used in place, nothing is read up
    /// front and nothing needs writing back (read as a raw image, the guest
    /// would get the container file).
    Sparse(mac_core::sparse::SparseImage),
    /// A flat image, read whole.
    Flat(Vec<u8>),
}

/// Open the profile's image `path` for the ATA disk kept under `id` in
/// `media`: what the guest writes to a flat image is written back to the
/// file on eject, restart and quit, like the SCSI disks.
fn open_ata_disk(id: u8, path: &str, media: &mut Media) -> Result<AtaImage, String> {
    let path = config::resolve(path);
    if is_sparse_image(&path) {
        return mac_core::sparse::SparseImage::open(&path)
            .map(AtaImage::Sparse)
            .map_err(|e| format!("{}: {e}", path.display()));
    }
    let bytes = read_file(&path)?;
    media.hd.push((id, Tracked::disk(path, &bytes, true, 0)));
    Ok(AtaImage::Flat(bytes))
}

/// What the panel's Apply can do to a running Mac without restarting it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct LiveEdits {
    /// (floppy slot, image to insert or `None` to eject).
    pub(crate) floppies: Vec<(usize, Option<String>)>,
    /// (SCSI ID, disc to insert or `None` to eject).
    pub(crate) cds: Vec<(u8, Option<String>)>,
    /// The timing log's setting (`[advanced] timing_log`, `timing_log_path`)
    /// when it changed: taken at once, the Mac keeps running.
    pub(crate) timing: Option<(bool, String)>,
    /// The Voodoo2 rasteriser's setting (`[slots] voodoo2_raster`) when it
    /// changed: the running cards switch at once.
    pub(crate) raster: Option<String>,
    /// The Radeon 7500's 3D setting (`[slots] radeon_3d`) when it changed:
    /// the running card switches at once.
    pub(crate) radeon_3d: Option<String>,
    /// The configuration's name and description when either changed.
    pub(crate) label: Option<(String, String)>,
    /// The settings the application itself uses (window, scale, mouse,
    /// keyboard, speed, start-up pacing, printers, LocalTalk) when any
    /// changed: taken at once.
    pub(crate) host: Option<HostSettings>,
}

/// The settings of a profile that belong to the application, not to the
/// emulated hardware: a running Mac takes them at once.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HostSettings {
    pub(crate) scale: String,
    pub(crate) crt: String,
    pub(crate) sharp: bool,
    pub(crate) nearest: bool,
    pub(crate) pointer_follows_scale: bool,
    pub(crate) window_mode: String,
    pub(crate) status_bar: bool,
    pub(crate) mouse_sensitivity: f64,
    pub(crate) alt_command: bool,
    pub(crate) speed: u32,
    pub(crate) fast_boot: bool,
    pub(crate) skip_chime: bool,
    pub(crate) fast_floppy: bool,
    pub(crate) printer: bool,
    pub(crate) localtalk: bool,
    pub(crate) localtalk_port: u16,
    pub(crate) laserwriter: bool,
    pub(crate) modem_link: String,
    pub(crate) printer_link: String,
    /// Sound output to the host (`[audio] enabled`): off, the host hears
    /// silence; the Mac's own sound goes on (and into a recording).
    pub(crate) sound: bool,
}

impl HostSettings {
    pub(crate) fn of(p: &Profile) -> HostSettings {
        HostSettings {
            scale: p.scale.clone(),
            crt: p.crt.clone(),
            sharp: p.sharp,
            nearest: p.nearest,
            pointer_follows_scale: p.pointer_follows_scale,
            window_mode: p.window_mode.clone(),
            status_bar: p.status_bar,
            mouse_sensitivity: p.mouse_sensitivity,
            alt_command: p.alt_command,
            speed: p.speed,
            fast_boot: p.fast_boot,
            skip_chime: p.skip_chime,
            fast_floppy: p.fast_floppy,
            printer: p.printer,
            localtalk: p.localtalk,
            localtalk_port: p.localtalk_port,
            laserwriter: p.laserwriter,
            modem_link: p.network.modem_link.clone(),
            printer_link: p.network.printer_link.clone(),
            sound: p.audio.enabled,
        }
    }

    pub(crate) fn set(&self, p: &mut Profile) {
        p.scale.clone_from(&self.scale);
        p.crt.clone_from(&self.crt);
        p.sharp = self.sharp;
        p.nearest = self.nearest;
        p.pointer_follows_scale = self.pointer_follows_scale;
        p.window_mode.clone_from(&self.window_mode);
        p.status_bar = self.status_bar;
        p.mouse_sensitivity = self.mouse_sensitivity;
        p.alt_command = self.alt_command;
        p.speed = self.speed;
        p.fast_boot = self.fast_boot;
        p.skip_chime = self.skip_chime;
        p.fast_floppy = self.fast_floppy;
        p.printer = self.printer;
        p.localtalk = self.localtalk;
        p.localtalk_port = self.localtalk_port;
        p.laserwriter = self.laserwriter;
        p.network.modem_link.clone_from(&self.modem_link);
        p.network.printer_link.clone_from(&self.printer_link);
        p.audio.enabled = self.sound;
    }
}

/// Split the edits that take `cur` to `new`: what a running Mac takes at
/// once (floppy disks, a disc in a drive for which `cd_live` holds, the
/// timing log, the Voodoo2's rasteriser, the name, the application's own
/// settings), and `cur` with those taken: when it still differs from
/// `new`, the rest waits for a cold reboot. When the model changes, the
/// disks are for the new Mac and wait with it: its drives may read what the
/// running one's do not.
pub(crate) fn split_edits(
    cur: &Profile,
    new: &Profile,
    cd_live: impl Fn(u8) -> bool,
) -> (LiveEdits, Profile) {
    // `rest` is `new` with the live edits undone (as `cur` has them).
    let mut rest = new.clone();
    let mut edits = LiveEdits::default();
    let same_mac = new.model == cur.model;
    for (slot, (n, o)) in [(&new.floppy1, &cur.floppy1), (&new.floppy2, &cur.floppy2)]
        .into_iter()
        .enumerate()
    {
        if n != o && same_mac {
            edits.floppies.push((slot, n.clone()));
        }
    }
    if same_mac {
        rest.floppy1.clone_from(&cur.floppy1);
        rest.floppy2.clone_from(&cur.floppy2);
    }
    for id in 0u8..7 {
        let key = id.to_string();
        let (n, o) = (new.scsi_cd.get(&key), cur.scsi_cd.get(&key));
        if n != o && same_mac && cd_live(id) {
            edits.cds.push((id, n.cloned()));
            match o {
                Some(v) => rest.scsi_cd.insert(key, v.clone()),
                None => rest.scsi_cd.remove(&key),
            };
        }
    }
    let (n, o) = (&new.advanced, &cur.advanced);
    if (n.timing_log, &n.timing_log_path) != (o.timing_log, &o.timing_log_path) {
        edits.timing = Some((n.timing_log, n.timing_log_path.clone()));
        rest.advanced.timing_log = o.timing_log;
        rest.advanced.timing_log_path.clone_from(&o.timing_log_path);
    }
    if new.slots.voodoo2_raster != cur.slots.voodoo2_raster {
        edits.raster = Some(new.slots.voodoo2_raster.clone());
        rest.slots
            .voodoo2_raster
            .clone_from(&cur.slots.voodoo2_raster);
    }
    if new.slots.radeon_3d != cur.slots.radeon_3d {
        edits.radeon_3d = Some(new.slots.radeon_3d.clone());
        rest.slots.radeon_3d.clone_from(&cur.slots.radeon_3d);
    }
    if (&new.name, &new.description) != (&cur.name, &cur.description) {
        edits.label = Some((new.name.clone(), new.description.clone()));
        rest.name.clone_from(&cur.name);
        rest.description.clone_from(&cur.description);
    }
    let host = HostSettings::of(new);
    if host != HostSettings::of(cur) {
        edits.host = Some(host);
        HostSettings::of(cur).set(&mut rest);
    }
    (edits, rest)
}

/// The edits that take `cur` to `new` if all of them can be made while the
/// Mac runs ([`split_edits`]); `None` when anything else differs (it needs
/// a cold reboot).
#[cfg(test)]
pub(crate) fn live_edits(
    cur: &Profile,
    new: &Profile,
    cd_live: impl Fn(u8) -> bool,
) -> Option<LiveEdits> {
    let (edits, rest) = split_edits(cur, new, cd_live);
    (rest == *cur).then_some(edits)
}

/// Where the settings that need a cold reboot differ between the running
/// configuration and the one shown: the F12 window marks those pages with
/// `*` and shows the cold-reboot note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColdSections {
    /// Model, processor, memory, ROM, FPU, the G4's preset and CPU card.
    pub(crate) cpu: bool,
    /// Hard disks, the shared folder, the SCSI driver, the start-up disk.
    pub(crate) drives: bool,
    /// A disc in a CD-ROM drive the running Mac does not watch.
    pub(crate) media: bool,
    /// Expansion cards.
    pub(crate) slots: bool,
    /// The screen (video card size and depth).
    pub(crate) display: bool,
    /// Sound and Ethernet.
    pub(crate) sound: bool,
    /// The Advanced page (JIT and the other expert settings).
    pub(crate) advanced: bool,
}

impl ColdSections {
    pub(crate) fn any(&self) -> bool {
        self.cpu
            || self.drives
            || self.media
            || self.slots
            || self.display
            || self.sound
            || self.advanced
    }
}

/// What in `new` waits for a cold reboot of a Mac running `cur`.
pub(crate) fn cold_sections(
    cur: &Profile,
    new: &Profile,
    cd_live: impl Fn(u8) -> bool,
) -> ColdSections {
    let (_, rest) = split_edits(cur, new, cd_live);
    // A section differs when taking only its fields from `rest` changes
    // `cur`.
    let differs = |take: &dyn Fn(&mut Profile, &Profile)| {
        let mut p = cur.clone();
        take(&mut p, &rest);
        p != *cur
    };
    let mut c = ColdSections {
        cpu: differs(&|p, r| {
            p.model.clone_from(&r.model);
            p.ram_kb = r.ram_kb;
            p.rom.clone_from(&r.rom);
            p.rom_search.clone_from(&r.rom_search);
            p.fpu = r.fpu;
            p.cpu_boost = r.cpu_boost;
            p.g4_preset.clone_from(&r.g4_preset);
            p.cpu_mhz = r.cpu_mhz;
            p.cpu_card.clone_from(&r.cpu_card);
        }),
        drives: differs(&|p, r| {
            p.scsi_hd.clone_from(&r.scsi_hd);
            p.scsi_hd2.clone_from(&r.scsi_hd2);
            p.ata_hd.clone_from(&r.ata_hd);
            p.scsi_extra.clone_from(&r.scsi_extra);
            p.host_folders.clone_from(&r.host_folders);
            p.scsi_driver.clone_from(&r.scsi_driver);
            p.boot_device.clone_from(&r.boot_device);
        }),
        media: differs(&|p, r| p.scsi_cd.clone_from(&r.scsi_cd)),
        slots: differs(&|p, r| p.slots = r.slots.clone()),
        display: differs(&|p, r| p.video = r.video.clone()),
        sound: differs(&|p, r| {
            p.audio = r.audio.clone();
            p.network = r.network.clone();
        }),
        advanced: differs(&|p, r| p.advanced = r.advanced.clone()),
    };
    // Anything not sorted above still needs the reboot: it is shown with
    // the processor's settings.
    if rest != *cur && !c.any() {
        c.cpu = true;
    }
    c
}

/// The SCSI ID of the 68k Macs' built-in CD-ROM drive (Apple's usual one):
/// present, with or without a disc, unless a hard disk is put at that ID.
pub(crate) const CD_DRIVE_ID: u8 = 3;

/// The key of the LC 580's internal ATA disk among the hard disks written
/// back (`Media::hd`), past the SCSI IDs.
pub(crate) const ATA_HD_ID: u8 = 0x80;

/// How long the Mac gets to unmount and eject a disc it was asked to.
pub(crate) const CD_EJECT_PATIENCE: Duration = Duration::from_secs(8);

/// A disc change under way in a running 68k Mac: the Mac ejects the old
/// disc, then the new one (if any) goes in.
pub(crate) struct CdChange {
    pub(crate) id: u8,
    /// The image's stored path and bytes, and the disc's audio tracks.
    pub(crate) new: Option<(String, Vec<u8>, Option<mac_core::cdda::AudioDisc>)>,
    pub(crate) since: Instant,
}

/// The Beige Power Macintosh G3: its 4 MB ROM, RAM in DIMM sizes, the
/// first CD image of the profile in the ATAPI drive (second ATA cell) and
/// the primary hard disk image on the first ATA cell. The Mac OS ROM only
/// starts from a disk that carries an Apple ATA driver, such as a Mac OS
/// 8.5 install CD; changes to the hard disk are not written back yet.
/// The guest's time zone is the host's: its clock starts at the host's
/// local time, and Mac OS X gets UTC from that by subtracting the zone it
/// reads from PRAM (`clock::set_time_zone`). Call after the PRAM and NVRAM
/// of the last session are loaded.
fn set_host_time_zone(mac: &mut Mac) {
    let (offset, dst) = crate::clock::host_zone();
    mac.set_time_zone(offset, dst);
}

pub(crate) fn build_g3(p: &Profile, rom: &[u8]) -> Result<(Mac, Media, Vec<String>), String> {
    let bw = p.is_g3bw();
    let (board, need) = if p.is_g4_pci() {
        (
            ppc_g3::Board::Yosemite,
            "the Power Macintosh G4 (PCI Graphics) needs a 1 MB boot ROM (the Blue & White G3's, 1.1f4)",
        )
    } else if bw {
        (
            ppc_g3::Board::Yosemite,
            "the Power Macintosh G3 (Blue & White) needs its 1 MB boot ROM (1.1f4)",
        )
    } else {
        (
            ppc_g3::Board::Gossamer,
            "the Power Macintosh G3 needs its 4 MB ROM",
        )
    };
    if rom.len()
        != if bw {
            ppc_g3::yosemite::ROM_SIZE
        } else {
            0x40_0000
        }
    {
        return Err(need.into());
    }
    if bw && !matches!(p.ram_kb, 65536 | 131072 | 262144) {
        return Err(format!(
            "{} RAM must be 64, 128 or 256 MB",
            if p.is_g4_pci() {
                "Power Macintosh G4 (PCI Graphics)"
            } else {
                "Power Macintosh G3 (Blue & White)"
            }
        ));
    }
    if !matches!(p.ram_kb, 32768 | 65536 | 131072 | 262144) {
        return Err("Power Macintosh G3 RAM must be 32, 64, 128 or 256 MB".into());
    }
    if bw && validate::blocked(p) {
        // (Without a display card the machine would run unseen.)
        return Err(validate::check(p)
            .into_iter()
            .filter(|i| i.severity == validate::Severity::Block)
            .map(|i| i.text)
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut warn = Vec::new();
    let made = if p.is_g4_pci() {
        g3::G3Machine::g4_pci(rom, p.ram_kb / 1024)
    } else {
        g3::G3Machine::for_board(board, rom, p.ram_kb / 1024)
    };
    let mut m = made.ok_or_else(|| need.to_string())?;
    // (`PPC_JIT_PAGES` in the environment wins over the profile.)
    m.g3.set_code_pages(p.advanced.jit_cache_pages);
    // The ATI chip's video RAM: 2 MB on the board, 4 or 6 with the SGRAM
    // upgrade (`[video] vram_kb`); more memory, more resolutions and depths
    // in the guest's Monitors control panel.
    // With `[slots] onboard_video = false` the chip is left out: Open
    // Firmware has no display (its console is the serial port) and a
    // display card in a PCI slot is the Mac OS's only screen.
    m.g3.bus.ati = config::g3_onboard_video(p).then(|| {
        let vram_mb = validate::g3_vram_mb(p.video.vram_kb) as usize;
        let mut ati = ppc_g3::ati::AtiRage::new(vram_mb);
        if p.video.no_ddc {
            ati.ddc.image.clear();
        }
        ati
    });
    // Built-in Ethernet behind a user-mode NAT: DHCP gives the Mac
    // 10.0.2.15; the host is 10.0.2.2.
    if p.network.ethernet {
        m.g3.nat = Some(mac_devices::slirp::Nat::new());
    }
    m.set_clock_unix(local_unix_now());
    if let Some(pram) = config::load_pram(&p.model) {
        m.set_pram(&pram);
    }
    let (cd, audio) = match p.g3_cd().map(|path| read_cd(&config::resolve(&path))) {
        Some(Ok((bytes, audio))) => (Some(bytes), audio),
        Some(Err(e)) => {
            warn.push(e);
            (None, None)
        }
        None => (None, None),
    };
    m.attach_cdrom(cd);
    if let Some(player) = m.cd_player() {
        player.set_disc(audio);
    }
    // Open Firmware's variables and the PRAM from the last session (the
    // PRAM file, loaded above, is older than the NVRAM image when both
    // exist; the image wins).
    if let Ok(image) = std::fs::read(config::g3_nvram_path_for(&p.model)) {
        m.load_nvram_image(&image);
    }
    // The cards in the PCI slots (Open Firmware probes the slots itself).
    for (slot, card, rom) in pci_cards(p, &mut warn) {
        if !m.g3.insert_pci_card_with_rom(&slot, card, rom) {
            warn.push(format!("PCI slot {slot}: there is no such slot here."));
        }
    }
    // What draws a Rage 128 card's 3D (`RADEON_3D` wins over the profile;
    // a GPU is taken at the card's first 3D draw).
    if !m.g3.bus.slots.choose_rage128_3d_from_env() {
        m.g3.bus.slots.choose_rage128_3d(config::radeon_3d(p));
    }
    // The start-up disk: for the Beige G3's ROM its record in the extended
    // PRAM, put there when the ROM reads it; an Open Firmware path (every
    // choice, on the Blue and White G3's board) into `boot-device`.
    m.g3.bus.startup_record = config::startup_record(p);
    if let Some(path) = config::boot_device_path(p) {
        if !m.g3.set_of_variables(&[("boot-device", &path)]) {
            warn.push(format!(
                "The start-up disk {path} could not be written into the NVRAM."
            ));
        }
    }
    let mut media = Media::default();
    // SCSI IDs 0 and 1 of the profile are the master and the slave on the
    // first ATA cell (on the Blue and White G3, on the Ultra ATA
    // controller's first bus).
    for (unit, path) in [(0u8, &p.scsi_hd), (1, &p.scsi_hd2)] {
        let Some(path) = path else { continue };
        match open_ata_disk(unit, path, &mut media) {
            Ok(AtaImage::Sparse(image)) => m.attach_sparse_disk(usize::from(unit), image),
            Ok(AtaImage::Flat(bytes)) => m.attach_disk(usize::from(unit), bytes),
            Err(e) => warn.push(e),
        }
    }
    let mut mac = Mac::G3(Box::new(m));
    // The Beige G3's SCSI bus (MESH): the profile's disks at IDs 2 to 6,
    // attached as the 68k Macs' are. (IDs 0 and 1 are the ATA disks above;
    // the Blue and White G3's board has no SCSI chip.)
    if p.is_g3_beige() {
        attach_scsi_disks(&mut mac, p, |id| id >= 2, &mut media, &mut warn);
    }
    mac.set_monitor(p.monitor());
    set_host_time_zone(&mut mac);
    Ok((mac, media, warn))
}

/// The Power Macintosh G4 (Sawtooth): its preset's processor card, clock
/// and wiring with the profile's RAM; the CD image of the profile's lowest
/// `scsi_cd` ID in the ATAPI drive (`cd`), `scsi_hd`/`scsi_hd2` as the
/// master and slave hard disks on `ata-4` (`hd`).
pub(crate) fn build_g4(p: &Profile, rom: &[u8]) -> Result<(Mac, Media, Vec<String>), String> {
    if rom.len() != ppc_g4::ROM_SIZE {
        return Err("the Power Macintosh G4 needs its 1 MB boot ROM (4.2.8f1)".into());
    }
    if validate::blocked(p) {
        return Err(validate::check(p)
            .into_iter()
            .map(|i| i.text)
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let cfg = p.g4_config();
    let mut warn = Vec::new();
    let mut m = g4::G4Machine::new(rom, &cfg)
        .ok_or_else(|| "the Power Macintosh G4 needs its 1 MB boot ROM".to_string())?;
    // (`PPC_JIT_PAGES` in the environment wins over the profile.)
    m.g4.set_code_pages(p.advanced.jit_cache_pages);
    // The built-in GMAC Ethernet is always there (as on the real machine;
    // AppleTalk set to Ethernet finds it); the setting connects it to the
    // host's network through the NAT.
    m.g4.bus.attach_gmac();
    // So is the FireWire controller, with nothing on its cable: Open
    // Firmware makes its node and the Mac OS loads its driver.
    m.g4.bus.attach_firewire();
    if p.network.ethernet {
        m.g4.nat = Some(mac_devices::slirp::Nat::new());
    }
    m.set_clock_unix(local_unix_now());
    if let Some(pram) = config::load_pram(&p.model) {
        m.set_pram(&pram);
    }
    let (cd, audio) = match p.g3_cd().map(|path| read_cd(&config::resolve(&path))) {
        Some(Ok((bytes, audio))) => (Some(bytes), audio),
        Some(Err(e)) => {
            warn.push(e);
            (None, None)
        }
        None => (None, None),
    };
    m.attach_cdrom(cd);
    if let Some(player) = m.cd_player() {
        player.set_disc(audio);
    }
    if let Ok(image) = std::fs::read(config::g4_nvram_path()) {
        m.load_nvram_image(&image);
    }
    // The cards in the PCI slots, and the `nvramrc` line that has Open
    // Firmware probe the slots while there are any (taken out again when
    // the last card goes; the rest of the script stays).
    for (slot, card, rom) in pci_cards(p, &mut warn) {
        if !m.g4.insert_pci_card_with_rom(&slot, card, rom) {
            warn.push(format!("PCI slot {slot}: there is no such slot here."));
        }
    }
    m.g4.sync_slot_probe();
    // What draws the ATI cards' 3D (`RADEON_3D` wins over the profile): a
    // Radeon 7500 takes the GPU now, a Rage 128 at its first 3D draw.
    if !m.g4.choose_radeon_3d_from_env() {
        m.g4.choose_radeon_3d(config::radeon_3d(p));
    }
    if let Some(note) = m.g4.bus.rage.as_ref().and_then(|r| r.gpu3d_note.clone()) {
        warn.push(format!(
            "ATI video card: {note}; its 3D is drawn on the CPU."
        ));
    }
    // The start-up disk the profile asks for, into the NVRAM's boot-device.
    if let Some(path) = config::boot_device_path(p) {
        if !m.g4.set_of_variables(&[("boot-device", &path)]) {
            warn.push(format!(
                "The start-up disk {path} could not be written into the NVRAM."
            ));
        }
    }
    let mut media = Media::default();
    for (unit, path) in [(0u8, &p.scsi_hd), (1, &p.scsi_hd2)] {
        let Some(path) = path else { continue };
        match open_ata_disk(unit, path, &mut media) {
            Ok(AtaImage::Sparse(image)) => {
                m.attach_sparse_disk(usize::from(unit), image);
            }
            Ok(AtaImage::Flat(bytes)) => {
                m.attach_disk(usize::from(unit), bytes);
            }
            Err(e) => warn.push(e),
        }
    }
    // ANUBUS_VERIFY_WRITES=1: every write to an ATA disk is read back from
    // the image and compared; a difference is reported in the console.
    if std::env::var_os("ANUBUS_VERIFY_WRITES").is_some() {
        for cell in &mut m.g4.bus.keylargo.ata {
            cell.ata.verify_writes = true;
        }
    }
    let mut mac = Mac::G4(Box::new(m));
    mac.set_monitor(p.monitor());
    set_host_time_zone(&mut mac);
    Ok((mac, media, warn))
}

/// A CD image as the guest sees it: a bare HFS volume (no partition map) is
/// wrapped with the Apple SCSI driver so the ROM can mount it; hybrid and
/// ISO 9660 images are used as they are.
pub(crate) fn cd_image(bytes: Vec<u8>, driver: Option<&[u8]>) -> Vec<u8> {
    mac_core::hda::ensure_partitioned(&bytes, driver).unwrap_or(bytes)
}

/// What to say of a disk the drive takes but the ROM of the 128K and 512K
/// cannot read: an HFS one. Their Finder asks to initialize it, which would
/// erase it (and its file, when it is a raw image).
pub(crate) fn unread_format(p: &Profile, path: &Path, data: &[u8]) -> Option<String> {
    let hfs = data.get(1024..1026) == Some(b"BD");
    (p.is_mac128k() && hfs).then(|| {
        format!(
            "{}: this disk is in the HFS format, which the Macintosh 128K and 512K cannot \
             read (they need MFS).\n\nThe Mac will say that it is not a Macintosh disk. \
             Choose Eject there: Initialize would erase it.\n\nTo make a disk for these Macs, \
             choose 400K and MFS in the Disk Manager's New Image, and copy the files to it.",
            path.display()
        )
    })
}

/// Whether the floppy drives of the machine of `p` take a `len`-byte disk
/// (for a machine that is not built yet).
pub(crate) fn floppy_fits(p: &Profile, len: usize) -> bool {
    p.has_floppy()
        && match p.model.as_str() {
            "mac128k" | "mac512k" => len <= 400 * 1024,
            "se" | "macplus" => len <= 800 * 1024,
            _ if p.is_g3_beige() => len == 1440 * 1024,
            _ => len <= 1440 * 1024,
        }
}

/// Why the machine of `p` does not take the `len`-byte disk at `path` in a
/// floppy drive, and what to do with a hard disk image.
pub(crate) fn floppy_refused(p: &Profile, path: &Path, len: usize) -> String {
    let path = path.display();
    if len > 1440 * 1024 {
        let mb = len.div_ceil(1024 * 1024);
        let advice = if p.is_mac128k() {
            "The Macintosh 128K and 512K have no SCSI port for a hard disk: use it with a \
             Macintosh Plus or later, or copy what you need to 400K floppy disks."
        } else {
            "Mount it as a hard disk instead, on the Drives page."
        };
        return format!(
            "{path}: this is a hard disk image ({mb} MB), not a floppy disk.\n\n{advice}"
        );
    }
    if !p.has_floppy() {
        return format!("{path}: this machine's floppy drive is not emulated.");
    }
    let reads = match p.model.as_str() {
        "mac128k" | "mac512k" => "400K disks",
        "se" | "macplus" => "disks of 800K at most",
        _ if p.is_g3_beige() => "1.44 MB disks only",
        _ => "disks of 1.44 MB at most",
    };
    format!(
        "{path}: this is {} {}K disk, and this machine's floppy drives read {reads}.",
        if len == 800 * 1024 { "an" } else { "a" },
        len / 1024
    )
}
