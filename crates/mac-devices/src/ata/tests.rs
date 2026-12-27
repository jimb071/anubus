use super::*;
use crate::dbdma::{self, DmaDevice};

/// A 64-sector disk whose sector `n` is filled with a pattern of `n`.
fn disk_image() -> Vec<u8> {
    (0..64 * SECTOR)
        .map(|i| ((i / SECTOR) as u8).wrapping_mul(3) ^ (i as u8))
        .collect()
}

/// A 40-block disc whose block `n` is filled with a pattern of `n`.
fn disc_image() -> Vec<u8> {
    (0..40 * CD_BLOCK)
        .map(|i| ((i / CD_BLOCK) as u8).wrapping_mul(5) ^ ((i >> 3) as u8))
        .collect()
}

fn disk_channel() -> AtaChannel {
    let mut c = AtaChannel::new();
    c.attach(0, Drive::disk(disk_image()));
    c
}

/// WRITE BUFFER then READ BUFFER: the sector goes into the drive's
/// buffer and comes back, and the disk is untouched (Drive Setup's
/// data-path test; an abort made its initialization fail on the LC 580).
#[test]
fn write_buffer_and_read_buffer_return_the_sector() {
    let mut c = disk_channel();
    let before = c.drives[0].as_ref().unwrap().image.clone();
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xE8);
    assert_eq!(c.read(7), st::DRDY | st::DSC | st::DRQ);
    for i in 0..512 {
        c.write(0, (i * 7) as u8);
    }
    assert_eq!(c.read(7), st::DRDY | st::DSC, "taken, no error");
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xE4);
    assert_eq!(c.read(7) & st::DRQ, st::DRQ);
    let back = read_data(&mut c, 512);
    assert!(back.iter().enumerate().all(|(i, &b)| b == (i * 7) as u8));
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    assert_eq!(c.error_count, 0);
    assert_eq!(c.drives[0].as_ref().unwrap().image, before);
}

fn cd_channel() -> AtaChannel {
    let mut c = AtaChannel::new();
    c.attach(0, Drive::cdrom(Some(disc_image())));
    c
}

/// Issue a command with the task file (features, count, lba0-2, device).
fn cmd(c: &mut AtaChannel, tf: [u8; 6], command: u8) {
    for (i, v) in tf.iter().enumerate() {
        c.write(1 + i as u8, *v);
    }
    c.write(7, command);
}

fn read_data(c: &mut AtaChannel, n: usize) -> Vec<u8> {
    (0..n).map(|_| c.read(0)).collect()
}

/// Send an ATAPI packet in PIO mode and collect the data it returns.
fn packet(c: &mut AtaChannel, p: [u8; 12]) -> Vec<u8> {
    cmd(c, [0, 0, 0, 0xFE, 0xFF, 0xA0], 0xA0);
    assert_eq!(c.read(7) & (st::DRQ | st::BSY), st::DRQ, "packet wanted");
    assert_eq!(c.read(2), 1, "command phase");
    for b in p {
        c.write(0, b);
    }
    let mut out = Vec::new();
    while c.read(0x16) & st::DRQ != 0 {
        assert_eq!(c.read(2), 2, "data to the host");
        let n = usize::from(c.read(4)) | usize::from(c.read(5)) << 8;
        assert!(n > 0);
        assert!(c.irq());
        c.read(7);
        out.extend(read_data(c, n));
    }
    assert_eq!(c.read(2), 3, "status phase");
    assert!(c.irq(), "completion interrupt");
    out
}

#[test]
fn a_reset_leaves_the_signature_of_each_kind_of_drive() {
    let mut c = disk_channel();
    assert_eq!((c.read(2), c.read(3), c.read(4), c.read(5)), (1, 1, 0, 0));
    assert_eq!(c.read(1), 1, "diagnostic code");
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    let mut c = cd_channel();
    assert_eq!(
        (c.read(2), c.read(3), c.read(4), c.read(5)),
        (1, 1, 0x14, 0xEB)
    );
    assert_eq!(c.read(7), 0, "a packet device keeps DRDY clear");
    // No drive: the bus reads zero; the device register is a latch.
    let mut c = AtaChannel::new();
    assert_eq!((c.read(7), c.read(2), c.read(0x16)), (0, 0, 0));
    c.write(6, 0xB0);
    assert_eq!(c.read(6), 0xB0);
    // The slave position alone.
    c.attach(1, Drive::disk(disk_image()));
    c.write(6, 0xA0);
    assert_eq!(c.read(7), 0, "no master");
    c.write(6, 0xB0);
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    // SRST: busy while it is set, the signature when it is released.
    let mut c = disk_channel();
    c.write(3, 0x77);
    c.write(0x16, 0x0E);
    assert_eq!(c.read(0x16), st::BSY);
    c.write(0x16, 0x08);
    assert_eq!((c.read(7), c.read(3)), (st::DRDY | st::DSC, 1));
}

/// A CD-ROM drive and a hard disk on one cable each show their own type
/// after a reset, and a command to one leaves the other's: Mac OS X's ATA
/// driver looks there to choose IDENTIFY DEVICE or IDENTIFY PACKET DEVICE,
/// and never found a disk behind a CD-ROM drive while the two shared one
/// set of registers.
#[test]
fn each_drive_on_a_cable_keeps_its_own_signature() {
    let types = |c: &mut AtaChannel| {
        [0xA0, 0xB0].map(|unit| {
            c.write(6, unit);
            (c.read(4), c.read(5))
        })
    };
    let mut c = cd_channel();
    c.attach(1, Drive::disk(disk_image()));
    let (cd, disk) = ((0x14, 0xEB), (0, 0));
    assert_eq!(types(&mut c), [cd, disk]);
    c.write(0x16, 0x0C);
    c.write(0x16, 0x08);
    assert_eq!(types(&mut c), [cd, disk], "after a software reset");
    // The drive is asked who it is; the disk's registers are untouched.
    c.write(6, 0xA0);
    c.write(7, 0xA1);
    c.read(7);
    read_data(&mut c, 512);
    assert_eq!(types(&mut c), [cd, disk], "after a command");
    // An error is its drive's own.
    c.write(6, 0xB0);
    c.write(7, 0xA1);
    assert_eq!(c.read(1), ABRT, "the disk is no packet device");
    c.write(6, 0xA0);
    assert_ne!(c.read(1), ABRT);
    // What the host writes reaches both.
    c.write(4, 0x55);
    assert_eq!(types(&mut c), [(0x55, 0xEB), (0x55, 0)]);
    // The diagnostic is for both, whichever is selected.
    c.write(6, 0xB0);
    c.write(7, 0x90);
    assert_eq!(types(&mut c), [cd, disk], "after the diagnostic");
}

#[test]
fn identify_describes_the_disk() {
    let mut c = disk_channel();
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xEC);
    assert!(c.irq());
    assert_eq!(c.read(7), st::DRDY | st::DSC | st::DRQ);
    assert!(!c.irq(), "reading the status acknowledges the interrupt");
    let d = read_data(&mut c, 512);
    let w = |i: usize| u16::from_le_bytes([d[2 * i], d[2 * i + 1]]);
    assert_eq!(w(0), 0x0040);
    assert_eq!((w(3), w(6)), (16, 63));
    assert_eq!(u32::from(w(60)) | u32::from(w(61)) << 16, 64, "LBA sectors");
    assert_eq!(w(49) & 0x0300, 0x0300, "LBA and DMA");
    // Strings are byte-swapped per word: "MAC-CLASSIC HARDDISK".
    assert_eq!(&d[54..58], b"AM-CLCSAIS"[..4].as_ref());
    assert_eq!(c.read(7), st::DRDY | st::DSC, "the data phase is over");
    // The same command to a CD-ROM drive is aborted with its signature.
    let mut c = cd_channel();
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xEC);
    assert_eq!(c.read(7) & st::ERR, st::ERR);
    assert_eq!((c.read(1), c.read(4), c.read(5)), (ABRT, 0x14, 0xEB));
    // IDENTIFY PACKET DEVICE answers.
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xA1);
    assert_eq!(c.read(7) & st::DRQ, st::DRQ);
    let d = read_data(&mut c, 512);
    assert_eq!(u16::from_le_bytes([d[0], d[1]]), 0x85C0);
    assert_eq!(c.read(7) & st::DRQ, 0);
}

#[test]
fn pio_reads_and_writes_move_sectors_with_an_interrupt_per_block() {
    let mut c = disk_channel();
    let image = disk_image();
    // READ SECTORS: 3 sectors from LBA 5.
    cmd(&mut c, [0, 3, 5, 0, 0, 0xE0], 0x20);
    let mut got = Vec::new();
    for n in 0..3 {
        assert!(c.irq(), "sector {n} is announced");
        assert_eq!(c.read(7), st::DRDY | st::DSC | st::DRQ);
        got.extend(read_data(&mut c, 512));
    }
    assert_eq!(got, image[5 * 512..8 * 512]);
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    assert!(!c.irq(), "no interrupt after the last block of a read");
    // CHS addressing with the reported geometry: C 0, H 1, S 2 = LBA 64.
    let mut big = AtaChannel::new();
    big.attach(
        0,
        Drive::disk((0..200 * SECTOR).map(|i| (i / SECTOR) as u8).collect()),
    );
    cmd(&mut big, [0, 1, 2, 0, 0, 0xA1], 0x20);
    assert_eq!(read_data(&mut big, 512), vec![64u8; 512]);
    // READ SECTORS EXT: the high-order bytes are written first.
    cmd(&mut big, [0, 0, 0, 0, 0, 0xE0], 0);
    for (r, v) in [
        (2u8, 0u8),
        (3, 0),
        (4, 0),
        (5, 0),
        (2, 2),
        (3, 150),
        (4, 0),
        (5, 0),
    ] {
        big.write(r, v);
    }
    big.write(7, 0x24);
    assert_eq!(
        read_data(&mut big, 1024),
        [vec![150u8; 512], vec![151u8; 512]].concat()
    );
    // WRITE SECTORS: 2 sectors to LBA 9.
    cmd(&mut c, [0, 2, 9, 0, 0, 0xE0], 0x30);
    assert_eq!(c.read(7), st::DRDY | st::DSC | st::DRQ);
    assert!(
        !c.irq(),
        "the first block is asked for without an interrupt"
    );
    for i in 0..512 {
        c.write(0, i as u8);
    }
    assert!(c.irq(), "the second block is asked for");
    assert_eq!(c.read(7) & st::DRQ, st::DRQ);
    for _ in 0..512 {
        c.write(0, 0xEE);
    }
    assert!(c.irq(), "written");
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    let d = c.drives[0].as_ref().unwrap();
    let img = d.image.as_ref().unwrap();
    assert!((0..512).all(|i| img[9 * 512 + i] == i as u8));
    assert_eq!(&img[10 * 512..11 * 512], &[0xEE; 512][..]);
    assert_eq!(
        img[11 * 512],
        image[11 * 512],
        "the next sector is untouched"
    );
    assert!(d.dirty);
    assert_eq!((d.blocks_read, d.blocks_written), (3, 2));
    // Past the end of the disk: aborted.
    cmd(&mut c, [0, 2, 63, 0, 0, 0xE0], 0x20);
    assert_eq!(c.read(7) & st::ERR, st::ERR);
    assert_eq!(c.read(1), ABRT);
    cmd(&mut c, [0, 2, 63, 0, 0, 0xE0], 0x30);
    assert_eq!(c.read(7) & (st::ERR | st::DRQ), st::ERR);
    // nIEN masks the interrupt line.
    c.write(0x16, 0x0A);
    cmd(&mut c, [0, 1, 0, 0, 0, 0xE0], 0x20);
    assert!(!c.irq());
    c.write(0x16, 0x08);
    assert!(c.irq());
}

#[test]
fn housekeeping_commands_answer() {
    let mut c = disk_channel();
    // SET FEATURES (transfer mode: multiword DMA 1), INITIALIZE DEVICE
    // PARAMETERS, FLUSH CACHE, IDLE IMMEDIATE, RECALIBRATE, READ VERIFY.
    for (tf, command) in [
        ([3, 0x21, 0, 0, 0, 0xA0], 0xEFu8),
        ([0, 63, 0, 0, 0, 0xAF], 0x91),
        ([0, 0, 0, 0, 0, 0xA0], 0xE7),
        ([0, 0, 0, 0, 0, 0xA0], 0xE1),
        ([0, 0, 0, 0, 0, 0xA0], 0x10),
        ([0, 4, 60, 0, 0, 0xE0], 0x40),
    ] {
        cmd(&mut c, tf, command);
        assert!(c.irq(), "command {command:02x}");
        assert_eq!(c.read(7), st::DRDY | st::DSC, "command {command:02x}");
    }
    // CHECK POWER MODE: active.
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xE5);
    assert_eq!((c.read(7), c.read(2)), (st::DRDY | st::DSC, 0xFF));
    // The selected DMA mode shows in IDENTIFY word 63.
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xEC);
    let d = read_data(&mut c, 512);
    assert_eq!(u16::from_le_bytes([d[126], d[127]]), 0x0207);
    // SET MULTIPLE MODE takes powers of two up to 16.
    cmd(&mut c, [0, 8, 0, 0, 0, 0xA0], 0xC6);
    assert_eq!(c.read(7) & st::ERR, 0);
    cmd(&mut c, [0, 5, 0, 0, 0, 0xA0], 0xC6);
    assert_eq!(c.read(7) & st::ERR, st::ERR);
    // READ MULTIPLE: 8 sectors per interrupt.
    cmd(&mut c, [0, 16, 0, 0, 0, 0xE0], 0xC4);
    assert!(c.irq());
    c.read(7);
    read_data(&mut c, 8 * 512 - 1);
    assert!(!c.irq());
    c.read(0);
    assert!(c.irq(), "the second block of eight");
    // An unknown command and a packet command to a disk are aborted.
    for command in [0xA0u8, 0xA1, 0x08, 0xFE] {
        cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], command);
        assert_eq!(
            (c.read(7) & st::ERR, c.read(1)),
            (st::ERR, ABRT),
            "{command:02x}"
        );
    }
    assert!(c.log.len() >= 10 && c.log.last() == Some(&(0, 0xFE)));
}

/// READ DMA and WRITE DMA through a DBDMA channel: descriptors in memory,
/// residual counts, the drive's interrupt at the end of the transfer.
/// A disk in a sparse image file: its size is the image's, sectors
/// are read and written in the file, and a clone of the drive is
/// another handle on the same file.
#[test]
fn a_sparse_image_file_is_a_disk_in_place() {
    use mac_core::sparse::SparseImage;
    let dir = std::env::temp_dir().join(format!("atasparse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("disk.hda");
    // 2,047 MB: far more than is ever held in memory.
    const SIZE: u64 = 2047 << 20;
    let mut c = AtaChannel::new();
    c.attach(
        0,
        Drive::sparse_disk(SparseImage::create(&path, SIZE).unwrap()),
    );
    let d = c.drives[0].as_ref().unwrap();
    assert_eq!(d.blocks(), SIZE / 512);
    assert!(d.image.is_none());
    // IDENTIFY DEVICE reports the sectors.
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xEC);
    let id = read_data(&mut c, 512);
    let w = |n: usize| u32::from(id[2 * n + 1]) << 8 | u32::from(id[2 * n]);
    assert_eq!(u64::from(w(60) | w(61) << 16), SIZE / 512);
    // WRITE SECTORS at LBA 4,000,000 (beyond 1.9 GB), then read back.
    let lba = 4_000_000u32;
    let tf = [0, 1, lba as u8, (lba >> 8) as u8, (lba >> 16) as u8, 0xE0];
    cmd(&mut c, tf, 0x30);
    for i in 0..512 {
        c.data_write((i % 251) as u8);
    }
    assert_eq!(c.read(7) & (st::ERR | st::DRQ), 0);
    cmd(&mut c, tf, 0x20);
    let back = read_data(&mut c, 512);
    assert!(back.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
    // A sector never written reads as zeros; one past the end fails.
    cmd(&mut c, [0, 1, 9, 0, 0, 0xE0], 0x20);
    assert_eq!(read_data(&mut c, 512), vec![0u8; 512]);
    let d = c.drives[0].as_ref().unwrap();
    assert!(d.dirty && d.blocks_written == 1);
    // The bytes are in the file: another handle and a clone see them.
    let again = SparseImage::open(&path).unwrap();
    let mut buf = [0u8; 4];
    again.read_at(u64::from(lba) * 512, &mut buf).unwrap();
    assert_eq!(buf, [0, 1, 2, 3]);
    let twin = d.clone();
    assert_eq!(twin.blocks(), SIZE / 512);
    assert!(std::fs::metadata(&path).unwrap().len() < 4 << 20);
    drop((c, twin, again));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A DVD of 5 GiB in a sparse image file: blocks beyond 2 GiB and
/// beyond 4 GiB (where a 32-bit byte offset has wrapped) are read
/// from where they are, and the drive is a DVD-ROM drive while the
/// disc is in it.
#[test]
fn a_dvd_is_read_beyond_2_and_4_gib_and_the_drive_says_what_it_is() {
    use mac_core::sparse::SparseImage;
    let dir = std::env::temp_dir().join(format!("atadvd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tiger.iso.sparse");
    const BLOCKS: u64 = 5 * (1 << 30) / 2048;
    let mut disc = SparseImage::create(&path, BLOCKS * 2048).unwrap();
    // Marked blocks: the first, one each side of 2 GiB and 4 GiB, the
    // last. Each begins with its own number.
    let marks = [
        0u64,
        (1 << 20) - 1,
        1 << 20,
        (1 << 21) - 1,
        1 << 21,
        (1 << 21) + 12_345,
        BLOCKS - 1,
    ];
    for lba in marks {
        let mut b = vec![(lba % 251) as u8; 2048];
        b[..8].copy_from_slice(&lba.to_be_bytes());
        disc.write_at(lba * 2048, &b).unwrap();
    }
    let mut c = AtaChannel::new();
    c.attach(0, Drive::cdrom_sparse(disc));
    let d = c.drives[0].as_ref().unwrap();
    assert!(d.present() && d.is_dvd() && d.image.is_none());
    assert_eq!(d.blocks(), BLOCKS);
    // READ CAPACITY: the last block's number takes 22 bits.
    let cap = packet(&mut c, [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(cap[..4], ((BLOCKS - 1) as u32).to_be_bytes());
    assert_eq!(cap[4..], [0, 0, 8, 0]);
    for lba in marks {
        let a = (lba as u32).to_be_bytes();
        // READ (10) of one block, and READ (12).
        for p in [
            [0x28, 0, a[0], a[1], a[2], a[3], 0, 0, 1, 0, 0, 0],
            [0xA8, 0, a[0], a[1], a[2], a[3], 0, 0, 0, 1, 0, 0],
        ] {
            let got = packet(&mut c, p);
            assert_eq!(got.len(), 2048, "block {lba}");
            assert_eq!(got[..8], lba.to_be_bytes(), "block {lba}");
            assert!(got[8..].iter().all(|b| *b == (lba % 251) as u8));
        }
    }
    // Two blocks across the 4 GiB line come from both sides of it.
    let a = ((1u32 << 21) - 1).to_be_bytes();
    let got = packet(&mut c, [0x28, 0, a[0], a[1], a[2], a[3], 0, 0, 2, 0, 0, 0]);
    assert_eq!(got[..8], ((1u64 << 21) - 1).to_be_bytes());
    assert_eq!(got[2048..2056], (1u64 << 21).to_be_bytes());
    // A block nothing was written to is zeros; one past the end is
    // refused (illegal request, address out of range).
    let got = packet(&mut c, [0x28, 0, 0, 0x20, 0, 7, 0, 0, 1, 0, 0, 0]);
    assert_eq!(got, vec![0u8; 2048]);
    let a = (BLOCKS as u32).to_be_bytes();
    assert!(packet(&mut c, [0x28, 0, a[0], a[1], a[2], a[3], 0, 0, 1, 0, 0, 0]).is_empty());
    let sense = packet(&mut c, [0x03, 0, 0, 0, 18, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((sense[2], sense[12]), (5, 0x21));

    // INQUIRY and IDENTIFY PACKET DEVICE name a DVD-ROM drive.
    let inq = packet(&mut c, [0x12, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((inq[0], inq[1]), (5, 0x80));
    assert_eq!(&inq[16..32], b"DVD-ROM DRIVE   ");
    cmd(&mut c, [0, 0, 0, 0, 0, 0xA0], 0xA1);
    let id = read_data(&mut c, 512);
    let model: Vec<u8> = id[54..94].chunks(2).flat_map(|w| [w[1], w[0]]).collect();
    assert!(model.starts_with(b"MAC-CLASSIC DVD-ROM "));
    // The capabilities page: reads DVD-ROM.
    let page = packet(&mut c, [0x5A, 0, 0x2A, 0, 0, 0, 0, 0, 64, 0, 0, 0]);
    assert_eq!((page[8], page[10] & 0x08), (0x2A, 0x08));

    // GET CONFIGURATION: the current profile is DVD-ROM, and the
    // features are there in order.
    let conf = packet(&mut c, [0x46, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(
        u32::from_be_bytes([conf[0], conf[1], conf[2], conf[3]]) as usize,
        conf.len() - 4
    );
    assert_eq!(conf[6..8], [0x00, 0x10]);
    let mut features = Vec::new();
    let mut at = 8;
    while at < conf.len() {
        features.push((
            u16::from_be_bytes([conf[at], conf[at + 1]]),
            conf[at + 2] & 1,
        ));
        at += 4 + usize::from(conf[at + 3]);
    }
    assert_eq!(
        features,
        [
            (0x0000, 1),
            (0x0001, 1),
            (0x0002, 1),
            (0x0003, 1),
            (0x0010, 1),
            (0x001E, 0),
            (0x001F, 1)
        ]
    );
    // The profile list: DVD-ROM current, CD-ROM not.
    assert_eq!(conf[12..20], [0x00, 0x10, 1, 0, 0x00, 0x08, 0, 0]);
    // One feature (DVD read), and the current ones from 0x0010 on.
    let one = packet(&mut c, [0x46, 2, 0x00, 0x1F, 0, 0, 0, 0, 64, 0, 0, 0]);
    assert_eq!(one[8..], [0x00, 0x1F, 1, 0]);
    let cur = packet(&mut c, [0x46, 1, 0x00, 0x10, 0, 0, 0, 0, 64, 0, 0, 0]);
    assert_eq!(cur.len(), 8 + 12 + 4, "random readable and DVD read");
    // A short allocation length cuts the answer (the header is asked
    // for first).
    assert_eq!(
        packet(&mut c, [0x46, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0]),
        conf[..8]
    );

    // READ DVD STRUCTURE, physical format: a DVD-ROM, two layers
    // (5 GiB is more than one holds), the data area from 0x030000.
    let phys = packet(&mut c, [0xAD, 0, 0, 0, 0, 0, 0, 0, 0x08, 0x04, 0, 0]);
    assert_eq!(phys.len(), 2052);
    assert_eq!(phys[..4], [0x08, 0x02, 0, 0]);
    assert_eq!((phys[4] >> 4, phys[6] >> 5 & 3, phys[6] & 0xF), (0, 1, 1));
    assert_eq!(phys[8..12], [0, 0x03, 0, 0]);
    let end = 0x03_0000 + BLOCKS - 1;
    assert_eq!(phys[12..16], (end as u32).to_be_bytes());
    // Copyright information: none. An unknown format is refused.
    let copy = packet(&mut c, [0xAD, 0, 0, 0, 0, 0, 0, 1, 0, 8, 0, 0]);
    assert_eq!(copy, [0, 6, 0, 0, 0, 0, 0, 0]);
    assert!(packet(&mut c, [0xAD, 0, 0, 0, 0, 0, 0, 0x7F, 0, 8, 0, 0]).is_empty());
    assert_ne!(c.read(7) & st::ERR, 0);
    // The table of contents: the lead-out's time has run out of
    // minutes; its block address is whole.
    let toc = packet(&mut c, [0x43, 2, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0]);
    assert_eq!(toc[16..20], [0, 255, 59, 74]);
    let toc = packet(&mut c, [0x43, 0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0]);
    assert_eq!(toc[16..20], (BLOCKS as u32).to_be_bytes());

    // Ejected, the drive is empty; a CD put in makes it the CD-ROM
    // drive again, which knows neither DVD command.
    assert!(packet(&mut c, [0x1B, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]).is_empty());
    let d = c.drives[0].as_mut().unwrap();
    assert!(!d.present() && !d.is_dvd());
    assert!(d.change_disc(Some(disc_image())));
    packet(&mut c, [0; 12]); // the unit attention
    let inq = packet(&mut c, [0x12, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&inq[16..22], b"CD-ROM");
    for op in [0x46, 0xAD] {
        assert!(packet(&mut c, [op, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0]).is_empty());
        let sense = packet(&mut c, [0x03, 0, 0, 0, 18, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((sense[2], sense[12]), (5, 0x20), "{op:#X}");
    }
    assert!(std::fs::metadata(&path).unwrap().len() < 16 << 20);
    drop(c);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An in-memory disk or disc: a block number whose byte offset does
/// not fit the image is refused, not wrapped.
#[test]
fn a_block_beyond_an_in_memory_image_is_refused_whatever_its_number() {
    let d = Drive::disk(disk_image());
    assert!(d.read_blocks(63, SECTOR, SECTOR).is_some());
    assert!(d.read_blocks(64, SECTOR, SECTOR).is_none());
    // 2^55 sectors of 512 bytes are 2^64 bytes: the multiplication
    // itself overflows.
    assert!(d.read_blocks(1 << 55, SECTOR, SECTOR).is_none());
    // 2^23 sectors are 4 GiB: 32 bits of byte offset would wrap to 0.
    assert!(d.read_blocks(1 << 23, SECTOR, SECTOR).is_none());
    let cd = Drive::cdrom(Some(disc_image()));
    assert!(!cd.is_dvd());
    assert!(cd.read_blocks(1 << 21, CD_BLOCK, CD_BLOCK).is_none());
    assert_eq!(msf_of(0), [0, 2, 0]);
    assert_eq!(msf_of(CD_MAX_BLOCKS), [80, 2, 0]);
    assert_eq!(msf_of(2_000_000), [255, 59, 74]);
}

#[test]
fn dma_reads_and_writes_go_through_the_dbdma_channel() {
    let mut mem = vec![0u8; 0x8000];
    let image = disk_image();
    let mut c = disk_channel();
    let mut ch = dbdma::Channel::new();
    let desc = |mem: &mut [u8], at: usize, command: u16, req: u16, address: u32| {
        mem[at..at + 2].copy_from_slice(&req.to_le_bytes());
        mem[at + 2..at + 4].copy_from_slice(&(command << 12).to_le_bytes());
        mem[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
        mem[at + 8..at + 16].fill(0xEE);
    };
    let res = |mem: &[u8], at: usize| u16::from_le_bytes([mem[at + 12], mem[at + 13]]);
    let run = (dbdma::status::RUN << 16) | dbdma::status::RUN;
    // The channel is started first and waits for the drive.
    desc(&mut mem, 0x100, dbdma::cmd::INPUT_MORE, 1024, 0x1000);
    desc(&mut mem, 0x110, dbdma::cmd::INPUT_LAST, 2048, 0x1400);
    desc(&mut mem, 0x120, dbdma::cmd::STOP, 0, 0);
    ch.write(dbdma::reg::COMMAND_PTR_LO, 0x100, &mut mem, &mut c);
    ch.write(dbdma::reg::CONTROL, run, &mut mem, &mut c);
    assert!(ch.running(), "waiting for the drive");
    assert_eq!(res(&mem, 0x100), 0xEEEE);
    // READ DMA: 4 sectors from LBA 20 (2048 bytes: the second buffer is
    // only half used).
    cmd(&mut c, [0, 4, 20, 0, 0, 0xE0], 0xC8);
    assert_eq!(c.read(0x16) & st::DRQ, st::DRQ);
    assert!(!c.irq());
    ch.run(&mut mem, &mut c);
    assert_eq!(mem[0x1000..0x1400], image[20 * 512..22 * 512]);
    assert_eq!(mem[0x1400..0x1800], image[22 * 512..24 * 512]);
    assert_eq!(mem[0x1800], 0);
    assert_eq!((res(&mem, 0x100), res(&mem, 0x110)), (0, 1024));
    assert!(c.irq(), "the drive interrupts when the transfer is over");
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    assert!(!ch.running(), "on the STOP");
    assert!(c.dma_done());

    // WRITE DMA: 2 sectors to LBA 30 from two buffers.
    ch.write(
        dbdma::reg::CONTROL,
        dbdma::status::RUN << 16,
        &mut mem,
        &mut c,
    );
    for i in 0..1024 {
        mem[0x2000 + i] = (i / 3) as u8;
    }
    desc(&mut mem, 0x200, dbdma::cmd::OUTPUT_MORE, 512, 0x2000);
    desc(&mut mem, 0x210, dbdma::cmd::OUTPUT_LAST, 512, 0x2200);
    desc(&mut mem, 0x220, dbdma::cmd::STOP, 0, 0);
    cmd(&mut c, [0, 2, 30, 0, 0, 0xE0], 0xCA);
    assert!(!c.dma_done(), "a new command");
    ch.write(dbdma::reg::COMMAND_PTR_LO, 0x200, &mut mem, &mut c);
    ch.write(dbdma::reg::CONTROL, run, &mut mem, &mut c);
    let img = c.drives[0].as_ref().unwrap().image.as_ref().unwrap();
    assert!((0..1024).all(|i| img[30 * 512 + i] == (i / 3) as u8));
    assert_eq!((res(&mem, 0x200), res(&mem, 0x210)), (0, 0));
    assert!(c.irq());
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    // Out of range: aborted before any DMA.
    cmd(&mut c, [0, 9, 60, 0, 0, 0xE0], 0xC8);
    assert_eq!(c.read(7) & st::ERR, st::ERR);
    let mut scratch = [0u8; 16];
    assert_eq!(c.dma_read(&mut scratch), 0);
    assert_eq!(c.dma_write(&scratch), 0);
}

/// What the Mac OS ROM and the `.AppleCD` driver of a Mac OS 8.5 disc
/// ask for beyond the plain reads.
#[test]
fn atapi_read_cd_the_full_toc_and_set_speed() {
    let mut c = cd_channel();
    let image = disc_image();
    // READ CD, user data only: 2 blocks from block 5.
    let data = packet(&mut c, [0xBE, 0, 0, 0, 0, 5, 0, 0, 2, 0x10, 0, 0]);
    assert_eq!(data, image[5 * 2048..7 * 2048]);
    // Raw sectors (sync, header, EDC) are not provided.
    assert!(packet(&mut c, [0xBE, 0, 0, 0, 0, 5, 0, 0, 1, 0xF8, 0, 0]).is_empty());
    assert_eq!(c.read(7) & st::ERR, st::ERR);
    let sense = packet(&mut c, [0x03, 0, 0, 0, 18, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((sense[2], sense[12]), (5, 0x24));
    // SET CD SPEED is accepted.
    assert!(packet(&mut c, [0xBB, 0, 2, 0xC2, 0, 0, 0, 0, 0, 0, 0, 0]).is_empty());
    assert_eq!(c.read(7) & st::ERR, 0);
    // The full TOC (format 2 in byte 9, MSF): points A0, A1, A2 and
    // track 1, 11 bytes each after the 4-byte header.
    let toc = packet(&mut c, [0x43, 2, 0, 0, 0, 0, 1, 0, 0x30, 0x80, 0, 0]);
    assert_eq!(toc.len(), 4 + 4 * 11);
    assert_eq!(&toc[..4], &[0, 46, 1, 1]);
    let points: Vec<u8> = toc[4..].chunks(11).map(|d| d[3]).collect();
    assert_eq!(points, [0xA0, 0xA1, 0xA2, 0x01]);
    assert!(toc[4..].chunks(11).all(|d| d[0] == 1 && d[1] == 0x14));
    // First and last track are 1; the lead-out is at block 40 (0:02:40);
    // track 1 starts at 0:02:00.
    assert_eq!(toc[4 + 8], 1);
    assert_eq!(toc[15 + 8], 1);
    assert_eq!(&toc[26 + 8..26 + 11], &[0, 2, 40]);
    assert_eq!(&toc[37 + 8..37 + 11], &[0, 2, 0]);
}

#[test]
fn atapi_packets_read_the_disc() {
    let mut c = cd_channel();
    let image = disc_image();
    // TEST UNIT READY.
    assert!(packet(&mut c, [0; 12]).is_empty());
    assert_eq!(c.read(7), st::DRDY | st::DSC);
    // INQUIRY: a removable CD-ROM device.
    let inq = packet(&mut c, [0x12, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((inq.len(), inq[0], inq[1]), (36, 5, 0x80));
    assert_eq!(&inq[16..22], b"CD-ROM");
    // READ CAPACITY: last block 39, 2048 bytes per block.
    let cap = packet(&mut c, [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(cap, [0, 0, 0, 39, 0, 0, 8, 0]);
    // READ (10): 3 blocks from block 7.
    let data = packet(&mut c, [0x28, 0, 0, 0, 0, 7, 0, 0, 3, 0, 0, 0]);
    assert_eq!(data, image[7 * 2048..10 * 2048]);
    // READ (12): 1 block from block 39 (the last).
    let data = packet(&mut c, [0xA8, 0, 0, 0, 0, 39, 0, 0, 0, 1, 0, 0]);
    assert_eq!(data, image[39 * 2048..]);
    assert_eq!(c.drives[0].as_ref().unwrap().blocks_read, 4);
    // A small byte count limit splits the data into several blocks.
    cmd(&mut c, [0, 0, 0, 0x00, 0x04, 0xA0], 0xA0); // at most 1024 bytes a time
    for b in [0x28u8, 0, 0, 0, 0, 2, 0, 0, 1, 0, 0, 0] {
        c.write(0, b);
    }
    let mut got = Vec::new();
    let mut blocks = 0;
    while c.read(0x16) & st::DRQ != 0 {
        let n = usize::from(c.read(4)) | usize::from(c.read(5)) << 8;
        assert_eq!(n, 1024);
        got.extend(read_data(&mut c, n));
        blocks += 1;
    }
    assert_eq!((blocks, got.as_slice()), (2, &image[2 * 2048..3 * 2048]));
    // READ TOC: one data track and the lead-out, as LBA and as MSF.
    let toc = packet(&mut c, [0x43, 0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0]);
    assert_eq!(
        toc,
        [0, 18, 1, 1, 0, 0x14, 1, 0, 0, 0, 0, 0, 0, 0x14, 0xAA, 0, 0, 0, 0, 40]
    );
    let msf = packet(&mut c, [0x43, 2, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0]);
    assert_eq!(&msf[8..12], &[0, 0, 2, 0], "track 1 starts at 00:02:00");
    assert_eq!(&msf[16..20], &[0, 0, 2, 40], "lead-out at 00:02:40");
    // MODE SENSE (6) and (10): the capabilities page.
    let m6 = packet(&mut c, [0x1A, 0, 0x2A, 0, 64, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((usize::from(m6[0]) + 1, m6[4], m6[5]), (m6.len(), 0x2A, 18));
    let m10 = packet(&mut c, [0x5A, 0, 0x2A, 0, 0, 0, 0, 0, 64, 0, 0, 0]);
    assert_eq!((usize::from(m10[1]) + 2, m10[8]), (m10.len(), 0x2A));
    // The allocation length cuts the answer short.
    assert_eq!(
        packet(&mut c, [0x12, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0]).len(),
        5
    );
}

#[test]
fn atapi_errors_are_reported_through_request_sense() {
    let mut c = cd_channel();
    let sense = |c: &mut AtaChannel| {
        let s = packet(c, [0x03, 0, 0, 0, 18, 0, 0, 0, 0, 0, 0, 0]);
        (s[0], s[2], s[12], s[13])
    };
    assert_eq!(sense(&mut c), (0x70, 0, 0, 0), "no error yet");
    // A read past the end: illegal request, LBA out of range.
    assert!(packet(&mut c, [0x28, 0, 0, 0, 0, 39, 0, 0, 2, 0, 0, 0]).is_empty());
    assert_eq!(c.read(7) & st::ERR, st::ERR);
    assert_eq!(
        c.read(1),
        5 << 4 | ABRT,
        "the sense key is in the error register"
    );
    assert_eq!(sense(&mut c), (0x70, 5, 0x21, 0));
    // An unknown command.
    assert!(packet(&mut c, [0xEE; 12]).is_empty());
    assert_eq!(sense(&mut c), (0x70, 5, 0x20, 0));
    // PREVENT MEDIUM REMOVAL: an eject is refused while locked.
    packet(&mut c, [0x1E, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    assert!(c.drives[0].as_ref().unwrap().locked);
    packet(&mut c, [0x1B, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(sense(&mut c), (0x70, 5, 0x53, 2));
    assert!(!c.drives[0].as_mut().unwrap().change_disc(None), "locked");
    // ALLOW, then START STOP UNIT with LoEj ejects the disc.
    packet(&mut c, [0x1E, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    packet(&mut c, [0x1B, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(c.read(7) & st::ERR, 0);
    // An empty drive: not ready, medium not present.
    packet(&mut c, [0; 12]);
    assert_eq!(c.read(7) & st::ERR, st::ERR);
    assert_eq!(sense(&mut c), (0x70, 2, 0x3A, 0));
    packet(&mut c, [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(sense(&mut c), (0x70, 2, 0x3A, 0));
    // A new disc: unit attention once, then ready.
    assert!(c.drives[0]
        .as_mut()
        .unwrap()
        .change_disc(Some(disc_image())));
    packet(&mut c, [0; 12]);
    assert_eq!(sense(&mut c), (0x70, 6, 0x28, 0));
    packet(&mut c, [0; 12]);
    assert_eq!(c.read(7) & st::ERR, 0);
    assert_eq!(c.packets.last().map(|p| p[0]), Some(0));
}

/// An ATAPI read with the DMA bit set in the features register delivers
/// its data through the DBDMA channel.
#[test]
fn atapi_reads_can_use_dma() {
    let mut c = cd_channel();
    let image = disc_image();
    cmd(&mut c, [1, 0, 0, 0, 0, 0xA0], 0xA0);
    for b in [0x28u8, 0, 0, 0, 0, 4, 0, 0, 2, 0, 0, 0] {
        c.write(0, b);
    }
    assert!(!c.irq(), "no interrupt until the data has gone");
    let mut buf = vec![0u8; 4096];
    assert_eq!(c.dma_read(&mut buf[..1000]), 1000);
    assert!(!c.dma_done());
    assert_eq!(c.dma_read(&mut buf[1000..]), 3096);
    assert_eq!(buf, image[4 * 2048..6 * 2048]);
    assert!(c.dma_done() && c.irq());
    assert_eq!((c.read(2), c.read(7)), (3, st::DRDY | st::DSC));
}
