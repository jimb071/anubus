//! The machine the desktop runs: a compact Mac (SE, Classic), the
//! Macintosh IIci, the Quadra 700, the Power Macintosh 7100, 8100 and 8500, the Beige
//! Power Macintosh G3 or the Power Macintosh G4 (Sawtooth). One enum with the handful of calls the frontend makes, so
//! the window, input, audio and disk code do not care which it is.

use crate::g3::G3Machine;
use crate::g4::G4Machine;
use crate::pdm::PdmMachine;
use crate::pm8500::TntMachine;
use mac_classic::mac2::MacIIci;
use mac_classic::q630::Quadra630;
use mac_classic::quadra700::Quadra700;
use mac_classic::Guest68k;
use mac_classic::Mac68k;
use mac_core::{FrameBuffer, Machine};
use mac_devices::pci::{PictureChange, SlotInfo};
use mac_devices::voodoo2::raster::RasterBackend;
use mac_devices::{Ncr5380, Scc};

/// `0x00RRGGBB` words as the bytes of `PixelFormat::Xrgb8888` (B, G, R, 0
/// in memory), viewed in place: the Power Macs' frames are converted
/// straight into words each frame and need no second copy.
pub fn xrgb_bytes(words: &[u32]) -> &[u8] {
    bytemuck::cast_slice(words)
}

// `xrgb_bytes` relies on the words' little-endian layout (every host the
// desktop builds for).
const _: () = assert!(cfg!(target_endian = "little"));

pub enum Mac {
    Compact(Box<Mac68k>),
    Iici(Box<MacIIci>),
    Quadra(Box<Quadra700>),
    Lc580(Box<Quadra630>),
    Tnt(Box<TntMachine>),
    Pdm(Box<PdmMachine>),
    G3(Box<G3Machine>),
    G4(Box<G4Machine>),
}

/// The low-memory global `Time` (seconds since 1904, local).
const LOW_TIME: usize = 0x20C;

/// Forward a call to whichever machine this is.
macro_rules! each {
    ($self:expr, $m:ident => $e:expr) => {
        match $self {
            Mac::Compact($m) => $e,
            Mac::Iici($m) => $e,
            Mac::Quadra($m) => $e,
            Mac::Lc580($m) => $e,
            Mac::Tnt($m) => $e,
            Mac::Pdm($m) => $e,
            Mac::G3($m) => $e,
            Mac::G4($m) => $e,
        }
    };
}

impl Mac {
    /// The second screen, a display card in a Power Mac's PCI slot: `None`
    /// without one; otherwise its picture into `out` (with the width and
    /// height), or `Some(None)` while the card shows nothing. A G4 without
    /// its AGP Rage 128 has none: its card is the main screen.
    #[cfg(test)]
    pub fn second_screen(&self, out: &mut Vec<u32>) -> Option<Option<(u32, u32)>> {
        match self {
            Mac::G3(m) if m.card_is_main_screen() => m.g3.bus.slots.nth_screen(1, out),
            Mac::G3(m) => m.g3.bus.slots.second_screen(out),
            // The first display card is the main window's screen; one
            // more is the second window's.
            Mac::G4(m) if m.card_is_main_screen() => m.g4.bus.bridges[1].slots.nth_screen(1, out),
            Mac::G4(m) => m.g4.bus.bridges[1].slots.second_screen(out),
            _ => {
                let f = self.nubus_second()?.color_frame()?;
                f.to_xrgb(out);
                Some(Some((f.width, f.height)))
            }
        }
    }

    /// A NuBus Mac's slots when their display card is a screen beside the
    /// on-board video (which has the main window): the card's picture is
    /// the second window's.
    fn nubus_second(&self) -> Option<&mac_devices::nubus::NubusSlots> {
        match self {
            Mac::Iici(m) if !m.bus.card_is_main => Some(&m.bus.nubus),
            Mac::Quadra(m) if !m.card_is_main => Some(&m.bus.nubus),
            _ => None,
        }
    }

    /// [`Mac::second_screen`] is `Some`: there is a card for a second
    /// window (asked every pass of the event loop, so nothing is
    /// converted).
    pub fn has_second_screen(&self) -> bool {
        match self {
            Mac::G3(m) => m.g3.bus.slots.screens() > usize::from(m.card_is_main_screen()),
            Mac::G4(m) => {
                m.g4.bus.bridges[1].slots.screens() > usize::from(m.card_is_main_screen())
            }
            _ => self
                .nubus_second()
                .is_some_and(|s| s.video_card().is_some()),
        }
    }

    /// [`Mac::second_screen`] for the window that keeps `out` between
    /// frames: only what changed since the picture `seen` stands for is
    /// converted (see `PciSlots::nth_screen_update`), and what changed is
    /// given with the size.
    pub fn second_screen_update(
        &mut self,
        out: &mut Vec<u32>,
        seen: &mut u64,
    ) -> Option<Option<((u32, u32), PictureChange)>> {
        match self {
            Mac::G3(m) => {
                let n = usize::from(m.card_is_main_screen());
                m.g3.bus.slots.nth_screen_update(n, out, seen)
            }
            Mac::G4(m) => {
                let n = usize::from(m.card_is_main_screen());
                m.g4.bus.bridges[1].slots.nth_screen_update(n, out, seen)
            }
            _ => {
                // The NuBus card's picture is converted whole each time.
                let f = self.nubus_second()?.color_frame()?;
                f.to_xrgb(out);
                *seen = u64::MAX;
                Some(Some(((f.width, f.height), PictureChange::All)))
            }
        }
    }

    /// What changed in the picture ([`Machine::framebuffer`]) since the one
    /// `seen` stands for (the presenter's token, `u64::MAX` at first), in
    /// rows. The G3 and the G4 keep track (for a PCI display card as
    /// their screen); the others say everything.
    pub fn picture_change(&mut self, seen: &mut u64) -> PictureChange {
        match self {
            Mac::G3(m) => m.picture_change(seen),
            Mac::G4(m) => m.picture_change(seen),
            _ => {
                *seen = u64::MAX;
                PictureChange::All
            }
        }
    }

    /// The Power Mac's PCI slots, with the slot names its device numbers
    /// have.
    fn pci_slots(&self) -> Option<(&mac_devices::pci::PciSlots, &'static [SlotInfo])> {
        match self {
            Mac::G3(m) => Some((&m.g3.bus.slots, ppc_g3::pci_slots(m.g3.bus.board))),
            Mac::G4(m) => Some((&m.g4.bus.bridges[1].slots, &ppc_g4::PCI_SLOTS)),
            _ => None,
        }
    }

    /// What draws each 3dfx card's 3D engine in the slots (Voodoo2,
    /// Voodoo4, Voodoo5), for the Expansion Slots page.
    pub fn voodoo2_status(&self) -> Vec<crate::panel::RasterStatus> {
        let Some((slots, names)) = self.pci_slots() else {
            return Vec::new();
        };
        slots
            .rasterised()
            .map(|(dev, v)| crate::panel::RasterStatus {
                slot: names
                    .iter()
                    .find(|s| s.dev == dev)
                    .map_or_else(|| format!("{dev:#x}"), |s| s.name.to_string()),
                backend: v.raster_backend(),
                description: v.raster_description(),
                note: v.raster_note.clone(),
            })
            .collect()
    }

    /// Switch every 3dfx card in the slots to `backend` (its buffers, or
    /// a Voodoo4/5's memory, carry over); one that cannot have it draws on
    /// the CPU, saying why.
    pub fn set_voodoo2_raster(&mut self, backend: RasterBackend) {
        let slots = match self {
            Mac::G3(m) => &mut m.g3.bus.slots,
            Mac::G4(m) => &mut m.g4.bus.bridges[1].slots,
            _ => return,
        };
        slots.choose_raster(None, backend, None);
    }

    /// Switch the ATI cards to `backend` for their 3D (the G4's AGP
    /// Radeon 7500 or Rage 128, a Rage 128 in a PCI slot of a G3 or G4;
    /// video RAM carries over): a Radeon at once, a Rage 128 at its next
    /// 3D draw. Without a usable GPU a card stays on the CPU and notes
    /// why. Nothing on other machines or cards.
    pub fn set_radeon_3d(&mut self, backend: mac_devices::radeon_raster::Radeon3dBackend) {
        match self {
            Mac::G3(m) => m.g3.bus.slots.choose_rage128_3d(backend),
            Mac::G4(m) => m.g4.choose_radeon_3d(backend),
            _ => {}
        }
    }

    /// The 3D backend of the G4's AGP card, else of the first Rage 128 in
    /// a PCI slot and, when the GPU was asked for and is not used, why:
    /// `None` without such a card.
    pub fn radeon_3d(
        &self,
    ) -> Option<(mac_devices::radeon_raster::Radeon3dBackend, Option<String>)> {
        match self {
            Mac::G3(m) => m.g3.bus.slots.rage128_3d(),
            Mac::G4(m) => {
                m.g4.bus
                    .rage
                    .as_ref()
                    .map(|r| (r.wanted_3d(), r.gpu3d_note.clone()))
                    .or_else(|| m.g4.bus.bridges[1].slots.rage128_3d())
            }
            _ => None,
        }
    }

    pub fn step_frame(&mut self) {
        each!(self, m => m.step_frame())
    }

    pub fn reset(&mut self) {
        each!(self, m => m.reset())
    }

    /// Whether the machine has a floppy drive at all (the status strip
    /// shows no FD items without one): not the Sawtooth G4 or the Blue and
    /// White G3's board, which have none, nor the LC 580, the 8500 and the
    /// PDM, whose floppy controllers are not emulated
    /// (`Profile::has_floppy`, the pages' rule).
    pub fn has_floppy(&self) -> bool {
        match self {
            Mac::G4(_) | Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => false,
            Mac::G3(m) => m.g3.bus.board != ppc_g3::Board::Yosemite,
            _ => true,
        }
    }

    /// LocalTalk frames the SCC has sent.
    pub fn scc_frames_sent(&self) -> [u32; 2] {
        match self {
            Mac::Compact(m) => m.bus.scc.frames_sent,
            Mac::Iici(m) => m.bus.scc.frames_sent,
            Mac::Quadra(m) => m.bus.scc.frames_sent,
            Mac::Lc580(m) => m.bus.scc.frames_sent,
            Mac::Tnt(m) => m.scc.frames_sent,
            Mac::Pdm(m) => m.scc.frames_sent,
            Mac::G3(m) => m.scc.frames_sent,
            Mac::G4(m) => m.scc.frames_sent,
        }
    }

    /// Bytes of Ethernet frames the Mac sent and was given so far, when
    /// its Ethernet is connected to the host's network (the Power Macs'
    /// NAT).
    pub fn ethernet_bytes(&self) -> Option<(u64, u64)> {
        let nat = match self {
            Mac::G3(m) => m.g3.nat.as_ref(),
            Mac::G4(m) => m.g4.nat.as_ref(),
            _ => None,
        }?;
        Some((nat.stats.bytes_in, nat.stats.bytes_out))
    }

    pub fn framebuffer(&self) -> FrameBuffer<'_> {
        each!(self, m => m.framebuffer())
    }

    pub fn color_frame(&self) -> Option<mac_core::colorfb::ColorFrame<'_>> {
        each!(self, m => m.color_frame())
    }

    /// Plug a monitor into the built-in video (the G3's ATI chip, the
    /// G4's AGP Rage 128): one of `size` (`Profile::monitor`) or the
    /// default multiple-scan one. The Mac OS reads it over DDC when its
    /// video driver starts, so a change is seen at the next restart.
    /// Nothing changes when that monitor is already there, or for a G3
    /// whose monitor has no DDC (`[video] no_ddc`), or for the 68k Macs.
    pub fn set_monitor(&mut self, size: Option<(u32, u32)>) {
        let edid = size.map_or_else(mac_devices::ddc::edid, |(w, h)| {
            mac_devices::ddc::edid_for(w, h)
        });
        let ddc = match self {
            Mac::G3(m) => m.g3.bus.ati.as_mut().map(|a| &mut a.ddc),
            Mac::G4(m) => m.g4.bus.rage.as_mut().map(|r| &mut r.ddc),
            _ => None,
        };
        if let Some(ddc) = ddc.filter(|d| !d.image.is_empty() && d.image != edid) {
            *ddc = mac_devices::ddc::Eeprom::new(edid);
        }
    }

    pub fn screen_size(&self) -> (u32, u32) {
        match self {
            Mac::Compact(_) => (mac_classic::SCREEN_W, mac_classic::SCREEN_H),
            Mac::Iici(m) => m.screen_size(),
            Mac::Quadra(m) => m.screen_size(),
            Mac::Lc580(m) => m.screen_size(),
            Mac::Tnt(m) => m.screen_size(),
            Mac::Pdm(m) => m.screen_size(),
            Mac::G3(m) => m.screen_size(),
            Mac::G4(m) => m.screen_size(),
        }
    }

    /// The screen size the guest chose for its video card's next start-up.
    /// The G3's screen mode as the guest programmed the ATI chip: width,
    /// height and depth (8, 16 or 24 as the profile counts it).
    pub fn g3_mode(&self) -> Option<(u32, u32, u8)> {
        let Mac::G3(m) = self else {
            return None;
        };
        let (w, h, bpp, _, _) = m.g3.bus.ati.as_ref()?.mode()?;
        let depth = match bpp {
            0..=8 => 8,
            9..=16 => 16,
            _ => 24,
        };
        Some((w as u32, h as u32, depth))
    }

    pub fn card_selected_size(&self) -> Option<(u32, u32)> {
        match self {
            Mac::Compact(_) => None,
            Mac::Iici(m) => m.card_selected_size(),
            Mac::Quadra(m) => m.card_selected_size(),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => None,
            Mac::G3(_) => None,
            Mac::G4(_) => None,
        }
    }

    pub fn drain_audio(&mut self, out: &mut Vec<i16>) {
        each!(self, m => m.drain_audio(out))
    }

    pub fn audio_sample_rate(&self) -> u32 {
        each!(self, m => m.audio_sample_rate())
    }

    /// 1 for mono, 2 for interleaved stereo (the G3).
    pub fn audio_channels(&self) -> u8 {
        each!(self, m => m.audio_channels())
    }

    /// Give the CD-ROM drive at `id` (a 68k Mac's SCSI drive; on a Power
    /// Mac its one ATAPI drive, whatever `id`) the audio tracks of the disc
    /// in it, or none.
    pub fn set_cd_audio(&mut self, id: u8, disc: Option<mac_core::cdda::AudioDisc>) {
        match self {
            Mac::G3(m) => {
                if let Some(p) = m.cd_player() {
                    p.set_disc(disc);
                }
            }
            Mac::G4(m) => {
                if let Some(p) = m.cd_player() {
                    p.set_disc(disc);
                }
            }
            _ => self.scsi_mut().set_cd_audio(id, disc),
        }
    }

    /// Add what the CD-ROM drives play during `frames` frames of the Mac to
    /// `pcm` (the Mac's own sound for them, at its rate and channels), and
    /// move their play on by as much. While a disc plays, `pcm` is padded
    /// with silence to the frames' length when the Mac made less sound.
    pub fn mix_cd_audio(&mut self, pcm: &mut Vec<i16>, frames: u32) {
        let rate = self.audio_sample_rate();
        let channels = self.audio_channels().clamp(1, 2);
        let mix = |p: &mut mac_devices::cd_audio::CdPlayer, pcm: &mut Vec<i16>| {
            if !p.playing() {
                return;
            }
            // 60.15 frames a second.
            let want = (u64::from(rate) * u64::from(frames) * 1000 / 60_150) as usize
                * usize::from(channels);
            if pcm.len() < want {
                pcm.resize(want, 0);
            }
            p.mix(pcm, rate, channels);
        };
        match self {
            Mac::G3(m) => {
                if let Some(p) = m.cd_player() {
                    mix(p, pcm);
                }
            }
            Mac::G4(m) => {
                if let Some(p) = m.cd_player() {
                    mix(p, pcm);
                }
            }
            _ => {
                for p in self.scsi_mut().cd_players() {
                    mix(p, pcm);
                }
            }
        }
    }

    pub fn key_event(&mut self, adb_code: u8, down: bool) {
        each!(self, m => m.key_event(adb_code, down))
    }

    pub fn mouse_move(&mut self, dx: i16, dy: i16) {
        each!(self, m => m.mouse_move(dx, dy))
    }

    pub fn mouse_button(&mut self, down: bool) {
        each!(self, m => m.mouse_button(down))
    }

    /// Whether the machine's mouse has more than one button and a wheel
    /// (the G4's USB mouse). The others' mice have one button.
    pub fn has_usb_mouse(&self) -> bool {
        matches!(self, Mac::G4(_))
    }

    /// The host's right (`n` 1) or middle (`n` 2) button: those of the
    /// G4's USB mouse. Nothing on the other machines.
    pub fn other_button(&mut self, n: u8, down: bool) {
        if let Mac::G4(m) = self {
            m.g4.usb_mouse_button(n, down);
        }
    }

    /// The host's wheel, `clicks` up: the G4's USB mouse's wheel.
    pub fn wheel(&mut self, clicks: i32) {
        if let Mac::G4(m) = self {
            m.g4.usb_mouse_wheel(clicks);
        }
    }

    pub fn mouse_rearm(&mut self) {
        each!(self, m => m.mouse_rearm())
    }

    pub fn frames(&self) -> u64 {
        each!(self, m => m.frames)
    }

    pub fn restarts(&self) -> u32 {
        match self {
            Mac::Compact(m) => m.restarts,
            Mac::Iici(_)
            | Mac::Quadra(_)
            | Mac::Lc580(_)
            | Mac::Tnt(_)
            | Mac::Pdm(_)
            | Mac::G3(_)
            | Mac::G4(_) => 0,
        }
    }

    pub fn fd_io(&self) -> [[u64; 2]; 2] {
        match self {
            Mac::Compact(m) => m.fd_io,
            Mac::Iici(m) => m.fd_io,
            Mac::Quadra(_)
            | Mac::Lc580(_)
            | Mac::Tnt(_)
            | Mac::Pdm(_)
            | Mac::G3(_)
            | Mac::G4(_) => [[0; 2]; 2],
        }
    }

    pub fn fault(&self) -> Option<&'static str> {
        each!(self, m => m.fault())
    }

    /// Restarts the guest made by itself since the machine was built (the
    /// Special menu's Restart): the compact Macs notice their `Ticks`
    /// counter starting over, the G3 counts Cuda's system resets, the
    /// Quadra 900 Egret's restart requests. The IIci and the Quadra 700 do
    /// not tell (always 0).
    pub fn reset_count(&self) -> u64 {
        match self {
            Mac::Compact(m) => u64::from(m.restarts),
            Mac::G3(m) => u64::from(m.g3.resets),
            Mac::G4(m) => u64::from(m.g4.resets),
            Mac::Tnt(m) => u64::from(m.pm.resets),
            Mac::Pdm(m) => u64::from(m.pm.resets),
            Mac::Quadra(m) => u64::from(m.restarts),
            Mac::Lc580(m) => u64::from(m.restarts),
            Mac::Iici(_) => 0,
        }
    }

    /// The guest switched the machine off (soft power: the G3, the G4, and
    /// the Quadra 900 and the IIsi through Egret).
    pub fn powered_off(&self) -> bool {
        match self {
            Mac::G3(m) => m.powered_off(),
            Mac::G4(m) => m.powered_off(),
            Mac::Tnt(m) => m.powered_off(),
            Mac::Pdm(m) => m.powered_off(),
            Mac::Quadra(m) => m.powered_off,
            Mac::Lc580(m) => m.powered_off(),
            Mac::Iici(m) => m.powered_off,
            Mac::Compact(_) => false,
        }
    }

    pub fn finder_running(&mut self) -> bool {
        each!(self, m => m.finder_running())
    }

    pub fn boot_pacing_done(&self) -> bool {
        each!(self, m => m.boot_pacing_done())
    }

    pub fn pram(&self) -> &[u8; 256] {
        each!(self, m => m.pram())
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        each!(self, m => m.set_pram(pram))
    }

    /// The 68k Macs' start-up disk by SCSI ID (the profile's
    /// `startup_scsi_id`); the Power Macs choose theirs through Open
    /// Firmware (`boot_device`), so for them this does nothing.
    pub fn set_startup_scsi_id(&mut self, id: u8) {
        match self {
            Mac::Compact(m) => m.set_startup_scsi_id(id),
            Mac::Iici(m) => m.set_startup_scsi_id(id),
            Mac::Quadra(m) => m.set_startup_scsi_id(id),
            Mac::Lc580(m) => m.set_startup_scsi_id(id),
            // The extended PRAM's record, in NVRAM.
            Mac::Tnt(m) => m.set_startup_scsi_id(id),
            // The extended PRAM's record, in Cuda's PRAM.
            Mac::Pdm(m) => m.set_startup_scsi_id(id),
            Mac::G3(_) | Mac::G4(_) => {}
        }
    }

    pub fn set_clock_unix(&mut self, secs: u64) {
        each!(self, m => m.set_clock_unix(secs))
    }

    /// Put the time zone in the PRAM's machine location
    /// (`clock::set_time_zone`); on the G4 also in the XPRAM the Mac OS
    /// keeps in the flash NVRAM, if it has made it yet.
    pub fn set_time_zone(&mut self, offset: i32, dst: bool) {
        let mut pram = *self.pram();
        crate::clock::set_time_zone(&mut pram, offset, dst);
        self.set_pram(&pram);
        if let Mac::G4(m) = self {
            m.g4.set_xpram(0xEC, &pram[0xEC..0xF0]);
        }
    }

    /// The clock chip's seconds (local time from 1904).
    pub fn clock(&self) -> u32 {
        match self {
            Mac::Compact(m) => m.bus.rtc.seconds,
            Mac::Iici(m) => m.bus.rtc.seconds,
            Mac::Quadra(m) => m.bus.rtc.seconds,
            Mac::Lc580(m) => m.bus.cuda.seconds,
            Mac::Tnt(m) => m.pm.bus.cuda.seconds,
            Mac::Pdm(m) => m.pm.bus.cuda.seconds,
            Mac::G3(m) => m.g3.bus.cuda.seconds,
            Mac::G4(m) => m.g4.bus.keylargo.pmu.clock,
        }
    }

    pub fn set_clock(&mut self, secs: u32) {
        match self {
            Mac::Compact(m) => m.bus.rtc.seconds = secs,
            Mac::Iici(m) => m.bus.rtc.seconds = secs,
            Mac::Quadra(m) => m.bus.rtc.seconds = secs,
            Mac::Lc580(m) => m.bus.cuda.seconds = secs,
            Mac::Tnt(m) => m.pm.bus.cuda.seconds = secs,
            Mac::Pdm(m) => m.pm.bus.cuda.seconds = secs,
            Mac::G3(m) => m.g3.bus.cuda.seconds = secs,
            Mac::G4(m) => m.g4.bus.keylargo.pmu.clock = secs,
        }
    }

    fn ram(&self) -> &[u8] {
        match self {
            Mac::Compact(m) => &m.bus.ram,
            Mac::Iici(m) => &m.bus.ram,
            Mac::Quadra(m) => &m.bus.ram,
            Mac::Lc580(m) => &m.bus.ram,
            Mac::Tnt(m) => &m.pm.bus.ram,
            Mac::Pdm(m) => &m.pm.bus.ram,
            Mac::G3(m) => &m.g3.bus.ram,
            Mac::G4(m) => &m.g4.bus.ram,
        }
    }

    fn ram_mut(&mut self) -> &mut [u8] {
        match self {
            Mac::Compact(m) => &mut m.bus.ram,
            Mac::Iici(m) => &mut m.bus.ram,
            Mac::Quadra(m) => &mut m.bus.ram,
            Mac::Lc580(m) => &mut m.bus.ram,
            Mac::Tnt(m) => &mut m.pm.bus.ram,
            Mac::Pdm(m) => &mut m.pm.bus.ram,
            Mac::G3(m) => &mut m.g3.bus.ram,
            Mac::G4(m) => &mut m.g4.bus.ram,
        }
    }

    /// Where low memory (logical address 0) is in `ram`. The IIci's and
    /// the Quadra's ROMs map it through the MMU (on the IIci away from the
    /// built-in video's bank), and the PDM's nanokernel through the page
    /// table; the others keep it at physical 0, the other Power Macs under
    /// the Mac OS too.
    fn low_memory(&mut self) -> usize {
        match self {
            Mac::Iici(m) => m.bus.low_base as usize,
            Mac::Pdm(m) => m.low_memory(),
            Mac::Quadra(m) if m.cpu.mmu.active => {
                let (sr, w) = m.cpu.mmu.test(&mut m.bus, 0, 5, false);
                if sr & 1 != 0 {
                    w.phys as usize
                } else {
                    0
                }
            }
            Mac::Lc580(m) if m.cpu.mmu.active => {
                let (sr, w) = m.cpu.mmu.test(&mut m.bus, 0, 5, false);
                if sr & 1 != 0 {
                    w.phys as usize
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    /// The long word at `0x20C`: the Mac OS's `Time` (its own count of the
    /// clock) when the Mac OS runs, something else otherwise.
    pub fn low_time(&mut self) -> Option<u32> {
        let at = self.low_memory() + LOW_TIME;
        let b = self.ram().get(at..at + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn set_low_time(&mut self, time: u32) {
        let at = self.low_memory() + LOW_TIME;
        if let Some(b) = self.ram_mut().get_mut(at..at + 4) {
            b.copy_from_slice(&time.to_be_bytes());
        }
    }

    pub fn save_state(&mut self) -> Vec<u8> {
        each!(self, m => m.save_state())
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        each!(self, m => m.load_state(data))
    }

    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        each!(self, m => m.attach_scsi_disk(id, image))
    }

    pub fn scc(&mut self) -> &mut Scc {
        match self {
            Mac::Compact(m) => &mut m.bus.scc,
            Mac::Iici(m) => &mut m.bus.scc,
            Mac::Quadra(m) => &mut m.bus.scc,
            Mac::Lc580(m) => &mut m.bus.scc,
            Mac::Tnt(m) => &mut m.scc,
            Mac::Pdm(m) => &mut m.scc,
            Mac::G3(m) => &mut m.scc,
            Mac::G4(m) => &mut m.scc,
        }
    }

    pub fn scsi(&self) -> &Ncr5380 {
        match self {
            Mac::Compact(m) => &m.bus.scsi,
            Mac::Iici(m) => &m.bus.scsi,
            Mac::Quadra(m) => &m.bus.scsi,
            Mac::Lc580(m) => &m.bus.scsi,
            // The internal bus (MESH), where the profile's IDs are.
            Mac::Tnt(m) => &m.pm.bus.internal,
            // The 8100's internal bus, the 7100's one bus (Curio's).
            Mac::Pdm(m) => m.scsi_ref(),
            Mac::G3(m) => &m.g3.bus.scsi,
            Mac::G4(m) => &m.scsi,
        }
    }

    /// The PowerPC JIT's counters and the instruction cache's (hits,
    /// misses), on the G3 and G4.
    pub fn jit_stats(&self) -> Option<([u64; 7], (u64, u64))> {
        let cpu = match self {
            Mac::G3(m) => &m.g3.cpu,
            Mac::G4(m) => &m.g4.cpu,
            Mac::Tnt(m) => &m.pm.cpu,
            Mac::Pdm(m) => &m.pm.cpu,
            _ => return None,
        };
        Some((cpu.jit_stats()?, cpu.code_churn()))
    }

    /// The PowerPC JIT's diagnostic counters as (group, name, count): see
    /// `ppc_core::Cpu::jit_counts`. Empty on the 68k machines.
    pub fn jit_counts(&self) -> Vec<(&'static str, &'static str, u64)> {
        match self {
            Mac::G3(m) => m.g3.cpu.jit_counts(),
            Mac::G4(m) => m.g4.cpu.jit_counts(),
            Mac::Tnt(m) => m.pm.cpu.jit_counts(),
            Mac::Pdm(m) => m.pm.cpu.jit_counts(),
            _ => Vec::new(),
        }
    }

    /// The G3's or G4's instruction rate (millions a guest second) and the
    /// most the desktop raises it to, the processor's clock (about one
    /// instruction a cycle); `None` for the 68k machines, whose rate is
    /// their real one.
    pub fn mips(&self) -> Option<(u32, u32)> {
        match self {
            Mac::G3(m) => Some((m.g3.bus.mips, ppc_g3::REAL_MIPS)),
            Mac::G4(m) => {
                let clock = match m.g4.cpu_mhz() {
                    0 => 400,
                    c => c,
                };
                Some((m.g4.bus.mips, clock))
            }
            _ => None,
        }
    }

    /// Set the G3's or G4's instruction rate (see `set_mips` on each);
    /// nothing on the 68k machines.
    pub fn set_mips(&mut self, mips: u32) {
        match self {
            Mac::G3(m) => {
                m.g3.set_mips(mips);
            }
            Mac::G4(m) => {
                m.g4.set_mips(mips);
            }
            _ => {}
        }
    }

    /// Blocks (read, written) on the hard disks, and on the CD-ROM drive
    /// when the machine counts it apart: the SCSI bus on the 68k machines
    /// (a SCSI CD-ROM counts with the disks), the ATA disks and the ATAPI
    /// drive on the G3 and G4 (the Beige G3's SCSI disks with its ATA
    /// ones).
    pub fn disk_io(&self) -> ((u64, u64), Option<(u64, u64)>) {
        let ata = |channels: &[&mac_devices::ata::AtaChannel]| {
            let (mut hd, mut cd) = ((0, 0), None::<(u64, u64)>);
            for d in channels.iter().flat_map(|c| c.drives.iter().flatten()) {
                let io = (d.blocks_read, d.blocks_written);
                match d.kind {
                    mac_devices::ata::Kind::Disk => hd = (hd.0 + io.0, hd.1 + io.1),
                    mac_devices::ata::Kind::CdRom => {
                        let c = cd.unwrap_or_default();
                        cd = Some((c.0 + io.0, c.1 + io.1));
                    }
                }
            }
            (hd, cd)
        };
        match self {
            Mac::G3(m) => {
                let (hd, cd) = ata(&(0..4)
                    .filter_map(|cell| m.g3.bus.ata_bus(cell))
                    .collect::<Vec<_>>());
                // With the Beige G3's SCSI disks on MESH.
                let scsi = &m.g3.bus.scsi;
                ((hd.0 + scsi.blocks_read, hd.1 + scsi.blocks_written), cd)
            }
            Mac::G4(m) => {
                let cells = &m.g4.bus.keylargo.ata;
                ata(&cells.iter().map(|c| &c.ata).collect::<Vec<_>>())
            }
            _ => ((self.scsi().blocks_read, self.scsi().blocks_written), None),
        }
    }

    /// The hard disk image at `id` as the machine holds it now (SCSI ID;
    /// on the G3, 0 and 1 are the master and slave ATA disks of the first
    /// cell, 2 to 6 the Beige G3's SCSI disks).
    pub fn hd_data(&self, id: u8) -> Option<&[u8]> {
        match self {
            Mac::G3(m) if id < 2 => m.disk_data(usize::from(id)),
            // The Beige G3's SCSI disks on MESH.
            Mac::G3(m) => m.g3.bus.scsi.disk_at(id),
            Mac::G4(m) => (id < 2).then(|| m.disk_data(usize::from(id))).flatten(),
            Mac::Lc580(m) if id == crate::builder::ATA_HD_ID => m.ata_disk(0),
            // A disk the profile put on the external bus.
            Mac::Tnt(m) if m.pm.bus.external.has_target(id) => m.pm.bus.external.disk_at(id),
            Mac::Pdm(m) if m.external_at(id).is_some() => m.external_at(id)?.disk_at(id),
            _ => self.scsi().disk_at(id),
        }
    }

    pub fn scsi_mut(&mut self) -> &mut Ncr5380 {
        match self {
            Mac::Compact(m) => &mut m.bus.scsi,
            Mac::Iici(m) => &mut m.bus.scsi,
            Mac::Quadra(m) => &mut m.bus.scsi,
            Mac::Lc580(m) => &mut m.bus.scsi,
            Mac::Tnt(m) => m.internal(),
            Mac::Pdm(m) => m.scsi(),
            Mac::G3(m) => &mut m.g3.bus.scsi,
            Mac::G4(m) => &mut m.scsi,
        }
    }

    // ---- floppy drives ---------------------------------------------------

    pub fn connect_external_drive(&mut self) {
        if let Mac::Compact(m) = self {
            m.connect_external_drive();
        }
    }

    pub fn mount_floppy(&mut self, image: Vec<u8>, force: bool) -> bool {
        match self {
            Mac::Compact(m) => m.mount_floppy(image, force),
            Mac::Iici(m) => m.mount_floppy(image, force),
            Mac::Quadra(m) => m.mount_floppy(image, force),
            // No floppy drive (SWIM2, SWIM3 are not emulated).
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => false,
            Mac::G3(m) => m.mount_floppy(image),
            Mac::G4(m) => m.mount_floppy(image),
        }
    }

    /// Hold a disk for the internal drive until the Finder runs (68k Macs;
    /// the others mount it at once).
    pub fn queue_floppy1(&mut self, image: Vec<u8>) -> bool {
        match self {
            Mac::Compact(m) => m.queue_floppy(1, image),
            Mac::Iici(m) => m.queue_floppy(1, image),
            Mac::Quadra(m) => m.queue_floppy(1, image),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => false,
            Mac::G3(_) | Mac::G4(_) => self.mount_floppy(image, false),
        }
    }

    pub fn queue_floppy2(&mut self, image: Vec<u8>) -> bool {
        match self {
            Mac::Compact(m) => m.queue_floppy2(image),
            Mac::Iici(m) => m.queue_floppy2(image),
            Mac::Quadra(m) => m.queue_floppy2(image),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => false,
            Mac::G3(_) => false,
            Mac::G4(_) => false,
        }
    }

    /// A disk is waiting for the Finder before it goes into drive `slot`.
    pub fn floppy_held(&self, slot: u8) -> bool {
        match self {
            Mac::Compact(m) => m.floppy_held(slot),
            Mac::Iici(m) => m.floppy_held(slot),
            Mac::Quadra(m) => m.floppy_held(slot),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => false,
            Mac::G3(_) | Mac::G4(_) => false,
        }
    }

    /// A swap into drive `slot` is under way.
    pub fn floppy_swapping(&self, slot: u8) -> bool {
        match self {
            Mac::Compact(m) => m.floppy_swapping(slot),
            Mac::Iici(m) => m.floppy_swapping(slot),
            Mac::Quadra(m) => m.floppy_swapping(slot),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => false,
            Mac::G3(m) => slot == 1 && m.floppy_swapping(),
            Mac::G4(_) => false,
        }
    }

    pub fn drop_held_floppy(&mut self, slot: u8) {
        match self {
            Mac::Compact(m) => m.drop_held_floppy(slot),
            Mac::Iici(m) => m.drop_held_floppy(slot),
            Mac::Quadra(m) => m.drop_held_floppy(slot),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => {}
            Mac::G3(_) | Mac::G4(_) => {}
        }
    }

    pub fn floppy_data(&self, slot: u8) -> Option<&[u8]> {
        match self {
            Mac::Compact(m) => m.floppy_data(slot),
            Mac::Iici(m) => m.floppy_data(slot),
            Mac::Quadra(m) => m.floppy_data(slot),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => None,
            Mac::G3(m) => m.floppy_data(slot),
            Mac::G4(m) => m.floppy_data(slot),
        }
    }

    /// Whether a disc is in the CD-ROM drive the configuration puts at
    /// `id`: a 68k Mac's SCSI CD-ROM drive there, or a Power Mac's one
    /// ATAPI drive (which holds the configuration's lowest-numbered disc,
    /// `ppc_id`). `None` when there is no such drive.
    pub fn cd_disc_in(&self, id: u8, ppc_id: Option<u8>) -> Option<bool> {
        match self {
            Mac::G3(m) => (ppc_id == Some(id)).then(|| m.has_disc()),
            Mac::G4(m) => (ppc_id == Some(id)).then(|| m.has_disc()),
            _ => self
                .scsi()
                .is_cdrom(id)
                .then(|| self.scsi().cdrom_present(id)),
        }
    }

    /// A disc is in the SCSI CD-ROM drive at `id` (the 68k Macs).
    pub fn cd_present(&self, id: u8) -> bool {
        match self {
            Mac::G3(_) | Mac::G4(_) => false,
            _ => self.scsi().cdrom_present(id),
        }
    }

    /// The disc in the SCSI drive at `id` can be changed while the Mac runs
    /// (the 68k Macs): the Mac's own CD-ROM driver watches the drive, or the
    /// drive is empty. A disc goes into an empty drive at any time, as into
    /// the real one: a ROM waiting for a start-up disk (the flashing question
    /// mark) finds it there, and without a CD-ROM driver the Mac sees it at
    /// its next start-up. Taking a disc out needs the driver (the tray is
    /// the Mac's).
    pub fn cd_hot(&self, id: u8) -> bool {
        match self {
            Mac::G3(_) | Mac::G4(_) => false,
            _ => {
                self.scsi().is_cdrom(id)
                    && (self.scsi().cd_driver_seen(id) || !self.scsi().cdrom_present(id))
            }
        }
    }

    /// A CD-ROM driver in the Mac uses the SCSI drive at `id` (the 68k Macs).
    pub fn cd_driver_running(&self, id: u8) -> bool {
        match self {
            Mac::G3(_) | Mac::G4(_) => false,
            _ => self.scsi().cd_driver_seen(id),
        }
    }

    /// Put a disc in the empty SCSI CD-ROM drive at `id` of the running Mac.
    pub fn insert_cd(&mut self, id: u8, image: Vec<u8>) -> bool {
        match self {
            Mac::Compact(m) => m.insert_cd(id, image),
            Mac::Iici(m) => m.insert_cd(id, image),
            Mac::Quadra(m) => m.insert_cd(id, image),
            Mac::Lc580(m) => m.insert_cd(id, image),
            Mac::Tnt(m) => m.insert_cd(id, image),
            Mac::Pdm(m) => m.insert_cd(id, image),
            Mac::G3(_) | Mac::G4(_) => false,
        }
    }

    /// Take the disc out of the SCSI CD-ROM drive at `id`; a mounted one is
    /// unmounted and ejected by the Mac at its next event call (see
    /// `Quadra700::eject_cd`). False when there is no disc.
    pub fn eject_cd(&mut self, id: u8) -> bool {
        match self {
            Mac::Compact(m) => m.eject_cd(id),
            Mac::Iici(m) => m.eject_cd(id),
            Mac::Quadra(m) => m.eject_cd(id),
            Mac::Lc580(m) => m.eject_cd(id),
            Mac::Tnt(m) => m.eject_cd(id),
            Mac::Pdm(m) => m.eject_cd(id),
            Mac::G3(_) | Mac::G4(_) => false,
        }
    }

    pub fn swap_floppy(&mut self, slot: u8, image: Vec<u8>) -> bool {
        match self {
            Mac::Compact(m) => m.swap_floppy(slot, image),
            Mac::Iici(m) => m.swap_floppy(slot, image),
            Mac::Quadra(m) => m.swap_floppy(slot, image),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => false,
            Mac::G3(m) => m.swap_floppy(slot, image),
            Mac::G4(m) => m.swap_floppy(slot, image),
        }
    }

    pub fn eject_floppy(&mut self, slot: u8) -> u16 {
        match self {
            Mac::Compact(m) => m.eject_floppy(slot),
            Mac::Iici(m) => m.eject_floppy(slot),
            Mac::Quadra(m) => m.eject_floppy(slot),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => 0,
            Mac::G3(m) => m.eject_floppy(slot),
            Mac::G4(m) => m.eject_floppy(slot),
        }
    }

    // ---- the debug drawer ------------------------------------------------

    /// What the debug console's probe looks at (see `debug::Probe`).
    pub fn debug_sources(&self) -> crate::debug::Sources<'_> {
        use crate::debug::{Sources, Unmapped};
        let base = Sources {
            scsi: Some(self.scsi()),
            fault: self.fault(),
            ..Sources::empty()
        };
        match self {
            Mac::Compact(m) => Sources {
                unmapped: Unmapped::Faults68k(&m.bus.fault_log),
                unmapped_cap: 64,
                hle: Some(m.hle_active()),
                ..base
            },
            Mac::Iici(m) => Sources {
                unmapped: Unmapped::Faults68k(&m.bus.fault_log),
                unmapped_cap: 64,
                hle: Some(m.hle_active()),
                ..base
            },
            Mac::Quadra(m) => Sources {
                unmapped: Unmapped::FaultsPc(&m.bus.fault_log),
                unmapped_cap: 64,
                hle: Some(m.hle_active()),
                ..base
            },
            Mac::Lc580(m) => Sources {
                unmapped: Unmapped::FaultsPc(&m.bus.unmapped),
                unmapped_cap: 600,
                ..base
            },
            Mac::Tnt(m) => Sources {
                unmapped: Unmapped::Tnt(&m.pm.bus.unmapped_log),
                unmapped_cap: 4096,
                ..base
            },
            // (The same record as the 8500's.)
            Mac::Pdm(m) => Sources {
                unmapped: Unmapped::Tnt(&m.pm.bus.unmapped_log),
                unmapped_cap: 4096,
                ..base
            },
            Mac::G3(m) => Sources {
                // (The G3's SCSI bus is the MESH's; the 5380 here is idle.)
                scsi: None,
                ata: m.g3.bus.ata.iter().collect(),
                unmapped: Unmapped::G3(&m.g3.bus.unmapped),
                unmapped_cap: 256,
                ..base
            },
            Mac::G4(m) => Sources {
                scsi: None,
                ata: m.g4.bus.keylargo.ata.iter().map(|c| &c.ata).collect(),
                unmapped: Unmapped::G4(&m.g4.bus.unmapped),
                unmapped_cap: 4096,
                dropped_packets: m
                    .g4
                    .bus
                    .rage
                    .as_ref()
                    .map_or(&[][..], |r| &r.cce_unknown[..]),
                ..base
            },
        }
    }

    /// A long word of memory through [`crate::debug::Peek`] (0 where a byte
    /// is not memory).
    fn peek32(&self, addr: u32, space: crate::debug::Space) -> u32 {
        use crate::debug::Peek;
        (0..4).fold(0, |v, k| {
            v << 8 | u32::from(self.peek8(addr.wrapping_add(k), space).unwrap_or(0))
        })
    }

    /// The text on the Mac's clipboard (see `clipboard`), read through the
    /// Mac's own view of its memory: RAM only, so reading changes nothing.
    pub fn scrap_text(&mut self) -> Result<String, crate::clipboard::ScrapError> {
        use crate::debug::{Peek, Space};
        use mac_classic::Guest68k;
        const BITS_24: u32 = 0x00FF_FFFF;
        match self {
            // A 68000 has 24 address bits; its RAM ends at 4 MB.
            Mac::Compact(m) => {
                crate::clipboard::scrap_text(&mut |a| (a < 0x40_0000).then(|| m.g8(a)), BITS_24)
            }
            // (The IIci's memory is read through the 24-bit map.)
            Mac::Iici(m) => crate::clipboard::scrap_text(&mut |a| Some(m.g8(a)), BITS_24),
            // 24-bit mode while the `MMU32bit` flag (`$CB2`) is clear.
            Mac::Quadra(m) => {
                let mask = if m.g8(0xCB2) == 0 { BITS_24 } else { !0 };
                crate::clipboard::scrap_text(&mut |a| Some(m.g8(a)), mask)
            }
            Mac::Lc580(m) => {
                let mask = if m.g8(0xCB2) == 0 { BITS_24 } else { !0 };
                crate::clipboard::scrap_text(&mut |a| Some(m.g8(a)), mask)
            }
            Mac::Tnt(_) | Mac::Pdm(_) | Mac::G3(_) | Mac::G4(_) => {
                crate::clipboard::scrap_text(&mut |a| self.peek8(a, Space::Virtual), !0)
            }
        }
    }

    pub fn take_ejected(&mut self, slot: u8) -> Option<Vec<u8>> {
        match self {
            Mac::Compact(m) => m.take_ejected(slot),
            Mac::Iici(m) => m.take_ejected(slot),
            Mac::Quadra(m) => m.take_ejected(slot),
            Mac::Lc580(_) | Mac::Tnt(_) | Mac::Pdm(_) => None,
            Mac::G3(m) => m.take_ejected(slot),
            Mac::G4(m) => m.take_ejected(slot),
        }
    }
}

/// The memory inspector's reads: RAM, ROM and video memory only, from
/// `&self` (each bus's `peek8`), so looking never changes the machine.
impl crate::debug::Peek for Mac {
    fn peek8(&self, addr: u32, space: crate::debug::Space) -> Option<u8> {
        use crate::debug::Space;
        // A logical address goes through the processor's translation as it
        // stands, without filling its cache or marking page table entries.
        let translate = |cpu: &ppc_core::Cpu, bus: &dyn Fn(u32) -> Option<u8>| {
            cpu.translate_peek(addr, ppc_core::Access::Read, |pa| {
                (0..4).fold(0, |v, k| v << 8 | u32::from(bus(pa + k).unwrap_or(0)))
            })
        };
        match self {
            Mac::Compact(m) => m.bus.peek8(addr),
            Mac::Iici(m) => m.bus.peek8(addr),
            Mac::Quadra(m) => m.bus.peek8(addr),
            Mac::Lc580(m) => m.peek8(addr),
            Mac::G3(m) => {
                let bus = &m.g3.bus;
                let pa = match space {
                    Space::Physical => addr,
                    Space::Virtual => translate(&m.g3.cpu, &|a| bus.peek8(a))?,
                };
                bus.peek8(pa)
            }
            Mac::G4(m) => {
                let bus = &m.g4.bus;
                let pa = match space {
                    Space::Physical => addr,
                    Space::Virtual => translate(&m.g4.cpu, &|a| bus.peek8(a))?,
                };
                bus.peek8(pa)
            }
            Mac::Tnt(m) => {
                let bus = &m.pm.bus;
                let pa = match space {
                    Space::Physical => addr,
                    Space::Virtual => translate(&m.pm.cpu, &|a| bus.peek8(a))?,
                };
                bus.peek8(pa)
            }
            // The 68k's memory is mapped through the page table, also while
            // the processor runs with translation off (an interrupt).
            Mac::Pdm(m) => {
                let pa = match space {
                    Space::Physical => addr,
                    Space::Virtual => m.pm.physical(addr)?,
                };
                m.pm.bus.peek8(pa)
            }
        }
    }

    fn has_virtual(&self) -> bool {
        matches!(self, Mac::Tnt(_) | Mac::Pdm(_) | Mac::G3(_) | Mac::G4(_))
    }

    fn presets(&self) -> Vec<(&'static str, u32, crate::debug::Space)> {
        use crate::debug::Space;
        let ppc = self.has_virtual();
        // The Mac OS's own globals: ScrnBase ($824), the screen's address
        // (logical on a PowerPC).
        let globals = if ppc { Space::Virtual } else { Space::Physical };
        let screen = self.peek32(0x824, globals);
        let rom = match self {
            Mac::Compact(_) => 0x40_0000,
            // The 32-bit address of the ROM (the Classic II's is at $40A0_0000).
            Mac::Iici(m) => 0x4000_0000 + m.board().rom24(),
            Mac::Quadra(_) | Mac::Lc580(_) => 0x4080_0000,
            Mac::G3(_) => ppc_g3::ROM_BASE,
            Mac::Tnt(_) => ppc_tnt::ROM_BASE,
            Mac::Pdm(_) => ppc_pdm::ROM_BASE,
            Mac::G4(_) => 0xFFF0_0000,
        };
        let mut v = vec![
            ("Low memory $0", 0, globals),
            ("Globals $800", 0x800, globals),
            ("Screen (ScrnBase)", screen, globals),
            ("ROM", rom, Space::Physical),
        ];
        if let Mac::G4(m) = self {
            if let Some(r) = m.g4.bus.rage.as_ref().filter(|r| r.bars.0 != 0) {
                v.push(("Rage 128 frame buffer", r.bars.0, Space::Physical));
            }
        }
        v
    }
}
