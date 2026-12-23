//! Packing host folders on a worker thread, so that a folder of gigabytes
//! never holds the window back: the app opens with a machine that does not
//! run, shows the progress, and builds the real machine when the worker
//! reports (`App::poll_pack`).
//!
//! [`pack_folder`] packs one folder: the old image's unsynced changes are
//! copied into the folder first ("salvage", see `packcache`), then the
//! folder is read into a volume, written as a sparse image beside the old
//! one and renamed over it, and its record saved. [`PackJob`] runs it for
//! each folder of a profile on a thread, with the progress in a shared
//! [`Status`] and the result on a channel. Dropping the job (another
//! configuration started, the app quitting) stops the worker at its next
//! file or megabyte written: the image is then left as it was, since
//! only a complete one is renamed into place.

use crate::builder::{image_holds, newest_change, write_sparse, FolderDisk, FolderSpec, Prepacked};
use crate::packcache;
use mac_core::hostpack::{PackProgress, CANCELLED};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Instant;

/// What a pack is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// Not started yet (an earlier pack is stopping first).
    Waiting,
    /// Copying what the Mac changed on the old image into the folder.
    Salvaging,
    /// Reading the folder's files.
    Reading,
    /// Building the volume in memory.
    Building,
    /// Comparing with the old image, or writing the new one.
    Writing,
}

/// How far a [`PackJob`] has got.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Status {
    /// The folder's name.
    pub(crate) folder: String,
    pub(crate) stage: Stage,
    /// Bytes done and in all at this stage (reading: the folder's files;
    /// writing: the image).
    pub(crate) done: u64,
    pub(crate) total: u64,
    /// Which folder of how many (from 0).
    pub(crate) index: usize,
    pub(crate) count: usize,
}

impl Status {
    /// The share done, 0 to 1: reading counts for most of it.
    pub(crate) fn fraction(&self) -> f32 {
        let part = |d: u64, t: u64| {
            if t == 0 {
                0.0
            } else {
                (d as f64 / t as f64).min(1.0)
            }
        };
        let within = match self.stage {
            Stage::Waiting | Stage::Salvaging => 0.0,
            Stage::Reading => 0.8 * part(self.done, self.total),
            Stage::Building => 0.8,
            Stage::Writing => 0.85 + 0.15 * part(self.done, self.total),
        };
        ((self.index as f64 + within) / self.count.max(1) as f64) as f32
    }

    /// One line: what is being done, to which folder, how far.
    pub(crate) fn text(&self) -> String {
        let what = match self.stage {
            Stage::Waiting => "Waiting to pack".to_string(),
            Stage::Salvaging => "Copying the Mac's changes back from".to_string(),
            Stage::Reading => format!(
                "Reading ({} of {})",
                human_size(self.done),
                human_size(self.total)
            ),
            Stage::Building => "Building the volume of".to_string(),
            Stage::Writing => "Writing the disk image of".to_string(),
        };
        let of = if self.count > 1 {
            format!(" (folder {} of {})", self.index + 1, self.count)
        } else {
            String::new()
        };
        match self.stage {
            Stage::Reading => format!("Packing the host folder {}: {what}{of}", self.folder),
            _ => format!("{what} the host folder {}{of}", self.folder),
        }
    }
}

/// `bytes` for people: `9.2 GB`, `512 MB`, `12 KB`.
pub(crate) fn human_size(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b >= K * K * K {
        format!("{:.1} GB", b / (K * K * K))
    } else if b >= K * K {
        format!("{:.0} MB", b / (K * K))
    } else if b >= K {
        format!("{:.0} KB", b / K)
    } else {
        format!("{bytes} bytes")
    }
}

fn folder_name(spec: &FolderSpec) -> String {
    spec.folder.file_name().map_or_else(
        || spec.folder.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Copy what the Mac changed on `spec`'s old image since the folder and
/// the volume last agreed into the folder (see `packcache`), before the
/// image is packed again. Nothing when there is no such agreement or the
/// image is damaged. How many files were written.
fn salvage(spec: &FolderSpec) -> usize {
    let Some((map, since)) = packcache::last_agreement(&spec.image, &spec.folder) else {
        return 0;
    };
    let Ok(image) = mac_core::sparse::SparseImage::open_read_only(&spec.image) else {
        return 0;
    };
    let Ok(vol) = mac_core::hfs_read::Volume::open(&image) else {
        return 0;
    };
    let r = mac_core::hostpack::sync_back_since(&vol, &spec.folder, &map, Some(&since));
    if !r.written.is_empty() {
        eprintln!(
            "host folder: {} file(s) the Mac changed on {} copied back before packing it again",
            r.written.len(),
            spec.image.display()
        );
    }
    for e in r.errors {
        eprintln!("host folder: {e}");
    }
    r.written.len()
}

/// Pack the folder of `spec` into its image and record it (`packcache`),
/// telling `status` how far it has got (stage, done, total); when `status`
/// returns false the pack stops with the error [`CANCELLED`] and the image
/// is left as it was. Says on standard error when the pack starts and ends.
pub(crate) fn pack_folder(
    spec: &FolderSpec,
    status: &mut dyn FnMut((Stage, u64, u64)) -> bool,
) -> Result<FolderDisk, String> {
    let name = folder_name(spec);
    let started = Instant::now();
    let mut listing = packcache::listing(&spec.folder);
    eprintln!(
        "packing {name} ({})\u{2026}",
        human_size(listing.map_or(0, |l| l.bytes))
    );
    if !status((Stage::Salvaging, 0, 0)) {
        return Err(CANCELLED.into());
    }
    if salvage(spec) > 0 {
        listing = packcache::listing(&spec.folder);
    }
    let total = listing.map_or(0, |l| l.bytes);
    // The volume's dates: the newest change in the folder (or now, if
    // none can be read), so an unchanged folder packs to the same bytes
    // from launch to launch (see `image_holds` below).
    let now = newest_change(&spec.folder).unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_secs())
    });
    let packed = mac_core::hostpack::pack_folder_disk_with(
        &spec.folder,
        &spec.driver,
        spec.ata.as_deref(),
        now,
        &mut |p| match p {
            PackProgress::Read { bytes, .. } => status((Stage::Reading, bytes, total)),
            PackProgress::Building => status((Stage::Building, 0, 0)),
        },
    )
    .map_err(|e| {
        if e == CANCELLED {
            e
        } else {
            format!("{}: {e}", spec.folder.display())
        }
    })?;
    if let Some(dir) = spec.image.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let since = mac_core::hfs_read::Volume::open(&packed.hda)
        .map(|v| mac_core::hostpack::snapshot(&v))
        .unwrap_or_default();
    let len = packed.hda.len() as u64;
    if !status((Stage::Writing, 0, len)) {
        return Err(CANCELLED.into());
    }
    // The same folder packs to the same bytes: an image already holding
    // them is left alone (a 2.7 GB folder took 2.7 s to write, and the
    // system then wrote it out while the Mac started). A flat image from
    // before is replaced by a sparse one, which the machine uses in place.
    if !image_holds(&spec.image, &packed.hda) {
        write_sparse(&spec.image, &packed.hda, &mut |done, total| {
            status((Stage::Writing, done, total))
        })
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::Interrupted {
                CANCELLED.to_string()
            } else {
                format!("{}: {e}", spec.image.display())
            }
        })?;
    }
    let f = FolderDisk {
        id: spec.id,
        folder: spec.folder.clone(),
        image: spec.image.clone(),
        map: packed.map,
        since,
        listing: listing.map(|l| l.hash),
        driver: spec.driver_hash,
        agreed: std::time::SystemTime::now(),
    };
    if f.listing.is_some() {
        packcache::save(&f.image, &crate::builder::folder_state(&f));
    }
    eprintln!("packed {name} in {:.1} s", started.elapsed().as_secs_f64());
    Ok(f)
}

/// The host folders of a profile being packed on a worker thread.
pub(crate) struct PackJob {
    status: Arc<Mutex<Status>>,
    cancel: Arc<AtomicBool>,
    done: mpsc::Receiver<Prepacked>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Every status the worker set, in order: a test checks the stages
    /// from this, since polling can miss a short one on a busy machine.
    #[cfg(test)]
    log: Arc<Mutex<Vec<Status>>>,
}

impl PackJob {
    /// Pack `todo` on a new thread. `after`, a job for another
    /// configuration, is stopped first and waited for (it may be writing
    /// the same image).
    pub(crate) fn start(todo: Vec<FolderSpec>, after: Option<PackJob>) -> PackJob {
        let first = Status {
            folder: todo.first().map(folder_name).unwrap_or_default(),
            stage: Stage::Waiting,
            done: 0,
            total: 0,
            index: 0,
            count: todo.len(),
        };
        if let Some(a) = &after {
            a.cancel();
        }
        let status = Arc::new(Mutex::new(first));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = mpsc::channel();
        let (shared, stop) = (status.clone(), cancel.clone());
        #[cfg(test)]
        let log = Arc::new(Mutex::new(Vec::new()));
        #[cfg(test)]
        let logged = log.clone();
        let thread = std::thread::Builder::new()
            .name("host folder pack".into())
            .spawn(move || {
                if let Some(a) = after {
                    a.stop(None);
                }
                let mut out = Prepacked::default();
                let count = todo.len();
                for (index, spec) in todo.iter().enumerate() {
                    let folder = folder_name(spec);
                    let r = pack_folder(spec, &mut |(stage, d, t)| {
                        let now = Status {
                            folder: folder.clone(),
                            stage,
                            done: d,
                            total: t,
                            index,
                            count,
                        };
                        #[cfg(test)]
                        logged
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push(now.clone());
                        *shared.lock().unwrap_or_else(PoisonError::into_inner) = now;
                        !stop.load(Ordering::Relaxed)
                    });
                    match r {
                        Ok(f) => out.done.push(f),
                        Err(e) if e == CANCELLED => {
                            eprintln!("packing {folder} stopped");
                            return;
                        }
                        Err(e) => {
                            eprintln!("host folder: {e}");
                            out.failed.push((spec.id, e));
                        }
                    }
                }
                let _ = tx.send(out);
            })
            .expect("start the packing thread");
        PackJob {
            status,
            cancel,
            done,
            thread: Some(thread),
            #[cfg(test)]
            log,
        }
    }

    /// Every status the worker has set so far.
    #[cfg(test)]
    fn history(&self) -> Vec<Status> {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How far it has got.
    pub(crate) fn status(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The folders, once the worker is done (an error if it died).
    pub(crate) fn poll(&self) -> Option<Result<Prepacked, String>> {
        match self.done.try_recv() {
            Ok(p) => Some(Ok(p)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Packing the host folder stopped unexpectedly.".into()))
            }
        }
    }

    /// Ask the worker to stop at its next file or megabyte.
    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Stop the worker and wait for it, at most `limit` (it does not stop
    /// while it builds the volume in memory). Whether it has ended.
    pub(crate) fn stop(mut self, limit: Option<std::time::Duration>) -> bool {
        self.cancel();
        let Some(thread) = self.thread.take() else {
            return true;
        };
        match limit {
            None => {
                let _ = thread.join();
                true
            }
            Some(limit) => {
                let until = Instant::now() + limit;
                while !thread.is_finished() && Instant::now() < until {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                thread.is_finished()
            }
        }
    }
}

impl Drop for PackJob {
    /// A job dropped (another configuration started) stops its worker.
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_core::fixtures::ScratchDir;
    use std::time::Duration;

    fn spec(dir: &ScratchDir, name: &str, files: usize, size: usize) -> FolderSpec {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for i in 0..files {
            std::fs::write(folder.join(format!("file {i}.txt")), vec![i as u8; size]).unwrap();
        }
        FolderSpec {
            id: 1,
            folder,
            image: dir.join(&format!("{name}_ID1.hda")),
            driver: vec![0; 512],
            ata: None,
            driver_hash: 7,
        }
    }

    /// Wait for the job, polling as the app does: the result, the
    /// statuses seen, and how many polls found it still running.
    fn finish(job: &PackJob) -> (Result<Prepacked, String>, Vec<Status>, usize) {
        let mut seen: Vec<Status> = Vec::new();
        let mut running = 0;
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            let s = job.status();
            if seen.last() != Some(&s) {
                seen.push(s);
            }
            if let Some(r) = job.poll() {
                return (r, seen, running);
            }
            running += 1;
            assert!(Instant::now() < until, "the pack did not finish");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn sizes_read_as_people_write_them() {
        assert_eq!(human_size(9_846_220_472), "9.2 GB");
        assert_eq!(human_size(512 << 20), "512 MB");
        assert_eq!(human_size(12 << 10), "12 KB");
        assert_eq!(human_size(5), "5 bytes");
    }

    /// The worker packs while the caller goes on (`poll` says nothing
    /// until it is done), its progress climbs through the stages, and its
    /// folders come back with their images written and recorded, which
    /// the next build then finds ready.
    #[test]
    fn a_worker_packs_while_the_caller_runs() {
        let dir = ScratchDir::new("packjob-run");
        let s = spec(&dir, "Games", 40, 64 << 10);
        let job = PackJob::start(vec![s.clone()], None);
        assert!(job.poll().is_none(), "the caller goes on at once");
        let (r, polled, running) = finish(&job);
        assert!(running > 1, "polled {running} times while it ran");
        // What the polls saw only ever went forward.
        let fractions: Vec<f32> = polled.iter().map(Status::fraction).collect();
        assert!(fractions.windows(2).all(|w| w[0] <= w[1]), "{fractions:?}");
        let pre = r.expect("packed");
        assert!(pre.failed.is_empty(), "{:?}", pre.failed);
        assert_eq!(pre.done.len(), 1);
        let f = &pre.done[0];
        assert_eq!(f.map.len(), 40);
        assert!(!f.since.is_empty(), "the catalog as packed");
        assert!(mac_core::sparse::is_sparse_file(&s.image));
        assert!(packcache::record_path(&s.image).is_file());
        // The progress went forward, through reading to writing: every
        // status the worker set, as a poll on a busy machine can miss
        // the short reading stage.
        let seen = job.history();
        let fractions: Vec<f32> = seen.iter().map(Status::fraction).collect();
        assert!(fractions.windows(2).all(|w| w[0] <= w[1]), "{fractions:?}");
        assert!(seen.iter().any(|s| s.stage == Stage::Reading));
        assert!(seen.iter().any(|s| s.stage == Stage::Writing));
        assert!(seen.iter().all(|s| s.folder == "Games"));
        let reading = seen.iter().rfind(|s| s.stage == Stage::Reading).unwrap();
        assert_eq!(reading.total, 40 * (64 << 10));
        assert!(reading.text().contains("Games"), "{}", reading.text());
        // Ready for the next build without packing.
        let listing = packcache::folder_listing(&s.folder).unwrap();
        let reused = packcache::reusable(&s.image, &s.folder, listing, 7).expect("recorded");
        assert_eq!(reused.map, f.map);
        assert_eq!(reused.since.as_ref(), Some(&f.since));
    }

    /// A job dropped mid-pack stops: no result, and the image that was
    /// there is left as it was (no partial file either).
    #[test]
    fn a_job_stopped_mid_pack_leaves_the_image_alone() {
        let dir = ScratchDir::new("packjob-stop");
        let s = spec(&dir, "Big", 200, 256 << 10);
        std::fs::write(&s.image, b"the old image").unwrap();
        let job = PackJob::start(vec![s.clone()], None);
        // Let it start reading, then stop it.
        let until = Instant::now() + Duration::from_secs(60);
        while job.status().stage == Stage::Waiting && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(job.stop(Some(Duration::from_secs(60))), "the worker ended");
        assert_eq!(std::fs::read(&s.image).unwrap(), b"the old image");
        let mut partial = s.image.clone().into_os_string();
        partial.push(".partial");
        assert!(!std::path::Path::new(&partial).exists());
        assert!(!packcache::record_path(&s.image).exists());
    }

    /// A job started after another stops the first and waits for it, then
    /// packs; a folder that cannot be packed comes back as a failure, the
    /// others packed.
    #[test]
    fn a_second_job_follows_the_first_and_failures_are_reported() {
        let dir = ScratchDir::new("packjob-follow");
        let a = spec(&dir, "First", 100, 128 << 10);
        let b = spec(&dir, "Second", 3, 100);
        let mut missing = spec(&dir, "Gone", 0, 0);
        std::fs::remove_dir(&missing.folder).unwrap();
        missing.id = 2;
        let first = PackJob::start(vec![a], None);
        let second = PackJob::start(vec![missing, b.clone()], Some(first));
        let (r, _, _) = finish(&second);
        let pre = r.expect("packed");
        assert_eq!(pre.done.len(), 1);
        assert_eq!(pre.done[0].folder, b.folder);
        assert_eq!(pre.failed.len(), 1);
        assert_eq!(pre.failed[0].0, 2);
        assert!(pre.failed[0].1.contains("Gone"), "{}", pre.failed[0].1);
    }

    /// Before a folder changed on the host is packed again, what the Mac
    /// changed on its old image since the last agreement (a session that
    /// ended without a sync) is copied into the folder.
    #[test]
    fn a_repack_first_copies_back_what_the_mac_changed() {
        let dir = ScratchDir::new("packjob-salvage");
        let s = spec(&dir, "Docs", 2, 10);
        pack_folder(&s, &mut |_| true).expect("packed");
        // The Mac edits "file 0.txt" (the volume as it left it: the same
        // folder packed with that file longer, written over the image).
        let mac_side = dir.join("mac");
        std::fs::create_dir_all(mac_side.join("Docs")).unwrap();
        for e in std::fs::read_dir(&s.folder).unwrap() {
            let e = e.unwrap();
            std::fs::copy(e.path(), mac_side.join("Docs").join(e.file_name())).unwrap();
        }
        std::fs::write(
            mac_side.join("Docs").join("file 0.txt"),
            b"MAC EDIT, LONGER",
        )
        .unwrap();
        let after =
            mac_core::hostpack::pack_folder_disk(&mac_side.join("Docs"), &s.driver, None, 0)
                .unwrap();
        {
            let mut image = mac_core::sparse::SparseImage::open(&s.image).unwrap();
            assert_eq!(image.len(), after.hda.len() as u64, "the same disk");
            image.write_at(0, &after.hda).unwrap();
            image.flush().unwrap();
        }
        let listing = packcache::folder_listing(&s.folder).unwrap();
        assert!(
            packcache::reusable(&s.image, &s.folder, listing, 7).is_some(),
            "the Mac's writes leave the image in use"
        );
        // The host adds a file: a miss, so packed again after the salvage.
        std::fs::write(s.folder.join("new.txt"), b"host").unwrap();
        let listing = packcache::folder_listing(&s.folder).unwrap();
        assert!(packcache::reusable(&s.image, &s.folder, listing, 7).is_none());
        let f = pack_folder(&s, &mut |_| true).expect("packed again");
        assert_eq!(
            std::fs::read(s.folder.join("file 0.txt")).unwrap(),
            b"MAC EDIT, LONGER"
        );
        assert_eq!(f.map.len(), 3);
    }
}
