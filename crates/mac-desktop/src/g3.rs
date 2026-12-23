//! The Beige Power Macintosh G3 (`ppc-g3`) behind the calls the desktop
//! makes of every machine, and behind `mac_core::Machine`.
//!
//! The picture is the ATI chip's frame converted to `00RRGGBB` once per
//! emulated frame into a buffer that is kept (no allocation per frame),
//! with the hardware cursor drawn in. Sound is the Screamer codec's output:
//! 44,100 Hz, 16-bit, stereo. The hard disks are ATA; the Beige G3 also
//! takes SCSI disks on its MESH bus (the profile's SCSI IDs 2 to 6). There
//! is no serial LocalTalk bridge yet: those calls answer with nothing,
//! through an SCC that is not connected.

use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_devices::pci::{ChangeLog, PictureChange};
use mac_devices::Scc;
use ppc_g3::BeigeG3;

/// Millions of instructions per guest second the desktop runs the G3 at.
/// The interpreter manages about 140 on the development host; 100 leaves
/// room for the devices and the presentation and keeps real time there.
/// The desktop starts it here and raises it while the host has time to
/// spare (`Pace` in `main.rs`).
pub const DESKTOP_MIPS: u32 = 100;

/// Seconds between 1904 (the Mac epoch) and 1970 (the Unix one).
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;

pub struct G3Machine {
    pub g3: BeigeG3,
    /// Frames run.
    pub frames: u64,
    /// The picture as `00RRGGBB` words (shown as bytes in place, see
    /// [`crate::machine::xrgb_bytes`]), and its size.
    words: Vec<u32>,
    size: (u32, u32),
    /// Which picture of a PCI display card `words` holds (the card's token,
    /// see `PciSlots::nth_screen_update`); `u64::MAX` when it holds another
    /// picture. Only used without the on-board ATI.
    card_seen: u64,
    /// What changed in `words` since the presenter last asked.
    changes: ChangeLog,
    pram: [u8; 256],
    /// Not connected to anything (the frontend's serial code asks for
    /// it).
    pub scc: Scc,
    /// The floppy that last left the drive (for the write-back), once.
    ejected: Option<Vec<u8>>,
    /// A floppy waiting to go in once the driver has seen the drive empty
    /// (a swap), and the frames left.
    pending_floppy: Option<(Vec<u8>, u32)>,
    /// Where the CD-ROM drive is: (ATA cell, unit). The Beige G3's is the
    /// master on the second cell; the Blue and White G3's only cell in
    /// the device tree is the first, where the drive is the master (the
    /// hard disks are on the Ultra ATA controller). A Blue and White
    /// state saved before that controller was emulated has the hard disk
    /// as the cell's master and the drive as its slave (`place_drives`).
    cd_at: (usize, usize),
    /// The ATA bus the hard disks are on (`G3Bus::attach_drive`'s
    /// numbers): the first cell, or the Blue and White G3's Ultra ATA
    /// controller.
    hd_cell: usize,
    /// The machine is a Power Mac G4 (PCI Graphics) on the Blue and White
    /// G3's firmware, which `nvramrc` has call it `PowerMac1,2`
    /// (`BeigeG3::name_as_g4`).
    names_g4: bool,
}

/// Frames a swapped floppy waits outside the drive: the Mac OS driver looks
/// at the drive about once a second.
const SWAP_FRAMES: u32 = 90;

impl G3Machine {
    /// A machine with `ram_mb` of RAM and the 4 MB boot ROM; `None` if the
    /// ROM is not 4 MB.
    #[cfg(test)]
    pub fn new(rom: &[u8], ram_mb: usize) -> Option<G3Machine> {
        G3Machine::for_board(ppc_g3::Board::Gossamer, rom, ram_mb)
    }

    /// The machine of `board` with its boot ROM: 4 MB for the Beige G3,
    /// 1 MB for the Blue and White G3; `None` for another size.
    pub fn for_board(board: ppc_g3::Board, rom: &[u8], ram_mb: usize) -> Option<G3Machine> {
        G3Machine::with(BeigeG3::for_board(board, ram_mb), rom)
    }

    /// The Power Mac G4 (PCI Graphics): the Blue and White G3's board
    /// with a 7400 and a 1 MB boot ROM, the Blue and White's own let onto
    /// that processor (`BeigeG3::load_g4_rom`); `None` for another size.
    pub fn g4_pci(rom: &[u8], ram_mb: usize) -> Option<G3Machine> {
        G3Machine::with(BeigeG3::power_mac_g4_pci(ram_mb), rom)
    }

    fn with(mut g3: BeigeG3, rom: &[u8]) -> Option<G3Machine> {
        let yosemite = g3.bus.board == ppc_g3::Board::Yosemite;
        let size = if yosemite {
            ppc_g3::yosemite::ROM_SIZE
        } else {
            ppc_g3::ROM_SIZE
        };
        // A G4 on the Blue and White's firmware is named by `nvramrc`.
        let names_g4 = g3.is_g4() && mac_core::fw_update::lift_g4_block(&mut rom.to_vec());
        let loaded = if g3.is_g4() {
            g3.load_g4_rom(rom)
        } else {
            g3.load_rom(rom)
        };
        if rom.len() != size || !loaded {
            return None;
        }
        g3.set_mips(DESKTOP_MIPS);
        let mut m = G3Machine {
            g3,
            frames: 0,
            words: Vec::new(),
            size: (640, 480),
            card_seen: u64::MAX,
            changes: ChangeLog::new(),
            pram: [0; 256],
            scc: Scc::new(),
            ejected: None,
            pending_floppy: None,
            cd_at: (1, 0),
            hd_cell: 0,
            names_g4,
        };
        m.place_drives();
        m.refresh();
        Some(m)
    }

    /// Put a floppy image (raw or Disk Copy 4.2) in the drive: 1.44 MB or
    /// 720 KB MFM disks only (the Beige G3's controller cannot read 800 KB
    /// GCR disks).
    pub fn mount_floppy(&mut self, image: Vec<u8>) -> bool {
        match mac_core::DiskImage::from_bytes(&image) {
            Ok(disk) => self.g3.insert_floppy(disk.data, false),
            Err(_) => false,
        }
    }

    pub fn floppy_data(&self, slot: u8) -> Option<&[u8]> {
        (slot == 1)
            .then(|| self.g3.floppy().map(|d| &d.data[..]))
            .flatten()
    }

    /// Take the floppy out (the drive ejects by hand: the Mac OS sees the
    /// drive empty at its next look).
    pub fn eject_floppy(&mut self, slot: u8) -> u16 {
        if slot != 1 {
            return 0;
        }
        self.pending_floppy = None;
        match self.g3.eject_floppy() {
            Some(d) => {
                self.ejected = Some(d.data);
                1
            }
            None => 0,
        }
    }

    pub fn take_ejected(&mut self, slot: u8) -> Option<Vec<u8>> {
        (slot == 1).then(|| self.ejected.take()).flatten()
    }

    /// A swap is under way: the old disk is out, the new one not yet in.
    pub fn floppy_swapping(&self) -> bool {
        self.pending_floppy.is_some()
    }

    /// Replace the floppy: out now, the new one in a moment later.
    pub fn swap_floppy(&mut self, slot: u8, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if slot != 1 || ppc_g3::fdc::Disk::new(disk.data.clone(), false).is_none() {
            return false;
        }
        if self.g3.floppy().is_some() {
            self.eject_floppy(1);
            self.pending_floppy = Some((image, SWAP_FRAMES));
            true
        } else {
            self.mount_floppy(image)
        }
    }

    /// Where this machine's drives are, from its board and what is on
    /// it.
    fn place_drives(&mut self) {
        let yosemite = self.g3.bus.board == ppc_g3::Board::Yosemite;
        let ultra = self.g3.bus.ata_bus(ppc_g3::ULTRA_ATA_CELL).is_some();
        (self.hd_cell, self.cd_at) = match (yosemite, ultra) {
            (true, true) => (ppc_g3::ULTRA_ATA_CELL, (0, 0)),
            (true, false) => (0, (0, 1)),
            (false, _) => (0, (1, 0)),
        };
    }

    /// The hard disks are on the Blue and White G3's Ultra ATA
    /// controller.
    #[cfg(test)]
    pub fn disks_on_ultra_ata(&self) -> bool {
        self.hd_cell == ppc_g3::ULTRA_ATA_CELL
    }

    /// A hard disk on the first ATA cell: `unit` 0 is the master (the
    /// profile's SCSI ID 0), 1 the slave (ID 1). The Mac OS looks for the
    /// slave only with the later ROM (78F57389); the first (79D68D63)
    /// never selects device 1 on that cell. On the Blue and White G3 the
    /// disks are on the Ultra ATA controller's first bus.
    pub fn attach_disk(&mut self, unit: usize, image: Vec<u8>) {
        self.g3.bus.attach_disk(self.hd_cell, unit, image);
    }

    /// A hard disk on the first ATA cell as a sparse image file, used in
    /// place (nothing to write back: the file is the disk).
    pub fn attach_sparse_disk(&mut self, unit: usize, image: mac_core::sparse::SparseImage) {
        self.g3.bus.attach_sparse_disk(self.hd_cell, unit, image);
    }

    /// The CD-ROM drive on the second ATA cell (master), with a disc or
    /// empty.
    pub fn attach_cdrom(&mut self, image: Option<Vec<u8>>) {
        let (cell, unit) = self.cd_at;
        self.g3.bus.attach_cdrom(cell, unit, image);
    }

    /// Put another disc into the CD-ROM drive, or take the disc out
    /// (`None`), while the machine runs: the guest's driver sees the change
    /// at its next poll. False when the guest has locked the tray (the Mac
    /// OS does while a disc is mounted: eject it in the guest first).
    /// A disc is in the ATAPI CD-ROM drive.
    pub fn has_disc(&self) -> bool {
        let (cell, unit) = self.cd_at;
        self.g3.bus.ata[cell].drives[unit]
            .as_ref()
            .is_some_and(|d| d.image.is_some())
    }

    pub fn change_cd(&mut self, image: Option<Vec<u8>>) -> bool {
        let (cell, unit) = self.cd_at;
        self.g3.bus.ata[cell].drives[unit]
            .as_mut()
            .is_some_and(|d| d.change_disc(image))
    }

    /// The ATAPI CD-ROM drive's audio player (the audio tracks of the disc
    /// in it).
    pub fn cd_player(&mut self) -> Option<&mut mac_devices::cd_audio::CdPlayer> {
        let (cell, unit) = self.cd_at;
        self.g3.bus.ata[cell].drives[unit]
            .as_mut()
            .map(|d| &mut d.audio)
    }

    /// A hard disk image (unit 0 master, 1 slave) as it is now (the guest
    /// may have written to it).
    pub fn disk_data(&self, unit: usize) -> Option<&[u8]> {
        self.g3
            .bus
            .ata_bus(self.hd_cell)?
            .drives
            .get(unit)?
            .as_ref()
            .and_then(|d| d.image.as_deref())
    }

    /// Open Firmware's NVRAM and the PRAM, to keep between sessions.
    pub fn nvram_image(&self) -> Vec<u8> {
        self.g3.nvram_image()
    }

    pub fn load_nvram_image(&mut self, image: &[u8]) -> bool {
        let ok = self.g3.load_nvram_image(image);
        if ok {
            self.pram.copy_from_slice(&self.g3.bus.cuda.pram);
        }
        self.name_g4();
        ok
    }

    /// The G4's name back in `nvramrc`, where the firmware is the Blue
    /// and White G3's (after NVRAM was replaced, before a restart).
    fn name_g4(&mut self) {
        if self.names_g4 {
            self.g3.name_as_g4();
        }
    }

    /// Convert the frame shown: the on-board chip's, or without it the
    /// first PCI display card's; nothing to show is black.
    pub(crate) fn refresh(&mut self) {
        // A 3D engine with its video on has the monitor (a Voodoo2 through
        // the pass-through cable, the Anubus display's own engine, a
        // Voodoo4 or 5 in full-screen 3D).
        if let Some(size) = self.g3.bus.slots.passthrough(&mut self.words) {
            self.size = size;
            self.card_seen = u64::MAX;
            self.changes.all();
            return;
        }
        let size = match self.g3.bus.ati.as_ref() {
            Some(a) => {
                self.changes.all();
                a.render_xrgb(&mut self.words)
                    .map(|(w, h)| (w as u32, h as u32))
            }
            // Without the on-board ATI a PCI display card is the screen:
            // converted only where the guest wrote since the last frame.
            None => {
                let shown = self
                    .g3
                    .bus
                    .slots
                    .nth_screen_update(0, &mut self.words, &mut self.card_seen)
                    .flatten();
                shown.map(|(size, change)| {
                    if size != self.size {
                        self.changes.all();
                    }
                    self.changes.note(change);
                    size
                })
            }
        };
        self.size = size.unwrap_or_else(|| {
            self.words.clear();
            self.words.resize(640 * 480, 0);
            self.card_seen = u64::MAX;
            self.changes.all();
            (640, 480)
        });
    }

    /// What changed in the picture since the one `seen` stands for (the
    /// presenter's token), in rows: gathered over every frame run since.
    pub fn picture_change(&mut self, seen: &mut u64) -> PictureChange {
        self.changes.take(seen)
    }

    /// The machine has no on-board display (`[slots] onboard_video =
    /// false`): the first display card in a PCI slot is the picture, in
    /// the main window.
    pub fn card_is_main_screen(&self) -> bool {
        self.g3.bus.ati.is_none()
    }

    pub fn screen_size(&self) -> (u32, u32) {
        self.size
    }

    pub fn mouse_rearm(&mut self) {
        self.g3.bus.cuda.adb.mouse_rearm();
    }

    /// The G3 has no fatal-fault detection yet.
    pub fn fault(&self) -> Option<&'static str> {
        None
    }

    /// The Mac OS has switched the computer off (Special > Shut Down).
    pub fn powered_off(&self) -> bool {
        self.g3.powered_off()
    }

    /// True once the desktop is up: the pointer is on and the menu bar is
    /// drawn. (The pointer alone came on with Mac OS 9.2.2's "Welcome to
    /// Mac OS" screen, about 900 frames before the Finder: the test matrix's
    /// M06.)
    pub fn finder_running(&mut self) -> bool {
        match self.g3.bus.ati.as_ref() {
            Some(a) => {
                a.reg32(ppc_g3::ati::reg::GEN_TEST_CNTL) & 0x80 != 0
                    && crate::g4::menu_bar_shown(self.size, &self.words)
            }
            // On a PCI card the Mac OS draws its own pointer: the menu bar
            // in the picture says the Finder is up.
            None => crate::g4::menu_bar_shown(self.size, &self.words),
        }
    }

    pub fn boot_pacing_done(&self) -> bool {
        true
    }

    /// Cuda's parameter RAM.
    pub fn pram(&self) -> &[u8; 256] {
        &self.pram
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.pram = *pram;
        self.g3.bus.cuda.pram.copy_from_slice(pram);
    }

    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.g3.bus.cuda.seconds = (unix_secs + MAC_EPOCH_OFFSET) as u32;
    }

    /// The whole machine (RAM and the hard disk image included; the CD
    /// image and the ROM are not).
    pub fn save_state(&mut self) -> Vec<u8> {
        self.g3.sync_rasterisers();
        self.g3.save_state()
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let mips = self.g3.bus.mips;
        // The monitor is not in the state: the one plugged in stays.
        let edid = self.g3.bus.ati.as_ref().map(|a| a.ddc.image.clone());
        self.g3.load_state(data)?;
        if let (Some(a), Some(e)) = (self.g3.bus.ati.as_mut(), edid) {
            a.ddc = mac_devices::ddc::Eeprom::new(e);
        }
        self.card_seen = u64::MAX;
        self.place_drives();
        self.g3.set_mips(mips);
        self.pram.copy_from_slice(&self.g3.bus.cuda.pram);
        self.refresh();
        Ok(())
    }

    /// A hard disk at SCSI `id` of the Beige G3's MESH bus. The Blue and
    /// White G3's board has no SCSI chip: nothing is attached there.
    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        if self.has_scsi() {
            self.g3.bus.attach_scsi_disk(id, image);
        }
    }

    /// The board has the MESH SCSI bus (the Beige G3's).
    pub fn has_scsi(&self) -> bool {
        self.g3.bus.board == ppc_g3::Board::Gossamer
    }
}

impl Machine for G3Machine {
    fn step_frame(&mut self) {
        self.g3.step_frame();
        self.frames += 1;
        if let Some((image, left)) = self.pending_floppy.take() {
            if left == 0 {
                self.mount_floppy(image);
            } else {
                self.pending_floppy = Some((image, left - 1));
            }
        }
        if self.g3.bus.cuda.pram[..] != self.pram[..] {
            self.pram.copy_from_slice(&self.g3.bus.cuda.pram);
        }
        self.refresh();
    }

    fn framebuffer(&self) -> FrameBuffer<'_> {
        FrameBuffer {
            width: self.size.0,
            height: self.size.1,
            stride: self.size.0 * 4,
            format: PixelFormat::Xrgb8888,
            data: crate::machine::xrgb_bytes(&self.words),
        }
    }

    /// What the Screamer codec played since the last call: interleaved
    /// left and right samples (silence while the Mac plays nothing).
    fn drain_audio(&mut self, out: &mut Vec<i16>) {
        self.g3.drain_audio(out);
    }

    fn audio_sample_rate(&self) -> u32 {
        ppc_g3::screamer::HOST_RATE
    }

    fn audio_channels(&self) -> u8 {
        2
    }

    fn key_event(&mut self, adb_code: u8, down: bool) {
        self.g3.key_event(adb_code, down);
    }

    fn mouse_move(&mut self, dx: i16, dy: i16) {
        self.g3.mouse_move(i32::from(dx), i32::from(dy));
    }

    fn mouse_button(&mut self, down: bool) {
        self.g3.mouse_button(down);
    }

    /// No floppy drive is modelled.
    fn insert_floppy(&mut self, _drive: usize, _image: Vec<u8>) {}

    fn reset(&mut self) {
        self.g3.reset();
        // (The Mac OS may have cleared NVRAM since.)
        self.name_g4();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_sized_rom_is_refused_and_a_blank_machine_shows_black() {
        assert!(G3Machine::new(&[0; 1024], 32).is_none());
        // A 4 MB image of zeros is not a ROM, but it loads: the machine
        // runs (into illegal instructions) and the picture stays black.
        let mut m = G3Machine::new(&vec![0; 0x40_0000], 32).expect("a 4 MB image");
        m.step_frame();
        let fb = m.framebuffer();
        assert_eq!((fb.width, fb.height, fb.stride), (640, 480, 2560));
        assert_eq!(fb.format, PixelFormat::Xrgb8888);
        assert_eq!(fb.data.len(), 640 * 480 * 4);
        assert!(fb.data.iter().all(|b| *b == 0));
        assert_eq!(m.frames, 1);
        assert!(!m.finder_running());
    }

    /// What the app shows for a state saved before the format changed:
    /// the reason, with both format numbers, and the machine as it was.
    #[test]
    fn a_state_of_an_older_format_is_refused_with_the_reason() {
        let mut m = G3Machine::new(&vec![0; 0x40_0000], 32).unwrap();
        let state = m.save_state();
        m.load_state(&state).expect("its own state loads");
        for old in *b"9A" {
            let mut legacy = state.clone();
            legacy[7] = old;
            let e = m.load_state(&legacy).unwrap_err();
            assert!(
                e.contains("another version of the emulator")
                    && e.contains(&format!(
                        "state format {}",
                        if old.is_ascii_uppercase() {
                            (10 + old - b'A').to_string()
                        } else {
                            char::from(old).to_string()
                        }
                    ))
                    && e.contains("reads format 12"),
                "{e}"
            );
        }
        assert!(m.save_state() == state, "a refused state changes nothing");
    }

    /// Without the on-board ATI the first PCI display card is the
    /// picture, converted only where it changed; its 3D engine takes the
    /// picture while its video is on and gives it back; and there is no
    /// second window for the card.
    #[test]
    fn without_the_onboard_ati_the_anubus_display_is_the_picture() {
        use mac_devices::anubus_gfx::{Mode, PixelFormat as Px};
        use mac_devices::pci::{Card, PciCard};
        use mac_devices::voodoo2::reg;
        let mut m = G3Machine::new(&vec![0; 0x40_0000], 32).unwrap();
        m.g3.bus.ati = None;
        assert!(m.card_is_main_screen());
        m.refresh();
        assert_eq!(m.screen_size(), (640, 480), "no display at all: black");
        let mut card = Card::by_name("anubus-gfx").unwrap();
        if let Card::Anubus(c) = &mut card {
            c.set_3d(true);
        }
        assert!(m.g3.insert_pci_card_with_rom("B1", card, None));
        fn card_of(m: &mut G3Machine) -> &mut mac_devices::anubus_gfx::AnubusGfx {
            match m.g3.pci_card("B1") {
                Some(Card::Anubus(c)) => c,
                _ => panic!("the card"),
            }
        }
        let c = card_of(&mut m);
        assert!(c.set_mode(Mode {
            width: 1920,
            height: 1080,
            format: Px::Xrgb8888,
        }));
        c.set_enabled(true);
        c.vram[(10 * 1920 + 3) * 4..][..4].copy_from_slice(&0x0012_3456u32.to_be_bytes());
        c.touched_all();
        m.refresh();
        let mut seen = u64::MAX;
        assert_eq!(m.picture_change(&mut seen), PictureChange::All);
        let fb = m.framebuffer();
        assert_eq!((fb.width, fb.height), (1920, 1080));
        let a = (10 * 1920 + 3) * 4;
        assert_eq!(fb.data[a..a + 4], [0x56, 0x34, 0x12, 0]);
        // An idle screen: nothing converted, nothing to send.
        m.refresh();
        assert_eq!(m.picture_change(&mut seen), PictureChange::Same);
        // The engine's video on: its picture has the main window.
        let w = |m: &mut G3Machine, i: usize, v: u32| {
            card_of(m).write(8, (i * 4) as u32, v, !0, &mut []);
        };
        card_of(&mut m).function_mut(1).unwrap().write(0x40, 1);
        w(&mut m, reg::FBI_INIT0, 1);
        w(&mut m, reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
        m.refresh();
        assert_eq!(m.screen_size(), (640, 480));
        assert_eq!(m.picture_change(&mut seen), PictureChange::All);
        // Off again: the desktop is back, sent whole once.
        w(&mut m, reg::FBI_INIT0, 0);
        m.refresh();
        assert_eq!(m.screen_size(), (1920, 1080));
        assert_eq!(m.picture_change(&mut seen), PictureChange::All);
        m.refresh();
        assert_eq!(m.picture_change(&mut seen), PictureChange::Same);
        // One card, one window.
        let mut mac = crate::machine::Mac::G3(Box::new(m));
        assert!(!mac.has_second_screen());
        assert_eq!(mac.second_screen(&mut Vec::new()), None);
        let mut token = u64::MAX;
        assert_eq!(mac.second_screen_update(&mut Vec::new(), &mut token), None);
    }

    #[test]
    fn a_frame_gives_a_sixtieth_of_a_second_of_stereo_sound() {
        let mut m = G3Machine::new(&vec![0; 0x40_0000], 32).unwrap();
        assert_eq!((m.audio_sample_rate(), m.audio_channels()), (44_100, 2));
        let mut pcm = Vec::new();
        for _ in 0..60 {
            m.step_frame();
            m.drain_audio(&mut pcm);
        }
        // Nothing plays: a second of silence, left and right.
        assert_eq!(pcm.len(), 2 * 44_100);
        assert!(pcm.iter().all(|v| *v == 0));
    }

    /// The CD-ROM drive's disc is changed while the machine runs, unless
    /// the guest has locked the tray.
    #[test]
    fn a_disc_is_changed_without_a_new_machine() {
        let mut m = G3Machine::new(&vec![0; 0x40_0000], 32).unwrap();
        m.attach_cdrom(None);
        let drive = |m: &G3Machine| m.g3.bus.ata[1].drives[0].clone().unwrap();
        assert_eq!(drive(&m).blocks(), 0);
        m.step_frame();
        let frames = m.frames;
        assert!(m.change_cd(Some(vec![0x5A; 10 * 2048])));
        assert_eq!(drive(&m).blocks(), 10);
        assert_eq!(m.frames, frames, "the same machine");
        // Another disc, then none.
        assert!(m.change_cd(Some(vec![0xA5; 4 * 2048])));
        assert_eq!(drive(&m).blocks(), 4);
        assert!(m.change_cd(None));
        assert_eq!(drive(&m).blocks(), 0);
        // The guest's PREVENT MEDIUM REMOVAL holds the disc in.
        assert!(m.change_cd(Some(vec![1; 2048])));
        m.g3.bus.ata[1].drives[0].as_mut().unwrap().locked = true;
        assert!(!m.change_cd(None));
        assert!(!m.change_cd(Some(vec![2; 2048])));
        assert_eq!(drive(&m).blocks(), 1);
    }

    #[test]
    fn the_clock_and_pram_reach_cuda() {
        let mut m = G3Machine::new(&vec![0; 0x40_0000], 32).unwrap();
        m.set_clock_unix(0);
        assert_eq!(u64::from(m.g3.bus.cuda.seconds), MAC_EPOCH_OFFSET);
        let mut pram = [0u8; 256];
        pram[8] = 0x5A;
        m.set_pram(&pram);
        assert_eq!(m.g3.bus.cuda.pram[8], 0x5A);
        assert_eq!(m.pram()[8], 0x5A);
        m.g3.bus.cuda.pram[9] = 7;
        m.step_frame();
        assert_eq!(m.pram()[9], 7, "what the guest writes comes back");
    }
}
