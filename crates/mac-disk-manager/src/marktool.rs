//! `mac-disk-manager mark-driver`: gives the SCSI driver partition of an
//! older hard disk image the mark Apple's SCSI driver looks for
//! (`mac_core::hda::DRIVER_MARK`). Images Anubus made before it wrote the
//! mark do not mount beside another start-up disk on the Power Macintosh
//! 8500 and on the Beige G3's SCSI bus (docs/storage-and-hfs.md).
//!
//! ```text
//! mac-disk-manager mark-driver IMAGE [--check]
//! ```
//!
//! Only a map entry of type `Apple_Driver` or `Apple_Driver43` whose field
//! is empty is changed; another driver's own mark is kept. The image itself
//! is never written: a copy is, which is compared with the original and
//! then takes its name, the original staying as `IMAGE.bak`.

use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use mac_core::hda::{DRIVER_MARK, DRIVER_MARK_AT};
use mac_core::hfs_read::{open_file, Disk};
use mac_files::document::{container_of, Container};
use mac_files::model::FileStamp;

/// What the command was asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub image: PathBuf,
    /// Only say what the image holds.
    pub check: bool,
}

/// The usage line.
pub const USAGE: &str = "usage: mac-disk-manager mark-driver IMAGE [--check]";

/// The command's arguments (after `mark-driver`).
pub fn parse(args: &[String]) -> Result<Request, String> {
    let mut image = None;
    let mut check = false;
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ if image.is_some() => return Err(USAGE.into()),
            _ => image = Some(PathBuf::from(a)),
        }
    }
    Ok(Request {
        image: image.ok_or(USAGE)?,
        check,
    })
}

const BLOCK: u64 = 512;

/// A SCSI driver partition's entry in the map.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DriverEntry {
    /// Its number in the map, from 1.
    index: u32,
    kind: String,
    mark: u32,
}

impl DriverEntry {
    /// Where the mark is on the disk.
    fn mark_at(&self) -> u64 {
        u64::from(self.index) * BLOCK + DRIVER_MARK_AT as u64
    }
}

fn be32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// The SCSI driver entries of a hard disk's map (512-byte blocks).
fn driver_entries(disk: &dyn Disk) -> Result<Vec<DriverEntry>, String> {
    let entry = |i: u32| {
        disk.read(u64::from(i) * BLOCK, BLOCK as usize)
            .filter(|e| e.starts_with(b"PM"))
    };
    let first = entry(1)
        .filter(|_| disk.read(0, 2).as_deref() == Some(b"ER"))
        .ok_or("no Apple partition map (a disk without one has no driver to mark)")?;
    Ok((1..=be32(&first, 4).clamp(1, 256))
        .map_while(|i| entry(i).map(|e| (i, e)))
        .filter_map(|(index, e)| {
            let kind: Vec<u8> = e[48..80].iter().copied().take_while(|&c| c != 0).collect();
            let kind = String::from_utf8_lossy(&kind).into_owned();
            matches!(kind.as_str(), "Apple_Driver" | "Apple_Driver43").then(|| DriverEntry {
                index,
                kind,
                mark: be32(&e, DRIVER_MARK_AT),
            })
        })
        .collect())
}

/// `path` with `.suffix` after its whole name.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".");
    s.push(suffix);
    PathBuf::from(s)
}

/// Do what was asked. The report on success; on any error the image is as
/// it was.
pub fn run(r: &Request) -> Result<String, String> {
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", r.image.display());
    let container = container_of(&r.image).map_err(|e| at(&e))?;
    if !matches!(container, Container::Raw | Container::Sparse) {
        return Err(at(&"not a hard disk image"));
    }
    let stamp = FileStamp::of(&r.image).map_err(|e| at(&e))?;
    let entries = driver_entries(&*open_file(&r.image).map_err(|e| at(&e))?).map_err(|e| at(&e))?;
    let mut report = String::new();
    for e in &entries {
        let state = match e.mark {
            DRIVER_MARK => "marked".to_string(),
            0 => "not marked".to_string(),
            other => format!("holds another driver's mark ({other:08X}), left alone"),
        };
        report.push_str(&format!("entry {} ({}): {state}\n", e.index, e.kind));
    }
    let missing: Vec<u64> = entries
        .iter()
        .filter(|e| e.mark == 0)
        .map(DriverEntry::mark_at)
        .collect();
    if entries.is_empty() {
        report.push_str("no SCSI driver partition: nothing to mark\n");
    } else if missing.is_empty() {
        report.push_str("nothing to do\n");
    }
    if r.check || missing.is_empty() {
        return Ok(report);
    }

    let (tmp, bak) = (sibling(&r.image, "tmp"), sibling(&r.image, "bak"));
    for p in [&tmp, &bak] {
        if p.exists() {
            return Err(format!(
                "{}: already exists; move it away first",
                p.display()
            ));
        }
    }
    // A copy of a read-only file is read-only too on some systems, and on
    // the others the mark would get round the protection.
    let read_only = std::fs::metadata(&r.image)
        .map_err(|e| at(&e))?
        .permissions()
        .readonly();
    if read_only {
        return Err(at(
            &"the file is read-only; allow writing to it first, or mark a copy",
        ));
    }
    let written = write_copy(&r.image, &tmp, container, &missing).and_then(|()| {
        if FileStamp::of(&r.image).ok() == Some(stamp) {
            Ok(())
        } else {
            Err("changed by another program meanwhile".into())
        }
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(at(&e));
    }
    let renamed = std::fs::rename(&r.image, &bak).and_then(|()| {
        std::fs::rename(&tmp, &r.image).inspect_err(|_| {
            let _ = std::fs::rename(&bak, &r.image);
        })
    });
    if let Err(e) = renamed {
        let _ = std::fs::remove_file(&tmp);
        return Err(at(&e));
    }
    report.push_str(&format!(
        "mark written; the image as it was is {}\n",
        bak.display()
    ));
    Ok(report)
}

/// Copy the image to `tmp`, write the mark at each place of `marks`, and
/// check that nothing else differs.
fn write_copy(image: &Path, tmp: &Path, container: Container, marks: &[u64]) -> Result<(), String> {
    let mark = DRIVER_MARK.to_be_bytes();
    let write = || -> std::io::Result<()> {
        std::fs::copy(image, tmp)?;
        if container == Container::Sparse {
            let mut img = mac_core::sparse::SparseImage::open(tmp)?;
            for &at in marks {
                img.write_at(at, &mark)?;
            }
            return img.flush();
        }
        let mut f = std::fs::OpenOptions::new().write(true).open(tmp)?;
        for &at in marks {
            f.seek(SeekFrom::Start(at))?;
            f.write_all(&mark)?;
        }
        f.sync_all()
    };
    write().map_err(|e| e.to_string())?;
    let open = |p: &Path| open_file(p).map_err(|e| e.to_string());
    let (old, new) = (open(image)?, open(tmp)?);
    let bad = || "the copy did not read back right".to_string();
    if old.size() != new.size() {
        return Err(bad());
    }
    const PIECE: u64 = 1 << 20;
    let mut at = 0;
    while at < old.size() {
        let n = PIECE.min(old.size() - at) as usize;
        let mut want = old.read(at, n).ok_or_else(bad)?;
        // (The map is within the first piece.)
        for &m in marks.iter().filter(|_| at == 0) {
            want.get_mut(m as usize..m as usize + 4)
                .ok_or_else(bad)?
                .copy_from_slice(&mark);
        }
        if new.read(at, n).as_ref() != Some(&want) {
            return Err(bad());
        }
        at += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_core::fixtures::ScratchDir;
    use mac_core::hda;

    /// A disk as Anubus made them before the mark: its bytes, and where the
    /// mark belongs.
    fn old_disk() -> (Vec<u8>, usize) {
        let mut img = hda::blank_hda(&[0x4E, 0x75], 1);
        let e = driver_entries(&img).expect("a map");
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].mark, DRIVER_MARK, "today's disks are marked");
        let at = e[0].mark_at() as usize;
        img[at..at + 4].fill(0);
        (img, at)
    }

    fn ask(image: &Path, check: bool) -> Request {
        Request {
            image: image.to_path_buf(),
            check,
        }
    }

    #[test]
    fn the_command_line_is_read() {
        let args = |a: &[&str]| parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(args(&["d.hda"]), Ok(ask(Path::new("d.hda"), false)));
        assert_eq!(
            args(&["--check", "d.hda"]),
            Ok(ask(Path::new("d.hda"), true))
        );
        assert!(args(&[]).is_err());
        assert!(args(&["a", "b"]).is_err());
        assert!(args(&["a", "--force"]).is_err());
    }

    #[test]
    fn an_unmarked_disk_gets_the_mark_and_nothing_else_changes() {
        let dir = ScratchDir::new("mark-driver");
        let (old, at) = old_disk();
        let path = dir.join("old.hda");
        std::fs::write(&path, &old).expect("write");
        // Asked to check: nothing is written.
        let report = run(&ask(&path, true)).expect("checked");
        assert!(report.contains("not marked"), "{report}");
        assert_eq!(std::fs::read(&path).expect("read"), old);

        let report = run(&ask(&path, false)).expect("marked");
        assert!(report.contains("mark written"), "{report}");
        let mut want = old.clone();
        want[at..at + 4].copy_from_slice(&DRIVER_MARK.to_be_bytes());
        assert!(std::fs::read(&path).expect("read") == want);
        assert!(std::fs::read(sibling(&path, "bak")).expect("backup") == old);
        assert!(!sibling(&path, "tmp").exists());
        // A second time there is nothing to do, and the backup stays.
        let report = run(&ask(&path, false)).expect("again");
        assert!(report.contains("nothing to do"), "{report}");
        assert!(std::fs::read(sibling(&path, "bak")).expect("backup") == old);
    }

    #[test]
    fn a_sparse_disk_is_marked_through_its_chunks() {
        let dir = ScratchDir::new("mark-driver-sparse");
        let (old, at) = old_disk();
        let path = dir.join("old.hda");
        let mut img =
            mac_core::sparse::SparseImage::create(&path, old.len() as u64).expect("created");
        img.write_at(0, &old).expect("written");
        img.flush().expect("flushed");
        drop(img);
        run(&ask(&path, false)).expect("marked");
        assert!(mac_core::sparse::is_sparse_file(&path));
        let disk = open_file(&path).expect("opens");
        assert_eq!(
            disk.read(at as u64, 4).as_deref(),
            Some(&DRIVER_MARK.to_be_bytes()[..])
        );
    }

    #[test]
    fn a_read_only_disk_can_be_checked_but_not_marked() {
        let dir = ScratchDir::new("mark-driver-read-only");
        let (old, _) = old_disk();
        let path = dir.join("old.hda");
        std::fs::write(&path, &old).expect("write");
        let set = |on: bool| {
            let mut p = std::fs::metadata(&path).expect("there").permissions();
            p.set_readonly(on);
            std::fs::set_permissions(&path, p).expect("set");
        };
        set(true);
        let checked = run(&ask(&path, true));
        let marked = run(&ask(&path, false));
        set(false);
        assert!(checked.expect("checked").contains("not marked"));
        assert!(marked.unwrap_err().contains("read-only"));
        assert!(std::fs::read(&path).expect("read") == old);
        for left in ["tmp", "bak"] {
            assert!(!sibling(&path, left).exists(), "a .{left} was left");
        }
    }

    #[test]
    fn other_marks_other_files_and_old_backups_are_left_alone() {
        let dir = ScratchDir::new("mark-driver-refused");
        let (mut img, at) = old_disk();
        let path = dir.join("d.hda");
        std::fs::write(&path, &img).expect("write");
        let bak = sibling(&path, "bak");
        std::fs::write(&bak, b"mine").expect("write");
        assert!(run(&ask(&path, false))
            .unwrap_err()
            .contains("already exists"));
        assert_eq!(std::fs::read(&bak).expect("kept"), b"mine");
        assert!(std::fs::read(&path).expect("read") == img);

        // Another driver's mark.
        img[at..at + 4].copy_from_slice(b"ptDR");
        std::fs::write(&path, &img).expect("write");
        let report = run(&ask(&path, false)).expect("nothing to do");
        assert!(report.contains("70744452"), "{report}");
        assert!(std::fs::read(&path).expect("read") == img);

        // A volume without a partition map, and no file at all.
        let bare = dir.join("bare.img");
        std::fs::write(&bare, vec![0u8; 800 * 1024]).expect("write");
        assert!(run(&ask(&bare, false))
            .unwrap_err()
            .contains("no Apple partition map"));
        assert!(run(&ask(&dir.join("none.hda"), false)).is_err());
    }
}
