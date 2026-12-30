//! The in-window user interface (the debug drawer, the Disk Explorer, the
//! quit question; the F12 window is a window of its own, `props.rs`), drawn with a small software rasteriser straight into the softbuffer
//! pixels (no GPU, no GTK), so Windows, macOS and Linux (X11 and Wayland)
//! show the same menus. Menu items are string ids that
//! [`crate::menu::parse`] turns into actions.

use egui::TextureId;
pub(crate) use mac_ui::soft::{render, render_layers, Texture};
use std::collections::HashMap;
use winit::event::WindowEvent;
use winit::window::Window;

/// What the F12 window is told besides the configuration.
pub struct MenuModel {
    /// Ask in the window whether to save the configuration before quitting
    /// (a system dialog could end up out of sight: Windows then only beeps
    /// at clicks on the blocked window).
    pub quit_prompt: bool,
    /// A video is being recorded: what to say about it.
    pub recording: Option<String>,
    /// What recording would use, shown under "Record Video to File...".
    pub record_note: &'static str,
    /// Host folders being packed before the Mac starts: what is being done
    /// and the share done (0 to 1), shown over the picture.
    pub packing: Option<(String, f32)>,
}

pub struct Ui {
    ctx: egui::Context,
    state: egui_winit::State,
    textures: HashMap<TextureId, Texture>,
    pub panel: crate::panel::Panel,
    /// The Disk Explorer window and the drives it offers (key, label).
    pub explorer: crate::explorer::Explorer,
    pub explorer_sources: Vec<(String, String)>,
    /// The debug drawer (console and memory inspector), hidden by default.
    pub debug: crate::debug::Drawer,
    ppp: f32,
}

impl Ui {
    pub fn new(window: &Window) -> Ui {
        Ui::with(window, window.scale_factor() as f32)
    }

    /// The interface without a window, for tests of what it holds.
    #[cfg(test)]
    pub(crate) fn detached() -> Ui {
        use winit::raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle};
        struct NoDisplay;
        impl HasDisplayHandle for NoDisplay {
            fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
                Err(HandleError::NotSupported)
            }
        }
        Ui::with(&NoDisplay, 1.0)
    }

    fn with(display: &dyn winit::raw_window_handle::HasDisplayHandle, ppp: f32) -> Ui {
        let ctx = egui::Context::default();
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            display,
            Some(ppp),
            None,
            None,
        );
        Ui {
            ctx,
            state,
            textures: HashMap::new(),
            panel: crate::panel::Panel::default(),
            explorer: crate::explorer::Explorer::default(),
            explorer_sources: Vec::new(),
            debug: crate::debug::Drawer::default(),
            ppp,
        }
    }

    /// True when the pointer is over a popup or a panel, or egui
    /// is dragging something.
    pub fn wants_pointer(&self) -> bool {
        self.ctx.egui_wants_pointer_input()
            || self.ctx.is_pointer_over_egui()
            || egui::Popup::is_any_open(&self.ctx)
    }

    /// True when an egui text box has the keyboard (the console's search,
    /// the inspector's address): keys typed there must not reach the Mac.
    pub fn wants_keyboard(&self) -> bool {
        self.ctx.egui_wants_keyboard_input()
    }

    /// Feed a window event to egui; true when egui used it (the Mac must not see it).
    /// Give a window event to egui: whether egui took it, and whether the
    /// UI must be drawn again (a hover, a click, a menu opening).
    pub fn on_event(&mut self, window: &Window, event: &WindowEvent) -> (bool, bool) {
        self.ppp = window.scale_factor() as f32;
        let r = self.state.on_window_event(window, event);
        (r.consumed, r.repaint)
    }

    /// egui asked to be drawn again (an animation, a menu settling).
    pub fn wants_repaint(&self) -> bool {
        self.ctx.has_requested_repaint()
    }

    /// Run the UI for one frame and paint it into `buf` (0x00RRGGBB, `w` x `h`).
    /// Returns the menu ids that were chosen.
    pub fn frame(
        &mut self,
        window: &Window,
        model: &MenuModel,
        buf: &mut [u32],
        size: (u32, u32),
        debug_ctx: &crate::debug::DebugCtx<'_>,
    ) -> Vec<String> {
        let raw = self.state.take_egui_input(window);
        let mut chosen: Vec<String> = Vec::new();
        let explorer = &mut self.explorer;
        let sources = &self.explorer_sources;
        let debug = &mut self.debug;
        let platform = render(&self.ctx, raw, &mut self.textures, buf, size, |ui| {
            crate::panel::overlays(ui.ctx(), model, &mut chosen);
            debug.show(ui, debug_ctx, &mut chosen);
            explorer.show(
                ui.ctx(),
                &crate::explorer::ExplorerCtx { sources },
                &mut chosen,
            );
        });
        self.state.handle_platform_output(window, platform);
        chosen
    }
}

impl Ui {
    /// [`Ui::frame`] for the GPU path: paints into every buffer of `bufs` and
    /// also returns the pixel box the interface touched.
    pub fn frame_layers(
        &mut self,
        window: &Window,
        model: &MenuModel,
        bufs: &mut [&mut [u32]],
        size: (u32, u32),
        debug_ctx: &crate::debug::DebugCtx<'_>,
    ) -> (Vec<String>, Option<[u32; 4]>) {
        let raw = self.state.take_egui_input(window);
        let mut chosen: Vec<String> = Vec::new();
        let explorer = &mut self.explorer;
        let sources = &self.explorer_sources;
        let debug = &mut self.debug;
        let (platform, bounds) =
            render_layers(&self.ctx, raw, &mut self.textures, bufs, size, |ui| {
                crate::panel::overlays(ui.ctx(), model, &mut chosen);
                debug.show(ui, debug_ctx, &mut chosen);
                explorer.show(
                    ui.ctx(),
                    &crate::explorer::ExplorerCtx { sources },
                    &mut chosen,
                );
            });
        self.state.handle_platform_output(window, platform);
        (chosen, bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Profile;

    /// Render the interface, with the F12 window open or not, headlessly into a buffer.
    fn shot(open_panel: bool) -> Vec<u32> {
        shot_with(open_panel, false)
    }

    fn shot_with(open_panel: bool, quit_prompt: bool) -> Vec<u32> {
        let (w, h) = (800u32, 520u32);
        let ctx = egui::Context::default();
        let mut textures = HashMap::new();
        let mut buf = vec![0x0030_3030u32; (w * h) as usize];
        let profile = Profile::default();
        let model = MenuModel {
            quit_prompt,
            recording: None,
            record_note: "",
            packing: None,
        };
        let presets = rows(&["Macintosh SE", "Macintosh IIci"]);
        let mut panel = crate::panel::Panel::default();
        if open_panel {
            panel.toggle(&profile);
        }
        let rom_check = crate::config::rom_status(&profile);
        let rom_rows = Vec::new();
        let mut chosen = Vec::new();
        // A few frames: layout and fade-in settle.
        for frame in 0..6 {
            buf.fill(0x0030_3030);
            let raw = egui::RawInput {
                time: Some(f64::from(frame) * 0.2),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                ..Default::default()
            };
            let mut pctx = crate::panel::PanelCtx {
                profile: &profile,
                presets: &presets,
                loaded: None,
                rom_rows: &rom_rows,
                rom_check: &rom_check,
                idle: false,
                effective: &profile,
                unsaved: false,
                raster: &[],
                radeon_3d: None,
                loading: None,
                cold: crate::builder::ColdSections::default(),
                view: None,
            };
            render(&ctx, raw, &mut textures, &mut buf, (w, h), |ui| {
                crate::panel::overlays(ui.ctx(), &model, &mut chosen);
                panel.show(ui, &model, &mut pctx, &mut chosen);
            });
        }
        if let Some(dir) = std::env::var_os("UI_SHOT") {
            let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in &buf {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            let name = if open_panel {
                "panel.ppm"
            } else {
                "menubar.ppm"
            };
            std::fs::write(std::path::Path::new(&dir).join(name), ppm).unwrap();
        }
        buf
    }

    /// There is no menu bar: with the F12 window closed the interface
    /// paints nothing over the picture.
    #[test]
    fn nothing_is_drawn_while_the_f12_window_is_closed() {
        let buf = shot(false);
        assert!(
            buf.iter().all(|&p| p == 0x0030_3030),
            "something was painted over the picture"
        );
    }

    #[test]
    fn the_f12_panel_draws_a_window() {
        let closed = shot(false);
        let open = shot(true);
        let differing = closed.iter().zip(&open).filter(|(a, b)| a != b).count();
        assert!(
            differing > 20_000,
            "the panel changed only {differing} pixels"
        );
    }

    /// A page of the F12 window for a G4 with drives, drawn at the size of
    /// the user's window; the events are fed one a frame after it settles.
    /// Gives the pixels and the ids chosen.
    fn page_shot(
        select: fn(&mut crate::panel::Panel),
        recording: Option<String>,
        events: Vec<egui::Event>,
        name: &str,
    ) -> (Vec<u32>, Vec<String>) {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        profile.scsi_hd = Some("disks/G4_9.2.2_Sparse_2047MB_ID0.hda".into());
        profile.set_scsi_cd(
            2,
            Some("disks/Macintosh/Games/PowerPC/A_Long_Name.iso".into()),
        );
        page_shot_of(&profile, select, recording, events, name, (660, 760))
    }

    /// [`page_shot`] with the profile and window size given.
    fn page_shot_of(
        profile: &Profile,
        select: fn(&mut crate::panel::Panel),
        recording: Option<String>,
        events: Vec<egui::Event>,
        name: &str,
        size: (u32, u32),
    ) -> (Vec<u32>, Vec<String>) {
        let (buf, chosen, _) = page_shot_draft(profile, select, recording, events, name, size);
        (buf, chosen)
    }

    std::thread_local! {
        /// The panel's widgets by name, as the last page shot drew them.
        static LAST_RECTS: std::cell::RefCell<std::collections::BTreeMap<String, [egui::Rect; 2]>> =
            const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
        /// Saved profiles for the page shots of this thread; when there
        /// are any, the shot is of the start-up chooser (nothing running).
        static CHOOSER: std::cell::RefCell<Vec<crate::panel::PresetRow>> =
            const { std::cell::RefCell::new(Vec::new()) };
        /// The saved profile the shots' window has loaded, if any.
        static LOADED: std::cell::RefCell<Option<std::path::PathBuf>> =
            const { std::cell::RefCell::new(None) };
        /// The Mac running behind the shots, when it is not the one shown.
        static RUNNING: std::cell::RefCell<Option<Profile>> =
            const { std::cell::RefCell::new(None) };
        /// What the shots' running Mac would need a cold reboot for.
        static COLD: std::cell::Cell<crate::builder::ColdSections> =
            const { std::cell::Cell::new(crate::builder::ColdSections {
                cpu: false,
                drives: false,
                media: false,
                slots: false,
                display: false,
                sound: false,
                advanced: false,
            }) };
    }

    /// Saved-profile rows with these names (files `0.toml`, `1.toml`...).
    fn rows(names: &[&str]) -> Vec<crate::panel::PresetRow> {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| crate::panel::PresetRow {
                name: (*n).to_string(),
                file: format!("{i}.toml"),
                path: std::path::PathBuf::from(format!("configs/{i}.toml")),
                description: String::new(),
                model: "se".to_string(),
            })
            .collect()
    }

    /// The chooser's Configurations page, WinUAE's way: a profile is
    /// picked in the list, then Load (or Delete) acts on it; Save and Save
    /// As save what the window shows. The footer has Start, Apply and
    /// Cancel on the right, Reset, Reboot and Quit on the left.
    #[test]
    fn the_configurations_list_picks_then_loads() {
        let long = "TEST: Quake II textured on the Voodoo4 (G4, 256 MB, MacVoodoo; when \
                    asked for a display, pick the small one) and more words to be long";
        CHOOSER.with(|c| *c.borrow_mut() = rows(&["Macintosh SE", long, "Macintosh IIci"]));
        let profile = Profile::default();
        let select = crate::panel::Panel::select_configurations_tab;
        let shot = |events, name| page_shot_of(&profile, select, None, events, name, (660, 760));
        let (_, chosen) = shot(Vec::new(), "configs.ppm");
        assert!(chosen.is_empty(), "{chosen:?}");
        let row = widget_at("cfg.row.1");
        let load = widget_at("cfg.load");
        let delete = widget_at("cfg.delete");
        for key in ["panel.save", "panel.saveas", "file.load", "cfg.show"] {
            let (x, y) = widget_at(key);
            let (_, chosen) = shot(click_at(x, y), "configs2.ppm");
            assert_eq!(chosen, [key]);
        }
        // Nothing picked: Load and Delete do nothing.
        let (_, chosen) = shot(click_at(load.0, load.1), "configs2.ppm");
        assert!(chosen.is_empty(), "{chosen:?}");
        // A click on a row only picks it.
        let (_, chosen) = shot(click_at(row.0, row.1), "configs2.ppm");
        assert!(chosen.is_empty(), "{chosen:?}");
        for (at, want) in [(load, "preset.load.1"), (delete, "preset.delete.1")] {
            let mut events = click_at(row.0, row.1);
            events.extend(click_at(at.0, at.1));
            let (_, chosen) = shot(events, "configs3.ppm");
            assert_eq!(chosen, [want]);
        }
        for key in ["panel.start", "panel.close", "file.quit"] {
            let (x, y) = widget_at(key);
            let (_, chosen) = shot(click_at(x, y), "configs2.ppm");
            assert_eq!(chosen, [key]);
        }
        CHOOSER.with(|c| c.borrow_mut().clear());
    }

    /// A card's warnings (the Voodoo2's) are in the Expansion Slots page's
    /// Status box; the other pages' footers only point there, and the
    /// pointer opens that page.
    #[test]
    fn slot_warnings_are_on_the_slots_page() {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        profile.slots.pci.insert("2".into(), "voodoo2".into());
        // (Tall enough for the AGP card's 3D setting above the slots.)
        let size = (900, 960);
        let drives = crate::panel::Panel::select_drives_tab;
        page_shot_of(&profile, drives, None, Vec::new(), "notes.ppm", size);
        let link = widget_at("footer.slot-notes");
        assert!(
            LAST_RECTS.with(|r| !r.borrow().contains_key("raster.2.Cpu")),
            "the Drives page"
        );
        page_shot_of(
            &profile,
            drives,
            None,
            click_at(link.0, link.1),
            "notes2.ppm",
            size,
        );
        assert!(
            LAST_RECTS.with(|r| r.borrow().contains_key("raster.2.Cpu")),
            "the pointer opens the Expansion Slots page"
        );
        let slots = crate::panel::Panel::select_slots_tab;
        let (buf, _) = page_shot_of(&profile, slots, None, Vec::new(), "notes3.ppm", size);
        let amber = buf.iter().filter(|&&p| p & 0xFF_FFFF == 0xE6_BE3C).count();
        assert!(amber > 20, "the Voodoo2's note in the Status box");
        assert!(
            LAST_RECTS.with(|r| !r.borrow().contains_key("footer.slot-notes")),
            "no pointer on the page itself"
        );
    }

    /// Quickstart: the ROM is chosen into the window's draft, and the
    /// start-up disks have their Mount and Eject.
    #[test]
    fn quickstart_picks_the_rom_and_the_start_up_disks() {
        let profile = Profile::default();
        let select = crate::panel::Panel::select_quickstart_tab;
        let size = (660, 760);
        let shot = |events, name| page_shot_of(&profile, select, None, events, name, size);
        let (_, chosen) = shot(Vec::new(), "quick.ppm");
        assert!(chosen.is_empty(), "{chosen:?}");
        for key in ["panel.rom", "fd.1.insert", "hd.0.mount", "cd.3.mount"] {
            let (x, y) = widget_at(key);
            let (_, chosen) = shot(click_at(x, y), "quick2.ppm");
            assert_eq!(chosen, [key]);
        }
    }

    /// The models that run, as the model list names them.
    const RUNNABLE: [&str; 30] = [
        "mac128k",
        "mac512k",
        "macplus",
        "se",
        "classic",
        "se30",
        "iix",
        "iicx",
        "iici",
        "iisi",
        "classicii",
        "lcii",
        "lciii",
        "quadra700",
        "quadra900",
        "quadra950",
        "quadra650",
        "quadra800",
        "centris610",
        "quadra610",
        "centris650",
        "lc580",
        "pm6100",
        "pm7100",
        "pm8100",
        "pm8500",
        "g3beige",
        "g3bw",
        "g4yikes",
        "g4sawtooth",
    ];

    /// Quickstart's defaults line, for every model that runs and at two
    /// window widths: drawn whole (wrapped, never cut) inside the page,
    /// under the Model list and above Reset to Model Defaults, overlapping
    /// neither.
    #[test]
    fn the_model_defaults_line_fits_under_the_model_list_for_every_model() {
        let select = crate::panel::Panel::select_quickstart_tab;
        for size in [(660, 760), (560, 900)] {
            for id in RUNNABLE {
                let profile = crate::defaults::default_profile(id, &Default::default()).unwrap();
                let name = format!("quick-defaults-{id}-{}.ppm", size.0);
                page_shot_of(&profile, select, None, Vec::new(), &name, size);
                let rect = |key: &str| {
                    LAST_RECTS
                        .with(|r| r.borrow().get(key).copied())
                        .unwrap_or_else(|| panic!("{id}: no {key}"))
                };
                let [line, clip] = rect("quick.defaults");
                let [model, _] = rect("quick.model");
                let [reset, _] = rect("quick.reset");
                assert!(
                    clip.expand(1.0).contains_rect(line),
                    "{id} {size:?}: {line:?} outside {clip:?}"
                );
                assert!(
                    line.min.y >= model.max.y,
                    "{id} {size:?}: over the Model list"
                );
                assert!(
                    line.max.y <= reset.min.y,
                    "{id} {size:?}: over the Reset button"
                );
                assert!(
                    line.height() < 80.0,
                    "{id} {size:?}: {} high",
                    line.height()
                );
            }
        }
    }

    /// A profile of the SE with a name of its own and drives in use.
    fn own_se() -> Profile {
        Profile {
            name: "Lab bench".into(),
            floppy1: Some("disks/Mine.dsk".into()),
            scsi_hd: Some("disks/Mine.hda".into()),
            ram_kb: 2048,
            ..Profile::default()
        }
    }

    /// `profile` with its model in `id`'s CPU family (that family's
    /// default, when it was in another), so the Model list shows `id`.
    fn in_family_of(profile: &Profile, id: &str) -> Profile {
        let group = crate::config::model_cpu_group(id);
        let mut p = profile.clone();
        if crate::config::model_cpu_group(&p.model) != group {
            p.model = crate::config::cpu_group_default(group).into();
        }
        p
    }

    /// The keys of the Model list's entries in the last page shot.
    fn listed_models() -> Vec<String> {
        LAST_RECTS.with(|r| {
            r.borrow()
                .keys()
                .filter_map(|k| k.strip_prefix("quick.model."))
                .filter(|k| !k.starts_with("why."))
                .map(str::to_string)
                .collect()
        })
    }

    /// The model list's entry for `id`, after the list is opened.
    fn model_entry(profile: &Profile, id: &str) -> ((f32, f32), (f32, f32)) {
        let select = crate::panel::Panel::select_quickstart_tab;
        page_shot_of(
            profile,
            select,
            None,
            Vec::new(),
            "quick-model.ppm",
            (660, 760),
        );
        let combo = widget_at("quick.model");
        page_shot_of(
            profile,
            select,
            None,
            click_at(combo.0, combo.1),
            "quick-model2.ppm",
            (660, 760),
        );
        (combo, widget_at(&format!("quick.model.{id}")))
    }

    /// The CPU list above the Model list: choosing a family switches the
    /// draft to that family's default model (an emulated one, with its
    /// whole default hardware, keeping the name and drives), and the Model
    /// list then shows that family's models and no other.
    #[test]
    fn choosing_a_cpu_family_lists_its_models_and_takes_its_default() {
        let select = crate::panel::Panel::select_quickstart_tab;
        for group in crate::config::CPU_GROUPS {
            // From a model of another family (the SE's, or the G4's for
            // the 68000).
            let mut profile = own_se();
            if group == "68000" {
                profile.model = "g4sawtooth".into();
            }
            page_shot_of(
                &profile,
                select,
                None,
                Vec::new(),
                "quick-cpu.ppm",
                (660, 760),
            );
            let combo = widget_at("quick.cpu");
            page_shot_of(
                &profile,
                select,
                None,
                click_at(combo.0, combo.1),
                "quick-cpu2.ppm",
                (660, 760),
            );
            let entry = widget_at(&format!("quick.cpu.{group}"));
            let mut events = click_at(combo.0, combo.1);
            events.extend(click_at(entry.0, entry.1));
            let (_, _, draft) =
                page_shot_draft(&profile, select, None, events, "quick-cpu3.ppm", (660, 760));
            let d = draft.expect("a draft");
            let id = crate::config::cpu_group_default(group);
            assert_eq!(d.model, id, "{group}");
            let want = crate::defaults::default_profile(id, &Default::default()).unwrap();
            assert_eq!(
                (d.ram_kb, d.video.clone(), d.fpu, d.rom.clone()),
                (want.ram_kb, want.video.clone(), want.fpu, want.rom),
                "{group}"
            );
            assert_eq!(
                (d.name.as_str(), d.scsi_hd.as_deref()),
                ("Lab bench", Some("disks/Mine.hda"))
            );
            // The Model list now holds the family's six to nine models.
            let (_, _) = model_entry(&d, id);
            let mut listed = listed_models();
            listed.sort();
            let mut family: Vec<String> = crate::config::MODELS
                .iter()
                .filter(|m| crate::config::cpu_group(m.cpu) == group)
                .map(|m| m.id.to_string())
                .collect();
            family.sort();
            assert_eq!(listed, family, "{group}");
            assert!((6..=9).contains(&family.len()), "{group}");
        }
    }

    /// The entries of the Quickstart's open Configuration list, as their
    /// places in `config::builtin_profiles`.
    fn configurations_listed() -> Vec<usize> {
        let mut v: Vec<usize> = LAST_RECTS.with(|r| {
            r.borrow()
                .keys()
                .filter_map(|k| k.strip_prefix("quick.config.")?.parse().ok())
                .collect()
        });
        v.sort_unstable();
        v
    }

    /// The Quickstart's Configuration box shows what is loaded, also a
    /// user's own with a very long name; its list is no wider than the box
    /// and inside the page. Another model chosen loads that model's own
    /// default configuration.
    #[test]
    fn the_configuration_list_follows_the_model() {
        let select = crate::panel::Panel::select_quickstart_tab;
        let long = "An LC III with a very long name that would push the list past \
                    the edge of the window and over the sidebar's labels";
        let mut profile = crate::defaults::default_profile("lciii", &Default::default()).unwrap();
        profile.name = long.into();
        let shot = |profile: &Profile, events| {
            page_shot_draft(
                profile,
                select,
                None,
                events,
                "quick-config.ppm",
                (660, 760),
            )
        };
        shot(&profile, Vec::new());
        widget_at(&format!("quick.config.shows.{long}"));
        let combo = widget_at("quick.config");
        shot(&profile, click_at(combo.0, combo.1));
        let rects = LAST_RECTS.with(|r| r.borrow().clone());
        let listed = configurations_listed();
        assert_eq!(listed.len(), 2, "the default and the preset");
        let boxed = rects["quick.config"][0];
        for i in &listed {
            let r = rects[&format!("quick.config.{i}")][0];
            assert!(
                r.min.x >= boxed.min.x - 12.0 && r.max.x <= boxed.max.x + 12.0,
                "{i} at {r:?}, the box at {boxed:?}"
            );
            // Never past the page's right edge.
            assert!(r.max.x <= 660.0, "{i} at {r:?}");
        }
        // The box grew for the long name as far as the page lets it,
        // wider than the other lists (at most 300 points).
        assert!(boxed.width() > 300.0, "the box at {boxed:?}");
        // One picked: the app's own is loaded, by its name.
        let entry = widget_at(&format!("quick.config.{}", listed[1]));
        let mut events = click_at(combo.0, combo.1);
        events.extend(click_at(entry.0, entry.1));
        let (_, chosen, _) = shot(&profile, events);
        assert_eq!(chosen, ["quick.load.mac-lc-iii.toml"]);
        // The CPU list to the 68040: its default model, the Quadra 700.
        let cpu = widget_at("quick.cpu");
        shot(&profile, click_at(cpu.0, cpu.1));
        let entry = widget_at("quick.cpu.68040");
        let mut events = click_at(cpu.0, cpu.1);
        events.extend(click_at(entry.0, entry.1));
        let (_, chosen, _) = shot(&profile, events);
        assert_eq!(chosen, ["quick.load.quadra700.toml"]);
        // The Model list to the LC 580.
        let mut q = profile.clone();
        q.model = "quadra700".into();
        let (combo, entry) = model_entry(&q, "lc580");
        let mut events = click_at(combo.0, combo.1);
        events.extend(click_at(entry.0, entry.1));
        let (_, chosen, draft) = shot(&q, events);
        assert_eq!(draft.expect("a draft").model, "lc580");
        assert_eq!(chosen, ["quick.load.lc580.toml"]);
    }

    /// The Quickstart's Configuration list, opened for every model beside
    /// all the files in `configs/`, a user's own and test profiles, offers
    /// the app's own configurations of that model and nothing else. The
    /// Configurations page has the files.
    #[test]
    fn the_quickstart_offers_only_the_apps_own_configurations() {
        let mut files: Vec<_> = crate::config::list_profiles()
            .iter()
            .map(|(path, p)| crate::panel::PresetRow::of(path, p))
            .collect();
        for m in crate::config::MODELS {
            for name in ["My own Mac", "TEST: Quake II", "Matrix 05: a test"] {
                files.push(crate::panel::PresetRow {
                    name: name.into(),
                    file: format!("{}-own.toml", m.id),
                    path: format!("configs/{}-own.toml", m.id).into(),
                    description: String::new(),
                    model: m.id.into(),
                });
            }
        }
        CHOOSER.with(|c| *c.borrow_mut() = files);
        let own = crate::config::builtin_profiles();
        let mut offered = 0;
        for m in crate::config::MODELS {
            let profile = crate::defaults::default_profile(m.id, &Default::default()).unwrap();
            let shot = |events| {
                page_shot_draft(
                    &profile,
                    crate::panel::Panel::select_quickstart_tab,
                    None,
                    events,
                    "quick.ppm",
                    (660, 760),
                );
            };
            shot(Vec::new());
            let combo = widget_at("quick.config");
            shot(click_at(combo.0, combo.1));
            let listed = configurations_listed();
            let want: Vec<usize> = (0..own.len()).filter(|&i| own[i].1.model == m.id).collect();
            assert!(!want.is_empty(), "{} has none", m.id);
            assert_eq!(listed, want, "{}", m.id);
            offered += listed.len();
        }
        assert_eq!(offered, own.len(), "each is offered, under its model");
        for (file, p) in own {
            assert!(
                !p.name.starts_with("TEST") && !p.name.starts_with("Matrix"),
                "{file}: {}",
                p.name
            );
            assert!(p.host_folders.is_empty() && p.scsi_cd.is_empty(), "{file}");
        }
        CHOOSER.with(|c| c.borrow_mut().clear());
    }

    /// The Display page offers "2D acceleration on the video card" only on
    /// the Quadras' board, the one machine family that uses it.
    #[test]
    fn the_2d_acceleration_box_is_offered_on_the_quadras_only() {
        let select = crate::panel::Panel::select_display_tab;
        for (model, shown) in [
            ("quadra700", true),
            ("quadra800", true),
            ("quadra950", true),
            ("iici", false),
            ("classic", false),
            ("g3beige", false),
            ("g4sawtooth", false),
            ("pm8500", false),
        ] {
            let profile = crate::defaults::default_profile(model, &Default::default()).unwrap();
            page_shot_draft(&profile, select, None, Vec::new(), "accel.ppm", (900, 1400));
            let rects = LAST_RECTS.with(|r| r.borrow().clone());
            assert_eq!(rects.contains_key("display.accel"), shown, "{model}");
        }
    }

    /// A configuration's name that is long but fits the page, such as the
    /// 8500's preset, is shown whole in the Quickstart's box and its list,
    /// not cut with "...".
    #[test]
    fn a_long_configuration_name_is_shown_whole() {
        let name = "Power Macintosh 8500/120 (120 MHz, 64 MB, 13-inch display)";
        LOADED.with(|l| {
            *l.borrow_mut() = Some(crate::config::builtin_path("pmac-8500-120.toml"));
        });
        let mut profile = crate::defaults::default_profile("pm8500", &Default::default()).unwrap();
        profile.name = name.into();
        let select = crate::panel::Panel::select_quickstart_tab;
        let shot =
            |events| page_shot_draft(&profile, select, None, events, "quick-long.ppm", (760, 760));
        shot(Vec::new());
        let combo = widget_at("quick.config");
        shot(click_at(combo.0, combo.1));
        let rects = LAST_RECTS.with(|r| r.borrow().clone());
        let boxed = rects["quick.config"][0];
        // The default (the short name), then the preset.
        let listed = configurations_listed();
        let entry = |n: usize| rects[&format!("quick.config.{}", listed[n])][0];
        let item = entry(1);
        // The whole name at the button font's size is about 380 points:
        // the box and the entry are wider than the other lists' 300, and
        // the short entry is as wide as the long one.
        assert!(boxed.width() > 340.0, "the box at {boxed:?}");
        assert!(item.width() > 340.0, "the entry at {item:?}");
        assert!(item.max.x <= 760.0, "the entry at {item:?}");
        let short = entry(0);
        assert!(
            (short.width() - item.width()).abs() < 1.0,
            "{short:?} {item:?}"
        );
        LOADED.with(|l| *l.borrow_mut() = None);
    }

    /// A configuration or preset loaded into the window shows its own
    /// family in the CPU list and its family's models in the Model list.
    #[test]
    fn a_loaded_preset_shows_its_cpu_family_and_its_models() {
        let select = crate::panel::Panel::select_quickstart_tab;
        for preset in crate::presets::PRESETS {
            let profile = preset.profile();
            let group = crate::config::model_cpu_group(&profile.model);
            page_shot_of(
                &profile,
                select,
                None,
                Vec::new(),
                "quick-preset.ppm",
                (660, 760),
            );
            widget_at(&format!("quick.cpu.shows.{group}"));
            model_entry(&profile, &profile.model);
            let listed = listed_models();
            assert!(listed.contains(&profile.model), "{}", preset.id);
            for id in &listed {
                assert_eq!(
                    crate::config::model_cpu_group(id),
                    group,
                    "{}: {id}",
                    preset.id
                );
            }
        }
    }

    /// Choosing a model in Quickstart takes its whole default hardware
    /// (RAM, screen, FPU, ROM) and keeps the name and the drives.
    #[test]
    fn choosing_a_model_takes_its_defaults_and_keeps_the_name_and_drives() {
        let select = crate::panel::Panel::select_quickstart_tab;
        let profile = own_se();
        for id in [
            "iici",
            "g4sawtooth",
            "mac512k",
            "macplus",
            "centris610",
            "lciii",
        ] {
            let profile = in_family_of(&profile, id);
            let (combo, entry) = model_entry(&profile, id);
            let mut events = click_at(combo.0, combo.1);
            events.extend(click_at(entry.0, entry.1));
            let (_, _, draft) = page_shot_draft(
                &profile,
                select,
                None,
                events,
                "quick-model3.ppm",
                (660, 760),
            );
            let d = draft.expect("a draft");
            let want = crate::defaults::default_profile(id, &Default::default()).unwrap();
            assert_eq!(d.model, id);
            assert_eq!(
                (d.ram_kb, d.video.clone(), d.fpu),
                (want.ram_kb, want.video.clone(), want.fpu),
                "{id}"
            );
            assert_eq!(
                (d.network.clone(), d.g4_preset.clone(), d.rom.clone()),
                (want.network, want.g4_preset, want.rom),
                "{id}"
            );
            assert_eq!(d.name, "Lab bench");
            assert_eq!(d.floppy1.as_deref(), Some("disks/Mine.dsk"));
            assert_eq!(d.scsi_hd.as_deref(), Some("disks/Mine.hda"));
        }
    }

    /// Models that are not emulated are in the list but cannot be chosen,
    /// and hovering one tells why. None is at present: the 7100 and 8100,
    /// the last, are chosen under PowerPC like the others, with their
    /// defaults, and the list has no note about greyed-out models.
    #[test]
    fn the_7100_and_8100_are_chosen_under_powerpc() {
        assert!(crate::config::MODELS.iter().all(|m| m.available));
        let select = crate::panel::Panel::select_quickstart_tab;
        let profile = own_se();
        for id in ["pm6100", "pm7100", "pm8100"] {
            assert_eq!(crate::config::model_cpu_group(id), "PowerPC");
            assert!(crate::config::not_emulated_why(id).is_none());
            let profile = in_family_of(&profile, id);
            let (combo, entry) = model_entry(&profile, id);
            let rects = LAST_RECTS.with(|r| r.borrow().clone());
            assert!(!rects.keys().any(|k| k.starts_with("quick.model.why.")));
            let mut events = click_at(combo.0, combo.1);
            events.extend(click_at(entry.0, entry.1));
            let (_, _, draft) =
                page_shot_draft(&profile, select, None, events, "quick-pdm.ppm", (660, 760));
            let d = draft.expect("a draft");
            assert_eq!(d.model, id);
            assert_eq!(
                (d.ram_kb, d.video.width, d.video.height),
                (40960, 640, 480),
                "{id}"
            );
            assert!(crate::validate::config_blockers(&d).is_empty(), "{id}");
        }
    }

    /// Reset to Model Defaults puts back the model's hardware, keeps the
    /// name and the drives, and gives the default disk only when there
    /// was none.
    #[test]
    fn reset_to_model_defaults_keeps_the_name_and_drives() {
        let select = crate::panel::Panel::select_quickstart_tab;
        let iici = Profile {
            model: "iici".into(),
            name: "Lab IIci".into(),
            ram_kb: 32768,
            fpu: false,
            scsi_hd: Some("disks/Mine.hda".into()),
            floppy2: Some("disks/Two.dsk".into()),
            ..Profile::default()
        };
        page_shot_of(
            &iici,
            select,
            None,
            Vec::new(),
            "quick-reset.ppm",
            (660, 760),
        );
        let (x, y) = widget_at("quick.reset");
        let (_, _, d) = page_shot_draft(
            &iici,
            select,
            None,
            click_at(x, y),
            "quick-reset2.ppm",
            (660, 760),
        );
        let d = d.unwrap();
        assert_eq!((d.model.as_str(), d.ram_kb, d.fpu), ("iici", 8192, true));
        assert_eq!(
            (d.video.width, d.video.height, d.video.depth),
            (640, 480, 8)
        );
        assert_eq!(d.name, "Lab IIci");
        assert_eq!(
            (d.scsi_hd.as_deref(), d.floppy2.as_deref()),
            (Some("disks/Mine.hda"), Some("disks/Two.dsk"))
        );
        // No drive at all: none is added.
        let bare = Profile {
            scsi_hd: None,
            floppy2: None,
            ..iici
        };
        let (_, _, d) = page_shot_draft(
            &bare,
            select,
            None,
            click_at(x, y),
            "quick-reset3.ppm",
            (660, 760),
        );
        assert!(d.unwrap().scsi_disks().is_empty());
    }

    /// The pages sit in WinUAE's tree (Settings, Hardware, Host), and a
    /// running Mac's footer has OK in place of Start.
    #[test]
    fn the_page_tree_and_the_running_footer() {
        let profile = Profile::default();
        let select = crate::panel::Panel::select_configurations_tab;
        let (_, chosen) = page_shot_of(&profile, select, None, Vec::new(), "tree.ppm", (660, 760));
        assert!(chosen.is_empty(), "{chosen:?}");
        let mut last_y = 0.0;
        for page in [
            "Quickstart",
            "Configurations",
            "CPU, ROM & RAM",
            "Drives",
            "Expansion Slots",
            "Display",
            "Sound, Network & Input",
            "Capture & States",
            "Advanced",
        ] {
            let (_, y) = widget_at(&format!("tab.{page}"));
            assert!(y > last_y, "{page} is out of order");
            last_y = y;
        }
        let (x, y) = widget_at("panel.ok");
        let (_, chosen) = page_shot_of(
            &profile,
            select,
            None,
            click_at(x, y),
            "tree.ppm",
            (660, 760),
        );
        assert_eq!(chosen, ["panel.ok"]);
    }

    /// Where the last page shot drew the widget named `key` (a command
    /// id, or a field's name): its centre, checked to be in the part of
    /// the page that shows (a widget scrolled out of sight, or under the
    /// footer, cannot be clicked).
    fn widget_at(key: &str) -> (f32, f32) {
        let r = LAST_RECTS.with(|r| r.borrow().get(key).copied());
        let [r, clip] = r.unwrap_or_else(|| panic!("no widget {key:?} on the page"));
        // (A pixel of slack: egui's rectangles round differently.)
        assert!(
            clip.expand(1.0).contains_rect(r),
            "{key} at {r:?} is not in the part of the page that shows ({clip:?})"
        );
        let c = r.center();
        (c.x, c.y)
    }

    /// [`page_shot_of`], with the panel's draft profile afterwards.
    fn page_shot_draft(
        profile: &Profile,
        select: fn(&mut crate::panel::Panel),
        recording: Option<String>,
        events: Vec<egui::Event>,
        name: &str,
        size: (u32, u32),
    ) -> (Vec<u32>, Vec<String>, Option<Profile>) {
        page_shot_running(profile, select, recording, events, name, size, &[])
    }

    /// [`page_shot_draft`] with the running machine's Voodoo2 cards.
    fn page_shot_running(
        profile: &Profile,
        select: fn(&mut crate::panel::Panel),
        recording: Option<String>,
        events: Vec<egui::Event>,
        name: &str,
        (w, h): (u32, u32),
        raster: &[crate::panel::RasterStatus],
    ) -> (Vec<u32>, Vec<String>, Option<Profile>) {
        let profile = profile.clone();
        let ctx = egui::Context::default();
        let mut textures = HashMap::new();
        let model = MenuModel {
            quit_prompt: false,
            recording,
            record_note: "ffmpeg not found: built-in H.264 encoder, no sound",
            packing: None,
        };
        // On the start-up chooser when saved profiles were set for the shot.
        let presets: Vec<crate::panel::PresetRow> = CHOOSER.with(|c| c.borrow().clone());
        let idle = !presets.is_empty();
        let loaded = LOADED.with(|l| l.borrow().clone());
        let running = RUNNING.with(|r| r.borrow().clone());
        let running = running.as_ref().unwrap_or(&profile);
        let mut panel = crate::panel::Panel::default();
        panel.toggle(&profile);
        select(&mut panel);
        let rom_check = crate::config::rom_status(&profile);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut chosen = Vec::new();
        let frames = events.into_iter().map(|e| vec![e]);
        for (k, events) in std::iter::repeat_n(Vec::new(), 4)
            .chain(frames)
            .chain(std::iter::repeat_n(Vec::new(), 2))
            .enumerate()
        {
            buf.fill(0x0030_3030);
            let raw = egui::RawInput {
                time: Some(k as f64 * 0.1),
                // Animations (a tooltip's fade-in) step with the clock.
                predicted_dt: 0.1,
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                ..Default::default()
            };
            let mut pctx = crate::panel::PanelCtx {
                profile: running,
                presets: &presets,
                loaded: loaded.as_deref(),
                rom_rows: &[],
                rom_check: &rom_check,
                idle,
                effective: &profile,
                unsaved: false,
                raster,
                radeon_3d: None,
                loading: None,
                cold: COLD.with(std::cell::Cell::get),
                view: None,
            };
            render(&ctx, raw, &mut textures, &mut buf, (w, h), |ui| {
                crate::panel::overlays(ui.ctx(), &model, &mut chosen);
                panel.show(ui, &model, &mut pctx, &mut chosen);
            });
        }
        LAST_RECTS.with(|r| *r.borrow_mut() = crate::panel::widget_rects(&ctx));
        if let Some(dir) = std::env::var_os("UI_SHOT") {
            let mut ppm = format!(
                "P6
{w} {h}
255
"
            )
            .into_bytes();
            for p in &buf {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(std::path::Path::new(&dir).join(name), ppm).unwrap();
        }
        (buf, chosen, panel.draft.clone())
    }

    /// A press and release of the left button at `(x, y)`.
    fn click_at(x: f32, y: f32) -> Vec<egui::Event> {
        let pos = egui::pos2(x, y);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), button(true), button(false)]
    }

    /// There are no menus: the Capture & States page has the screenshot,
    /// the recording and the save states as buttons, and a click on one
    /// gives its command.
    #[test]
    fn the_capture_page_gives_its_commands() {
        let select = crate::panel::Panel::select_capture_tab;
        let (_, chosen) = page_shot(select, None, Vec::new(), "capture.ppm");
        assert!(chosen.is_empty(), "{chosen:?}");
        let shot = widget_at("capture.screenshot");
        let record = widget_at("capture.record");
        let (_, chosen) = page_shot(select, None, click_at(shot.0, shot.1), "capture2.ppm");
        assert_eq!(chosen, ["capture.screenshot"]);
        let (_, chosen) = page_shot(select, None, click_at(record.0, record.1), "capture3.ppm");
        assert_eq!(chosen, ["capture.record"]);
        // While recording the same place stops it, and the time shows.
        let rec = Some("REC 00:12 (built-in encoder, no sound)".to_string());
        let (_, chosen) = page_shot(select, rec, click_at(record.0, record.1), "capture4.ppm");
        assert_eq!(chosen, ["capture.record"]);
    }

    /// The Drives page holds what the drive menus did: a floppy's Create
    /// button opens its list, and choosing there gives the command.
    #[test]
    fn the_drives_page_creates_floppies_and_disks() {
        // A Classic: the G4 has no floppy drive (and no Floppy Drives box).
        let profile = Profile {
            model: "classic".into(),
            ..Profile::default()
        };
        let media = crate::panel::Panel::select_media_tab;
        let size = (660, 760);
        let shot = |select, events, name| page_shot_of(&profile, select, None, events, name, size);
        let (_, chosen) = shot(media, Vec::new(), "media.ppm");
        assert!(chosen.is_empty(), "{chosen:?}");
        // Floppy 1's Create list, opened to find its entry, then chosen.
        let create = widget_at("fd.1.create");
        shot(media, click_at(create.0, create.1), "media2.ppm");
        let item = widget_at("fd.1.blank.800");
        let mut events = click_at(create.0, create.1);
        events.extend(click_at(item.0, item.1));
        let (_, chosen) = shot(media, events, "media3.ppm");
        assert_eq!(chosen, ["fd.1.blank.800"]);
        // A hard disk's Mount at SCSI 2 is on the Drives page; no floppy
        // rows there any more.
        let drives = crate::panel::Panel::select_drives_tab;
        shot(drives, Vec::new(), "drives.ppm");
        assert!(LAST_RECTS.with(|r| !r.borrow().contains_key("fd.1.create")));
        let mount = widget_at("hd.2.mount");
        let (_, chosen) = shot(drives, click_at(mount.0, mount.1), "drives4.ppm");
        assert_eq!(chosen, ["hd.2.mount"]);
        page_shot(media, None, Vec::new(), "media-g4.ppm");
        assert!(LAST_RECTS.with(|r| !r.borrow().contains_key("fd.1.create")));
    }

    /// The Beige G3's Drives page: the two ATA rows, then SCSI 2 to 6 of
    /// its built-in bus, each with Mount and Eject that give that ID's
    /// command; the ID the CD-ROM drive's disc is kept under has no
    /// buttons. The G4 keeps its two ATA rows only.
    #[test]
    fn the_beige_g3s_drives_page_has_ata_and_scsi_rows() {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g3beige").expect("the Beige G3 is a model"),
        );
        profile.scsi_hd = Some("disks/ata.hda".into());
        profile
            .scsi_cd
            .insert("3".into(), "disks/install.iso".into());
        let drives = crate::panel::Panel::select_drives_tab;
        // As wide as the window itself (`props::SIZE`).
        let size = (860, 900);
        let shot = |events, name| page_shot_of(&profile, drives, None, events, name, size);
        let (_, chosen) = shot(Vec::new(), "g3-drives.ppm");
        assert!(chosen.is_empty(), "{chosen:?}");
        let has = |key: &str| LAST_RECTS.with(|r| r.borrow().contains_key(key));
        for id in [0, 1, 2, 4, 5, 6] {
            assert!(has(&format!("hd.{id}.mount")), "Mount at {id}");
            assert!(has(&format!("hd.{id}.eject")), "Eject at {id}");
        }
        assert!(!has("hd.3.mount") && !has("hd.3.eject"), "the CD's ID");
        for key in ["hd.2.mount", "hd.6.mount", "hd.5.eject", "hd.0.eject"] {
            let at = widget_at(key);
            let (_, chosen) = shot(click_at(at.0, at.1), "g3-drives2.ppm");
            assert_eq!(chosen, [key]);
        }
        // The G4 (the default profile): ATA rows only.
        page_shot(drives, None, Vec::new(), "g4-drives.ppm");
        let has = |key: &str| LAST_RECTS.with(|r| r.borrow().contains_key(key));
        assert!(has("hd.0.mount") && has("hd.1.mount") && !has("hd.2.mount"));
    }

    /// The Removable Media page: each floppy drive's Insert and Eject and
    /// the CD-ROM drive's Mount are commands the app carries out at once
    /// (no Apply); the disk in a drive is shown, not edited.
    #[test]
    fn removable_media_buttons_act_at_once() {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("iici").expect("the IIci is a model"),
        );
        profile.floppy1 = Some("disks/games/Game.dsk".into());
        let media = crate::panel::Panel::select_media_tab;
        let size = (700, 700);
        page_shot_of(&profile, media, None, Vec::new(), "media-iici.ppm", size);
        for (key, want) in [
            ("fd.1.eject", "fd.1.eject"),
            ("fd.2.insert", "fd.2.insert"),
            ("cd.3.mount", "cd.3.mount"),
        ] {
            let at = widget_at(key);
            let (_, chosen, draft) = page_shot_draft(
                &profile,
                media,
                None,
                click_at(at.0, at.1),
                "media-iici2.ppm",
                size,
            );
            assert_eq!(chosen, [want]);
            assert_eq!(
                draft.as_ref(),
                Some(&profile),
                "the draft is not where it happens"
            );
        }
        // No cold-reboot note when nothing waits for one.
        assert!(LAST_RECTS.with(|r| !r.borrow().contains_key("cold.note")));
    }

    /// Settings that need a cold reboot: the pages with them are marked *,
    /// the footer says so in amber with a Cold Reboot button, and only the
    /// button restarts the Mac (it gives `machine.cold`).
    #[test]
    fn cold_reboot_changes_are_marked_and_wait_for_the_button() {
        let profile = crate::config::model_profile(
            crate::config::model_info("iici").expect("the IIci is a model"),
        );
        COLD.with(|c| {
            c.set(crate::builder::ColdSections {
                cpu: true,
                drives: true,
                ..Default::default()
            })
        });
        let drives = crate::panel::Panel::select_drives_tab;
        let size = (900, 700);
        let (buf, chosen) = page_shot_of(&profile, drives, None, Vec::new(), "cold.ppm", size);
        assert!(chosen.is_empty(), "nothing happens by itself: {chosen:?}");
        let note = widget_at("cold.note");
        let button = widget_at("machine.cold");
        assert!(button.0 > note.0, "the button is beside the note");
        let amber = buf.iter().filter(|&&p| p & 0xFF_FFFF == 0xE6_BE3C).count();
        assert!(amber > 60, "the note and the marks are amber ({amber})");
        let (_, chosen) = page_shot_of(
            &profile,
            drives,
            None,
            click_at(button.0, button.1),
            "cold2.ppm",
            size,
        );
        assert_eq!(chosen, ["machine.cold"]);
        // Another model than the one running: the note names both, and fits
        // a window of the usual size.
        let of = |m: &str| crate::config::model_profile(crate::config::model_info(m).unwrap());
        let (old, plus) = (of("mac512k"), of("macplus"));
        let [differs, needed] = crate::panel::cold_note(&old, &plus);
        assert!(differs.contains("Macintosh 512K"), "{differs}");
        assert!(needed.contains("cold reboot is required") && needed.contains("Macintosh Plus"));
        RUNNING.with(|r| *r.borrow_mut() = Some(old));
        page_shot_of(&plus, drives, None, Vec::new(), "cold4.ppm", (700, 700));
        RUNNING.with(|r| *r.borrow_mut() = None);
        assert!(widget_at("cold.differs").1 < widget_at("cold.note").1);
        assert!(widget_at("machine.cold").0 < 660.0);
        // Without anything waiting there is no note.
        COLD.with(|c| c.set(crate::builder::ColdSections::default()));
        page_shot_of(&profile, drives, None, Vec::new(), "cold3.ppm", size);
        assert!(LAST_RECTS.with(|r| !r.borrow().contains_key("cold.note")));
        assert!(LAST_RECTS.with(|r| !r.borrow().contains_key("machine.cold")));
    }

    /// The Expansion Slots page with a SCSI card in each G4 slot: a ROM for
    /// another card (red, "Cannot start"), a cut one (amber), one that
    /// fits; the SCSI disk rows with a disk at ID 0, the size field and
    /// Create..., whose command carries the size. The clicks go where the
    /// page drew the field and the button ([`widget_at`]): the red line
    /// holds the temp folder's path, which wraps differently on each
    /// system (Linux's `/tmp` is shorter than Windows' folder) and moves
    /// the rows below it.
    #[test]
    fn the_expansion_slots_page_shows_rom_states_and_creates_card_disks() {
        let dir =
            std::env::temp_dir().join(format!("slots-page-{:05}", std::process::id() % 100_000));
        std::fs::create_dir_all(&dir).unwrap();
        let rom = |name: &str, vendor, device, class, cut: bool| {
            let mut bytes =
                mac_core::pci_rom::build_open_firmware(vendor, device, class, &[0; 64], 0x1000);
            if cut {
                bytes.truncate(0x800);
            }
            let path = dir.join(name);
            std::fs::write(&path, &bytes).unwrap();
            path.to_string_lossy().into_owned()
        };
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        for slot in ["2", "3", "4"] {
            profile.slots.pci.insert(slot.into(), "scsi-53c875".into());
        }
        // The ROM that fits in slot 2 (whose rows the test clicks), the
        // other card's in slot 4: its "Cannot start" line holds the
        // folder's full path, so it wraps by the path's length.
        let p = &mut profile.slots.pci_rom;
        p.insert(
            "2".into(),
            rom("fits.rom", 0x1000, 0x000F, 0x01_0000, false),
        );
        p.insert("3".into(), rom("cut.rom", 0x1000, 0x000F, 0x01_0000, true));
        p.insert(
            "4".into(),
            rom("other.rom", 0x1002, 0x5245, 0x03_0000, false),
        );
        profile
            .slots
            .pci_scsi
            .entry("2".into())
            .or_default()
            .insert("0".into(), "disks/SCSI_Card_2GB_ID0.hda".into());
        let select = crate::panel::Panel::select_slots_tab;
        let size = (900, 760);
        let has = |buf: &[u32], rgb: u32| buf.iter().filter(|&&p| p & 0xFF_FFFF == rgb).count();
        let (buf, chosen) = page_shot_of(&profile, select, None, Vec::new(), "slots.ppm", size);
        assert!(chosen.is_empty(), "{chosen:?}");
        // In red on the page, or in the problem list under it when slot 4
        // is below what the page shows.
        assert!(
            has(&buf, 0xE0_5040) + has(&buf, 0xE6_5A50) > 20,
            "the other card's ROM in red"
        );
        let create = widget_at("pci.2.create.0.2048");
        let size_field = widget_at("pci.2.disk-size");
        // The cut ROM in slot 2 instead: amber (the page scrolls below).
        let mut cut = profile.clone();
        let roms = &mut cut.slots.pci_rom;
        let cut_rom = roms["3"].clone();
        roms.insert("2".into(), cut_rom);
        let (buf, _) = page_shot_of(&cut, select, None, Vec::new(), "slots-cut.ppm", size);
        assert!(has(&buf, 0xD0_9020) > 20, "the cut ROM's line in amber");
        let (_, chosen) = page_shot_of(
            &profile,
            select,
            None,
            click_at(create.0, create.1),
            "slots2.ppm",
            size,
        );
        assert_eq!(chosen, ["pci.2.create.0.2048"]);
        // A size typed into the field goes with the command.
        let mut events = click_at(size_field.0, size_field.1);
        events.push(egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        events.push(egui::Event::Text("8192".into()));
        events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        events.extend(click_at(create.0, create.1));
        let (_, chosen) = page_shot_of(&profile, select, None, events, "slots3.ppm", size);
        assert_eq!(chosen, ["pci.2.create.0.8192"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Display page's Sharp check box: a click turns it on (the
    /// command `view.sharp.on`, and the draft's `sharp`), another off.
    #[test]
    fn sharp_scaling_is_toggled_on_the_display_page() {
        let profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        assert!(!profile.sharp, "off by default");
        let select = crate::panel::Panel::select_display_tab;
        let size = (900, 760);
        page_shot_draft(&profile, select, None, Vec::new(), "display.ppm", size);
        let at = widget_at("view.sharp");
        let (_, chosen, draft) = page_shot_draft(
            &profile,
            select,
            None,
            click_at(at.0, at.1),
            "display2.ppm",
            size,
        );
        assert_eq!(chosen, ["view.sharp.on"]);
        assert!(draft.unwrap().sharp);
        let mut on = profile.clone();
        on.sharp = true;
        let (_, chosen, draft) = page_shot_draft(
            &on,
            select,
            None,
            click_at(at.0, at.1),
            "display3.ppm",
            size,
        );
        assert_eq!(chosen, ["view.sharp.off"]);
        assert!(!draft.unwrap().sharp);
    }

    /// The Display page's scale buttons name the four ways a picture is
    /// placed, and the new ones give their commands; the Nearest check box
    /// gives its own and sets the draft.
    #[test]
    fn the_display_page_offers_every_scale_and_nearest() {
        let profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        assert_eq!(profile.scale, "fit", "the default keeps the window's size");
        assert!(!profile.nearest && !profile.pointer_follows_scale);
        let select = crate::panel::Panel::select_display_tab;
        let size = (900, 760);
        page_shot_draft(&profile, select, None, Vec::new(), "scale.ppm", size);
        let at = widget_at("view.nearest");
        let (_, chosen, draft) = page_shot_draft(
            &profile,
            select,
            None,
            click_at(at.0, at.1),
            "scale2.ppm",
            size,
        );
        assert_eq!(chosen, ["view.nearest.on"]);
        assert!(draft.unwrap().nearest);
        for (name, label) in [
            ("fit", "Fit (Keep Aspect Ratio)"),
            ("integer", "Integer Scale"),
            ("stretch", "Stretch to Fill"),
            ("1x", "1:1 Native (Resize Window)"),
            ("2x", "2x (Resize Window)"),
        ] {
            let at = widget_at(&format!("scale.{name}"));
            let (_, chosen, _) = page_shot_draft(
                &profile,
                select,
                None,
                click_at(at.0, at.1),
                "scale3.ppm",
                size,
            );
            assert_eq!(chosen, [format!("scale.{name}")], "{label}");
        }
    }

    /// The Anubus Virtual Display on the Expansion Slots page: no ROM to
    /// choose (it is built in), its start-up size instead, in red when the
    /// profile's text is not a size.
    #[test]
    fn each_power_mac_has_its_own_built_in_display_setting() {
        let select = crate::panel::Panel::select_slots_tab;
        let size = (900, 760);
        let has = |key: &str| LAST_RECTS.with(|r| r.borrow().contains_key(key));
        let mut g3 =
            crate::config::model_profile(crate::config::model_info("g3beige").expect("the G3"));
        page_shot_draft(&g3, select, None, Vec::new(), "g3-slots.ppm", size);
        assert!(has("onboard.video") && !has("agp.video"), "the G3's page");
        // Off with no display card: said in red on the page; with the
        // Anubus display in a slot it is not.
        let red = |buf: &[u32]| buf.iter().filter(|&&p| p & 0xFF_FFFF == 0xE0_5040).count();
        g3.slots.onboard_video = Some(false);
        let (buf, ..) = page_shot_draft(&g3, select, None, Vec::new(), "g3-slots-off.ppm", size);
        assert!(red(&buf) > 0, "no screen: said in red");
        g3.slots.pci.insert("B1".into(), "anubus-gfx".into());
        let (buf, _, draft) =
            page_shot_draft(&g3, select, None, Vec::new(), "g3-slots-anubus.ppm", size);
        assert_eq!(red(&buf), 0);
        assert_eq!(draft.unwrap().slots.onboard_video, Some(false));
        assert!(has("onboard.video") && has("anubus3d.B1"));
        let g4 = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        page_shot_draft(&g4, select, None, Vec::new(), "g4-slots.ppm", size);
        assert!(has("agp.video") && !has("onboard.video"), "the G4's page");
        // The NuBus Macs: the on-board video beside the Anubus display.
        let mut quadra = crate::config::model_profile(
            crate::config::model_info("quadra700").expect("the Quadra 700 is a model"),
        );
        let (buf, _, draft) =
            page_shot_draft(&quadra, select, None, Vec::new(), "quadra-slots.ppm", size);
        assert!(
            has("onboard.video") && !has("agp.video"),
            "the Quadra's page"
        );
        assert_eq!((red(&buf), draft.unwrap().slots.onboard_video), (0, None));
        quadra.slots.onboard_video = Some(false);
        let (buf, ..) = page_shot_draft(
            &quadra,
            select,
            None,
            Vec::new(),
            "quadra-slots-off.ppm",
            size,
        );
        assert!(red(&buf) > 0, "no screen: said in red");
        quadra.slots.nubus.insert("D".into(), "anubus-gfx".into());
        let (buf, ..) = page_shot_draft(
            &quadra,
            select,
            None,
            Vec::new(),
            "quadra-slots-anubus.ppm",
            size,
        );
        assert_eq!(red(&buf), 0, "the card is the screen");
        let se = crate::config::model_profile(
            crate::config::model_info("se").expect("the SE is a model"),
        );
        page_shot_draft(&se, select, None, Vec::new(), "se-slots.ppm", size);
        assert!(
            !has("onboard.video"),
            "a Mac without slots has no such setting"
        );
    }

    #[test]
    fn the_anubus_display_has_a_start_up_size_and_no_rom_to_choose() {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        profile.slots.pci.insert("2".into(), "anubus-gfx".into());
        profile.slots.anubus_size = "1920x1080".into();
        let select = crate::panel::Panel::select_slots_tab;
        let size = (900, 760);
        let red = |buf: &[u32]| buf.iter().filter(|&&p| p & 0xFF_FFFF == 0xE0_5040).count();
        let (buf, chosen, draft) =
            page_shot_draft(&profile, select, None, Vec::new(), "anubus-slot.ppm", size);
        assert!(chosen.is_empty(), "{chosen:?}");
        assert_eq!(draft.unwrap().slots.anubus_size, "1920x1080");
        assert_eq!(red(&buf), 0, "a size the card takes");
        // Its built-in 3D: the tick box and, while it is on, the
        // rasteriser's choice; neither the choice nor the engine beside
        // a 3dfx card.
        let has = |key: &str| LAST_RECTS.with(|r| r.borrow().contains_key(key));
        assert!(has("anubus3d.2"), "the built-in 3D tick box");
        assert!(has("raster.2.Cpu"), "its rasteriser");
        assert!(has("anubus3d.texture.2"), "its texture memory");
        let mut beside = profile.clone();
        beside.slots.pci.insert("4".into(), "voodoo5".into());
        page_shot_draft(
            &beside,
            select,
            None,
            Vec::new(),
            "anubus-slot-3dfx.ppm",
            size,
        );
        assert!(has("anubus3d.2") && !has("raster.2.Cpu"));
        assert!(!has("anubus3d.texture.2"));
        let mut off = profile.clone();
        off.slots.anubus_3d = false;
        page_shot_draft(&off, select, None, Vec::new(), "anubus-slot-no3d.ppm", size);
        assert!(has("anubus3d.2") && !has("raster.2.Cpu"));
        page_shot_draft(&profile, select, None, Vec::new(), "anubus-slot.ppm", size);
        assert!(
            LAST_RECTS.with(|r| !r.borrow().contains_key("pci.2.rom")),
            "no Choose ROM button for a card that makes its own"
        );
        profile.slots.anubus_size = "1921x1080".into();
        let (buf, _, _) = page_shot_draft(
            &profile,
            select,
            None,
            Vec::new(),
            "anubus-slot-bad.ppm",
            size,
        );
        assert!(red(&buf) > 20, "the size's fault in red");
        // Another card in the slot has the button.
        profile.slots.pci.insert("2".into(), "usb".into());
        page_shot_draft(
            &profile,
            select,
            None,
            Vec::new(),
            "anubus-slot-usb.ppm",
            size,
        );
        assert!(LAST_RECTS.with(|r| r.borrow().contains_key("pci.2.rom")));
    }

    /// A Voodoo2 on the Expansion Slots page: its rasteriser is chosen
    /// there (a click on GPU compute sets `voodoo2_raster`), and what draws
    /// the running card shows, in amber with the reason when the GPU could
    /// not be had.
    #[test]
    fn the_voodoo2_rasteriser_is_chosen_and_reported_on_the_slots_page() {
        use crate::panel::RasterStatus;
        use mac_devices::voodoo2::raster::RasterBackend;
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        profile.slots.pci.insert("2".into(), "voodoo2".into());
        let select = crate::panel::Panel::select_slots_tab;
        let size = (900, 760);
        let amber = |buf: &[u32]| buf.iter().filter(|&&p| p & 0xFF_FFFF == 0xD0_9020).count();
        // `VOODOO2_RASTER` in the environment adds an amber line of its own.
        let env = RasterBackend::from_env().is_some();
        let fell_back = [RasterStatus {
            slot: "2".into(),
            backend: RasterBackend::Cpu,
            description: "cpu".into(),
            note: Some("no GPU adapter".into()),
        }];
        let (buf, chosen, draft) = page_shot_running(
            &profile,
            select,
            None,
            Vec::new(),
            "voodoo2-fell-back.ppm",
            size,
            &fell_back,
        );
        assert!(chosen.is_empty(), "{chosen:?}");
        assert_eq!(draft.unwrap().slots.voodoo2_raster, "");
        assert!(amber(&buf) > 20, "the fallback's reason in amber");
        // On the GPU as asked: nothing in amber.
        let mut on_gpu = profile.clone();
        on_gpu.slots.voodoo2_raster = "compute".into();
        let drawing = [RasterStatus {
            slot: "2".into(),
            backend: RasterBackend::GpuCompute,
            description: "gpu-compute on Test GPU (Vulkan)".into(),
            note: None,
        }];
        let (buf, _, _) = page_shot_running(
            &on_gpu,
            select,
            None,
            Vec::new(),
            "voodoo2-gpu.ppm",
            size,
            &drawing,
        );
        if !env {
            assert_eq!(amber(&buf), 0, "nothing in amber while the GPU draws");
        }
        // A click on GPU compute, then on CPU: the profile's setting.
        let radio_compute = widget_at("raster.2.GpuCompute");
        let radio_cpu = widget_at("raster.2.Cpu");
        for (at, want) in [(radio_compute, "compute"), (radio_cpu, "")] {
            let (_, chosen, draft) = page_shot_running(
                &on_gpu,
                select,
                None,
                click_at(at.0, at.1),
                "voodoo2-click.ppm",
                size,
                &drawing,
            );
            assert!(chosen.is_empty(), "{chosen:?}");
            assert_eq!(draft.unwrap().slots.voodoo2_raster, want);
        }
        let (_, _, draft) = page_shot_running(
            &profile,
            select,
            None,
            click_at(radio_compute.0, radio_compute.1),
            "voodoo2-click2.ppm",
            size,
            &fell_back,
        );
        assert_eq!(draft.unwrap().slots.voodoo2_raster, "compute");
    }

    /// The start-up disk: the Drives page offers the card's disk and says
    /// what goes into the NVRAM; "Start from it" on the card's disk row
    /// makes it the start-up disk.
    #[test]
    fn the_start_up_disk_is_chosen_on_the_drives_and_slots_pages() {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g4sawtooth").expect("the G4 is a model"),
        );
        profile.slots.pci.insert("3".into(), "scsi-53c875".into());
        profile
            .slots
            .pci_scsi
            .entry("3".into())
            .or_default()
            .insert("0".into(), "disks/SCSI_Card_2GB_ID0.hda".into());
        let size = (900, 760);
        let drives = crate::panel::Panel::select_drives_tab;
        let (_, chosen, draft) =
            page_shot_draft(&profile, drives, None, Vec::new(), "boot-drives.ppm", size);
        assert!(chosen.is_empty(), "{chosen:?}");
        assert_eq!(draft.unwrap().boot_device, "");
        // Its list, then the card's disk (the fourth entry).
        let combo = widget_at("boot-device");
        page_shot_draft(
            &profile,
            drives,
            None,
            click_at(combo.0, combo.1),
            "boot-drives-open.ppm",
            size,
        );
        let entry = widget_at("boot-device.3");
        let mut events = click_at(combo.0, combo.1);
        events.extend(click_at(entry.0, entry.1));
        let (_, _, draft) =
            page_shot_draft(&profile, drives, None, events, "boot-drives2.ppm", size);
        assert_eq!(draft.unwrap().boot_device, "pci-scsi:3:0");
        // On the Expansion Slots page, "Start from it" on slot 3's ID 0.
        let mut two = profile.clone();
        two.slots.pci.remove("3");
        two.slots.pci.insert("2".into(), "scsi-53c875".into());
        two.slots.pci_scsi = [("2".to_string(), profile.slots.pci_scsi["3"].clone())].into();
        let slots = crate::panel::Panel::select_slots_tab;
        page_shot_draft(&two, slots, None, Vec::new(), "boot-slots.ppm", size);
        let start = widget_at("pci.2.start-from.0");
        let (_, _, draft) = page_shot_draft(
            &two,
            slots,
            None,
            click_at(start.0, start.1),
            "boot-slots2.ppm",
            size,
        );
        assert_eq!(draft.unwrap().boot_device, "pci-scsi:2:0");
    }

    /// On the Beige G3 the Drives page offers the disks on its SCSI bus
    /// (after Automatic, the hard disk and the CD) and those on a PCI SCSI
    /// card, and the choice reaches the record its ROM reads.
    #[test]
    fn the_beige_g3s_start_up_disk_is_chosen_on_the_drives_page() {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g3beige").expect("the G3 is a model"),
        );
        profile.scsi_hd = Some("disks/ata.hda".into());
        profile.set_scsi_disk(2, Some("disks/two.hda".into()));
        profile.set_scsi_disk(5, Some("disks/five.hda".into()));
        profile.slots.pci.insert("A1".into(), "scsi-53c875".into());
        let disks = [("0".to_string(), "disks/card.hda".to_string())].into();
        profile.slots.pci_scsi.insert("A1".into(), disks);
        let size = (900, 760);
        let drives = crate::panel::Panel::select_drives_tab;
        page_shot_draft(&profile, drives, None, Vec::new(), "g3-boot.ppm", size);
        let combo = widget_at("boot-device");
        for (entry, setting, record) in [
            (1, "hd", [0, 0, 0x20, 0]),
            (3, "scsi:2", [0x10, 1, 0, 0]),
            (4, "scsi:5", [0x28, 1, 0, 0]),
            (5, "pci-scsi:A1:0", [0, 1, 13, 0]),
        ] {
            let open = click_at(combo.0, combo.1);
            page_shot_draft(&profile, drives, None, open.clone(), "g3-boot1.ppm", size);
            let at = widget_at(&format!("boot-device.{entry}"));
            let mut events = open;
            events.extend(click_at(at.0, at.1));
            let (_, _, draft) =
                page_shot_draft(&profile, drives, None, events, "g3-boot2.ppm", size);
            let draft = draft.unwrap();
            assert_eq!(draft.boot_device, setting);
            assert_eq!(crate::config::startup_record(&draft), Some(record));
        }
    }

    /// The Macs that start from SCSI: each ID with a hard disk is offered,
    /// and the CD-ROM drive's while a disc is in it.
    #[test]
    fn the_scsi_macs_start_up_choice_lists_the_disks_and_the_cd() {
        let size = (900, 760);
        let drives = crate::panel::Panel::select_drives_tab;
        for model in ["pm8500", "pm8100", "pm6100", "quadra700", "lc580"] {
            let mut profile =
                crate::config::model_profile(crate::config::model_info(model).expect("a model"));
            profile.scsi_hd = Some("disks/zero.hda".into());
            profile.scsi_cd.clear();
            profile.set_scsi_disk(5, Some("disks/five.hda".into()));
            profile.set_scsi_cd(3, Some("disks/install.iso".into()));
            page_shot_draft(&profile, drives, None, Vec::new(), "scsi-boot.ppm", size);
            let combo = widget_at("startup-scsi-id");
            for (entry, id) in [(1, 0), (2, 3), (3, 5)] {
                let open = click_at(combo.0, combo.1);
                page_shot_draft(&profile, drives, None, open.clone(), "scsi-boot1.ppm", size);
                let at = widget_at(&format!("startup-scsi-id.{entry}"));
                let mut events = open;
                events.extend(click_at(at.0, at.1));
                let (_, _, draft) =
                    page_shot_draft(&profile, drives, None, events, "scsi-boot2.ppm", size);
                assert_eq!(draft.unwrap().startup_scsi_id, Some(id), "{model}");
            }
        }
    }

    /// The rest of that list: with a disk at every SCSI ID the row can
    /// take (3 is the CD-ROM drive's while a disc is in it) each is offered
    /// under its own ID and gives the ROM's record; the CD does too; and a
    /// disk chosen and then ejected stays in the list, so the choice shows,
    /// but writes no record, until Automatic is picked.
    #[test]
    fn every_scsi_id_and_the_cd_can_start_the_beige_g3() {
        let mut profile = crate::config::model_profile(
            crate::config::model_info("g3beige").expect("the G3 is a model"),
        );
        let size = (900, 760);
        let drives = crate::panel::Panel::select_drives_tab;
        // The list's entry `n` clicked: the profile after it.
        let pick = |profile: &Profile, n: usize| {
            page_shot_draft(profile, drives, None, Vec::new(), "g3-ids.ppm", size);
            let combo = widget_at("boot-device");
            let open = click_at(combo.0, combo.1);
            page_shot_draft(profile, drives, None, open.clone(), "g3-ids1.ppm", size);
            let at = widget_at(&format!("boot-device.{n}"));
            let mut events = open;
            events.extend(click_at(at.0, at.1));
            page_shot_draft(profile, drives, None, events, "g3-ids2.ppm", size)
                .2
                .unwrap()
        };
        let record = crate::config::startup_record;
        for id in 2..=6u8 {
            profile.set_scsi_disk(id, Some(format!("disks/{id}.hda")));
        }
        for id in 2..=6u8 {
            let picked = pick(&profile, usize::from(id) + 1);
            assert_eq!(picked.boot_device, format!("scsi:{id}"));
            assert_eq!(record(&picked), Some([id << 3, 1, 0, 0]));
        }
        profile.set_scsi_disk(3, None);
        profile
            .scsi_cd
            .insert("3".into(), "disks/install.iso".into());
        let picked = pick(&profile, 2);
        assert_eq!(picked.boot_device, "cd");
        assert_eq!(record(&picked), Some([1, 0, 0x20, 0]));
        // (Automatic, hard disk, CD, then IDs 2, 4, 5 and 6.)
        let mut picked = pick(&profile, 6);
        assert_eq!(picked.boot_device, "scsi:6");
        picked.set_scsi_disk(6, None);
        assert_eq!(record(&picked), None);
        assert_eq!(pick(&picked, 6).boot_device, "scsi:6");
        assert_eq!(pick(&picked, 0).boot_device, "");
    }

    /// In a small window the panel shrinks to fit: it never extends past the
    /// viewport, so the footer with its buttons stays on screen.
    #[test]
    fn the_panel_fits_a_small_window() {
        let (w, h) = (640u32, 300u32);
        let ctx = egui::Context::default();
        let mut textures = HashMap::new();
        let profile = Profile::default();
        let model = MenuModel {
            quit_prompt: false,
            recording: None,
            record_note: "",
            packing: None,
        };
        let presets: Vec<crate::panel::PresetRow> = Vec::new();
        let mut panel = crate::panel::Panel::default();
        panel.toggle(&profile);
        let rom_check = crate::config::rom_status(&profile);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut chosen = Vec::new();
        for frame in 0..6 {
            let raw = egui::RawInput {
                time: Some(f64::from(frame) * 0.2),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                ..Default::default()
            };
            let mut pctx = crate::panel::PanelCtx {
                profile: &profile,
                presets: &presets,
                loaded: None,
                rom_rows: &[],
                rom_check: &rom_check,
                idle: false,
                effective: &profile,
                unsaved: false,
                raster: &[],
                radeon_3d: None,
                loading: None,
                cold: crate::builder::ColdSections::default(),
                view: None,
            };
            render(&ctx, raw, &mut textures, &mut buf, (w, h), |ui| {
                crate::panel::overlays(ui.ctx(), &model, &mut chosen);
                panel.show(ui, &model, &mut pctx, &mut chosen);
            });
        }
        if let Some(dir) = std::env::var_os("UI_SHOT") {
            let mut ppm = format!(
                "P6
{w} {h}
255
"
            )
            .into_bytes();
            for p in &buf {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(std::path::Path::new(&dir).join("small.ppm"), ppm).unwrap();
        }
        // The footer's buttons are all inside the small window (the pages
        // scroll above them).
        let rects = crate::panel::widget_rects(&ctx);
        for key in [
            "machine.soft",
            "file.quit",
            "panel.ok",
            "panel.apply",
            "panel.close",
        ] {
            let [r, _] = rects[key];
            assert!(
                r.min.x >= 0.0
                    && r.min.y >= 0.0
                    && r.max.x <= w as f32 + 0.5
                    && r.max.y <= h as f32 + 0.5,
                "{key} at {r:?} is outside the {w}x{h} window"
            );
        }
    }

    /// The ROM table on the CPU, ROM & RAM page uses the room under it.
    #[test]
    fn the_rom_table_fills_the_free_space() {
        let (w, h) = (700u32, 640u32);
        let ctx = egui::Context::default();
        let mut textures = HashMap::new();
        let profile = Profile::default();
        let model = MenuModel {
            quit_prompt: false,
            recording: None,
            record_note: "",
            packing: None,
        };
        let presets: Vec<crate::panel::PresetRow> = Vec::new();
        let mut panel = crate::panel::Panel::default();
        panel.toggle(&profile);
        panel.select_cpu_tab();
        let rom_check = crate::config::rom_status(&profile);
        let rows = mac_core::rom_db::scan_tree(&[crate::config::repo_root().join("roms")]);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut chosen = Vec::new();
        for frame in 0..6 {
            buf.fill(0x0030_3030);
            let raw = egui::RawInput {
                time: Some(f64::from(frame) * 0.2),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                ..Default::default()
            };
            let mut pctx = crate::panel::PanelCtx {
                profile: &profile,
                presets: &presets,
                loaded: None,
                rom_rows: &rows,
                rom_check: &rom_check,
                idle: false,
                effective: &profile,
                unsaved: false,
                raster: &[],
                radeon_3d: None,
                loading: None,
                cold: crate::builder::ColdSections::default(),
                view: None,
            };
            render(&ctx, raw, &mut textures, &mut buf, (w, h), |ui| {
                crate::panel::overlays(ui.ctx(), &model, &mut chosen);
                panel.show(ui, &model, &mut pctx, &mut chosen);
            });
        }
        if let Some(dir) = std::env::var_os("UI_SHOT") {
            let mut ppm = format!(
                "P6
{w} {h}
255
"
            )
            .into_bytes();
            for p in &buf {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(std::path::Path::new(&dir).join("roms.ppm"), ppm).unwrap();
        }
    }

    /// The Advanced page draws its two settings, with a custom cache size
    /// capped by a small Mac's memory, inside the window.
    #[test]
    fn the_advanced_page_is_drawn() {
        let (w, h) = (760u32, 720u32);
        let ctx = egui::Context::default();
        let mut textures = HashMap::new();
        let mut profile = Profile {
            model: "g3beige".into(),
            ram_kb: 32768,
            ..Profile::default()
        };
        profile.advanced.jit_cache_pages = 12288;
        profile.advanced.timing_log = true;
        profile.advanced.timing_log_path = "timing.log".into();
        let model = MenuModel {
            quit_prompt: false,
            recording: None,
            record_note: "",
            packing: None,
        };
        let presets: Vec<crate::panel::PresetRow> = Vec::new();
        let mut panel = crate::panel::Panel::default();
        panel.toggle(&profile);
        panel.select_advanced_tab();
        let rom_check = crate::config::rom_status(&profile);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut chosen = Vec::new();
        for frame in 0..6 {
            buf.fill(0x0030_3030);
            let raw = egui::RawInput {
                time: Some(f64::from(frame) * 0.2),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                ..Default::default()
            };
            let mut pctx = crate::panel::PanelCtx {
                profile: &profile,
                presets: &presets,
                loaded: None,
                rom_rows: &[],
                rom_check: &rom_check,
                idle: false,
                effective: &profile,
                unsaved: false,
                raster: &[],
                radeon_3d: None,
                loading: None,
                cold: crate::builder::ColdSections::default(),
                view: None,
            };
            render(&ctx, raw, &mut textures, &mut buf, (w, h), |ui| {
                crate::panel::overlays(ui.ctx(), &model, &mut chosen);
                panel.show(ui, &model, &mut pctx, &mut chosen);
            });
        }
        // Drawing the page changed nothing in the draft.
        assert_eq!(panel.draft_for_check(), Some(&profile));
        assert!(chosen.is_empty(), "{chosen:?}");
        if let Some(dir) = std::env::var_os("UI_SHOT") {
            let mut ppm = format!(
                "P6
{w} {h}
255
"
            )
            .into_bytes();
            for p in &buf {
                ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(std::path::Path::new(&dir).join("advanced.ppm"), ppm).unwrap();
        }
    }

    /// The debug drawer draws nothing while hidden and a panel along the
    /// bottom when open, on both tabs.
    #[test]
    fn the_debug_drawer_is_drawn_only_when_open() {
        struct Mem;
        impl crate::debug::Peek for Mem {
            fn peek8(&self, a: u32, _: crate::debug::Space) -> Option<u8> {
                Some(a as u8)
            }
            fn has_virtual(&self) -> bool {
                true
            }
            fn presets(&self) -> Vec<(&'static str, u32, crate::debug::Space)> {
                vec![("Low memory $0", 0, crate::debug::Space::Physical)]
            }
        }
        let (w, h) = (800u32, 520u32);
        let mut log = crate::debug::Log::default();
        log.push(
            1,
            crate::debug::Level::Warn,
            crate::debug::Category::Storage,
            "x",
        );
        let shot = |drawer: &mut crate::debug::Drawer| {
            let ctx = egui::Context::default();
            let mut textures = HashMap::new();
            let mut buf = vec![0x0030_3030u32; (w * h) as usize];
            let dctx = crate::debug::DebugCtx {
                log: &log,
                mem: &Mem,
            };
            let mut chosen = Vec::new();
            for frame in 0..4 {
                buf.fill(0x0030_3030);
                let raw = egui::RawInput {
                    time: Some(f64::from(frame) * 0.2),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w as f32, h as f32),
                    )),
                    ..Default::default()
                };
                render(&ctx, raw, &mut textures, &mut buf, (w, h), |ui| {
                    drawer.show(ui, &dctx, &mut chosen);
                });
            }
            buf
        };
        let bottom = |b: &[u32]| {
            b[(w * (h - 60)) as usize..]
                .iter()
                .filter(|&&p| p != 0x0030_3030)
                .count()
        };
        let mut d = crate::debug::Drawer::default();
        assert_eq!(bottom(&shot(&mut d)), 0, "hidden by default");
        d.toggle();
        assert!(bottom(&shot(&mut d)) > 2_000, "the console");
        d.go_to(0x100, crate::debug::Space::Physical);
        assert!(bottom(&shot(&mut d)) > 2_000, "the memory tab");
    }

    /// The quit question is drawn in the window (over the picture), not as
    /// a system dialog that could open out of sight.
    #[test]
    fn the_quit_question_is_drawn_in_the_window() {
        let plain = shot_with(false, false);
        let asking = shot_with(false, true);
        let (w, h) = (800usize, 520usize);
        let centre = |b: &[u32]| b[(h / 2) * w..(h / 2 + 1) * w].to_vec();
        assert_ne!(centre(&plain), centre(&asking), "a window in the middle");
    }

    /// A host folder being packed shows its progress over the picture.
    #[test]
    fn the_packing_progress_is_drawn_in_the_window() {
        let (w, h) = (800u32, 520u32);
        let draw = |packing: Option<(String, f32)>| {
            let ctx = egui::Context::default();
            let mut textures = HashMap::new();
            let mut buf = vec![0x0030_3030u32; (w * h) as usize];
            let model = MenuModel {
                quit_prompt: false,
                recording: None,
                record_note: "",
                packing,
            };
            let mut chosen = Vec::new();
            for frame in 0..4 {
                buf.fill(0x0030_3030);
                let raw = egui::RawInput {
                    time: Some(f64::from(frame) * 0.2),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w as f32, h as f32),
                    )),
                    ..Default::default()
                };
                render(&ctx, raw, &mut textures, &mut buf, (w, h), |ui| {
                    crate::panel::overlays(ui.ctx(), &model, &mut chosen);
                });
            }
            buf
        };
        let plain = draw(None);
        assert!(plain.iter().all(|&p| p == 0x0030_3030));
        let half = draw(Some(("Packing the host folder Games".into(), 0.5)));
        let most = draw(Some(("Packing the host folder Games".into(), 0.9)));
        let changed = |b: &[u32]| b.iter().filter(|&&p| p != 0x0030_3030).count();
        assert!(changed(&half) > 5_000, "a window: {}", changed(&half));
        assert_ne!(half, most, "the bar moves");
    }
}
