//! Configurations taken on the start-up chooser, built on a worker thread.
//!
//! Building a machine reads its ROM, a CD image or a flat disk whole, the
//! start of the boot disk and the listing of a shared folder. On a hard
//! disk that has gone to sleep the first read alone takes ten seconds, so
//! none of it is done on the window's thread: the F12 window shows the
//! configuration at once, and the machine replaces the one waiting for
//! Start when it is ready ([`App::poll_load`]).

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

/// A machine being built for the chooser. Dropped (another configuration
/// chosen), its machine is thrown away when it is done.
pub(crate) struct Loading {
    /// `None`: nothing is built, because the ROM file does not exist. The
    /// configuration stays shown, for its ROM to be chosen.
    built: Option<Receiver<Result<builder::Begun, String>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    /// What is being built.
    pub(crate) profile: Profile,
    /// The file it was loaded from; `None` for an edited one.
    path: Option<PathBuf>,
    /// Start was pressed: the machine runs as soon as it is built.
    pub(crate) start: bool,
    /// What the F12 window showed before: shown again when it cannot be
    /// built.
    back: (Option<Profile>, Option<PathBuf>),
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl App {
    /// The F12 window's draft.
    fn draft_mut(&mut self) -> Option<&mut Profile> {
        self.ui.as_mut().and_then(|u| u.panel.draft.as_mut())
    }

    /// On the chooser: build `new` on a worker thread. `path` is its file
    /// (`None`: a change to the configuration shown). `start`: run it when
    /// it is built.
    pub(crate) fn load_in_background(&mut self, new: Profile, path: Option<PathBuf>, start: bool) {
        debug_assert!(self.choosing);
        // The NVRAM and PRAM files, which the build reads.
        self.flush_media();
        let draft = self.draft_mut().cloned();
        // A choice replaced before it was built does not count: what comes
        // back after a failure is what was shown before it.
        let (after, back) = match self.loading.take() {
            Some(mut old) => {
                old.stop.store(true, Ordering::Relaxed);
                (old.worker.take(), old.back.clone())
            }
            None => (None, (draft, self.shown_path.clone())),
        };
        if let Some(p) = &path {
            self.shown_path = Some(p.clone());
        }
        let stop = Arc::new(AtomicBool::new(false));
        if !new.rom_path().is_file() {
            if start {
                self.notice_no_rom(&new);
            }
            self.loading = Some(Loading {
                built: None,
                worker: after,
                stop,
                profile: new,
                path,
                start: false,
                back,
            });
            self.update_title();
            return;
        }
        let (tx, built) = std::sync::mpsc::channel();
        #[cfg(test)]
        let gate = self.load_gate.take();
        let worker = std::thread::spawn({
            let (stop, profile) = (stop.clone(), new.clone());
            move || {
                // One machine at a time: each may hold gigabytes.
                if let Some(w) = after {
                    let _ = w.join();
                }
                #[cfg(test)]
                if let Some(g) = gate {
                    let _ = g.recv();
                }
                if !stop.load(Ordering::Relaxed) {
                    let _ = tx.send(builder::begin_build(
                        &profile,
                        builder::Prepacked::default(),
                    ));
                }
            }
        });
        self.loading = Some(Loading {
            built: Some(built),
            worker: Some(worker),
            stop,
            profile: new,
            path,
            start,
            back,
        });
        self.update_title();
    }

    /// Start was pressed for a configuration whose ROM file does not exist.
    fn notice_no_rom(&self, p: &Profile) {
        self.notice(
            MessageLevel::Warning,
            &format!(
                "{} cannot start without its ROM file, which is not here:\n{}\n\n\
                 Choose the ROM file on the Quickstart page (F12), then press Start.",
                p.name,
                p.rom_path().display()
            ),
        );
    }

    /// Apply or, with `start`, Start on the chooser: `d` is built, or its
    /// build under way goes on. False when `d` is what waits already.
    pub(crate) fn take_on_chooser(&mut self, d: Profile, start: bool) -> bool {
        if let Some(l) = self.loading.as_mut().filter(|l| l.profile == d) {
            if l.built.is_none() {
                // The ROM file may have been put there since.
                let path = l.path.clone();
                self.load_in_background(d, path, start);
                return true;
            }
            l.start |= start;
            self.update_title();
            return true;
        }
        if d != self.profile {
            self.load_in_background(d, None, start);
            return true;
        }
        // Changed back to what waits already: nothing to build.
        if let Some(l) = self.loading.take() {
            self.shown_path = l.back.1.clone();
        }
        false
    }

    /// Install the chooser's machine when the worker has built it.
    pub(crate) fn poll_load(&mut self) {
        let Some(l) = &self.loading else { return };
        let Some(built) = &l.built else { return };
        let result = match built.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("The machine could not be built (see the console).".into())
            }
        };
        let Some(mut l) = self.loading.take() else {
            return;
        };
        let wait = !l.start;
        let (new, path) = (l.profile.clone(), l.path.take());
        let warnings = match result {
            Ok(builder::Begun::Built(mac, media, warnings)) => {
                // A pack under way for another configuration stops.
                self.pack = None;
                self.install(mac, media, new.clone(), wait);
                warnings
            }
            Ok(builder::Begun::Packing { mac, media, todo }) => {
                self.install(mac, media, new.clone(), wait);
                self.start_pack(todo, !wait);
                Vec::new()
            }
            Err(e) => {
                let (draft, shown) = l.back.clone();
                self.shown_path = shown;
                if let Some(d) = self.draft_mut() {
                    if *d == new {
                        *d = draft.unwrap_or(new);
                    }
                }
                self.rom_shown_changed();
                self.update_title();
                self.notice(MessageLevel::Error, &e);
                return;
            }
        };
        // (Installing it can change a setting: LocalTalk without a port.)
        let now = self.profile.clone();
        if let Some(d) = self.draft_mut() {
            if *d == new {
                *d = now;
            }
        }
        if let Some(path) = path {
            self.shown_path = None;
            self.dirty = false;
            config::set_last_used(&path);
            self.profile_path = Some(path);
        } else {
            self.dirty = true;
            self.adopt_shown();
        }
        self.update_title();
        if !warnings.is_empty() {
            self.notice(MessageLevel::Warning, &warnings.join("\n\n"));
        }
    }

    /// The draft was replaced: check its ROM again.
    pub(crate) fn rom_shown_changed(&mut self) {
        if let Some(ui) = &mut self.ui {
            ui.panel.rom_dirty = true;
        }
    }

    /// The F12 window's line about the machine being built (`None` when
    /// none is).
    pub(crate) fn loading_text(&self) -> Option<String> {
        let building = self.loading.as_ref().filter(|l| l.built.is_some());
        building.map(|l| {
            format!(
                "Reading the disks of {}...{}",
                l.profile.name,
                if l.start {
                    " The Mac starts when they are read."
                } else {
                    ""
                }
            )
        })
    }
}
