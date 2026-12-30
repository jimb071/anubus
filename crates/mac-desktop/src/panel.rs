//! The F12 window, the only way to the app's commands (WinUAE style: a tab column
//! on the left, the page on the right). Everything the user chooses leaves as
//! a menu id string (see `menu::parse`), except the panel's draft profile,
//! which `panel.apply` hands back to the application.
//!
//! This file is the window: the page list, the footer, the widgets the pages
//! share and the choice of the page to draw. The pages are in `panel/`.

use crate::config::Profile;
use crate::ui::MenuModel;
use mac_core::rom_db::{RomReport, RomStatus};

mod configurations;
mod cpu;
mod display;
mod drives;
mod host;
mod media;
mod quickstart;
mod slots;

use configurations::configurations_page;
#[cfg(test)]
pub(crate) use cpu::code_page_cap;
use cpu::cpu_page;
use display::display_page;
use drives::drives_page;
use host::{advanced_page, capture_page, sound_net_input_page};
use media::media_page;
use quickstart::quickstart_page;
use slots::slots_page;

/// Push `id` when the button is clicked.
fn act(ui: &mut egui::Ui, out: &mut Vec<String>, id: &str, label: &str) {
    let r = ui.button(label);
    if r.clicked() {
        out.push(id.to_string());
        ui.close();
    }
    note_rect(ui, id, r.rect);
}

/// What is drawn whether or not the panel is open: the question asked in
/// the window before quitting with unsaved changes.
pub fn overlays(ctx: &egui::Context, m: &MenuModel, out: &mut Vec<String>) {
    if m.quit_prompt {
        quit_prompt(ctx, out);
    }
    if let Some((text, done)) = &m.packing {
        packing(ctx, text, *done);
    }
}

/// Host folders being packed before the Mac starts: what is being done
/// and how far, over the picture (the window stays usable).
fn packing(ctx: &egui::Context, text: &str, done: f32) {
    egui::Window::new("Preparing the host folder")
        .id(egui::Id::new("host-folder-packing"))
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(text);
            ui.add(egui::ProgressBar::new(done).show_percentage());
            ui.label("The Mac starts when its disk image is ready.");
        });
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Quickstart,
    Configurations,
    CpuRomRam,
    Display,
    Media,
    Drives,
    Slots,
    SoundNetInput,
    Advanced,
    Capture,
}

/// The page tree, WinUAE's way: the app's own settings, the emulated Mac's
/// hardware, and how it meets the host.
const TREE: [(&str, &[(Tab, &str)]); 3] = [
    (
        "Settings",
        &[
            (Tab::Quickstart, "Quickstart"),
            (Tab::Configurations, "Configurations"),
        ],
    ),
    (
        "Hardware",
        &[
            (Tab::CpuRomRam, "CPU, ROM & RAM"),
            (Tab::Media, "Removable Media"),
            (Tab::Drives, "Drives"),
            (Tab::Slots, "Expansion Slots"),
        ],
    ),
    (
        "Host",
        &[
            (Tab::Display, "Display"),
            (Tab::SoundNetInput, "Sound, Network & Input"),
            (Tab::Capture, "Capture & States"),
            (Tab::Advanced, "Advanced"),
        ],
    ),
];

/// A saved profile in `configs/`, as the Configurations page lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresetRow {
    pub name: String,
    /// The file's name (without its folder).
    pub file: String,
    pub path: std::path::PathBuf,
    pub description: String,
    /// The model it configures (`Profile::model`).
    pub model: String,
}

impl PresetRow {
    pub fn of(path: &std::path::Path, p: &Profile) -> Self {
        PresetRow {
            name: p.name.clone(),
            file: path
                .file_name()
                .map_or(String::new(), |f| f.to_string_lossy().into_owned()),
            path: path.to_path_buf(),
            description: p.description.clone(),
            model: p.model.clone(),
        }
    }

    /// Whether the search text `q` (any case) is in its name, file or
    /// description.
    fn matches(&self, q: &str) -> bool {
        let q = q.trim().to_lowercase();
        q.is_empty()
            || [&self.name, &self.file, &self.description]
                .iter()
                .any(|s| s.to_lowercase().contains(&q))
    }
}

/// A framed group with a title, like WinUAE's group boxes.
fn group<R>(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(title).strong());
            ui.add_space(2.0);
            body(ui)
        })
        .inner
}

/// A button that gives `id` when clicked.
fn cmd(ui: &mut egui::Ui, out: &mut Vec<String>, id: &str, label: &str) -> egui::Response {
    let r = ui.button(label);
    if r.clicked() {
        out.push(id.to_string());
    }
    note_rect(ui, id, r.rect);
    r
}

/// Where a widget was drawn this frame, by a name (a command button's id,
/// or a field's): tests find what to click by it, so that they do not
/// depend on font metrics or on how a long line wraps. Nothing outside
/// tests.
#[cfg(test)]
fn note_rect(ui: &egui::Ui, key: &str, rect: egui::Rect) {
    // With the part of the page that shows (a widget scrolled out of
    // sight, or under the footer, cannot be clicked).
    let clip = ui.clip_rect();
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<std::collections::BTreeMap<String, [egui::Rect; 2]>>(
            rects_id(),
        )
        .insert(key.to_string(), [rect, clip]);
    });
}

#[cfg(not(test))]
fn note_rect(_ui: &egui::Ui, _key: &str, _rect: egui::Rect) {}

#[cfg(test)]
fn rects_id() -> egui::Id {
    egui::Id::new("panel-widget-rects")
}

/// The widgets [`note_rect`] has seen, by name: where each was drawn and
/// the part of the page then showing (tests).
#[cfg(test)]
pub fn widget_rects(ctx: &egui::Context) -> std::collections::BTreeMap<String, [egui::Rect; 2]> {
    ctx.data(|d| d.get_temp(rects_id()).unwrap_or_default())
}

/// Data the panel reads each frame.
pub struct PanelCtx<'a> {
    /// The profile the machine runs.
    pub profile: &'a Profile,
    /// The saved profiles in `configs/`.
    pub presets: &'a [PresetRow],
    /// The file the configuration shown was loaded from or saved to.
    pub loaded: Option<&'a std::path::Path>,
    /// Cached ROM scan and the check of the draft's ROM (refreshed on request).
    pub rom_rows: &'a [RomReport],
    pub rom_check: &'a RomReport,
    /// The app started on the chooser: nothing has booted yet.
    pub idle: bool,
    /// The configuration in force: the one waiting for the Mac's next
    /// restart if there is one, else the running one. Apply lights up when
    /// the draft differs from it.
    pub effective: &'a Profile,
    /// The configuration's machine is still being built: what to say.
    pub loading: Option<&'a str>,
    /// The configuration has changes that are not saved to its file.
    pub unsaved: bool,
    /// What draws each Voodoo2 of the running machine.
    pub raster: &'a [RasterStatus],
    /// What draws the running G4's Radeon 7500's 3D and, when the GPU was
    /// asked for and is not used, why (`None` without the card).
    pub radeon_3d: Option<(mac_devices::radeon_raster::Radeon3dBackend, Option<String>)>,
    /// Where the configuration shown differs from the running one in
    /// settings that need a cold reboot (`*` on those pages, and the note
    /// with the Cold Reboot button).
    pub cold: crate::builder::ColdSections,
    /// Where the picture is in the main window (none before a frame is
    /// drawn).
    pub view: Option<ViewStatus>,
}

/// The picture's place in the main window, for the Display page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewStatus {
    /// The window's inner size, in physical pixels.
    pub window: (u32, u32),
    /// The picture's rectangle in it.
    pub picture: crate::gpu::Rect,
    /// The guest's video mode.
    pub guest: (u32, u32),
    /// The Mac pixel under the host's pointer (`None` on the bars).
    pub pointer: Option<(u32, u32)>,
    /// The same with a pointer on the bars taken to the picture's edge.
    pub nearest: Option<(u32, u32)>,
}

impl ViewStatus {
    /// The line the Display page shows.
    pub fn text(&self) -> String {
        let (p, (gw, gh)) = (self.picture, self.guest);
        let scale = |a: u32, b: u32| {
            let s = f64::from(a) / f64::from(b.max(1));
            if s.fract() == 0.0 {
                format!("{s:.0}x")
            } else {
                format!("{s:.2}x")
            }
        };
        let (sx, sy) = (scale(p.w, gw), scale(p.h, gh));
        let scale = if sx == sy {
            sx
        } else {
            format!("{sx} by {sy}")
        };
        let pointer = match (self.pointer, self.nearest) {
            (Some((x, y)), _) => format!("pointer over Mac pixel ({x}, {y})"),
            (None, Some((x, y))) => format!("pointer beside the picture, nearest ({x}, {y})"),
            (None, None) => "no picture".into(),
        };
        format!(
            "The Mac's {gw}x{gh} is drawn {}x{} ({scale}) at ({}, {}) of the {}x{} window; {pointer}.",
            p.w, p.h, p.x, p.y, self.window.0, self.window.1
        )
    }
}

/// The footer's line on the chooser for a configuration without its ROM.
const NO_ROM_NOTE: &str =
    "This Mac's ROM file was not found: choose it on the Quickstart page, then press Start.";

/// The cold-reboot note in the F12 window's footer: that `shown` is not
/// what the Mac here has (`running`), and what loads it.
pub(crate) fn cold_note(running: &Profile, shown: &Profile) -> [String; 2] {
    if running.model == shown.model {
        return [
            "The configuration shown here doesn't match the one the Mac is using.".into(),
            "A cold reboot is required to load the changes on the pages marked *.".into(),
        ];
    }
    [
        format!(
            "The configuration shown here doesn't match the Mac that is loaded: {}.",
            model_name(running)
        ),
        format!(
            "A cold reboot is required to load the {}.",
            model_name(shown)
        ),
    ]
}

/// What the model of `p` is called.
pub(crate) fn model_name(p: &Profile) -> &str {
    crate::config::model_info(&p.model).map_or(p.model.as_str(), |m| m.name)
}

/// The note's colour: amber, like the other warnings.
const COLD_COLOR: egui::Color32 = egui::Color32::from_rgb(0xE6, 0xBE, 0x3C);

impl Tab {
    /// Whether this page has settings that wait for a cold reboot.
    fn cold(self, c: &crate::builder::ColdSections) -> bool {
        match self {
            Tab::CpuRomRam => c.cpu,
            Tab::Media => c.media,
            Tab::Drives => c.drives,
            Tab::Slots => c.slots,
            Tab::Display => c.display,
            Tab::SoundNetInput => c.sound,
            Tab::Advanced => c.advanced,
            Tab::Quickstart | Tab::Configurations | Tab::Capture => false,
        }
    }
}

/// A running Voodoo2's rasteriser, for the Expansion Slots page.
#[derive(Clone, Debug)]
pub struct RasterStatus {
    /// The PCI slot's name.
    pub slot: String,
    pub backend: mac_devices::voodoo2::raster::RasterBackend,
    /// What it is and runs on (the GPU adapter).
    pub description: String,
    /// Why the rasteriser asked for is not the one drawing.
    pub note: Option<String>,
}

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    tab: Tab,
    /// The profile being edited; `panel.apply` returns it to the application.
    pub draft: Option<Profile>,
    /// Set when the ROM table or badge should be recomputed.
    pub rom_dirty: bool,
    pub rom_table_dirty: bool,
    /// The saved profile picked in the Configurations list (by file).
    picked: Option<std::path::PathBuf>,
    /// The Configurations list's search text.
    search: String,
}

impl Panel {
    /// Show the CPU, ROM & RAM page (tests).
    #[cfg(test)]
    pub fn select_cpu_tab(&mut self) {
        self.tab = Tab::CpuRomRam;
    }

    /// Show the Capture & States page (tests).
    #[cfg(test)]
    pub fn select_capture_tab(&mut self) {
        self.tab = Tab::Capture;
    }

    /// Show the Display page (tests).
    #[cfg(test)]
    pub fn select_display_tab(&mut self) {
        self.tab = Tab::Display;
    }

    /// Show the Removable Media page (tests).
    #[cfg(test)]
    pub fn select_media_tab(&mut self) {
        self.tab = Tab::Media;
    }

    /// Show the Drives page (tests).
    #[cfg(test)]
    pub fn select_drives_tab(&mut self) {
        self.tab = Tab::Drives;
    }

    /// Show the Expansion Slots page (tests).
    #[cfg(test)]
    pub fn select_slots_tab(&mut self) {
        self.tab = Tab::Slots;
    }

    /// Show the Advanced page (tests).
    #[cfg(test)]
    pub fn select_advanced_tab(&mut self) {
        self.tab = Tab::Advanced;
    }

    /// Show the Quickstart page (tests).
    #[cfg(test)]
    pub fn select_quickstart_tab(&mut self) {
        self.tab = Tab::Quickstart;
    }

    /// Show the Configurations page (tests).
    #[cfg(test)]
    pub fn select_configurations_tab(&mut self) {
        self.tab = Tab::Configurations;
    }

    pub fn toggle(&mut self, current: &Profile) {
        self.open = !self.open;
        if self.open {
            self.draft = Some(current.clone());
            self.rom_dirty = true;
            self.rom_table_dirty = true;
        }
    }

    /// Open on the Configurations page (the start-up chooser).
    pub fn open_configurations(&mut self, current: &Profile) {
        self.tab = Tab::Configurations;
        self.open_with(current);
    }

    pub fn open_with(&mut self, current: &Profile) {
        if !self.open {
            self.toggle(current);
        }
    }

    /// The draft the ROM check should look at.
    pub fn draft_for_check(&self) -> Option<&Profile> {
        self.draft.as_ref()
    }

    /// Draw the panel over the whole of `ui` (the F12 window's own window,
    /// `props.rs`; a test's picture).
    pub fn show(
        &mut self,
        root: &mut egui::Ui,
        m: &MenuModel,
        pc: &mut PanelCtx<'_>,
        out: &mut Vec<String>,
    ) {
        if !self.open {
            return;
        }
        let Some(mut d) = self.draft.take() else {
            return;
        };
        let before = (d.model.clone(), d.rom.clone(), d.rom_search.clone());
        // A popup takes the size of its first, invisible pass, which egui
        // caps at `default_area_size` (600 x 400): the model list (18
        // models and its note) needs more height than that.
        if root.ctx().global_style().spacing.default_area_size.y < 640.0 {
            root.ctx()
                .all_styles_mut(|s| s.spacing.default_area_size.y = 640.0);
        }
        let mut tab = self.tab;
        // The pages scroll and the footer (the buttons, with the validation
        // messages) stays visible, whatever the window's size.
        let win_w = root.available_width().max(240.0);
        let issues = crate::validate::check(&d);
        let blocked = issues
            .iter()
            .any(|i| i.severity == crate::validate::Severity::Block);
        egui::CentralPanel::default().show(root, |ui| {
            // Bottom-up: the footer is laid out first, so the body gets exactly
            // the room above it and the buttons are never pushed off screen.
            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                let edited = d != *pc.effective;
                // WinUAE's row: the machine's buttons on the left, the
                // window's on the right.
                ui.horizontal(|ui| {
                    let button =
                        |text: &str| egui::Button::new(text).min_size(egui::vec2(64.0, 24.0));
                    let r = ui
                        .add_enabled(!pc.idle, button("Reset"))
                        .on_hover_text("Press the Mac's reset button")
                        .on_disabled_hover_text("The Mac has not been started");
                    if r.clicked() {
                        out.push("machine.soft".into());
                    }
                    note_rect(ui, "machine.soft", r.rect);
                    let r = ui
                        .add_enabled(!pc.idle, button("Reboot"))
                        .on_hover_text(
                            "Cold reboot: power the Mac off and on with the \
                                 configuration shown here",
                        )
                        .on_disabled_hover_text("The Mac has not been started");
                    if r.clicked() {
                        out.push("machine.hard".into());
                    }
                    note_rect(ui, "machine.hard", r.rect);
                    let r = ui.add(button("Quit"));
                    if r.clicked() {
                        out.push("file.quit".into());
                    }
                    note_rect(ui, "file.quit", r.rect);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // (Right to left: the last one first.)
                        let r = ui
                            .add(button("Cancel"))
                            .on_hover_text("Close this window; changes not applied are dropped");
                        if r.clicked() {
                            out.push("panel.close".into());
                        }
                        note_rect(ui, "panel.close", r.rect);
                        let apply = if edited { "Apply *" } else { "Apply" };
                        let r = ui
                            .add_enabled(edited && !blocked, button(apply))
                            .on_hover_text(if pc.idle {
                                "Take the changes without starting the Mac"
                            } else {
                                "Take the changes: removable media and the window, \
                                     mouse and printer settings at once; the rest \
                                     waits for a cold reboot (marked *)"
                            })
                            .on_disabled_hover_text("Nothing has been changed here");
                        if r.clicked() {
                            out.push("panel.apply".into());
                        }
                        note_rect(ui, "panel.apply", r.rect);
                        // Nothing booted yet: Start boots what the window
                        // shows. Running: OK takes the changes and closes.
                        let (id, text, tip) = if pc.idle {
                            ("panel.start", "Start", "Boot this configuration")
                        } else {
                            ("panel.ok", "OK", "Take the changes and close this window")
                        };
                        let r = ui.add_enabled(!blocked, button(text)).on_hover_text(tip);
                        if r.clicked() {
                            out.push(id.into());
                        }
                        note_rect(ui, id, r.rect);
                    });
                });
                if blocked {
                    ui.label("Fix the problems above to apply.");
                }
                if let Some(text) = pc.loading {
                    let r = ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(text);
                    });
                    note_rect(ui, "footer.loading", r.response.rect);
                }
                if pc.idle
                    && pc.loading.is_none()
                    && pc.rom_check.status == mac_core::rom_db::RomStatus::Missing
                {
                    let r = ui.label(NO_ROM_NOTE);
                    note_rect(ui, "footer.no_rom", r.rect);
                }
                // Settings that wait for a cold reboot: a note, never a
                // question; the running Mac is left alone until the button.
                if !pc.idle && pc.cold.any() {
                    let [differs, needed] = cold_note(pc.profile, &d);
                    // (Bottom up: the lower line first.)
                    ui.horizontal(|ui| {
                        let r = ui.colored_label(COLD_COLOR, needed);
                        note_rect(ui, "cold.note", r.rect);
                        let r = ui
                            .add_enabled(
                                !blocked,
                                egui::Button::new("Cold Reboot").min_size(egui::vec2(96.0, 24.0)),
                            )
                            .on_hover_text(
                                "Power the Mac off and on with the configuration shown \
                                 here: anything unsaved in the Mac is lost",
                            );
                        if r.clicked() {
                            out.push("machine.cold".into());
                        }
                        note_rect(ui, "machine.cold", r.rect);
                    });
                    let r = ui.label(egui::RichText::new(differs).color(COLD_COLOR).strong());
                    note_rect(ui, "cold.differs", r.rect);
                }
                // A card's warnings are in the Expansion Slots page's
                // Status box; here only a pointer to it (what blocks
                // Apply stays here, as everything else does).
                let slot_notes = issues
                    .iter()
                    .filter(|i| slot_issue(i) && i.severity == crate::validate::Severity::Warn)
                    .count();
                let shown: Vec<&crate::validate::Issue> = issues
                    .iter()
                    .filter(|i| !slot_issue(i) || i.severity == crate::validate::Severity::Block)
                    .collect();
                if slot_notes > 0 && tab != Tab::Slots {
                    let text = format!(
                        "{slot_notes} note{} about the expansion cards: see Expansion Slots",
                        if slot_notes == 1 { "" } else { "s" }
                    );
                    let r = ui.link(text);
                    if r.clicked() {
                        tab = Tab::Slots;
                    }
                    note_rect(ui, "footer.slot-notes", r.rect);
                }
                if shown.len() > 3 {
                    ui.label(format!("... and {} more", shown.len() - 3));
                }
                for i in shown.iter().take(3).rev() {
                    let (color, mark) = issue_style(i);
                    ui.colored_label(color, format!("{mark} {}", i.text));
                }
                ui.separator();
                let body_w = (win_w - 190.0).max(100.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    let body_h = ui.available_height().max(60.0);
                    ui.horizontal_top(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("tabs")
                            .max_height(body_h)
                            .auto_shrink([true, false])
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_min_width(150.0);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    for (heading, pages) in TREE {
                                        ui.label(egui::RichText::new(heading).strong());
                                        for &(t, name) in pages {
                                            ui.horizontal(|ui| {
                                                ui.add_space(14.0);
                                                let cold = !pc.idle && t.cold(&pc.cold);
                                                let label = if cold {
                                                    egui::RichText::new(format!("{name} *"))
                                                        .color(COLD_COLOR)
                                                } else {
                                                    egui::RichText::new(name)
                                                };
                                                let r = ui.selectable_label(tab == t, label);
                                                if r.clicked() {
                                                    tab = t;
                                                }
                                                note_rect(ui, &format!("tab.{name}"), r.rect);
                                            });
                                        }
                                        ui.add_space(4.0);
                                    }
                                });
                            });
                        ui.separator();
                        // The room left beside the page list (the window's
                        // margins taken off), so that a page is never drawn
                        // wider than what shows of it.
                        let page_w = ui.available_width().min(body_w).max(100.0);
                        egui::ScrollArea::both()
                            .id_salt("page")
                            .max_height(body_h)
                            .max_width(page_w)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    if tab == Tab::Capture {
                                        capture_page(ui, m, out);
                                    } else if tab == Tab::Configurations {
                                        configurations_page(
                                            ui,
                                            body_h,
                                            &mut d,
                                            pc,
                                            out,
                                            &mut self.picked,
                                            &mut self.search,
                                        );
                                    } else {
                                        page(
                                            ui,
                                            body_h,
                                            tab,
                                            &mut d,
                                            pc,
                                            out,
                                            &mut self.rom_table_dirty,
                                        );
                                    }
                                });
                            });
                    });
                });
            });
        });
        self.tab = tab;
        if (d.model.clone(), d.rom.clone(), d.rom_search.clone()) != before {
            self.rom_dirty = true;
            self.rom_table_dirty = d.rom_search != before.2 || self.rom_table_dirty;
        }
        self.draft = Some(d);
    }
}

fn badge(ui: &mut egui::Ui, r: &RomReport) {
    let (color, text) = match r.status {
        RomStatus::Verified => (
            egui::Color32::from_rgb(40, 160, 60),
            "Verified official ROM",
        ),
        RomStatus::AlternateRevision => (
            egui::Color32::from_rgb(60, 130, 200),
            "Known alternate revision",
        ),
        RomStatus::Missing => (egui::Color32::from_rgb(200, 150, 30), "Missing"),
        RomStatus::BadChecksum => (
            egui::Color32::from_rgb(200, 50, 50),
            "Bad dump / modified checksum",
        ),
        RomStatus::WrongModel => (egui::Color32::from_rgb(200, 50, 50), "Another model's ROM"),
        RomStatus::Unrecognized => (egui::Color32::from_rgb(150, 150, 150), "Unrecognized ROM"),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format!(" {text} "))
                .background_color(color)
                .color(egui::Color32::WHITE),
        );
        ui.label(&r.detail);
    });
    if let (Some(h), Some(c)) = (r.header, r.crc32) {
        // The numbers computed from the file, to compare with a ROM list.
        ui.label(format!(
            "Header checksum {h:08X}   CRC32 {c:08X} (computed)"
        ));
    } else if let Some(h) = r.header {
        ui.label(format!("Header checksum {h:08X}"));
    }
}

fn page(
    ui: &mut egui::Ui,
    body_h: f32,
    tab: Tab,
    d: &mut Profile,
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
    rom_table_dirty: &mut bool,
) {
    match tab {
        Tab::Quickstart => quickstart_page(ui, d, pc, out),
        Tab::Configurations => {}
        Tab::CpuRomRam => cpu_page(ui, body_h, d, pc, out, rom_table_dirty),
        Tab::Display => display_page(ui, d, pc, out),
        Tab::Media => media_page(ui, d, out),
        Tab::Drives => drives_page(ui, d, out, !pc.idle && pc.cold.drives),
        Tab::Slots => slots_page(ui, d, pc, out),
        Tab::Advanced => {
            advanced_page(ui, d, out);
            ui.separator();
            ui.label(egui::RichText::new("Debugging").strong());
            cmd(ui, out, "view.debug", "Debug Console & Memory  (F8)");
        }
        // (Drawn by the caller: it needs what the other pages do not.)
        Tab::Capture => {}
        Tab::SoundNetInput => sound_net_input_page(ui, d, out),
    }
}

/// A drive's image as a row shows it: the file's name, cut in the middle
/// when long, the full path on hover; "(empty)" without one.
fn image_label(ui: &mut egui::Ui, path: Option<&str>, max: usize) {
    match path {
        Some(p) => {
            let name = std::path::Path::new(p)
                .file_name()
                .map_or(p.to_string(), |n| n.to_string_lossy().into_owned());
            ui.label(ellipsize(&name, max)).on_hover_text(p);
        }
        None => {
            ui.label(egui::RichText::new("(empty)").weak());
        }
    }
}

/// Whether a validation issue is about an expansion slot's card: shown in
/// the Expansion Slots page's Status box instead of under every page.
pub fn slot_issue(i: &crate::validate::Issue) -> bool {
    i.text.starts_with("PCI slot") || i.text.starts_with("Slot $")
}

/// The colour and mark an issue is shown with.
fn issue_style(i: &crate::validate::Issue) -> (egui::Color32, &'static str) {
    match i.severity {
        crate::validate::Severity::Block => (egui::Color32::from_rgb(230, 90, 80), "BLOCKED:"),
        crate::validate::Severity::Warn => (egui::Color32::from_rgb(230, 190, 60), "Warning:"),
    }
}

/// `text` cut to `max` characters with a middle ellipsis (keeps the end, which
/// holds the checksum in ROM file names).
fn ellipsize(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max || max < 8 {
        return text.to_string();
    }
    let head: String = text.chars().take(max / 2 - 1).collect();
    let tail: String = text.chars().skip(n - (max - max / 2)).collect();
    format!("{head}...{tail}")
}

/// The question before quitting with a changed configuration, drawn in the
/// window over everything else: Save, Don't Save or Cancel.
fn quit_prompt(ctx: &egui::Context, out: &mut Vec<String>) {
    egui::Modal::new(egui::Id::new("quit-prompt")).show(ctx, |ui| {
        ui.set_width(360.0);
        ui.heading("Quit");
        ui.label("The configuration has changed. Save it before quitting?");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                out.push("quit.save".into());
            }
            if ui.button("Don't Save").clicked() {
                out.push("quit.discard".into());
            }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                out.push("quit.cancel".into());
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_are_cut_in_the_middle_and_keep_their_checksum() {
        let long = "MacQuadra605-LC475-Performa475-575_FF7439EE.rom";
        let cut = ellipsize(long, 34);
        assert!(cut.chars().count() <= 36, "{cut}");
        assert!(cut.ends_with("FF7439EE.rom") && cut.contains("..."));
        assert_eq!(ellipsize("MacSE_B2E362A8.rom", 34), "MacSE_B2E362A8.rom");
    }

    #[test]
    fn f12_toggles_the_panel_and_a_draft_follows_the_profile() {
        let profile = Profile::default();
        let mut p = Panel::default();
        assert!(!p.open && p.draft.is_none());
        p.toggle(&profile); // F12
        assert!(p.open);
        assert_eq!(p.draft.as_ref(), Some(&profile));
        assert!(
            p.rom_dirty && p.rom_table_dirty,
            "the badge is recomputed on open"
        );
        p.toggle(&profile); // F12 again closes it
        assert!(!p.open);
        // Machine > Hardware Properties only ever opens.
        p.open_with(&profile);
        p.open_with(&profile);
        assert!(p.open);
    }
}

#[cfg(test)]
mod view_tests {
    use super::ViewStatus;
    use crate::gpu::Rect;
    use crate::menu::Scale;
    use crate::viewport;

    fn status(scale: Scale, win: (u32, u32), at: (f64, f64)) -> ViewStatus {
        let guest = (640, 480);
        let picture = viewport::picture(scale, win.0, win.1, 0, guest.0, guest.1);
        ViewStatus {
            window: win,
            picture,
            guest,
            pointer: viewport::to_guest(picture, guest, at),
            nearest: viewport::to_guest_clamped(picture, guest, at),
        }
    }

    #[test]
    fn the_display_page_says_where_the_picture_and_the_pointer_are() {
        assert_eq!(
            status(Scale::Fit, (1920, 1080), (960.0, 540.0)).text(),
            "The Mac's 640x480 is drawn 1440x1080 (2.25x) at (240, 0) of the 1920x1080 window; \
             pointer over Mac pixel (320, 240)."
        );
        assert_eq!(
            status(Scale::Integer, (5120, 1440), (10.0, 720.0)).text(),
            "The Mac's 640x480 is drawn 1920x1440 (3x) at (1600, 0) of the 5120x1440 window; \
             pointer beside the picture, nearest (0, 240)."
        );
        assert_eq!(
            status(Scale::Stretch, (5120, 1440), (5119.0, 1439.0)).text(),
            "The Mac's 640x480 is drawn 5120x1440 (8x by 3x) at (0, 0) of the 5120x1440 window; \
             pointer over Mac pixel (639, 479)."
        );
        let none = ViewStatus {
            window: (0, 0),
            picture: Rect::default(),
            guest: (640, 480),
            pointer: None,
            nearest: None,
        };
        assert!(none.text().ends_with("no picture."), "{}", none.text());
    }
}
