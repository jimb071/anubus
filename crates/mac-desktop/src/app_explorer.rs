//! The Disk Explorer's side of the app: its sources, files, previews,
//! commands and archive expansion (`explorer.rs` draws it).

use super::*;

impl App {
    /// The images in the machine's drives, for the Disk Explorer: (key,
    /// label).
    pub(crate) fn explorer_sources(&self) -> Vec<(String, String)> {
        let p = &self.profile;
        let mut v = Vec::new();
        for (slot, f) in [(1, &p.floppy1), (2, &p.floppy2)] {
            if f.is_some() {
                v.push((format!("fd{slot}"), format!("Floppy {slot}")));
            }
        }
        for id in 0..7u8 {
            if p.scsi_disk(id).is_some() {
                let what = if p.host_folders.contains_key(&id.to_string()) {
                    "Host Folder"
                } else {
                    "Disk"
                };
                v.push((format!("hd{id}"), format!("{what} ID {id}")));
            }
        }
        if p.is_lc580() && p.ata_hd.is_some() {
            v.push(("ata".into(), "ATA Disk".into()));
        }
        for (id, _) in p.scsi_cds() {
            v.push((format!("cd{id}"), format!("CD ID {id}")));
        }
        v
    }

    /// The image file behind an explorer source key.
    pub(crate) fn explorer_file(&self, key: &str) -> Option<PathBuf> {
        let p = &self.profile;
        let f = if let Some(n) = key.strip_prefix("fd") {
            if n == "1" {
                p.floppy1.clone()
            } else {
                p.floppy2.clone()
            }
        } else if key == "ata" {
            p.ata_hd.clone()
        } else if let Some(n) = key.strip_prefix("hd") {
            p.scsi_disk(n.parse().ok()?).cloned()
        } else if let Some(n) = key.strip_prefix("cd") {
            p.scsi_cd.get(n).cloned()
        } else {
            None
        }?;
        Some(config::resolve(&f))
    }

    /// Show an image in the Disk Explorer: volume `index` of its
    /// partitions (and a CD's ISO 9660 volume), or the first.
    pub(crate) fn explorer_load(&mut self, path: PathBuf, label: &str, index: Option<usize>) {
        // What the Mac wrote so far goes to the image file first.
        self.flush_media();
        let result = mac_core::hfs_read::open_file(&path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|disk| {
                let parts = mac_core::partition::volumes(&*disk);
                let part = match index {
                    Some(i) => parts.iter().find(|p| p.index == i),
                    None => parts.iter().find(|p| p.is_volume()),
                };
                let vol = match part {
                    Some(p) if p.is_iso() => {
                        mac_core::hfs_read::Volume::open_iso_at(&*disk, p.start, p.len)
                    }
                    Some(p) => mac_core::hfs_read::Volume::open_at(&*disk, p.start, p.len),
                    None => mac_core::hfs_read::Volume::open(&*disk),
                }
                .map_err(|e| format!("{}: {e}", path.display()))?;
                let wrapped = mac_core::ndif::open_wrapped(&path)
                    .and_then(Result::ok)
                    .map(|(_, u)| u.describe());
                let choices: Vec<(usize, String)> = parts
                    .iter()
                    .filter(|p| p.is_volume())
                    .map(|p| (p.index, explorer::volume_label(p)))
                    .collect();
                let shown = part.map(|p| p.index);
                mac_files::VolumeModel::from_volume(&vol)
                    .map(|m| (m, choices, shown, wrapped))
                    .map_err(|e| format!("{}: {e}", path.display()))
            });
        if let Some(ui) = &mut self.ui {
            match result {
                Ok((m, choices, shown, wrapped)) => {
                    let mut title = explorer::volume_title(label, &m);
                    if let Some(w) = wrapped {
                        title.push_str(&format!(" \u{2014} {w}, read-only"));
                    }
                    ui.explorer.show_volume(title, m);
                    ui.explorer.volumes = if choices.len() > 1 {
                        choices
                    } else {
                        Vec::new()
                    };
                    ui.explorer.volume = shown;
                    ui.explorer.label = label.to_string();
                }
                Err(e) => ui.explorer.show_error(e),
            }
        }
        self.explorer_path = Some(path);
    }

    pub(crate) fn explorer_command(&mut self, cmd: &str) {
        if let Some(id) = cmd.strip_prefix("preview.") {
            if let Ok(id) = id.parse() {
                self.explorer_preview(id);
            }
            return;
        }
        if cmd == "savepng" {
            let Some((name, png)) = self.ui.as_mut().and_then(|u| u.explorer.pending_png.take())
            else {
                return;
            };
            let dir = self
                .explorer_path
                .as_ref()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .unwrap_or_else(config::repo_root);
            if let Some(path) = self.save_file("Export PNG", &name, &dir, "png") {
                let msg = match std::fs::write(&path, &png) {
                    Ok(()) => format!("Saved {}.", path.display()),
                    Err(e) => format!("{}: {e}", path.display()),
                };
                if let Some(ui) = &mut self.ui {
                    ui.explorer.message = msg;
                }
            }
            return;
        }
        if let Some(i) = cmd.strip_prefix("volume.") {
            if let (Ok(i), Some(path)) = (i.parse(), self.explorer_path.clone()) {
                let label = self
                    .ui
                    .as_ref()
                    .map_or(String::new(), |u| u.explorer.label.clone());
                self.explorer_load(path, &label, Some(i));
            }
            return;
        }
        if let Some(id) = cmd.strip_prefix("expand.") {
            if let Ok(id) = id.parse() {
                self.explorer_expand(id);
            }
            return;
        }
        if let Some(key) = cmd.strip_prefix("source.") {
            let label = self
                .explorer_sources()
                .into_iter()
                .find(|(k, _)| k == key)
                .map_or(key.to_string(), |(_, l)| l);
            if let Some(path) = self.explorer_file(key) {
                self.explorer_load(path, &label, None);
            }
            return;
        }
        match cmd {
            "open" => {
                if let Some(path) = self.pick_media(
                    "image",
                    "Open a Disk Image",
                    &[
                        "dsk", "img", "image", "dc42", "hda", "hfv", "iso", "toast", "cdr", "dmg",
                        "bin", "hqx",
                    ],
                    None,
                ) {
                    let label = path
                        .file_name()
                        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                    self.explorer_load(path, &label, None);
                }
            }
            "export" | "exportall" => {
                let Some(path) = self.explorer_path.clone() else {
                    return;
                };
                let ids: Vec<u32> = if cmd == "exportall" {
                    vec![2]
                } else {
                    self.ui
                        .as_ref()
                        .map(|u| u.explorer.selected_ids())
                        .unwrap_or_default()
                };
                let mut d = rfd::FileDialog::new().set_title("Export to a Host Folder");
                if let Some(w) = self.dialog_parent() {
                    d = d.set_parent(w);
                }
                let Some(dest) = d.pick_folder() else {
                    return;
                };
                let Some(ui) = &mut self.ui else {
                    return;
                };
                let Some(model) = ui.explorer.model() else {
                    return;
                };
                let enc = ui.explorer.encoding;
                let msg = match mac_core::hfs_read::open_file(&path) {
                    Ok(disk) => {
                        match mac_files::transfer::export(model, &*disk, &ids, &dest, enc) {
                            Ok(r) => {
                                for e in &r.errors {
                                    eprintln!("export: {e}");
                                }
                                format!(
                                "Exported {} file(s) and {} folder(s) to {} as {}; {} unchanged, {} error(s){}.",
                                r.files,
                                r.folders,
                                dest.display(),
                                enc.label(),
                                r.unchanged,
                                r.errors.len(),
                                if r.lost_forks > 0 {
                                    format!(", {} resource fork(s) left behind", r.lost_forks)
                                } else {
                                    String::new()
                                }
                            )
                            }
                            Err(e) => e.to_string(),
                        }
                    }
                    Err(e) => e.to_string(),
                };
                ui.explorer.message = msg;
            }
            "duplicate" => {
                if let Some(path) = self.explorer_path.clone() {
                    self.duplicate_image(&path);
                }
            }
            "close" => {
                if let Some(ui) = &mut self.ui {
                    ui.explorer.open = false;
                }
            }
            _ => {}
        }
    }

    /// The Disk Explorer's preview: file `id` of the volume shown, both
    /// forks read, in the disk manager's inspector.
    pub(crate) fn explorer_preview(&mut self, id: u32) {
        let Some(path) = self.explorer_path.clone() else {
            return;
        };
        let Some(ui) = &mut self.ui else {
            return;
        };
        let Some(model) = ui.explorer.model() else {
            return;
        };
        let read = mac_core::hfs_read::open_file(&path)
            .map_err(mac_files::Error::from)
            .and_then(|disk| model.mac_file(id, &*disk));
        match read {
            Ok(f) => {
                let title = f.name_text();
                ui.explorer.inspector =
                    Some(mac_disk_manager::inspect::Inspector::new(title, f, false));
            }
            Err(e) => ui.explorer.message = e.to_string(),
        }
    }

    /// The Disk Explorer's "Expand to Disk Image...": the archive file `id`
    /// on the image shown becomes a disk image of its own, which the window
    /// then shows.
    pub(crate) fn explorer_expand(&mut self, id: u32) {
        let Some(path) = self.explorer_path.clone() else {
            return;
        };
        // Read through the volume shown (a hybrid CD's ISO side, say).
        let model = self.ui.as_ref().and_then(|u| u.explorer.model().cloned());
        let read = mac_core::hfs_read::open_file(&path)
            .map_err(|e| e.to_string())
            .and_then(|disk| {
                let model = model.ok_or("no volume is shown")?;
                let f = model.mac_file(id, &*disk).map_err(|e| e.to_string())?;
                Ok((f.name_text(), f.data))
            });
        let (name, data) = match read {
            Ok(x) => x,
            Err(e) => {
                if let Some(ui) = &mut self.ui {
                    ui.explorer.message = e;
                }
                return;
            }
        };
        if let Some(made) = self.expand_archive(&name, &data) {
            let label = made
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned());
            let msg = format!("Expanded \"{name}\" into {}.", made.display());
            self.explorer_load(made, &label, None);
            if let Some(ui) = &mut self.ui {
                ui.explorer.message = msg;
            }
        }
    }

    /// Expand an archive (StuffIt or BinHex, `mac_core::archive`) into a
    /// disk image saved where the person says (default `disks/`): the disk
    /// image the archive carries, else a floppy image (`.dsk`) when the
    /// files fit 1440K, else a partitioned hard disk (`.hda`). Returns the
    /// file written.
    pub(crate) fn expand_archive(&mut self, name: &str, data: &[u8]) -> Option<PathBuf> {
        let made = match mac_core::archive::to_image(name, data, unix_now()) {
            Ok(m) => m,
            Err(e) => {
                self.notice(
                    MessageLevel::Error,
                    &format!("\"{name}\" can't be expanded: {e}"),
                );
                return None;
            }
        };
        let (bytes, file) = if let Some(inner) = &made.inner {
            let ext = Path::new(inner)
                .extension()
                .map_or("image".to_string(), |e| e.to_string_lossy().into_owned());
            let stem = mac_core::archive::volume_name(inner);
            (made.bytes.clone(), format!("{stem}.{ext}"))
        } else if made.is_floppy() {
            (made.bytes.clone(), format!("{}.dsk", made.volume))
        } else {
            let driver = match read_file(&self.profile.driver_path()) {
                Ok(d) => d,
                Err(e) => {
                    self.notice(
                        MessageLevel::Error,
                        &format!("The expanded files need a hard disk image, which needs the Apple SCSI driver: {e}"),
                    );
                    return None;
                }
            };
            (
                mac_core::hda::build_hda(&driver, &made.bytes),
                format!("{}.hda", made.volume),
            )
        };
        let ext = Path::new(&file)
            .extension()
            .map_or(String::new(), |e| e.to_string_lossy().into_owned());
        let dir = config::repo_root().join("disks");
        let path = self.save_file("Save the Expanded Disk Image", &file, &dir, &ext)?;
        if let Err(e) = std::fs::write(&path, &bytes) {
            self.notice(MessageLevel::Error, &format!("{}: {e}", path.display()));
            return None;
        }
        let what = match &made.inner {
            Some(inner) => format!("the disk image \"{inner}\" it carries"),
            None => format!(
                "{} file(s) in {} folder(s), volume \"{}\"",
                made.files, made.folders, made.volume
            ),
        };
        self.show_toast(format!(
            "Expanded \"{name}\": {what}, saved as {}",
            path.display()
        ));
        Some(path)
    }

    /// Copy a disk image to a new file (after writing back what the Mac
    /// wrote to it). Sparse images are copied as they are.
    pub(crate) fn duplicate_image(&mut self, path: &Path) {
        self.flush_media();
        let stem = path
            .file_stem()
            .map_or(String::from("Disk"), |s| s.to_string_lossy().into_owned());
        let ext = path
            .extension()
            .map_or(String::from("img"), |e| e.to_string_lossy().into_owned());
        let dir = path
            .parent()
            .map_or_else(config::repo_root, Path::to_path_buf);
        let Some(dest) = self.save_file(
            "Duplicate Disk Image",
            &format!("{stem} copy.{ext}"),
            &dir,
            &ext,
        ) else {
            return;
        };
        if dest == path {
            return;
        }
        match std::fs::copy(path, &dest) {
            Ok(n) => self.show_toast(format!("Duplicated to {} ({} MB)", dest.display(), n >> 20)),
            Err(e) => self.notice(MessageLevel::Error, &format!("{}: {e}", dest.display())),
        }
    }
}

pub(crate) fn is_node_probe(f: &[u8]) -> bool {
    f.len() == 3 && matches!(f[2], 0x81 | 0x82)
}

/// A host file that is a StuffIt or BinHex archive, maybe in MacBinary:
/// its Mac name and data fork.
pub(crate) fn archive_file(path: &Path) -> Option<(String, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let name = path
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    if mac_core::archive::is_archive(&bytes) {
        return Some((name, bytes));
    }
    let bin = name.to_ascii_lowercase().ends_with(".bin");
    let mb = mac_core::macbinary::decode(&bytes, bin)?;
    mac_core::archive::is_archive(&mb.data)
        .then(|| (mac_core::hfs_read::mac_roman(&mb.name), mb.data))
}
