//! The configuration the app runs: saving it (Save, Save As), showing its
//! file, adopting what is shown, loading another and quitting with
//! unsaved changes.

use super::*;

impl App {
    /// The configuration F12 shows: its draft while the window is open,
    /// else the loaded one, else the running one.
    pub(crate) fn shown_config(&self) -> Profile {
        self.ui
            .as_ref()
            .filter(|u| u.panel.open)
            .and_then(|u| u.panel.draft.clone())
            .or_else(|| self.loaded.clone())
            .unwrap_or_else(|| self.profile.clone())
    }

    /// Save: what F12 shows goes to its file (the one it was loaded from or
    /// last saved to; Save As, or a file outside `configs/`, asks for one).
    /// The running Mac is not touched: what needs a cold reboot still waits
    /// for one.
    pub(crate) fn save_profile(&mut self, ask: bool) {
        let p = self.shown_config();
        if validate::blocked(&p) {
            self.notice(
                MessageLevel::Warning,
                "This configuration has problems (see the F12 window) and cannot be saved until they are fixed.",
            );
            return;
        }
        let current = self
            .shown_path
            .clone()
            .or_else(|| self.profile_path.clone());
        let in_configs = current
            .as_ref()
            .is_some_and(|p| p.starts_with(config::configs_dir()));
        let path = match (current, ask || !in_configs) {
            (Some(path), false) => path,
            _ => {
                let stem: String = p
                    .name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '-'
                        }
                    })
                    .collect();
                let Some(path) = self.save_file(
                    "Save Configuration",
                    &format!("{}.toml", stem.trim_matches('-')),
                    &config::configs_dir(),
                    "toml",
                ) else {
                    return;
                };
                path
            }
        };
        self.save_config_to(&path, &p);
    }

    /// Write `p` (what F12 shows) to `path`. When it is the running
    /// configuration the file becomes the running one's; otherwise it is the
    /// shown configuration's file, and the running Mac is unchanged.
    pub(crate) fn save_config_to(&mut self, path: &Path, p: &Profile) {
        match config::save(path, p) {
            Ok(()) => {
                config::set_last_used(path);
                if *p == self.profile {
                    self.profile_path = Some(path.to_path_buf());
                    self.shown_path = None;
                    self.dirty = false;
                } else if self.profile_path.as_deref() != Some(path) {
                    self.shown_path = Some(path.to_path_buf());
                }
                self.set_presets(&config::list_profiles());
                self.show_toast(format!(
                    "Saved to {}{}",
                    path.display(),
                    if *p == self.profile {
                        ""
                    } else {
                        "; the running Mac is unchanged"
                    }
                ));
                self.update_title();
            }
            Err(e) => self.notice(MessageLevel::Error, &e),
        }
    }

    /// The configuration at `path`; a built-in one with the ROM the last
    /// scan matched to its model.
    fn load_config(&self, path: &Path) -> Result<Profile, String> {
        let mut p = config::load(path)?;
        if config::is_builtin(path) {
            let matches = defaults::matched_roms(&self.rom_rows);
            defaults::fill_rom(&mut p, &matches, defaults::RomFill::EmptyOrMissing);
        }
        Ok(p)
    }

    /// Load a configuration file into the F12 window. On the start-up
    /// chooser it becomes the machine waiting for Start. While a Mac runs
    /// it is only shown, to look at, change or save: the running Mac is
    /// left alone until Apply or Start takes it (and asks about a restart
    /// when the change needs one).
    pub(crate) fn show_profile_file(&mut self, path: &Path) {
        if self.choosing {
            self.load_profile_waiting(path);
            return;
        }
        let p = match self.load_config(path) {
            Ok(p) => p,
            Err(e) => {
                self.notice(MessageLevel::Error, &e);
                return;
            }
        };
        let own = self.profile_path.as_deref() == Some(path);
        self.shown_path = (!own).then(|| path.to_path_buf());
        let name = p.name.clone();
        if let Some(ui) = &mut self.ui {
            ui.panel.open_with(&p);
            ui.panel.draft = Some(p);
            ui.panel.rom_dirty = true;
            ui.panel.rom_table_dirty = true;
        }
        self.show_toast(if own {
            format!("{name}: the running configuration's file")
        } else {
            format!("{name} shown in F12; the running Mac is unchanged until Apply or Start")
        });
    }

    /// After Apply or Start took a shown configuration, it is the one in
    /// force and its file the one Save writes to.
    pub(crate) fn adopt_shown(&mut self) {
        if !self.draft_taken() {
            return;
        }
        if let Some(path) = self.shown_path.take() {
            let now = self.loaded.as_ref().unwrap_or(&self.profile);
            self.dirty = self.load_config(&path).map_or(true, |f| f != *now);
            config::set_last_used(&path);
            self.profile_path = Some(path);
            self.update_title();
        }
    }

    /// On the start-up chooser: take a saved profile as the configuration
    /// shown and put it in the panel to be edited before Start (the panel's
    /// edits are taken by Start or Apply). Its machine is built on a worker
    /// thread (`app_load`) and not started.
    pub(crate) fn load_profile_waiting(&mut self, path: &Path) {
        match self.load_config(path) {
            Ok(p) => {
                self.load_in_background(p.clone(), Some(path.to_path_buf()), false);
                if let Some(ui) = &mut self.ui {
                    // The table of ROMs lists the same folders unless the
                    // configuration names others.
                    let panel = &mut ui.panel;
                    panel.rom_table_dirty |= panel
                        .draft
                        .as_ref()
                        .is_none_or(|d| d.rom_search != p.rom_search);
                    panel.rom_dirty = true;
                    panel.draft = Some(p);
                }
                self.show_toast("Loaded; change it in the other pages, then Start".into());
            }
            Err(e) => self.notice(MessageLevel::Error, &e),
        }
    }

    /// Quit, or first ask in the window whether to save a changed
    /// configuration (`quit.save`, `quit.discard`, `quit.cancel`). The
    /// question is drawn by the app itself, not a system dialog: a system
    /// dialog could open out of sight (Windows then only beeps when the
    /// blocked window is clicked, and the app cannot be closed).
    pub(crate) fn request_quit(&mut self, event_loop: &ActiveEventLoop) {
        if !self.dirty {
            self.flush_media();
            event_loop.exit();
            return;
        }
        // The question must be reachable: give the pointer back and leave
        // exclusive fullscreen.
        self.release();
        if let Some(w) = &self.window {
            if matches!(w.fullscreen(), Some(Fullscreen::Exclusive(_))) {
                w.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
            w.focus_window();
        }
        self.quit_prompt = true;
        self.refresh_menus();
    }
}
