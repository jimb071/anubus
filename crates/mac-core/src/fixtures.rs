//! Reporting for tests that need files the repository cannot ship (Apple's
//! ROMs, system disks, CD images) or conditions a plain `cargo test` does not
//! meet (a release build, a GPU).
//!
//! Such a test returns early and counts as passed. So that a green run still
//! says what it did not check, every skip goes through here and is printed as
//!
//! ```text
//! skipped: missing roms/MacSE_B2E362A8.rom
//! skipped: debug build (run with --release)
//! ```
//!
//! straight to standard error (the test harness captures `eprintln!` of a
//! passing test; these lines are always shown), once per test program however
//! many tests hit the same reason.
//!
//! Tests name their files under `roms/` and `disks/`. A collection kept
//! outside the repository can stand in for those folders: with
//! `ANUBUS_FIXTURES_DIR` set, a file missing under `roms/` or `disks/` is
//! looked for under that folder, by the rest of its path ([`locate`]).
//!
//! Disk images that the app's profiles boot in place (`disks/System_7.0.1.hda`
//! and the others listed in `scripts/fixture-hashes.sha256`) change with
//! every session. A read-only golden copy of one, under a `golden/` folder
//! in `disks/` or in `ANUBUS_FIXTURES_DIR` (`golden/System_7.0.1.hda`), is
//! used before the working copy, so that the tests read the same bytes on
//! every machine whatever the app has done to `disks/`. Tests copy an image
//! they boot with [`copy`], which leaves the copy writable.
//!
//! With `ANUBUS_REQUIRE_FIXTURES=1` a missing file fails the test instead
//! ([`missing`] panics), so that a run with the collection proves every
//! test that needs it ran. Other reasons to skip (a debug build, no GPU)
//! still skip. `scripts/fixture-tests.sh` runs the suites that way.
//!
//! With `ANUBUS_FIXTURES_LOG` naming a file, every file a test asks for is
//! appended to it, one line each: the path as the documentation writes it,
//! then `found` or `missing`. A full run with it lists everything the
//! suites need (`scripts/fixture-list.sh`).

use std::collections::HashSet;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Print `skipped: <reason>`, once per process for each reason. A reason
/// that starts with `missing ` is a file the test needs: with [`required`]
/// it fails the test.
pub fn skip(reason: &str) {
    if required() && reason.starts_with("missing ") {
        panic!(
            "{reason} (ANUBUS_REQUIRE_FIXTURES is set; ANUBUS_FIXTURES_DIR is {:?})",
            std::env::var_os("ANUBUS_FIXTURES_DIR")
        );
    }
    let line = format!("skipped: {reason}");
    let first = SEEN
        .lock()
        .map(|mut seen| seen.get_or_insert_with(HashSet::new).insert(line.clone()))
        .unwrap_or(true);
    // (Silent in this crate's own unit tests, which skip nothing.)
    if first && !cfg!(test) {
        // Not `eprintln!`: the harness would keep it with the test's output.
        let _ = writeln!(std::io::stderr(), "{line}");
    }
}

/// A folder in the temporary directory for a test's copies (a disk image
/// that the test boots, which writes to it), named after `tag`, the
/// process and a count (tests run at once, several with one tag). It is
/// removed when dropped, also when the test fails: copies of failed runs
/// used to pile up (forty 1.5 GB disks). Declare it before
/// the machine that holds a file in it open, so that the machine is
/// dropped first.
pub struct ScratchDir(PathBuf);

impl ScratchDir {
    pub fn new(tag: &str) -> ScratchDir {
        // Unique within the process too: tests run in parallel threads, and
        // two with the same tag must not share a folder that the first to
        // finish removes.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("make the test's temporary folder");
        ScratchDir(dir)
    }

    /// A file in the folder.
    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The folder.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `path` as it is written in the documentation: without `..` steps and
/// relative to the repository when it lies inside it.
fn display(path: &Path) -> String {
    let mut clean = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other),
        }
    }
    let text = clean.to_string_lossy().replace('\\', "/");
    match text.find("/crates/") {
        // A path built from a crate's manifest directory that did not leave it.
        Some(_) => text,
        None => ["roms/", "disks/", "test_data/", "sounds/"]
            .iter()
            .filter_map(|dir| {
                text.rfind(&format!("/{dir}"))
                    .map(|i| text[i + 1..].to_string())
            })
            .min_by_key(String::len)
            .unwrap_or(text),
    }
}

/// Where a file a test needs is: for a disk image, its golden copy when
/// there is one ([`golden`]); else `path` itself when it is there, else,
/// with `ANUBUS_FIXTURES_DIR` set and `path` under a `roms/` or `disks/`
/// folder, the same rest of the path under that directory when it is there
/// (`disks/Macintosh/Volumes/Mac OS 8.1.hfv` as
/// `$ANUBUS_FIXTURES_DIR/Macintosh/Volumes/Mac OS 8.1.hfv`); else `path`.
pub fn locate(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    let collection = std::env::var_os("ANUBUS_FIXTURES_DIR").map(PathBuf::from);
    let found = golden(path, collection.as_deref())
        .or_else(|| path.exists().then(|| path.to_path_buf()))
        .or_else(|| {
            collection
                .as_deref()
                .and_then(|dir| relocate(path, dir))
                .filter(|p| p.exists())
        });
    log(path, found.is_some());
    found.unwrap_or_else(|| path.to_path_buf())
}

/// One line in `ANUBUS_FIXTURES_LOG`'s file, when it is set, for a file
/// under `roms/` or `disks/` (the folders the repository does not ship).
fn log(path: &Path, found: bool) {
    let Some(file) = std::env::var_os("ANUBUS_FIXTURES_LOG") else {
        return;
    };
    let shown = display(path);
    if !(shown.starts_with("roms/") || shown.starts_with("disks/")) {
        return;
    }
    let line = format!("{shown}\t{}\n", if found { "found" } else { "missing" });
    // One write per line: test programs run at once append to one file.
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// The golden copy of a file under a `disks/` folder: the same rest of the
/// path under `disks/golden/`, else under `golden/` in `collection` (the
/// `ANUBUS_FIXTURES_DIR` folder), whichever is a file first.
fn golden(path: &Path, collection: Option<&Path>) -> Option<PathBuf> {
    let parts: Vec<Component> = path.components().collect();
    let at = parts
        .iter()
        .rposition(|c| matches!(c, Component::Normal(n) if *n == "disks"))?;
    let rest: PathBuf = parts[at + 1..].iter().collect();
    if rest.as_os_str().is_empty() || rest.starts_with("golden") {
        return None;
    }
    let disks: PathBuf = parts[..=at].iter().collect();
    std::iter::once(disks.join("golden").join(&rest))
        .chain(collection.map(|dir| dir.join("golden").join(&rest)))
        .find(|p| p.is_file())
}

/// Copy a file a test needs (found with [`locate`]) to `to`, writable: a
/// golden copy is read-only, and `std::fs::copy` carries that over to a
/// copy the test then boots. A drop-in for `std::fs::copy` in tests.
pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> std::io::Result<u64> {
    let to = to.as_ref();
    let n = std::fs::copy(locate(from), to)?;
    let mut perms = std::fs::metadata(to)?.permissions();
    if perms.readonly() {
        writable(&mut perms);
        std::fs::set_permissions(to, perms)?;
    }
    Ok(n)
}

#[cfg(unix)]
fn writable(perms: &mut std::fs::Permissions) {
    use std::os::unix::fs::PermissionsExt;
    perms.set_mode(perms.mode() | 0o200);
}

#[cfg(not(unix))]
// Off Unix this clears the file's read-only attribute and nothing more;
// the lint is about Unix, where it would make the file writable by all.
#[allow(clippy::permissions_set_readonly_false)]
fn writable(perms: &mut std::fs::Permissions) {
    perms.set_readonly(false);
}

/// `path`'s part after its last `roms` or `disks` folder, under `dir`.
fn relocate(path: &Path, dir: &Path) -> Option<PathBuf> {
    let parts: Vec<Component> = path.components().collect();
    let at = parts
        .iter()
        .rposition(|c| matches!(c, Component::Normal(n) if *n == "roms" || *n == "disks"))?;
    let rest: PathBuf = parts[at + 1..].iter().collect();
    (!rest.as_os_str().is_empty()).then(|| dir.join(rest))
}

/// `ANUBUS_REQUIRE_FIXTURES` is set to something other than `0` or empty:
/// a missing file is a failure, not a skip.
pub fn required() -> bool {
    std::env::var_os("ANUBUS_REQUIRE_FIXTURES").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Print `skipped: missing <file>` for a file a test needs; with
/// [`required`], fail the test instead.
pub fn missing(path: impl AsRef<Path>) {
    skip(&format!("missing {}", display(path.as_ref())));
}

/// Read a file a test needs; a file that is not there is reported with
/// [`missing`]. A drop-in for `std::fs::read` in tests.
pub fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let path = path.as_ref();
    let result = std::fs::read(locate(path));
    if result.is_err() {
        missing(path);
    }
    result
}

/// Read the first of several places a file a test needs may be in; when it
/// is in none of them the first (the documented place) is reported with
/// [`missing`].
pub fn read_any<P: AsRef<Path>>(paths: &[P]) -> Option<Vec<u8>> {
    let found = paths.iter().find_map(|p| std::fs::read(locate(p)).ok());
    if found.is_none() {
        if let Some(first) = paths.first() {
            missing(first);
        }
    }
    found
}

/// The file a test needs is there; if not it is reported with [`missing`].
pub fn exists(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    let there = locate(path).is_file();
    if !there {
        missing(path);
    }
    there
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_shown_as_the_documentation_writes_them() {
        let root = Path::new("C:/work/mac_classic/crates/mac-classic");
        assert_eq!(
            display(&root.join("../../roms/MacSE_B2E362A8.rom")),
            "roms/MacSE_B2E362A8.rom"
        );
        assert_eq!(
            display(&root.join("../..").join("disks/System_7.0.1.hda")),
            "disks/System_7.0.1.hda"
        );
        assert_eq!(
            display(Path::new(
                "/home/u/mac_classic/disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso"
            )),
            "disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso"
        );
        // Somewhere else entirely (an override from the environment): as given.
        assert_eq!(display(Path::new("D:/images/cd.iso")), "D:/images/cd.iso");
    }

    /// A path under `roms/` or `disks/` moves to the collection's folder
    /// by the rest of its path; others do not move.
    #[test]
    fn paths_under_roms_and_disks_move_to_the_collection() {
        let dir = Path::new("/collection");
        assert_eq!(
            relocate(Path::new("../../disks/Macintosh/Volumes/a.hfv"), dir),
            Some(dir.join("Macintosh/Volumes/a.hfv"))
        );
        assert_eq!(
            relocate(Path::new("roms/68040/q.rom"), dir),
            Some(dir.join("68040/q.rom"))
        );
        assert_eq!(relocate(Path::new("test_data/x.json"), dir), None);
        assert_eq!(relocate(Path::new("disks"), dir), None);
        // A file that is there is used where it is.
        let here = std::env::temp_dir();
        assert_eq!(locate(&here), here);
    }

    /// A disk image's golden copy, in `disks/golden/` or the collection's
    /// `golden/`, comes before the working copy; a copy of it is writable.
    #[test]
    fn a_golden_copy_comes_first_and_copies_of_it_are_writable() {
        let scratch = ScratchDir::new("fixtures-golden");
        let disks = scratch.join("disks");
        let collection = scratch.join("collection");
        std::fs::create_dir_all(disks.join("golden/sub")).unwrap();
        std::fs::create_dir_all(collection.join("golden")).unwrap();
        let work = disks.join("sub/a.dsk");
        assert_eq!(golden(&work, Some(&collection)), None);
        std::fs::write(collection.join("golden/sub.dsk"), [2]).unwrap();
        assert_eq!(
            golden(&disks.join("sub.dsk"), Some(&collection)),
            Some(collection.join("golden/sub.dsk"))
        );
        let gold = disks.join("golden/sub/a.dsk");
        std::fs::write(&gold, [1]).unwrap();
        assert_eq!(golden(&work, None), Some(gold.clone()));
        assert_eq!(locate(&work), gold);
        // The golden copy itself, and paths outside `disks/`, are not moved.
        assert_eq!(golden(&gold, Some(&collection)), None);
        assert_eq!(golden(Path::new("roms/a.rom"), Some(&collection)), None);

        let mut perms = std::fs::metadata(&gold).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&gold, perms).unwrap();
        let to = scratch.join("boot.dsk");
        assert_eq!(copy(&work, &to).unwrap(), 1);
        assert_eq!(std::fs::read(&to).unwrap(), [1]);
        assert!(!std::fs::metadata(&to).unwrap().permissions().readonly());
        // (Removing the folder needs the golden copy writable on Windows.)
        let mut perms = std::fs::metadata(&gold).unwrap().permissions();
        writable(&mut perms);
        std::fs::set_permissions(&gold, perms).unwrap();
    }

    #[test]
    fn a_missing_file_is_an_error_and_a_present_one_is_read() {
        let scratch = ScratchDir::new("fixtures");
        let dir = scratch.path().to_path_buf();
        let file = dir.join("there.bin");
        std::fs::write(&file, [1, 2, 3]).unwrap();
        assert_eq!(read(&file).unwrap(), [1, 2, 3]);
        assert!(exists(&file));
        if required() {
            // Absent files fail the test in that mode; the rest is checked
            // without it.
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert!(read(dir.join("roms/absent.rom")).is_err());
        assert_eq!(
            read_any(&[dir.join("roms/absent.rom"), file.clone()]),
            Some(vec![1, 2, 3])
        );
        assert_eq!(read_any(&[dir.join("roms/absent.rom")]), None);
        assert!(!exists(dir.join("roms/absent.rom")));
    }
}
