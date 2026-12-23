//! Stage 2 of the disk manager: Get Info edits, names, and files carried
//! image to image and host to image (MacBinary II/III, BinHex, AppleDouble,
//! plain data), everything kept that each route can keep.

use mac_core::macfile::{flags, MacFile};
use mac_files::transfer::{self, Encoding, ImportOptions};
use mac_files::{document, Document, Error, VolumeModel};
use std::path::{Path, PathBuf};

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mac-files-t-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A new floppy image holding `fill`'s items, opened.
fn image(dir: &Path, name: &str, fill: impl FnOnce(&mut VolumeModel)) -> Document {
    let path = dir.join(format!("{name}.dsk"));
    let mut m = VolumeModel::blank(name, 1440 * 1024).unwrap();
    fill(&mut m);
    document::create(&path, &m, 1_700_000_000).unwrap();
    Document::open(&path, None).unwrap()
}

/// A file with a Mac Roman name, both forks and every kind of metadata.
fn rich() -> MacFile {
    let mut f = MacFile::new(
        &mac_core::hfs_read::to_mac_roman("Résumé™ • 1").unwrap(),
        *b"APPL",
        *b"GAME",
    );
    f.set_flags(flags::BUNDLE | flags::INITED | flags::CUSTOM_ICON | 0x000A);
    f.set_location((64, -20));
    f.ext_info = [5; 16];
    f.created = 3_000_000_000;
    f.modified = 3_100_000_000;
    f.backup = 3_200_000_000;
    f.locked = true;
    f.data = (0..5000u32).map(|i| (i * 31 % 256) as u8).collect();
    f.rsrc = (0..1234u32).map(|i| (i % 7) as u8).collect();
    f
}

fn file_in(doc: &Document, dir: u32, name: &str) -> MacFile {
    let n = doc.model.find(dir, name).unwrap_or_else(|| {
        panic!(
            "{name} in {:?}",
            doc.model
                .children(dir)
                .iter()
                .map(|n| n.name())
                .collect::<Vec<_>>()
        )
    });
    let disk = mac_core::hfs_read::open_file(&doc.path).unwrap();
    doc.model.mac_file(n.cnid, &*disk).unwrap()
}

#[test]
fn get_info_edits_survive_a_save() {
    let dir = temp("info");
    let mut doc = image(&dir, "Info", |m| {
        m.add_mac_file(2, MacFile::new(b"Doc", *b"TEXT", *b"ttxt"), 1)
            .unwrap();
        m.make_folder(2, "Folder", 1).unwrap();
    });
    let file = doc.model.find(2, "Doc").unwrap().cnid;
    let folder = doc.model.find(2, "Folder").unwrap().cnid;
    let mut info = doc.model.get_info(file).unwrap();
    info.file_type = *b"APPL";
    info.creator = *b"MOOF";
    info.set(flags::INVISIBLE, true);
    info.set(flags::ALIAS, true);
    info.set(flags::BUNDLE, true);
    info.set(flags::STATIONERY, true);
    info.set(flags::NAME_LOCKED, true);
    info.set_label(5);
    info.location = (100, 200);
    info.locked = true;
    info.created = 3_111_111_111;
    info.modified = 3_222_222_222;
    doc.model.set_info(file, &info).unwrap();
    let mut finfo = doc.model.get_info(folder).unwrap();
    finfo.set(flags::CUSTOM_ICON, true);
    finfo.set_label(2);
    finfo.location = (-8, 300);
    finfo.created = 3_000_000_001;
    finfo.file_type = *b"XXXX"; // a folder has none: ignored
    doc.model.set_info(folder, &finfo).unwrap();
    doc.save(1_700_000_000).unwrap();

    let again = Document::open(&doc.path, None).unwrap();
    let got = again.model.get_info(file).unwrap();
    assert_eq!(got, info);
    assert_eq!(got.label(), 5);
    assert!(got.has(flags::INVISIBLE) && got.has(flags::ALIAS) && got.has(flags::BUNDLE));
    let f = again.model.get_info(folder).unwrap();
    assert_eq!(
        (f.location, f.label(), f.created),
        ((-8, 300), 2, 3_000_000_001)
    );
    assert!(f.has(flags::CUSTOM_ICON));
    assert_eq!((f.file_type, f.locked), ([0; 4], false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_are_fitted_checked_and_numbered() {
    let dir = temp("names");
    let mut doc = image(&dir, "Names", |_| {});
    let m = &mut doc.model;
    // Strict where the person types the name.
    assert!(matches!(m.make_folder(2, "a:b", 1), Err(Error::BadName(_))));
    assert!(matches!(
        m.make_folder(2, &"x".repeat(32), 1),
        Err(Error::BadName(_))
    ));
    m.make_folder(2, &"x".repeat(31), 1).unwrap();
    m.make_folder(2, "Café", 1).unwrap();
    assert_eq!(
        m.make_folder(2, "CAFÉ", 1),
        Err(Error::Exists("CAFÉ".into()))
    );
    let f = m
        .add_mac_file(2, MacFile::new(b"Same", *b"TEXT", *b"ttxt"), 1)
        .unwrap();
    assert!(matches!(m.rename(f, "café", 1), Err(Error::Exists(_))));
    // Fitted where it comes from elsewhere.
    let long = m
        .add_mac_file(
            2,
            MacFile::new(
                b"A very long file name indeed for HFS.txt",
                *b"TEXT",
                *b"ttxt",
            ),
            1,
        )
        .unwrap();
    let n = m.node(long).unwrap().name.clone();
    assert_eq!(n.len(), 31);
    assert!(n.ends_with(b".txt"), "{}", String::from_utf8_lossy(&n));
    let colon = m
        .add_mac_file(2, MacFile::new(b"Part 1: Intro", *b"TEXT", *b"ttxt"), 1)
        .unwrap();
    assert_eq!(m.node(colon).unwrap().name, b"Part 1- Intro");
    let again = m
        .add_mac_file(2, MacFile::new(b"SAME", *b"TEXT", *b"ttxt"), 1)
        .unwrap();
    assert_eq!(m.node(again).unwrap().name, b"SAME 2");
    let numbered = m
        .add_mac_file(2, MacFile::new(&[b'y'; 31], *b"TEXT", *b"ttxt"), 1)
        .unwrap();
    let twin = m
        .add_mac_file(2, MacFile::new(&[b'y'; 31], *b"TEXT", *b"ttxt"), 1)
        .unwrap();
    assert_eq!(m.node(numbered).unwrap().name.len(), 31);
    let t = &m.node(twin).unwrap().name;
    assert_eq!((t.len(), &t[29..]), (31, &b" 2"[..]));
    // Duplicates as the Finder names them.
    let d1 = m.duplicate(f, 1).unwrap();
    let d2 = m.duplicate(f, 1).unwrap();
    assert_eq!(m.node(d1).unwrap().name, b"Same copy");
    assert_eq!(m.node(d2).unwrap().name, b"Same copy 2");
    doc.save(0).unwrap();
    assert!(doc.model.find(2, "Same copy 2").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_go_image_to_image_with_everything() {
    let dir = temp("i2i");
    let src = image(&dir, "Source", |m| {
        let games = m.make_folder(2, "Games", 1).unwrap();
        m.add_mac_file(games, rich(), 1).unwrap();
        m.add_mac_file(games, MacFile::new(b"Notes", *b"TEXT", *b"ttxt"), 1)
            .unwrap();
    });
    let mut dst = image(&dir, "Dest", |m| {
        m.make_folder(2, "Inbox", 1).unwrap();
    });
    let games = src.model.find(2, "Games").unwrap().cnid;
    let inbox = dst.model.find(2, "Inbox").unwrap().cnid;
    let new = transfer::copy_between(&src, &[games], &mut dst.model, inbox, 5).unwrap();
    dst.save(1_700_000_000).unwrap();
    let copied = dst.model.find(inbox, "Games").unwrap().cnid;
    assert_eq!(new, vec![copied]);
    let want = rich();
    assert_eq!(
        file_in(&dst, copied, "Résumé™ • 1"),
        want,
        "forks, Finder info, dates, lock"
    );
    assert!(dst.model.find(copied, "Notes").is_some());

    // A move: copied, then gone from the source once both are saved.
    let mut src = src;
    let notes = src.model.lookup(&["Games", "Notes"]).unwrap().cnid;
    transfer::move_between(&mut src, &[notes], &mut dst.model, inbox, 6).unwrap();
    dst.save(0).unwrap();
    src.save(0).unwrap();
    assert!(src.model.lookup(&["Games", "Notes"]).is_none());
    assert!(dst.model.find(inbox, "Notes").is_some());

    // A source saved before the copy is written: refused, not written wrong.
    let games = src.model.find(2, "Games").unwrap().cnid;
    transfer::copy_between(&src, &[games], &mut dst.model, 2, 7).unwrap();
    src.model.make_folder(2, "Changed", 8).unwrap();
    src.save(0).unwrap();
    let before = std::fs::read(&dst.path).unwrap();
    let err = dst.save(0).unwrap_err();
    assert!(
        err.to_string().contains("changed since files were copied"),
        "{err}"
    );
    assert_eq!(std::fs::read(&dst.path).unwrap(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Export in every encoding, import into another image: what each encoding
/// carries comes back.
#[test]
fn files_go_host_to_image_in_every_encoding() {
    let dir = temp("h2i");
    let src = image(&dir, "From", |m| {
        m.add_mac_file(2, rich(), 1).unwrap();
    });
    let id = src.model.find(2, "Résumé™ • 1").unwrap().cnid;
    let disk = mac_core::hfs_read::open_file(&src.path).unwrap();
    let want = rich();
    for enc in Encoding::ALL {
        let host = dir.join(format!("{enc:?}"));
        let r = transfer::export(&src.model, &*disk, &[id], &host, enc).unwrap();
        assert_eq!(r.files, 1, "{enc:?}");
        assert_eq!(r.lost_forks, usize::from(enc == Encoding::DataFork));
        let paths: Vec<PathBuf> = std::fs::read_dir(&host)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        let mut dst = image(
            &dir,
            &format!("To{enc:?}").chars().take(20).collect::<String>(),
            |_| {},
        );
        let opts = ImportOptions {
            by_extension: false,
            file_type: *b"TEXT",
            creator: *b"ttxt",
        };
        let (rep, ids) = transfer::import(&mut dst.model, 2, &paths, &opts, 9).unwrap();
        assert_eq!((rep.files, ids.len()), (1, 1), "{enc:?}: {rep:?}");
        dst.save(1_700_000_000).unwrap();
        // The host keeps the Unicode name, which comes back as Mac Roman.
        let got = file_in(&dst, 2, "Résumé™ • 1");
        assert_eq!(got.data, want.data, "{enc:?}");
        match enc {
            Encoding::MacBinaryII | Encoding::MacBinaryIII | Encoding::AppleDouble => {
                // Everything but the backup date (AppleDouble keeps that too).
                let mut w = want.clone();
                if enc != Encoding::AppleDouble {
                    w.backup = got.backup;
                    w.ext_info = got.ext_info;
                }
                assert_eq!(got, w, "{enc:?}");
            }
            Encoding::BinHex => {
                assert_eq!(got.name, want.name);
                assert_eq!(got.rsrc, want.rsrc);
                assert_eq!(
                    (got.file_type(), got.creator(), got.flags()),
                    (*b"APPL", *b"GAME", want.flags())
                );
            }
            Encoding::DataFork => {
                assert!(got.rsrc.is_empty());
                assert_eq!(
                    (got.file_type(), got.creator()),
                    (*b"TEXT", *b"ttxt"),
                    "the defaults"
                );
            }
        }
        let kinds: Vec<&str> = rep.decoded.iter().map(|d| d.1).collect();
        let expect = match enc {
            Encoding::MacBinaryII => "MacBinary II",
            Encoding::MacBinaryIII => "MacBinary III",
            Encoding::BinHex => "BinHex",
            Encoding::AppleDouble => "AppleDouble",
            Encoding::DataFork => "data",
        };
        assert_eq!(kinds, [expect]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn host_folders_lone_headers_and_collisions() {
    let dir = temp("host");
    let tree = dir.join("Stuff");
    std::fs::create_dir_all(tree.join("Inner")).unwrap();
    std::fs::write(tree.join("Read Me.txt"), b"hi").unwrap();
    std::fs::write(tree.join(".DS_Store"), b"junk").unwrap();
    std::fs::write(tree.join("Inner").join("Archive.sit"), b"SIT").unwrap();
    // A resource-only file, as macOS leaves on a FAT disk.
    let mut lone = MacFile::new(b"Icon\r", *b"icon", *b"MACS");
    lone.rsrc = vec![1, 2, 3];
    std::fs::write(
        tree.join("._Lonely"),
        mac_core::appledouble::encode_header(&lone),
    )
    .unwrap();
    let mut doc = image(&dir, "Host", |_| {});
    let (rep, _) = transfer::import(
        &mut doc.model,
        2,
        std::slice::from_ref(&tree),
        &ImportOptions::default(),
        1,
    )
    .unwrap();
    assert_eq!((rep.files, rep.folders), (3, 2), "{rep:?}");
    doc.save(0).unwrap();
    let txt = doc.model.lookup(&["Stuff", "Read Me.txt"]).unwrap();
    assert_eq!((&txt.file_type(), &txt.creator()), (b"TEXT", b"ttxt"));
    let sit = doc
        .model
        .lookup(&["Stuff", "Inner", "Archive.sit"])
        .unwrap();
    assert_eq!(&sit.file_type(), b"SIT!");
    let l = doc.model.lookup(&["Stuff", "Lonely"]).unwrap();
    assert_eq!(
        (l.data.len(), l.rsrc.len(), &l.file_type()),
        (0, 3, b"icon")
    );
    assert!(doc.model.lookup(&["Stuff", ".DS_Store"]).is_none());

    // Exporting over a different host file keeps both.
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("Read Me.txt"), b"someone else's").unwrap();
    let disk = mac_core::hfs_read::open_file(&doc.path).unwrap();
    let txt = doc.model.lookup(&["Stuff", "Read Me.txt"]).unwrap().cnid;
    transfer::export(&doc.model, &*disk, &[txt], &out, Encoding::AppleDouble).unwrap();
    assert_eq!(
        std::fs::read(out.join("Read Me.txt")).unwrap(),
        b"someone else's"
    );
    assert_eq!(std::fs::read(out.join("Read Me (2).txt")).unwrap(), b"hi");
    assert!(out.join("._Read Me (2).txt").exists());
    // The same again changes nothing: the numbered copy is recognised.
    let r = transfer::export(&doc.model, &*disk, &[txt], &out, Encoding::AppleDouble).unwrap();
    assert_eq!((r.files, r.unchanged), (0, 1));
    assert!(!out.join("Read Me (3).txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
