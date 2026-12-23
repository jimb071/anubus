//! The Quickstart page: the model and a saved configuration, the disks it
//! starts from, the ROM, and a summary of the machine.

use super::{badge, cmd, group, image_label, note_rect, PanelCtx, PresetRow};
use crate::config::{self, Profile};

/// The Quickstart page, WinUAE's way: the model and a saved
/// configuration, the disks it starts from, the ROM, and a summary.
pub(super) fn quickstart_page(
    ui: &mut egui::Ui,
    d: &mut Profile,
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
) {
    ui.heading("Quickstart");
    group(ui, "Emulated Hardware", |ui| {
        // The lists are as wide as the group lets them be (after the
        // labels' column), up to 300 points: a narrow window, such as a
        // compact Mac's at 1x, must not push the page past its edge.
        let combo_w = (ui.available_width() - 110.0).clamp(150.0, 300.0);
        egui::Grid::new("quick-hw")
            .num_columns(2)
            .spacing([10.0, 8.0])
            .show(ui, |ui| {
                // The processor family, then that family's models: the
                // family is always the model's own, so a configuration or
                // preset loaded into the draft shows both. Choosing another
                // family switches to its default model.
                let group = config::model_cpu_group(&d.model);
                ui.label("CPU:");
                let cpu = egui::ComboBox::from_id_salt("quick-cpu")
                    .selected_text(group)
                    .width(combo_w)
                    .show_ui(ui, |ui| {
                        for g in config::CPU_GROUPS {
                            let r = ui.selectable_label(g == group, g);
                            note_rect(ui, &format!("quick.cpu.{g}"), r.rect);
                            if r.clicked() && g != group {
                                let matches = crate::defaults::matched_roms(pc.rom_rows);
                                crate::defaults::switch_model(
                                    d,
                                    config::cpu_group_default(g),
                                    &matches,
                                );
                                follow_model(d, pc.presets, out);
                            }
                        }
                    });
                note_rect(ui, "quick.cpu", cpu.response.rect);
                note_rect(ui, &format!("quick.cpu.shows.{group}"), cpu.response.rect);
                ui.end_row();
                ui.label("Model:");
                let combo = egui::ComboBox::from_id_salt("quick-model")
                    .selected_text(model_name(&d.model))
                    .width(combo_w)
                    // Cut a long name with "..." rather than widen the page.
                    .truncate()
                    // The note and a family's models (nine at most, the
                    // 68040's) in view without scrolling.
                    .height(440.0)
                    .show_ui(ui, |ui| {
                        // Why a model is not emulated, for the greyed-out
                        // entry the pointer rested on in the last frame: a
                        // note of fixed height at the top of the list, so the
                        // list neither changes size under the pointer nor
                        // hides the note (a tooltip on an entry of an open
                        // list comes and goes from frame to frame in egui
                        // 0.36, and a popup does not grow after it opens).
                        let why_id = egui::Id::new("quick-model-why");
                        let last: Option<String> = ui.data(|d| d.get_temp(why_id)).flatten();
                        let why_shown = last.as_deref().and_then(|id| {
                            let m = config::model_info(id)?;
                            Some((m.name, config::not_emulated_why(id)?))
                        });
                        let text = why_shown.map_or_else(
                            || "Greyed-out models are not emulated yet: rest the pointer on one to see why.".to_string(),
                            |(name, why)| format!("The {name} is not emulated yet: {why}."),
                        );
                        // (Only while some model does not run yet.)
                        if config::MODELS.iter().any(|m| !m.available) {
                            let w = ui.available_width();
                            let note = ui
                                .allocate_ui(egui::vec2(w, 58.0), |ui| {
                                    ui.set_min_size(egui::vec2(w, 58.0));
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(text).small())
                                            .wrap(),
                                    )
                                })
                                .inner;
                            if let Some((name, _)) = why_shown {
                                note_rect(ui, &format!("quick.model.why.{name}"), note.rect);
                            }
                            ui.separator();
                        }
                        let mut hovered: Option<String> = None;
                        for m in config::MODELS
                            .iter()
                            .filter(|m| config::cpu_group(m.cpu) == group)
                        {
                            let text = if m.available {
                                m.name.to_string()
                            } else {
                                format!("{} (not emulated yet)", m.name)
                            };
                            let r = ui
                                .add_enabled_ui(m.available, |ui| {
                                    ui.selectable_label(d.model == m.id, text)
                                })
                                .inner;
                            note_rect(ui, &format!("quick.model.{}", m.id), r.rect);
                            if !m.available && ui.rect_contains_pointer(r.rect) {
                                hovered = Some(m.id.to_string());
                            }
                            if r.clicked() {
                                // The model's default hardware, with the
                                // ROM the last scan matched to it; another
                                // model's saved configuration, if it has
                                // one.
                                let other = d.model != m.id;
                                let matches = crate::defaults::matched_roms(pc.rom_rows);
                                crate::defaults::switch_model(d, m.id, &matches);
                                if other {
                                    follow_model(d, pc.presets, out);
                                }
                            }
                        }
                        ui.data_mut(|d| d.insert_temp(why_id, hovered));
                    });
                note_rect(ui, "quick.model", combo.response.rect);
                ui.end_row();
                // WinUAE's Quickstart "Configuration": a saved one for the
                // model shown, taken into this window (Load) to start or
                // change. "Custom" when what was loaded is another model's.
                ui.label("Configuration:");
                let text = config_shown(d, pc);
                // The box and its list are as wide as the longest name
                // needs, but never past the page's right edge: the room
                // from the box's left edge to the edge of the visible
                // page (a list wider than that would be pushed left over
                // the sidebar). A name longer still is cut with "..." and
                // shown whole on hover.
                let room = (ui.clip_rect().right() - ui.cursor().left() - CONFIG_EDGE).max(combo_w);
                let names = presets_for(pc.presets, &d.model).map(|(_, r)| r.name.as_str());
                let config_w = config_width(ui, std::iter::once(text.as_str()).chain(names))
                    .clamp(combo_w, room);
                let config = egui::ComboBox::from_id_salt("quick-config")
                    .selected_text(text.as_str())
                    .width(config_w)
                    .truncate()
                    .show_ui(ui, |ui| {
                        ui.set_max_width(room);
                        let mut any = false;
                        for (i, row) in presets_for(pc.presets, &d.model) {
                            any = true;
                            let on = pc.loaded == Some(row.path.as_path());
                            let r = ui
                                .add(egui::Button::selectable(on, row.name.as_str()).truncate())
                                .on_hover_text(&row.name);
                            note_rect(ui, &format!("quick.config.{i}"), r.rect);
                            if r.clicked() {
                                out.push(format!("preset.load.{i}"));
                            }
                        }
                        if !any {
                            ui.label(
                                egui::RichText::new("No saved configuration for this model.")
                                    .weak(),
                            );
                        }
                    });
                note_rect(ui, "quick.config", config.response.rect);
                note_rect(ui, &format!("quick.config.shows.{text}"), config.response.rect);
                // The name shown, whole, when the box had to cut it.
                if config_width(ui, std::iter::once(text.as_str())) > config_w {
                    config.response.on_hover_text(text.as_str());
                }
                ui.end_row();
            });
        if let Some(def) = crate::defaults::machine_defaults(&d.model) {
            let r = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(format!("Defaults: {}", def.line())).weak(),
                    )
                    .wrap(),
                )
                .on_hover_text(format!("ROM: {}", def.rom));
            note_rect(ui, "quick.defaults", r.rect);
        }
        if let Some(r) = crate::compat::os_range(&d.model) {
            ui.label(format!(
                "Starts {} (a boot disk with another system is refused).",
                crate::compat::range_text(&r)
            ));
        }
        let reset = ui
            .button("Reset to Model Defaults")
            .on_hover_text("The model's default configuration, with the ROM the scan matched to it; the name and the drives are kept");
        note_rect(ui, "quick.reset", reset.rect);
        if reset.clicked() {
            let matches = crate::defaults::matched_roms(pc.rom_rows);
            let model = d.model.clone();
            crate::defaults::reset_to_defaults(d, &model, &matches);
        }
    });
    ui.add_space(6.0);
    group(ui, "Start-up Disks", |ui| {
        let ppc = d.is_g3() || d.is_g4();
        egui::Grid::new("quick-disks")
            .num_columns(3)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                if d.has_floppy() {
                    ui.label("Floppy 1:");
                    image_label(ui, d.floppy1.as_deref(), 34);
                    ui.horizontal(|ui| {
                        cmd(ui, out, "fd.1.insert", "Insert...");
                        cmd(ui, out, "fd.1.eject", "Eject");
                    });
                    ui.end_row();
                }
                ui.label("Hard disk:");
                image_label(ui, d.scsi_hd.as_deref(), 34);
                ui.horizontal(|ui| {
                    cmd(ui, out, "hd.0.mount", "Mount...");
                    cmd(ui, out, "hd.0.eject", "Eject");
                });
                ui.end_row();
                let (id, disc) = if ppc {
                    (d.power_mac_cd_id(), d.g3_cd())
                } else {
                    let id = crate::builder::CD_DRIVE_ID;
                    (id, d.scsi_cd.get(&id.to_string()).cloned())
                };
                // (A 68k Mac's CD drive is at SCSI 3 unless a disk is there.)
                if ppc || d.scsi_disk(id).is_none() {
                    ui.label("CD-ROM:");
                    image_label(ui, disc.as_deref(), 34);
                    ui.horizontal(|ui| {
                        cmd(ui, out, &format!("cd.{id}.mount"), "Mount...");
                        cmd(ui, out, &format!("cd.{id}.eject"), "Eject");
                    });
                    ui.end_row();
                }
            });
        ui.label(
            egui::RichText::new("More drives, and new disks, on the Drives page.")
                .weak()
                .small(),
        );
    });
    ui.add_space(6.0);
    group(ui, "ROM", |ui| {
        rom_picker(ui, d, out);
        badge(ui, pc.rom_check);
    });
    ui.add_space(6.0);
    group(ui, "Summary", |ui| summary(ui, d));
}

/// The ROM file: chosen from a file, typed, or the model's default (the
/// best verified ROM found for it).
pub(super) fn rom_picker(ui: &mut egui::Ui, d: &mut Profile, out: &mut Vec<String>) {
    let mut rom = d.rom.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label("ROM file:");
        // The field takes what the label and the two buttons (Choose...
        // and Default, about 140 points with their spacing) leave.
        let width = (ui.available_width() - 140.0).clamp(80.0, 360.0);
        let field = egui::TextEdit::singleline(&mut rom)
            .hint_text("(the best ROM found for the model)")
            .desired_width(width);
        if ui.add(field).changed() {
            d.rom = (!rom.is_empty()).then_some(rom.clone());
        }
        cmd(ui, out, "panel.rom", "Choose...");
        if ui
            .add_enabled(d.rom.is_some(), egui::Button::new("Default"))
            .on_hover_text("Use the best ROM found for the model")
            .clicked()
        {
            d.rom = None;
        }
    });
}

/// The configuration at a glance (Quickstart).
fn summary(ui: &mut egui::Ui, d: &Profile) {
    let cpu = config::model_info(&d.model).map_or("?", |m| m.cpu);
    let processor = if d.is_g4() {
        let c = d.g4_config();
        let card = if d.cpu_card == "750" {
            "750 (G3)"
        } else {
            "7400 (G4)"
        };
        format!("PowerPC {card}, {} MHz", c.mhz)
    } else if d.model == "quadra700" && d.cpu_boost > 1 {
        format!("{cpu} at {}x ({} MHz)", d.cpu_boost, 25 * d.cpu_boost)
    } else if d.fpu && !(d.is_g3() || d.is_g4()) {
        format!("{cpu} with FPU")
    } else {
        cpu.to_string()
    };
    let disks =
        d.scsi_disks().len() + usize::from(d.floppy1.is_some()) + usize::from(d.floppy2.is_some());
    let cards: Vec<String> = d
        .slots
        .nubus
        .iter()
        .map(|(s, c)| format!("${s} {c}"))
        .chain(d.slots.pci.iter().map(|(s, c)| format!("{s}: {c}")))
        .collect();
    let rows = [
        ("Model", model_name(&d.model)),
        ("Processor", processor),
        ("Memory", config::ram_text(d.ram_kb)),
        ("Disks", format!("{disks} (floppies and hard disks)")),
        (
            "Cards",
            if cards.is_empty() {
                "none".into()
            } else {
                cards.join(", ")
            },
        ),
        (
            "Sound",
            if d.audio.enabled { "on" } else { "off" }.to_string(),
        ),
        (
            "Network",
            if d.network.ethernet {
                "Ethernet".to_string()
            } else if d.localtalk {
                "LocalTalk".to_string()
            } else {
                "none".to_string()
            },
        ),
    ];
    egui::Grid::new("quick-summary")
        .num_columns(2)
        .spacing([10.0, 3.0])
        .show(ui, |ui| {
            for (k, v) in rows {
                ui.label(egui::RichText::new(format!("{k}:")).weak());
                ui.label(v);
                ui.end_row();
            }
        });
}

fn model_name(id: &str) -> String {
    config::model_info(id).map_or(id.to_string(), |m| m.name.to_string())
}

/// The saved configurations for `model`, with their places in `presets`.
/// The room kept between the Configuration list and the page's right
/// edge: the popup's frame and shadow.
const CONFIG_EDGE: f32 = 16.0;

/// The width a Configuration box needs to show the longest of `names`
/// whole: the text, the button's padding on both sides and the arrow.
fn config_width<'a>(ui: &egui::Ui, names: impl Iterator<Item = &'a str>) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let s = ui.spacing();
    let chrome = 2.0 * s.button_padding.x + s.icon_width + s.icon_spacing;
    names
        .map(|n| {
            ui.painter()
                .layout_no_wrap(n.to_owned(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        })
        .fold(0.0, f32::max)
        + chrome
}

fn presets_for<'a>(
    presets: &'a [PresetRow],
    model: &'a str,
) -> impl Iterator<Item = (usize, &'a PresetRow)> {
    presets
        .iter()
        .enumerate()
        .filter(move |(_, r)| r.model == model)
}

/// After the CPU or Model list gave the draft another model: the first
/// saved configuration for it is loaded, so the Quickstart's three lists
/// agree. With none, a name that was another model's configuration gives
/// way to the model's own (the list then says "Custom").
fn follow_model(d: &mut Profile, presets: &[PresetRow], out: &mut Vec<String>) {
    if let Some((i, _)) = presets_for(presets, &d.model).next() {
        out.push(format!("preset.load.{i}"));
    } else if presets
        .iter()
        .any(|r| r.name == d.name && r.model != d.model)
    {
        d.name = model_name(&d.model);
    }
}

/// What the Quickstart's Configuration box shows: the draft's name, or
/// "Custom" while the configuration loaded is for another model.
fn config_shown(d: &Profile, pc: &PanelCtx<'_>) -> String {
    let loaded = pc
        .loaded
        .and_then(|p| pc.presets.iter().find(|r| r.path == p));
    match loaded {
        Some(r) if r.model != d.model => "Custom".to_string(),
        _ => d.name.clone(),
    }
}
