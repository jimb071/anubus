use super::*;

#[test]
fn a_target_moves_to_another_bus_with_its_id() {
    let mut a = Ncr5380::default();
    let mut b = Ncr5380::default();
    a.attach_disk(2, vec![7; 1024]);
    a.attach_empty_cdrom(3);
    b.attach_disk(2, vec![1; 512]);
    assert!(a.move_target(2, &mut b));
    assert!(!a.has_target(2));
    assert_eq!(b.disk_at(2), Some(&[7; 1024][..]), "it replaced the other");
    assert!(a.move_target(3, &mut b));
    assert!(b.is_cdrom(3));
    assert!(!a.move_target(5, &mut b), "nothing at 5");
}

/// Drive the controller like the ROM: arbitrate, select, send a CDB,
/// then run the data/status/message phases with programmed handshakes.
fn select(c: &mut Ncr5380, id: u8) {
    c.write(0, false, 0x80); // our ID (7)
    c.write(2, false, 0x01); // arbitrate
    assert_eq!(c.read(1, false) & 0x40, 0x40, "AIP");
    c.write(1, false, 0x04); // SEL
    c.write(0, false, 0x80 | 1 << id);
    c.write(1, false, 0x0D); // data bus + SEL + BSY
    c.write(2, false, 0x00);
    c.write(1, false, 0x05); // release BSY
    assert_ne!(c.read(4, false) & 0x40, 0, "target answers with BSY");
    c.write(1, false, 0x01); // release SEL
}

fn send_byte(c: &mut Ncr5380, b: u8) {
    assert_ne!(c.read(4, false) & 0x20, 0, "REQ");
    c.write(0, false, b);
    c.write(1, false, 0x11); // ACK + data
    assert_eq!(c.read(4, false) & 0x20, 0, "REQ drops");
    c.write(1, false, 0x01);
}

fn recv_byte(c: &mut Ncr5380) -> u8 {
    assert_ne!(c.read(4, false) & 0x20, 0, "REQ");
    let b = c.read(6, false);
    c.write(1, false, 0x10); // ACK
    c.write(1, false, 0x00);
    b
}

fn disk() -> Ncr5380 {
    let mut c = Ncr5380::default();
    let mut img = vec![0u8; 64 * BLOCK];
    for (i, b) in img.iter_mut().enumerate() {
        *b = (i / BLOCK) as u8;
    }
    c.attach_disk(0, img);
    c
}

/// Run one CDB against target `id`: returns (data in, status byte).
fn run_cdb(c: &mut Ncr5380, id: u8, cdb: &[u8], out: &[u8]) -> (Vec<u8>, u8) {
    select(c, id);
    c.write(3, false, 0x02);
    for &b in cdb {
        send_byte(c, b);
    }
    let mut data = Vec::new();
    if c.phase == Phase::DataIn {
        c.write(3, false, 0x01);
        while c.phase == Phase::DataIn {
            data.push(recv_byte(c));
        }
    } else if c.phase == Phase::DataOut {
        c.write(3, false, 0x00);
        for &b in out {
            send_byte(c, b);
        }
    }
    c.write(3, false, 0x03);
    let status = recv_byte(c);
    c.write(3, false, 0x07);
    recv_byte(c);
    (data, status)
}

fn request_sense(c: &mut Ncr5380, id: u8) -> (u8, u8, u8) {
    let (d, _) = run_cdb(c, id, &[0x03, 0, 0, 0, 18, 0], &[]);
    (d[2], d[12], d[13])
}

/// Clear the UNIT ATTENTION a fresh disc reports.
fn ready(c: &mut Ncr5380) {
    run_cdb(c, 3, &[0x00; 6], &[]);
    request_sense(c, 3);
}

/// A 4-sector disc: sector n (2048 bytes) is filled with n + 1.
fn cdrom() -> Ncr5380 {
    let mut c = Ncr5380::default();
    let img: Vec<u8> = (0..4 * 2048).map(|i| (i / 2048) as u8 + 1).collect();
    c.attach_cdrom(3, img);
    c
}

#[test]
fn cdrom_answers_inquiry_and_capacity() {
    let mut c = cdrom();
    let (d, st) = run_cdb(&mut c, 3, &[0x12, 0, 0, 0, 36, 0], &[]);
    assert_eq!(st, 0);
    assert_eq!(d[0], 0x05, "CD-ROM device type");
    assert_ne!(d[1] & 0x80, 0, "removable");
    assert_eq!(&d[8..16], b"APPLE   ");
    assert_eq!(&d[16..24], b"CD-ROM C");
    assert_eq!(
        run_cdb(&mut c, 3, &[0x00; 6], &[]).1,
        0,
        "ready at power-on"
    );
    // A disc swapped into the running drive reports UNIT ATTENTION once.
    c.attach_cdrom(3, vec![0; 4 * 2048]);
    let (_, st) = run_cdb(&mut c, 3, &[0x00; 6], &[]);
    assert_eq!(st, 2);
    assert_eq!(request_sense(&mut c, 3), (UNIT_ATTENTION, 0x28, 0));
    assert_eq!(run_cdb(&mut c, 3, &[0x00; 6], &[]).1, 0, "now ready");
    let (d, _) = run_cdb(&mut c, 3, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[]);
    assert_eq!(&d[..4], &15u32.to_be_bytes(), "4 x 2048 / 512 blocks");
    assert_eq!(&d[4..], &512u32.to_be_bytes());
    assert!(c.is_cdrom(3) && !c.is_cdrom(0) && c.cdrom_present(3));
}

#[test]
fn cdrom_reads_in_512_or_2048_byte_blocks() {
    let mut c = cdrom();
    ready(&mut c);
    let (d, st) = run_cdb(&mut c, 3, &[0x08, 0, 0, 4, 1, 0], &[]); // READ(6) block 4
    assert_eq!((st, d.len()), (0, 512));
    assert!(d.iter().all(|&b| b == 2), "512-byte block 4 is in sector 1");
    let (d, _) = run_cdb(&mut c, 3, &[0x28, 0, 0, 0, 0, 8, 0, 0, 2, 0], &[]);
    assert_eq!(d.len(), 1024);
    assert!(d.iter().all(|&b| b == 3));
    // MODE SELECT: 2048-byte blocks.
    let list = [0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 8, 0];
    let (_, st) = run_cdb(&mut c, 3, &[0x15, 0x10, 0, 0, 12, 0], &list);
    assert_eq!(st, 0);
    let (d, _) = run_cdb(&mut c, 3, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[]);
    assert_eq!(&d[..4], &3u32.to_be_bytes());
    assert_eq!(&d[4..], &2048u32.to_be_bytes());
    let (d, _) = run_cdb(&mut c, 3, &[0x28, 0, 0, 0, 0, 3, 0, 0, 1, 0], &[]);
    assert_eq!(d.len(), 2048);
    assert!(d.iter().all(|&b| b == 4));
    // Out of range and write attempts fail cleanly.
    let (_, st) = run_cdb(&mut c, 3, &[0x28, 0, 0, 0, 0, 4, 0, 0, 1, 0], &[]);
    assert_eq!(st, 2);
    assert_eq!(request_sense(&mut c, 3), LBA_RANGE);
    let (_, st) = run_cdb(&mut c, 3, &[0x2A, 0, 0, 0, 0, 0, 0, 0, 1, 0], &[]);
    assert_eq!(st, 2);
    assert_eq!(request_sense(&mut c, 3), (DATA_PROTECT, 0x27, 0));
    assert!(c.blocks_read >= 3);
}

/// One command through the host interface: (data in, status).
fn host(c: &mut Ncr5380, id: u8, cdb: &[u8]) -> (Vec<u8>, u8) {
    let data = match c.host_begin(id, cdb) {
        Some(HostXfer::In(d)) => d,
        Some(_) => Vec::new(),
        None => panic!("no target at {id}"),
    };
    (data, c.host_status())
}

#[test]
fn a_cdrom_drive_starts_in_the_block_size_of_the_discs_driver_map() {
    // A Mac OS install CD: the driver descriptor map says 2048-byte
    // blocks, and the ROM reads the driver in that unit without a MODE
    // SELECT (block 16, 5 blocks).
    let mut img = vec![0u8; 64 * 2048];
    for (i, b) in img.iter_mut().enumerate() {
        *b = (i / 2048) as u8;
    }
    img[..4].copy_from_slice(&[b'E', b'R', 0x08, 0x00]);
    let mut c = Ncr5380::default();
    c.attach_cdrom(3, img);
    let (d, st) = host(&mut c, 3, &[0x08, 0, 0, 16, 5, 0]);
    assert_eq!((d.len(), st), (5 * 2048, 0));
    assert_eq!((d[0], d[4 * 2048]), (16, 20));
    // No map, or a map in 512-byte blocks with a driver (a wrapped HFS
    // volume): 512.
    let mut c = Ncr5380::default();
    c.attach_cdrom(3, vec![0u8; 8 * 2048]);
    assert_eq!(host(&mut c, 3, &[0x08, 0, 0, 0, 1, 0]).0.len(), 512);
    let mut img = vec![0u8; 8 * 2048];
    img[..4].copy_from_slice(&[b'E', b'R', 0x02, 0x00]);
    img[16..18].copy_from_slice(&[0, 1]);
    let mut c = Ncr5380::default();
    c.attach_cdrom(3, img.clone());
    assert_eq!(host(&mut c, 3, &[0x08, 0, 0, 0, 1, 0]).0.len(), 512);
    // The same map with no driver (a Toast HFS disc): nothing reads it
    // before Apple's CD-ROM driver, which wants 2048.
    img[16..18].copy_from_slice(&[0, 0]);
    let mut c = Ncr5380::default();
    c.attach_cdrom(3, img);
    assert_eq!(host(&mut c, 3, &[0x08, 0, 0, 0, 1, 0]).0.len(), 2048);
}

#[test]
fn an_empty_cdrom_drive_identifies_itself_and_takes_a_disc_later() {
    let mut c = Ncr5380::default();
    c.attach_empty_cdrom(3);
    assert!(c.is_cdrom(3) && !c.cdrom_present(3));
    assert_eq!(host(&mut c, 3, &[0x12, 0, 0, 0, 36, 0]).0[0], 5);
    assert!(!c.cd_driver_seen(3));
    // Not ready, medium not present; nothing pending before that.
    assert_eq!(host(&mut c, 3, &[0, 0, 0, 0, 0, 0]).1, 2);
    let (sense, _) = host(&mut c, 3, &[0x03, 0, 0, 0, 18, 0]);
    assert_eq!((sense[2], sense[12]), (0x02, 0x3A));
    assert_eq!(host(&mut c, 3, &[0x08, 0, 0, 0, 1, 0]).1, 2);
    assert_eq!(host(&mut c, 3, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]).1, 2);
    // The mode pages answer without a disc: Apple's signature page (the
    // 36 bytes Apple's CD-ROM driver asks for) and the audio page.
    let (d, st) = host(&mut c, 3, &[0x1A, 0, 0x30, 0, 36, 0]);
    assert_eq!((d.len(), st, d[0]), (36, 0, 35));
    assert_eq!(&d[12..14], &[0x30, 0x16]);
    assert_eq!(&d[14..36], b"APPLE COMPUTER, INC   ");
    assert!(c.cd_driver_seen(3) && !c.cd_driver_seen(4));
    let (d, st) = host(&mut c, 3, &[0x1A, 0, 0x0E, 0, 28, 0]);
    assert_eq!((d.len(), st), (28, 0));
    assert_eq!(&d[12..14], &[0x0E, 0x0E]);
    // A disc goes in: unit attention once, then ready.
    c.attach_cdrom(3, vec![9u8; 4 * 2048]);
    assert!(c.cdrom_present(3));
    assert_eq!(host(&mut c, 3, &[0, 0, 0, 0, 0, 0]).1, 2);
    let (sense, _) = host(&mut c, 3, &[0x03, 0, 0, 0, 18, 0]);
    assert_eq!((sense[2], sense[12]), (0x06, 0x28));
    assert_eq!(host(&mut c, 3, &[0, 0, 0, 0, 0, 0]).1, 0);
    // The block size is the drive's: 2048 from power-on, whatever the disc.
    assert_eq!(host(&mut c, 3, &[0x08, 0, 0, 0, 1, 0]).0, vec![9u8; 2048]);
    // MODE SELECT to 512, eject, another disc: still 512.
    c.host_begin(3, &[0x15, 0, 0, 0, 12, 0]);
    c.host_supply(&[0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 2, 0]);
    assert_eq!(c.host_status(), 0);
    assert!(c.eject_cdrom(3));
    let mut disc = vec![4u8; 4 * 2048];
    disc[..4].copy_from_slice(&[b'E', b'R', 0x08, 0x00]);
    c.attach_cdrom(3, disc);
    // Unit attention is reported once, also without a REQUEST SENSE.
    assert_eq!(host(&mut c, 3, &[0, 0, 0, 0, 0, 0]).1, 2);
    assert_eq!(host(&mut c, 3, &[0x08, 0, 0, 1, 1, 0]).0, vec![4u8; 512]);
}

#[test]
fn unit_attention_is_reported_once_and_its_sense_ends_with_the_next_command() {
    let mut c = Ncr5380::default();
    c.attach_cdrom(3, vec![1u8; 4 * 2048]);
    c.attach_cdrom(3, vec![2u8; 4 * 2048]);
    // INQUIRY does not take it; the next command does.
    assert_eq!(host(&mut c, 3, &[0x12, 0, 0, 0, 36, 0]).1, 0);
    assert_eq!(host(&mut c, 3, &[0, 0, 0, 0, 0, 0]).1, 2);
    // No REQUEST SENSE: the following command runs, and the sense data
    // of the reported condition is gone.
    assert_eq!(host(&mut c, 3, &[0x08, 0, 0, 0, 1, 0]).0, vec![2u8; 512]);
    let (sense, _) = host(&mut c, 3, &[0x03, 0, 0, 0, 18, 0]);
    assert_eq!((sense[2], sense[12]), (0, 0));
    // A REQUEST SENSE that comes first gets the condition and clears it.
    assert!(c.eject_cdrom(3));
    let (sense, _) = host(&mut c, 3, &[0x03, 0, 0, 0, 18, 0]);
    assert_eq!((sense[2], sense[12]), (0x06, 0x28));
    assert_eq!(host(&mut c, 3, &[0x1A, 0, 0x30, 0, 36, 0]).1, 0);
}

#[test]
fn the_command_log_stays_bounded_and_selections_keep_pointing_at_their_commands() {
    let mut c = Ncr5380::default();
    c.attach_disk(0, vec![0u8; 16 * BLOCK]);
    c.attach_empty_cdrom(3);
    for i in 0..COMMAND_LOG + 100 {
        let id = if i % 2 == 0 { 3 } else { 0 };
        run_cdb(&mut c, id, &[0, 0, 0, 0, 0, 0], &[]);
        assert!(c.commands.len() <= COMMAND_LOG);
    }
    assert!(c.commands.len() >= COMMAND_LOG / 2);
    assert!(c.selections.len() <= c.commands.len());
    for &(id, at) in &c.selections {
        assert!(at < c.commands.len(), "selection {id} at {at}");
    }
    assert_eq!(c.selections.last().map(|s| s.1), Some(c.commands.len() - 1));
}

#[test]
fn a_guest_cd_rom_driver_is_known_by_its_commands_and_by_a_locked_tray() {
    let mut c = Ncr5380::default();
    c.attach_cdrom(3, vec![0u8; 4 * 2048]);
    // What the ROM and a disk driver send does not count.
    host(&mut c, 3, &[0x12, 0, 0, 0, 36, 0]);
    host(&mut c, 3, &[0x08, 0, 0, 0, 1, 0]);
    host(&mut c, 3, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert!(!c.cd_driver_seen(3));
    // The driver's poll does, and so does a tray it locked: that is in
    // a saved state, where the flag is not.
    host(&mut c, 3, &[0x1E, 0, 0, 0, 1, 0]);
    assert!(c.cd_driver_seen(3));
    let bytes = postcard::to_stdvec(&c).unwrap();
    let mut back: Ncr5380 = postcard::from_bytes(&bytes).unwrap();
    assert!(back.cd_driver_seen(3), "locked tray");
    host(&mut back, 3, &[0x1E, 0, 0, 0, 0, 0]);
    let bytes = postcard::to_stdvec(&back).unwrap();
    let mut again: Ncr5380 = postcard::from_bytes(&bytes).unwrap();
    assert!(!again.cd_driver_seen(3), "unlocked, nothing seen yet");
    host(&mut again, 3, &[0, 0, 0, 0, 0, 0]);
    assert!(again.cd_driver_seen(3), "the next poll");
}

#[test]
fn cdrom_prevents_and_allows_removal_and_ejects() {
    let mut c = cdrom();
    ready(&mut c);
    // PREVENT: START/STOP eject is refused.
    run_cdb(&mut c, 3, &[0x1E, 0, 0, 0, 1, 0], &[]);
    let (_, st) = run_cdb(&mut c, 3, &[0x1B, 0, 0, 0, 2, 0], &[]);
    assert_eq!(st, 2);
    assert_eq!(request_sense(&mut c, 3), (ILLEGAL_REQUEST, 0x53, 2));
    assert!(!c.eject_cdrom(3), "the eject button honours the lock");
    // ALLOW, then eject.
    run_cdb(&mut c, 3, &[0x1E, 0, 0, 0, 0, 0], &[]);
    assert_eq!(run_cdb(&mut c, 3, &[0x1B, 0, 0, 0, 2, 0], &[]).1, 0);
    assert!(!c.cdrom_present(3));
    let (_, st) = run_cdb(&mut c, 3, &[0x00; 6], &[]);
    assert_eq!(st, 2);
    assert_eq!(request_sense(&mut c, 3), (NOT_READY, 0x3A, 0));
    // INQUIRY still works without a disc; a new disc brings UNIT ATTENTION.
    assert_eq!(run_cdb(&mut c, 3, &[0x12, 0, 0, 0, 36, 0], &[]).0[0], 5);
    c.attach_cdrom(3, vec![9; 2048]);
    assert!(c.cdrom_present(3));
    assert!(c.eject_cdrom(3) && !c.cdrom_present(3));
}

#[test]
fn two_targets_answer_to_their_own_ids() {
    let mut c = disk(); // ID 0: block n holds byte n
    c.attach_disk(1, vec![0xEE; 16 * BLOCK]);
    select(&mut c, 1);
    c.write(3, false, 0x02);
    for b in [0x08, 0, 0, 3, 1, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x01);
    let data: Vec<u8> = (0..BLOCK).map(|_| recv_byte(&mut c)).collect();
    assert!(data.iter().all(|&b| b == 0xEE), "read from ID 1");
    c.write(3, false, 0x03);
    recv_byte(&mut c);
    c.write(3, false, 0x07);
    recv_byte(&mut c);
    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x08, 0, 0, 3, 1, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x01);
    let data: Vec<u8> = (0..BLOCK).map(|_| recv_byte(&mut c)).collect();
    assert!(data.iter().all(|&b| b == 3), "read from ID 0");
    assert_eq!(c.selections.iter().map(|s| s.0).collect::<Vec<_>>(), [1, 0]);
    assert!(c.disk_at(1).is_some() && c.disk_at(2).is_none());
}

#[test]
fn no_target_means_no_busy() {
    let mut c = Ncr5380::default();
    c.write(0, false, 0x81);
    c.write(1, false, 0x05);
    assert_eq!(c.read(4, false) & 0x40, 0);
}

#[test]
fn read6_via_programmed_io() {
    let mut c = disk();
    select(&mut c, 0);
    c.write(3, false, 0x02); // expect command phase
    assert_ne!(c.read(5, false) & 0x08, 0, "phase match");
    for b in [0x08, 0, 0, 5, 1, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x01); // data in
    assert_ne!(c.read(5, false) & 0x08, 0);
    let data: Vec<u8> = (0..BLOCK).map(|_| recv_byte(&mut c)).collect();
    assert!(data.iter().all(|&b| b == 5));
    c.write(3, false, 0x03); // status
    assert_eq!(recv_byte(&mut c), 0);
    c.write(3, false, 0x07); // message in
    assert_eq!(recv_byte(&mut c), 0);
    assert_eq!(c.read(4, false) & 0x40, 0, "bus free");
    assert_eq!(c.commands, vec![vec![0x08, 0, 0, 5, 1, 0]]);
}

#[test]
fn read10_via_pseudo_dma() {
    let mut c = disk();
    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x28, 0, 0, 0, 0, 7, 0, 0, 2, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x01);
    c.write(2, false, 0x02); // DMA mode
    c.write(7, false, 0); // start DMA initiator receive
    let mut out = Vec::new();
    while c.read(5, false) & 0x40 != 0 {
        out.push(c.read(6, true));
    }
    assert_eq!(out.len(), 2 * BLOCK);
    assert!(out[..BLOCK].iter().all(|&b| b == 7));
    assert!(out[BLOCK..].iter().all(|&b| b == 8));
    assert_eq!(c.read(5, false) & 0x08, 0, "phase changed after the data");
}

#[test]
fn write6_updates_the_image() {
    let mut c = disk();
    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x0A, 0, 0, 3, 1, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x00); // data out
    c.write(2, false, 0x02);
    c.write(5, false, 0); // start DMA send
    for _ in 0..BLOCK {
        assert_ne!(c.read(5, false) & 0x40, 0, "DRQ");
        c.write(0, true, 0xEE);
    }
    c.write(2, false, 0x00);
    c.write(3, false, 0x03);
    assert_eq!(recv_byte(&mut c), 0);
    c.write(3, false, 0x07);
    recv_byte(&mut c);
    assert!(c.disk().unwrap()[3 * BLOCK..4 * BLOCK]
        .iter()
        .all(|&b| b == 0xEE));
    assert!(c.disk().unwrap()[4 * BLOCK..5 * BLOCK]
        .iter()
        .all(|&b| b == 4));
}

/// The Plus's pseudo-DMA: the ROM reads and writes at $580200, whose
/// register lines are 0. With DACK the register lines do not matter,
/// and after the last byte sent DRQ stays up until DMA mode is turned
/// off (the ROM's blind write loop waits for it once more).
#[test]
fn dack_ignores_the_register_lines_and_drq_holds_after_the_last_byte_sent() {
    let mut c = disk();
    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x08, 0, 0, 9, 1, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x01);
    c.write(2, false, 0x02);
    c.write(7, false, 0);
    let data: Vec<u8> = (0..BLOCK).map(|_| c.read(0, true)).collect();
    assert!(data.iter().all(|&b| b == 9), "read through register 0");
    c.write(2, false, 0x00);
    c.write(3, false, 0x03);
    assert_eq!(recv_byte(&mut c), 0);
    c.write(3, false, 0x07);
    recv_byte(&mut c);

    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x0A, 0, 0, 2, 1, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x00);
    c.write(2, false, 0x02);
    c.write(5, false, 0);
    for _ in 0..BLOCK {
        assert!(c.drq());
        c.write(6, true, 0x5A); // register lines of the input register
    }
    assert_ne!(c.phase, Phase::DataOut, "all the data taken");
    assert!(c.drq(), "DRQ holds after the last byte");
    c.write(2, false, 0x00);
    assert!(!c.drq(), "until DMA mode is off");
    c.write(3, false, 0x03);
    assert_eq!(recv_byte(&mut c), 0);
    c.write(3, false, 0x07);
    recv_byte(&mut c);
    assert!(c.disk().unwrap()[2 * BLOCK..3 * BLOCK]
        .iter()
        .all(|&b| b == 0x5A));
}

#[test]
fn a_sparse_disk_takes_writes_without_loading_the_image() {
    let p = std::env::temp_dir().join(format!("scsi-sparse-{}.hda", std::process::id()));
    let img = mac_core::sparse::SparseImage::create(&p, 3 << 20).unwrap();
    let mut c = Ncr5380::default();
    c.attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    assert!(c.disk().is_none(), "no in-memory contents");
    assert_eq!(c.sparse_at(0).map(|s| s.allocated_chunks()), Some(0));
    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x0A, 0, 0, 5, 1, 0] {
        send_byte(&mut c, b); // WRITE(6) one block at LBA 5
    }
    c.write(3, false, 0x00);
    c.write(2, false, 0x02);
    c.write(5, false, 0);
    for _ in 0..BLOCK {
        assert_ne!(c.read(5, false) & 0x40, 0, "DRQ");
        c.write(0, true, 0x5A);
    }
    c.write(2, false, 0x00);
    c.write(3, false, 0x03);
    assert_eq!(recv_byte(&mut c), 0);
    c.write(3, false, 0x07);
    recv_byte(&mut c);
    let s = c.sparse_at(0).unwrap();
    assert_eq!(s.allocated_chunks(), 1);
    let mut b = [0u8; BLOCK];
    s.read_at(5 * BLOCK as u64, &mut b).unwrap();
    assert!(b.iter().all(|&x| x == 0x5A));
    s.read_at(6 * BLOCK as u64, &mut b).unwrap();
    assert!(b.iter().all(|&x| x == 0));
    drop(c);
    let _ = std::fs::remove_file(p);
}

#[test]
fn inquiry_and_capacity() {
    let mut c = disk();
    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x01);
    let d: Vec<u8> = (0..8).map(|_| recv_byte(&mut c)).collect();
    assert_eq!(&d[..4], &63u32.to_be_bytes());
    assert_eq!(&d[4..], &512u32.to_be_bytes());
}

#[test]
fn out_of_range_read_gives_check_condition() {
    let mut c = disk();
    select(&mut c, 0);
    c.write(3, false, 0x02);
    for b in [0x08, 0, 0, 200, 1, 0] {
        send_byte(&mut c, b);
    }
    c.write(3, false, 0x03);
    assert_eq!(recv_byte(&mut c), 2);
}

/// Run one command with programmed handshakes: send `out` in a data-out
/// phase, read `in_len` bytes in a data-in phase, return the data and
/// the status byte.
fn run(c: &mut Ncr5380, id: u8, cdb: &[u8], out: &[u8], in_len: usize) -> (Vec<u8>, u8) {
    select(c, id);
    c.write(3, false, 0x02);
    for &b in cdb {
        send_byte(c, b);
    }
    if !out.is_empty() {
        c.write(3, false, 0x00);
        for &b in out {
            send_byte(c, b);
        }
    }
    let mut data = Vec::new();
    if in_len > 0 {
        c.write(3, false, 0x01);
        for _ in 0..in_len {
            data.push(recv_byte(c));
        }
    }
    c.write(3, false, 0x03);
    let status = recv_byte(c);
    c.write(3, false, 0x07);
    recv_byte(c);
    (data, status)
}

fn sense(c: &mut Ncr5380) -> (u8, u8, u8) {
    let (d, st) = run(c, 0, &[0x03, 0, 0, 0, 18, 0], &[], 18);
    assert_eq!(st, 0);
    (d[2], d[12], d[13])
}

#[test]
fn errors_report_sense_data_once() {
    let mut c = disk();
    assert_eq!(run(&mut c, 0, &[0x08, 0, 0, 200, 1, 0], &[], 0).1, 2);
    assert_eq!(sense(&mut c), (5, 0x21, 0), "LBA out of range");
    assert_eq!(sense(&mut c), (0, 0, 0), "cleared by the read");
    assert_eq!(run(&mut c, 0, &[0xC7, 0, 0, 0, 0, 0], &[], 0).1, 2);
    assert_eq!(sense(&mut c), (5, 0x20, 0), "invalid opcode");
}

#[test]
fn mode_sense_describes_the_disk_and_mode_select_is_remembered() {
    let mut c = disk();
    let (d, st) = run(&mut c, 0, &[0x1A, 0, 0x3F, 0, 4, 0], &[], 4);
    assert_eq!(st, 0);
    assert_eq!(d[3], 8, "one block descriptor");
    // Ask for everything again, reading exactly what the drive reports.
    let total = usize::from(d[0]) + 1;
    let (d, _) = run(&mut c, 0, &[0x1A, 0, 0x3F, 0, 255, 0], &[], total);
    assert_eq!(u32::from_be_bytes([0, d[5], d[6], d[7]]), 64, "blocks");
    assert_eq!(
        u32::from_be_bytes([0, d[9], d[10], d[11]]),
        512,
        "block size"
    );
    assert!(d.windows(20).any(|w| w == b"APPLE COMPUTER, INC."));
    // MODE SELECT page 1 (error recovery) with a new retry count.
    let mut list = vec![0, 0, 0, 8, 0, 0, 0, 64, 0, 0, 2, 0];
    list.extend_from_slice(&[0x01, 10, 0xC0, 3, 0, 0, 0, 0, 0, 0, 3, 0]);
    let (_, st) = run(
        &mut c,
        0,
        &[0x15, 0x10, 0, 0, list.len() as u8, 0],
        &list,
        0,
    );
    assert_eq!(st, 0);
    let (d, _) = run(&mut c, 0, &[0x1A, 0x08, 0x01, 0, 16, 0], &[], 16);
    assert_eq!((d[0], d[4], d[5]), (15, 0x01, 10), "page 1 only");
    assert_eq!(d[7], 3, "read retry count kept");
}

#[test]
fn mode_select_rejects_other_block_sizes() {
    let mut c = disk();
    let list = [0, 0, 0, 8, 0, 0, 0, 64, 0, 0, 4, 0]; // 1024-byte blocks
    let (_, st) = run(&mut c, 0, &[0x15, 0x10, 0, 0, 12, 0], &list, 0);
    assert_eq!(st, 2);
    assert_eq!(sense(&mut c), (5, 0x26, 0));
}

#[test]
fn format_unit_erases_the_disk_with_and_without_a_defect_list() {
    let mut c = disk();
    assert!(c.disk().unwrap().iter().any(|&b| b != 0));
    assert_eq!(run(&mut c, 0, &[0x04, 0, 0, 0, 1, 0], &[], 0).1, 0);
    assert!(c.disk().unwrap().iter().all(|&b| b == 0));
    assert_eq!(c.formats_at(0), 1);
    // With FmtData: a header announcing a 4-byte defect list.
    c.attach_disk(0, vec![0x55; 16 * BLOCK]);
    let mut out = vec![0, 0, 0, 4];
    out.extend_from_slice(&[0, 0, 0, 7]);
    assert_eq!(run(&mut c, 0, &[0x04, 0x10, 0, 0, 1, 0], &out, 0).1, 0);
    assert!(c.disk().unwrap().iter().all(|&b| b == 0));
    assert_eq!(c.formats_at(0), 2);
    // An empty defect list header also works.
    c.attach_disk(0, vec![0x55; 16 * BLOCK]);
    assert_eq!(
        run(&mut c, 0, &[0x04, 0x10, 0, 0, 1, 0], &[0, 0, 0, 0], 0).1,
        0
    );
    assert!(c.disk().unwrap().iter().all(|&b| b == 0));
}

#[test]
fn verify_checks_the_range_and_compares_with_bytchk() {
    let mut c = disk(); // block n holds byte n
    assert_eq!(
        run(&mut c, 0, &[0x2F, 0, 0, 0, 0, 0, 0, 0, 8, 0], &[], 0).1,
        0
    );
    assert_eq!(
        run(&mut c, 0, &[0x2F, 0, 0, 0, 0, 60, 0, 0, 8, 0], &[], 0).1,
        2
    );
    assert_eq!(sense(&mut c).1, 0x21);
    let good = vec![5u8; BLOCK];
    assert_eq!(
        run(&mut c, 0, &[0x2F, 2, 0, 0, 0, 5, 0, 0, 1, 0], &good, 0).1,
        0
    );
    let bad = vec![6u8; BLOCK];
    assert_eq!(
        run(&mut c, 0, &[0x2F, 2, 0, 0, 0, 5, 0, 0, 1, 0], &bad, 0).1,
        2
    );
    assert_eq!(sense(&mut c), (0xE, 0x1D, 0), "miscompare");
}

/// The sequence Apple's disk setup tools use on a fresh drive: look at
/// it, set the mode, format, write the partition data, verify, read back.
#[test]
fn an_unformatted_drive_can_be_initialized_and_written() {
    let mut c = Ncr5380::default();
    c.attach_disk(0, vec![0u8; 256 * BLOCK]);
    assert_eq!(run(&mut c, 0, &[0x12, 0, 0, 0, 36, 0], &[], 36).1, 0); // INQUIRY
    assert_eq!(run(&mut c, 0, &[0x00; 6], &[], 0).1, 0); // TEST UNIT READY
    let (cap, _) = run(&mut c, 0, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[], 8);
    assert_eq!(u32::from_be_bytes([cap[0], cap[1], cap[2], cap[3]]), 255);
    let list = [0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 2, 0]; // keep size, 512 bytes
    assert_eq!(run(&mut c, 0, &[0x15, 0x10, 0, 0, 12, 0], &list, 0).1, 0);
    assert_eq!(run(&mut c, 0, &[0x04, 0, 0, 0, 1, 0], &[], 0).1, 0); // FORMAT UNIT
    let mut block = vec![0u8; BLOCK];
    block[..2].copy_from_slice(b"ER"); // driver descriptor map signature
    assert_eq!(
        run(&mut c, 0, &[0x2A, 0, 0, 0, 0, 0, 0, 0, 1, 0], &block, 0).1,
        0
    );
    assert_eq!(
        run(&mut c, 0, &[0x2F, 2, 0, 0, 0, 0, 0, 0, 1, 0], &block, 0).1,
        0
    );
    let (back, _) = run(&mut c, 0, &[0x28, 0, 0, 0, 0, 0, 0, 0, 1, 0], &[], BLOCK);
    assert_eq!(&back[..2], b"ER");
    assert_eq!(&c.disk().unwrap()[..2], b"ER");
}
