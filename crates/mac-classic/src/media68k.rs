//! What the 68k machines (compact Macs, IIci, Quadra 700) share in handling
//! removable media from outside the guest: walking the Mac OS drive and
//! volume queues, taking a floppy out, and changing the disc in a SCSI
//! CD-ROM drive while the Mac runs.
//!
//! A machine supplies its own view of guest memory (the three map low memory
//! differently: a plain 24-bit bus, the IIci's 24-bit map over relocated RAM,
//! the Quadra's 68040 MMU) and its drive state; everything else is here once.
//!
//! The `.Sony` floppy driver's Prime and Control calls are served here too
//! (`serve_sony_prime`, `serve_sony_control`): the parameter block is the
//! same on every ROM. What differs per ROM stays with the machine: the
//! addresses the calls are intercepted at, the drive numbers, and how a
//! request finishes (`sony_finish`). The traps a machine runs in the guest
//! and the delayed mount of SCSI volumes are not shared.

use mac_devices::{Iwm, Ncr5380, Swim};

/// The checksum in a ROM's first four bytes, which names the ROM.
///
/// The high-level emulation hooks (the `.Sony` driver bodies, QuickDraw
/// entry points) are addresses inside one particular ROM. A machine arms
/// them only when this is the ROM they were found in: in any other image
/// the same addresses are unrelated code, and taking them over would
/// corrupt the guest instead of failing visibly.
pub fn rom_id(rom: &[u8]) -> u32 {
    rom.get(..4)
        .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The two floppy drives of a machine and what last left each.
pub struct FloppyBay<'a> {
    pub internal: &'a mut Option<Vec<u8>>,
    pub external: &'a mut Option<Vec<u8>>,
    /// The final contents of the disk that last left each drive.
    pub ejected: &'a mut [Option<Vec<u8>>; 2],
    pub iwm: &'a mut Iwm,
    /// The machine's SWIM, when its drives are real (the SE FDHD): a disk
    /// taken out by hand leaves its drive too.
    pub swim: Option<&'a mut Swim>,
}

/// `offLinErr`: no disk in the drive.
const OFF_LINE_ERR: u32 = -65i32 as u32;

/// A 68k Mac seen from outside: guest memory, the SCSI bus and the floppy
/// drives. The provided methods are the shared media handling.
pub trait Guest68k {
    /// A byte of guest memory at a logical address (low memory, heaps).
    fn g8(&mut self, a: u32) -> u8;
    /// Store a byte in guest memory.
    fn p8(&mut self, a: u32, v: u8);
    /// A queue link as an address to follow: masked to the machine's address
    /// width, `None` for nil or a pointer that cannot be a queue element.
    fn link(&self, p: u32) -> Option<u32>;
    fn scsi(&self) -> &Ncr5380;
    fn scsi_mut(&mut self) -> &mut Ncr5380;
    /// The drive numbers of the internal and the external floppy drive.
    fn floppy_drives(&self) -> (u16, u16);
    fn floppy_bay(&mut self) -> FloppyBay<'_>;
    /// Ask for `_UnmountVol` + `_Eject` on `drive` at the guest's next event
    /// call (the machine's pending-eject slot).
    fn request_eject(&mut self, drive: u16);

    /// A0 at a `.Sony` driver entry: the I/O parameter block of the request.
    fn sony_block(&self) -> u32;
    /// Finish the driver request with result `d0`: D0, the interrupt mask
    /// lowered, and on to the driver's own completion code.
    fn sony_finish(&mut self, d0: u32);
    /// Count `blocks` sectors read from or written to a floppy drive (the
    /// frontend's activity display).
    fn sony_moved(&mut self, ext: bool, write: bool, blocks: u32);
    /// The address to use for a request's buffer pointer (a machine whose
    /// OS may leave flag bits in the top byte cleans it here).
    fn sony_buffer(&mut self, raw: u32) -> u32 {
        raw
    }
    /// A Control call arrived: (drive, code). For a machine's own log.
    fn sony_saw_control(&mut self, _drive: u16, _code: u16) {}

    /// A format request served (control code 6) for `drive`, with its
    /// `csParam` (1 one-sided, 2 two-sided on the 400K/800K drives).
    fn sony_formatted(&mut self, _drive: u16, _kind: u16) {}
    /// A Prime call arrived: (trap, drive, position, count, buffer).
    fn sony_saw_prime(&mut self, _trap: u16, _drive: u16, _pos: u32, _count: u32, _buf: u32) {}

    fn g16(&mut self, a: u32) -> u16 {
        u16::from(self.g8(a)) << 8 | u16::from(self.g8(a.wrapping_add(1)))
    }

    fn g32(&mut self, a: u32) -> u32 {
        u32::from(self.g16(a)) << 16 | u32::from(self.g16(a.wrapping_add(2)))
    }

    fn p32(&mut self, a: u32, v: u32) {
        for k in 0..4 {
            self.p8(a.wrapping_add(k), (v >> (24 - 8 * k)) as u8);
        }
    }

    // ---- the `.Sony` floppy driver ----------------------------------------

    /// The floppy in the internal or the external drive.
    fn floppy_of(&mut self, ext: bool) -> Option<&mut Vec<u8>> {
        let bay = self.floppy_bay();
        if ext {
            bay.external.as_mut()
        } else {
            bay.internal.as_mut()
        }
    }

    /// The request at the driver's Prime entry is for a floppy drive. Such
    /// requests are served here, an empty drive's too (offline); the others
    /// fall through to the real driver code.
    fn sony_serves_drive(&mut self) -> bool {
        let block = self.sony_block();
        let drive = self.g16(block.wrapping_add(22));
        let (int, ext) = self.floppy_drives();
        drive == int || drive == ext
    }

    /// Control calls: verify (5) and format (6, which blanks the image so
    /// Initialize can lay down a file system) succeed at once; eject (7)
    /// removes the disk; the rest runs the real driver.
    fn serve_sony_control(&mut self) {
        let block = self.sony_block();
        let drive = self.g16(block.wrapping_add(22));
        let code = self.g16(block.wrapping_add(26));
        self.sony_saw_control(drive, code);
        let (int, ext) = self.floppy_drives();
        let external = drive == ext;
        if !(external || drive == int) || self.floppy_of(external).is_none() {
            return;
        }
        match code {
            5 => {}
            6 => {
                let kind = self.g16(block.wrapping_add(28));
                self.sony_formatted(drive, kind);
                if let Some(img) = self.floppy_of(external) {
                    img.fill(0);
                }
            }
            7 => self.remove_media(drive),
            _ => return,
        }
        self.sony_finish(0);
    }

    /// Prime (read or write): copy whole sectors between the disk image and
    /// guest memory, then finish the request the way the driver does.
    fn serve_sony_prime(&mut self) {
        let block = self.sony_block();
        let trap = self.g16(block.wrapping_add(6));
        let drive = self.g16(block.wrapping_add(22));
        let external = drive == self.floppy_drives().1;
        if self.floppy_of(external).is_none() {
            // Answered here and at once. The Classic's own driver keeps
            // trying an empty drive: a disk put in at the flashing "?"
            // arrived in the middle of a read of the boot blocks, the read
            // failed on the IWM, and the ROM ejected the disk.
            return self.sony_finish(OFF_LINE_ERR);
        }
        let buf_raw = self.g32(block.wrapping_add(32));
        let count = self.g32(block.wrapping_add(36));
        let pos_raw = self.g32(block.wrapping_add(46));
        self.sony_saw_prime(trap, drive, pos_raw, count, buf_raw);
        let buf = self.sony_buffer(buf_raw);
        let write = trap & 0xFF == 0x03;
        let n = count & !0x1FF;
        let img_len = self.floppy_of(external).map_or(0, |f| f.len() as u64);
        // ioPosMode (+44): 2 = relative to the end of the disk (HFS writes
        // its alternate MDB that way), otherwise from the start.
        let pos = if self.g16(block.wrapping_add(44)) & 3 == 2 {
            (img_len as i64 + i64::from(pos_raw as i32)).max(0) as u32
        } else {
            pos_raw
        };
        if u64::from(pos) + u64::from(n) > img_len {
            return self.sony_finish(0xFFFF_FFCF); // paramErr-like
        }
        for i in 0..n {
            let off = (pos + i) as usize;
            if write {
                let b = self.g8(buf.wrapping_add(i));
                if let Some(f) = self.floppy_of(external) {
                    f[off] = b;
                }
            } else {
                let b = self.floppy_of(external).map_or(0, |f| f[off]);
                self.p8(buf.wrapping_add(i), b);
            }
        }
        self.p32(block.wrapping_add(40), n);
        self.p32(block.wrapping_add(46), pos + n);
        if img_len > 0 {
            self.set_disk_accessed(drive);
        }
        self.sony_moved(external, write, n / 512);
        self.sony_finish(0);
    }

    /// The elements of the drive queue (`DrvQHdr.qHead`, $30A).
    fn drive_elements(&mut self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut next = self.g32(0x30A);
        for _ in 0..32 {
            let Some(e) = self.link(next) else {
                break;
            };
            out.push(e);
            next = self.g32(e);
        }
        out
    }

    /// The drive queue element of `drive`.
    fn drive_queue_element(&mut self, drive: u16) -> Option<u32> {
        self.drive_elements()
            .into_iter()
            .find(|&e| self.g16(e.wrapping_add(6)) == drive)
    }

    /// (drive number, driver reference number) of each drive.
    fn drive_refs(&mut self) -> Vec<(u16, i16)> {
        self.drive_elements()
            .into_iter()
            .map(|e| {
                (
                    self.g16(e.wrapping_add(6)),
                    self.g16(e.wrapping_add(8)) as i16,
                )
            })
            .collect()
    }

    /// The "disk in place" byte (at -3) of a drive queue element cleared, as
    /// the real `_Eject` does; left at 1 the driver believes the drive still
    /// holds a disk and never raises the disk-inserted event for the next one.
    fn clear_disk_in_place(&mut self, drive: u16) {
        if let Some(e) = self.drive_queue_element(drive) {
            if self.g8(e.wrapping_sub(3)) != 8 {
                self.p8(e.wrapping_sub(3), 0); // 8 = fixed disk: leave it
            }
        }
    }

    /// The "disk in place" byte of a floppy drive set to 2 (accessed), as the
    /// real driver does at the first read or write of a disk. Left at 0 for
    /// the start-up disk, the driver's drive poll announces that disk once
    /// more; Systems 3.1 and 4.0 on the 64K ROM answer by ejecting it.
    fn set_disk_accessed(&mut self, drive: u16) {
        if let Some(e) = self.drive_queue_element(drive) {
            if self.g8(e.wrapping_sub(3)) < 2 {
                self.p8(e.wrapping_sub(3), 2);
            }
        }
    }

    /// The mounted volumes as (name, volume reference number), read from the
    /// VCB queue ($358).
    fn mounted_volumes(&mut self) -> Vec<(String, i16)> {
        let mut out = Vec::new();
        let mut next = self.g32(0x358);
        for _ in 0..16 {
            let Some(v) = self.link(next) else {
                break;
            };
            let n = usize::from(self.g8(v + 44));
            let name = (0..n.min(27))
                .map(|i| char::from(self.g8(v + 45 + i as u32)))
                .collect();
            out.push((name, self.g16(v + 78) as i16));
            next = self.g32(v);
        }
        out
    }

    /// Fixed (SCSI) drives in the drive queue that have no volume mounted: the
    /// ROM boots from the first disk with a System and unmounts the others
    /// (disks, CD-ROM images), and nothing mounts them afterwards.
    fn unmounted_fixed_drives(&mut self) -> Vec<u16> {
        let mut mounted = Vec::new();
        let mut next = self.g32(0x358); // VCBQHdr.qHead
        for _ in 0..32 {
            let Some(v) = self.link(next) else {
                break;
            };
            mounted.push(self.g16(v + 72)); // vcbDrvNum
            next = self.g32(v);
        }
        let mut out = Vec::new();
        for e in self.drive_elements() {
            let drive = self.g16(e.wrapping_add(6));
            // The byte before qLink is "disk in place": 8 = fixed disk.
            if self.g8(e.wrapping_sub(3)) == 8 && !mounted.contains(&drive) {
                out.push(drive);
            }
        }
        out
    }

    /// Take the floppy out of `drive` whatever the guest is doing: its final
    /// contents are kept for the frontend and the drive reads empty. Other
    /// drives are left alone (a CD-ROM drive keeps its own state).
    fn remove_media(&mut self, drive: u16) {
        let (int, ext) = self.floppy_drives();
        if drive != int && drive != ext {
            return;
        }
        self.clear_disk_in_place(drive);
        let bay = self.floppy_bay();
        if drive == int {
            if let Some(d) = bay.internal.take() {
                bay.ejected[0] = Some(d);
            }
            bay.iwm.set_disk(false, false, false);
        } else {
            if let Some(d) = bay.external.take() {
                bay.ejected[1] = Some(d);
            }
            bay.iwm.ext.disk_present = false;
        }
        if let Some(swim) = bay.swim {
            swim.remove_disk(usize::from(drive != int));
        }
    }

    // ---- SCSI CD-ROM ------------------------------------------------------

    /// The SCSI ID of the CD-ROM drive behind drive queue entry `drive`
    /// (Apple's CD-ROM driver has reference number -33 - ID), if it is one.
    fn cd_drive_id(&mut self, drive: u16) -> Option<u8> {
        let (int, ext) = self.floppy_drives();
        if drive == int || drive == ext {
            return None;
        }
        let refnum = self.drive_refs().into_iter().find(|d| d.0 == drive)?.1;
        let id = -33 - i32::from(refnum);
        ((0..7).contains(&id) && self.scsi().is_cdrom(id as u8)).then_some(id as u8)
    }

    /// The drive number the Mac's CD-ROM driver gave the drive at SCSI `id`
    /// (the entry exists while the driver has a disc).
    fn cd_drive_number(&mut self, id: u8) -> Option<u16> {
        self.drive_refs()
            .into_iter()
            .find(|d| i32::from(d.1) == -33 - i32::from(id))
            .map(|d| d.0)
    }

    /// A disc is in the CD-ROM drive at SCSI `id`.
    fn cd_present(&self, id: u8) -> bool {
        self.scsi().cdrom_present(id)
    }

    /// Put a disc in the CD-ROM drive at SCSI `id` while the Mac runs. The
    /// Mac's CD-ROM driver (Apple CD-ROM in the System Folder) finds it at
    /// its next poll of the drive. False when there is no drive at `id` or
    /// it still holds a disc.
    fn insert_cd(&mut self, id: u8, image: Vec<u8>) -> bool {
        if !self.scsi().is_cdrom(id) || self.scsi().cdrom_present(id) {
            return false;
        }
        self.scsi_mut().attach_cdrom(id, image);
        true
    }

    /// Take the disc out of the CD-ROM drive at SCSI `id`. A disc the Mac
    /// has not locked in leaves at once. A mounted one has the tray locked:
    /// the Mac is asked to unmount and eject it at its next event call
    /// (what dragging it to the Trash does), and [`Guest68k::cd_present`]
    /// tells when it has gone; it stays if the Mac still uses the volume.
    /// False when there is no disc.
    fn eject_cd(&mut self, id: u8) -> bool {
        if !self.scsi().cdrom_present(id) {
            return false;
        }
        if self.scsi_mut().eject_cdrom(id) {
            return true;
        }
        match self.cd_drive_number(id) {
            Some(drive) => {
                self.request_eject(drive);
                true
            }
            None => false,
        }
    }

    /// After the guest ran `_UnmountVol` + `_Eject` on `drive`: if it is a
    /// CD-ROM drive, finish there and return true. The driver's eject opened
    /// the tray (START STOP UNIT); if it only unlocked it, the disc is taken
    /// out now. A volume the Mac could not unmount keeps the tray locked and
    /// the disc in.
    fn finish_cd_eject(&mut self, drive: u16) -> bool {
        match self.cd_drive_id(drive) {
            Some(id) => {
                self.scsi_mut().eject_cdrom(id);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guest that is nothing but 64 KB of memory, a SCSI bus and two
    /// floppy drives.
    struct Fake {
        ram: Vec<u8>,
        scsi: Ncr5380,
        floppy: [Option<Vec<u8>>; 2],
        ejected: [Option<Vec<u8>>; 2],
        iwm: Iwm,
        asked: Option<u16>,
        /// A0 of the driver request under test, and how it finished.
        block: u32,
        finished: Option<u32>,
        moved: Vec<(bool, bool, u32)>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                ram: vec![0; 0x1_0000],
                scsi: Ncr5380::default(),
                floppy: [None, None],
                ejected: [None, None],
                iwm: Iwm::default(),
                asked: None,
                block: 0x3000,
                finished: None,
                moved: Vec::new(),
            }
        }

        fn p16(&mut self, a: u32, v: u16) {
            self.p8(a, (v >> 8) as u8);
            self.p8(a + 1, v as u8);
        }

        /// An I/O parameter block at `block` for the `.Sony` driver.
        fn request(&mut self, trap: u16, drive: u16, code: u16, buf: u32, count: u32, pos: u32) {
            let b = self.block;
            self.p16(b + 6, trap);
            self.p16(b + 22, drive);
            self.p16(b + 26, code);
            self.p32(b + 32, buf);
            self.p32(b + 36, count);
            self.p16(b + 44, 1); // from the start
            self.p32(b + 46, pos);
            self.finished = None;
        }

        /// A drive queue element at `at`: flags byte -3, link, drive, refnum.
        fn drive(&mut self, at: u32, next: u32, in_place: u8, drive: u16, refnum: i16) {
            self.p8(at - 3, in_place);
            self.p32(at, next);
            self.p16(at + 6, drive);
            self.p16(at + 8, refnum as u16);
        }

        /// A volume control block at `at`.
        fn volume(&mut self, at: u32, next: u32, name: &str, drive: u16, vref: i16) {
            self.p32(at, next);
            self.p8(at + 44, name.len() as u8);
            for (i, b) in name.bytes().enumerate() {
                self.p8(at + 45 + i as u32, b);
            }
            self.p16(at + 72, drive);
            self.p16(at + 78, vref as u16);
        }
    }

    impl Guest68k for Fake {
        fn g8(&mut self, a: u32) -> u8 {
            self.ram[a as usize & 0xFFFF]
        }
        fn p8(&mut self, a: u32, v: u8) {
            self.ram[a as usize & 0xFFFF] = v;
        }
        fn link(&self, p: u32) -> Option<u32> {
            let p = p & 0xFF_FFFF;
            (p != 0 && p < 0x1_0000).then_some(p)
        }
        fn scsi(&self) -> &Ncr5380 {
            &self.scsi
        }
        fn scsi_mut(&mut self) -> &mut Ncr5380 {
            &mut self.scsi
        }
        fn floppy_drives(&self) -> (u16, u16) {
            (1, 2)
        }
        fn floppy_bay(&mut self) -> FloppyBay<'_> {
            let [internal, external] = &mut self.floppy;
            FloppyBay {
                internal,
                external,
                ejected: &mut self.ejected,
                iwm: &mut self.iwm,
                swim: None,
            }
        }
        fn request_eject(&mut self, drive: u16) {
            self.asked = Some(drive);
        }
        fn sony_block(&self) -> u32 {
            self.block
        }
        fn sony_finish(&mut self, d0: u32) {
            self.finished = Some(d0);
        }
        fn sony_moved(&mut self, ext: bool, write: bool, blocks: u32) {
            self.moved.push((ext, write, blocks));
        }
    }

    /// Two floppy drives, a hard disk (ID 0, drive 8) and a CD-ROM drive
    /// with a disc (ID 3, drive 4); the hard disk and the disc are mounted.
    fn guest() -> Fake {
        let mut g = Fake::new();
        g.p32(0x30A, 0x1000);
        g.drive(0x1000, 0x1100, 1, 1, -5);
        g.drive(0x1100, 0x1200, 0, 2, -5);
        g.drive(0x1200, 0x1300, 8, 8, -33);
        g.drive(0x1300, 0xFF00_0000, 1, 4, -36); // the top byte is flags
        g.p32(0x358, 0x2000);
        g.volume(0x2000, 0x2100, "Untitled", 8, -1);
        g.volume(0x2100, 0, "Mac OS 8", 4, -2);
        g.scsi.attach_disk(0, vec![0; 4096]);
        g.scsi.attach_cdrom(3, vec![0; 4 * 2048]);
        g
    }

    #[test]
    fn a_rom_is_named_by_its_first_four_bytes() {
        assert_eq!(rom_id(&[0x42, 0x0D, 0xBF, 0xF3, 0x4E, 0xFA]), 0x420D_BFF3);
        assert_eq!(rom_id(&[0x42, 0x0D]), 0, "too short to be a ROM");
    }

    #[test]
    fn the_drive_and_volume_queues_are_read_from_guest_memory() {
        let mut g = guest();
        assert_eq!(g.drive_refs(), [(1, -5), (2, -5), (8, -33), (4, -36)]);
        assert_eq!(g.drive_queue_element(8), Some(0x1200));
        assert_eq!(g.drive_queue_element(9), None);
        assert_eq!(
            g.mounted_volumes(),
            [("Untitled".to_string(), -1), ("Mac OS 8".to_string(), -2)]
        );
        assert!(g.unmounted_fixed_drives().is_empty());
        // A second fixed disk without a volume.
        g.p32(0x1300, 0x1400);
        g.drive(0x1400, 0, 8, 9, -34);
        assert_eq!(g.unmounted_fixed_drives(), [9]);
    }

    #[test]
    fn the_sony_driver_reads_writes_formats_and_ejects_a_floppy() {
        let mut g = guest();
        let mut disk = vec![0u8; 4 * 512];
        for (i, b) in disk.iter_mut().enumerate() {
            *b = (i / 512) as u8 + 1;
        }
        g.floppy[1] = Some(disk);
        // No disk in the internal drive: offline, at once.
        g.request(0xA002, 1, 0, 0x4000, 512, 0);
        assert!(g.sony_serves_drive());
        g.serve_sony_prime();
        assert_eq!(g.finished, Some(OFF_LINE_ERR));
        // Another driver's drive is not served here.
        g.request(0xA002, 8, 0, 0x4000, 512, 0);
        assert!(!g.sony_serves_drive());
        // Read sector 2 of the external drive (whole sectors only).
        g.request(0xA002, 2, 0, 0x4000, 512 + 100, 2 * 512);
        assert!(g.sony_serves_drive());
        g.serve_sony_prime();
        assert_eq!(g.finished, Some(0));
        assert_eq!(g.g8(0x1100 - 3), 2, "the disk is marked as accessed");
        assert_eq!((g.g8(0x4000), g.g8(0x41FF), g.g8(0x4200)), (3, 3, 0));
        assert_eq!(g.g32(0x3000 + 40), 512, "ioActCount");
        assert_eq!(g.g32(0x3000 + 46), 3 * 512, "ioPosOffset moved on");
        // Write it back to sector 0.
        g.request(0xA003, 2, 0, 0x4000, 512, 0);
        g.serve_sony_prime();
        assert_eq!(g.floppy[1].as_ref().unwrap()[..512], [3u8; 512]);
        assert_eq!(g.moved, [(true, false, 1), (true, true, 1)]);
        // From the end of the disk (ioPosMode 2, offset -512): the last sector.
        g.request(0xA002, 2, 0, 0x5000, 512, (-512i32) as u32);
        g.p16(0x3000 + 44, 2);
        g.serve_sony_prime();
        assert_eq!((g.finished, g.g8(0x5000)), (Some(0), 4));
        // Past the end: an error, nothing moved.
        g.request(0xA002, 2, 0, 0x4000, 1024, 3 * 512);
        g.serve_sony_prime();
        assert_eq!(g.finished, Some(0xFFFF_FFCF));
        assert_eq!(g.moved.len(), 3);
        // Control: an unknown code is the real driver's, verify succeeds,
        // format blanks the disk, eject takes it out.
        g.request(0xA004, 2, 21, 0, 0, 0);
        g.serve_sony_control();
        assert_eq!(g.finished, None);
        g.request(0xA004, 2, 5, 0, 0, 0);
        g.serve_sony_control();
        assert_eq!(g.finished, Some(0));
        g.request(0xA004, 2, 6, 0, 0, 0);
        g.serve_sony_control();
        assert!(g.floppy[1].as_ref().unwrap().iter().all(|&b| b == 0));
        g.request(0xA004, 2, 7, 0, 0, 0);
        g.serve_sony_control();
        assert_eq!(g.finished, Some(0));
        assert!(g.floppy[1].is_none() && g.ejected[1].is_some());
    }

    #[test]
    fn a_floppy_is_taken_out_and_kept_but_a_fixed_disk_is_left_alone() {
        let mut g = guest();
        g.floppy[0] = Some(vec![7; 16]);
        g.floppy[1] = Some(vec![8; 16]);
        g.remove_media(1);
        assert_eq!(g.g8(0x1000 - 3), 0, "disk in place cleared");
        assert_eq!(g.ejected[0], Some(vec![7; 16]));
        assert!(g.floppy[0].is_none() && g.floppy[1].is_some());
        g.remove_media(2);
        assert_eq!(g.ejected[1], Some(vec![8; 16]));
        // Not a floppy drive: nothing changes, also not its queue element.
        g.remove_media(8);
        g.remove_media(4);
        assert_eq!((g.g8(0x1200 - 3), g.g8(0x1300 - 3)), (8, 1));
        g.clear_disk_in_place(8);
        assert_eq!(g.g8(0x1200 - 3), 8, "a fixed disk stays in place");
    }

    #[test]
    fn a_disc_leaves_at_once_or_through_the_guest_when_the_tray_is_locked() {
        let mut g = guest();
        assert_eq!(g.cd_drive_id(4), Some(3));
        assert_eq!(g.cd_drive_id(8), None, "a hard disk");
        assert_eq!(g.cd_drive_id(1), None, "a floppy drive");
        assert_eq!(g.cd_drive_number(3), Some(4));
        assert!(g.cd_present(3));
        assert!(!g.insert_cd(3, vec![0; 2048]), "the drive is full");
        assert!(!g.insert_cd(5, vec![0; 2048]), "no drive there");
        // Unlocked: the disc is out at once and the guest is not asked.
        assert!(g.eject_cd(3));
        assert!(!g.cd_present(3) && g.asked.is_none());
        assert!(!g.eject_cd(3), "nothing to eject");
        // Locked by the guest's driver: the guest is asked to eject drive 4.
        assert!(g.insert_cd(3, vec![0; 4 * 2048]));
        // (The first command after a disc change reports unit attention.)
        g.scsi.host_begin(3, &[0, 0, 0, 0, 0, 0]);
        g.scsi.host_status();
        g.scsi.host_begin(3, &[0x1E, 0, 0, 0, 1, 0]);
        g.scsi.host_status();
        assert!(g.eject_cd(3));
        assert!(g.cd_present(3));
        assert_eq!(g.asked, Some(4));
        // The guest could not unmount: the tray is still locked.
        assert!(g.finish_cd_eject(4));
        assert!(g.cd_present(3));
        // The guest's driver allowed removal: the disc goes.
        g.scsi.host_begin(3, &[0x1E, 0, 0, 0, 0, 0]);
        g.scsi.host_status();
        assert!(g.finish_cd_eject(4));
        assert!(!g.cd_present(3));
        assert!(!g.finish_cd_eject(1), "a floppy drive is not finished here");
    }
}
