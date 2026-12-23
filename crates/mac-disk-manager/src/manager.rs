//! The disk manager without its window: two panes, the dialog showing (if
//! any), and every command the window can give ([`Cmd`]), carried out by
//! [`Manager::run`]. File pickers go through [`Host`], so tests drive it all
//! without a screen.
//!
//! Copy and Move act from the active pane into the folder the other pane
//! shows: volume to volume (everything kept), volume to host (in the export
//! encoding), host to volume (MacBinary, BinHex and AppleDouble
//! recognised). A host-to-volume move leaves the host files where they are
//! (the volume isn't saved yet). An image can be open in one pane at a time.

use std::path::{Path, PathBuf};

use mac_core::partition::Partition;
use mac_files::transfer::{self, Encoding, ImportOptions};
use mac_files::{Document, Error, ItemInfo};

use crate::browser::Key;
use crate::pane::{Content, HostView, ImageView, Pane};

/// File pickers (the native dialogs in the app).
pub trait Host {
    fn pick_image(&mut self) -> Option<PathBuf>;
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf>;
    /// Where to save a new disk image: suggested `name` in folder `dir`.
    fn save_image(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf>;
    /// Where to save a new archive: suggested `name` in folder `dir`.
    fn save_file(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf>;
    /// A hard disk driver, or a partitioned image to take one from.
    fn pick_driver(&mut self) -> Option<PathBuf> {
        self.pick_image()
    }
    /// An Open Firmware updater to build a boot ROM from.
    fn pick_update(&mut self) -> Option<PathBuf> {
        self.pick_image()
    }
    /// Where to save a boot ROM: suggested `name` in folder `dir`.
    fn save_rom(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        self.save_file(name, dir)
    }
}

/// What a name dialog is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameTarget {
    NewFolder,
    Rename(u32),
}

/// What to do once unsaved changes are saved or discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum After {
    Close(usize),
    OpenImage(usize, PathBuf, Option<usize>),
    OpenHost(usize, PathBuf),
    Quit,
}

/// Get Info as edited: the codes as text, the rest as values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoEdit {
    pub name: String,
    pub dir: bool,
    pub info: ItemInfo,
    pub file_type: String,
    pub creator: String,
    pub created: String,
    pub modified: String,
}

impl InfoEdit {
    fn new(name: String, dir: bool, info: ItemInfo) -> InfoEdit {
        let code = |c: [u8; 4]| mac_core::hfs_read::mac_roman(&c);
        let date = |t: u32| crate::browser::date_text(i64::from(t) - 2_082_844_800);
        InfoEdit {
            name,
            dir,
            file_type: code(info.file_type),
            creator: code(info.creator),
            created: date(info.created),
            modified: date(info.modified),
            info,
        }
    }

    /// The edited info, or what is wrong with it.
    pub fn result(&self) -> Result<ItemInfo, String> {
        let mut i = self.info.clone();
        if !self.dir {
            i.file_type =
                code4(&self.file_type).ok_or("the type must be 4 Mac Roman characters")?;
            i.creator = code4(&self.creator).ok_or("the creator must be 4 Mac Roman characters")?;
        }
        i.created =
            parse_date(&self.created).ok_or("the created date must read YYYY-MM-DD HH:MM")?;
        i.modified =
            parse_date(&self.modified).ok_or("the modified date must read YYYY-MM-DD HH:MM")?;
        Ok(i)
    }
}

/// The message when no ROM could be built from an updater.
fn rom_failed(update: &Path, e: &str) -> String {
    format!(
        "No boot ROM was built from {}: {e}\n\nNothing was written.",
        update.display()
    )
}

/// The suggested file name of a built ROM: its machine and CRC32.
pub fn rom_file_name(r: &mac_core::fw_update::ScriptRom) -> String {
    let machine: String = r
        .machine
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let machine = if machine.is_empty() {
        "BootROM".into()
    } else {
        machine
    };
    format!("{machine}_{:08X}.rom", mac_core::rom_db::crc32(&r.rom))
}

/// Four Mac Roman characters (shorter is padded with spaces, as codes are).
pub fn code4(s: &str) -> Option<[u8; 4]> {
    let mut b = mac_core::hfs_read::to_mac_roman(s)?;
    if b.len() > 4 {
        return None;
    }
    b.resize(4, b' ');
    b.try_into().ok()
}

/// `YYYY-MM-DD HH:MM` (UTC) as a Mac time.
pub fn parse_date(s: &str) -> Option<u32> {
    let s = s.trim();
    let (date, time) = s.split_once(' ').unwrap_or((s, "00:00"));
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':').map(|x| x.parse::<i64>().ok());
    let (hh, mm) = (t.next()??, t.next().flatten().unwrap_or(0));
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || hh > 23 || mm > 59 {
        return None;
    }
    // Days from a civil date (Howard Hinnant's algorithm).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let unix = days * 86_400 + hh * 3600 + mm * 60;
    u32::try_from(unix + 2_082_844_800).ok()
}

pub enum Dialog {
    /// Which volume of a partitioned image to open.
    Partition {
        pane: usize,
        path: PathBuf,
        parts: Vec<Partition>,
    },
    Name {
        pane: usize,
        target: NameTarget,
        text: String,
    },
    Info {
        pane: usize,
        id: u32,
        edit: Box<InfoEdit>,
    },
    /// Save, discard or cancel; `pane` is the one with changes.
    Unsaved {
        pane: usize,
        then: After,
    },
    /// A new StuffIt archive of the selection in `pane`: its name (without
    /// `.sit`), LZW or stored, and how it is wrapped.
    Archive {
        pane: usize,
        stem: String,
        lzw: bool,
        wrap: mac_core::archive::Wrap,
    },
    Delete {
        pane: usize,
        ids: Vec<u32>,
    },
    NewImage(Box<NewImage>),
    /// The updater builds the ROM of several machines: which one.
    RomModel {
        update: PathBuf,
        models: Vec<String>,
        choice: usize,
    },
    Message(String),
}

/// The New Disk Image dialog's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewImage {
    /// Where it opens.
    pub pane: usize,
    pub name: String,
    /// A preset (a custom size uses `custom_mb`).
    pub kind: mac_files::blank::Kind,
    pub custom: bool,
    pub custom_mb: String,
    pub floppy: mac_files::blank::FloppyFormat,
    /// The hard disk driver: where it came from, and its code.
    pub driver: Option<(PathBuf, Vec<u8>)>,
}

impl NewImage {
    /// The image to make, or why it can't be.
    pub fn spec(&self) -> Result<mac_files::blank::Spec, String> {
        let kind = if self.custom {
            let mb: u32 = self
                .custom_mb
                .trim()
                .parse()
                .map_err(|_| format!("\"{}\" is not a size in MB", self.custom_mb.trim()))?;
            mac_files::blank::Kind::HardDisk(mb)
        } else {
            self.kind
        };
        let spec = mac_files::blank::Spec {
            name: self.name.trim().to_string(),
            kind,
            floppy: self.floppy,
            driver: self.driver.as_ref().map(|d| d.1.clone()),
        };
        spec.check().map_err(|e| e.to_string())?;
        Ok(spec)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Pick an image file, or a host folder, for pane N.
    OpenImage(usize),
    OpenFolder(usize),
    /// Open a path in pane N: an image (asking for the partition if there
    /// are several volumes) or a folder.
    OpenPath(usize, PathBuf),
    /// Open volume partition `index` of an image.
    OpenPartition(usize, PathBuf, usize),
    Close(usize),
    /// Pick another volume of the image pane N shows.
    ChooseVolume(usize),
    /// Ask for a new blank disk image (opened in pane N once made).
    NewImage(usize),
    /// Pick the hard disk driver for the new image (a driver file or a
    /// partitioned image that has one); `false` leaves it out.
    NewImageDriver(bool),
    Save(usize),
    Undo(usize),
    Redo(usize),
    Activate(usize),
    Go(usize, Key),
    Up(usize),
    /// A double-click: into a folder, or an image file opened.
    Open(usize, Key),
    CopyAcross,
    MoveAcross,
    NewFolder,
    Rename,
    Duplicate,
    Delete,
    Info,
    /// Show the selected text file (the inspector on its Text tab).
    View,
    /// Open the inspector on the selected file.
    Preview,
    CloseInspector,
    /// Save a PNG the inspector made (suggested name, bytes).
    SavePng(String, Vec<u8>),
    Export,
    Expand(usize, Key),
    /// Extract an archive in pane N: into the folder that pane shows
    /// (`false`) or the other pane's (`true`).
    Extract(usize, Key, bool),
    /// Pack the active pane's selection into a StuffIt archive (asks how).
    Archive,
    /// Copy a flat disk image into a new sparse image: the image pane N
    /// shows, or one picked when it shows none (asks where to save).
    ConvertToSparse(usize),
    /// Stop the conversion that is running (nothing is written).
    CancelJob,
    /// Build the boot ROM an Open Firmware updater holds (asks for the
    /// updater, the machine when it has several, and where to save).
    ExtractRom,
    /// Host files dropped on pane N.
    Drop(usize, Vec<PathBuf>),
    SetEncoding(Encoding),
    DialogOk,
    /// "Don't Save" in the unsaved-changes dialog.
    Discard,
    DialogCancel,
    Quit,
}

/// A conversion to a sparse image, running on its own thread
/// ([`Cmd::ConvertToSparse`]); [`Manager::poll_job`] collects it.
pub struct Job {
    pub src: PathBuf,
    pub dst: PathBuf,
    /// Bytes of the source read so far, of `total`.
    pub done: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub total: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<std::io::Result<mac_core::sparse::Converted>>>,
    pub started: std::time::Instant,
}

impl Job {
    /// The fraction done, 0 to 1.
    pub fn fraction(&self) -> f32 {
        let done = self.done.load(std::sync::atomic::Ordering::Relaxed);
        if self.total == 0 {
            0.0
        } else {
            (done as f64 / self.total as f64) as f32
        }
    }
}

/// The name offered for the sparse copy of `src`: `name.sparse.hda`.
pub fn sparse_name(src: &Path) -> String {
    let stem = src
        .file_stem()
        .map_or_else(|| "Disk".into(), |s| s.to_string_lossy().into_owned());
    format!("{stem}.sparse.hda")
}

/// Whether two paths name the same file (either may not exist yet).
fn same_path(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| {
        std::fs::canonicalize(p).ok().or_else(|| {
            let dir = std::fs::canonicalize(p.parent()?).ok()?;
            Some(dir.join(p.file_name()?))
        })
    };
    match (canon(a), canon(b)) {
        (Some(x), Some(y)) => x
            .to_string_lossy()
            .eq_ignore_ascii_case(&y.to_string_lossy()),
        _ => a == b,
    }
}

pub struct Manager {
    pub panes: [Pane; 2],
    pub active: usize,
    /// How files go to the host.
    pub encoding: Encoding,
    pub import: ImportOptions,
    pub status: String,
    pub dialog: Option<Dialog>,
    /// The Preview / Inspect window, if open.
    pub inspector: Option<crate::inspect::Inspector>,
    /// Panes whose changes were discarded while quitting.
    discarded: [bool; 2],
    /// Everything is saved or discarded: the app may close.
    pub quit: bool,
    /// A conversion to a sparse image in progress.
    pub job: Option<Job>,
}

impl Default for Manager {
    fn default() -> Manager {
        Manager {
            panes: [Pane::default(), Pane::default()],
            active: 0,
            encoding: Encoding::MacBinaryII,
            import: ImportOptions::default(),
            status: String::new(),
            dialog: None,
            inspector: None,
            discarded: [false; 2],
            quit: false,
            job: None,
        }
    }
}

fn now_unix() -> u64 {
    mac_files::unix_now()
}

fn now_mac() -> u32 {
    mac_files::mac_now()
}

impl Manager {
    /// The window title: both panes, `*` where there are unsaved changes.
    pub fn title(&self) -> String {
        let dirty = self.panes.iter().any(Pane::dirty);
        format!("{}Anubus Disk Manager", if dirty { "* " } else { "" })
    }

    fn fail(&mut self, e: impl std::fmt::Display) {
        self.status = e.to_string();
        self.dialog = Some(Dialog::Message(e.to_string()));
    }

    fn refresh_all(&mut self) {
        for p in &mut self.panes {
            if let Err(e) = p.refresh() {
                self.status = e;
            }
        }
    }

    /// Extract ROM: pick the updater; ask for the machine when it builds
    /// the ROM of several (`Dialog::RomModel`), else build it now.
    fn extract_rom(&mut self, host: &mut dyn Host) {
        let Some(update) = host.pick_update() else {
            return;
        };
        match mac_core::fw_update::models_in_update(&update) {
            Ok(models) if models.len() > 1 => {
                self.dialog = Some(Dialog::RomModel {
                    update,
                    models,
                    choice: 0,
                });
            }
            Ok(_) => self.build_rom(&update, None, host),
            Err(e) => self.dialog = Some(Dialog::Message(rom_failed(&update, &e))),
        }
    }

    /// Build the ROM of `model` (if the updater has several), check it,
    /// ask where to save it and write it. Every outcome ends in a message:
    /// what was built and verified, or why nothing was written.
    fn build_rom(&mut self, update: &Path, model: Option<&str>, host: &mut dyn Host) {
        let built = match mac_core::fw_update::rom_in_update(update, model) {
            Ok(b) => b,
            Err(e) => {
                self.dialog = Some(Dialog::Message(rom_failed(update, &e)));
                return;
            }
        };
        let report = crate::romtool::describe(&built);
        let Some(out) = host.save_rom(&rom_file_name(&built), update.parent()) else {
            self.status = "Extract ROM: not saved.".into();
            return;
        };
        // The save dialog has asked about replacing a file already there.
        match std::fs::write(&out, &built.rom) {
            Ok(()) => {
                self.status = format!("Boot ROM written to {}.", out.display());
                self.dialog = Some(Dialog::Message(format!(
                    "{report}written to {}",
                    out.display()
                )));
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message(format!(
                    "{report}\nIt could not be written to {}: {e}",
                    out.display()
                )));
            }
        }
    }

    /// Start converting a flat image to a sparse one (`Cmd::ConvertToSparse`).
    fn convert_to_sparse(&mut self, pane: usize, host: &mut dyn Host) {
        if self.job.is_some() {
            self.status = "A conversion is already running.".into();
            return;
        }
        let src = match self.panes[pane].image_path() {
            Some(path) if self.panes[pane].dirty() => {
                return self.fail(format!(
                    "Save or discard the changes to {} first: the conversion copies the file as it is on the disk.",
                    path.display()
                ));
            }
            Some(path) => path.to_path_buf(),
            None => match host.pick_image() {
                Some(path) => path,
                None => return,
            },
        };
        use mac_files::document::Container;
        match mac_files::document::container_of(&src) {
            Ok(Container::Raw) => {}
            Ok(Container::Sparse) => {
                return self.fail(format!("{} is a sparse image already.", src.display()));
            }
            Ok(other) => {
                return self.fail(format!(
                    "{} is a {other:?} image: only flat disk images (.hda, .img, .dsk with no header) are converted.",
                    src.display()
                ));
            }
            Err(e) => return self.fail(format!("{}: {e}", src.display())),
        }
        let total = match std::fs::metadata(&src) {
            Ok(m) if m.len() > 0 && m.len().is_multiple_of(512) => m.len(),
            Ok(_) => {
                return self.fail(format!(
                    "{} is not a whole number of 512-byte blocks, so it is not a disk image.",
                    src.display()
                ));
            }
            Err(e) => return self.fail(format!("{}: {e}", src.display())),
        };
        let Some(dst) = host.save_image(&sparse_name(&src), src.parent()) else {
            return;
        };
        if same_path(&src, &dst) {
            return self.fail(
                "The sparse image must be a new file: the original is never overwritten. Choose another name.",
            );
        }
        if self
            .panes
            .iter()
            .any(|p| p.image_path().is_some_and(|q| same_path(q, &dst)))
        {
            return self.fail(format!(
                "{} is open in a pane: close it first, or choose another name.",
                dst.display()
            ));
        }
        // The save dialog asked before an existing file is replaced.
        let replace = dst.exists();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (d, c) = (done.clone(), cancel.clone());
        let (s, t) = (src.clone(), dst.clone());
        let handle = std::thread::spawn(move || {
            mac_core::sparse::convert_raw(&s, &t, replace, &mut |n, _| {
                d.store(n, std::sync::atomic::Ordering::Relaxed);
                !c.load(std::sync::atomic::Ordering::Relaxed)
            })
        });
        self.status = format!("Converting {} to a sparse image...", src.display());
        self.job = Some(Job {
            src,
            dst,
            done,
            total,
            cancel,
            handle: Some(handle),
            started: std::time::Instant::now(),
        });
    }

    /// Collect the conversion if it has finished: its result in a message.
    /// Whether one is still running.
    pub fn poll_job(&mut self) -> bool {
        let finished = self
            .job
            .as_ref()
            .and_then(|j| j.handle.as_ref())
            .is_some_and(std::thread::JoinHandle::is_finished);
        if finished {
            self.finish_job();
        }
        self.job.is_some()
    }

    /// Wait for the conversion to end and collect it (tests, quitting).
    pub fn wait_job(&mut self) {
        if self.job.is_some() {
            self.finish_job();
        }
    }

    fn finish_job(&mut self) {
        let Some(mut job) = self.job.take() else {
            return;
        };
        let result = job.handle.take().map(std::thread::JoinHandle::join);
        let secs = job.started.elapsed().as_secs_f64();
        match result {
            Some(Ok(Ok(c))) => {
                let saved = c.size.saturating_sub(c.file_bytes);
                let text = format!(
                    "{} is now also a sparse image:\n{}\n\nDisk size {}; the file takes {} ({}% less): {} of its {} 1 MB chunks hold data, the empty ones are left out. {:.1} s.\n\nThe original is unchanged. Point a configuration at the sparse image to have Anubus use it in place instead of reading the whole disk into memory.",
                    job.src.display(),
                    job.dst.display(),
                    crate::browser::size_text(c.size),
                    crate::browser::size_text(c.file_bytes),
                    saved * 100 / c.size.max(1),
                    c.stored,
                    c.chunks,
                    secs
                );
                self.status = format!(
                    "Converted to {} ({} on disk).",
                    job.dst.display(),
                    crate::browser::size_text(c.file_bytes)
                );
                self.dialog = Some(Dialog::Message(text));
            }
            Some(Ok(Err(e))) if e.kind() == std::io::ErrorKind::Interrupted => {
                self.status = "Conversion stopped; nothing was written.".into();
            }
            Some(Ok(Err(e))) => self.fail(format!("{}: {e}", job.src.display())),
            _ => self.fail("The conversion stopped unexpectedly; nothing was written."),
        }
    }

    /// Carry out a command.
    pub fn run(&mut self, cmd: Cmd, host: &mut dyn Host) {
        match cmd {
            Cmd::ConvertToSparse(p) => self.convert_to_sparse(p, host),
            Cmd::ExtractRom => self.extract_rom(host),
            Cmd::CancelJob => {
                if let Some(j) = &self.job {
                    j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            Cmd::OpenImage(p) => {
                if let Some(path) = host.pick_image() {
                    self.run(Cmd::OpenPath(p, path), host);
                }
            }
            Cmd::OpenFolder(p) => {
                if let Some(path) = host.pick_folder("Open a Folder") {
                    self.guard(p, After::OpenHost(p, path));
                }
            }
            Cmd::OpenPath(p, path) => {
                if path.is_dir() {
                    self.guard(p, After::OpenHost(p, path));
                } else {
                    self.guard(p, After::OpenImage(p, path, None));
                }
            }
            Cmd::OpenPartition(p, path, index) => {
                self.guard(p, After::OpenImage(p, path, Some(index)))
            }
            Cmd::Close(p) => self.guard(p, After::Close(p)),
            Cmd::ChooseVolume(p) => {
                let Some(path) = self.panes[p].image_path().map(Path::to_path_buf) else {
                    return;
                };
                match mac_files::partitions(&path) {
                    Ok(parts) => {
                        let vols: Vec<Partition> =
                            parts.into_iter().filter(Partition::is_volume).collect();
                        if vols.len() > 1 {
                            self.dialog = Some(Dialog::Partition {
                                pane: p,
                                path,
                                parts: vols,
                            });
                        } else {
                            self.status = "This image has one volume.".into();
                        }
                    }
                    Err(e) => self.fail(format!("{}: {e}", path.display())),
                }
            }
            Cmd::NewImage(p) => {
                let driver = mac_files::blank::find_driver(&[
                    &std::env::current_dir().unwrap_or_default(),
                    &std::env::current_exe().unwrap_or_default(),
                    // The repository it was built from: the build output
                    // may be elsewhere (`.cargo/config.toml`'s target-dir).
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
                ])
                .and_then(|path| {
                    mac_files::blank::driver_from_file(&path)
                        .ok()
                        .map(|d| (path, d))
                });
                self.dialog = Some(Dialog::NewImage(Box::new(NewImage {
                    pane: p,
                    name: "Untitled".into(),
                    kind: mac_files::blank::Kind::Floppy1440,
                    custom: false,
                    custom_mb: "100".into(),
                    floppy: mac_files::blank::FloppyFormat::Raw,
                    driver,
                })));
            }
            Cmd::NewImageDriver(pick) => {
                let picked = if pick { host.pick_driver() } else { None };
                if let Some(Dialog::NewImage(n)) = &mut self.dialog {
                    if !pick {
                        n.driver = None;
                    } else if let Some(path) = picked {
                        match mac_files::blank::driver_from_file(&path) {
                            Ok(d) => {
                                n.driver = Some((path, d));
                                self.status.clear();
                            }
                            Err(e) => self.status = format!("{}: {e}", path.display()),
                        }
                    }
                }
            }
            Cmd::Save(p) => self.save(p),
            Cmd::Undo(p) => self.undo(p, true),
            Cmd::Redo(p) => self.undo(p, false),
            Cmd::Activate(p) => self.active = p.min(1),
            Cmd::Go(p, key) => {
                self.active = p;
                self.panes[p].go(&key);
            }
            Cmd::Up(p) => {
                self.active = p;
                self.panes[p].up();
            }
            Cmd::Open(p, key) => {
                self.active = p;
                let row = self.panes[p].rows.iter().find(|r| r.key == key).cloned();
                match row {
                    Some(r) if r.dir => {
                        self.panes[p].go(&key);
                    }
                    // A disk image in MacBinary or BinHex (a Disk Copy 6
                    // image, say) opens as one.
                    Some(r)
                        if !r.dir
                            && !r.image
                            && key_path(&key)
                                .is_some_and(|p| mac_core::ndif::open_wrapped(&p).is_some()) =>
                    {
                        if let Key::Host(path) = key {
                            self.run(Cmd::OpenPath(p, path), host);
                        }
                    }
                    Some(r) if r.image => {
                        if let Key::Host(path) = key {
                            self.run(Cmd::OpenPath(p, path), host);
                        }
                    }
                    Some(r) if r.text => self.run(Cmd::View, host),
                    Some(r) if r.picture => self.run(Cmd::Preview, host),
                    Some(_) => self.run(Cmd::Info, host),
                    None => {}
                }
            }
            Cmd::CopyAcross => self.across(false),
            Cmd::MoveAcross => self.across(true),
            Cmd::NewFolder => {
                let p = self.active;
                if let Some(why) = self.editable(p) {
                    return self.fail(why);
                }
                self.dialog = Some(Dialog::Name {
                    pane: p,
                    target: NameTarget::NewFolder,
                    text: "untitled folder".into(),
                });
            }
            Cmd::Rename => {
                let p = self.active;
                if let Some(why) = self.editable(p) {
                    return self.fail(why);
                }
                let ids = self.panes[p].selected_ids();
                let [id] = ids[..] else {
                    return self.fail("Select one item to rename.");
                };
                let name = self.panes[p]
                    .image()
                    .and_then(|v| v.doc.model.node(id))
                    .map(|n| n.name())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::Name {
                    pane: p,
                    target: NameTarget::Rename(id),
                    text: name,
                });
            }
            Cmd::Duplicate => {
                let p = self.active;
                if let Some(why) = self.editable(p) {
                    return self.fail(why);
                }
                let ids = self.panes[p].selected_ids();
                if ids.is_empty() {
                    return self.fail("Select what to duplicate.");
                }
                let r = self.change(p, "Duplicate", |m| {
                    ids.iter()
                        .map(|&id| m.duplicate(id, now_mac()))
                        .collect::<Result<Vec<_>, _>>()
                });
                if let Ok(new) = r {
                    self.status = format!("Duplicated {} item(s).", new.len());
                }
            }
            Cmd::Delete => {
                let p = self.active;
                if let Some(why) = self.editable(p) {
                    return self.fail(why);
                }
                let ids = self.panes[p].selected_ids();
                if ids.is_empty() {
                    return self.fail("Select what to delete.");
                }
                self.dialog = Some(Dialog::Delete { pane: p, ids });
            }
            Cmd::View => self.inspect(true),
            Cmd::Preview => self.inspect(false),
            Cmd::CloseInspector => self.inspector = None,
            Cmd::SavePng(name, png) => {
                let dir = match &self.panes[self.active].content {
                    Content::Image(v) => v.doc.path.parent().map(Path::to_path_buf),
                    Content::Host(h) => Some(h.dir.clone()),
                    Content::Empty => None,
                };
                if let Some(path) = host.save_file(&name, dir.as_deref()) {
                    match std::fs::write(&path, &png) {
                        Ok(()) => self.status = format!("Saved {}.", path.display()),
                        Err(e) => self.fail(format!("{}: {e}", path.display())),
                    }
                }
            }
            Cmd::Info => {
                let p = self.active;
                let ids = self.panes[p].selected_ids();
                let [id] = ids[..] else {
                    return self.fail("Select one item for Get Info.");
                };
                let Some(v) = self.panes[p].image() else {
                    return;
                };
                let (Some(n), Some(info)) = (v.doc.model.node(id), v.doc.model.get_info(id)) else {
                    return;
                };
                self.dialog = Some(Dialog::Info {
                    pane: p,
                    id,
                    edit: Box::new(InfoEdit::new(n.name(), n.dir, info)),
                });
            }
            Cmd::Export => {
                let p = self.active;
                let ids = self.panes[p].selected_ids();
                if ids.is_empty() || self.panes[p].image().is_none() {
                    return self.fail("Select files or folders on a disk image to export.");
                }
                if let Some(dest) = host.pick_folder("Export to a Host Folder") {
                    self.export(p, &ids, &dest);
                }
            }
            Cmd::Expand(p, key) => self.expand(p, &key, host),
            Cmd::Extract(p, key, other) => self.extract(p, &key, if other { 1 - p } else { p }),
            Cmd::Archive => {
                let p = self.active;
                let sel = self.panes[p].selection();
                if sel.is_empty() || matches!(self.panes[p].content, Content::Empty) {
                    return self.fail("Select the files and folders to archive.");
                }
                let stem = match &sel[..] {
                    [one] => self.panes[p].rows.iter().find(|r| &r.key == one).map(|r| {
                        let n = r.name.clone();
                        n.strip_suffix(".bin")
                            .or(n.strip_suffix(".hqx"))
                            .unwrap_or(&n)
                            .to_string()
                    }),
                    _ => None,
                }
                .unwrap_or_else(|| "Archive".into());
                self.dialog = Some(Dialog::Archive {
                    pane: p,
                    stem,
                    lzw: true,
                    wrap: mac_core::archive::Wrap::None,
                });
            }
            Cmd::Drop(p, paths) => self.drop_paths(p, paths),
            Cmd::SetEncoding(e) => self.encoding = e,
            Cmd::DialogOk => self.dialog_ok(host),
            Cmd::Discard => {
                if let Some(Dialog::Unsaved { pane, then }) = self.dialog.take() {
                    if then == After::Quit {
                        self.discarded[pane] = true;
                    }
                    self.after(then);
                }
            }
            Cmd::DialogCancel => {
                self.dialog = None;
                self.discarded = [false; 2];
            }
            Cmd::Quit => {
                // A conversion still running is stopped (its partial file
                // is removed) before the app goes.
                if let Some(j) = &self.job {
                    j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                self.wait_job();
                self.after(After::Quit);
            }
        }
        self.refresh_all();
    }

    /// Why pane `p` can't be edited, if it can't.
    fn editable(&self, p: usize) -> Option<String> {
        match &self.panes[p].content {
            Content::Image(v) => v.doc.read_only.clone(),
            Content::Host(_) => Some("Host folders are changed with your file manager; copy files onto a disk image to edit them.".into()),
            Content::Empty => Some("Open a disk image first.".into()),
        }
    }

    /// Change pane `p`'s volume (undoable), reporting a failure.
    fn change<T>(
        &mut self,
        p: usize,
        what: &str,
        f: impl FnOnce(&mut mac_files::VolumeModel) -> Result<T, Error>,
    ) -> Result<T, ()> {
        let Some(v) = self.panes[p].image_mut() else {
            return Err(());
        };
        match v.change(what, f) {
            Ok(x) => Ok(x),
            Err(e) => {
                self.fail(e);
                Err(())
            }
        }
    }

    /// Do `then`, asking first about pane `p`'s unsaved changes.
    fn guard(&mut self, p: usize, then: After) {
        if self.panes[p].dirty() {
            self.dialog = Some(Dialog::Unsaved { pane: p, then });
        } else {
            self.after(then);
        }
    }

    fn after(&mut self, then: After) {
        match then {
            After::Close(p) => {
                self.panes[p] = Pane::default();
                self.status = "Closed.".into();
            }
            After::OpenHost(p, path) => {
                self.panes[p] = Pane {
                    content: Content::Host(HostView { dir: path }),
                    ..Pane::default()
                };
                self.active = p;
            }
            After::OpenImage(p, path, index) => self.open_image(p, &path, index),
            After::Quit => {
                let next = (0..2).find(|&i| self.panes[i].dirty() && !self.discarded[i]);
                match next {
                    Some(i) => {
                        self.dialog = Some(Dialog::Unsaved {
                            pane: i,
                            then: After::Quit,
                        })
                    }
                    None => self.quit = true,
                }
            }
        }
    }

    fn open_image(&mut self, p: usize, path: &Path, index: Option<usize>) {
        let other = &self.panes[1 - p];
        if other.image_path().is_some_and(|o| same_file(o, path)) {
            return self.fail(format!(
                "{} is open in the {} pane already (an image can be open in one pane at a time).",
                path.display(),
                if p == 0 { "right" } else { "left" }
            ));
        }
        if index.is_none() {
            match mac_files::partitions(path) {
                Ok(parts) => {
                    let vols: Vec<Partition> =
                        parts.into_iter().filter(Partition::is_volume).collect();
                    if vols.len() > 1 {
                        self.dialog = Some(Dialog::Partition {
                            pane: p,
                            path: path.to_path_buf(),
                            parts: vols,
                        });
                        return;
                    }
                }
                Err(e) => return self.fail(format!("{}: {e}", path.display())),
            }
        }
        match Document::open(path, index) {
            Ok(doc) => {
                let ro = doc.read_only.clone();
                self.panes[p] = Pane {
                    content: Content::Image(Box::new(ImageView::new(doc))),
                    ..Pane::default()
                };
                self.active = p;
                self.status = match ro {
                    Some(why) => format!("Opened {} (read-only: {why}).", path.display()),
                    None => format!("Opened {}.", path.display()),
                };
            }
            Err(e) => self.fail(format!("{}: {e}", path.display())),
        }
    }

    fn save(&mut self, p: usize) {
        let Some(path) = self.panes[p].image_path().map(Path::to_path_buf) else {
            return;
        };
        // Files copied from this image into the other one are read from it
        // when the other is saved: save that one first.
        let o = 1 - p;
        let waits = self.panes[o]
            .image()
            .is_some_and(|v| v.dirty() && v.doc.model.refers_to(&path));
        if waits {
            self.save(o);
            if self.panes[o].dirty() {
                return;
            }
        }
        let Some(v) = self.panes[p].image_mut() else {
            return;
        };
        match v.save(now_unix()) {
            Ok(s) => {
                self.status = format!(
                    "Saved {} ({} files, {} folders, {} free; the previous version is {}).",
                    path.display(),
                    s.files,
                    s.folders,
                    crate::browser::size_text(s.free_bytes),
                    s.backup.display()
                );
            }
            Err(e) => self.fail(format!("{}: {e}", path.display())),
        }
    }

    fn undo(&mut self, p: usize, undo: bool) {
        self.active = p;
        let Some(v) = self.panes[p].image_mut() else {
            return;
        };
        let done = if undo { v.undo() } else { v.redo() };
        self.status = match done {
            Some(what) => format!("{} {what}.", if undo { "Undid" } else { "Redid" }),
            None => format!("Nothing to {}.", if undo { "undo" } else { "redo" }),
        };
    }

    /// Copy or move the active pane's selection into the other pane.
    fn across(&mut self, moving: bool) {
        let s = self.active;
        let what = if moving { "Move" } else { "Copy" };
        let sel = self.panes[s].selection();
        if sel.is_empty() {
            return self.fail("Select what to copy in the active pane.");
        }
        let [a, b] = &mut self.panes;
        let (src, dst) = if s == 0 { (a, b) } else { (b, a) };
        let now = now_mac();
        let result: Result<String, Error> = match (&mut src.content, &mut dst.content) {
            (_, Content::Empty) => Err(Error::Io(
                "Open a disk image or a folder in the other pane first.".into(),
            )),
            (Content::Image(sv), Content::Image(dv)) => {
                let ids = src
                    .browser
                    .selection(&src.rows)
                    .into_iter()
                    .filter_map(key_id)
                    .collect::<Vec<_>>();
                let to = dv.cwd;
                let src_doc = &sv.doc;
                dv.change(what, |m| transfer::copy_between(src_doc, &ids, m, to, now))
                    .and_then(|new| {
                        if moving {
                            sv.change("Move", |m| {
                                ids.iter().try_for_each(|&id| m.delete(id, now).map(|_| ()))
                            })?;
                        }
                        Ok(format!(
                            "{what} of {} item(s) done; save both disks to keep it.",
                            new.len()
                        ))
                    })
            }
            (Content::Image(sv), Content::Host(h)) => {
                let ids = src
                    .browser
                    .selection(&src.rows)
                    .into_iter()
                    .filter_map(key_id)
                    .collect::<Vec<_>>();
                let disk = mac_core::hfs_read::open_file(&sv.doc.path).map_err(Error::from);
                disk.and_then(|disk| {
                    transfer::export(&sv.doc.model, &*disk, &ids, &h.dir, self.encoding)
                })
                .and_then(|r| {
                    if !r.errors.is_empty() {
                        return Err(Error::Io(r.errors.join("; ")));
                    }
                    if moving {
                        sv.change("Move", |m| {
                            ids.iter().try_for_each(|&id| m.delete(id, now).map(|_| ()))
                        })?;
                    }
                    Ok(format!(
                        "Exported {} file(s) and {} folder(s) as {}{}.",
                        r.files,
                        r.folders,
                        self.encoding.label(),
                        if r.lost_forks > 0 {
                            format!("; {} resource fork(s) left behind", r.lost_forks)
                        } else {
                            String::new()
                        }
                    ))
                })
            }
            (Content::Host(_), Content::Image(dv)) => {
                let paths: Vec<PathBuf> = sel.iter().filter_map(key_path).collect();
                let to = dv.cwd;
                let opts = self.import.clone();
                dv.change(what, |m| transfer::import(m, to, &paths, &opts, now))
                    .map(|(r, _)| {
                        format!(
                            "Copied {} file(s) and {} folder(s) onto the disk{}{}.",
                            r.files,
                            r.folders,
                            if moving {
                                " (the host files stay where they are)"
                            } else {
                                ""
                            },
                            if r.errors.is_empty() {
                                String::new()
                            } else {
                                format!("; {}", r.errors.join("; "))
                            }
                        )
                    })
            }
            (Content::Host(_), Content::Host(_)) => Err(Error::Io(
                "Use your file manager to copy between host folders.".into(),
            )),
            (Content::Empty, _) => Err(Error::Io("Nothing is open in the active pane.".into())),
        };
        match result {
            Ok(msg) => self.status = msg,
            Err(e) => self.fail(e),
        }
    }

    fn export(&mut self, p: usize, ids: &[u32], dest: &Path) {
        let Some(v) = self.panes[p].image() else {
            return;
        };
        let r = mac_core::hfs_read::open_file(&v.doc.path)
            .map_err(Error::from)
            .and_then(|disk| transfer::export(&v.doc.model, &*disk, ids, dest, self.encoding));
        match r {
            Ok(r) => {
                self.status = format!(
                    "Exported {} file(s), {} folder(s) to {} as {}; {} unchanged, {} error(s).",
                    r.files,
                    r.folders,
                    dest.display(),
                    self.encoding.label(),
                    r.unchanged,
                    r.errors.len()
                )
            }
            Err(e) => self.fail(e),
        }
    }

    /// Host files dropped on pane `p`: copied onto a volume, or, on an
    /// empty or host pane, an image or folder opened.
    fn drop_paths(&mut self, p: usize, paths: Vec<PathBuf>) {
        self.active = p;
        if paths.is_empty() {
            return;
        }
        if self.panes[p].image().is_some() {
            if let Some(why) = self.editable(p) {
                return self.fail(why);
            }
            let to = self.panes[p].image().map_or(2, |v| v.cwd);
            let opts = self.import.clone();
            let now = now_mac();
            if let Ok((r, _)) =
                self.change(p, "Drop", |m| transfer::import(m, to, &paths, &opts, now))
            {
                self.status = format!(
                    "Copied {} file(s) and {} folder(s) onto the disk.",
                    r.files, r.folders
                );
            }
            return;
        }
        let first = paths[0].clone();
        if first.is_dir() {
            self.guard(p, After::OpenHost(p, first));
        } else {
            self.guard(p, After::OpenImage(p, first, None));
        }
    }

    /// Expand an archive on pane `p` into a new disk image, opened in the
    /// other pane.
    fn expand(&mut self, p: usize, key: &Key, host: &mut dyn Host) {
        let read = match (&self.panes[p].content, key) {
            (Content::Image(v), Key::Item(id)) => (|| {
                let n = v.doc.model.node(*id).ok_or(Error::NotFound(*id))?;
                let disk = mac_core::hfs_read::open_file(&v.doc.path)?;
                Ok::<_, Error>((n.name(), n.data.read(&*disk)?))
            })(),
            (Content::Host(_), Key::Host(path)) => std::fs::read(path)
                .map(|b| {
                    (
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        b,
                    )
                })
                .map_err(Error::from),
            _ => return,
        };
        let (name, data) = match read {
            Ok(x) => x,
            Err(e) => return self.fail(e),
        };
        let made = match mac_core::archive::to_image(&name, &data, now_unix()) {
            Ok(m) => m,
            Err(e) => return self.fail(format!("\"{name}\" can't be expanded: {e}")),
        };
        // Next to the archive (its disk image's folder, or the host folder),
        // under a name no file there has.
        let dir = match &self.panes[p].content {
            Content::Image(v) => v.doc.path.parent().map(Path::to_path_buf),
            Content::Host(h) => Some(h.dir.clone()),
            Content::Empty => None,
        };
        let (stem, ext) = match &made.inner {
            Some(inner) => match inner.rsplit_once('.') {
                Some((s, e)) => (s.to_string(), e.to_string()),
                None => (inner.clone(), "image".to_string()),
            },
            None => (made.volume.clone(), "dsk".to_string()),
        };
        let taken = |n: &str| dir.as_ref().is_some_and(|d| d.join(n).exists());
        let file = std::iter::once(format!("{stem}.{ext}"))
            .chain(std::iter::once(format!("{stem}-expanded.{ext}")))
            .chain((2..).map(|i| format!("{stem}-expanded {i}.{ext}")))
            .find(|n| !taken(n))
            .unwrap_or_default();
        let Some(path) = host.save_image(&file, dir.as_deref()) else {
            return;
        };
        // Never over an image a pane has open (the archive's own disk among
        // them): its catalog would no longer match the file.
        if let Some(i) = (0..2).find(|&i| {
            self.panes[i]
                .image_path()
                .is_some_and(|o| same_file(o, &path))
        }) {
            return self.fail(format!(
                "{} is open in the {} pane; save the expanded disk under another name.",
                path.display(),
                if i == 0 { "left" } else { "right" }
            ));
        }
        let tmp = path.with_extension("expand-tmp");
        let written = std::fs::write(&tmp, &made.bytes).and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return self.fail(format!("{}: {e}", path.display()));
        }
        let o = 1 - p;
        self.guard(o, After::OpenImage(o, path.clone(), None));
        self.status = format!("Expanded \"{name}\" into {}.", path.display());
    }

    /// Show the selected file's text (a volume's data fork as Mac text, a
    /// host file as UTF-8 or Mac Roman), at most 4 MB of it.
    /// The bytes of an archive row: a volume file's data fork, or a host
    /// file.
    fn archive_bytes(&self, p: usize, key: &Key) -> Result<(String, Vec<u8>), Error> {
        match (&self.panes[p].content, key) {
            (Content::Image(v), Key::Item(id)) => {
                let n = v.doc.model.node(*id).ok_or(Error::NotFound(*id))?;
                let disk = mac_core::hfs_read::open_file(&v.doc.path)?;
                Ok((n.name(), n.data.read(&*disk)?))
            }
            (Content::Host(_), Key::Host(path)) => Ok((
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                std::fs::read(path)?,
            )),
            _ => Err(Error::Io("Select an archive.".into())),
        }
    }

    /// Extract the archive `key` of pane `p` into the folder pane `t` shows:
    /// onto a volume (undoable) or a host folder (in the export encoding).
    fn extract(&mut self, p: usize, key: &Key, t: usize) {
        let (name, data) = match self.archive_bytes(p, key) {
            Ok(x) => x,
            Err(e) => return self.fail(e),
        };
        let items = match mac_core::archive::items(&data) {
            Ok(i) => i,
            Err(e) => return self.fail(format!("\"{name}\" can't be extracted: {e}")),
        };
        let n = items.len();
        let now = now_mac();
        match &self.panes[t].content {
            Content::Image(_) => {
                if let Some(why) = self.editable(t) {
                    return self.fail(why);
                }
                let to = self.panes[t].image().map_or(2, |v| v.cwd);
                if self
                    .change(t, "Extract", |m| {
                        mac_files::archive::extract_into(m, to, items, now)
                    })
                    .is_ok()
                {
                    self.status = format!(
                        "Extracted {n} item(s) from \"{name}\" onto the disk; save to keep them."
                    );
                }
            }
            Content::Host(h) => {
                match mac_files::archive::extract_to_host(&items, &h.dir, self.encoding) {
                    Ok(r) => {
                        self.status = format!(
                            "Extracted \"{name}\": {} file(s), {} folder(s) as {}{}.",
                            r.files,
                            r.folders,
                            self.encoding.label(),
                            if r.errors.is_empty() {
                                String::new()
                            } else {
                                format!("; {}", r.errors.join("; "))
                            }
                        )
                    }
                    Err(e) => self.fail(e),
                }
            }
            Content::Empty => self.fail("Open a disk image or a folder to extract into."),
        }
    }

    /// Pack pane `p`'s selection into an archive: into the folder the other
    /// pane shows, or where the save dialog says when it shows nothing.
    fn archive(
        &mut self,
        p: usize,
        stem: &str,
        lzw: bool,
        wrap: mac_core::archive::Wrap,
        host: &mut dyn Host,
    ) {
        let method = if lzw {
            mac_core::sit_write::Method::Lzw
        } else {
            mac_core::sit_write::Method::Stored
        };
        let entries = match &self.panes[p].content {
            Content::Image(v) => {
                let ids = self.panes[p].selected_ids();
                mac_core::hfs_read::open_file(&v.doc.path)
                    .map_err(Error::from)
                    .and_then(|disk| {
                        mac_files::archive::entries_from_volume(&v.doc.model, &*disk, &ids)
                    })
            }
            Content::Host(_) => {
                mac_files::archive::entries_from_host(&self.panes[p].selected_paths(), &self.import)
            }
            Content::Empty => return,
        };
        let made = match entries.and_then(|e| mac_files::archive::make(&e, stem, method, wrap)) {
            Ok(m) => m,
            Err(e) => return self.fail(e),
        };
        let what = format!(
            "{} ({} item(s), {}, checked by reading it back)",
            made.file_name,
            made.items,
            crate::browser::size_text(made.sit_len as u64)
        );
        let t = 1 - p;
        match &self.panes[t].content {
            Content::Image(_) => {
                if let Some(why) = self.editable(t) {
                    return self.fail(why);
                }
                let to = self.panes[t].image().map_or(2, |v| v.cwd);
                let now = now_mac();
                let mac = made.mac;
                if self
                    .change(t, "Archive", |m| m.add_mac_file(to, mac, now))
                    .is_ok()
                {
                    self.status =
                        format!("Archived into {what} on the other disk; save to keep it.");
                }
            }
            Content::Host(h) => {
                let path = h.dir.join(&made.file_name);
                self.write_new(&path, &made.bytes, &what);
            }
            Content::Empty => {
                let dir = match &self.panes[p].content {
                    Content::Image(v) => v.doc.path.parent().map(Path::to_path_buf),
                    Content::Host(h) => Some(h.dir.clone()),
                    Content::Empty => None,
                };
                if let Some(path) = host.save_file(&made.file_name, dir.as_deref()) {
                    self.write_new(&path, &made.bytes, &what);
                }
            }
        }
    }

    /// Write a new host file, never over an image a pane has open or a
    /// file that is there (the name gets a number then).
    fn write_new(&mut self, path: &Path, bytes: &[u8], what: &str) {
        if (0..2).any(|i| {
            self.panes[i]
                .image_path()
                .is_some_and(|o| same_file(o, path))
        }) {
            return self.fail(format!(
                "{} is open in a pane; choose another name.",
                path.display()
            ));
        }
        let mut target = path.to_path_buf();
        let mut n = 2;
        while target.exists() && std::fs::read(&target).map_or(true, |b| b != bytes) {
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (stem, ext) = name.split_once('.').unwrap_or((&name, ""));
            let dot = if ext.is_empty() { "" } else { "." };
            target = path.with_file_name(format!("{stem} ({n}){dot}{ext}"));
            n += 1;
        }
        match std::fs::write(&target, bytes) {
            Ok(()) => self.status = format!("Archived into {} ({what}).", target.display()),
            Err(e) => self.fail(format!("{}: {e}", target.display())),
        }
    }

    /// Open the inspector on the selected file: a volume file with both
    /// forks, or a host file (MacBinary, BinHex and AppleDouble read as the
    /// Mac file they hold). `text` opens it on its Text tab.
    fn inspect(&mut self, text: bool) {
        let p = self.active;
        let sel = self.panes[p].selection();
        let [key] = &sel[..] else {
            return self.fail("Select one file to preview.");
        };
        let opened = match (&self.panes[p].content, key) {
            (Content::Image(v), Key::Item(id)) => (|| {
                let n = v.doc.model.node(*id).ok_or(Error::NotFound(*id))?;
                if n.dir {
                    return Err(Error::Io(
                        "A folder has nothing to preview; open it.".into(),
                    ));
                }
                let disk = mac_core::hfs_read::open_file(&v.doc.path)?;
                Ok((n.name(), v.doc.model.mac_file(*id, &*disk)?, false))
            })(),
            (Content::Host(_), Key::Host(path)) => (|| {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if path.is_dir() {
                    return Err(Error::Io(
                        "A folder has nothing to preview; open it.".into(),
                    ));
                }
                let bytes = std::fs::read(path)?;
                let side = path.with_file_name(mac_core::appledouble::header_name(&name));
                let companion = std::fs::read(side).ok();
                let (f, kind) = mac_files::transfer::decode_host_file(
                    &name,
                    bytes,
                    companion.as_deref(),
                    &self.import,
                    0,
                );
                Ok((name, f, kind == "data"))
            })(),
            _ => return,
        };
        match opened {
            Ok((title, file, host_text)) => {
                let ins = crate::inspect::Inspector::new(title, file, host_text);
                self.inspector = Some(if text {
                    ins.with_tab(crate::inspect::Tab::Text)
                } else {
                    ins
                });
            }
            Err(e) => self.fail(e),
        }
    }

    fn dialog_ok(&mut self, host: &mut dyn Host) {
        let Some(d) = self.dialog.take() else {
            return;
        };
        match d {
            Dialog::Message(_) => {}
            Dialog::Partition { .. } => {}
            Dialog::RomModel {
                update,
                models,
                choice,
            } => {
                let model = models.get(choice).cloned();
                self.build_rom(&update, model.as_deref(), host);
            }
            Dialog::Name { pane, target, text } => {
                let now = now_mac();
                let r = match target {
                    NameTarget::NewFolder => {
                        let cwd = self.panes[pane].image().map_or(2, |v| v.cwd);
                        self.change(pane, "New Folder", |m| m.make_folder(cwd, &text, now))
                            .map(|_| ())
                    }
                    NameTarget::Rename(id) => {
                        self.change(pane, "Rename", |m| m.rename(id, &text, now))
                    }
                };
                if r.is_err() {
                    // Ask again with the text kept (the error is in the status).
                    let msg = self.status.clone();
                    self.dialog = Some(Dialog::Name { pane, target, text });
                    self.status = msg;
                }
            }
            Dialog::Info { pane, id, edit } => match edit.result() {
                Ok(info) => {
                    let _ = self.change(pane, "Get Info", |m| m.set_info(id, &info));
                }
                Err(e) => {
                    self.status = e;
                    self.dialog = Some(Dialog::Info { pane, id, edit });
                }
            },
            Dialog::Archive {
                pane,
                stem,
                lzw,
                wrap,
            } => {
                let fitted = mac_files::fit_name(stem.trim(), 31 - 8);
                let stem = mac_core::hfs_read::mac_roman(&fitted);
                self.archive(pane, &stem, lzw, wrap, host);
            }
            Dialog::NewImage(n) => {
                let spec = match n.spec() {
                    Ok(s) => s,
                    Err(e) => {
                        self.status = e;
                        self.dialog = Some(Dialog::NewImage(n));
                        return;
                    }
                };
                let file = format!("{}.{}", crate::browser_safe(&spec.name), spec.extension());
                let dir = self.panes[n.pane].host_dir().map(Path::to_path_buf);
                let Some(path) = host.save_image(&file, dir.as_deref()) else {
                    self.dialog = Some(Dialog::NewImage(n));
                    return;
                };
                if self
                    .panes
                    .iter()
                    .any(|p| p.image_path().is_some_and(|o| same_file(o, &path)))
                {
                    self.dialog = Some(Dialog::NewImage(n));
                    self.status = format!("{} is open; choose another name.", path.display());
                    return;
                }
                if path.exists() {
                    self.dialog = Some(Dialog::NewImage(n));
                    self.status = format!(
                        "{} exists; choose a new name (a new image never replaces a file).",
                        path.display()
                    );
                    return;
                }
                match mac_files::blank::create(&path, &spec, mac_files::unix_now()) {
                    Ok(_) => {
                        let what = spec.kind.label();
                        let driver = match (&spec.kind, &spec.driver) {
                            (mac_files::blank::Kind::HardDisk(_), None) => {
                                " (no driver: a Mac won't mount it until one is installed)"
                            }
                            _ => "",
                        };
                        // Refresh a host pane showing that folder.
                        for pane in self.panes.iter_mut().take(2) {
                            if pane.host_dir().is_some() {
                                let _ = pane.refresh();
                            }
                        }
                        self.run(Cmd::OpenPath(n.pane, path.clone()), host);
                        if !self.status.starts_with("Opened") {
                            return;
                        }
                        self.status = format!("Made {what} {}{driver}.", path.display());
                    }
                    Err(e) => self.fail(format!("{}: {e}", path.display())),
                }
            }
            Dialog::Delete { pane, ids } => {
                let now = now_mac();
                if let Ok(n) = self.change(pane, "Delete", |m| {
                    ids.iter()
                        .map(|&id| m.delete(id, now))
                        .sum::<Result<usize, _>>()
                }) {
                    self.status =
                        format!("Deleted {n} item(s); Undo brings them back until you save.");
                }
            }
            Dialog::Unsaved { pane, then } => {
                // "Save": save, then carry on.
                self.save(pane);
                if !self.panes[pane].dirty() {
                    self.after(then);
                }
            }
        }
    }
}

fn key_id(k: Key) -> Option<u32> {
    match k {
        Key::Item(id) => Some(id),
        Key::Host(_) => None,
    }
}

fn key_path(k: &Key) -> Option<PathBuf> {
    match k {
        Key::Host(p) => Some(p.clone()),
        Key::Item(_) => None,
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_dates_parse() {
        assert_eq!(code4("TEXT"), Some(*b"TEXT"));
        assert_eq!(code4("ab"), Some(*b"ab  "));
        assert_eq!(code4("toolong"), None);
        let t = parse_date("2000-02-29 13:45").unwrap();
        assert_eq!(
            crate::browser::date_text(i64::from(t) - 2_082_844_800),
            "2000-02-29 13:45"
        );
        assert_eq!(parse_date("1904-01-01"), Some(0));
        assert_eq!(parse_date("2000-13-01 00:00"), None);
        assert_eq!(parse_date("soon"), None);
    }
}
