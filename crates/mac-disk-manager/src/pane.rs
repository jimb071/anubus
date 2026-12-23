//! One side of the disk manager: a volume of a disk image, a host folder, or
//! nothing; where it is looking, its list's state, and for a volume the
//! undo and redo history.
//!
//! Every change to a volume goes through [`ImageView::change`], which keeps
//! the model as it was before (the model is the catalog: forks are shared
//! or still in the image, so a copy is small). Undo puts it back; saving
//! empties both histories, since the forks of earlier states moved in the
//! file.

use std::path::{Path, PathBuf};

use mac_files::{Document, Error, VolumeModel};

use crate::browser::{Browser, Key, Row};

/// How many changes can be undone.
pub const UNDO_DEPTH: usize = 100;

/// A model as it was, and where the pane was looking.
#[derive(Clone)]
struct Snapshot {
    model: VolumeModel,
    cwd: u32,
    what: String,
}

pub struct ImageView {
    pub doc: Document,
    /// The folder shown.
    pub cwd: u32,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl ImageView {
    pub fn new(doc: Document) -> ImageView {
        ImageView {
            doc,
            cwd: 2,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn dirty(&self) -> bool {
        self.doc.model.dirty
    }

    /// Change the volume through `f`, remembered as `what` for Undo. A
    /// failed change leaves the model as it was.
    pub fn change<T>(
        &mut self,
        what: &str,
        f: impl FnOnce(&mut VolumeModel) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if let Some(why) = &self.doc.read_only {
            return Err(Error::ReadOnly(why.clone()));
        }
        let before = Snapshot {
            model: self.doc.model.clone(),
            cwd: self.cwd,
            what: what.to_string(),
        };
        match f(&mut self.doc.model) {
            Ok(v) => {
                self.undo.push(before);
                if self.undo.len() > UNDO_DEPTH {
                    self.undo.remove(0);
                }
                self.redo.clear();
                if self.doc.model.node(self.cwd).is_none_or(|n| !n.dir) {
                    self.cwd = 2;
                }
                Ok(v)
            }
            Err(e) => {
                self.doc.model = before.model;
                Err(e)
            }
        }
    }

    /// What Undo would undo, Redo redo.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.what.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.what.as_str())
    }

    pub fn undo(&mut self) -> Option<String> {
        let s = self.undo.pop()?;
        let now = Snapshot {
            model: std::mem::replace(&mut self.doc.model, s.model),
            cwd: self.cwd,
            what: s.what.clone(),
        };
        self.cwd = s.cwd;
        self.redo.push(now);
        self.fix_cwd();
        Some(s.what)
    }

    pub fn redo(&mut self) -> Option<String> {
        let s = self.redo.pop()?;
        let now = Snapshot {
            model: std::mem::replace(&mut self.doc.model, s.model),
            cwd: self.cwd,
            what: s.what.clone(),
        };
        self.cwd = s.cwd;
        self.undo.push(now);
        self.fix_cwd();
        Some(s.what)
    }

    fn fix_cwd(&mut self) {
        if self.doc.model.node(self.cwd).is_none_or(|n| !n.dir) {
            self.cwd = 2;
        }
    }

    /// Save (see [`Document::save`]); the histories are emptied.
    pub fn save(&mut self, now_unix: u64) -> Result<mac_files::Saved, Error> {
        let cwd_path = self.doc.model.path(self.cwd);
        let saved = self.doc.save(now_unix)?;
        self.undo.clear();
        self.redo.clear();
        // The same folder, found again by name (IDs are kept, but be safe).
        let names: Vec<&str> = cwd_path.iter().map(String::as_str).collect();
        self.cwd = self
            .doc
            .model
            .lookup(&names)
            .filter(|n| n.dir)
            .map_or(2, |n| n.cnid);
        Ok(saved)
    }
}

pub struct HostView {
    pub dir: PathBuf,
}

pub enum Content {
    Empty,
    Image(Box<ImageView>),
    Host(HostView),
}

pub struct Pane {
    pub content: Content,
    pub browser: Browser,
    /// The rows last listed (sorted), for selection by position.
    pub rows: Vec<Row>,
}

impl Default for Pane {
    fn default() -> Pane {
        Pane {
            content: Content::Empty,
            browser: Browser::default(),
            rows: Vec::new(),
        }
    }
}

impl Pane {
    pub fn image(&self) -> Option<&ImageView> {
        match &self.content {
            Content::Image(v) => Some(v),
            _ => None,
        }
    }

    pub fn image_mut(&mut self) -> Option<&mut ImageView> {
        match &mut self.content {
            Content::Image(v) => Some(v),
            _ => None,
        }
    }

    pub fn host_dir(&self) -> Option<&Path> {
        match &self.content {
            Content::Host(h) => Some(&h.dir),
            _ => None,
        }
    }

    pub fn dirty(&self) -> bool {
        self.image().is_some_and(ImageView::dirty)
    }

    /// The image file shown, if any.
    pub fn image_path(&self) -> Option<&Path> {
        self.image().map(|v| v.doc.path.as_path())
    }

    /// The pane's title: volume name, file and a `*` for unsaved changes.
    pub fn title(&self) -> String {
        match &self.content {
            Content::Empty => "(nothing open)".into(),
            Content::Host(h) => format!("Folder: {}", h.dir.display()),
            Content::Image(v) => {
                // The file with its folder: two images of one name in
                // different folders must be told apart.
                let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
                let file = match v.doc.path.parent().and_then(name) {
                    Some(dir) => format!("{dir}/{}", name(&v.doc.path).unwrap_or_default()),
                    None => name(&v.doc.path).unwrap_or_default(),
                };
                let part = v
                    .doc
                    .partition
                    .as_ref()
                    .map(|p| format!(", partition {}", p.index))
                    .unwrap_or_default();
                format!(
                    "{}{} \u{2014} {file}{part}",
                    if v.dirty() { "*" } else { "" },
                    v.doc.model.name()
                )
            }
        }
    }

    /// Why the pane can't be changed, if it can't.
    pub fn read_only(&self) -> Option<String> {
        match &self.content {
            Content::Image(v) => v.doc.read_only.clone(),
            Content::Host(_) => None,
            Content::Empty => Some("nothing is open".into()),
        }
    }

    /// List the folder shown again (after a change or navigation).
    pub fn refresh(&mut self) -> Result<(), String> {
        let mut rows = match &self.content {
            Content::Empty => Vec::new(),
            Content::Image(v) => crate::browser::image_rows(&v.doc.model, v.cwd),
            Content::Host(h) => crate::browser::host_rows(&h.dir)
                .map_err(|e| format!("{}: {e}", h.dir.display()))?,
        };
        self.browser.sort_rows(&mut rows);
        self.browser.keep_listed(&rows);
        self.rows = rows;
        Ok(())
    }

    /// The path from the top (the volume, or the host folder's root) to the
    /// folder shown, for breadcrumbs.
    pub fn crumbs(&self) -> Vec<(String, Key)> {
        match &self.content {
            Content::Empty => Vec::new(),
            Content::Image(v) => {
                let m = &v.doc.model;
                let mut out = Vec::new();
                let mut at = v.cwd;
                while let Some(n) = m.node(at) {
                    out.push((n.name(), Key::Item(at)));
                    if at == 2 {
                        break;
                    }
                    at = n.parent;
                }
                out.reverse();
                out
            }
            Content::Host(h) => {
                let mut out: Vec<(String, Key)> = h
                    .dir
                    .ancestors()
                    .map(|p| {
                        let label = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| p.display().to_string());
                        (label, Key::Host(p.to_path_buf()))
                    })
                    .collect();
                out.reverse();
                out
            }
        }
    }

    /// Show folder `key` (a volume folder or a host directory).
    pub fn go(&mut self, key: &Key) -> bool {
        let ok = match (&mut self.content, key) {
            (Content::Image(v), Key::Item(id)) if v.doc.model.node(*id).is_some_and(|n| n.dir) => {
                v.cwd = *id;
                true
            }
            (Content::Host(h), Key::Host(p)) if p.is_dir() => {
                h.dir = p.clone();
                true
            }
            _ => false,
        };
        if ok {
            self.browser.clear();
            let _ = self.refresh();
        }
        ok
    }

    /// Up one folder.
    pub fn up(&mut self) -> bool {
        let parent = match &self.content {
            Content::Image(v) if v.cwd != 2 => v.doc.model.node(v.cwd).map(|n| Key::Item(n.parent)),
            Content::Host(h) => h.dir.parent().map(|p| Key::Host(p.to_path_buf())),
            _ => None,
        };
        parent.is_some_and(|k| self.go(&k))
    }

    /// The selected keys in list order.
    pub fn selection(&self) -> Vec<Key> {
        self.browser.selection(&self.rows)
    }

    /// The selected volume items' IDs.
    pub fn selected_ids(&self) -> Vec<u32> {
        self.selection()
            .into_iter()
            .filter_map(|k| match k {
                Key::Item(id) => Some(id),
                Key::Host(_) => None,
            })
            .collect()
    }

    /// The selected host paths.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection()
            .into_iter()
            .filter_map(|k| match k {
                Key::Host(p) => Some(p),
                Key::Item(_) => None,
            })
            .collect()
    }
}
