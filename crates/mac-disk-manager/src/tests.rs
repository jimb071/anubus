//! The disk manager driven as the window drives it: commands on real image
//! files (copy and move across panes, undo and redo, Get Info, partitions,
//! unsaved changes, drops), and the view drawn with clicks where its widgets
//! were.

use std::path::{Path, PathBuf};

use mac_core::macfile::{flags, MacFile};
use mac_files::{document, VolumeModel};

use crate::browser::Key;
use crate::manager::{After, Cmd, Dialog, Host, Manager};

/// File dialogs answered by the test.
#[derive(Default)]
struct Stub {
    image: Option<PathBuf>,
    folder: Option<PathBuf>,
    save: Option<PathBuf>,
    /// What the save dialog was asked to suggest (name, folder).
    suggested: Option<(String, Option<PathBuf>)>,
}

impl Host for Stub {
    fn pick_image(&mut self) -> Option<PathBuf> {
        self.image.clone()
    }
    fn pick_folder(&mut self, _title: &str) -> Option<PathBuf> {
        self.folder.clone()
    }
    fn save_file(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        self.suggested = Some((name.to_string(), dir.map(Path::to_path_buf)));
        self.save.clone()
    }

    fn save_image(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        self.suggested = Some((name.to_string(), dir.map(Path::to_path_buf)));
        self.save.clone()
    }
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mdm-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A floppy image file holding what `fill` puts in.
fn image(dir: &Path, name: &str, fill: impl FnOnce(&mut VolumeModel)) -> PathBuf {
    let path = dir.join(format!("{name}.dsk"));
    let mut m = VolumeModel::blank(name, 1440 * 1024).unwrap();
    fill(&mut m);
    document::create(&path, &m, 1_700_000_000).unwrap();
    path
}

fn file(name: &str, data: &[u8], rsrc: &[u8]) -> MacFile {
    let mut f = MacFile::new(
        &mac_core::hfs_read::to_mac_roman(name).unwrap(),
        *b"APPL",
        *b"GAME",
    );
    f.data = data.to_vec();
    f.rsrc = rsrc.to_vec();
    f
}

fn select(m: &mut Manager, p: usize, names: &[&str]) {
    let pane = &mut m.panes[p];
    pane.browser.clear();
    for n in names {
        let row = pane
            .rows
            .iter()
            .find(|r| r.name == *n)
            .unwrap_or_else(|| panic!("{n} listed"));
        pane.browser.selected.insert(row.key.clone());
    }
    m.active = p;
}

fn names(m: &Manager, p: usize) -> Vec<String> {
    m.panes[p].rows.iter().map(|r| r.name.clone()).collect()
}

#[test]
fn copy_and_move_across_panes_with_undo_and_save() {
    let dir = temp("across");
    let a = image(&dir, "Left", |m| {
        let g = m.make_folder(2, "Games", 1).unwrap();
        m.add_mac_file(g, file("Résumé™", b"data", b"rsrc"), 1)
            .unwrap();
        m.add_mac_file(2, file("Loose", b"x", b""), 1).unwrap();
    });
    let b = image(&dir, "Right", |_| {});
    let mut m = Manager::default();
    let mut h = Stub::default();
    m.run(Cmd::OpenPath(0, a.clone()), &mut h);
    m.run(Cmd::OpenPath(1, b.clone()), &mut h);
    assert_eq!(names(&m, 0), ["Games", "Loose"]);
    // The same image can't be open twice.
    m.run(Cmd::OpenPath(1, a.clone()), &mut h);
    assert!(matches!(m.dialog, Some(Dialog::Message(_))));
    m.run(Cmd::DialogOk, &mut h);
    assert!(m.panes[1]
        .image_path()
        .is_some_and(|p| p.ends_with("Right.dsk")));

    select(&mut m, 0, &["Games"]);
    m.run(Cmd::CopyAcross, &mut h);
    assert_eq!(names(&m, 1), ["Games"]);
    assert!(m.panes[1].dirty() && !m.panes[0].dirty());
    assert_eq!(m.title(), "* Anubus Disk Manager");
    m.run(Cmd::Undo(1), &mut h);
    assert!(names(&m, 1).is_empty());
    assert!(!m.panes[1].dirty(), "undone back to as saved");
    m.run(Cmd::Redo(1), &mut h);
    assert_eq!(names(&m, 1), ["Games"]);

    // Move the loose file: gone on the left, there on the right.
    select(&mut m, 0, &["Loose"]);
    m.run(Cmd::MoveAcross, &mut h);
    assert_eq!(names(&m, 0), ["Games"]);
    assert_eq!(names(&m, 1), ["Games", "Loose"]);
    // Saving the source first saves the destination first (its new files
    // are read from the source).
    m.run(Cmd::Save(0), &mut h);
    assert!(m.dialog.is_none(), "{}", m.status);
    assert!(!m.panes[0].dirty() && !m.panes[1].dirty());
    // Undo history ends at a save.
    m.run(Cmd::Undo(1), &mut h);
    assert!(m.status.contains("Nothing to undo"));

    // What the right disk holds now, from the file.
    let doc = mac_files::Document::open(&b, None).unwrap();
    let f = doc.model.lookup(&["Games", "Résumé™"]).unwrap();
    let disk = mac_core::hfs_read::open_file(&b).unwrap();
    assert_eq!(f.rsrc.read(&*disk).unwrap(), b"rsrc");
    assert_eq!(&f.creator(), b"GAME");
    let doc = mac_files::Document::open(&a, None).unwrap();
    assert!(doc.model.lookup(&["Loose"]).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn host_and_image_both_ways() {
    let dir = temp("host");
    let img = image(&dir, "Disk", |m| {
        m.add_mac_file(2, file("Forked", b"data", b"resources"), 1)
            .unwrap();
    });
    let host = dir.join("host");
    std::fs::create_dir_all(&host).unwrap();
    std::fs::write(host.join("notes.txt"), b"hello").unwrap();
    let mut m = Manager::default();
    let mut h = Stub {
        folder: Some(host.clone()),
        ..Stub::default()
    };
    m.run(Cmd::OpenPath(0, img.clone()), &mut h);
    m.run(Cmd::OpenFolder(1), &mut h);
    assert_eq!(names(&m, 1), ["notes.txt"]);
    // Image to host as MacBinary III.
    m.run(Cmd::SetEncoding(mac_files::Encoding::MacBinaryIII), &mut h);
    select(&mut m, 0, &["Forked"]);
    m.run(Cmd::CopyAcross, &mut h);
    assert_eq!(names(&m, 1), ["Forked.bin", "notes.txt"]);
    let mb = mac_core::macbinary::decode(&std::fs::read(host.join("Forked.bin")).unwrap(), false)
        .unwrap();
    assert_eq!((mb.version, mb.rsrc.as_slice()), (3, &b"resources"[..]));
    // Host to image, the .bin recognised.
    select(&mut m, 1, &["Forked.bin", "notes.txt"]);
    m.run(Cmd::CopyAcross, &mut h);
    assert_eq!(
        names(&m, 0),
        ["Forked", "Forked 2", "notes.txt"],
        "{}",
        m.status
    );
    let n = m.panes[0]
        .image()
        .unwrap()
        .doc
        .model
        .find(2, "notes.txt")
        .unwrap();
    assert_eq!(&n.file_type(), b"TEXT");
    // A drop onto the image pane copies in.
    std::fs::write(host.join("dropped.sit"), b"SIT").unwrap();
    m.run(Cmd::Drop(0, vec![host.join("dropped.sit")]), &mut h);
    assert!(names(&m, 0).contains(&"dropped.sit".to_string()));
    // The host pane isn't edited here.
    m.active = 1;
    m.run(Cmd::NewFolder, &mut h);
    assert!(matches!(m.dialog, Some(Dialog::Message(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn get_info_new_folder_rename_duplicate_delete() {
    let dir = temp("edit");
    let img = image(&dir, "Edit", |m| {
        m.add_mac_file(2, file("Doc", b"d", b""), 1).unwrap();
    });
    let mut m = Manager::default();
    let mut h = Stub::default();
    m.run(Cmd::OpenPath(0, img.clone()), &mut h);
    select(&mut m, 0, &["Doc"]);
    m.run(Cmd::Info, &mut h);
    let Some(Dialog::Info { edit, .. }) = &mut m.dialog else {
        panic!("Get Info");
    };
    edit.file_type = "TEXT".into();
    edit.creator = "R*ch".into();
    edit.info.set(flags::INVISIBLE, true);
    edit.info.set_label(3);
    edit.info.location = (40, 80);
    edit.info.locked = true;
    edit.modified = "1995-06-01 12:30".into();
    m.run(Cmd::DialogOk, &mut h);
    assert!(m.dialog.is_none(), "{}", m.status);
    let model = &m.panes[0].image().unwrap().doc.model;
    let id = model.find(2, "Doc").unwrap().cnid;
    let i = model.get_info(id).unwrap();
    assert_eq!(
        (i.file_type, i.creator, i.label(), i.location, i.locked),
        (*b"TEXT", *b"R*ch", 3, (40, 80), true)
    );
    assert!(i.has(flags::INVISIBLE));
    // A bad date keeps the dialog up.
    m.run(Cmd::Info, &mut h);
    if let Some(Dialog::Info { edit, .. }) = &mut m.dialog {
        edit.created = "yesterday".into();
    }
    m.run(Cmd::DialogOk, &mut h);
    assert!(matches!(m.dialog, Some(Dialog::Info { .. })));
    m.run(Cmd::DialogCancel, &mut h);

    m.run(Cmd::NewFolder, &mut h);
    if let Some(Dialog::Name { text, .. }) = &mut m.dialog {
        *text = "bad:name".into();
    }
    m.run(Cmd::DialogOk, &mut h);
    assert!(matches!(m.dialog, Some(Dialog::Name { .. })), "asked again");
    if let Some(Dialog::Name { text, .. }) = &mut m.dialog {
        *text = "Stuff".into();
    }
    m.run(Cmd::DialogOk, &mut h);
    select(&mut m, 0, &["Doc"]);
    m.run(Cmd::Rename, &mut h);
    if let Some(Dialog::Name { text, .. }) = &mut m.dialog {
        *text = "Letter".into();
    }
    m.run(Cmd::DialogOk, &mut h);
    select(&mut m, 0, &["Letter"]);
    m.run(Cmd::Duplicate, &mut h);
    assert_eq!(names(&m, 0), ["Stuff", "Letter", "Letter copy"]);
    select(&mut m, 0, &["Letter copy", "Stuff"]);
    m.run(Cmd::Delete, &mut h);
    m.run(Cmd::DialogOk, &mut h);
    assert_eq!(names(&m, 0), ["Letter"]);
    m.run(Cmd::Undo(0), &mut h);
    assert_eq!(names(&m, 0), ["Stuff", "Letter", "Letter copy"]);
    m.run(Cmd::Save(0), &mut h);
    let doc = mac_files::Document::open(&img, None).unwrap();
    let l = doc.model.find(2, "Letter").unwrap();
    let i = doc.model.get_info(l.cnid).unwrap();
    assert_eq!((i.file_type, i.locked, i.label()), (*b"TEXT", true, 3));
    assert_eq!(
        crate::browser::date_text(i64::from(i.modified) - 2_082_844_800),
        "1995-06-01 12:30"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn partitions_are_offered_and_read_only_volumes_say_so() {
    let dir = temp("parts");
    // Two HFS volumes behind a partition map.
    let vol = |name: &str| {
        let mut m = VolumeModel::blank(name, 800 * 1024).unwrap();
        m.make_folder(2, &format!("{name} folder"), 1).unwrap();
        let mut img = Vec::new();
        m.write(800 * 1024, 0, &Vec::<u8>::new(), &mut img).unwrap();
        img
    };
    let mut d = vec![0u8; 64 * 512];
    d[0..2].copy_from_slice(b"ER");
    d[2..4].copy_from_slice(&512u16.to_be_bytes());
    for (i, (name, start)) in [("First", 64u32), ("Second", 64 + 1600)].iter().enumerate() {
        let e = &mut d[512 * (1 + i)..512 * (2 + i)];
        e[0..2].copy_from_slice(b"PM");
        e[4..8].copy_from_slice(&2u32.to_be_bytes());
        e[8..12].copy_from_slice(&start.to_be_bytes());
        e[12..16].copy_from_slice(&1600u32.to_be_bytes());
        e[16..16 + name.len()].copy_from_slice(name.as_bytes());
        e[48..57].copy_from_slice(b"Apple_HFS");
    }
    d.extend(vol("First"));
    d.extend(vol("Second"));
    let path = dir.join("Two.hda");
    std::fs::write(&path, &d).unwrap();
    let mut m = Manager::default();
    let mut h = Stub {
        image: Some(path.clone()),
        ..Stub::default()
    };
    m.run(Cmd::OpenImage(0), &mut h);
    let Some(Dialog::Partition { parts, .. }) = &m.dialog else {
        panic!("a partition choice");
    };
    assert_eq!(
        parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["First", "Second"]
    );
    m.run(Cmd::DialogCancel, &mut h);
    m.run(Cmd::OpenPartition(0, path.clone(), 2), &mut h);
    assert_eq!(names(&m, 0), ["Second folder"]);
    assert!(m.panes[0].title().contains("partition 2"));
    // A CD image opens read-only and refuses changes.
    let iso = dir.join("Disc.iso");
    std::fs::copy(image(&dir, "Disc", |_| {}), &iso).unwrap();
    m.run(Cmd::OpenPath(1, iso), &mut h);
    assert!(m.panes[1].read_only().is_some());
    m.active = 1;
    m.run(Cmd::NewFolder, &mut h);
    assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("read-only")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unsaved_changes_are_asked_about() {
    let dir = temp("unsaved");
    let img = image(&dir, "U", |_| {});
    let mut m = Manager::default();
    let mut h = Stub::default();
    m.run(Cmd::OpenPath(0, img.clone()), &mut h);
    m.run(Cmd::NewFolder, &mut h);
    m.run(Cmd::DialogOk, &mut h);
    assert!(m.panes[0].dirty());
    // Close: asked; Cancel keeps it open.
    m.run(Cmd::Close(0), &mut h);
    assert!(matches!(
        m.dialog,
        Some(Dialog::Unsaved {
            pane: 0,
            then: After::Close(0)
        })
    ));
    m.run(Cmd::DialogCancel, &mut h);
    assert!(m.panes[0].image().is_some());
    // Quit: asked; Save saves and quits.
    m.run(Cmd::Quit, &mut h);
    assert!(matches!(
        m.dialog,
        Some(Dialog::Unsaved {
            then: After::Quit,
            ..
        })
    ));
    m.run(Cmd::DialogOk, &mut h);
    assert!(m.quit);
    let doc = mac_files::Document::open(&img, None).unwrap();
    assert!(doc.model.find(2, "untitled folder").is_some());
    // Don't Save on close drops the change.
    let mut m = Manager::default();
    m.run(Cmd::OpenPath(0, img.clone()), &mut h);
    m.run(Cmd::NewFolder, &mut h);
    m.run(Cmd::DialogOk, &mut h);
    m.run(Cmd::Close(0), &mut h);
    m.run(Cmd::Discard, &mut h);
    assert!(m.panes[0].image().is_none());
    let doc = mac_files::Document::open(&img, None).unwrap();
    assert!(doc.model.find(2, "untitled folder 2").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A StuffIt archive made here (a game's folder, as the archives on the
/// games floppies hold: an application with both forks and a data file),
/// LZW-packed. The real StuffIt 5 and Arsenic archives are expanded by
/// `mac_core::stuffit`'s and `archive`'s tests when they are present.
fn game_archive() -> Vec<u8> {
    use mac_core::sit_write::{write, Entry, Method};
    let mut app = MacFile::new(b"Generated Game", *b"APPL", *b"GAME");
    app.data = b"Generated Game ".repeat(2000);
    app.rsrc = (0..20_000u32).map(|i| (i % 251) as u8).collect();
    let mut levels = MacFile::new(b"Levels", *b"LEVL", *b"GAME");
    levels.data = vec![3; 5000];
    let folder = MacFile {
        name: b"Generated Game 1.0".to_vec(),
        ..MacFile::default()
    };
    write(
        &[Entry::Folder(
            folder,
            vec![Entry::File(app), Entry::File(levels)],
        )],
        Method::Lzw,
    )
    .unwrap()
}

#[test]
fn an_archive_expands_into_a_new_image_in_the_other_pane() {
    let bytes = game_archive();
    let dir = temp("expand");
    let img = image(&dir, "Arch", |m| {
        let mut f = MacFile::new(b"Game.SIT", *b"SIT!", *b"SIT!");
        f.data = bytes;
        m.add_mac_file(2, f, 1).unwrap();
    });
    let out = dir.join("Game.dsk");
    let mut m = Manager::default();
    let mut h = Stub {
        save: Some(out.clone()),
        ..Stub::default()
    };
    m.run(Cmd::OpenPath(0, img), &mut h);
    let key = m.panes[0].rows[0].key.clone();
    assert!(m.panes[0].rows[0].archive);
    m.run(Cmd::Expand(0, key.clone()), &mut h);
    assert_eq!(m.panes[1].image_path(), Some(out.as_path()), "{}", m.status);
    // The archive's one folder is the volume.
    assert_eq!(names(&m, 1), ["Generated Game", "Levels"]);
    // Suggested beside the archive's disk, under a name free there.
    assert_eq!(
        h.suggested,
        Some(("Game.dsk".to_string(), Some(dir.clone())))
    );
    // Again: that name is taken now, and saving over an image a pane has
    // open (here the new one, in the right pane) is refused.
    m.run(Cmd::Expand(0, key.clone()), &mut h);
    assert_eq!(
        h.suggested.as_ref().map(|s| s.0.as_str()),
        Some("Game-expanded.dsk")
    );
    assert!(
        matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("is open in the right pane")),
        "{}",
        m.status
    );
    m.run(Cmd::DialogOk, &mut h);
    let arch = m.panes[0].image_path().unwrap().to_path_buf();
    let before = std::fs::read(&arch).unwrap();
    h.save = Some(arch.clone());
    m.run(Cmd::Expand(0, key), &mut h);
    assert!(
        matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("is open in the left pane"))
    );
    assert_eq!(
        std::fs::read(&arch).unwrap(),
        before,
        "the archive's own disk left alone"
    );
    assert!(m.panes[0].title().contains(&format!(
        "{}/Arch.dsk",
        dir.file_name().unwrap().to_string_lossy()
    )));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The view drawn by the software renderer, with real clicks.
mod ui {
    use super::*;

    struct Screen {
        ctx: egui::Context,
        textures: mac_ui::soft::Textures,
        time: f64,
    }

    impl Screen {
        fn new() -> Screen {
            Screen {
                ctx: egui::Context::default(),
                textures: Default::default(),
                time: 0.0,
            }
        }

        /// One frame with `events`; returns the commands.
        fn frame(&mut self, m: &mut Manager, events: Vec<egui::Event>) -> Vec<Cmd> {
            let (w, h) = (1200u32, 760u32);
            self.time += 0.1;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut buf = vec![0u32; (w * h) as usize];
            let mut out = Vec::new();
            crate::clear_rects();
            mac_ui::soft::render(&self.ctx, raw, &mut self.textures, &mut buf, (w, h), |ui| {
                crate::view::show(ui, m, &mut out);
            });
            assert!(buf.iter().any(|&p| p != 0), "something was drawn");
            out
        }

        /// Click the middle of widget `key`: returns the commands.
        fn click(&mut self, m: &mut Manager, key: &str) -> Vec<Cmd> {
            let at = crate::widget_at(key)
                .unwrap_or_else(|| panic!("{key} was drawn"))
                .center();
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(m, vec![egui::Event::PointerMoved(at)]);
            self.frame(m, vec![press(true)]);
            let out = self.frame(m, vec![press(false)]);
            self.frame(m, vec![]);
            out
        }
    }

    #[test]
    fn clicks_select_rows_and_reach_the_commands() {
        let dir = temp("ui");
        let img = image(&dir, "View", |m| {
            m.make_folder(2, "Folder", 1).unwrap();
            m.add_mac_file(2, file("Game", b"g", b"r"), 1).unwrap();
        });
        let mut m = Manager::default();
        let mut h = Stub::default();
        m.run(Cmd::OpenPath(0, img), &mut h);
        let mut s = Screen::new();
        s.frame(&mut m, vec![]);
        // The second row is "Game": a click selects it.
        let out = s.click(&mut m, "p0.row.1");
        assert!(out.contains(&Cmd::Activate(0)), "{out:?}");
        assert_eq!(m.panes[0].selection(), [m.panes[0].rows[1].key.clone()]);
        // The toolbar's Get Info is enabled now and asks for it.
        let out = s.click(&mut m, "cmd.info");
        assert_eq!(out, [Cmd::Info]);
        for c in out {
            m.run(c, &mut h);
        }
        assert!(matches!(m.dialog, Some(Dialog::Info { .. })));
        // A new window measures itself in its first frame, then settles.
        s.frame(&mut m, vec![]);
        s.frame(&mut m, vec![]);
        // The dialog's Invisible box and OK.
        s.click(&mut m, &format!("info.flag.{:04X}", flags::INVISIBLE));
        let out = s.click(&mut m, "dlg.ok");
        assert_eq!(out, [Cmd::DialogOk]);
        for c in out {
            m.run(c, &mut h);
        }
        let model = &m.panes[0].image().unwrap().doc.model;
        let id = model.find(2, "Game").unwrap().cnid;
        assert!(model.get_info(id).unwrap().has(flags::INVISIBLE));
        // A column header sorts.
        s.frame(&mut m, vec![]);
        let out = s.click(&mut m, "p0.sort.Size");
        assert!(out.contains(&Cmd::Activate(0)));
        assert!(m.panes[0].browser.sort == crate::browser::Column::Size);
        // The Undo button undoes the Get Info.
        let out = s.click(&mut m, "p0.undo");
        assert_eq!(out, [Cmd::Undo(0)]);
        for c in out {
            m.run(c, &mut h);
        }
        let model = &m.panes[0].image().unwrap().doc.model;
        assert!(!model.get_info(id).unwrap().has(flags::INVISIBLE));
        // Double-clicking the folder goes into it.
        s.frame(&mut m, vec![]);
        let at = crate::widget_at("p0.row.0").unwrap().center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        s.frame(&mut m, vec![egui::Event::PointerMoved(at)]);
        let mut out = Vec::new();
        for p in [true, false, true, false] {
            out.extend(s.frame(&mut m, vec![press(p)]));
        }
        assert!(
            out.iter().any(|c| matches!(c, Cmd::Open(0, Key::Item(_)))),
            "{out:?}"
        );
        for c in out {
            m.run(c, &mut h);
        }
        assert_eq!(m.panes[0].crumbs().len(), 2, "inside Folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_inspector_window_draws_and_clicks() {
        let dir = temp("ui-inspect");
        let img = picture_disk(&dir);
        let mut m = Manager::default();
        let mut h = Stub::default();
        m.run(Cmd::OpenPath(0, img), &mut h);
        select(&mut m, 0, &["Painter"]);
        let mut s = Screen::new();
        s.frame(&mut m, vec![]);
        let out = s.click(&mut m, "cmd.preview");
        assert_eq!(out, [Cmd::Preview]);
        for c in out {
            m.run(c, &mut h);
        }
        s.frame(&mut m, vec![]);
        s.frame(&mut m, vec![]);
        // An application has no Picture tab: the Resources tab opens on its
        // first picture resource, drawn above its hex.
        assert_eq!(m.inspector.as_ref().unwrap().picked(), Some(0));
        let pic = crate::widget_at("ins.picture").expect("the icon is drawn");
        let first = crate::widget_at("hex.res.0").expect("its hex");
        assert!(first.top() > pic.bottom(), "{pic:?} {first:?}");
        // Hex lines are one line each, of one width, short or full, and
        // stacked a line apart (the icon is 256 bytes: 16 lines).
        let row = crate::widget_at("hex.res.1").unwrap();
        assert!((row.top() - first.top() - first.height()).abs() < 4.0);
        assert!(first.height() < 20.0, "one line: {first:?}");
        // The STR resource: no picture, its hex only, the short line as wide
        // as a full one.
        s.click(&mut m, "ins.res.2");
        s.frame(&mut m, vec![]);
        assert!(crate::widget_at("ins.picture").is_none());
        let short = crate::widget_at("hex.res.0").unwrap();
        assert!((short.width() - first.width()).abs() < 0.5);
        assert!(short.height() < 20.0);
        // Pictures only hides it; the PICT is drawn when picked.
        s.click(&mut m, "ins.only");
        s.frame(&mut m, vec![]);
        assert!(crate::widget_at("ins.res.2").is_none());
        s.click(&mut m, "ins.res.1");
        s.frame(&mut m, vec![]);
        assert!(crate::widget_at("ins.picture").is_some(), "the PICT");
        s.click(&mut m, "ins.res.0");
        s.frame(&mut m, vec![]);
        // 8x zoom, then Export PNG asks to save.
        s.click(&mut m, "ins.zoom.8");
        let pic = crate::widget_at("ins.picture").unwrap();
        assert!((pic.width() - 256.0).abs() < 1.0, "{pic:?}");
        let out = s.click(&mut m, "ins.png");
        let saved: Vec<&str> = out
            .iter()
            .filter_map(|c| match c {
                Cmd::SavePng(name, png) if png.starts_with(b"\x89PNG") => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(saved, ["Painter ICN# 128.png"]);
        // The hex tab, then Close.
        s.click(&mut m, "ins.tab.Rsrc");
        let out = s.click(&mut m, "ins.close");
        assert_eq!(out, [Cmd::CloseInspector]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The toolbar's Convert to Sparse... asks for the image pane's
    /// conversion; while it runs, the progress window shows with Cancel.
    #[test]
    fn convert_to_sparse_is_on_the_toolbar_and_shows_its_progress() {
        let dir = temp("ui-sparse");
        let raw = image(&dir, "Flat", |_| {});
        let mut m = Manager::default();
        let mut h = Stub {
            save: Some(dir.join("Flat.sparse.hda")),
            ..Stub::default()
        };
        m.run(Cmd::OpenPath(0, raw.clone()), &mut h);
        let mut s = Screen::new();
        s.frame(&mut m, vec![]);
        let out = s.click(&mut m, "cmd.sparse");
        assert_eq!(out, [Cmd::ConvertToSparse(0)]);
        for c in out {
            m.run(c, &mut h);
        }
        assert!(m.job.is_some(), "{}", m.status);
        // Drawn while it runs: the progress window and its Cancel.
        let job = m.job.take().unwrap();
        let src = job.src.clone();
        m.job = Some(job);
        assert_eq!(src, raw);
        s.frame(&mut m, vec![]);
        if m.job.is_some() {
            assert!(crate::widget_at("job.cancel").is_some());
        }
        m.wait_job();
        s.frame(&mut m, vec![]);
        assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("sparse image")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The toolbar's Extract ROM... asks for an updater; one that builds
    /// the ROM of several machines asks which, by name, and the one picked
    /// is built, checked and saved where the save dialog says.
    #[test]
    fn extract_rom_asks_for_the_machine_and_saves_its_rom() {
        let dir = mac_core::fixtures::ScratchDir::new("ui-rom");
        let fw = dir.join("firmware");
        let file = mac_core::fw_update::synthetic_binary(&["Alpha", "Beta"]);
        std::fs::write(&fw, &file).unwrap();
        let out = dir.join("out.rom");
        let mut m = Manager::default();
        let mut h = Stub {
            image: Some(fw.clone()),
            save: Some(out.clone()),
            ..Stub::default()
        };
        let mut s = Screen::new();
        s.frame(&mut m, vec![]);
        let cmds = s.click(&mut m, "cmd.extractrom");
        assert_eq!(cmds, [Cmd::ExtractRom]);
        for c in cmds {
            m.run(c, &mut h);
        }
        assert!(
            matches!(&m.dialog, Some(Dialog::RomModel { models, choice: 0, .. }) if models == &["Alpha", "Beta"]),
            "{}",
            m.status
        );
        assert!(!out.exists(), "nothing written before the choice");
        // The window settles in its place over two frames.
        s.frame(&mut m, vec![]);
        s.frame(&mut m, vec![]);
        s.click(&mut m, "dlg.rom.1");
        s.frame(&mut m, vec![]);
        assert!(matches!(
            &m.dialog,
            Some(Dialog::RomModel { choice: 1, .. })
        ));
        let cmds = s.click(&mut m, "dlg.ok");
        assert_eq!(cmds, [Cmd::DialogOk]);
        for c in cmds {
            m.run(c, &mut h);
        }
        let want = mac_core::fw_update::binary_rom(&file, Some("Beta")).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), want.rom, "Beta's ROM");
        let crc = mac_core::rom_db::crc32(&want.rom);
        assert_eq!(
            h.suggested,
            Some((
                format!("Beta_{crc:08X}.rom"),
                Some(dir.path().to_path_buf())
            ))
        );
        let Some(Dialog::Message(text)) = &m.dialog else {
            panic!("{}", m.status);
        };
        assert!(text.starts_with("BootROM for Beta"), "{text}");
        assert!(text.contains(&format!("CRC32 {crc:08X}")), "{text}");
        assert!(text.contains(": verified"), "{text}");
        assert!(text.contains("written to"), "{text}");
        s.frame(&mut m, vec![]);
        assert!(crate::widget_at("dlg.ok").is_some(), "the result is shown");
    }

    #[test]
    fn the_new_image_dialog_draws_and_clicks() {
        let dir = temp("ui-new");
        let mut m = Manager::default();
        let mut h = Stub {
            save: Some(dir.join("Untitled.hda")),
            ..Stub::default()
        };
        let mut s = Screen::new();
        s.frame(&mut m, vec![]);
        let out = s.click(&mut m, "cmd.newimage");
        assert_eq!(out, [Cmd::NewImage(0)]);
        for c in out {
            m.run(c, &mut h);
        }
        s.frame(&mut m, vec![]);
        s.frame(&mut m, vec![]);
        // A floppy shows the format choice; a hard disk the driver.
        assert!(crate::widget_at("dlg.new.dc42").is_some());
        assert!(crate::widget_at("dlg.new.driver").is_none());
        // 400K asks for the file system: MFS unless HFS is chosen.
        assert!(crate::widget_at("dlg.new.mfs").is_none());
        s.click(&mut m, "dlg.new.kind.0");
        s.frame(&mut m, vec![]);
        let kind = |m: &Manager| match &m.dialog {
            Some(Dialog::NewImage(n)) => n.kind,
            _ => panic!("the dialog"),
        };
        assert_eq!(kind(&m), mac_files::blank::Kind::Floppy400);
        s.click(&mut m, "dlg.new.hfs");
        assert_eq!(kind(&m), mac_files::blank::Kind::Floppy400Hfs);
        s.click(&mut m, "dlg.new.mfs");
        assert_eq!(kind(&m), mac_files::blank::Kind::Floppy400);
        // The 20 MB preset (the fourth).
        s.click(&mut m, "dlg.new.kind.3");
        s.frame(&mut m, vec![]);
        assert!(crate::widget_at("dlg.new.dc42").is_none());
        assert!(crate::widget_at("dlg.new.driver").is_some());
        let Some(Dialog::NewImage(n)) = &m.dialog else {
            panic!("the dialog");
        };
        assert_eq!(n.kind, mac_files::blank::Kind::HardDisk(20));
        let out = s.click(&mut m, "dlg.ok");
        assert_eq!(out, [Cmd::DialogOk]);
        for c in out {
            m.run(c, &mut h);
        }
        assert!(m.dialog.is_none(), "{}", m.status);
        assert_eq!(
            m.panes[0].image_path(),
            Some(dir.join("Untitled.hda").as_path())
        );
        s.frame(&mut m, vec![]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn text_files_are_shown() {
    let dir = temp("text");
    let img = image(&dir, "Text", |m| {
        let mut f = MacFile::new(b"Read Me", *b"TEXT", *b"R*ch");
        f.data = b"Caf\x8E\xAA\rSecond line\r".to_vec();
        m.add_mac_file(2, f, 1).unwrap();
        m.add_mac_file(2, file("Game", b"x", b""), 1).unwrap();
    });
    let host = dir.join("host");
    std::fs::create_dir_all(&host).unwrap();
    std::fs::write(host.join("notes.txt"), "naïve\r\nok".as_bytes()).unwrap();
    let mut m = Manager::default();
    let mut h = Stub::default();
    m.run(Cmd::OpenPath(0, img), &mut h);
    m.run(Cmd::OpenPath(1, host), &mut h);
    let readme = m.panes[0]
        .rows
        .iter()
        .find(|r| r.name == "Read Me")
        .unwrap();
    assert!(readme.text);
    assert!(
        !m.panes[0]
            .rows
            .iter()
            .find(|r| r.name == "Game")
            .unwrap()
            .text
    );
    // A double-click on a text file shows it.
    let key = readme.key.clone();
    select(&mut m, 0, &["Read Me"]);
    m.run(Cmd::Open(0, key), &mut h);
    let ins = m.inspector.as_ref().expect("the inspector");
    assert_eq!(ins.tab(), crate::inspect::Tab::Text);
    assert_eq!(
        (ins.title.as_str(), ins.text()),
        ("Read Me", Some("Café™\nSecond line\n"))
    );
    m.run(Cmd::CloseInspector, &mut h);
    assert!(m.inspector.is_none());
    // A host file, UTF-8.
    select(&mut m, 1, &["notes.txt"]);
    m.run(Cmd::View, &mut h);
    assert_eq!(
        m.inspector.as_ref().and_then(|i| i.text()),
        Some("naïve\nok")
    );
    // Something that isn't one file.
    m.run(Cmd::CloseInspector, &mut h);
    m.panes[1].browser.clear();
    m.run(Cmd::View, &mut h);
    assert!(matches!(&m.dialog, Some(Dialog::Message(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stage 4 in the app: an archive made from a disk's folder goes into the
/// other pane (a disk, then a host folder, wrapped), is extracted there,
/// and an archive on the host is extracted onto a disk with undo.
#[test]
fn archive_and_extract_across_panes() {
    let dir = temp("sit");
    let a = image(&dir, "Src", |m| {
        let g = m.make_folder(2, "Jeux", 1).unwrap();
        m.add_mac_file(g, file("Résumé™", &b"data ".repeat(500), b"rsrc"), 1)
            .unwrap();
    });
    let b = image(&dir, "Dst", |_| {});
    let host = dir.join("host");
    std::fs::create_dir_all(&host).unwrap();
    let mut m = Manager::default();
    let mut h = Stub::default();
    m.run(Cmd::OpenPath(0, a.clone()), &mut h);
    m.run(Cmd::OpenPath(1, b.clone()), &mut h);
    // Archive the folder into the other disk.
    select(&mut m, 0, &["Jeux"]);
    m.run(Cmd::Archive, &mut h);
    let Some(Dialog::Archive { stem, .. }) = &m.dialog else {
        panic!("the archive dialog");
    };
    assert_eq!(stem, "Jeux");
    m.run(Cmd::DialogOk, &mut h);
    assert_eq!(names(&m, 1), ["Jeux.sit"], "{}", m.status);
    let sit = m.panes[1]
        .image()
        .unwrap()
        .doc
        .model
        .find(2, "Jeux.sit")
        .unwrap();
    assert_eq!((&sit.file_type(), &sit.creator()), (b"SIT!", b"SIT!"));
    // Extract it right there, then undo.
    let key = m.panes[1].rows[0].key.clone();
    m.run(Cmd::Extract(1, key.clone(), false), &mut h);
    assert_eq!(names(&m, 1), ["Jeux", "Jeux.sit"]);
    let r = m.panes[1]
        .image()
        .unwrap()
        .doc
        .model
        .lookup(&["Jeux", "Résumé™"])
        .unwrap()
        .clone();
    assert_eq!(r.rsrc.read(&Vec::<u8>::new()).unwrap(), b"rsrc");
    m.run(Cmd::Undo(1), &mut h);
    assert_eq!(names(&m, 1), ["Jeux.sit"]);
    // Now a host folder on the right: the archive goes there as .sit.hqx.
    m.run(Cmd::Save(1), &mut h);
    m.run(Cmd::OpenPath(1, host.clone()), &mut h);
    select(&mut m, 0, &["Jeux"]);
    m.run(Cmd::Archive, &mut h);
    if let Some(Dialog::Archive { wrap, lzw, .. }) = &mut m.dialog {
        *wrap = mac_core::archive::Wrap::BinHex;
        *lzw = false;
    }
    m.run(Cmd::DialogOk, &mut h);
    assert_eq!(names(&m, 1), ["Jeux.sit.hqx"], "{}", m.status);
    // Extract the host's .hqx onto the left disk (the other pane of 1).
    let key = m.panes[1].rows[0].key.clone();
    m.run(Cmd::Extract(1, key, true), &mut h);
    assert_eq!(names(&m, 0), ["Jeux", "Jeux 2"], "{}", m.status);
    let r = m.panes[0]
        .image()
        .unwrap()
        .doc
        .model
        .lookup(&["Jeux 2", "Résumé™"])
        .unwrap();
    assert_eq!((r.data.len(), r.file_type()), (2500, *b"APPL"));
    // And with nothing in the other pane, the save dialog decides.
    m.run(Cmd::Close(1), &mut h);
    h.save = Some(dir.join("Saved.sit"));
    select(&mut m, 0, &["Jeux"]);
    m.run(Cmd::Archive, &mut h);
    m.run(Cmd::DialogOk, &mut h);
    assert_eq!(h.suggested.as_ref().map(|s| s.0.as_str()), Some("Jeux.sit"));
    let items = mac_core::archive::items(&std::fs::read(dir.join("Saved.sit")).unwrap()).unwrap();
    assert_eq!(items.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file with icon and PICT resources, and a MacPaint document.
fn picture_disk(dir: &Path) -> PathBuf {
    use mac_files::resource::{build, Resource};
    let mut icn = vec![0u8; 256];
    icn[0] = 0xFF;
    icn[128..].fill(0xFF);
    // A version 1 PICT: 16 x 2, the first pixel black.
    let mut pict = vec![0, 0, 0, 0, 0, 0, 0, 2, 0, 16, 0x11, 0x01, 0x90, 0, 2];
    for r in [[0u16, 0, 2, 16]; 3] {
        for v in r {
            pict.extend_from_slice(&v.to_be_bytes());
        }
    }
    pict.extend_from_slice(&[0, 0, 0x80, 0, 0, 0, 0xFF]);
    let res = |kind: &[u8; 4], id: i16, data: Vec<u8>| Resource {
        kind: *kind,
        id,
        name: None,
        attrs: 0,
        data,
    };
    let rsrc = build(&[
        res(b"ICN#", 128, icn),
        res(b"PICT", 200, pict),
        res(b"STR ", 1, b"\x05Hello".to_vec()),
    ]);
    // MacPaint: a header, then 720 literal rows of 72 bytes.
    let mut paint = vec![0u8; 512];
    for y in 0..720 {
        paint.push(71);
        paint.extend(std::iter::repeat_n(if y < 4 { 0xFF } else { 0 }, 72));
    }
    image(dir, "Pics", |m| {
        let mut app = MacFile::new(b"Painter", *b"APPL", *b"PNTR");
        app.data = b"code".to_vec();
        app.rsrc = rsrc;
        m.add_mac_file(2, app, 1).unwrap();
        let mut doc = MacFile::new(b"Sketch", *b"PNTG", *b"MPNT");
        doc.data = paint;
        m.add_mac_file(2, doc, 1).unwrap();
    })
}

#[test]
fn the_inspector_shows_pictures_resources_and_exports_png() {
    let dir = temp("inspect");
    let img = picture_disk(&dir);
    let mut m = Manager::default();
    let mut h = Stub {
        save: Some(dir.join("out.png")),
        ..Stub::default()
    };
    m.run(Cmd::OpenPath(0, img), &mut h);
    // A double-click on the MacPaint document shows the picture.
    let sketch = m.panes[0]
        .rows
        .iter()
        .find(|r| r.name == "Sketch")
        .unwrap()
        .clone();
    assert!(sketch.picture);
    select(&mut m, 0, &["Sketch"]);
    m.run(Cmd::Open(0, sketch.key), &mut h);
    let ins = m.inspector.as_ref().expect("the inspector");
    assert_eq!(ins.tab(), crate::inspect::Tab::Picture);
    let Some(Ok((p, _))) = ins.picture(false) else {
        panic!("a picture");
    };
    assert_eq!(
        (p.width, p.height, p.get(0, 0), p.get(0, 10)),
        (576, 720, [0, 0, 0, 255], [255; 4])
    );
    // Export PNG goes through the save dialog.
    let (name, png) = ins.png(false).unwrap();
    assert_eq!(name, "Sketch.png");
    m.run(Cmd::SavePng(name, png.clone()), &mut h);
    assert_eq!(std::fs::read(dir.join("out.png")).unwrap(), png);
    assert_eq!(
        h.suggested.as_ref().map(|s| s.0.as_str()),
        Some("Sketch.png")
    );
    // The application: its resources, an icon and a PICT among them.
    select(&mut m, 0, &["Painter"]);
    m.run(Cmd::Preview, &mut h);
    let ins = m.inspector.as_mut().unwrap();
    assert_eq!(ins.tab(), crate::inspect::Tab::Resources);
    assert_eq!(
        ins.tabs(),
        [
            crate::inspect::Tab::Resources,
            crate::inspect::Tab::Data,
            crate::inspect::Tab::Rsrc
        ]
    );
    let kinds: Vec<String> = ins
        .resources()
        .unwrap()
        .iter()
        .map(|r| r.kind_text())
        .collect();
    assert_eq!(kinds, ["ICN#", "PICT", "STR "]);
    ins.pick(0);
    let Some(Ok((icon, _))) = ins.picture(true) else {
        panic!("the icon");
    };
    assert_eq!(
        (icon.width, icon.get(0, 0), icon.get(8, 0)),
        (32, [0, 0, 0, 255], [255; 4])
    );
    assert_eq!(ins.png(true).unwrap().0, "Painter ICN# 128.png");
    ins.pick(1);
    let Some(Ok((pict, _))) = ins.picture(true) else {
        panic!("the PICT");
    };
    assert_eq!(
        (pict.width, pict.height, pict.get(0, 0)),
        (16, 2, [0, 0, 0, 255])
    );
    ins.pick(2);
    assert!(ins.picture(true).is_none(), "STR is no picture");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn new_images_are_made_and_opened() {
    use mac_files::blank::{FloppyFormat, Kind};
    let dir = temp("new");
    let mut m = Manager::default();
    let mut h = Stub::default();
    m.run(Cmd::NewImage(1), &mut h);
    let Some(Dialog::NewImage(n)) = &mut m.dialog else {
        panic!("the New Disk Image dialog");
    };
    n.name = "Game Disk".into();
    n.kind = Kind::Floppy800;
    n.floppy = FloppyFormat::DiskCopy42;
    // Cancelled save dialog: the dialog stays.
    m.run(Cmd::DialogOk, &mut h);
    assert!(matches!(m.dialog, Some(Dialog::NewImage(_))));
    let made = dir.join("Game Disk.image");
    h.save = Some(made.clone());
    m.run(Cmd::DialogOk, &mut h);
    assert_eq!(h.suggested.as_ref().unwrap().0, "Game Disk.image");
    assert!(m.dialog.is_none(), "{}", m.status);
    assert_eq!(m.panes[1].image_path(), Some(made.as_path()));
    assert_eq!(m.active, 1);
    assert!(m.status.starts_with("Made 800K floppy"), "{}", m.status);
    let doc = &m.panes[1].image().unwrap().doc;
    assert_eq!(
        (doc.model.name(), doc.container),
        ("Game Disk".to_string(), mac_files::Container::DiskCopy42)
    );
    // Copy a file into it and save.
    let src = image(&dir, "Src", |v| {
        v.add_mac_file(2, file("Game", b"code", b"rsrc"), 1)
            .unwrap();
    });
    m.run(Cmd::OpenPath(0, src), &mut h);
    select(&mut m, 0, &["Game"]);
    m.run(Cmd::CopyAcross, &mut h);
    m.run(Cmd::Save(1), &mut h);
    let again = mac_files::Document::open(&made, None).unwrap();
    assert!(again.model.find(2, "Game").is_some());
    // A file that exists is never replaced; the dialog stays up.
    m.run(Cmd::NewImage(0), &mut h);
    m.run(Cmd::DialogOk, &mut h);
    assert!(matches!(m.dialog, Some(Dialog::NewImage(_))));
    assert!(
        m.status.contains("exists") || m.status.contains("is open"),
        "{}",
        m.status
    );
    // A custom-sized hard disk, with a driver taken from a file.
    let drv = dir.join("driver.bin");
    std::fs::write(&drv, vec![0x4E; 5000]).unwrap();
    h.image = Some(drv);
    m.run(Cmd::NewImageDriver(true), &mut h);
    let Some(Dialog::NewImage(n)) = &mut m.dialog else {
        panic!("still up");
    };
    assert_eq!(n.driver.as_ref().map(|d| d.1.len()), Some(5000));
    n.custom = true;
    n.custom_mb = "lots".into();
    n.name = "Work".into();
    m.run(Cmd::DialogOk, &mut h);
    assert!(m.status.contains("not a size"), "{}", m.status);
    let Some(Dialog::NewImage(n)) = &mut m.dialog else {
        panic!("still up");
    };
    n.custom_mb = "30".into();
    let hda = dir.join("Work.hda");
    h.save = Some(hda.clone());
    m.run(Cmd::DialogOk, &mut h);
    assert!(m.dialog.is_none(), "{}", m.status);
    assert_eq!(m.panes[0].image_path(), Some(hda.as_path()));
    let parts = mac_files::partitions(&hda).unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[2].len, 30 << 20);
    assert_eq!(
        mac_files::blank::driver_from_file(&hda).unwrap(),
        vec![0x4E; 5000]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// An Apple-partitioned hybrid CD: the map in the ISO system area, the ISO
/// volume, then the HFS partition.
fn hybrid_cd(path: &Path) {
    use mac_core::iso9660::{build, Options};
    let tree = mac_core::hfs_tree::TreeDir {
        name: String::new(),
        files: vec![mac_core::hfs_tree::TreeFile {
            name: "Read Me".into(),
            file_type: *b"TEXT",
            data: b"both sides".to_vec(),
            ..Default::default()
        }],
        dirs: Vec::new(),
    };
    let hfs = mac_core::hfs_tree::build_tree("Mac Side", &tree, 800 * 1024, 0).unwrap();
    let opts = Options {
        rock_ridge: true,
        joliet: true,
        apple: false,
    };
    let len = build("PC SIDE", &tree, opts, &[]).len();
    let mut map = vec![0u8; 3 * 512];
    map[0..2].copy_from_slice(b"ER");
    map[2..4].copy_from_slice(&512u16.to_be_bytes());
    for (i, (start, blocks, kind)) in [
        (1u32, 2u32, "Apple_partition_map"),
        ((len / 512) as u32, (hfs.len() / 512) as u32, "Apple_HFS"),
    ]
    .into_iter()
    .enumerate()
    {
        let e = &mut map[512 * (1 + i)..512 * (2 + i)];
        e[0..2].copy_from_slice(b"PM");
        e[4..8].copy_from_slice(&2u32.to_be_bytes());
        e[8..12].copy_from_slice(&start.to_be_bytes());
        e[12..16].copy_from_slice(&blocks.to_be_bytes());
        e[48..48 + kind.len()].copy_from_slice(kind.as_bytes());
        e[84..88].copy_from_slice(&blocks.to_be_bytes());
    }
    let mut img = build("PC SIDE", &tree, opts, &map);
    img.extend_from_slice(&hfs);
    std::fs::write(path, img).unwrap();
}

#[test]
fn a_hybrid_cd_shows_either_side_and_ndif_images_open() {
    let dir = temp("hybrid");
    let cd = dir.join("hybrid.iso");
    hybrid_cd(&cd);
    let mut m = Manager::default();
    let mut h = Stub::default();
    // Two volumes: which one?
    m.run(Cmd::OpenPath(0, cd.clone()), &mut h);
    let Some(Dialog::Partition { parts, .. }) = &m.dialog else {
        panic!("the volume chooser: {}", m.status);
    };
    assert!(parts[0].kind == "Apple_HFS" && parts[1].is_iso());
    m.run(Cmd::DialogCancel, &mut h);
    m.run(
        Cmd::OpenPartition(0, cd.clone(), mac_core::partition::ISO_INDEX),
        &mut h,
    );
    let doc = &m.panes[0].image().unwrap().doc;
    assert_eq!(doc.model.format, mac_core::hfs_read::Format::Iso9660);
    assert!(doc.read_only.is_some());
    assert!(m.panes[0].rows.iter().any(|r| r.name == "Read Me"));
    // Volume... offers the other side.
    m.run(Cmd::ChooseVolume(0), &mut h);
    let Some(Dialog::Partition { parts, .. }) = &m.dialog else {
        panic!("the volume chooser");
    };
    let hfs = parts[0].index;
    m.run(Cmd::DialogCancel, &mut h);
    m.run(Cmd::OpenPartition(0, cd.clone(), hfs), &mut h);
    let doc = &m.panes[0].image().unwrap().doc;
    assert_eq!(
        (doc.model.format, doc.model.name()),
        (mac_core::hfs_read::Format::Hfs, "Mac Side".to_string())
    );
    // The ISO side's file exported to the host.
    m.run(
        Cmd::OpenPartition(0, cd.clone(), mac_core::partition::ISO_INDEX),
        &mut h,
    );
    select(&mut m, 0, &["Read Me"]);
    let out = dir.join("out");
    h.folder = Some(out.clone());
    m.encoding = mac_files::Encoding::DataFork;
    m.run(Cmd::Export, &mut h);
    assert_eq!(std::fs::read(out.join("Read Me")).unwrap(), b"both sides");
    // A Disk Copy 6 image in MacBinary, double-clicked in a host folder,
    // opens read-only.
    let src = image(&dir, "Floppy", |v| {
        v.add_mac_file(2, file("Game", b"code", b"rsrc"), 1)
            .unwrap();
    });
    let raw = std::fs::read(&src).unwrap();
    let (data, rsrc) = mac_core::ndif::encode(&raw, "Floppy", 20, true);
    let mut f = MacFile::new(b"Floppy.img", *b"rohd", *b"ddsk");
    f.data = data;
    f.rsrc = rsrc;
    let host = dir.join("host");
    std::fs::create_dir_all(&host).unwrap();
    let bin = host.join("Floppy.img.bin");
    std::fs::write(
        &bin,
        mac_core::macbinary::encode(&mac_core::macbinary::MacBinary::from_file(&f, 2)),
    )
    .unwrap();
    m.run(Cmd::OpenPath(1, host), &mut h);
    let key = m.panes[1]
        .rows
        .iter()
        .find(|r| r.name == "Floppy.img.bin")
        .unwrap()
        .key
        .clone();
    m.run(Cmd::Open(1, key), &mut h);
    let doc = &m.panes[1].image().expect("opened as an image").doc;
    assert!(doc.model.find(2, "Game").is_some());
    let why = doc.read_only.clone().unwrap();
    assert!(why.contains("NDIF") && why.contains("ADC"), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Convert to Sparse Image: a partitioned hard disk the pane shows is
/// copied into a sparse image beside it (the name offered is
/// `name.sparse.hda`), which reads back byte for byte, stores only the
/// chunks holding data and opens with the same files; the original is
/// unchanged. What cannot be converted is refused with a reason.
#[test]
fn a_flat_disk_converts_to_a_sparse_image_and_opens_the_same() {
    let dir = temp("sparse");
    // A partitioned 48 MB disk: driver, map, a volume with two files,
    // the rest never written.
    let floppy = image(&dir, "Vol", |m| {
        m.add_mac_file(2, file("Game", &[7u8; 70_000], &[1, 2, 3]), 1)
            .unwrap();
        m.add_mac_file(2, file("Notes", b"hello", &[]), 1).unwrap();
    });
    let hfs = std::fs::read(&floppy).unwrap();
    let mut disk = mac_core::hda::build_hda(&[0x4E; 2048], &hfs);
    disk.resize(48 << 20, 0);
    let raw = dir.join("Big Disk.hda");
    std::fs::write(&raw, &disk).unwrap();
    let mut m = Manager::default();
    let out = dir.join("Big Disk.sparse.hda");
    let mut h = Stub {
        save: Some(out.clone()),
        ..Stub::default()
    };
    m.run(Cmd::OpenPath(0, raw.clone()), &mut h);
    assert!(m.dialog.is_none(), "{}", m.status);
    let names = |m: &Manager, p: usize| {
        let mut v: Vec<String> = m.panes[p].rows.iter().map(|r| r.name.clone()).collect();
        v.sort();
        v
    };
    let before = names(&m, 0);
    assert!(before.contains(&"Game".to_string()), "{before:?}");
    m.run(Cmd::ConvertToSparse(0), &mut h);
    assert_eq!(
        h.suggested,
        Some(("Big Disk.sparse.hda".to_string(), Some(dir.clone())))
    );
    m.wait_job();
    let Some(Dialog::Message(text)) = &m.dialog else {
        panic!("a summary: {}", m.status);
    };
    assert!(text.contains("of its 48 1 MB chunks hold data"), "{text}");
    m.run(Cmd::DialogOk, &mut h);
    assert!(mac_core::sparse::is_sparse_file(&out));
    assert!(mac_core::sparse::same_as_raw(&raw, &out).unwrap());
    assert_eq!(std::fs::read(&raw).unwrap(), disk, "the original as it was");
    assert!(std::fs::metadata(&out).unwrap().len() < 8 << 20);
    // The sparse image in the other pane: the same volume and files.
    m.run(Cmd::OpenPath(1, out.clone()), &mut h);
    assert!(m.dialog.is_none(), "{}", m.status);
    assert_eq!(names(&m, 1), before);
    // Refused: a sparse image, the original as the destination, a
    // destination open in a pane, a picked file that is no disk.
    m.run(Cmd::ConvertToSparse(1), &mut h);
    assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("sparse image already")));
    m.run(Cmd::DialogOk, &mut h);
    h.save = Some(raw.clone());
    m.run(Cmd::ConvertToSparse(0), &mut h);
    assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("never overwritten")));
    m.run(Cmd::DialogOk, &mut h);
    h.save = Some(out.clone());
    m.run(Cmd::ConvertToSparse(0), &mut h);
    assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("open in a pane")));
    m.run(Cmd::DialogOk, &mut h);
    m.run(Cmd::Close(0), &mut h);
    let odd = dir.join("odd.bin");
    std::fs::write(&odd, vec![1u8; 1000]).unwrap();
    h.image = Some(odd);
    m.run(Cmd::ConvertToSparse(0), &mut h);
    assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("512-byte blocks")));
    m.run(Cmd::DialogOk, &mut h);
    assert!(m.job.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Extract ROM without a choice to make: an updater for one machine goes
/// straight to the save dialog; a damaged one says why and writes nothing;
/// a save cancelled writes nothing.
#[test]
fn extract_rom_builds_one_machine_s_rom_and_writes_nothing_on_failure() {
    let dir = mac_core::fixtures::ScratchDir::new("rom-extract");
    let fw = dir.join("firmware");
    let file = mac_core::fw_update::synthetic_binary(&["Only"]);
    std::fs::write(&fw, &file).unwrap();
    let out = dir.join("only.rom");
    let mut m = Manager::default();
    // Cancelled at the save dialog.
    let mut h = Stub {
        image: Some(fw.clone()),
        ..Stub::default()
    };
    m.run(Cmd::ExtractRom, &mut h);
    assert!(m.dialog.is_none() && !out.exists());
    assert!(m.status.contains("not saved"), "{}", m.status);
    // Saved.
    h.save = Some(out.clone());
    m.run(Cmd::ExtractRom, &mut h);
    let want = mac_core::fw_update::binary_rom(&file, None).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), want.rom);
    assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.starts_with("BootROM for Only")));
    m.run(Cmd::DialogOk, &mut h);
    // Damaged: a byte of the file changed, its own checksum fails.
    let mut bad = file.clone();
    bad[100] ^= 1;
    let damaged = dir.join("damaged");
    std::fs::write(&damaged, &bad).unwrap();
    let out2 = dir.join("damaged.rom");
    let mut h = Stub {
        image: Some(damaged),
        save: Some(out2.clone()),
        ..Stub::default()
    };
    m.run(Cmd::ExtractRom, &mut h);
    let Some(Dialog::Message(text)) = &m.dialog else {
        panic!("{}", m.status);
    };
    assert!(text.starts_with("No boot ROM was built"), "{text}");
    assert!(text.contains("Nothing was written"), "{text}");
    assert!(!out2.exists());
    // Not an updater at all.
    let junk = dir.join("junk.txt");
    std::fs::write(&junk, b"hello").unwrap();
    h.image = Some(junk);
    m.run(Cmd::DialogOk, &mut h);
    m.run(Cmd::ExtractRom, &mut h);
    assert!(
        matches!(&m.dialog, Some(Dialog::Message(t)) if t.starts_with("No boot ROM was built"))
    );
}

/// Apple's Power Mac G4 Firmware Update 4.2.8 (the `.smi` in StuffIt), when
/// the collection has it: Extract ROM lists its 26 machines and builds the
/// Sawtooth's boot ROM, the one the registry knows.
#[test]
fn extract_rom_builds_the_sawtooth_rom_from_apple_s_g4_updater() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let update = mac_core::fixtures::locate(
        root.join("disks/Macintosh/ROM/PowerPC/G4-FW-Update-4-2-8.smi.sit"),
    );
    if !mac_core::fixtures::exists(&update) {
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("rom-g4");
    let out = dir.join("g4.rom");
    let mut m = Manager::default();
    let mut h = Stub {
        image: Some(update),
        save: Some(out.clone()),
        ..Stub::default()
    };
    m.run(Cmd::ExtractRom, &mut h);
    let Some(Dialog::RomModel { models, choice, .. }) = &mut m.dialog else {
        panic!("{}", m.status);
    };
    assert_eq!(models.len(), 26);
    *choice = models
        .iter()
        .position(|n| n == "Sawtooth")
        .expect("Sawtooth");
    m.run(Cmd::DialogOk, &mut h);
    let rom = std::fs::read(&out).expect("written");
    assert_eq!(mac_core::rom_db::crc32(&rom), 0xEF98_482C);
    assert!(matches!(&m.dialog, Some(Dialog::Message(t)) if t.contains("registry: ")));
}
