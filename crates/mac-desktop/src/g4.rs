//! The Power Macintosh G4 (AGP Graphics, "Sawtooth", `ppc-g4`) behind the
//! calls the desktop makes of every machine, and behind `mac_core::Machine`.
//!
//! The picture is the Rage 128's frame (800x600 in 256 colours as Open
//! Firmware and the Mac OS set it up) converted to `00RRGGBB` once per
//! emulated frame. Keys and the mouse go to the USB keyboard and mouse
//! (the desktop's ADB key codes are mapped to HID usages). Sound is the
//! Screamer's output stream (44,100 Hz stereo; the Mac OS's use of it on
//! this machine has not been checked). There is no floppy drive, SCSI bus
//! or serial bridge: those calls answer with nothing, through a SCSI chip
//! and an SCC that are not connected. Save states are not supported.

use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_devices::pci::{ChangeLog, PictureChange};
use mac_devices::{Ncr5380, Scc};
use ppc_g4::presets::G4Preset;
use ppc_g4::Sawtooth;

/// Millions of instructions per guest second the desktop starts the G4 at
/// (the interpreter's comfortable rate on the development host, as for the
/// G3; the real 7400 manages several times that). The desktop then raises
/// it while the host has time to spare (`Pace` in `main.rs`).
pub const DESKTOP_MIPS: u32 = 100;

/// Seconds between 1904 (the Mac epoch) and 1970 (the Unix one).
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;

pub struct G4Machine {
    pub g4: Sawtooth,
    pub preset: G4Preset,
    /// Frames run.
    pub frames: u64,
    /// The picture as `0x00RRGGBB` words, shown as bytes in place (see
    /// [`crate::machine::xrgb_bytes`]).
    xrgb: Vec<u32>,
    size: (u32, u32),
    /// What `xrgb` holds of a PCI display card's picture (the card's token:
    /// see `PciSlots::nth_screen_update`); `u64::MAX` when it holds another
    /// picture.
    card_seen: u64,
    /// What changed in `xrgb` since the presenter took it.
    changes: ChangeLog,
    pram: [u8; 256],
    pub scsi: Ncr5380,
    pub scc: Scc,
}

/// The Mac OS 9 menu bar is on a picture of `00RRGGBB` words: a light
/// row near the top and the black line under the bar.
pub(crate) fn menu_bar_shown(size: (u32, u32), xrgb: &[u32]) -> bool {
    let (w, h) = (size.0 as usize, size.1);
    if h < 20 || xrgb.len() < w * 20 {
        return false;
    }
    let rgb = |p: u32| p.to_be_bytes();
    let light = xrgb[w * 2..w * 3]
        .iter()
        .filter(|&&p| rgb(p)[1..].iter().all(|&c| c > 0xC0))
        .count();
    if light < w / 2 {
        return false;
    }
    let dark = xrgb[w * 19..w * 20]
        .iter()
        .filter(|&&p| rgb(p)[1..].iter().all(|&c| c < 0x30))
        .count();
    dark > w * 95 / 100
}

impl G4Machine {
    /// A machine wired as `preset` with the 1 MB boot ROM; `None` if the
    /// ROM is not 1 MB.
    pub fn new(rom: &[u8], preset: &G4Preset) -> Option<G4Machine> {
        let mut g4 = preset.build();
        if !g4.load_rom(rom) {
            return None;
        }
        g4.set_mips(DESKTOP_MIPS);
        let mut m = G4Machine {
            g4,
            preset: *preset,
            frames: 0,
            xrgb: Vec::new(),
            size: (0, 0),
            card_seen: u64::MAX,
            changes: ChangeLog::new(),
            pram: [0; 256],
            scsi: Ncr5380::default(),
            scc: Scc::new(),
        };
        m.refresh();
        Some(m)
    }

    /// Hard disk `n` (0 = master, 1 = slave on `ata-4`); false when the
    /// preset has no place for it.
    pub fn attach_disk(&mut self, n: usize, image: Vec<u8>) -> bool {
        self.preset.attach_hd(&mut self.g4, n, image)
    }

    /// A hard disk as a sparse image file, used in place.
    pub fn attach_sparse_disk(&mut self, n: usize, image: mac_core::sparse::SparseImage) -> bool {
        match self.preset.hd_slot(n) {
            Some((cell, unit)) => {
                self.g4.attach_sparse_disk(cell, unit, image);
                true
            }
            None => false,
        }
    }

    /// The CD-ROM drive with a disc or empty; false without a drive.
    pub fn attach_cdrom(&mut self, image: Option<Vec<u8>>) -> bool {
        self.preset.attach_cd(&mut self.g4, image)
    }

    /// Change the disc in the running drive (refused while the Mac OS has
    /// the tray locked).
    /// A disc is in the ATAPI CD-ROM drive.
    pub fn has_disc(&self) -> bool {
        self.preset.cd_slot().is_some_and(|(cell, unit)| {
            self.g4.bus.keylargo.ata[cell].ata.drives[unit]
                .as_ref()
                .is_some_and(|d| d.image.is_some())
        })
    }

    pub fn change_cd(&mut self, image: Option<Vec<u8>>) -> bool {
        let Some((cell, unit)) = self.preset.cd_slot() else {
            return false;
        };
        self.g4.bus.keylargo.ata[cell].ata.drives[unit]
            .as_mut()
            .is_some_and(|d| d.change_disc(image))
    }

    /// The ATAPI CD-ROM drive's audio player (the audio tracks of the disc
    /// in it).
    pub fn cd_player(&mut self) -> Option<&mut mac_devices::cd_audio::CdPlayer> {
        let (cell, unit) = self.preset.cd_slot()?;
        self.g4.bus.keylargo.ata[cell].ata.drives[unit]
            .as_mut()
            .map(|d| &mut d.audio)
    }

    /// Hard disk `n` as the machine holds it now (raw images only).
    pub fn disk_data(&self, n: usize) -> Option<&[u8]> {
        let (cell, unit) = self.preset.hd_slot(n)?;
        self.g4.bus.keylargo.ata[cell]
            .drive(unit)
            .and_then(|d| d.image.as_deref())
    }

    pub fn nvram_image(&self) -> Vec<u8> {
        self.g4.nvram_image()
    }

    pub fn load_nvram_image(&mut self, image: &[u8]) -> bool {
        self.g4.load_nvram_image(image)
    }

    /// Convert the Rage 128's frame into the kept buffer (no allocation once
    /// it has its size), or without one the PCI display card's (only what
    /// changed in it, when the card keeps track); black at the preset's
    /// size while the CRTC is off.
    fn refresh(&mut self) {
        // A 3dfx card that has the monitor (a Voodoo2 through the
        // pass-through cable, a Voodoo4 or Voodoo5 showing full-screen
        // 3D); the Rage 128's picture otherwise. The picture it replaces
        // is not converted while it does.
        if let Some(size) = self.g4.bus.bridges[1].slots.passthrough(&mut self.xrgb) {
            self.size = size;
            self.card_seen = u64::MAX;
            self.changes.all();
            return;
        }
        // Without the AGP Rage 128 a PCI display card is the screen.
        let size = match self.g4.bus.rage.as_mut() {
            Some(r) => {
                // Made on the host GPU while it holds part of the shown
                // frame; otherwise here, after what it drew comes down.
                self.changes.all();
                r.present_xrgb(&mut self.xrgb)
            }
            None => {
                let shown = self.g4.bus.bridges[1]
                    .slots
                    .nth_screen_update(0, &mut self.xrgb, &mut self.card_seen)
                    .flatten();
                match shown {
                    Some((size, change)) => {
                        if size != self.size {
                            self.changes.all();
                        }
                        self.changes.note(change);
                        Some(size)
                    }
                    None => None,
                }
            }
        };
        self.size = size.unwrap_or_else(|| {
            let (w, h, _) = ppc_g4::presets::SCREEN;
            self.xrgb.clear();
            self.xrgb.resize((w * h) as usize, 0);
            self.card_seen = u64::MAX;
            self.changes.all();
            (w, h)
        });
    }

    /// What changed in the picture ([`Machine::framebuffer`]) since the
    /// one `seen` stands for (a reader's token, `u64::MAX` at first), in
    /// rows.
    pub fn picture_change(&mut self, seen: &mut u64) -> PictureChange {
        self.changes.take(seen)
    }

    pub fn screen_size(&self) -> (u32, u32) {
        self.size
    }

    /// A PCI display card is the main screen (there is no AGP Rage 128),
    /// so it has no second window (a second display card has).
    pub fn card_is_main_screen(&self) -> bool {
        self.g4.bus.rage.is_none()
    }

    pub fn mouse_rearm(&mut self) {}

    pub fn fault(&self) -> Option<&'static str> {
        None
    }

    /// Special > Shut Down (the PMU's power-off command).
    pub fn powered_off(&self) -> bool {
        self.g4.bus.keylargo.pmu.shutdown
    }

    /// The menu bar is drawn (light, with its dark bottom rule at row 19):
    /// the desktop is up.
    pub fn finder_running(&mut self) -> bool {
        menu_bar_shown(self.size, &self.xrgb)
    }

    pub fn boot_pacing_done(&self) -> bool {
        true
    }

    pub fn pram(&self) -> &[u8; 256] {
        &self.pram
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.pram = *pram;
        self.g4.bus.keylargo.pmu.pram = *pram;
    }

    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.g4.bus.keylargo.pmu.clock = (unix_secs + MAC_EPOCH_OFFSET) as u32;
    }

    /// The whole machine (RAM, the cards' memory and the hard disk
    /// images included; CD images, sparse disk files and the ROM are
    /// not).
    pub fn save_state(&mut self) -> Vec<u8> {
        self.g4.sync_rasterisers();
        self.g4.save_state()
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let mips = self.g4.bus.mips;
        // (The monitor plugged in stays: `Sawtooth::load_state` keeps it.)
        self.g4.load_state(data)?;
        self.g4.set_mips(mips);
        self.pram = self.g4.bus.keylargo.pmu.pram;
        self.card_seen = u64::MAX;
        self.refresh();
        Ok(())
    }

    pub fn attach_scsi_disk(&mut self, _id: u8, _image: Vec<u8>) {}

    // The G4 has no floppy drive.
    pub fn mount_floppy(&mut self, _image: Vec<u8>) -> bool {
        false
    }

    pub fn floppy_data(&self, _slot: u8) -> Option<&[u8]> {
        None
    }

    pub fn eject_floppy(&mut self, _slot: u8) -> u16 {
        0
    }

    pub fn take_ejected(&mut self, _slot: u8) -> Option<Vec<u8>> {
        None
    }

    pub fn swap_floppy(&mut self, _slot: u8, _image: Vec<u8>) -> bool {
        false
    }
}

impl Machine for G4Machine {
    fn step_frame(&mut self) {
        self.g4.step_frame();
        self.frames += 1;
        if self.g4.bus.keylargo.pmu.pram != self.pram {
            self.pram = self.g4.bus.keylargo.pmu.pram;
        }
        self.refresh();
    }

    fn framebuffer(&self) -> FrameBuffer<'_> {
        FrameBuffer {
            width: self.size.0,
            height: self.size.1,
            stride: self.size.0 * 4,
            format: PixelFormat::Xrgb8888,
            data: crate::machine::xrgb_bytes(&self.xrgb),
        }
    }

    fn drain_audio(&mut self, out: &mut Vec<i16>) {
        self.g4.bus.keylargo.screamer.drain(out);
    }

    fn audio_sample_rate(&self) -> u32 {
        ppc_g3::screamer::HOST_RATE
    }

    fn audio_channels(&self) -> u8 {
        2
    }

    fn key_event(&mut self, adb_code: u8, down: bool) {
        self.g4.key_event(adb_code, down);
    }

    fn mouse_move(&mut self, dx: i16, dy: i16) {
        self.g4.mouse_move(i32::from(dx), i32::from(dy));
    }

    fn mouse_button(&mut self, down: bool) {
        self.g4.mouse_button(down);
    }

    fn insert_floppy(&mut self, _drive: usize, _image: Vec<u8>) {}

    fn reset(&mut self) {
        self.g4.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppc_g4::presets::preset;

    #[test]
    fn a_blank_g4_shows_black_at_800x600_and_takes_input_on_usb() {
        let p = preset("g4-sawtooth-450").unwrap();
        assert!(G4Machine::new(&[0; 1024], p).is_none(), "a 1 MB ROM");
        let mut m = G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], p).unwrap();
        m.g4.bus.mips = 1;
        m.step_frame();
        let fb = m.framebuffer();
        assert_eq!((fb.width, fb.height, fb.stride), (800, 600, 3200));
        assert_eq!(fb.format, PixelFormat::Xrgb8888);
        assert!(!m.finder_running());
        // Command (ADB 0x37) is the USB keyboard's left GUI key.
        m.key_event(0x37, true);
        let k = m.g4.usb_keyboard().unwrap();
        assert_eq!(k.reports.back().unwrap()[0], 0x08);
        m.mouse_move(5, -3);
        m.mouse_button(true);
        assert_eq!(m.g4.usb_mouse().unwrap().buttons(), 1);
        // The clock and PRAM reach the PMU.
        m.set_clock_unix(0);
        assert_eq!(u64::from(m.g4.bus.keylargo.pmu.clock), MAC_EPOCH_OFFSET);
        let mut pram = [0u8; 256];
        pram[3] = 9;
        m.set_pram(&pram);
        assert_eq!(m.g4.bus.keylargo.pmu.pram[3], 9);
        assert!(m.load_state(&[]).is_err());
        // Its own state loads (the PRAM and the speed with it) and is
        // the same saved again; another machine's is refused by name.
        let mips = m.g4.set_mips(50);
        let state = m.save_state();
        m.step_frame();
        pram[3] = 1;
        m.set_pram(&pram);
        m.load_state(&state).expect("its own state loads");
        assert_eq!((m.g4.bus.keylargo.pmu.pram[3], m.pram[3]), (9, 9));
        assert_eq!(m.g4.bus.mips, mips);
        assert!(m.save_state() == state);
        let e = m.load_state(b"G3BEIGEB........").unwrap_err();
        assert!(e.contains("Power Macintosh G3"), "{e}");
        // A state of the format before this one: what the app shows after
        // "Cannot load the state:" names both formats.
        let mut legacy = state.clone();
        legacy[7] = b'4';
        let e = m.load_state(&legacy).unwrap_err();
        assert!(
            e.contains("another version of the emulator")
                && e.contains("state format 4")
                && e.contains("reads format 5"),
            "{e}"
        );
        assert!(m.save_state() == state, "a refused state changes nothing");
        // A minute of stereo sound at 44.1 kHz: a frame's worth per frame.
        let mut pcm = Vec::new();
        m.drain_audio(&mut pcm);
        assert_eq!((m.audio_sample_rate(), m.audio_channels()), (44_100, 2));
    }

    #[test]
    fn the_picture_is_xrgb_bytes_and_the_menu_bar_is_seen() {
        use ppc_g4::rage128::reg;
        let p = preset("g4-sawtooth-500-max").unwrap();
        let mut m = G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], p).unwrap();
        let r = m.g4.bus.rage.as_mut().unwrap();
        // 800x600 at 32 bits.
        r.write(reg::CRTC_H_TOTAL_DISP, 99 << 16, 0xFFFF_FFFF);
        r.write(reg::CRTC_V_TOTAL_DISP, 599 << 16, 0xFFFF_FFFF);
        r.write(reg::CRTC_PITCH, 100, 0xFFFF_FFFF);
        r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8, 0xFFFF_FFFF);

        // Rows 0-18 light grey with a black rule at row 19 (the menu bar),
        // and one pixel of colour, little-endian B, G, R, x in video RAM.
        for y in 0..20 {
            let c: u32 = if y == 19 { 0 } else { 0xDDDDDD };
            for x in 0..800 {
                let a = (y * 800 + x) * 4;
                r.vram[a..a + 4].copy_from_slice(&c.to_le_bytes());
            }
        }
        r.vram[(30 * 800 + 5) * 4..][..4].copy_from_slice(&0x12_3456u32.to_le_bytes());
        m.refresh();
        let fb = m.framebuffer();
        assert_eq!(
            (fb.width, fb.height, fb.data.len()),
            (800, 600, 800 * 600 * 4)
        );
        let a = ((30 * 800 + 5) * 4) as usize;
        assert_eq!(fb.data[a..a + 4], [0x56, 0x34, 0x12, 0]);
        assert!(m.finder_running());
        // The CRTC off: black at the preset's size, the same buffer reused.
        m.g4.bus
            .rage
            .as_mut()
            .unwrap()
            .write(reg::CRTC_GEN_CNTL, 0, 0xFFFF_FFFF);
        m.refresh();
        assert!(m.framebuffer().data.iter().all(|&b| b == 0));
        assert!(!m.finder_running());
    }

    /// The Desktop (CRT) scale's CRT size is the monitor on the Rage 128:
    /// its EDID, kept through a save state; Fit is the default monitor.
    #[test]
    fn the_crt_size_is_the_monitor_the_rage_128_reads() {
        use mac_devices::ddc::{edid, edid_for};
        let mut p = crate::config::Profile {
            scale: "desktop".into(),
            crt: "1280x1024".into(),
            ..Default::default()
        };
        assert_eq!(p.monitor(), Some((1280, 1024)));
        let m = G4Machine::new(
            &vec![0; ppc_g4::ROM_SIZE],
            preset("g4-sawtooth-450").unwrap(),
        )
        .unwrap();
        let mut mac = crate::machine::Mac::G4(Box::new(m));
        let image = |mac: &crate::machine::Mac| {
            let crate::machine::Mac::G4(m) = mac else {
                unreachable!()
            };
            m.g4.bus.rage.as_ref().unwrap().ddc.image.clone()
        };
        assert_eq!(image(&mac), edid());
        mac.set_monitor(p.monitor());
        assert_eq!(image(&mac), edid_for(1280, 1024));
        let crate::machine::Mac::G4(m) = &mut mac else {
            unreachable!()
        };
        let state = m.save_state();
        m.load_state(&state).unwrap();
        assert_eq!(image(&mac), edid_for(1280, 1024), "after a state");
        p.scale = "fit".into();
        assert_eq!(p.monitor(), None, "only with Desktop (CRT)");
        mac.set_monitor(p.monitor());
        assert_eq!(image(&mac), edid());
    }

    /// A profile with `[slots] gpu = "radeon7500"`: the Radeon in the AGP
    /// slot, its 32-bit picture in the main window, and back as the
    /// Radeon from a state.
    #[test]
    fn a_profile_with_the_radeon_shows_its_picture() {
        use ppc_g4::rage128::{radeon, reg};
        let profile: crate::config::Profile = toml::from_str(
            "model = \"g4sawtooth\"
ram_kb = 131072
[slots]
gpu = \"radeon7500\"
",
        )
        .unwrap();
        let p = profile.g4_config();
        let mut m = G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], &p).unwrap();
        assert_eq!(m.g4.bus.rage_device, Some(radeon::DEVICE));
        assert!(!m.card_is_main_screen());
        let r = m.g4.bus.rage.as_mut().unwrap();
        assert!(r.is_radeon());
        let fb_base = (r.reg(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
        r.write(reg::CRTC_H_TOTAL_DISP, 127 << 16, !0);
        r.write(reg::CRTC_V_TOTAL_DISP, 767 << 16, !0);
        r.write(reg::CRTC_PITCH, 128, !0);
        r.write(radeon::DISPLAY_BASE_ADDR, fb_base + 0x10_0000, !0);
        r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8, !0);
        r.vram[0x10_0000 + (5 * 1024 + 2) * 4..][..4].copy_from_slice(&0xAB_CDEFu32.to_le_bytes());
        m.refresh();
        let fb = m.framebuffer();
        assert_eq!((fb.width, fb.height), (1024, 768));
        let a = (5 * 1024 + 2) * 4;
        assert_eq!(fb.data[a..a + 4], [0xEF, 0xCD, 0xAB, 0]);
        let state = m.save_state();
        let mut other = G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], &profile.g4_config()).unwrap();
        other.load_state(&state).unwrap();
        assert!(other.g4.bus.rage.as_ref().unwrap().is_radeon());
        other.refresh();
        assert_eq!(other.framebuffer().data[a..a + 4], [0xEF, 0xCD, 0xAB, 0]);
    }

    #[test]
    fn without_agp_video_the_pci_display_card_is_the_picture() {
        use ppc_g4::rage128::reg;
        let mut p = *preset("g4-sawtooth-450").unwrap();
        p.agp_video = false;
        let mut m = G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], &p).unwrap();
        assert!(m.g4.bus.rage.is_none() && m.card_is_main_screen());
        // No display at all yet: black at the preset's size.
        m.refresh();
        assert_eq!(m.screen_size(), (800, 600));
        let card = mac_devices::pci::Card::by_name("rage128-pci").unwrap();
        assert!(m.g4.insert_pci_card_with_rom("4", card, None));
        let Some(mac_devices::pci::Card::Rage128(c)) = m.g4.pci_card("4") else {
            panic!("the card");
        };
        // The card at 640x480 in 32 bits, one pixel of colour.
        let r = &mut c.chip;
        r.write(reg::CRTC_H_TOTAL_DISP, 79 << 16, 0xFFFF_FFFF);
        r.write(reg::CRTC_V_TOTAL_DISP, 479 << 16, 0xFFFF_FFFF);
        r.write(reg::CRTC_PITCH, 80, 0xFFFF_FFFF);
        r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8, 0xFFFF_FFFF);
        r.vram[(10 * 640 + 3) * 4..][..4].copy_from_slice(&0x12_3456u32.to_le_bytes());
        m.refresh();
        let fb = m.framebuffer();
        assert_eq!((fb.width, fb.height), (640, 480));
        let a = (10 * 640 + 3) * 4;
        assert_eq!(fb.data[a..a + 4], [0x56, 0x34, 0x12, 0]);
        // It is the main screen, so the app opens no second window for it.
        let mut mac = crate::machine::Mac::G4(Box::new(m));
        assert_eq!(mac.second_screen(&mut Vec::new()), None);
        // One more display card has the second window.
        let crate::machine::Mac::G4(m) = &mut mac else {
            unreachable!();
        };
        let card = mac_devices::pci::Card::by_name("anubus-gfx").unwrap();
        assert!(m.g4.insert_pci_card("2", card));
        assert!(mac.second_screen(&mut Vec::new()).is_some());
    }

    /// The user's Quake II machine: no AGP Rage 128, the Anubus Virtual
    /// Display at 5120x1440 in slot 2 as the screen, a Voodoo5 in slot 4.
    /// The idle desktop is not converted or sent again; while the Voodoo5
    /// shows full-screen 3D its 640x480 picture is the main window's,
    /// placed by the window's scale, and the 5120x1440 one is left alone.
    #[test]
    fn an_idle_anubus_screen_costs_nothing_and_a_voodoo_in_3d_takes_the_window() {
        use crate::menu::Scale;
        use crate::viewport;
        use mac_devices::pci::{Card, PciCard};
        use mac_devices::vsa100::io;
        let mut p = *preset("g4-sawtooth-450").unwrap();
        p.agp_video = false;
        let mut m = G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], &p).unwrap();
        m.g4.bus.mips = 1;
        assert!(m
            .g4
            .insert_pci_card("2", Card::by_name("anubus-gfx").unwrap()));
        assert!(m.g4.insert_pci_card("4", Card::by_name("voodoo5").unwrap()));
        fn anubus(m: &mut G4Machine) -> &mut mac_devices::anubus_gfx::AnubusGfx {
            match m.g4.pci_card("2") {
                Some(Card::Anubus(a)) => a,
                _ => panic!("the card"),
            }
        }
        fn voodoo(m: &mut G4Machine) -> &mut mac_devices::vsa100::Vsa100 {
            match m.g4.pci_card("4") {
                Some(Card::Vsa(v)) => v,
                _ => panic!("the card"),
            }
        }
        let a = anubus(&mut m);
        assert!(a.set_mode(mac_devices::anubus_gfx::Mode {
            width: 5120,
            height: 1440,
            format: mac_devices::anubus_gfx::PixelFormat::Xrgb8888,
        }));
        a.set_enabled(true);
        let mut seen = u64::MAX;
        m.refresh();
        assert_eq!(m.screen_size(), (5120, 1440));
        assert_eq!(m.picture_change(&mut seen), PictureChange::All);
        // Idle frames: the picture is not converted again (a sentinel in
        // it stays) and the presenter is told nothing changed.
        m.xrgb[77] = 0xDEAD;
        for _ in 0..3 {
            m.refresh();
        }
        assert_eq!(m.xrgb[77], 0xDEAD);
        assert_eq!(m.picture_change(&mut seen), PictureChange::Same);
        // The guest draws in rows 10 and 11 over two frames the presenter
        // did not draw between: both are its to send.
        let stride = 5120 * 4;
        let px = u32::from_le_bytes([0, 0x12, 0x34, 0x56]);
        anubus(&mut m).write(0, stride * 10, px, u32::MAX, &mut []);
        m.refresh();
        anubus(&mut m).write(0, stride * 11 + 4, px, u32::MAX, &mut []);
        m.refresh();
        assert_eq!(m.picture_change(&mut seen), PictureChange::Rows(10, 12));
        assert_eq!(
            (m.xrgb[5120 * 10], m.xrgb[5120 * 11 + 1]),
            (0x12_3456, 0x12_3456)
        );
        assert_eq!(m.xrgb[77], 0xDEAD, "the rest was not converted");
        // The Voodoo5's desktop on (the Mac OS's second screen): it has a
        // window of its own, and the main one is still the Anubus card's.
        let v = voodoo(&mut m);
        v.write(0, io::VID_SCREEN_SIZE, 480 << 12 | 640, !0, &mut []);
        v.write(0, io::VID_PROC_CFG, 1 | 1 << 7, !0, &mut []);
        m.refresh();
        assert_eq!(m.screen_size(), (5120, 1440));
        // Quake II starts: Glide shows its frames through the overlay. A
        // white pixel (15 bits) at the top left of the card's memory.
        let v = voodoo(&mut m);
        v.write(0, io::VID_PROC_CFG, 1 | 1 << 8, !0, &mut []);
        v.write(1, 0, 0x7FFF, 0xFFFF, &mut []);
        m.refresh();
        assert_eq!(m.screen_size(), (640, 480));
        assert_eq!((m.xrgb.len(), m.xrgb[0]), (640 * 480, 0xFF_FFFF));
        assert_eq!(m.picture_change(&mut seen), PictureChange::All);
        // In the 5120x1440 window Integer keeps 3x, centred (not at the
        // corner); Stretch and Desktop (CRT) fill it.
        let (w, h) = m.screen_size();
        let r = viewport::picture(Scale::Desktop, 5120, 1440, 0, w, h);
        assert_eq!((r.x, r.y, r.w, r.h), (0, 0, 5120, 1440));
        let r = viewport::picture(Scale::Integer, 5120, 1440, 0, w, h);
        assert_eq!((r.x, r.y, r.w, r.h), (1600, 0, 1920, 1440));
        let r = viewport::picture(Scale::Stretch, 5120, 1440, 0, w, h);
        assert_eq!((r.x, r.y, r.w, r.h), (0, 0, 5120, 1440));
        // The pointer over the picture's middle is the game's middle.
        let r = viewport::picture(Scale::Fit, 5120, 1440, 0, w, h);
        assert_eq!(
            viewport::to_guest(r, (w, h), (2560.0, 720.0)),
            Some((320, 240))
        );
        assert_eq!(viewport::to_guest(r, (w, h), (100.0, 100.0)), None);
        // The game quits: the desktop is back, converted whole (the
        // buffer held the game's picture).
        voodoo(&mut m).write(0, io::VID_PROC_CFG, 1 | 1 << 7, !0, &mut []);
        m.refresh();
        assert_eq!(m.screen_size(), (5120, 1440));
        assert_eq!(m.picture_change(&mut seen), PictureChange::All);
        assert_eq!(m.xrgb[5120 * 10], 0x12_3456);
        assert_ne!(m.xrgb[77], 0xDEAD);
        // Each card's second-window question: the Voodoo5 has one.
        let mut mac = crate::machine::Mac::G4(Box::new(m));
        assert!(mac.has_second_screen());
        let (mut out, mut s) = (Vec::new(), u64::MAX);
        assert_eq!(
            mac.second_screen_update(&mut out, &mut s),
            Some(Some(((640, 480), PictureChange::All)))
        );
    }

    #[test]
    fn disks_go_where_the_preset_wires_them() {
        let rom = vec![0; ppc_g4::ROM_SIZE];
        let mut max = G4Machine::new(&rom, preset("g4-sawtooth-500-max").unwrap()).unwrap();
        assert!(max.attach_disk(0, vec![1; 512 * 16]));
        assert!(max.attach_disk(1, vec![2; 512 * 16]));
        assert_eq!(max.disk_data(1).unwrap()[0], 2);
        assert!(max.attach_cdrom(None));
        assert!(max.change_cd(Some(vec![0; 2048])));
        let mut min = G4Machine::new(&rom, preset("g4-sawtooth-350-min").unwrap()).unwrap();
        assert!(!min.attach_disk(0, vec![0; 512]), "CD only");
        assert!(min.attach_cdrom(None));
    }
}
