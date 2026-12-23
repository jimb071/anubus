//! The Power Macintosh 8500/120 (`ppc-tnt`) behind the calls the desktop
//! makes of every machine, and behind `mac_core::Machine`.
//!
//! The picture is Control's frame converted to `00RRGGBB` once per emulated
//! frame into a buffer that is kept. Sound is AWACS's output: 44,100 Hz,
//! 16-bit, stereo. The keyboard and mouse are ADB devices behind Cuda. The
//! disks are SCSI: the profile's IDs are on the internal bus (MESH), where
//! the desktop's SCSI code finds them (`scsi_mut`), and IDs it names as
//! external go on the external bus (the 53C94). The extended PRAM is in
//! NVRAM (`0x1300`), so the desktop's PRAM is that window of it; NVRAM as a
//! whole is kept between sessions like the other Power Macs'. There is no
//! floppy drive model (SWIM3) or Ethernet (MACE) yet.

use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_devices::{Ncr5380, Scc};
use ppc_tnt::control::Monitor;
use ppc_tnt::Pm8500;

/// Seconds between 1904 (the Mac epoch) and 1970 (the Unix one).
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;

/// Where the extended PRAM is in NVRAM (the Mac OS's `_ReadXPRam` reads
/// byte `n` of it at `XPRAM + n`).
const XPRAM: usize = 0x1300;

/// The extended PRAM's start-up device record (`$78`-`$7B`).
const STARTUP_RECORD: usize = 0x78;

/// The monitor on Control's sense lines for a screen size: the 13" RGB
/// display (640 x 480), the 17" multiple-scan display (832 x 624, the
/// size the Mac OS picks for it) or the 12" RGB display (512 x 384).
/// `(0, 0)` is the 13". `None` for another size.
pub fn monitor_for(width: u32, height: u32) -> Option<Monitor> {
    match (width, height) {
        (0, 0) | (640, 480) => Some(Monitor::HIRES_13),
        (832, 624) => Some(Monitor::MULTISCAN_17),
        (512, 384) => Some(Monitor::RGB_12),
        _ => None,
    }
}

/// The RAM sizes the desktop offers (MB): every power of two from 16 MB
/// to the board's 1 GB starts System 7.5.3 to the Finder.
pub const RAM_MB: [u32; 7] = [16, 32, 64, 128, 256, 512, 1024];

pub struct TntMachine {
    pub pm: Pm8500,
    /// Frames run.
    pub frames: u64,
    /// The picture as `00RRGGBB` words (see [`crate::machine::xrgb_bytes`])
    /// and its size.
    words: Vec<u32>,
    size: (u32, u32),
    /// The extended PRAM as last seen in NVRAM.
    pram: [u8; 256],
    /// Not connected to anything (the frontend's serial code asks for it).
    pub scc: Scc,
}

impl TntMachine {
    /// The machine with `ram_mb` of RAM, `vram_mb` (2 or 4) of VRAM, the
    /// monitor and the 4 MB boot ROM; `None` if the ROM is not 4 MB.
    pub fn new(rom: &[u8], ram_mb: usize, vram_mb: usize, monitor: Monitor) -> Option<Self> {
        let mut pm = Pm8500::with_vram(ram_mb, vram_mb);
        if !pm.load_rom(rom) {
            return None;
        }
        pm.bus.control.set_monitor(monitor);
        let mut m = TntMachine {
            pm,
            frames: 0,
            words: Vec::new(),
            size: (640, 480),
            pram: [0; 256],
            scc: Scc::new(),
        };
        m.read_pram();
        m.refresh();
        Some(m)
    }

    fn read_pram(&mut self) {
        self.pram
            .copy_from_slice(&self.pm.bus.nvram[XPRAM..XPRAM + 256]);
    }

    /// Convert Control's frame; a display that is off is black.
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

    /// A disk on the internal SCSI bus (MESH) at `id`.
    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        self.pm.attach_internal_disk(id, image);
    }

    /// The internal bus's targets (the desktop's SCSI disks and CD-ROM
    /// drive).
    pub fn internal(&mut self) -> &mut Ncr5380 {
        &mut self.pm.bus.internal
    }

    /// Move the disk or drive at `id` from the internal bus to the external
    /// one (the 53C94), keeping its ID.
    pub fn move_to_external(&mut self, id: u8) -> bool {
        let bus = &mut self.pm.bus;
        bus.internal.move_target(id, &mut bus.external)
    }

    /// The bus the CD-ROM drive at `id` is on (internal first).
    fn cd_bus(&mut self, id: u8) -> Option<&mut Ncr5380> {
        let bus = &mut self.pm.bus;
        if bus.internal.is_cdrom(id) {
            Some(&mut bus.internal)
        } else if bus.external.is_cdrom(id) {
            Some(&mut bus.external)
        } else {
            None
        }
    }

    /// Put a disc in the empty CD-ROM drive at `id` (on either bus) while
    /// the machine runs: the Mac OS's CD-ROM driver sees it at its next
    /// look.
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

    /// The start-up disk by SCSI ID, in the extended PRAM's record, as the
    /// Startup Disk control panel sets it.
    pub fn set_startup_scsi_id(&mut self, id: u8) {
        let at = XPRAM + STARTUP_RECORD;
        self.pm.bus.nvram[at..at + 4]
            .copy_from_slice(&mac_devices::rtc::startup_record_for_scsi(id));
        self.read_pram();
    }

    /// The whole NVRAM (Open Firmware's variables and the extended PRAM),
    /// to keep between sessions.
    pub fn nvram_image(&self) -> Vec<u8> {
        self.pm.bus.nvram.clone()
    }

    /// Put back an NVRAM image [`TntMachine::nvram_image`] made; false
    /// (nothing changed) for one of another size.
    pub fn load_nvram_image(&mut self, image: &[u8]) -> bool {
        if image.len() != self.pm.bus.nvram.len() {
            return false;
        }
        self.pm.bus.nvram.copy_from_slice(image);
        self.read_pram();
        true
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

    /// The extended PRAM (NVRAM `0x1300`-`0x13FF`).
    pub fn pram(&self) -> &[u8; 256] {
        &self.pram
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.pram = *pram;
        self.pm.bus.nvram[XPRAM..XPRAM + 256].copy_from_slice(pram);
    }

    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.pm.bus.cuda.seconds = (unix_secs + MAC_EPOCH_OFFSET) as u32;
    }

    /// The whole machine (RAM, VRAM, NVRAM and the disks; not the ROM).
    pub fn save_state(&mut self) -> Vec<u8> {
        self.pm.save_state()
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        self.pm.load_state(data)?;
        self.read_pram();
        self.refresh();
        Ok(())
    }
}

impl Machine for TntMachine {
    fn step_frame(&mut self) {
        self.pm.step_frame();
        self.frames += 1;
        if self.pm.bus.nvram[XPRAM..XPRAM + 256] != self.pram[..] {
            self.read_pram();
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

    /// What AWACS played since the last call: interleaved left and right
    /// (silence while the Mac plays nothing).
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
    fn blank(monitor: Monitor) -> TntMachine {
        TntMachine::new(&vec![0; ppc_tnt::ROM_SIZE], 16, 2, monitor).expect("a 4 MB ROM")
    }

    #[test]
    fn only_a_4_mb_rom_makes_a_machine() {
        assert!(TntMachine::new(&vec![0; 0x10_0000], 16, 2, Monitor::HIRES_13).is_none());
        assert!(TntMachine::new(&vec![0; ppc_tnt::ROM_SIZE], 16, 2, Monitor::HIRES_13).is_some());
    }

    #[test]
    fn the_monitors_are_the_three_sizes() {
        assert_eq!(monitor_for(0, 0), Some(Monitor::HIRES_13));
        assert_eq!(monitor_for(640, 480), Some(Monitor::HIRES_13));
        assert_eq!(monitor_for(832, 624), Some(Monitor::MULTISCAN_17));
        assert_eq!(monitor_for(512, 384), Some(Monitor::RGB_12));
        assert_eq!(monitor_for(800, 600), None);
    }

    /// Before the ROM turns Control on the picture is black at 640x480,
    /// and a frame gives a sixtieth of a second of 44,100 Hz stereo sound.
    #[test]
    fn a_frame_gives_a_black_picture_and_its_sound() {
        let mut m = blank(Monitor::HIRES_13);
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

    /// The desktop's PRAM is the extended PRAM in NVRAM, both ways, and the
    /// start-up disk goes in its record.
    #[test]
    fn the_pram_is_the_nvram_window() {
        let mut m = blank(Monitor::HIRES_13);
        let mut p = [0u8; 256];
        p[0x10] = 0xA8;
        m.set_pram(&p);
        assert_eq!(m.pm.bus.nvram[XPRAM + 0x10], 0xA8);
        m.set_startup_scsi_id(2);
        let rec = mac_devices::rtc::startup_record_for_scsi(2);
        assert_eq!(m.pram()[STARTUP_RECORD..STARTUP_RECORD + 4], rec);
        assert_eq!(m.pram()[0x10], 0xA8);
        // A change the Mac makes is seen at the next frame.
        m.pm.bus.nvram[XPRAM + 0x11] = 0x55;
        m.step_frame();
        assert_eq!(m.pram()[0x11], 0x55);
        // The NVRAM image round-trips; one of another size is refused.
        let image = m.nvram_image();
        let mut other = blank(Monitor::HIRES_13);
        assert!(!other.load_nvram_image(&image[1..]));
        assert!(other.load_nvram_image(&image));
        assert_eq!(other.pram(), m.pram());
    }

    #[test]
    fn a_disk_moves_to_the_external_bus_and_the_clock_is_set() {
        let mut m = blank(Monitor::HIRES_13);
        m.attach_scsi_disk(4, vec![0; 512 * 64]);
        assert!(m.internal().has_target(4));
        assert!(m.move_to_external(4));
        assert!(!m.internal().has_target(4));
        assert!(m.pm.bus.external.has_target(4));
        assert!(!m.move_to_external(5), "nothing at 5");
        m.set_clock_unix(0);
        assert_eq!(m.pm.bus.cuda.seconds, MAC_EPOCH_OFFSET as u32);
    }

    /// F5 and F9: a state loads into the machine that saved it, and one
    /// from another machine or ROM is refused without changing anything.
    #[test]
    fn a_state_round_trips_and_a_foreign_one_is_refused() {
        let mut m = blank(Monitor::HIRES_13);
        m.attach_scsi_disk(0, vec![0x5A; 512 * 64]);
        for _ in 0..3 {
            m.step_frame();
        }
        let state = m.save_state();
        assert!(state.starts_with(b"PM8500D"));
        m.load_state(&state).expect("its own state loads");
        assert!(m.save_state() == state);
        assert!(m.load_state(b"G3BEIGEB........").is_err());
        let mut rom = vec![0; ppc_tnt::ROM_SIZE];
        rom[0] = 1;
        let mut other = TntMachine::new(&rom, 16, 2, Monitor::HIRES_13).unwrap();
        let e = other.load_state(&state).unwrap_err();
        assert!(e.contains("different ROM"), "{e}");
        assert!(m.save_state() == state, "a refused state changes nothing");
    }

    #[test]
    fn a_reset_keeps_the_disks_and_counts() {
        let mut m = blank(Monitor::MULTISCAN_17);
        m.attach_scsi_disk(0, vec![0; 512 * 64]);
        m.step_frame();
        m.reset();
        assert_eq!(m.pm.resets, 1);
        assert!(m.internal().has_target(0));
        assert_eq!(m.pm.bus.control.monitor, Monitor::MULTISCAN_17);
    }
}
