//! The NuBus Power Macintoshes, the 6100/60, the 7100/66 and the 8100/80
//! (`ppc-pdm`),
//! behind the calls the desktop makes of every machine, and behind
//! `mac_core::Machine`.
//!
//! The picture is the on-board video's frame (in main memory, through
//! Ariel's colours) converted to `00RRGGBB` once per emulated frame into a
//! buffer that is kept; the monitor is the 13" RGB display (640 x 480),
//! the one the ROM and the Mac OS have been seen to drive. Sound is the
//! AWACS behind AMIC's buffers, resampled to 44,100 Hz, 16-bit, stereo.
//! The keyboard and mouse are ADB devices behind Cuda. The disks and the
//! CD-ROM drive are on the main bus, IDs 0-6: Curio's 53C94 on the 6100
//! and the 7100 (their only bus), the internal one (the second 53C94) on the 8100, whose
//! IDs ticked External go on Curio's (docs/power-mac-pdm.md). PRAM is Cuda's 256 bytes, kept in the
//! PRAM file like the 68k Macs'. There is no floppy drive model (SWIM3) or
//! Ethernet (MACE) yet.

use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_devices::{Ncr5380, Scc};
use ppc_pdm::{Model, Pdm};

/// Seconds between 1904 (the Mac epoch) and 1970 (the Unix one).
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;

/// The RAM sizes the desktop offers (MB): the board's 8 MB and SIMMs in
/// their sockets (`ppc_pdm::socket_sizes`); each starts System 7.5.3 to
/// the Finder.
pub const RAM_MB: [u32; 6] = [16, 24, 32, 40, 72, 128];
/// The 6100's: the board's 8 MB alone, or with a pair of 4, 8, 16 or
/// 32 MB SIMMs in its two sockets (72 MB is the most Apple sold; the ROM
/// sizes the pair as one bank).
pub const RAM_MB_6100: [u32; 5] = [8, 16, 24, 40, 72];

/// The RAM sizes offered for `model` (MB).
pub fn ram_mb(model: Model) -> &'static [u32] {
    match model {
        Model::Pm6100 => &RAM_MB_6100,
        Model::Pm7100 | Model::Pm8100 => &RAM_MB,
    }
}

/// The board's model for a profile's model id (`pm6100`, `pm7100` or
/// `pm8100`).
pub fn model_for(id: &str) -> Option<Model> {
    match id {
        "pm6100" => Some(Model::Pm6100),
        "pm7100" => Some(Model::Pm7100),
        "pm8100" => Some(Model::Pm8100),
        _ => None,
    }
}

pub struct PdmMachine {
    pub pm: Pdm,
    /// Frames run.
    pub frames: u64,
    /// The picture as `00RRGGBB` words (see [`crate::machine::xrgb_bytes`])
    /// and its size.
    words: Vec<u32>,
    size: (u32, u32),
    /// Not connected to anything (the frontend's serial code asks for it).
    pub scc: Scc,
}

impl PdmMachine {
    /// `model` with `ram_mb` of RAM in all (the board's 8 MB and the rest
    /// in SIMMs) and the 4 MB ROM; `None` if the ROM is not 4 MB.
    pub fn new(rom: &[u8], model: Model, ram_mb: usize) -> Option<Self> {
        let mut pm = Pdm::new(model, ram_mb.saturating_sub(8));
        if !pm.load_rom(rom) {
            return None;
        }
        let mut m = PdmMachine {
            pm,
            frames: 0,
            words: Vec::new(),
            size: (640, 480),
            scc: Scc::new(),
        };
        m.refresh();
        Some(m)
    }

    /// Convert the frame; a display that is off is black.
    fn refresh(&mut self) {
        match self.pm.render_xrgb(&mut self.words) {
            Some((w, h)) => self.size = (w as u32, h as u32),
            None => {
                let (w, h) = self.size;
                self.words.clear();
                self.words.resize((w * h) as usize, 0);
            }
        }
    }

    pub fn screen_size(&self) -> (u32, u32) {
        self.size
    }

    /// Whether the board has two buses (the 8100: its internal Fast SCSI
    /// bus and Curio's).
    fn two_buses(&self) -> bool {
        self.pm.bus.has_scsi2()
    }

    /// A disk on the main bus at `id` (see [`Self::scsi`]).
    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        self.scsi().attach_disk(id, image);
    }

    /// The main bus's targets, where the desktop's SCSI disks and CD-ROM
    /// drive go: the 8100's internal bus (its second 53C94), as on the
    /// real machine; on the 7100 the one bus, behind Curio's 53C94.
    pub fn scsi(&mut self) -> &mut Ncr5380 {
        if self.two_buses() {
            &mut self.pm.bus.targets2
        } else {
            &mut self.pm.bus.targets
        }
    }

    /// The main bus, read-only.
    pub fn scsi_ref(&self) -> &Ncr5380 {
        if self.two_buses() {
            &self.pm.bus.targets2
        } else {
            &self.pm.bus.targets
        }
    }

    /// The 8100's external bus (Curio's) when it has a target at `id`.
    pub fn external_at(&self, id: u8) -> Option<&Ncr5380> {
        let bus = &self.pm.bus;
        (self.two_buses() && bus.targets.has_target(id)).then_some(&bus.targets)
    }

    /// Move the disk or drive at `id` from the 8100's internal bus to the
    /// external one (Curio's), keeping its ID; false on the 7100 (one bus)
    /// or with nothing there.
    pub fn move_to_external(&mut self, id: u8) -> bool {
        if !self.two_buses() {
            return false;
        }
        let bus = &mut self.pm.bus;
        bus.targets2.move_target(id, &mut bus.targets)
    }

    /// The bus the CD-ROM drive at `id` is on (the main bus first).
    fn cd_bus(&mut self, id: u8) -> Option<&mut Ncr5380> {
        if self.scsi().is_cdrom(id) {
            return Some(self.scsi());
        }
        let two = self.two_buses();
        let bus = &mut self.pm.bus.targets;
        (two && bus.is_cdrom(id)).then_some(bus)
    }

    /// Put a disc in the empty CD-ROM drive at `id` while the machine
    /// runs: the Mac OS's CD-ROM driver sees it at its next look.
    pub fn insert_cd(&mut self, id: u8, image: Vec<u8>) -> bool {
        match self.cd_bus(id) {
            Some(bus) if !bus.cdrom_present(id) => {
                bus.attach_cdrom(id, image);
                true
            }
            _ => false,
        }
    }

    /// Take the disc out of the CD-ROM drive at `id`; false while the Mac
    /// OS holds the tray locked (a mounted disc: eject it in the Mac).
    pub fn eject_cd(&mut self, id: u8) -> bool {
        self.cd_bus(id).is_some_and(|bus| bus.eject_cdrom(id))
    }

    /// The start-up disk by SCSI ID, on the bus it is on: put into the
    /// extended PRAM's record when the ROM reads it
    /// (`Cuda::startup_record`).
    pub fn set_startup_scsi_id(&mut self, id: u8) {
        let bus = u8::from(self.external_at(id).is_some());
        let r = mac_devices::rtc::startup_record_for_scsi_bus(bus, id);
        self.pm.bus.cuda.startup_record = Some(r);
    }

    /// Where the 68k's low memory (logical page 0) is in RAM: the
    /// nanokernel maps it away from physical 0.
    pub fn low_memory(&self) -> usize {
        self.pm
            .physical(0)
            .and_then(|pa| self.pm.bus.ram_index(pa))
            .unwrap_or(0)
    }

    pub fn mouse_rearm(&mut self) {
        self.pm.bus.cuda.adb.mouse_rearm();
    }

    pub fn fault(&self) -> Option<&'static str> {
        None
    }

    /// The Mac OS has switched the computer off (Special > Shut Down).
    pub fn powered_off(&self) -> bool {
        self.pm.bus.cuda.power_off
    }

    /// The Finder is the current application (`CurApName`).
    pub fn finder_running(&mut self) -> bool {
        self.pm.finder_running()
    }

    pub fn boot_pacing_done(&self) -> bool {
        true
    }

    /// Cuda's PRAM.
    pub fn pram(&self) -> &[u8; 256] {
        self.pm.bus.cuda.pram[..256]
            .try_into()
            .expect("256 bytes of PRAM")
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.pm.bus.cuda.pram[..256].copy_from_slice(pram);
    }

    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.pm.bus.cuda.seconds = (unix_secs + MAC_EPOCH_OFFSET) as u32;
    }

    /// The whole machine (RAM, the devices, PRAM; not the ROM or the
    /// disks).
    pub fn save_state(&mut self) -> Vec<u8> {
        self.pm.save_state()
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        self.pm.load_state(data)?;
        self.refresh();
        Ok(())
    }
}

impl Machine for PdmMachine {
    fn step_frame(&mut self) {
        self.pm.step_frame();
        self.frames += 1;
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

    /// What the AWACS played since the last call: interleaved left and
    /// right (silence while the Mac plays nothing).
    fn drain_audio(&mut self, out: &mut Vec<i16>) {
        self.pm.drain_audio(out);
    }

    fn audio_sample_rate(&self) -> u32 {
        mac_devices::screamer::HOST_RATE
    }

    fn audio_channels(&self) -> u8 {
        2
    }

    fn key_event(&mut self, adb_code: u8, down: bool) {
        self.pm.key_event(adb_code, down);
    }

    fn mouse_move(&mut self, dx: i16, dy: i16) {
        self.pm.mouse_move(i32::from(dx), i32::from(dy));
    }

    fn mouse_button(&mut self, down: bool) {
        self.pm.mouse_button(down);
    }

    /// No floppy drive is modelled (SWIM3).
    fn insert_floppy(&mut self, _drive: usize, _image: Vec<u8>) {}

    fn reset(&mut self) {
        self.pm.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The machine on a blank 4 MB ROM (no Apple code: what the desktop
    /// does around it, not what the Mac OS does).
    fn blank(model: Model) -> PdmMachine {
        PdmMachine::new(&vec![0; ppc_pdm::ROM_SIZE], model, 16).expect("a 4 MB ROM")
    }

    #[test]
    fn only_a_4_mb_rom_makes_a_machine_with_the_ram_asked_for() {
        assert!(PdmMachine::new(&vec![0; 0x10_0000], Model::Pm7100, 16).is_none());
        let m = PdmMachine::new(&vec![0; ppc_pdm::ROM_SIZE], Model::Pm8100, 40).unwrap();
        assert_eq!(m.pm.bus.simm_bytes(), 32 << 20);
        assert_eq!(m.pm.bus.sockets, [32 << 20]);
        assert_eq!(m.pm.bus.model, Model::Pm8100);
        assert_eq!(model_for("pm6100"), Some(Model::Pm6100));
        assert_eq!(model_for("pm7100"), Some(Model::Pm7100));
        // The 6100 with its 8 MB alone, and with a pair of SIMMs.
        let m = PdmMachine::new(&vec![0; ppc_pdm::ROM_SIZE], Model::Pm6100, 8).unwrap();
        assert_eq!((m.pm.bus.simm_bytes(), m.pm.bus.ram.len()), (0, 8 << 20));
        let m = PdmMachine::new(&vec![0; ppc_pdm::ROM_SIZE], Model::Pm6100, 72).unwrap();
        assert_eq!(m.pm.bus.sockets, [64 << 20]);
        for model in [Model::Pm6100, Model::Pm7100, Model::Pm8100] {
            for &mb in ram_mb(model) {
                let simms = ppc_pdm::socket_sizes(model, mb as usize - 8);
                assert_eq!(
                    simms.iter().sum::<usize>(),
                    (mb as usize - 8) << 20,
                    "{model:?}: {mb} MB fits the sockets"
                );
            }
        }
        assert_eq!(model_for("pm8100"), Some(Model::Pm8100));
        assert_eq!(model_for("pm8500"), None);
    }

    /// Before the ROM turns the display on the picture is black at
    /// 640x480, and a frame gives a sixtieth of a second of 44,100 Hz
    /// stereo sound.
    #[test]
    fn a_frame_gives_a_black_picture_and_its_sound() {
        let mut m = blank(Model::Pm7100);
        assert_eq!(m.audio_sample_rate(), 44_100);
        assert_eq!(m.audio_channels(), 2);
        let mut sound = Vec::new();
        for _ in 0..60 {
            m.step_frame();
            m.drain_audio(&mut sound);
        }
        assert_eq!(m.frames, 60);
        let fb = m.framebuffer();
        assert_eq!((fb.width, fb.height, fb.stride), (640, 480, 640 * 4));
        assert_eq!(fb.data.len(), 640 * 480 * 4);
        assert!(fb.data.iter().all(|&b| b == 0));
        // About a second, in left-right pairs, all silence.
        assert_eq!(sound.len() % 2, 0);
        assert!((80_000..=96_000).contains(&sound.len()), "{}", sound.len());
        assert!(sound.iter().all(|&s| s == 0));
    }

    /// The desktop's PRAM is Cuda's, both ways, and the start-up disk goes
    /// in its record.
    #[test]
    fn the_pram_is_cudas() {
        let mut m = blank(Model::Pm7100);
        let mut p = [0u8; 256];
        p[0x10] = 0xA8;
        m.set_pram(&p);
        assert_eq!(m.pm.bus.cuda.pram[0x10], 0xA8);
        m.set_startup_scsi_id(2);
        assert_eq!(m.pm.bus.cuda.startup_record, Some([0x10, 1, 0, 0]));
        assert_eq!(m.pram()[0x10], 0xA8);
        m.set_clock_unix(0);
        assert_eq!(m.pm.bus.cuda.seconds, MAC_EPOCH_OFFSET as u32);
        // Before the nanokernel maps anything, low memory is at 0.
        assert_eq!(m.low_memory(), 0);
    }

    /// The 7100's disks and CD-ROM drive are on Curio's bus, the 8100's
    /// on its internal bus unless moved to Curio's (the external one); a
    /// disc goes in and out of the empty drive on either.
    #[test]
    fn the_disks_and_the_cd_drive_go_on_the_main_bus() {
        let mut m = blank(Model::Pm7100);
        m.attach_scsi_disk(0, vec![0; 512 * 64]);
        assert!(m.pm.bus.targets.has_target(0));
        assert!(!m.move_to_external(0), "the 7100 has one bus");
        assert!(m.external_at(0).is_none());
        let mut m = blank(Model::Pm8100);
        m.attach_scsi_disk(0, vec![0; 512 * 64]);
        m.attach_scsi_disk(2, vec![0; 512 * 64]);
        m.scsi().attach_empty_cdrom(3);
        m.scsi().attach_empty_cdrom(4);
        assert!(m.pm.bus.targets2.has_target(0), "the internal bus");
        assert!(!m.pm.bus.targets.has_target(0));
        assert!(m.move_to_external(2));
        assert!(m.move_to_external(4));
        assert!(m.pm.bus.targets.has_target(2) && !m.pm.bus.targets2.has_target(2));
        assert!(m.external_at(2).is_some() && m.external_at(0).is_none());
        // The start-up disk is named with its bus.
        m.set_startup_scsi_id(2);
        assert_eq!(m.pm.bus.cuda.startup_record, Some([0x10, 1, 0, 1]));
        for id in [3, 4] {
            assert!(m.insert_cd(id, vec![0; 2048 * 16]), "ID {id}");
            assert!(!m.insert_cd(id, vec![0; 2048 * 16]), "already a disc");
            assert!(m.eject_cd(id));
        }
        assert!(!m.insert_cd(0, vec![0; 2048 * 16]), "a disk, not a drive");
    }

    /// F5 and F9: a state loads into the machine that saved it, and one
    /// from another machine or ROM is refused without changing anything.
    #[test]
    fn a_state_round_trips_and_a_foreign_one_is_refused() {
        let mut m = blank(Model::Pm7100);
        m.attach_scsi_disk(0, vec![0x5A; 512 * 64]);
        for _ in 0..3 {
            m.step_frame();
        }
        let state = m.save_state();
        assert!(state.starts_with(b"PDM601D"));
        m.load_state(&state).expect("its own state loads");
        assert!(m.save_state() == state);
        assert!(m.load_state(b"PM8500D.........").is_err());
        let mut rom = vec![0; ppc_pdm::ROM_SIZE];
        rom[0] = 1;
        let mut other = PdmMachine::new(&rom, Model::Pm7100, 16).unwrap();
        let e = other.load_state(&state).unwrap_err();
        assert!(e.contains("different ROM"), "{e}");
        assert!(m.save_state() == state, "a refused state changes nothing");
    }

    #[test]
    fn a_reset_keeps_the_disks_the_pram_and_counts() {
        let mut m = blank(Model::Pm7100);
        m.attach_scsi_disk(0, vec![0; 512 * 64]);
        m.pm.bus.cuda.pram[0x42] = 0x33;
        m.step_frame();
        m.reset();
        assert_eq!(m.pm.resets, 1);
        assert!(m.scsi().has_target(0));
        assert_eq!(m.pram()[0x42], 0x33);
    }
}
