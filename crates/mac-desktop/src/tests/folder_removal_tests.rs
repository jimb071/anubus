use crate::builder::{settle_removed, FolderDisk, FolderSync};
use std::time::{Duration, SystemTime};

/// A file deleted in the Mac is removed from the host folder (here into
/// a list instead of the Recycle Bin) unless the host changed it after
/// the last agreement; a renamed file's old name goes too.
#[test]
fn files_deleted_in_the_mac_leave_the_host_folder_unless_changed_there() {
    let dir_scratch = mac_core::fixtures::ScratchDir::new("removal");
    let dir = dir_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for n in ["old.sit", "edited.txt", "same.txt"] {
        std::fs::write(dir.join(n), b"x").unwrap();
    }
    let agreed = SystemTime::now() + Duration::from_secs(2);
    std::fs::File::options()
        .write(true)
        .open(dir.join("edited.txt"))
        .unwrap()
        .set_modified(agreed + Duration::from_secs(60))
        .unwrap();
    let entry = |n: &str| (vec![n.to_string()], dir.join(n));
    let mut f = FolderDisk {
        id: 1,
        folder: dir.clone(),
        image: dir.join("x.hda"),
        map: vec![
            entry("old.sit"),
            entry("edited.txt"),
            entry("same.txt"),
            entry("gone"),
        ],
        since: Default::default(),
        listing: None,
        driver: 0,
        agreed,
    };
    let mut out = FolderSync::default();
    let mut removed = Vec::new();
    settle_removed(
        &mut f,
        vec![
            entry("old.sit"),
            entry("edited.txt"),
            entry("same.txt"),
            entry("gone"),
        ],
        &[dir.join("same.txt")],
        &mut out,
        &mut |p| {
            removed.push(p.to_path_buf());
            Ok(())
        },
    );
    assert_eq!(removed, [dir.join("old.sit")]);
    assert_eq!(out.trashed, [dir.join("old.sit")]);
    assert_eq!(out.kept, [dir.join("edited.txt")], "changed on the host");
    assert_eq!(f.map, [entry("edited.txt")], "the rest leave the map");
    let _ = std::fs::remove_dir_all(&dir);
}
