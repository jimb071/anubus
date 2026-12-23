//! List or copy out the files of an HFS or HFS Plus disk image:
//!
//! ```text
//! cargo run -p mac-core --example hfs -- ls IMAGE [FOLDER/PATH]
//! cargo run -p mac-core --example hfs -- export IMAGE DEST [FOLDER/PATH]
//! ```
//!
//! IMAGE is raw, Disk Copy 4.2, Apple-partitioned, a bare volume or a
//! sparse (`MCSPARSE`) image (read in place). Files with a resource fork
//! are written as MacBinary (`name.bin`), others as their data fork.

use mac_core::hfs_read::{export, four_cc, Disk, Volume};

fn open(path: &str) -> Box<dyn Disk> {
    let p = std::path::Path::new(path);
    if let Ok(s) = mac_core::sparse::SparseImage::open(p) {
        return Box::new(s);
    }
    let bytes = std::fs::read(p).unwrap_or_else(|e| panic!("{path}: {e}"));
    let data = match mac_core::DiskImage::from_bytes(&bytes) {
        Ok(d) if d.data.len() < bytes.len() => d.data,
        _ => bytes,
    };
    Box::new(data)
}

fn find(vol: &Volume<'_>, path: Option<&String>) -> u32 {
    let mut id = 2;
    for part in path
        .map(|p| p.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>())
        .unwrap_or_default()
    {
        id = vol
            .children(id)
            .find(|e| e.name.eq_ignore_ascii_case(part))
            .unwrap_or_else(|| panic!("no {part:?}"))
            .id;
    }
    id
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, image) = (
        args.first().expect("ls or export"),
        args.get(1).expect("IMAGE"),
    );
    let disk = open(image);
    let vol = Volume::open(&*disk).unwrap_or_else(|e| panic!("{image}: {e}"));
    match cmd.as_str() {
        "ls" => {
            let id = find(&vol, args.get(2));
            println!(
                "{} ({:?}), {} entries",
                vol.name,
                vol.format,
                vol.entries().len()
            );
            for e in vol.children(id) {
                if e.dir {
                    println!("  {:<32} <folder>", e.name);
                } else {
                    println!(
                        "  {:<32} {} {} data {:>10} rsrc {:>9}",
                        e.name,
                        four_cc(&e.file_type),
                        four_cc(&e.creator),
                        e.data_len,
                        e.rsrc_len
                    );
                }
            }
        }
        "export" => {
            let dest = std::path::Path::new(args.get(2).expect("DEST"));
            let id = find(&vol, args.get(3));
            let r = export(&vol, &[id], dest);
            println!(
                "{} files ({} MacBinary), {} folders, {} unchanged, {} errors",
                r.files,
                r.macbinary,
                r.folders,
                r.unchanged,
                r.errors.len()
            );
            for e in r.errors {
                println!("  {e}");
            }
        }
        _ => panic!("ls or export"),
    }
}
