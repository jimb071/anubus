//! The Configurations page: the saved profiles, their names and
//! descriptions, the host keys.

use super::{note_rect, PanelCtx};
use crate::config::{self, Profile};

/// The longest configuration name the Name field takes (the seeded ones
/// are up to 61 characters): it shows whole in the field at the window's
/// usual width.
pub(crate) const NAME_MAX: usize = 64;

/// Lines of the Description field.
const DESCRIPTION_ROWS: usize = 4;

/// A button that pushes `id` when clicked, recorded under `key` for tests.
fn key_button(
    ui: &mut egui::Ui,
    out: &mut Vec<String>,
    enabled: bool,
    key: &str,
    id: &str,
    label: &str,
) -> egui::Response {
    let r = ui.add_enabled(
        enabled,
        egui::Button::new(label).min_size(egui::vec2(84.0, 24.0)),
    );
    if r.clicked() {
        out.push(id.to_string());
    }
    note_rect(ui, key, r.rect);
    r
}

/// The Configurations page, WinUAE's way: the saved profiles in a list to
/// pick from (a double click loads), a search, the shown configuration's
/// name and description, and Load / Save / Load From / Save As / Delete.
pub(super) fn configurations_page(
    ui: &mut egui::Ui,
    body_h: f32,
    d: &mut Profile,
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
    picked: &mut Option<std::path::PathBuf>,
    search: &mut String,
) {
    ui.heading("Configurations");
    if pc.idle {
        ui.label(
            "Nothing is running yet. Pick a configuration and Load it (or double-click it), \
             change it on the other pages if you like, then Start.",
        );
    } else {
        ui.label(format!("Running: {}", pc.profile.name));
    }
    // A pick that is no longer listed (deleted, renamed) is dropped.
    if picked
        .as_ref()
        .is_some_and(|p| !pc.presets.iter().any(|r| &r.path == p))
    {
        *picked = None;
    }
    let index = picked
        .as_ref()
        .and_then(|p| pc.presets.iter().position(|r| &r.path == p));
    // The list takes the room the fields and buttons below leave.
    let used = ui.cursor().min.y - ui.clip_rect().min.y;
    let list_h = (body_h - used - 250.0).max(120.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            egui::RichText::new(config::configs_dir().display().to_string())
                .weak()
                .small(),
        );
        egui::ScrollArea::vertical()
            .id_salt("configs")
            .max_height(list_h)
            .min_scrolled_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, row) in pc.presets.iter().enumerate() {
                    if !row.matches(search) {
                        continue;
                    }
                    let loaded = pc.loaded == Some(row.path.as_path());
                    let mut text = egui::text::LayoutJob::default();
                    let normal = egui::TextFormat {
                        color: ui.visuals().text_color(),
                        ..Default::default()
                    };
                    let weak = egui::TextFormat {
                        color: ui.visuals().weak_text_color(),
                        ..Default::default()
                    };
                    text.append(&row.name, 0.0, normal);
                    let mut tail = format!("  {}", row.file);
                    if !row.description.is_empty() {
                        // (One line here, whatever the description's lines.)
                        let one: Vec<&str> = row.description.split_whitespace().collect();
                        tail = format!("  ({})  {}", one.join(" "), row.file);
                    }
                    if loaded {
                        tail.push_str("  - shown");
                    }
                    text.append(&tail, 0.0, weak);
                    let on = picked.as_ref() == Some(&row.path);
                    let r = ui
                        .add(egui::Button::selectable(on, text).truncate())
                        .on_hover_text(row.path.display().to_string());
                    if r.clicked() {
                        *picked = Some(row.path.clone());
                    }
                    if r.double_clicked() {
                        *picked = Some(row.path.clone());
                        out.push(format!("preset.load.{i}"));
                    }
                    note_rect(ui, &format!("cfg.row.{i}"), r.rect);
                }
            });
    });
    ui.add_space(4.0);
    egui::Grid::new("cfg-fields")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("Search:");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(search).desired_width(220.0));
                if ui
                    .small_button("X")
                    .on_hover_text("Clear the search")
                    .clicked()
                {
                    search.clear();
                }
            });
            ui.end_row();
            ui.label("Name:");
            // Short enough to show whole in the field and in the list. (A
            // longer name from a file stays as it is until it is edited.)
            let r = ui.add(
                egui::TextEdit::singleline(&mut d.name)
                    .char_limit(NAME_MAX)
                    .desired_width(f32::INFINITY),
            );
            note_rect(ui, "cfg.name", r.rect);
            r.on_hover_text(format!(
                "Up to {NAME_MAX} characters; the rest belongs in the description"
            ));
            ui.end_row();
            ui.label("Description:");
            // Four lines, wrapped; a longer text scrolls.
            let row = ui.text_style_height(&egui::TextStyle::Body);
            let r = egui::ScrollArea::vertical()
                .id_salt("cfg-description")
                .max_height(DESCRIPTION_ROWS as f32 * row + 8.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut d.description)
                            .desired_rows(DESCRIPTION_ROWS)
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner;
            note_rect(ui, "cfg.description", r.rect);
            ui.end_row();
        });
    ui.add_space(6.0);
    let edited = d != pc.effective;
    ui.horizontal_wrapped(|ui| {
        let load = index.map_or(String::new(), |i| format!("preset.load.{i}"));
        key_button(ui, out, index.is_some(), "cfg.load", &load, "Load").on_hover_text(if pc.idle {
            "Show the picked configuration here, to change it or Start it"
        } else {
            "Show the picked configuration here, to look at, change or Save; the running Mac is unchanged until Apply or Start"
        });
        let save = if pc.unsaved || edited {
            "Save *"
        } else {
            "Save"
        };
        let to = pc
            .loaded
            .map_or("a new file".to_string(), |p| p.display().to_string());
        key_button(ui, out, true, "panel.save", "panel.save", save)
            .on_hover_text(format!("Save what this window shows to {to}"));
        key_button(ui, out, true, "file.load", "file.load", "Load From...")
            .on_hover_text("Load a configuration file from anywhere");
        key_button(ui, out, true, "panel.saveas", "panel.saveas", "Save As...")
            .on_hover_text("Save what this window shows to a new file");
        let delete = index.map_or(String::new(), |i| format!("preset.delete.{i}"));
        key_button(ui, out, index.is_some(), "cfg.delete", &delete, "Delete")
            .on_hover_text("Delete the picked configuration's file (asks first)");
        key_button(ui, out, true, "cfg.show", "cfg.show", "View...")
            .on_hover_text("Show the configuration as its file has it");
    });
    ui.label(
        egui::RichText::new("mac-desktop --last starts the configuration used last.")
            .weak()
            .small(),
    );
}
