//! The disk manager's window contents: a toolbar, two panes side by side
//! (each with its own Open/Save/Undo/Redo/Close and breadcrumbs over the
//! file list), the commands between them, the status line, and whatever
//! dialog is up. Drawing only reads the manager and changes list state; what
//! the person asks for comes back as [`Cmd`]s.

use mac_core::macfile::flags;
use mac_files::transfer::Encoding;

use crate::browser::{self, Event, Key};
use crate::manager::{Cmd, Dialog, Manager, NameTarget};
use crate::pane::Content;

fn button(ui: &mut egui::Ui, enabled: bool, label: &str, key: &str, hint: &str) -> bool {
    let b = ui
        .add_enabled(enabled, egui::Button::new(label))
        .on_hover_text(hint);
    crate::note(ui, key, b.rect);
    b.clicked()
}

/// The New Disk Image dialog.
fn new_image(ui: &mut egui::Ui, n: &mut crate::manager::NewImage, out: &mut Vec<Cmd>) {
    use mac_files::blank::{FloppyFormat, Kind};
    ui.horizontal(|ui| {
        ui.label("Volume name");
        let r = ui.add(egui::TextEdit::singleline(&mut n.name).desired_width(220.0));
        crate::note(ui, "dlg.new.name", r.rect);
    });
    ui.label("Size");
    egui::Grid::new("new-image-sizes")
        .num_columns(2)
        .show(ui, |ui| {
            for (i, k) in Kind::PRESETS.into_iter().enumerate() {
                let on = n.kind == k || (n.kind == Kind::Floppy400Hfs && k == Kind::Floppy400);
                let r = ui.radio(!n.custom && on, k.label());
                crate::note(ui, &format!("dlg.new.kind.{i}"), r.rect);
                if r.clicked() {
                    n.kind = k;
                    n.custom = false;
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
            ui.horizontal(|ui| {
                let r = ui.radio(n.custom, "Hard disk of");
                crate::note(ui, "dlg.new.custom", r.rect);
                if r.clicked() {
                    n.custom = true;
                }
                let t = ui.add(egui::TextEdit::singleline(&mut n.custom_mb).desired_width(60.0));
                crate::note(ui, "dlg.new.mb", t.rect);
                if t.changed() {
                    n.custom = true;
                }
                ui.label(format!(
                    "MB ({} to {})",
                    mac_files::blank::MIN_MB,
                    mac_files::blank::MAX_MB
                ));
            });
            ui.end_row();
        });
    let floppy = !n.custom && n.kind.is_floppy();
    ui.separator();
    let kind = if n.custom { Kind::HardDisk(0) } else { n.kind };
    ui.colored_label(ui.visuals().warn_fg_color, kind.suits());
    if floppy {
        ui.horizontal(|ui| {
            ui.label("File");
            let r = ui.radio_value(&mut n.floppy, FloppyFormat::Raw, "Raw sectors (.dsk)");
            crate::note(ui, "dlg.new.raw", r.rect);
            let r = ui.radio_value(
                &mut n.floppy,
                FloppyFormat::DiskCopy42,
                "Disk Copy 4.2 (.image)",
            );
            crate::note(ui, "dlg.new.dc42", r.rect);
        });
        if n.kind.volume_bytes() == Kind::Floppy400.volume_bytes() {
            ui.horizontal(|ui| {
                ui.label("File system");
                let r = ui.radio_value(&mut n.kind, Kind::Floppy400, "MFS (Macintosh 128K, 512K)");
                crate::note(ui, "dlg.new.mfs", r.rect);
                let r = ui.radio_value(&mut n.kind, Kind::Floppy400Hfs, "HFS (Plus and later)");
                crate::note(ui, "dlg.new.hfs", r.rect);
            });
        }
    } else {
        ui.weak("An Apple-partitioned hard disk (.hda): partition map, driver, HFS volume.");
        ui.horizontal(|ui| {
            ui.label("Driver:");
            match &n.driver {
                Some((path, code)) => {
                    ui.label(format!(
                        "{} ({})",
                        path.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned()),
                        browser::size_text(code.len() as u64)
                    ));
                }
                None => {
                    ui.colored_label(ui.visuals().warn_fg_color, "none");
                }
            }
            if button(
                ui,
                true,
                "Choose...",
                "dlg.new.driver",
                "A driver file (apple_scsi_driver.bin) or a partitioned disk image to take its driver from",
            ) {
                out.push(Cmd::NewImageDriver(true));
            }
            if button(ui, n.driver.is_some(), "None", "dlg.new.nodriver", "Leave the driver out") {
                out.push(Cmd::NewImageDriver(false));
            }
        });
        if n.driver.is_none() {
            ui.weak("Without a driver a 68k Mac neither boots from nor mounts the disk until one is installed (HD SC Setup, Drive Setup); the disk manager reads it either way.");
        }
    }
    ui.horizontal(|ui| {
        if button(
            ui,
            true,
            "Create...",
            "dlg.ok",
            "Choose where to save it; it opens here",
        ) {
            out.push(Cmd::DialogOk);
        }
        if button(ui, true, "Cancel", "dlg.cancel", "") {
            out.push(Cmd::DialogCancel);
        }
    });
}

/// Draw the manager into `root`; the commands go into `out`.
pub fn show(root: &mut egui::Ui, m: &mut Manager, out: &mut Vec<Cmd>) {
    if m.poll_job() {
        // Redrawn while it runs, for the progress bar.
        root.ctx().request_repaint();
    }
    let modal = m.dialog.is_some() || m.job.is_some();
    egui::Panel::bottom("status").show(root, |ui| {
        ui.add_enabled_ui(!modal, |ui| commands(ui, m, out));
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(&m.status);
        });
    });
    egui::CentralPanel::default().show(root, |ui| {
        ui.add_enabled_ui(!modal, |ui| {
            ui.columns(2, |cols| {
                for (i, ui) in cols.iter_mut().enumerate() {
                    pane(ui, m, i, out);
                }
            });
        });
    });
    dialog(root.ctx(), m, out);
    if let Some(job) = &m.job {
        egui::Window::new("Converting to a Sparse Image")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(root.ctx(), |ui| {
                ui.label(format!("From {}", job.src.display()));
                ui.label(format!("To {}", job.dst.display()));
                let f = job.fraction();
                let done = (f64::from(f) * job.total as f64) as u64;
                ui.add(egui::ProgressBar::new(f).desired_width(420.0).text(format!(
                    "{} of {}",
                    browser::size_text(done),
                    browser::size_text(job.total)
                )));
                ui.weak(
                    "Chunks of 1 MB that are all zeros are left out. The original is not changed.",
                );
                if button(ui, true, "Cancel", "job.cancel", "Stop; nothing is written") {
                    out.push(Cmd::CancelJob);
                }
            });
    }
    if let Some(ins) = &mut m.inspector {
        match ins.show(root.ctx()) {
            Some(crate::inspect::Action::Close) => out.push(Cmd::CloseInspector),
            Some(crate::inspect::Action::ExportPng(name, png)) => out.push(Cmd::SavePng(name, png)),
            None => {}
        }
    }
}

/// The commands that act from the active pane, and the export encoding.
fn commands(ui: &mut egui::Ui, m: &Manager, out: &mut Vec<Cmd>) {
    let p = &m.panes[m.active];
    let other = &m.panes[1 - m.active];
    let sel = !p.selection().is_empty();
    let image = p.image().is_some();
    let editable = image && p.read_only().is_none();
    let (pre, post) = if m.active == 0 {
        ("", " >>")
    } else {
        ("<< ", "")
    };
    ui.horizontal_wrapped(|ui| {
        if button(
            ui,
            true,
            "New Image...",
            "cmd.newimage",
            "Make a blank disk image (floppy or partitioned hard disk); it opens in this pane",
        ) {
            out.push(Cmd::NewImage(m.active));
        }
        if button(
            ui,
            true,
            "Convert to Sparse...",
            "cmd.sparse",
            "Copy a flat disk image (the one this pane shows, or one you pick) into a sparse image that stores only the parts holding data; Anubus then uses it in place instead of reading it into memory. The original is left as it is",
        ) {
            out.push(Cmd::ConvertToSparse(m.active));
        }
        if button(
            ui,
            true,
            "Extract ROM...",
            "cmd.extractrom",
            "Build the boot ROM held in one of Apple's Open Firmware updaters (the .smi as downloaded, its .sit, or the firmware file): every section's checksum is verified before you choose where to save the .rom",
        ) {
            out.push(Cmd::ExtractRom);
        }
        ui.separator();
        let across = sel && !matches!(other.content, Content::Empty);
        if button(
            ui,
            across,
            &format!("{pre}Copy{post}"),
            "cmd.copy",
            "Copy the selection into the folder the other pane shows (F5)",
        ) {
            out.push(Cmd::CopyAcross);
        }
        if button(
            ui,
            across,
            &format!("{pre}Move{post}"),
            "cmd.move",
            "Move the selection into the other pane (F6)",
        ) {
            out.push(Cmd::MoveAcross);
        }
        ui.separator();
        if button(
            ui,
            editable,
            "New Folder",
            "cmd.newfolder",
            "A new folder here (F7)",
        ) {
            out.push(Cmd::NewFolder);
        }
        if button(
            ui,
            editable && sel,
            "Rename...",
            "cmd.rename",
            "Rename the selected item (F2)",
        ) {
            out.push(Cmd::Rename);
        }
        if button(
            ui,
            editable && sel,
            "Duplicate",
            "cmd.duplicate",
            "\"name copy\" beside it",
        ) {
            out.push(Cmd::Duplicate);
        }
        if button(
            ui,
            editable && sel,
            "Delete...",
            "cmd.delete",
            "Delete the selection (Delete)",
        ) {
            out.push(Cmd::Delete);
        }
        let one_file = p.selection().len() == 1
            && p.rows
                .iter()
                .any(|r| !r.dir && p.browser.selected.contains(&r.key));
        let archive = match &p.selection()[..] {
            [k] => p
                .rows
                .iter()
                .find(|r| &r.key == k && r.archive)
                .map(|r| r.key.clone()),
            _ => None,
        };
        let here = archive.is_some() && (editable || p.host_dir().is_some());
        if button(
            ui,
            here,
            "Extract Here",
            "cmd.extract",
            "Unpack the selected archive (.sit, .hqx, .sea, .bin) into this folder",
        ) {
            if let Some(k) = archive.clone() {
                out.push(Cmd::Extract(m.active, k, false));
            }
        }
        if button(
            ui,
            sel && !matches!(p.content, Content::Empty),
            "Archive...",
            "cmd.archive",
            "Pack the selection into a StuffIt archive (.sit, or wrapped as .bin or .hqx)",
        ) {
            out.push(Cmd::Archive);
        }
        if button(
            ui,
            one_file,
            "Preview...",
            "cmd.preview",
            "Inspect the selected file: picture, text, resources, hex (double-click on text and pictures)",
        ) {
            out.push(Cmd::Preview);
        }
        if button(
            ui,
            image && sel,
            "Get Info...",
            "cmd.info",
            "Type, creator, Finder flags, label, position, lock, dates (Ctrl+I)",
        ) {
            out.push(Cmd::Info);
        }
        if button(
            ui,
            image && sel,
            "Export...",
            "cmd.export",
            "Write the selection to a host folder in the export format",
        ) {
            out.push(Cmd::Export);
        }
        ui.separator();
        ui.label("Export as:");
        let mut enc = m.encoding;
        egui::ComboBox::from_id_salt("encoding")
            .selected_text(enc.label())
            .show_ui(ui, |ui| {
                for e in Encoding::ALL {
                    ui.selectable_value(&mut enc, e, e.label());
                }
            });
        if enc != m.encoding {
            out.push(Cmd::SetEncoding(enc));
        }
    });
}

fn pane(ui: &mut egui::Ui, m: &mut Manager, i: usize, out: &mut Vec<Cmd>) {
    let active = m.active == i;
    let stroke = if active {
        ui.visuals().selection.stroke
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    egui::Frame::group(ui.style())
        .stroke(stroke)
        .show(ui, |ui| {
            ui.set_min_height(ui.available_height() - 8.0);
            let p = &m.panes[i];
            let image = p.image();
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    true,
                    "Open Image...",
                    &format!("p{i}.open"),
                    "Open a disk image file (.dsk, .img, .image, .hda, .hfv, .iso...)",
                ) {
                    out.push(Cmd::OpenImage(i));
                }
                if button(
                    ui,
                    true,
                    "Open Folder...",
                    &format!("p{i}.folder"),
                    "Browse a folder on this computer",
                ) {
                    out.push(Cmd::OpenFolder(i));
                }
                if button(
                    ui,
                    true,
                    "New Image...",
                    &format!("p{i}.new"),
                    "Make a blank floppy or hard disk image and open it in this pane",
                ) {
                    out.push(Cmd::NewImage(i));
                }
                let dirty = p.dirty();
                if button(
                    ui,
                    dirty,
                    "Save",
                    &format!("p{i}.save"),
                    "Write the changes (the old image is kept as .bak) (Ctrl+S)",
                ) {
                    out.push(Cmd::Save(i));
                }
                let undo = image.and_then(|v| v.undo_label()).map(str::to_string);
                let redo = image.and_then(|v| v.redo_label()).map(str::to_string);
                if button(
                    ui,
                    undo.is_some(),
                    "Undo",
                    &format!("p{i}.undo"),
                    &undo.map_or("Nothing to undo".into(), |w| format!("Undo {w} (Ctrl+Z)")),
                ) {
                    out.push(Cmd::Undo(i));
                }
                if button(
                    ui,
                    redo.is_some(),
                    "Redo",
                    &format!("p{i}.redo"),
                    &redo.map_or("Nothing to redo".into(), |w| format!("Redo {w} (Ctrl+Y)")),
                ) {
                    out.push(Cmd::Redo(i));
                }
                if image.is_some_and(|v| v.doc.partition.is_some())
                    && button(
                        ui,
                        true,
                        "Volume...",
                        &format!("p{i}.volume"),
                        "Open another volume of this image (a partition, or a hybrid CD's other side)",
                    )
                {
                    out.push(Cmd::ChooseVolume(i));
                }
                if button(
                    ui,
                    !matches!(p.content, Content::Empty),
                    "Close",
                    &format!("p{i}.close"),
                    "Close this pane (asks about unsaved changes)",
                ) {
                    out.push(Cmd::Close(i));
                }
            });
            let title = egui::RichText::new(p.title()).strong();
            ui.add(egui::Label::new(if active { title } else { title.weak() }).truncate());
            if let Some(v) = image {
                let info = &v.doc.model.info;
                let fmt = match v.doc.model.format {
                    mac_core::hfs_read::Format::Hfs => "HFS",
                    mac_core::hfs_read::Format::HfsPlus => "HFS Plus",
                    mac_core::hfs_read::Format::Mfs => "MFS",
                    mac_core::hfs_read::Format::Iso9660 => "ISO 9660",
                };
                let (files, folders) = v.doc.model.counts();
                ui.weak(format!(
                    "{fmt}, {} of {} free, {files} files, {folders} folders",
                    browser::size_text(info.free_blocks * info.block_size),
                    browser::size_text(info.len)
                ));
                if let Some(why) = &v.doc.read_only {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Read-only: {why}"));
                }
            }
            if !matches!(p.content, Content::Empty) {
                ui.horizontal(|ui| {
                    if button(
                        ui,
                        true,
                        "Up",
                        &format!("p{i}.up"),
                        "Up one folder (Backspace)",
                    ) {
                        out.push(Cmd::Up(i));
                    }
                    if let Some(k) = browser::breadcrumbs(ui, &p.crumbs(), &format!("p{i}")) {
                        out.push(Cmd::Go(i, k));
                    }
                });
            } else {
                ui.add_space(20.0);
                ui.weak("Open a disk image or a folder, or drop one here.");
            }
            ui.separator();
            let mut events = Vec::new();
            let pane = &mut m.panes[i];
            pane.browser.editable = pane.read_only().is_none() && pane.image().is_some();
            pane.browser
                .show(ui, &pane.rows, &format!("p{i}"), &mut events);
            let mut resort = false;
            for e in events {
                match e {
                    Event::Touched => {
                        out.push(Cmd::Activate(i));
                        resort = true;
                    }
                    Event::Open(k) => out.push(Cmd::Open(i, k)),
                    Event::Menu(k, what) => {
                        out.push(Cmd::Activate(i));
                        out.push(match what {
                            "view" => Cmd::View,
                            "preview" => Cmd::Preview,
                            "info" => Cmd::Info,
                            "rename" => Cmd::Rename,
                            "duplicate" => Cmd::Duplicate,
                            "delete" => Cmd::Delete,
                            "export" => Cmd::Export,
                            "extract" => Cmd::Extract(i, k, false),
                            "extract-other" => Cmd::Extract(i, k, true),
                            "archive" => Cmd::Archive,
                            _ => Cmd::Expand(i, k),
                        });
                    }
                }
            }
            if resort {
                let p = &mut m.panes[i];
                p.browser.sort_rows(&mut p.rows);
            }
        });
}

/// Keyboard shortcuts for the active pane.
pub fn keys(ctx: &egui::Context, m: &Manager, out: &mut Vec<Cmd>) {
    if m.dialog.is_some() || ctx.egui_wants_keyboard_input() {
        return;
    }
    let p = m.active;
    ctx.input(|i| {
        let cmd = i.modifiers.command;
        let pressed = |k| i.key_pressed(k);
        if cmd && pressed(egui::Key::S) {
            out.push(Cmd::Save(p));
        } else if cmd && pressed(egui::Key::Z) {
            out.push(Cmd::Undo(p));
        } else if cmd && pressed(egui::Key::Y) {
            out.push(Cmd::Redo(p));
        } else if cmd && pressed(egui::Key::I) {
            out.push(Cmd::Info);
        } else if pressed(egui::Key::F5) {
            out.push(Cmd::CopyAcross);
        } else if pressed(egui::Key::F6) {
            out.push(Cmd::MoveAcross);
        } else if pressed(egui::Key::F7) {
            out.push(Cmd::NewFolder);
        } else if pressed(egui::Key::F2) {
            out.push(Cmd::Rename);
        } else if pressed(egui::Key::Delete) {
            out.push(Cmd::Delete);
        } else if pressed(egui::Key::Backspace) {
            out.push(Cmd::Up(p));
        } else if pressed(egui::Key::Tab) {
            out.push(Cmd::Activate(1 - p));
        }
    });
}

fn dialog(ctx: &egui::Context, m: &mut Manager, out: &mut Vec<Cmd>) {
    let Some(d) = &mut m.dialog else {
        return;
    };
    let title = match d {
        Dialog::Partition { .. } => "Choose a Volume",
        Dialog::Name {
            target: NameTarget::NewFolder,
            ..
        } => "New Folder",
        Dialog::Name { .. } => "Rename",
        Dialog::Info { .. } => "Get Info",
        Dialog::Unsaved { .. } => "Unsaved Changes",
        Dialog::Delete { .. } => "Delete",
        Dialog::Archive { .. } => "Archive",
        Dialog::NewImage(_) => "New Disk Image",
        Dialog::RomModel { .. } => "Extract ROM",
        Dialog::Message(_) => "Anubus Disk Manager",
    };
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| match d {
            Dialog::NewImage(n) => new_image(ui, n, out),
            Dialog::Archive { stem, lzw, wrap, .. } => {
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let r = ui.add(egui::TextEdit::singleline(stem).desired_width(220.0));
                    crate::note(ui, "dlg.archive.name", r.rect);
                    ui.weak(".sit");
                });
                ui.horizontal(|ui| {
                    ui.label("Compression");
                    ui.radio_value(lzw, true, "LZW (method 2)");
                    ui.radio_value(lzw, false, "None (method 0)");
                });
                ui.horizontal(|ui| {
                    ui.label("Save as");
                    for w in mac_core::archive::Wrap::ALL {
                        ui.radio_value(wrap, w, w.label());
                    }
                });
                ui.weak("Classic StuffIt: opens in StuffIt 1.5 and later and every StuffIt Expander, System 6 to Mac OS 9. It goes into the folder the other pane shows (or where you choose when it shows nothing).");
                ui.horizontal(|ui| {
                    if button(ui, true, "Archive", "dlg.ok", "") {
                        out.push(Cmd::DialogOk);
                    }
                    if button(ui, true, "Cancel", "dlg.cancel", "") {
                        out.push(Cmd::DialogCancel);
                    }
                });
            }
            Dialog::RomModel {
                update,
                models,
                choice,
            } => {
                ui.label(format!(
                    "{} builds the boot ROM of several machines. Which one?",
                    update.display()
                ));
                for (i, name) in models.iter().enumerate() {
                    let r = ui.radio_value(choice, i, name.as_str());
                    crate::note(ui, &format!("dlg.rom.{i}"), r.rect);
                }
                ui.horizontal(|ui| {
                    if button(ui, true, "Build...", "dlg.ok", "") {
                        out.push(Cmd::DialogOk);
                    }
                    if button(ui, true, "Cancel", "dlg.cancel", "") {
                        out.push(Cmd::DialogCancel);
                    }
                });
            }
            Dialog::Message(text) => {
                ui.label(text.as_str());
                if button(ui, true, "OK", "dlg.ok", "") {
                    out.push(Cmd::DialogOk);
                }
            }
            Dialog::Partition { pane, path, parts } => {
                ui.label(format!("{} has more than one volume. Open which?", path.display()));
                for p in parts.iter() {
                    let label = if p.is_iso() || p.kind == mac_core::partition::WHOLE_DISK {
                        let what = if p.is_iso() { "ISO 9660 (the PC side)" } else { "HFS (the Mac side)" };
                        if p.name.is_empty() {
                            format!("{what}, {}", browser::size_text(p.len))
                        } else {
                            format!("{what}: \"{}\", {}", p.name, browser::size_text(p.len))
                        }
                    } else {
                        format!(
                            "{}: \"{}\" ({}, {})",
                            p.index,
                            p.name,
                            p.kind,
                            browser::size_text(p.len)
                        )
                    };
                    if button(ui, true, &label, &format!("dlg.part.{}", p.index), "") {
                        out.push(Cmd::DialogCancel);
                        out.push(Cmd::OpenPartition(*pane, path.clone(), p.index));
                    }
                }
                if button(ui, true, "Cancel", "dlg.cancel", "") {
                    out.push(Cmd::DialogCancel);
                }
            }
            Dialog::Name { text, .. } => {
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(260.0));
                crate::note(ui, "dlg.name", r.rect);
                r.request_focus();
                ui.weak("Up to 31 characters, no colon.");
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if button(ui, true, "OK", "dlg.ok", "") || enter {
                        out.push(Cmd::DialogOk);
                    }
                    if button(ui, true, "Cancel", "dlg.cancel", "") {
                        out.push(Cmd::DialogCancel);
                    }
                });
            }
            Dialog::Info { edit, .. } => info(ui, edit, out),
            Dialog::Unsaved { pane, then } => {
                let quitting = *then == crate::manager::After::Quit;
                ui.label(format!(
                    "Pane {} has unsaved changes. Save them{}?",
                    *pane + 1,
                    if quitting { " before quitting" } else { "" }
                ));
                ui.horizontal(|ui| {
                    if button(ui, true, "Save", "dlg.ok", "") {
                        out.push(Cmd::DialogOk);
                    }
                    if button(ui, true, "Don't Save", "dlg.discard", "") {
                        out.push(Cmd::Discard);
                    }
                    if button(ui, true, "Cancel", "dlg.cancel", "") {
                        out.push(Cmd::DialogCancel);
                    }
                });
            }
            Dialog::Delete { ids, .. } => {
                ui.label(format!(
                    "Delete {} item(s) and everything in them? Undo brings them back until you save.",
                    ids.len()
                ));
                ui.horizontal(|ui| {
                    if button(ui, true, "Delete", "dlg.ok", "") {
                        out.push(Cmd::DialogOk);
                    }
                    if button(ui, true, "Cancel", "dlg.cancel", "") {
                        out.push(Cmd::DialogCancel);
                    }
                });
            }
        });
}

const FLAGS: [(u16, &str); 8] = [
    (flags::INVISIBLE, "Invisible"),
    (flags::INITED, "Inited (the Finder has placed it)"),
    (flags::BUNDLE, "Has bundle"),
    (flags::CUSTOM_ICON, "Custom icon"),
    (flags::ALIAS, "Alias"),
    (flags::STATIONERY, "Stationery"),
    (flags::NAME_LOCKED, "Name locked"),
    (flags::SHARED, "Shared"),
];

const LABELS: [&str; 8] = [
    "None",
    "Essential",
    "Hot",
    "In Progress",
    "Cool",
    "Personal",
    "Project 1",
    "Project 2",
];

fn info(ui: &mut egui::Ui, e: &mut crate::manager::InfoEdit, out: &mut Vec<Cmd>) {
    ui.heading(&e.name);
    egui::Grid::new("info").num_columns(2).show(ui, |ui| {
        if !e.dir {
            ui.label("Type");
            let r = ui.add(
                egui::TextEdit::singleline(&mut e.file_type)
                    .desired_width(60.0)
                    .char_limit(4),
            );
            crate::note(ui, "info.type", r.rect);
            ui.end_row();
            ui.label("Creator");
            let r = ui.add(
                egui::TextEdit::singleline(&mut e.creator)
                    .desired_width(60.0)
                    .char_limit(4),
            );
            crate::note(ui, "info.creator", r.rect);
            ui.end_row();
        }
        ui.label("Label");
        let mut label = e.info.label();
        egui::ComboBox::from_id_salt("label")
            .selected_text(LABELS[usize::from(label)])
            .show_ui(ui, |ui| {
                for (n, l) in LABELS.iter().enumerate() {
                    ui.selectable_value(&mut label, n as u8, *l);
                }
            });
        e.info.set_label(label);
        ui.end_row();
        ui.label("Icon position");
        ui.horizontal(|ui| {
            ui.label("v");
            ui.add(egui::DragValue::new(&mut e.info.location.0));
            ui.label("h");
            ui.add(egui::DragValue::new(&mut e.info.location.1));
        });
        ui.end_row();
        ui.label("Created");
        ui.add(egui::TextEdit::singleline(&mut e.created).desired_width(140.0));
        ui.end_row();
        ui.label("Modified");
        ui.add(egui::TextEdit::singleline(&mut e.modified).desired_width(140.0));
        ui.end_row();
    });
    ui.separator();
    if !e.dir {
        let r = ui.checkbox(&mut e.info.locked, "Locked");
        crate::note(ui, "info.locked", r.rect);
    }
    for (f, label) in FLAGS {
        let mut on = e.info.has(f);
        let r = ui.checkbox(&mut on, label);
        crate::note(ui, &format!("info.flag.{f:04X}"), r.rect);
        e.info.set(f, on);
    }
    ui.weak("Dates are UTC, YYYY-MM-DD HH:MM.");
    ui.horizontal(|ui| {
        if button(ui, true, "OK", "dlg.ok", "") {
            out.push(Cmd::DialogOk);
        }
        if button(ui, true, "Cancel", "dlg.cancel", "") {
            out.push(Cmd::DialogCancel);
        }
    });
}

/// A dropped path's pane: the one under `x` of a window `width` wide.
pub fn pane_at(x: f64, width: f64) -> usize {
    usize::from(x > width / 2.0)
}

/// A key's host path, if it is one.
pub fn host_path(k: &Key) -> Option<&std::path::Path> {
    match k {
        Key::Host(p) => Some(p),
        Key::Item(_) => None,
    }
}
