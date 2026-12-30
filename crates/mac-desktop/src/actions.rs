//! What the application does for a menu item, a key or a click: the input
//! handlers and the dispatch of every `menu::Action`.

use super::*;

impl App {
    /// The Expansion Slots page's file choices, into the panel's draft:
    /// `pci.<slot>.rom` (a card's expansion ROM, checked when chosen),
    /// `pci.<slot>.disk.<id>` (a sparse image on a PCI SCSI card) and
    /// `pci.<slot>.create.<id>.<MB>` (a new blank sparse image of that size
    /// for it, which Drive Setup initializes in the Mac).
    fn pci_choice(&mut self, id: &str) {
        let parts: Vec<&str> = id.split('.').collect();
        let Some(draft) = self.ui.as_ref().and_then(|u| u.panel.draft.clone()) else {
            return;
        };
        let expansion = config::repo_root()
            .join("roms")
            .join(mac_core::pci_rom::EXPANSION_DIR);
        match parts[..] {
            ["pci", slot, "rom"] => {
                let cur = draft
                    .slots
                    .pci_rom
                    .get(slot)
                    .cloned()
                    .unwrap_or_else(|| expansion.join("x").to_string_lossy().into_owned());
                let Some(path) = self.pick_file(
                    "Choose the Card's Expansion ROM",
                    &["rom", "bin"],
                    Some(&cur),
                ) else {
                    return;
                };
                let stored = config::store_path(&path);
                if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                    d.slots.pci_rom.insert(slot.to_string(), stored);
                }
            }
            ["pci", slot, "disk", scsi_id] => {
                let cur = draft
                    .slots
                    .pci_scsi
                    .get(slot)
                    .and_then(|m| m.get(scsi_id))
                    .cloned();
                let Some(path) = self.pick_media(
                    "hard-disk",
                    &format!("Disk on the PCI SCSI Card (slot {slot}, ID {scsi_id})"),
                    &["hda", "img", "image"],
                    cur.as_deref(),
                ) else {
                    return;
                };
                let stored = config::store_path(&path);
                if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                    d.slots
                        .pci_scsi
                        .entry(slot.to_string())
                        .or_default()
                        .insert(scsi_id.to_string(), stored);
                }
            }
            ["pci", slot, "create", scsi_id, mb] => {
                let Some(mb) = mb.parse::<u64>().ok().filter(|&mb| mb > 0) else {
                    return;
                };
                let dir = config::repo_root().join("disks");
                let name = format!("SCSI_Card_{}_ID{scsi_id}.hda", size_name(mb));
                let Some(path) =
                    self.save_file("Create a Disk for the PCI SCSI Card", &name, &dir, "hda")
                else {
                    return;
                };
                let size = (mb << 20).min(mac_core::sparse::MAX_SIZE);
                match mac_core::sparse::SparseImage::create(&path, size) {
                    Ok(img) => {
                        drop(img);
                        let stored = config::store_path(&path);
                        if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                            d.slots
                                .pci_scsi
                                .entry(slot.to_string())
                                .or_default()
                                .insert(scsi_id.to_string(), stored);
                        }
                        self.show_toast(format!(
                            "Blank {} disk created for the SCSI card: initialize it in the Mac with Drive Setup",
                            size_name(mb)
                        ));
                    }
                    Err(e) => self.notice(MessageLevel::Error, &format!("{}: {e}", path.display())),
                }
            }
            _ => {}
        }
    }

    /// A left click on the picture starts mouse capture; one on a popup
    /// or with the F12 window open does not.
    pub(crate) fn click_may_capture(&self) -> bool {
        let over_ui = self.ui.as_ref().is_some_and(ui::Ui::wants_pointer);
        let panel_open = self.ui.as_ref().is_some_and(|u| u.panel.open);
        // The quit question owns the pointer like the panel.
        click_may_capture(panel_open || self.quit_prompt, over_ui)
    }

    pub(crate) fn toggle_panel(&mut self) {
        // The window shows the loaded configuration.
        let profile = self.loaded.clone().unwrap_or_else(|| self.profile.clone());
        if let Some(ui) = &mut self.ui {
            ui.panel.toggle(&profile);
        }
        self.refresh_menus();
    }

    /// Recompute the ROM badge and table the panel shows, when it asked.
    pub(crate) fn refresh_panel_roms(&mut self) {
        let Some(ui) = &mut self.ui else { return };
        if !ui.panel.open {
            return;
        }
        if ui.panel.rom_dirty {
            ui.panel.rom_dirty = false;
            if let Some(d) = ui.panel.draft_for_check() {
                self.rom_check = config::rom_status(d);
            }
        }
        if ui.panel.rom_table_dirty {
            ui.panel.rom_table_dirty = false;
            let roots = ui
                .panel
                .draft_for_check()
                .map_or_else(|| vec![config::repo_root().join("roms")], config::rom_roots);
            self.rom_rows = mac_core::rom_db::scan_tree(&roots);
        }
    }

    /// Scan the ROM folders and fill the default configurations in
    /// `configs/` by the `mode` rule. The loaded configuration and the F12
    /// window's draft of it, when theirs is one of the files changed, take
    /// the new ROM too (so that saving them does not put the old one back).
    fn apply_matched_roms(&mut self, mode: defaults::RomFill) -> Vec<(String, String)> {
        let roots = config::rom_roots(&self.profile);
        let matches = defaults::matched_roms(&mac_core::rom_db::scan_tree(&roots));
        let dir = config::configs_dir();
        let filled = defaults::apply_to_default_profiles(&dir, &matches, mode);
        let changed = |path: Option<&std::path::Path>| {
            path.filter(|p| p.parent() == Some(dir.as_path()))
                .and_then(|p| p.file_name())
                .and_then(|n| filled.iter().find(|(f, _)| n == f.as_str()))
                .map(|(_, rom)| rom.clone())
        };
        if let Some(rom) = changed(self.profile_path.as_deref()) {
            self.profile.rom = Some(rom);
        }
        let shown = self.shown_path.as_deref().or(self.profile_path.as_deref());
        if let Some(rom) = changed(shown) {
            if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                d.rom = Some(rom);
            }
            if let Some(ui) = self.ui.as_mut() {
                ui.panel.rom_dirty = true;
                ui.panel.rom_table_dirty = true;
            }
        }
        filled
    }

    /// One id chosen in the egui menus or panel.
    pub(crate) fn ui_command(&mut self, event_loop: &ActiveEventLoop, id: &str) {
        if let Some(rest) = id.strip_prefix("explorer.") {
            self.explorer_command(rest);
            return;
        }
        match id {
            "panel.close" => {
                if let Some(ui) = &mut self.ui {
                    ui.panel.open = false;
                }
            }
            id if id.starts_with("pci.") => self.pci_choice(id),
            // The Quickstart's Configuration: one of the app's own.
            id if id.starts_with("quick.load.") => {
                let file = id.trim_start_matches("quick.load.");
                self.show_profile_file(&config::builtin_path(file));
            }
            "panel.rom" => {
                // The ROM for what the window shows (taken with Apply or
                // Start, like the rest of it).
                let cur = self
                    .ui
                    .as_ref()
                    .and_then(|u| u.panel.draft.as_ref())
                    .and_then(|d| d.rom.clone());
                if let Some(path) =
                    self.pick_file("Select ROM Image", &["rom", "bin"], cur.as_deref())
                {
                    let stored = config::store_path(&path);
                    if let Some(ui) = &mut self.ui {
                        if let Some(d) = ui.panel.draft.as_mut() {
                            d.rom = Some(stored);
                        }
                        ui.panel.rom_dirty = true;
                    }
                }
            }
            "panel.apply" => self.apply_draft(false),
            "panel.start" => self.apply_draft(true),
            "panel.ok" => {
                // Apply, and close when the changes were taken (not when a
                // restart question was cancelled).
                self.apply_draft(false);
                if self.draft_taken() {
                    if let Some(ui) = &mut self.ui {
                        ui.panel.open = false;
                    }
                }
            }
            // What the window shows is saved; nothing is applied.
            "panel.save" | "panel.saveas" => self.save_profile(id == "panel.saveas"),
            id if id.starts_with("preset.delete.") => {
                if let Some(i) = id
                    .strip_prefix("preset.delete.")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    self.delete_preset(i);
                }
            }
            "quit.save" => {
                self.quit_prompt = false;
                self.save_profile(false);
                if self.notice_waiting() {
                    // It was not saved, and the notice says why.
                    return;
                }
                self.flush_media();
                event_loop.exit();
            }
            "quit.discard" => {
                self.quit_prompt = false;
                self.flush_media();
                event_loop.exit();
            }
            "quit.cancel" => {
                self.quit_prompt = false;
                self.refresh_menus();
            }
            "panel.timing_log" => self.pick_timing_log(),
            "capture.screenshot" => self.save_screenshot(),
            "capture.record" => self.toggle_recording(),
            "capture.folder" => self.open_captures(),
            "clip.copy" => self.copy_from_mac(),
            "clip.paste" => self.paste_to_mac(),
            _ => {
                if let Some(a) = menu::parse(id) {
                    self.action(event_loop, a);
                }
            }
        }
    }

    /// Whether the panel's draft is the configuration in force (or there is
    /// no draft): what Apply leaves when it took everything.
    pub(crate) fn draft_taken(&self) -> bool {
        let now = self.loaded.as_ref().unwrap_or(&self.profile);
        self.ui
            .as_ref()
            .and_then(|u| u.panel.draft.as_ref())
            .is_none_or(|d| d == now)
    }

    /// Delete saved profile `i`'s file (after asking). The configuration
    /// shown stays; it no longer has a file if it was that one.
    pub(crate) fn delete_preset(&mut self, i: usize) {
        let Some(path) = self.preset_files.get(i).cloned() else {
            return;
        };
        if self.ask(
            &format!("Delete {}?", path.display()),
            MessageButtons::YesNo,
        ) != MessageDialogResult::Yes
        {
            return;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                if self.profile_path.as_ref() == Some(&path) {
                    self.profile_path = None;
                    self.update_title();
                }
                self.set_presets(&config::list_profiles());
            }
            Err(e) => self.notice(MessageLevel::Error, &format!("{}: {e}", path.display())),
        }
    }

    pub(crate) fn action(&mut self, event_loop: &ActiveEventLoop, action: Action) {
        match action {
            Action::Quit => self.request_quit(event_loop),
            Action::LoadConfig => {
                if let Some(path) = self.pick_file("Load Configuration", &["toml"], None) {
                    self.show_profile_file(&path);
                }
            }
            Action::SaveConfig => self.save_profile(false),
            Action::SaveConfigAs => self.save_profile(true),
            // A saved configuration is shown in the F12 window; the running
            // Mac changes only when Apply or Start takes it.
            Action::Preset(i) | Action::PresetLoad(i) => {
                if let Some(path) = self.preset_files.get(i).cloned() {
                    self.show_profile_file(&path);
                }
            }
            Action::SetModel(m) => self.change(|p| p.set_model(m)),
            Action::SetQuadra => self.change(|p| {
                p.model = "quadra700".into();
                p.ram_kb = 8192;
                p.rom = None;
            }),
            Action::SetG3 => self.change(|p| {
                p.model = "g3beige".into();
                p.ram_kb = 65536;
                p.rom = None;
            }),
            Action::SetG4 => self.change(|p| {
                p.model = "g4sawtooth".into();
                p.ram_kb = 131072;
                p.rom = None;
                p.video.width = 800;
                p.video.height = 600;
                p.video.depth = 8;
            }),
            Action::SetIici => self.change(|p| {
                p.model = "iici".into();
                p.ram_kb = 8192;
                p.rom = None;
            }),
            Action::Hardware => {
                let profile = self.loaded.clone().unwrap_or_else(|| self.profile.clone());
                if let Some(ui) = &mut self.ui {
                    ui.panel.open_with(&profile);
                }
            }
            Action::SetRam(kb) => self.change(|p| p.ram_kb = kb),
            Action::PickRom => {
                let cur = self.profile.rom.clone();
                if let Some(path) =
                    self.pick_file("Select ROM Image", &["rom", "bin"], cur.as_deref())
                {
                    let stored = config::store_path(&path);
                    self.change(|p| p.rom = Some(stored));
                }
            }
            Action::DefaultRom => self.change(|p| p.rom = None),
            Action::FastBoot => {
                self.profile.fast_boot = !self.profile.fast_boot;
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::SkipChime => {
                self.profile.skip_chime = !self.profile.skip_chime;
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::Sensitivity(pct) => {
                self.profile.mouse_sensitivity = f64::from(pct) / 100.0;
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::PrinterCapture => {
                if self.profile.printer {
                    self.finish_print_job();
                }
                self.profile.printer = !self.profile.printer;
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::LocalTalk => {
                self.profile.localtalk = !self.profile.localtalk;
                self.dirty = true;
                self.setup_io();
                self.update_title();
            }
            Action::LaserWriter => {
                self.profile.laserwriter = !self.profile.laserwriter;
                self.dirty = true;
                self.setup_io();
                self.update_title();
            }
            Action::OpenPrints => {
                let dir = config::prints_dir();
                let _ = std::fs::create_dir_all(&dir);
                let opener = if cfg!(windows) {
                    "explorer"
                } else if cfg!(target_os = "macos") {
                    "open"
                } else {
                    "xdg-open"
                };
                if let Err(e) = std::process::Command::new(opener).arg(&dir).spawn() {
                    self.notice(
                        MessageLevel::Info,
                        &format!("Print jobs are saved in {} ({e})", dir.display()),
                    );
                }
            }
            Action::FlushPrinter => {
                if self
                    .printer
                    .finish(unix_now())
                    .map(|f| self.job_saved(&f))
                    .is_none()
                {
                    self.show_toast("No print job in progress".into());
                }
            }
            Action::DebugConsole => self.toggle_debug(),
            Action::DebugClear => self.debug_log.clear(),
            Action::StatusBar => {
                self.profile.status_bar = !self.profile.status_bar;
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
                self.apply_scale();
            }
            Action::AltCommand => {
                self.profile.alt_command = !self.profile.alt_command;
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::ScanRoms => {
                // A scan also fills the default configurations whose ROM
                // path is empty or names no file.
                let text = config::rom_scan_text();
                let filled = self.apply_matched_roms(defaults::RomFill::EmptyOrMissing);
                self.notice(
                    MessageLevel::Info,
                    &format!(
                        "{text}

{}",
                        defaults::fill_report(&filled)
                    ),
                );
            }
            Action::FillRoms => {
                let filled = self.apply_matched_roms(defaults::RomFill::EmptyOrMissing);
                if let Some(text) = defaults::fill_notice(&filled) {
                    self.notice(MessageLevel::Info, &text);
                }
            }
            Action::ApplyRoms => {
                let filled = self.apply_matched_roms(defaults::RomFill::Unusable);
                self.notice(MessageLevel::Info, &defaults::fill_report(&filled));
            }
            Action::ShowConfig => {
                let model = config::model_info(&self.profile.model).map_or("unknown", |m| m.name);
                let text = format!(
                    "{}
Model name: {model}
ROM check: {}",
                    self.profile.summary(),
                    config::rom_status(&self.profile).summary()
                );
                self.notice(MessageLevel::Info, &text);
            }
            Action::SaveState => {
                // A new name each time, with the date and time: no earlier
                // state is replaced by accident, and the dialog has no
                // "replace?" question to ask (Windows' own, which could open
                // behind the windows and leave both dialogs waiting).
                let name =
                    config::state_file_name(&self.profile.name, chrono::Local::now().naive_local());
                let dir = config::states_dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Some(path) = self.save_file("Save State", &name, &dir, "state") {
                    self.write_state(&path);
                }
            }
            Action::LoadState => {
                let dir = config::states_dir();
                let _ = std::fs::create_dir_all(&dir);
                let cur = dir.to_string_lossy().into_owned();
                if let Some(path) = self.pick_file("Load State", &["state"], Some(&cur)) {
                    self.read_state(&path);
                }
            }
            Action::QuickSave => self.quick_save(),
            Action::QuickLoad => self.quick_load(),
            Action::SoftReset => {
                self.release();
                self.mac.reset();
            }
            Action::HardReboot => self.cold_reboot(),
            Action::InsertFloppy(s) => self.insert_floppy(usize::from(s) - 1),
            Action::CreateFloppy(s, kb, formatted) => {
                self.create_floppy(usize::from(s) - 1, kb, formatted);
            }
            Action::EjectFloppy(s) => self.eject_shown(usize::from(s) - 1),
            Action::MountHda(id) => {
                let cur = self.shown_mac().scsi_disk(id).cloned();
                if let Some(path) = self.pick_media(
                    "hard-disk",
                    &format!("Mount HDA or HFS Image on SCSI ID {id}"),
                    &["hda", "hfv", "img", "image"],
                    cur.as_deref(),
                ) {
                    let stored = config::store_path(&path);
                    self.change_shown(|p| p.set_scsi_disk(id, Some(stored)));
                }
            }
            Action::CreateHda(id, mb, formatted) => self.create_hda(id, mb, formatted),
            Action::CreateSparseHda(id, mb) => self.create_sparse_hda(id, mb),
            Action::CreateBigDisk(id, gb) => self.create_big_disk(id, gb),
            // `change` flushes every disk before the machine is replaced.
            Action::EjectHda(id) => self.change_shown(|p| p.set_scsi_disk(id, None)),
            Action::MountAta => {
                let cur = self.shown_mac().ata_hd.clone();
                if let Some(path) = self.pick_media(
                    "hard-disk",
                    "Mount a Disk Image as the Internal ATA Hard Disk",
                    &["hda", "img", "image", "hfv"],
                    cur.as_deref(),
                ) {
                    let stored = config::store_path(&path);
                    self.change_shown(|p| p.ata_hd = Some(stored));
                }
            }
            Action::CreateAta(mb) => self.create_ata_disk(mb),
            Action::EjectAta => self.change_shown(|p| p.ata_hd = None),
            Action::MountCd(id) => {
                let cur = self.shown_mac().scsi_cd.get(&id.to_string()).cloned();
                if let Some(path) = self.pick_media(
                    "cd",
                    &format!("Mount CD-ROM Image on SCSI ID {id}"),
                    &["iso", "toast", "cdr", "img", "cue"],
                    cur.as_deref(),
                ) {
                    let stored = config::store_path(&path);
                    if let Some(d) = self.other_mac() {
                        d.set_scsi_cd(id, Some(stored));
                    } else if !self.g3_change_cd(id, Some(stored.clone()))
                        && !self.m68k_change_cd(id, Some(stored.clone()))
                    {
                        self.change(|p| p.set_scsi_cd(id, Some(stored)));
                    }
                }
            }
            Action::PackFolder(id) => self.pack_folder(id),
            Action::HostFolder(id) => self.mount_host_folder(id),
            Action::ShareFolder => self.share_folder(),
            Action::UnshareFolder => self.unshare_folder(),
            Action::DiskExplorer => {
                let sources = self.explorer_sources();
                if let Some(ui) = &mut self.ui {
                    ui.explorer.open = true;
                    ui.explorer_sources = sources;
                }
            }
            Action::DuplicateImage => {
                if let Some(path) = self.pick_media(
                    "image",
                    "Duplicate a Disk Image",
                    &[
                        "dsk", "img", "image", "dc42", "hda", "hfv", "iso", "toast", "cdr",
                    ],
                    None,
                ) {
                    self.duplicate_image(&path);
                }
            }
            Action::EjectCd(id) => {
                if let Some(d) = self.other_mac() {
                    d.set_scsi_cd(id, None);
                } else if !self.g3_change_cd(id, None) && !self.m68k_change_cd(id, None) {
                    self.change(|p| p.set_scsi_cd(id, None));
                }
            }
            Action::Speed(n) => {
                self.profile.speed = n;
                self.speed = n;
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::Window(m) => self.set_window_mode(m),
            Action::Crt(size) => {
                let crt = size.map_or(String::new(), |(w, h)| format!("{w}x{h}"));
                self.profile.crt = crt.clone();
                if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                    d.crt = crt;
                }
                self.mac.set_monitor(self.profile.monitor());
                // Back to detection: look at the screen afresh.
                self.desktop_size = None;
                self.desktop_seen = None;
                self.dirty = true;
                self.apply_scale();
                self.refresh_menus();
                self.update_title();
            }
            Action::Sharp(on) => {
                // Taken at once: the next frame is placed by it.
                self.profile.sharp = on;
                if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                    d.sharp = on;
                }
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::Nearest(on) => {
                self.profile.nearest = on;
                if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                    d.nearest = on;
                }
                self.dirty = true;
                self.refresh_menus();
                self.update_title();
            }
            Action::Scale(s) => {
                self.scale = s;
                self.profile.scale = s.name().into();
                self.mac.set_monitor(self.profile.monitor());
                // The F12 panel's draft shows the choice too (its Scale
                // buttons highlight the one in effect).
                if let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
                    d.scale = s.name().into();
                }
                self.dirty = true;
                self.apply_scale();
                self.refresh_menus();
                self.update_title();
            }
        }
        // Dialogs stop the clock; don't try to catch up afterwards.
        self.next_frame = Instant::now();
    }
}

/// A disk size for names and messages: whole gigabytes as "N GB", else MB.
pub(crate) fn size_name(mb: u64) -> String {
    if mb >= 1024 && mb.is_multiple_of(1024) {
        format!("{}GB", mb / 1024)
    } else {
        format!("{mb}MB")
    }
}
