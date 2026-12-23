use crate::builder::{image_holds, newest_change, write_sparse};
use std::time::{Duration, SystemTime};

/// An unchanged folder packs to the same bytes (so its image is not
/// written again), and a change to a file inside moves the stamp.
#[test]
fn an_unchanged_folder_packs_the_same_and_its_image_is_kept() {
    let dir_scratch = mac_core::fixtures::ScratchDir::new("packsame");
    let dir = dir_scratch.path().to_path_buf();
    let sub = dir.join("Sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(dir.join("Read Me"), b"hello").unwrap();
    std::fs::write(sub.join("Data"), vec![7u8; 5000]).unwrap();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for p in [dir.join("Read Me"), sub.join("Data")] {
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    let stamp = newest_change(&dir).unwrap();
    let pack = |t| {
        mac_core::hostpack::pack_folder_disk(&dir, &[0; 512], None, t)
            .unwrap()
            .hda
    };
    let a = pack(stamp);
    assert!(
        a == pack(stamp),
        "the same folder and stamp, the same bytes"
    );

    let image = dir.with_extension("hda");
    assert!(!image_holds(&image, &a), "no file yet");
    std::fs::write(&image, &a).unwrap();
    assert!(!image_holds(&image, &a), "a flat image is replaced");
    write_sparse(&image, &a, &mut |_, _| true).unwrap();
    assert!(mac_core::sparse::is_sparse_file(&image));
    assert!(image_holds(&image, &a));
    let stored = std::fs::metadata(&image).unwrap().len();
    assert!(stored < a.len() as u64, "free space takes no room");
    let mut b = a.clone();
    *b.last_mut().unwrap() ^= 1;
    assert!(!image_holds(&image, &b), "one byte differs");
    assert!(!image_holds(&image, &a[..a.len() - 512]), "another length");

    // A file touched later moves the stamp, and with it the volume.
    let later = old + Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(sub.join("Data"))
        .unwrap()
        .set_modified(later)
        .unwrap();
    let moved = newest_change(&dir).unwrap();
    assert!(moved >= 1_000_003_600, "{moved}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&image);
}

#[test]
fn the_hash_sees_every_byte_including_the_tail() {
    use crate::config::fnv;
    let data: Vec<u8> = (0..1003u32).map(|i| (i * 7) as u8).collect();
    let base = fnv(&data);
    for i in [0, 7, 8, 500, 1000, 1002] {
        let mut d = data.clone();
        d[i] ^= 0x10;
        assert_ne!(fnv(&d), base, "byte {i}");
    }
    assert_ne!(fnv(&data[..1002]), base);
}
