//! Floppies, hard disks and host folders: write-back, insert and eject,
//! new blank images, packing a folder into a disk.

use super::*;

impl App {
    /// Write changed raw images back to their files.
    pub(crate) fn flush_slot(&mut self, slot: usize) {
        let Some(t) = &mut self.media.floppy[slot] else {
            return;
        };
        let Some(data) = self.mac.floppy_data(slot as u8 + 1) else {
            return;
        };
        let h = config::fnv(data);
        if t.raw && h != t.hash {
            match std::fs::write(&t.path, data) {
                Ok(()) => t.hash = h,
                Err(e) => eprintln!("cannot save {}: {e}", t.path.display()),
            }
        }
    }

    /// Copy what the Mac changed on host folder disks back into the folders
    /// (what the Mac has written to the disk so far: put the disk away or
    /// shut down in the Mac first for everything to be there).
    pub(crate) fn sync_folders(&mut self) {
        let r = sync_folder_disks(&self.mac, &mut self.media.folders);
        let mut said = Vec::new();
        if r.written > 0 {
            said.push(format!(
                "{} file(s) copied back to the host folder",
                r.written
            ));
        }
        if !r.trashed.is_empty() {
            said.push(format!(
                "{} file(s) deleted in the Mac moved to the Recycle Bin",
                r.trashed.len()
            ));
        }
        if !r.kept.is_empty() {
            said.push(format!(
                "{} file(s) deleted in the Mac kept (changed on the host)",
                r.kept.len()
            ));
        }
        if !said.is_empty() {
            self.show_toast(said.join("; "));
        }
        for p in &r.trashed {
            eprintln!("host folder: to the Recycle Bin: {}", p.display());
        }
        for e in r.errors {
            eprintln!("host folder: {e}");
        }
    }

    /// Write back changed raw SCSI disk images.
    pub(crate) fn flush_hd(&mut self) {
        self.sync_folders();
        let mut saved = Vec::new();
        for (id, t) in &mut self.media.hd {
            if !t.raw {
                continue;
            }
            let Some(disk) = self.mac.hd_data(*id) else {
                continue;
            };
            let Some(data) = disk.get(t.offset..t.offset + t.len) else {
                continue;
            };
            if t.write_back(data) {
                saved.push(*id);
            }
        }
        // A host folder disk whose image now holds what was synced: its
        // record lets the next build use the image as it is (or, when the
        // host changed the folder, keeps the catalog for the salvage before
        // the next pack).
        for f in &self.media.folders {
            // A sparse image is the disk itself, written as the Mac writes.
            if saved.contains(&f.id) || builder::is_sparse_image(&f.image) {
                packcache::save(&f.image, &builder::folder_state(f));
            } else {
                packcache::forget(&f.image);
            }
        }
    }

    pub(crate) fn flush_media(&mut self) {
        // A Mac that has not been started has written nothing: its disks are
        // not read again and its shared folders not listed, which waits for
        // a hard disk that is asleep.
        if !(self.choosing && self.stopped.is_some()) {
            self.flush_slot(0);
            self.flush_slot(1);
            self.flush_hd();
        }
        let nvram = match &self.mac {
            Mac::G3(m) => Some((
                m.nvram_image(),
                config::g3_nvram_path_for(&self.profile.model),
            )),
            Mac::G4(m) => Some((m.nvram_image(), config::g4_nvram_path())),
            Mac::Tnt(m) => Some((m.nvram_image(), config::pm8500_nvram_path())),
            _ => None,
        };
        if let Some((image, path)) = nvram {
            if std::fs::read(&path).ok().as_deref() != Some(&image[..]) {
                if let Err(e) = std::fs::write(&path, &image) {
                    eprintln!("cannot save the NVRAM: {e}");
                }
            }
        }
        self.save_pram_if_changed();
        self.finish_print_job();
    }

    pub(crate) fn insert_floppy(&mut self, slot: usize) {
        let current = if slot == 0 {
            &self.profile.floppy1
        } else {
            &self.profile.floppy2
        };
        let Some(path) = self.pick_file(
            "Insert Floppy Image",
            &["dsk", "img", "image", "dc42", "sit", "hqx", "sea", "bin"],
            current.as_deref(),
        ) else {
            return;
        };
        // An archive is expanded into a floppy image first.
        if let Some((name, data)) = archive_file(&path) {
            let Some(made) = self.expand_archive(&name, &data) else {
                return;
            };
            let floppy = read_file(&made)
                .ok()
                .and_then(|b| mac_core::DiskImage::from_bytes(&b).ok())
                .is_some_and(|d| d.data.len() <= 1440 * 1024);
            if !floppy {
                self.notice(
                    MessageLevel::Info,
                    &format!(
                        "The expanded files are too big for a floppy; {} is a hard disk image. Mount it on a free SCSI ID from the Drives page.",
                        made.display()
                    ),
                );
                return;
            }
            self.insert_floppy_path(slot, &made);
            return;
        }
        self.insert_floppy_path(slot, &path);
    }

    pub(crate) fn insert_floppy_path(&mut self, slot: usize, path: &Path) {
        let result = read_file(path).and_then(|bytes| {
            let disk = mac_core::DiskImage::from_bytes(&bytes)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let tracked = Tracked {
                path: path.to_path_buf(),
                hash: config::fnv(&disk.data),
                chunks: Vec::new(),
                raw: disk.data.len() == bytes.len(),
                offset: 0,
                len: disk.data.len(),
            };
            // Whatever is in the drive is ejected first (a swap).
            if self.mac.swap_floppy(slot as u8 + 1, bytes) {
                Ok(tracked)
            } else {
                Err(format!(
                    "{}: this machine's drive cannot read that disk (an SE reads 800K only)",
                    path.display()
                ))
            }
        });
        match result {
            Ok(t) => {
                let stored = Some(config::store_path(path));
                // The loaded configuration has the disk too.
                for p in std::iter::once(&mut self.profile).chain(self.loaded.as_mut()) {
                    if slot == 0 {
                        p.floppy1.clone_from(&stored);
                    } else {
                        p.floppy2.clone_from(&stored);
                    }
                }
                self.retire(slot);
                self.media.floppy[slot] = Some(t);
                self.dirty = true;
                self.update_title();
            }
            Err(e) => self.notice(MessageLevel::Error, &e),
        }
    }

    pub(crate) fn create_floppy(&mut self, slot: usize, kb: usize, formatted: bool) {
        let dir = config::repo_root().join("disks");
        let name = format!(
            "{}_{kb}K.dsk",
            if formatted { "Blank" } else { "Unformatted" }
        );
        let Some(path) = self.save_file("Create Floppy Image", &name, &dir, "dsk") else {
            return;
        };
        // An unformatted disk is all zeros: the Finder offers to initialize it.
        let image = if formatted {
            mac_core::hfs_write::build_empty_volume("Untitled", kb * 1024, local_unix_now())
        } else {
            Ok(vec![0u8; kb * 1024])
        };
        match image {
            Ok(img) => match std::fs::write(&path, &img) {
                Ok(()) => self.insert_floppy_path(slot, &path),
                Err(e) => self.notice(MessageLevel::Error, &format!("{}: {e}", path.display())),
            },
            Err(e) => self.notice(MessageLevel::Error, &e.to_string()),
        }
    }

    /// The disk tracked for `slot` is leaving: keep its tracking until the
    /// machine hands over the final contents (see `collect_ejected`).
    pub(crate) fn retire(&mut self, slot: usize) {
        self.flush_slot(slot);
        if let Some(t) = self.media.floppy[slot].take() {
            self.retiring[slot] = Some(t);
        }
    }

    /// Write the last blocks of ejected disks back to their files.
    pub(crate) fn collect_ejected(&mut self) {
        for slot in 0..2 {
            if self.retiring[slot].is_none() {
                continue;
            }
            let Some(data) = self.mac.take_ejected(slot as u8 + 1) else {
                continue;
            };
            if let Some(t) = self.retiring[slot].take() {
                if t.raw && config::fnv(&data) != t.hash {
                    if let Err(e) = std::fs::write(&t.path, &data) {
                        eprintln!("cannot save {}: {e}", t.path.display());
                    }
                }
            }
        }
    }

    /// The Mac took a disk out by itself (dragged to the Trash, Special >
    /// Eject, or the ROM ejecting a disk it could not start from): the
    /// drive is free in the configuration too, and the disk's last blocks
    /// are written back to its file (`collect_ejected`).
    pub(crate) fn notice_guest_ejects(&mut self) {
        for slot in 0..2 {
            let n = slot as u8 + 1;
            if self.media.floppy[slot].is_none()
                || self.mac.floppy_data(n).is_some()
                || self.mac.floppy_held(n)
                || self.mac.floppy_swapping(n)
            {
                continue;
            }
            self.retire(slot);
            self.clear_floppy_slot(slot);
        }
    }

    /// The Mac ejected a CD itself (Put Away, dragged to the Trash, an
    /// application's eject): the drive went empty without the app asking
    /// (`cd_change`). The disc leaves the configuration and the F12
    /// window's copy of it, as a floppy does.
    pub(crate) fn notice_guest_cd_ejects(&mut self) {
        let ppc_id = self
            .profile
            .scsi_cds()
            .first()
            .map(|c| c.0)
            .filter(|_| matches!(self.mac, Mac::G3(_) | Mac::G4(_)));
        for id in 0..7u8 {
            let Some(now) = self.mac.cd_disc_in(id, ppc_id) else {
                self.cd_seen[usize::from(id)] = false;
                continue;
            };
            let was = std::mem::replace(&mut self.cd_seen[usize::from(id)], now);
            let asked = self.cd_change.as_ref().is_some_and(|c| c.id == id);
            if !was || now || asked {
                continue;
            }
            let key = id.to_string();
            let Some(old) = self.profile.scsi_cd.remove(&key) else {
                continue;
            };
            if let Some(p) = &mut self.loaded {
                p.scsi_cd.remove(&key);
            }
            if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                if d.scsi_cd.get(&key) == Some(&old) {
                    d.scsi_cd.remove(&key);
                }
            }
            self.dirty = true;
            self.show_toast("The Mac ejected the disc".into());
        }
    }

    /// The configuration (and the F12 window's copy of it, when it still
    /// shows the disk) no longer has a disk in floppy drive `slot`.
    pub(crate) fn clear_floppy_slot(&mut self, slot: usize) {
        fn field(p: &mut Profile, slot: usize) -> &mut Option<String> {
            if slot == 0 {
                &mut p.floppy1
            } else {
                &mut p.floppy2
            }
        }
        let old = field(&mut self.profile, slot).take();
        if let Some(p) = &mut self.loaded {
            field(p, slot).take();
        }
        if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
            if *field(d, slot) == old {
                field(d, slot).take();
            }
        }
        self.dirty = true;
        self.update_title();
    }

    pub(crate) fn eject_floppy(&mut self, slot: usize) {
        let n = slot as u8 + 1;
        if self.mac.floppy_data(n).is_none() {
            // Nothing in the drive (a disk waiting for the Finder, or one
            // the Mac already took out): the configuration lets go of it.
            self.mac.drop_held_floppy(n);
            self.media.floppy[slot] = None;
            self.clear_floppy_slot(slot);
            return;
        }
        self.flush_slot(slot);
        self.mac.eject_floppy(n);
        self.retire(slot);
        self.clear_floppy_slot(slot);
    }

    pub(crate) fn create_sparse_hda(&mut self, id: u8, mb: usize) {
        let driver = match read_file(&self.profile.driver_path()) {
            Ok(d) => d,
            Err(e) => {
                self.notice(
                    MessageLevel::Error,
                    &format!("The Apple SCSI driver is needed: {e}"),
                );
                return;
            }
        };
        let dir = config::repo_root().join("disks");
        let name = format!("Sparse_{mb}MB_ID{id}.hda");
        let Some(path) = self.save_file("Create Sparse HDA", &name, &dir, "hda") else {
            return;
        };
        match mac_core::hda::create_sparse_hda(&path, &driver, mb, true) {
            Ok(img) => {
                let kb = img.allocated_bytes() >> 10;
                drop(img);
                let stored = config::store_path(&path);
                self.change(|p| p.set_scsi_disk(id, Some(stored)));
                self.show_toast(format!("Sparse {mb} MB disk created ({kb} KB on the host)"));
            }
            Err(e) => self.notice(MessageLevel::Error, &format!("{}: {e}", path.display())),
        }
    }

    /// Create a blank sparse disk of `gb` GB (up to 128, what a sparse image
    /// and the ATA bus hold) for a Power Mac and attach it at `id`. It has
    /// no partition map: the Mac's Drive Setup lists it as not initialized
    /// and makes it a Mac OS Extended volume.
    pub(crate) fn create_big_disk(&mut self, id: u8, gb: u64) {
        if !(self.profile.is_g3() || self.profile.is_g4()) {
            self.notice(
                MessageLevel::Error,
                "Blank disks of this size are for the Power Macintosh G3 and G4.",
            );
            return;
        }
        let dir = config::repo_root().join("disks");
        let name = format!("Blank_{gb}GB_ID{id}.hda");
        let Some(path) = self.save_file("Create Blank Disk", &name, &dir, "hda") else {
            return;
        };
        let size = (gb << 30).min(mac_core::sparse::MAX_SIZE);
        match mac_core::sparse::SparseImage::create(&path, size) {
            Ok(img) => {
                drop(img);
                let stored = config::store_path(&path);
                self.change(|p| p.set_scsi_disk(id, Some(stored)));
                self.show_toast(format!(
                    "Blank {gb} GB disk created: initialize it in the Mac with Drive Setup"
                ));
            }
            Err(e) => self.notice(MessageLevel::Error, &format!("{}: {e}", path.display())),
        }
    }

    /// A blank internal ATA disk of `mb` MB for the LC 580: a sparse image
    /// with no partition map. The Performa CD's Internal HD Format
    /// initializes it (or Drive Setup).
    pub(crate) fn create_ata_disk(&mut self, mb: u64) {
        if !self.profile.is_lc580() {
            self.notice(
                MessageLevel::Error,
                "An internal ATA hard disk is for the LC 580 / Performa 580CD.",
            );
            return;
        }
        let dir = config::repo_root().join("disks");
        let name = format!("Blank_{mb}MB_ATA.hda");
        let Some(path) = self.save_file("Create Blank ATA Disk", &name, &dir, "hda") else {
            return;
        };
        match mac_core::sparse::SparseImage::create(&path, mb << 20) {
            Ok(img) => {
                drop(img);
                let stored = config::store_path(&path);
                self.change(|p| p.ata_hd = Some(stored));
                self.show_toast(format!(
                    "Blank {mb} MB ATA disk created: initialize it in the Mac with Internal HD Format (Performa CD)"
                ));
            }
            Err(e) => self.notice(MessageLevel::Error, &format!("{}: {e}", path.display())),
        }
    }

    /// Pick a host folder, pack it (files, sub-folders, MacBinary `.bin` files
    /// decoded into both forks with their Finder type and creator) into a new
    /// partitioned HDA under `disks/` and mount it on SCSI `id`.
    ///
    /// On the G3 the disk is an ATA disk (ID 0 master, ID 1 slave) and gets
    /// Apple's ATA driver partitions instead, copied from a disk of the
    /// profile that Drive Setup initialized: the Mac OS ignores an ATA disk
    /// without that driver.
    pub(crate) fn pack_folder(&mut self, id: u8) {
        let g3 = self.profile.is_g3() || self.profile.is_g4();
        let driver = if g3 {
            if id > 1 {
                self.notice(
                    MessageLevel::Error,
                    "The Power Macintosh G3 takes hard disks at IDs 0 and 1 only (the master and the slave of its first ATA channel).",
                );
                return;
            }
            match ata_driver_head(&self.profile) {
                Some(head) => head,
                None => {
                    self.notice(
                        MessageLevel::Error,
                        "A packed disk for the G3 needs Apple's ATA driver, which is copied from a hard disk that Drive Setup initialized. Mount such a disk at ID 0 (initialize a blank disk with Drive Setup from a Mac OS CD first) and try again.",
                    );
                    return;
                }
            }
        } else {
            match read_file(&self.profile.driver_path()) {
                Ok(d) => d,
                Err(e) => {
                    self.notice(
                        MessageLevel::Error,
                        &format!("The Apple SCSI driver is needed: {e}"),
                    );
                    return;
                }
            }
        };
        let mut d = rfd::FileDialog::new()
            .set_title(format!("Pack Host Folder onto SCSI ID {id}"))
            .set_directory(config::repo_root());
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        let Some(folder) = d.pick_folder() else {
            return;
        };
        let stem = mac_core::hostpack::mac_name(
            folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .as_bytes(),
            27,
        );
        let dir = config::repo_root().join("disks");
        let name = format!("{stem}_ID{id}.hda");
        let Some(path) = self.save_file("Save the Packed HDA", &name, &dir, "hda") else {
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_secs());
        let packed = if g3 {
            mac_core::hostpack::pack_folder_ata(&folder, None, &driver, now)
        } else {
            mac_core::hostpack::pack_folder(&folder, None, &driver, now)
        };
        let packed = match packed {
            Ok(p) => p,
            Err(e) => {
                self.notice(MessageLevel::Error, &format!("Packing failed: {e}"));
                return;
            }
        };
        if let Err(e) = std::fs::write(&path, &packed.hda) {
            self.notice(MessageLevel::Error, &format!("{}: {e}", path.display()));
            return;
        }
        self.notice(
            MessageLevel::Info,
            &format!(
                "Packed {} files in {} folders ({} decoded from MacBinary) into volume \"{}\" ({} KB) on SCSI ID {id}.",
                packed.files,
                packed.folders,
                packed.macbinary,
                packed.volume,
                packed.hda.len() / 1024
            ),
        );
        let stored = config::store_path(&path);
        self.change(|p| p.set_scsi_disk(id, Some(stored)));
    }

    pub(crate) fn create_hda(&mut self, id: u8, mb: usize, formatted: bool) {
        let driver = match read_file(&self.profile.driver_path()) {
            Ok(d) => d,
            Err(e) => {
                self.notice(
                    MessageLevel::Error,
                    &format!("The Apple SCSI driver is needed: {e}"),
                );
                return;
            }
        };
        let dir = config::repo_root().join("disks");
        let name = format!(
            "Blank_{mb}MB{}_ID{id}.hda",
            if formatted { "" } else { "_unformatted" }
        );
        let Some(path) = self.save_file("Create Blank Partitioned HDA", &name, &dir, "hda") else {
            return;
        };
        let hda = if formatted {
            mac_core::hda::blank_hda(&driver, mb)
        } else {
            mac_core::hda::blank_hda_unformatted(&driver, mb)
        };
        if let Err(e) = std::fs::write(&path, hda) {
            self.notice(MessageLevel::Error, &format!("{}: {e}", path.display()));
            return;
        }
        let stored = config::store_path(&path);
        self.change(|p| p.set_scsi_disk(id, Some(stored)));
    }
}
