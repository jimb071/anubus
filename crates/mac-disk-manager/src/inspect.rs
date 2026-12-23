//! The Preview / Inspect window, shared by the disk manager and the
//! emulator's Disk Explorer: one file (both forks in memory) shown as a
//! picture (MacPaint, PICT), text (Mac Roman or UTF-8), its resource map
//! (each resource as a picture when it is one, and in hex), or either fork
//! in hex. Pictures can be zoomed and exported as PNG. The window reports
//! what the person asked for as an [`Action`]; it reads nothing itself.

use mac_core::macfile::MacFile;
use mac_files::picture::{self, Picture};
use mac_files::preview;
use mac_files::resource::{self, Resource};

/// A view of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Picture,
    Text,
    Resources,
    Data,
    Rsrc,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Picture => "Picture",
            Tab::Text => "Text",
            Tab::Resources => "Resources",
            Tab::Data => "Data fork (hex)",
            Tab::Rsrc => "Resource fork (hex)",
        }
    }
}

/// What the window asks of its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Close,
    /// Save a PNG (suggested file name, bytes).
    ExportPng(String, Vec<u8>),
}

type Decoded = Result<(Picture, Option<String>), String>;

pub struct Inspector {
    pub title: String,
    file: MacFile,
    tab: Tab,
    text: Option<String>,
    file_picture: Option<Decoded>,
    resources: Result<Vec<Resource>, String>,
    /// The resource shown on the Resources tab, and its picture.
    picked: Option<usize>,
    picked_picture: Option<Decoded>,
    zoom: f32,
    /// The Resources tab lists only pictures and icons.
    only_pictures: bool,
    /// Scroll the resource list to the picked resource (once, on opening).
    reveal: bool,
    /// The texture shown, and what it shows (`file`, `res:N`).
    texture: Option<(String, egui::TextureHandle)>,
}

impl Inspector {
    /// `file` with both forks; `host_text` reads its text as a host file
    /// (UTF-8 when it is), else as Mac text.
    pub fn new(title: String, file: MacFile, host_text: bool) -> Inspector {
        let name = file.name_text();
        let text = preview::is_text(&name, &file.file_type()).then(|| {
            let t = if host_text {
                preview::host_text(&file.data)
            } else {
                preview::mac_text(&file.data)
            };
            preview::limit(t, 4 << 20)
        });
        let file_picture = picture::file_picture(&name, &file.file_type(), &file.data);
        let resources = resource::parse(&file.rsrc);
        let tab = if file_picture.is_some() {
            Tab::Picture
        } else if text.is_some() {
            Tab::Text
        } else if resources.as_ref().is_ok_and(|r| !r.is_empty()) {
            Tab::Resources
        } else {
            Tab::Data
        };
        let mut ins = Inspector {
            title,
            file,
            tab,
            text,
            file_picture,
            resources,
            picked: None,
            picked_picture: None,
            zoom: 1.0,
            only_pictures: false,
            reveal: false,
            texture: None,
        };
        // The Resources tab opens on the first picture or icon, so there is
        // something to see without hunting for it.
        let first = ins.resources.as_ref().ok().and_then(|all| {
            all.iter()
                .position(|r| picture::PICTURE_TYPES.contains(&&r.kind))
        });
        if let Some(i) = first {
            ins.pick(i);
            ins.reveal = true;
        }
        ins.zoom = ins.fit_zoom(if ins.tab == Tab::Resources {
            ins.picked_picture.as_ref()
        } else {
            ins.file_picture.as_ref()
        });
        ins
    }

    /// Show `tab` first, if the file has it.
    pub fn with_tab(mut self, tab: Tab) -> Inspector {
        if self.tabs().contains(&tab) {
            self.tab = tab;
        }
        self
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    /// The text shown on the Text tab.
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The tabs this file has.
    pub fn tabs(&self) -> Vec<Tab> {
        let mut t = Vec::new();
        if self.file_picture.is_some() {
            t.push(Tab::Picture);
        }
        if self.text.is_some() {
            t.push(Tab::Text);
        }
        if !self.file.rsrc.is_empty() {
            t.push(Tab::Resources);
        }
        t.push(Tab::Data);
        if !self.file.rsrc.is_empty() {
            t.push(Tab::Rsrc);
        }
        t
    }

    /// The resources, if the fork parsed.
    pub fn resources(&self) -> Result<&[Resource], &str> {
        self.resources.as_deref().map_err(String::as_str)
    }

    /// The resource picked on the Resources tab.
    pub fn picked(&self) -> Option<usize> {
        self.picked
    }

    /// Pick resource `i` on the Resources tab.
    pub fn pick(&mut self, i: usize) {
        let Ok(all) = &self.resources else {
            return;
        };
        let Some(r) = all.get(i) else {
            return;
        };
        self.picked = Some(i);
        self.picked_picture = picture::resource_picture(r, all);
        self.zoom = self.fit_zoom(self.picked_picture.as_ref());
        self.texture = None;
    }

    /// The picture of the file, or of the picked resource.
    pub fn picture(&self, of_resource: bool) -> Option<&Decoded> {
        if of_resource {
            self.picked_picture.as_ref()
        } else {
            self.file_picture.as_ref()
        }
    }

    /// A zoom that shows small pictures large and big ones whole-ish.
    fn fit_zoom(&self, p: Option<&Decoded>) -> f32 {
        match p {
            Some(Ok((p, _))) => match p.width.max(p.height) {
                0..=48 => 4.0,
                49..=200 => 2.0,
                _ => 1.0,
            },
            _ => 1.0,
        }
    }

    /// The PNG for the picture shown, with a file name.
    pub fn png(&self, of_resource: bool) -> Option<(String, Vec<u8>)> {
        let Some(Ok((p, _))) = self.picture(of_resource) else {
            return None;
        };
        let base = crate::browser_safe(&self.file.name_text());
        let name = match (of_resource, self.picked, &self.resources) {
            (true, Some(i), Ok(all)) => {
                let r = &all[i];
                format!(
                    "{base} {} {}.png",
                    crate::browser_safe(&r.kind_text()),
                    r.id
                )
            }
            _ => format!("{base}.png"),
        };
        Some((name, p.png()))
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        let mut open = true;
        let screen = ctx.content_rect();
        egui::Window::new(format!("{} \u{2014} Inspect", self.title))
            .id(egui::Id::new("inspector"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([
                (screen.width() * 0.7).max(480.0),
                (screen.height() * 0.75).max(320.0),
            ])
            .show(ctx, |ui| {
                let f = &self.file;
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!(
                        "{} / {}  \u{2022}  data {}  \u{2022}  resources {}",
                        mac_core::hfs_read::mac_roman(&f.file_type()),
                        mac_core::hfs_read::mac_roman(&f.creator()),
                        crate::browser::size_text(f.data.len() as u64),
                        crate::browser::size_text(f.rsrc.len() as u64)
                    ));
                });
                ui.horizontal_wrapped(|ui| {
                    for t in self.tabs() {
                        let r = ui.selectable_label(self.tab == t, t.label());
                        crate::note(ui, &format!("ins.tab.{t:?}"), r.rect);
                        if r.clicked() {
                            self.tab = t;
                        }
                    }
                    if crate::view_button(ui, "Close", "ins.close") {
                        action = Some(Action::Close);
                    }
                });
                ui.separator();
                match self.tab {
                    Tab::Picture => {
                        if let Some(a) = self.picture_view(ui, false) {
                            action = Some(a);
                        }
                    }
                    Tab::Text => {
                        let mut shown = self.text.as_deref().unwrap_or("");
                        egui::ScrollArea::both()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut shown)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                    }
                    Tab::Resources => {
                        if let Some(a) = self.resources_view(ui) {
                            action = Some(a);
                        }
                    }
                    Tab::Data => hex(ui, &self.file.data, "data"),
                    Tab::Rsrc => hex(ui, &self.file.rsrc, "rsrc"),
                }
            });
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            action = Some(Action::Close);
        }
        action
    }

    /// The picture (of the file or the picked resource) with zoom and
    /// Export PNG.
    fn picture_view(&mut self, ui: &mut egui::Ui, of_resource: bool) -> Option<Action> {
        let key = match (of_resource, self.picked) {
            (true, Some(i)) => format!("res:{i}"),
            _ => "file".to_string(),
        };
        let mut zoom = self.zoom;
        let mut export = false;
        let mut made = None;
        let decoded = if of_resource {
            self.picked_picture.as_ref()
        } else {
            self.file_picture.as_ref()
        };
        match decoded {
            None => {}
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().warn_fg_color, e.as_str());
            }
            Some(Ok((p, note))) => {
                ui.horizontal(|ui| {
                    ui.label(format!("{} x {}", p.width, p.height));
                    ui.label("Zoom");
                    for z in [1.0f32, 2.0, 4.0, 8.0] {
                        let r = ui.selectable_label(zoom == z, format!("{z}x"));
                        crate::note(ui, &format!("ins.zoom.{z}"), r.rect);
                        if r.clicked() {
                            zoom = z;
                        }
                    }
                    export = crate::view_button(ui, "Export PNG...", "ins.png");
                });
                if let Some(n) = note {
                    ui.weak(n.as_str());
                }
                let current = self
                    .texture
                    .as_ref()
                    .filter(|(k, _)| *k == key)
                    .map(|(_, t)| t.clone());
                let tex = current.unwrap_or_else(|| {
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [p.width as usize, p.height as usize],
                        p.px.as_flattened(),
                    );
                    let t = ui.ctx().load_texture(
                        format!("inspect-{key}"),
                        img,
                        egui::TextureOptions::NEAREST,
                    );
                    made = Some(t.clone());
                    t
                });
                let size = egui::vec2(p.width as f32 * zoom, p.height as f32 * zoom);
                // On the Resources tab the hex dump goes below: the picture
                // takes at most 60% of the height.
                let max_h = if of_resource {
                    (ui.available_height() * 0.6).max(80.0)
                } else {
                    f32::INFINITY
                };
                egui::ScrollArea::both()
                    .id_salt("picture")
                    .max_height(max_h)
                    .auto_shrink([false, of_resource])
                    .show(ui, |ui| {
                        // A grey backing shows where the picture is clear.
                        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                        ui.painter()
                            .rect_filled(rect, 0.0, egui::Color32::from_gray(150));
                        ui.painter().image(
                            tex.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                        crate::note(ui, "ins.picture", rect);
                    });
            }
        }
        self.zoom = zoom;
        if let Some(t) = made {
            self.texture = Some((key, t));
        }
        if export {
            return self
                .png(of_resource)
                .map(|(name, png)| Action::ExportPng(name, png));
        }
        None
    }

    fn resources_view(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let list: Vec<(String, i16, String, usize, String, bool)> = match &self.resources {
            Err(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, e.as_str());
                return None;
            }
            Ok(all) => all
                .iter()
                .map(|r| {
                    (
                        r.kind_text(),
                        r.id,
                        r.name_text(),
                        r.data.len(),
                        r.attrs_text(),
                        picture::PICTURE_TYPES.contains(&&r.kind),
                    )
                })
                .collect(),
        };
        let pictures = list.iter().filter(|l| l.5).count();
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "{} resource(s), {pictures} picture(s) or icon(s) (marked *). Attributes: S system heap, P purgeable, K locked, R protected, L preload, C changed, Z compressed.",
                list.len()
            ));
            if pictures > 0 {
                let r = ui.checkbox(&mut self.only_pictures, "Pictures only");
                crate::note(ui, "ins.only", r.rect);
            }
        });
        let only = self.only_pictures;
        let reveal = std::mem::take(&mut self.reveal);
        let mut pick = None;
        ui.columns(2, |cols| {
            egui::ScrollArea::vertical()
                .id_salt("resource-list")
                .auto_shrink([false, false])
                .show(&mut cols[0], |ui| {
                    egui::Grid::new("resources").striped(true).num_columns(5).show(ui, |ui| {
                        for h in ["Type", "ID", "Name", "Size", "Attr"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for (i, (kind, id, name, size, attrs, pic)) in list.iter().enumerate() {
                            if only && !pic {
                                continue;
                            }
                            let label = if *pic { format!("{kind} *") } else { kind.clone() };
                            let r = ui.selectable_label(self.picked == Some(i), egui::RichText::new(label).monospace());
                            crate::note(ui, &format!("ins.res.{i}"), r.rect);
                            if reveal && self.picked == Some(i) {
                                r.scroll_to_me(Some(egui::Align::Center));
                            }
                            if r.clicked() {
                                pick = Some(i);
                            }
                            ui.monospace(id.to_string());
                            ui.label(name);
                            ui.label(crate::browser::size_text(*size as u64));
                            ui.monospace(attrs);
                            ui.end_row();
                        }
                    });
                });
            let ui = &mut cols[1];
            match self.picked {
                None => {
                    ui.weak("Pick a resource to see it in hex (* marks pictures and icons, shown drawn above their hex).");
                }
                Some(i) => {
                    if let Some((kind, id, name, ..)) = list.get(i) {
                        ui.strong(format!("'{kind}' {id} {name}"));
                    }
                    if self.picked_picture.is_some() {
                        if let Some(a) = self.picture_view(ui, true) {
                            action = Some(a);
                        }
                        ui.separator();
                    }
                    if let Ok(all) = &self.resources {
                        if let Some(r) = all.get(i) {
                            if let Some((dcmp, size)) = r.compressed() {
                                ui.weak(format!("Compressed with 'dcmp' {dcmp} ({size} bytes unpacked); shown as stored."));
                            }
                            hex(ui, &r.data, "res");
                        }
                    }
                }
            }
        });
        if let Some(i) = pick {
            self.pick(i);
        }
        action
    }
}

/// A paged hex dump: only the lines on screen are made.
fn hex(ui: &mut egui::Ui, data: &[u8], salt: &str) {
    if data.is_empty() {
        ui.weak("(empty)");
        return;
    }
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let color = ui.visuals().text_color();
    // Every line is laid out without wrapping and given its own exact width
    // (that of a full line, so short last lines line up and the area scrolls
    // sideways when the pane is narrow), whatever the layout around it.
    let full = ui.painter().layout_no_wrap(
        preview::hex_line(&[0; preview::HEX_WIDTH], 0),
        font.clone(),
        color,
    );
    let h = full.size().y;
    let w = full.size().x;
    egui::ScrollArea::both()
        .id_salt(("hex", salt))
        .auto_shrink([false, false])
        .show_rows(ui, h, preview::hex_line_count(data.len()), |ui, range| {
            for n in range {
                let g =
                    ui.painter()
                        .layout_no_wrap(preview::hex_line(data, n), font.clone(), color);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
                crate::note(ui, &format!("hex.{salt}.{n}"), rect);
                ui.painter().galley(rect.min, g, color);
            }
        });
}
