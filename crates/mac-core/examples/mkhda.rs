//! Build an Apple-partitioned SCSI disk image.
//!
//!   cargo run -p mac-core --example mkhda -- --driver DRIVER.bin --hfs VOLUME.hfv --out OUT.hda
//!   cargo run -p mac-core --example mkhda -- --driver DRIVER.bin --blank-mb 40 --out OUT.hda
//!   (add --unformatted to leave the volume uninitialized)
//!   cargo run -p mac-core --example mkhda -- --driver DRIVER.bin --blank-mb 2047 --sparse --out BIG.hda
//!   (--sparse writes a sparse image of up to 4 GB that only uses host space for written chunks)
//!
//!   cargo run -p mac-core --example mkhda -- pack HOST_DIR OUT.hda [--name VOLUME] [--driver DRIVER.bin]
//!   (packs a host folder into a partitioned HFS volume sized to fit: every file and sub-folder is
//!   copied, MacBinary `.bin` files are decoded into data fork, resource fork, type and creator,
//!   other files become data forks; the driver defaults to disks/apple_scsi_driver.bin)
//!   ... pack HOST_DIR OUT.hda --ata-from DISK.hda
//!   (an ATA disk for the Beige G3: Apple's ATA driver partitions are copied from DISK.hda, raw or
//!   sparse, a disk that Drive Setup initialized)
//!
//!   cargo run --release -p mac-core --example mkhda -- sparse FLAT.hda OUT.hda [--verify]
//!   (converts a flat disk image into a sparse one, leaving out the 1 MiB chunks that are all
//!   zeros; the source is left as it is; --verify reads both back and compares them)
//!
//! The driver is the code for the `Apple_Driver` partition; extract Apple's
//! with `scripts/extract_scsi_driver.py`.

use mac_core::hda::{blank_hda, blank_hda_unformatted, build_hda};

/// `mkhda pack HOST_DIR OUT.hda [--name VOLUME] [--driver FILE | --ata-from DISK]`.
fn pack(args: Vec<String>) {
    let (mut dir, mut out, mut name, mut driver) = (None, None, None, None);
    let mut ata_from = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--name" => name = Some(it.next().unwrap_or_else(|| usage())),
            "--driver" => driver = Some(it.next().unwrap_or_else(|| usage())),
            "--ata-from" => ata_from = Some(it.next().unwrap_or_else(|| usage())),
            _ if dir.is_none() => dir = Some(a),
            _ if out.is_none() => out = Some(a),
            _ => usage(),
        }
    }
    let (Some(dir), Some(out)) = (dir, out) else {
        usage()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let dir = std::path::Path::new(&dir);
    let p = if let Some(disk) = ata_from {
        let head = mac_core::hda::ata_driver_head_of_file(std::path::Path::new(&disk))
            .unwrap_or_else(|| {
                eprintln!("{disk}: no Apple ATA driver (initialize it with Drive Setup)");
                std::process::exit(1);
            });
        mac_core::hostpack::pack_folder_ata(dir, name.as_deref(), &head, now)
    } else {
        let driver = std::fs::read(driver.unwrap_or_else(|| "disks/apple_scsi_driver.bin".into()))
            .expect("read the Apple SCSI driver");
        mac_core::hostpack::pack_folder(dir, name.as_deref(), &driver, now)
    }
    .unwrap_or_else(|e| {
        eprintln!("pack failed: {e}");
        std::process::exit(1);
    });
    std::fs::write(&out, &p.hda).expect("write image");
    println!(
        "wrote {} ({} KB): volume \"{}\", {} files ({} decoded from MacBinary), {} folders",
        out,
        p.hda.len() / 1024,
        p.volume,
        p.files,
        p.macbinary,
        p.folders
    );
}

/// `mkhda sparse FLAT OUT [--verify]`.
fn to_sparse(args: Vec<String>) {
    let verify = args.iter().any(|a| a == "--verify");
    let paths: Vec<&String> = args.iter().filter(|a| *a != "--verify").collect();
    let [src, dst] = paths[..] else { usage() };
    let (src, dst) = (std::path::Path::new(src), std::path::Path::new(dst));
    let t = std::time::Instant::now();
    let mut shown = 0;
    let c = mac_core::sparse::convert_raw(src, dst, false, &mut |done, total| {
        let pct = done * 100 / total;
        if pct >= shown + 10 {
            shown = pct;
            eprintln!("{pct}%");
        }
        true
    })
    .unwrap_or_else(|e| {
        eprintln!("{}: {e}", src.display());
        std::process::exit(1);
    });
    println!(
        "{}: {} MB disk, {} of {} chunks stored, {} MB file, {:.1} s",
        dst.display(),
        c.size >> 20,
        c.stored,
        c.chunks,
        c.file_bytes >> 20,
        t.elapsed().as_secs_f64()
    );
    if verify {
        match mac_core::sparse::same_as_raw(src, dst) {
            Ok(true) => println!("verified: the sparse image reads back as the source"),
            Ok(false) => {
                eprintln!("verify FAILED: the images differ");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("verify: {e}");
                std::process::exit(1);
            }
        }
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("pack") {
        return pack(std::env::args().skip(2).collect());
    }
    if std::env::args().nth(1).as_deref() == Some("sparse") {
        return to_sparse(std::env::args().skip(2).collect());
    }
    let (mut driver, mut hfs, mut out, mut blank) = (None, None, None, None);
    let mut unformatted = false;
    let mut sparse = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut next = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--driver" => driver = Some(next()),
            "--hfs" => hfs = Some(next()),
            "--out" => out = Some(next()),
            "--unformatted" => unformatted = true,
            "--sparse" => sparse = true,
            "--blank-mb" => blank = Some(next().parse::<usize>().unwrap_or_else(|_| usage())),
            _ => usage(),
        }
    }
    let (Some(driver), Some(out)) = (driver, out) else {
        usage()
    };
    let driver = std::fs::read(&driver).expect("read driver");
    if sparse {
        let Some(mb) = blank else { usage() };
        let img =
            mac_core::hda::create_sparse_hda(std::path::Path::new(&out), &driver, mb, !unformatted)
                .expect("create sparse image");
        println!(
            "wrote {} (sparse, {} MB disk, {} KB on the host)",
            out,
            img.len() >> 20,
            img.allocated_bytes() >> 10
        );
        return;
    }
    let image = match (hfs, blank) {
        (Some(h), None) => build_hda(&driver, &std::fs::read(h).expect("read HFS volume")),
        (None, Some(mb)) if unformatted => blank_hda_unformatted(&driver, mb),
        (None, Some(mb)) => blank_hda(&driver, mb),
        _ => usage(),
    };
    std::fs::write(&out, &image).expect("write image");
    println!(
        "wrote {} ({} bytes, {} blocks)",
        out,
        image.len(),
        image.len() / 512
    );
}

fn usage() -> ! {
    eprintln!(
        "usage: mkhda --driver FILE (--hfs VOLUME | --blank-mb N [--sparse]) --out FILE
       mkhda pack HOST_DIR OUT.hda [--name VOLUME] [--driver FILE | --ata-from DISK]
       mkhda sparse FLAT.hda OUT.hda [--verify]"
    );
    std::process::exit(2);
}
