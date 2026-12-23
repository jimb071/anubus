//! The Disk Explorer window (File > Disk Explorer...): a volume of a disk
//! image, HFS, HFS Plus or MFS, whether it is in one of the machine's drives
//! or any image file, shown with the disk manager's file list
//! (`mac_disk_manager::browser`: sortable columns, breadcrumbs, double-click
//! into folders). Selected files and folders are exported to a host folder
//! in a chosen encoding (MacBinary II/III, BinHex, AppleDouble, data fork),
//! the image can be duplicated, a StuffIt or BinHex archive on it can be
//! expanded into a disk image of its own (`mac_core::archive`), and a file
//! can be previewed and inspected (`mac_disk_manager::inspect`: pictures,
//! text, resources, hex; a double-click or the right-click menu). The volume
//! is only read: the emulated Mac may be using it (the standalone disk
//! manager edits volumes).
//!
//! The window only shows what the application loaded into it
//! ([`Explorer::show_volume`]) and reports what was clicked as command
//! ids (`explorer.source.<key>`, `explorer.open`, `explorer.export`,
//! `explorer.exportall`, `explorer.duplicate`, `explorer.expand.<id>`,
//! `explorer.preview.<id>`, `explorer.savepng`, `explorer.close`), like the
//! Hardware Properties panel.

use mac_disk_manager::browser::{self, Browser, Event, Key, Row};
use mac_files::transfer::Encoding;
use mac_files::VolumeModel;

/// A volume as the window shows it.
struct View {
    title: String,
    model: VolumeModel,
    cwd: u32,
    rows: Vec<Row>,
}

pub struct Explorer {
    pub open: bool,
    view: Option<View>,
    browser: Browser,
    /// What went wrong with the last source, or what an action did.
    pub message: String,
    /// The Preview / Inspect window (the disk manager's), if open.
    pub inspector: Option<mac_disk_manager::inspect::Inspector>,
    /// A PNG the inspector made, waiting for the save dialog.
    pub pending_png: Option<(String, Vec<u8>)>,
    /// How exported files are written.
    pub encoding: Encoding,
    /// The image's volumes when it has several (a hybrid CD's HFS and ISO
    /// 9660 sides, a disk's partitions): (index, label).
    pub volumes: Vec<(usize, String)>,
    /// The one shown.
    pub volume: Option<usize>,
    /// The source's label ("CD ID 3"), kept when switching volumes.
    pub label: String,
}

impl Default for Explorer {
    fn default() -> Explorer {
        Explorer {
            open: false,
            view: None,
            browser: Browser::read_only(),
            message: String::new(),
            encoding: Encoding::MacBinaryII,
            inspector: None,
            pending_png: None,
            volumes: Vec::new(),
            volume: None,
            label: String::new(),
        }
    }
}

/// The drives the window offers: (key, label).
pub struct ExplorerCtx<'a> {
    pub sources: &'a [(String, String)],
}

/// A volume's button label: "ISO 9660 \"NAME\"", "Apple_HFS \"Disk\"".
pub fn volume_label(p: &mac_core::partition::Partition) -> String {
    let kind = if p.is_iso() {
        "ISO 9660"
    } else if p.kind == mac_core::partition::WHOLE_DISK {
        "HFS"
    } else {
        p.kind.as_str()
    };
    if p.name.is_empty() {
        kind.to_string()
    } else {
        format!("{kind} \"{}\"", p.name)
    }
}

/// The window's title line for a volume.
pub fn volume_title(source: &str, model: &VolumeModel) -> String {
    format!(
        "{source}: \"{}\" ({})",
        model.name(),
        match model.format {
            mac_core::hfs_read::Format::Hfs => "HFS",
            mac_core::hfs_read::Format::HfsPlus => "HFS Plus",
            mac_core::hfs_read::Format::Mfs => "MFS",
            mac_core::hfs_read::Format::Iso9660 => "ISO 9660",
        }
    )
}

impl Explorer {
    /// Show a volume (from the top).
    pub fn show_volume(&mut self, title: String, model: VolumeModel) {
        let mut v = View {
            title,
            model,
            cwd: 2,
            rows: Vec::new(),
        };
        v.rows = browser::image_rows(&v.model, 2);
        self.browser.clear();
        self.browser.sort_rows(&mut v.rows);
        self.view = Some(v);
        self.message.clear();
    }

    pub fn show_error(&mut self, text: String) {
        self.view = None;
        self.volumes.clear();
        self.browser.clear();
        self.message = text;
    }

    #[cfg(test)]
    pub fn has_listing(&self) -> bool {
        self.view.is_some()
    }

    /// The volume shown.
    pub fn model(&self) -> Option<&VolumeModel> {
        self.view.as_ref().map(|v| &v.model)
    }

    /// The selected items' IDs.
    pub fn selected_ids(&self) -> Vec<u32> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        self.browser
            .selection(&v.rows)
            .into_iter()
            .filter_map(|k| match k {
                Key::Item(id) => Some(id),
                Key::Host(_) => None,
            })
            .collect()
    }

    fn go(&mut self, id: u32) {
        if let Some(v) = &mut self.view {
            if v.model.node(id).is_some_and(|n| n.dir) {
                v.cwd = id;
                v.rows = browser::image_rows(&v.model, id);
                self.browser.clear();
                self.browser.sort_rows(&mut v.rows);
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, ec: &ExplorerCtx<'_>, out: &mut Vec<String>) {
        if !self.open {
            return;
        }
        let mut open = true;
        let screen = ctx.content_rect();
        let mut go = None;
        egui::Window::new("Disk Explorer")
            .open(&mut open)
            .default_size([640.0, (screen.height() - 80.0).clamp(200.0, 600.0)])
            .default_pos([40.0, 40.0])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Drive:");
                    for (key, label) in ec.sources {
                        if ui.button(label).clicked() {
                            out.push(format!("explorer.source.{key}"));
                        }
                    }
                    if ui.button("Open Image File...").clicked() {
                        out.push("explorer.open".into());
                    }
                });
                if ec.sources.is_empty() {
                    ui.label("No disk images in the machine's drives.");
                }
                ui.separator();
                let Some(v) = &mut self.view else {
                    if !self.message.is_empty() {
                        ui.label(&self.message);
                    }
                    ui.label("Choose a drive or an image file. HFS, HFS Plus and MFS volumes are shown, on floppies, hard disks and CDs.");
                    return;
                };
                ui.label(&v.title);
                if !self.volumes.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Volume:");
                        for (i, label) in &self.volumes {
                            if ui.selectable_label(self.volume == Some(*i), label).clicked() {
                                out.push(format!("explorer.volume.{i}"));
                            }
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    let n = self.browser.selection(&v.rows).len();
                    if ui
                        .add_enabled(n > 0, egui::Button::new(format!("Export {n} Selected...")))
                        .on_hover_text("Write the selected files and folders to a host folder in the format chosen")
                        .clicked()
                    {
                        out.push("explorer.export".into());
                    }
                    if ui.button("Export Everything...").clicked() {
                        out.push("explorer.exportall".into());
                    }
                    ui.label("as");
                    egui::ComboBox::from_id_salt("explorer-encoding")
                        .selected_text(self.encoding.label())
                        .show_ui(ui, |ui| {
                            for e in Encoding::ALL {
                                ui.selectable_value(&mut self.encoding, e, e.label());
                            }
                        });
                    if ui.button("Duplicate Image...").clicked() {
                        out.push("explorer.duplicate".into());
                    }
                });
                if !self.message.is_empty() {
                    ui.label(&self.message);
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(v.cwd != 2, egui::Button::new("Up").small())
                        .clicked()
                    {
                        go = v.model.node(v.cwd).map(|n| n.parent);
                    }
                    let mut crumbs = Vec::new();
                    let mut at = v.cwd;
                    while let Some(n) = v.model.node(at) {
                        crumbs.push((n.name(), Key::Item(at)));
                        if at == 2 {
                            break;
                        }
                        at = n.parent;
                    }
                    crumbs.reverse();
                    if let Some(Key::Item(id)) = browser::breadcrumbs(ui, &crumbs, "explorer") {
                        go = Some(id);
                    }
                });
                ui.separator();
                let mut events = Vec::new();
                self.browser.show(ui, &v.rows, "explorer", &mut events);
                for e in events {
                    match e {
                        Event::Touched => self.browser.sort_rows(&mut v.rows),
                        Event::Open(Key::Item(id)) => {
                            if v.model.node(id).is_some_and(|n| n.dir) {
                                go = Some(id);
                            } else {
                                out.push(format!("explorer.preview.{id}"));
                            }
                        }
                        Event::Menu(Key::Item(id), "preview" | "view") => {
                            out.push(format!("explorer.preview.{id}"));
                        }
                        Event::Menu(_, "export") => out.push("explorer.export".into()),
                        Event::Menu(Key::Item(id), "expand") => {
                            out.push(format!("explorer.expand.{id}"));
                        }
                        _ => {}
                    }
                }
            });
        if let Some(ins) = &mut self.inspector {
            match ins.show(ctx) {
                Some(mac_disk_manager::inspect::Action::Close) => self.inspector = None,
                Some(mac_disk_manager::inspect::Action::ExportPng(name, png)) => {
                    self.pending_png = Some((name, png));
                    out.push("explorer.savepng".into());
                }
                None => {}
            }
        }
        if let Some(id) = go {
            self.go(id);
        }
        if !open {
            out.push("explorer.close".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_is_shown_folder_by_folder() {
        let root = mac_core::hfs_tree::TreeDir {
            name: String::new(),
            files: vec![mac_core::hfs_tree::TreeFile {
                name: "Note".into(),
                file_type: *b"TEXT",
                creator: *b"ttxt",
                data: vec![1; 20],
                ..Default::default()
            }],
            dirs: vec![mac_core::hfs_tree::TreeDir {
                name: "Stuff".into(),
                files: vec![mac_core::hfs_tree::TreeFile {
                    name: "Game.sit".into(),
                    file_type: *b"SIT!",
                    data: vec![1; 20],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let img = mac_core::hfs_tree::build_tree("Vol", &root, 800 * 1024, 0).unwrap();
        let vol = mac_core::hfs_read::Volume::open(&img).unwrap();
        let model = VolumeModel::from_volume(&vol).unwrap();
        assert_eq!(volume_title("Floppy 1", &model), "Floppy 1: \"Vol\" (HFS)");
        let mut e = Explorer::default();
        e.show_volume("t".into(), model);
        assert!(e.has_listing());
        let v = e.view.as_ref().unwrap();
        let top: Vec<(&str, bool)> = v.rows.iter().map(|r| (r.name.as_str(), r.dir)).collect();
        assert_eq!(top, [("Stuff", true), ("Note", false)]);
        let stuff = e.model().unwrap().find(2, "Stuff").unwrap().cnid;
        e.go(stuff);
        let v = e.view.as_ref().unwrap();
        assert_eq!(v.rows.len(), 1);
        assert!(v.rows[0].archive, "offered for expanding");
        e.browser.selected.insert(v.rows[0].key.clone());
        assert_eq!(e.selected_ids().len(), 1);
        e.show_error("no volume".into());
        assert!(!e.has_listing());
        assert_eq!(e.message, "no volume");
    }

    #[test]
    fn hybrid_volumes_are_labelled() {
        let p = |kind: &str, name: &str| mac_core::partition::Partition {
            index: 1,
            name: name.into(),
            kind: kind.into(),
            start: 0,
            len: 0,
        };
        assert_eq!(
            volume_label(&p("ISO 9660", "PC SIDE")),
            "ISO 9660 \"PC SIDE\""
        );
        assert_eq!(volume_label(&p("Whole disk", "")), "HFS");
        assert_eq!(volume_label(&p("Apple_HFS", "Mac")), "Apple_HFS \"Mac\"");
    }
}
