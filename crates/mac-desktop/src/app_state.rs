//! The app's own keys, save states (F5/F9 and the menu), cold restarts,
//! profile changes and what Apply can change in a running Mac (discs
//! changed live).

use super::*;

impl App {
    /// One of the application's own keys was pressed in the Mac's window.
    pub(crate) fn host_key_pressed(&mut self, key: HostKey) {
        match key {
            // The F12 window and the debug drawer take the mouse back.
            HostKey::Panel => {
                if self.captured {
                    self.release();
                }
                self.toggle_panel();
            }
            HostKey::Debug => {
                if self.captured {
                    self.release();
                }
                self.toggle_debug();
            }
            HostKey::CopyFromMac => self.copy_from_mac(),
            HostKey::PasteToMac => self.paste_to_mac(),
            HostKey::Fullscreen => {
                let mode = if self.window_mode == WindowMode::Windowed {
                    self.last_fullscreen
                } else {
                    WindowMode::Windowed
                };
                self.set_window_mode(mode);
            }
            HostKey::QuickSave => self.quick_save(),
            HostKey::QuickLoad => self.quick_load(),
        }
    }

    pub(crate) fn quick_path(&self) -> PathBuf {
        config::quick_state_path(&self.profile.name)
    }

    pub(crate) fn quick_save(&mut self) {
        let path = self.quick_path();
        self.write_state(&path);
    }

    pub(crate) fn quick_load(&mut self) {
        let path = self.quick_path();
        if path.exists() {
            self.read_state(&path);
        } else {
            self.show_toast("No quick save yet (press F5)".into());
        }
    }

    pub(crate) fn write_state(&mut self, path: &Path) {
        if self.stopped.is_some() {
            self.show_toast("The machine has stopped; nothing to save".into());
            return;
        }
        let data = self.mac.save_state();
        if data.is_empty() {
            // (A machine without save states: an empty file would look
            // like a saved state and load as nothing. Every machine has
            // them now.)
            self.notice(
                MessageLevel::Info,
                "Save states are not supported on this machine yet; nothing was saved.",
            );
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(path, &data) {
            Ok(()) => {
                let name = path
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                self.show_toast(format!("State saved: {name} ({} KB)", data.len() / 1024));
            }
            Err(e) => self.notice(
                MessageLevel::Error,
                &format!("Cannot save the state to {}: {e}", path.display()),
            ),
        }
    }

    pub(crate) fn read_state(&mut self, path: &Path) {
        if self.loading_text().is_some() {
            // It would be replaced by the machine being built.
            self.show_toast("The configuration's disks are still being read".into());
            return;
        }
        if self.pack.is_some() {
            // The machine is a stand-in until its host folders are packed.
            self.show_toast("The host folder is still being packed".into());
            return;
        }
        let data = match read_file(path) {
            Ok(d) => d,
            Err(e) => {
                self.notice(MessageLevel::Error, &format!("Cannot read the state: {e}"));
                return;
            }
        };
        // Whatever the guest wrote so far goes to the image files first; the
        // state brings its own copy of every disk, so the files are no
        // longer tracked afterwards (they would be overwritten with disks
        // that may belong to another session).
        self.flush_media();
        match self.mac.load_state(&data) {
            Ok(()) => {
                // The state's clock is when it was saved: the next check
                // brings it (and the Mac OS's `Time`) to the host's time.
                self.clock = clock::ClockSync::default();
                self.media = Media::default();
                self.retiring = [None, None];
                self.stopped = None;
                self.meter = statusbar::Meter::new(0);
                // (A quick load from a captured mouse keeps the capture:
                // the keys the old machine held are forgotten, and the
                // loaded one starts with none down.)
                self.pressed.clear();
                self.fast_keys.clear();
                self.show_toast(
                    "State loaded (its disks are not written back to the image files)".into(),
                );
            }
            Err(e) => self.notice(MessageLevel::Error, &format!("Cannot load the state: {e}")),
        }
    }

    /// The F12 window's Reboot (its footer) and Cold Reboot:
    /// power the Mac off and on with the configuration F12 shows (its
    /// edits taken first), so what waits for a cold reboot comes in. The
    /// old machine keeps running if the new one cannot be built.
    pub(crate) fn cold_reboot(&mut self) {
        if self.ui.as_ref().is_some_and(|u| u.panel.open) {
            self.apply_draft(false);
        }
        let p = self.loaded.clone().unwrap_or_else(|| self.profile.clone());
        if self.reconfigure(p) {
            if let Some(path) = self.shown_path.take() {
                self.profile_path = Some(path);
            }
            let now = self.profile.clone();
            if let Some(ui) = &mut self.ui {
                if ui.panel.open {
                    ui.panel.draft = Some(now);
                }
            }
            self.update_title();
        }
    }

    /// Edit the configuration F12 shows (the loaded one) from a command:
    /// what a running Mac can take goes to it at once, the rest waits for a
    /// cold reboot (`App::take`). Nothing is asked. Before the first start
    /// (the chooser), the machine is rebuilt but keeps waiting, so several
    /// drives can be attached before Start.
    pub(crate) fn change(&mut self, edit: impl FnOnce(&mut Profile)) {
        let old = match &self.loading {
            Some(l) => l.profile.clone(),
            None => self.loaded.as_ref().unwrap_or(&self.profile).clone(),
        };
        let mut p = old.clone();
        edit(&mut p);
        if !self.choosing {
            self.take(p);
            return;
        }
        self.load_in_background(p.clone(), None, false);
        // The panel's draft follows; one with edits of its own takes the
        // drives.
        if self.ui.as_ref().and_then(|u| u.panel.draft.as_ref()) == Some(&old) {
            if let Some(ui) = &mut self.ui {
                ui.panel.draft = Some(p);
                ui.panel.rom_table_dirty = true;
            }
            self.rom_shown_changed();
        } else {
            self.follow_drives(&old, &p);
        }
        self.show_toast("Added to the configuration; press Start to boot".into());
    }

    /// Make `new` the loaded configuration of a running (or stopped) Mac:
    /// its live part is taken at once ([`builder::split_edits`]: removable
    /// media, the name, the application's own settings, ...), and whatever
    /// else differs from the running configuration waits in `loaded` for
    /// a cold reboot. The running Mac is not restarted and nothing is asked.
    pub(crate) fn take(&mut self, new: Profile) {
        let before = self.profile.clone();
        let (edits, _) = builder::split_edits(&self.profile, &new, |id| self.cd_live(id));
        self.apply_live(edits);
        // What the Mac now runs with, and the rest of `new` (a refused
        // floppy stays as the Mac has it).
        let (_, rest) = builder::split_edits(&self.profile, &new, |id| self.cd_live(id));
        let cold = rest != self.profile;
        let was = self.loaded.is_some();
        self.loaded = cold.then_some(rest);
        if self.profile != before || cold != was || cold {
            self.dirty = true;
        }
        if cold {
            let loaded = self.loaded.as_ref().unwrap_or(&self.profile);
            let text = if loaded.model == self.profile.model {
                "Some changes wait for a cold reboot (F12: Cold Reboot)".into()
            } else {
                format!(
                    "A cold reboot is required to load the {} (F12: Cold Reboot)",
                    crate::panel::model_name(loaded)
                )
            };
            self.show_toast(text);
        }
        self.update_title();
    }

    /// Where the configuration F12 shows differs from the running one in
    /// settings that need a cold reboot (nothing before the first start).
    pub(crate) fn cold_sections(&self) -> builder::ColdSections {
        if self.choosing {
            return builder::ColdSections::default();
        }
        builder::cold_sections(&self.profile, &self.shown_config(), |id| self.cd_live(id))
    }

    /// Take the edits a running Mac can take (see [`builder::split_edits`]).
    pub(crate) fn apply_live(&mut self, edits: builder::LiveEdits) {
        for (slot, new) in edits.floppies {
            match new {
                Some(path) => self.insert_floppy_path(slot, &config::resolve(&path)),
                None => self.eject_floppy(slot),
            }
        }
        // The same path as the menus and a dropped image.
        for (id, new) in edits.cds {
            if !self.g3_change_cd(id, new.clone()) {
                self.m68k_change_cd(id, new);
            }
        }
        if let Some((on, path)) = edits.timing {
            self.profile.advanced.timing_log = on;
            self.profile.advanced.timing_log_path = path;
            self.dirty = true;
            self.update_timing();
        }
        if let Some((name, description)) = edits.label {
            self.profile.name = name;
            self.profile.description = description;
            self.dirty = true;
        }
        if let Some(raster) = edits.raster {
            self.profile.slots.voodoo2_raster = raster;
            self.dirty = true;
            if let Some(b) = config::voodoo2_raster_wanted(&self.profile) {
                self.mac.set_voodoo2_raster(b);
            }
        }
        if let Some(b) = edits.radeon_3d {
            self.profile.slots.radeon_3d = b;
            self.dirty = true;
            if std::env::var_os("RADEON_3D").is_none() {
                self.mac.set_radeon_3d(config::radeon_3d(&self.profile));
            }
        }
        if let Some(h) = edits.host {
            let old = builder::HostSettings::of(&self.profile);
            if old.printer && !h.printer {
                self.finish_print_job();
            }
            h.set(&mut self.profile);
            self.speed = h.speed;
            self.dirty = true;
            if (old.localtalk, old.localtalk_port, old.laserwriter)
                != (h.localtalk, h.localtalk_port, h.laserwriter)
            {
                self.setup_io();
            }
            self.sync_serial_links();
            if old.window_mode != h.window_mode {
                self.set_window_mode(WindowMode::from_name(&h.window_mode));
            }
            if (&old.scale, &old.crt, old.sharp, old.nearest, old.status_bar)
                != (&h.scale, &h.crt, h.sharp, h.nearest, h.status_bar)
            {
                self.mac.set_monitor(self.profile.monitor());
                self.scale = Scale::from_name(&h.scale);
                self.apply_scale();
            }
            self.refresh_menus();
        }
        self.update_title();
    }

    /// On the Power Macintosh G3, change the disc in the CD-ROM drive
    /// while the machine runs (a real drive's tray), instead of building
    /// the machine anew. Returns false for the other machines, whose CD
    /// items still go through `change`.
    pub(crate) fn g3_change_cd(&mut self, id: u8, path: Option<String>) -> bool {
        if !matches!(self.mac, Mac::G3(_) | Mac::G4(_)) {
            return false;
        }
        let mut p = self.profile.clone();
        p.set_scsi_cd(id, path);
        // The drive holds the profile's lowest-numbered CD image.
        let (disc, audio) = match p.g3_cd().map(|f| read_cd(&config::resolve(&f))) {
            Some(Ok((bytes, audio))) => (Some(bytes), audio),
            Some(Err(e)) => {
                self.show_toast(e);
                return true;
            }
            None => (None, None),
        };
        let inserted = disc.is_some();
        let changed = match &mut self.mac {
            Mac::G3(m) => m.change_cd(disc),
            Mac::G4(m) => m.change_cd(disc),
            _ => return true,
        };
        if changed {
            self.mac.set_cd_audio(id, audio);
            self.profile = p;
            let disc = self.profile.scsi_cd.get(&id.to_string()).cloned();
            if let Some(l) = &mut self.loaded {
                l.set_scsi_cd(id, disc);
            }
            self.dirty = true;
            self.update_title();
            self.show_toast(if inserted {
                "Disc inserted".to_string()
            } else {
                "Disc ejected".to_string()
            });
        } else {
            self.show_toast(
                "The Mac is using the disc: eject it in the Mac first (drag it to the Trash)"
                    .to_string(),
            );
        }
        true
    }

    /// On a 68k Mac whose own CD-ROM software watches the drive at `id`,
    /// change the disc while the Mac runs: a disc in the drive is unmounted
    /// and ejected by the Mac first (see `step_cd_change`). Returns false
    /// when that is not possible (no such drive, the Mac is stopped, or no
    /// CD-ROM driver in the Mac has found the drive), so the caller goes
    /// through a restart instead.
    pub(crate) fn m68k_change_cd(&mut self, id: u8, path: Option<String>) -> bool {
        if self.stopped.is_some() || !self.mac.cd_hot(id) {
            return false;
        }
        if self.cd_change.is_some() {
            self.show_toast("The Mac is still ejecting the last disc".into());
            return true;
        }
        let new = match path {
            Some(stored) => match read_cd(&config::resolve(&stored)) {
                Ok((bytes, audio)) => {
                    let driver = std::fs::read(self.profile.driver_path()).ok();
                    Some((stored, cd_image(bytes, driver.as_deref()), audio))
                }
                Err(e) => {
                    self.show_toast(e);
                    return true;
                }
            },
            None => None,
        };
        if self.mac.cd_present(id) {
            if !self.mac.eject_cd(id) {
                self.show_toast(
                    "The Mac is using the disc: eject it in the Mac first (drag it to the Trash)"
                        .into(),
                );
                return true;
            }
        } else if new.is_none() {
            // Nothing in the drive: only the configuration had a disc.
            self.profile.set_scsi_cd(id, None);
            if let Some(l) = &mut self.loaded {
                l.set_scsi_cd(id, None);
            }
            self.dirty = true;
            self.update_title();
            return true;
        }
        self.cd_change = Some(CdChange {
            id,
            new,
            since: Instant::now(),
        });
        self.step_cd_change();
        true
    }

    /// Carry a disc change on: once the drive is empty the new disc goes in
    /// and the configuration follows; a disc the Mac will not let go (a file
    /// on it is open) stays, and the change is dropped.
    pub(crate) fn step_cd_change(&mut self) {
        let Some(c) = &self.cd_change else {
            return;
        };
        let id = c.id;
        if self.mac.cd_present(id) {
            if c.since.elapsed() > CD_EJECT_PATIENCE {
                self.cd_change = None;
                self.show_toast(
                    "The Mac did not eject the disc (is a file on it open?): \
                     put it away in the Mac first"
                        .into(),
                );
            }
            return;
        }
        let Some(c) = self.cd_change.take() else {
            return;
        };
        let before = self.loaded.as_ref().unwrap_or(&self.profile).clone();
        match c.new {
            Some((stored, bytes, audio)) => {
                if self.mac.insert_cd(id, bytes) {
                    self.mac.set_cd_audio(id, audio);
                    if let Some(l) = &mut self.loaded {
                        l.set_scsi_cd(id, Some(stored.clone()));
                    }
                    self.profile.set_scsi_cd(id, Some(stored));
                    self.show_toast(if self.mac.cd_driver_running(id) {
                        "Disc inserted".into()
                    } else {
                        "Disc inserted: the Mac reads it when it looks for a start-up \
                         disk, or with its CD-ROM software"
                            .into()
                    });
                } else {
                    self.show_toast("The CD-ROM drive did not take the disc".into());
                }
            }
            None => {
                self.profile.set_scsi_cd(id, None);
                if let Some(l) = &mut self.loaded {
                    l.set_scsi_cd(id, None);
                }
                self.show_toast("Disc ejected".into());
            }
        }
        // The panel shows the drive as it is now.
        self.sync_draft_drives(&before);
        self.dirty = true;
        self.update_title();
    }
}
