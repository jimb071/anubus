//! The file list both the disk manager and the emulator's Disk Explorer
//! show: a folder of a Mac volume or of the host as rows (name, size, type,
//! creator, modified), sortable by any column, with click, Ctrl-click and
//! Shift-click selection, double-click to open, a right-click menu, and
//! breadcrumbs for the path.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use mac_files::VolumeModel;

/// What a row stands for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// A file or folder of a volume, by ID.
    Item(u32),
    /// A host file or folder.
    Host(PathBuf),
}

/// One file or folder as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: Key,
    pub name: String,
    pub dir: bool,
    /// Both forks (bytes); folders 0.
    pub size: u64,
    pub file_type: Option<[u8; 4]>,
    pub creator: Option<[u8; 4]>,
    /// Seconds since 1970, if known.
    pub modified: Option<i64>,
    /// A StuffIt or BinHex archive by its name or type (offered for
    /// expanding).
    pub archive: bool,
    /// A disk image file on the host (opened by a double-click).
    pub image: bool,
    /// A text file (a double-click shows it).
    pub text: bool,
    /// A picture file, MacPaint or PICT (a double-click shows it).
    pub picture: bool,
    /// Mac Roman name, for the Mac's own sort order (volume rows).
    sort_name: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Size,
    Type,
    Creator,
    Modified,
}

impl Column {
    pub const ALL: [Column; 5] = [
        Column::Name,
        Column::Size,
        Column::Type,
        Column::Creator,
        Column::Modified,
    ];

    fn title(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Size => "Size",
            Column::Type => "Type",
            Column::Creator => "Creator",
            Column::Modified => "Modified",
        }
    }
}

/// What the person did in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Clicked in the list (the selection may have changed).
    Touched,
    /// Double-clicked.
    Open(Key),
    /// A right-click menu entry: `preview`, `view`, `info`, `rename`, `duplicate`,
    /// `delete`, `export`, `extract`, `extract-other`, `expand`, `archive`.
    Menu(Key, &'static str),
}

/// Disk image extensions a host row opens as an image. Not `.dmg`: Mac OS
/// X's disk images (UDIF) are not read, so one is listed as a plain file.
pub const IMAGE_EXTENSIONS: [&str; 10] = [
    "dsk", "img", "image", "dc42", "hda", "hdv", "hfv", "iso", "toast", "cdr",
];

/// A MacPaint or PICT file, by type or extension.
fn is_picture(name: &str, file_type: &[u8; 4]) -> bool {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(file_type, b"PNTG" | b"PICT") || ["pntg", "mac", "pict", "pct"].contains(&ext.as_str())
}

fn is_image_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, e)| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The rows of folder `dir` of a volume.
pub fn image_rows(model: &VolumeModel, dir: u32) -> Vec<Row> {
    model
        .children(dir)
        .into_iter()
        .map(|n| Row {
            key: Key::Item(n.cnid),
            name: n.name(),
            dir: n.dir,
            size: n.data.len() + n.rsrc.len(),
            file_type: (!n.dir).then(|| n.file_type()),
            creator: (!n.dir).then(|| n.creator()),
            modified: (n.modified != 0).then(|| i64::from(n.modified) - 2_082_844_800),
            archive: !n.dir && crate::looks_like_archive(&n.name(), &n.file_type(), n.data.len()),
            image: false,
            text: !n.dir && mac_files::preview::is_text(&n.name(), &n.file_type()),
            picture: !n.dir && is_picture(&n.name(), &n.file_type()),
            sort_name: Some(n.name.clone()),
        })
        .collect()
}

/// The rows of a host folder (hidden `.` files left out).
pub fn host_rows(dir: &Path) -> std::io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = e.metadata() else {
            continue;
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        rows.push(Row {
            key: Key::Host(e.path()),
            dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            file_type: None,
            creator: None,
            modified,
            archive: !meta.is_dir() && crate::looks_like_archive(&name, b"????", meta.len()),
            image: !meta.is_dir() && is_image_name(&name),
            text: !meta.is_dir()
                && !is_image_name(&name)
                && mac_files::preview::is_text(&name, b"????"),
            picture: !meta.is_dir() && is_picture(&name, b"????"),
            name,
            sort_name: None,
        });
    }
    Ok(rows)
}

pub fn size_text(n: u64) -> String {
    match n {
        0..=9_999 => format!("{n} B"),
        10_000..=9_999_999 => format!("{} KB", n / 1024),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

/// `YYYY-MM-DD HH:MM` (UTC) for seconds since 1970.
pub fn date_text(t: i64) -> String {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60
    )
}

fn code_text(c: Option<[u8; 4]>) -> String {
    c.map(|c| mac_core::hfs_read::mac_roman(&c))
        .unwrap_or_default()
}

/// The list's state: sort order and selection.
#[derive(Clone, Debug)]
pub struct Browser {
    pub sort: Column,
    pub ascending: bool,
    pub selected: BTreeSet<Key>,
    anchor: Option<Key>,
    /// Offer "Expand..." on archives (the right-click menu and a button).
    pub expand: bool,
    /// Offer the editing entries in the right-click menu.
    pub editable: bool,
    /// Offer Extract and Archive (the disk manager; not the emulator's
    /// read-only Disk Explorer, which has nowhere to put the result).
    pub tools: bool,
}

impl Default for Browser {
    fn default() -> Browser {
        Browser {
            sort: Column::Name,
            ascending: true,
            selected: BTreeSet::new(),
            anchor: None,
            expand: true,
            editable: true,
            tools: true,
        }
    }
}

impl Browser {
    /// A list that offers no editing (a volume the emulator may be using).
    pub fn read_only() -> Browser {
        Browser {
            editable: false,
            tools: false,
            ..Browser::default()
        }
    }

    /// Sort rows: folders first, then by the chosen column (names as the Mac
    /// orders them on a volume, without case on the host).
    pub fn sort_rows(&self, rows: &mut [Row]) {
        let by_name = |a: &Row, b: &Row| match (&a.sort_name, &b.sort_name) {
            (Some(x), Some(y)) => mac_core::hfs_build::compare_names(x, y),
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        rows.sort_by(|a, b| {
            let o = match self.sort {
                Column::Name => by_name(a, b),
                Column::Size => a.size.cmp(&b.size),
                Column::Type => a.file_type.cmp(&b.file_type),
                Column::Creator => a.creator.cmp(&b.creator),
                Column::Modified => a.modified.cmp(&b.modified),
            }
            .then_with(|| by_name(a, b));
            b.dir
                .cmp(&a.dir)
                .then(if self.ascending { o } else { o.reverse() })
        });
    }

    /// Sort by `c`, or flip the order if it already is.
    pub fn sort_by(&mut self, c: Column) {
        if self.sort == c {
            self.ascending = !self.ascending;
        } else {
            self.sort = c;
            self.ascending = true;
        }
    }

    /// A click on `key` in `rows` (sorted as shown): alone, Ctrl to add or
    /// remove, Shift for the range from the last click.
    pub fn click(&mut self, rows: &[Row], key: &Key, ctrl: bool, shift: bool) {
        if shift {
            if let Some(anchor) = &self.anchor {
                let pos = |k: &Key| rows.iter().position(|r| &r.key == k);
                if let (Some(a), Some(b)) = (pos(anchor), pos(key)) {
                    if !ctrl {
                        self.selected.clear();
                    }
                    for r in &rows[a.min(b)..=a.max(b)] {
                        self.selected.insert(r.key.clone());
                    }
                    return;
                }
            }
        }
        if ctrl {
            if !self.selected.remove(key) {
                self.selected.insert(key.clone());
            }
        } else {
            self.selected.clear();
            self.selected.insert(key.clone());
        }
        self.anchor = Some(key.clone());
    }

    /// Forget selected keys that are no longer listed.
    pub fn keep_listed(&mut self, rows: &[Row]) {
        self.selected.retain(|k| rows.iter().any(|r| &r.key == k));
        if self
            .anchor
            .as_ref()
            .is_some_and(|a| !rows.iter().any(|r| &r.key == a))
        {
            self.anchor = None;
        }
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// The selected rows' keys in list order.
    pub fn selection(&self, rows: &[Row]) -> Vec<Key> {
        rows.iter()
            .filter(|r| self.selected.contains(&r.key))
            .map(|r| r.key.clone())
            .collect()
    }

    /// Draw the list (`rows` already sorted with [`Browser::sort_rows`]).
    pub fn show(&mut self, ui: &mut egui::Ui, rows: &[Row], salt: &str, out: &mut Vec<Event>) {
        let mods = ui.input(|i| i.modifiers);
        // The name takes what the other columns leave.
        let name_w = (ui.available_width() - 380.0).max(160.0);
        egui::ScrollArea::both()
            .id_salt(("browser", salt))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new(("grid", salt))
                    .striped(true)
                    .num_columns(5)
                    .min_col_width(40.0)
                    .show(ui, |ui| {
                        for c in Column::ALL {
                            let arrow = match (self.sort == c, self.ascending) {
                                (true, true) => " ^",
                                (true, false) => " v",
                                _ => "",
                            };
                            if c == Column::Name {
                                ui.set_min_width(name_w);
                            }
                            let b = ui.add(
                                egui::Button::new(egui::RichText::new(format!("{}{arrow}", c.title())).strong())
                                    .frame(false),
                            );
                            crate::note(ui, &format!("{salt}.sort.{}", c.title()), b.rect);
                            if b.clicked() {
                                self.sort_by(c);
                                out.push(Event::Touched);
                            }
                        }
                        ui.end_row();
                        for (i, r) in rows.iter().enumerate() {
                            let on = self.selected.contains(&r.key);
                            let text = if r.dir {
                                egui::RichText::new(&r.name).strong()
                            } else {
                                egui::RichText::new(&r.name)
                            };
                            let resp = ui
                                .scope(|ui| {
                                    ui.set_min_width(name_w);
                                    ui.set_max_width(name_w);
                                    ui.add(egui::Button::selectable(on, text).truncate())
                                })
                                .inner
                                .on_hover_text(&r.name);
                            crate::note(ui, &format!("{salt}.row.{i}"), resp.rect);
                            if resp.clicked() {
                                self.click(rows, &r.key, mods.command, mods.shift);
                                out.push(Event::Touched);
                            }
                            if resp.double_clicked() {
                                out.push(Event::Open(r.key.clone()));
                            }
                            resp.context_menu(|ui| {
                                if !self.selected.contains(&r.key) {
                                    self.click(rows, &r.key, false, false);
                                }
                                let mut item = |ui: &mut egui::Ui, label: &str, id: &'static str| {
                                    if ui.button(label).clicked() {
                                        out.push(Event::Menu(r.key.clone(), id));
                                        ui.close();
                                    }
                                };
                                if !r.dir {
                                    item(ui, "Preview / Inspect...", "preview");
                                }
                                if r.text {
                                    item(ui, "View Text", "view");
                                }
                                if self.editable {
                                    item(ui, "Get Info...", "info");
                                    item(ui, "Rename...", "rename");
                                    item(ui, "Duplicate", "duplicate");
                                    item(ui, "Delete...", "delete");
                                }
                                item(ui, "Export...", "export");
                                if self.tools && r.archive {
                                    item(ui, "Extract Here", "extract");
                                    item(ui, "Extract to Other Pane", "extract-other");
                                }
                                if self.expand && r.archive {
                                    item(ui, "Expand to Disk Image...", "expand");
                                }
                                if self.tools {
                                    item(ui, "Archive (StuffIt)...", "archive");
                                }
                            });
                            ui.label(if r.dir { String::new() } else { size_text(r.size) });
                            ui.monospace(if r.dir {
                                "folder".to_string()
                            } else if r.image {
                                "image".to_string()
                            } else {
                                code_text(r.file_type)
                            });
                            ui.monospace(code_text(r.creator));
                            ui.horizontal(|ui| {
                                ui.weak(r.modified.map(date_text).unwrap_or_default());
                                if self.expand && r.archive {
                                    let b = ui
                                        .small_button("Expand...")
                                        .on_hover_text("Unstuff it into a disk image of its own (a floppy when it fits), on the PC.");
                                    if b.clicked() {
                                        out.push(Event::Menu(r.key.clone(), "expand"));
                                    }
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
    }
}

/// Breadcrumbs: `parts` from the top down (label, where it goes); returns
/// the part clicked. Deep paths show the top and the last few levels.
pub fn breadcrumbs(ui: &mut egui::Ui, parts: &[(String, Key)], salt: &str) -> Option<Key> {
    const KEEP: usize = 4;
    let mut hit = None;
    ui.horizontal_wrapped(|ui| {
        for (i, (label, key)) in parts.iter().enumerate() {
            if parts.len() > KEEP + 1 && i > 0 && i < parts.len() - KEEP {
                if i == 1 {
                    ui.weak("/ ...");
                }
                continue;
            }
            if i > 0 {
                ui.weak("/");
            }
            let last = i + 1 == parts.len();
            let b = ui.add_enabled(!last, egui::Button::new(label.as_str()).small());
            crate::note(ui, &format!("{salt}.crumb.{i}"), b.rect);
            if b.clicked() {
                hit = Some(key.clone());
            }
        }
    });
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, dir: bool, size: u64) -> Row {
        Row {
            key: Key::Host(PathBuf::from(name)),
            name: name.into(),
            dir,
            size,
            file_type: None,
            creator: None,
            modified: None,
            archive: false,
            image: false,
            text: false,
            picture: false,
            sort_name: None,
        }
    }

    /// Host rows open as images by extension, in any case; a Mac OS X
    /// `.dmg` (UDIF, not read) is a plain file, so a double-click does not
    /// try and fail to open it as a volume.
    #[test]
    fn image_rows_are_known_by_extension_and_dmg_is_not_one() {
        for name in ["a.dsk", "B.HDA", "c.hfv", "d.iso", "e.image"] {
            assert!(is_image_name(name), "{name}");
        }
        for name in ["f.dmg", "g.sit", "h", "i.txt"] {
            assert!(!is_image_name(name), "{name}");
        }
    }

    #[test]
    fn sorting_puts_folders_first_and_flips() {
        let mut rows = vec![
            row("b", false, 1),
            row("A", false, 5),
            row("z", true, 0),
            row("c", false, 3),
        ];
        let mut b = Browser::default();
        b.sort_rows(&mut rows);
        let names = |r: &[Row]| r.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&rows), ["z", "A", "b", "c"]);
        b.sort_by(Column::Size);
        b.sort_rows(&mut rows);
        assert_eq!(names(&rows), ["z", "b", "c", "A"]);
        b.sort_by(Column::Size);
        b.sort_rows(&mut rows);
        assert_eq!(names(&rows), ["z", "A", "c", "b"]);
    }

    #[test]
    fn clicks_select_one_toggle_and_range() {
        let rows = vec![
            row("a", false, 0),
            row("b", false, 0),
            row("c", false, 0),
            row("d", false, 0),
        ];
        let k = |i: usize| rows[i].key.clone();
        let mut b = Browser::default();
        b.click(&rows, &k(1), false, false);
        b.click(&rows, &k(3), false, true);
        assert_eq!(b.selection(&rows), [k(1), k(2), k(3)]);
        b.click(&rows, &k(2), true, false);
        assert_eq!(b.selection(&rows), [k(1), k(3)]);
        b.click(&rows, &k(0), false, false);
        assert_eq!(b.selection(&rows), [k(0)]);
        b.keep_listed(&rows[1..]);
        assert!(b.selection(&rows).is_empty());
    }

    #[test]
    fn dates_and_sizes_read_well() {
        assert_eq!(date_text(0), "1970-01-01 00:00");
        assert_eq!(date_text(951_782_400), "2000-02-29 00:00");
        assert_eq!(date_text(-2_082_844_800), "1904-01-01 00:00");
        assert_eq!(size_text(20), "20 B");
        assert_eq!(size_text(2_000_000), "1953 KB");
    }
}
