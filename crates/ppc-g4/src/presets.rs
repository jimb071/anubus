//! Ready-made Power Macintosh G4 (AGP Graphics, "Sawtooth", `PowerMac3,1`)
//! configurations: processor card, clock, RAM, video card and where the
//! drives go. The boot ROM is Apple's Open Firmware 4.2.8f1
//! (`roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom`, CRC32 `EF98482C`).
//!
//! Drive wiring as on the real board: the internal hard disks on `ata-4`
//! (Open Firmware's `hd`; master, and slave for a second disk), the CD-ROM
//! drive as master on `ata-3@20000` (`cd`). The video card is the Rage 128
//! presented as PCI `1002:524C`, whose driver is in the boot ROM; Open
//! Firmware and the Mac OS run it at 800x600 in 256 colours. The USB
//! keyboard and mouse are on `usb@18`.

use crate::{rage128, Sawtooth};
use ppc_core::CpuModel;

/// The boot ROM the presets use, and its CRC32.
pub const ROM_FILE: &str = "roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom";
pub const ROM_CRC32: u32 = 0xEF98_482C;

/// The video card's PCI device ID (Rage 128 RL, served by the boot ROM).
pub const VIDEO_DEVICE: u16 = 0x524C;
/// The other card the AGP slot takes: an ATI Radeon 7500 (RV200), with
/// the FCode ROM Anubus builds for it (`mac_devices::radeon_rom`).
pub const RADEON_DEVICE: u16 = mac_devices::rage128::radeon::DEVICE;
/// The screen Open Firmware's Rage 128 driver sets up, and its depth.
pub const SCREEN: (u32, u32, u32) = (800, 600, 8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct G4Preset {
    pub id: &'static str,
    pub name: &'static str,
    /// The processor card: the 7400 (G4) or a 750 (G3) for code that must
    /// run without AltiVec.
    pub cpu: CpuModel,
    /// Processor clock (MHz), set through the PLL straps.
    pub mhz: u32,
    pub ram_mb: usize,
    /// Hard disks on `ata-4`: the master, and a slave as well.
    pub hd: bool,
    pub hd2: bool,
    /// The CD-ROM drive on `ata-3@20000`.
    pub cd: bool,
    /// The AGP Rage 128 (the machine's own display). Without it a display
    /// card in a PCI slot is the only screen, so the Mac OS's main one (as
    /// the headless 3dfx tests boot), and a game that uses that card asks
    /// no "Please select a display" question.
    pub agp_video: bool,
    /// The AGP card's PCI device ID: [`VIDEO_DEVICE`] (the Rage 128) or
    /// [`RADEON_DEVICE`] (the Radeon 7500).
    pub agp_device: u16,
}

pub const PRESETS: [G4Preset; 4] = [
    G4Preset {
        id: "g4-sawtooth-450",
        name: "Power Macintosh G4/450 (AGP Graphics)",
        cpu: CpuModel::Ppc7400,
        mhz: 450,
        ram_mb: 128,
        hd: true,
        hd2: false,
        cd: true,
        agp_video: true,
        agp_device: VIDEO_DEVICE,
    },
    G4Preset {
        id: "g4-sawtooth-500-max",
        name: "Power Macintosh G4/500 (AGP Graphics), 512 MB, two hard disks",
        cpu: CpuModel::Ppc7400,
        mhz: 500,
        ram_mb: 512,
        hd: true,
        hd2: true,
        cd: true,
        agp_video: true,
        agp_device: VIDEO_DEVICE,
    },
    G4Preset {
        id: "g4-sawtooth-350-min",
        name: "Power Macintosh G4/350 (AGP Graphics), 64 MB, CD only",
        cpu: CpuModel::Ppc7400,
        mhz: 350,
        ram_mb: 64,
        hd: false,
        hd2: false,
        cd: true,
        agp_video: true,
        agp_device: VIDEO_DEVICE,
    },
    G4Preset {
        id: "g4-sawtooth-750-compat",
        name: "Power Macintosh G4 board with a G3 (750) processor card, 400 MHz",
        cpu: CpuModel::Ppc750,
        mhz: 400,
        ram_mb: 128,
        hd: true,
        hd2: false,
        cd: true,
        agp_video: true,
        agp_device: VIDEO_DEVICE,
    },
];

pub fn preset(id: &str) -> Option<&'static G4Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

impl G4Preset {
    /// A machine wired as the preset says (no ROM loaded and no drives yet:
    /// see [`G4Preset::attach_hd`] and [`G4Preset::attach_cd`]).
    pub fn build(&self) -> Sawtooth {
        let mut m = Sawtooth::new(self.ram_mb);
        m.set_cpu_model(self.cpu);
        assert!(
            m.set_cpu_mhz(self.mhz),
            "{} MHz is a PLL multiple",
            self.mhz
        );
        if self.agp_video {
            m.bus.attach_rage128_as(self.agp_device);
        }
        m
    }

    /// Where hard disk `n` (0 = the first) goes: (ATA cell, unit), if the
    /// preset has it.
    pub fn hd_slot(&self, n: usize) -> Option<(usize, usize)> {
        match n {
            0 if self.hd => Some((0, 0)),
            1 if self.hd2 => Some((0, 1)),
            _ => None,
        }
    }

    /// The CD-ROM drive's place: (ATA cell, unit).
    pub fn cd_slot(&self) -> Option<(usize, usize)> {
        self.cd.then_some((1, 0))
    }

    /// Attach hard disk `n` (a raw image); false when the preset has no
    /// such disk.
    pub fn attach_hd(&self, m: &mut Sawtooth, n: usize, image: Vec<u8>) -> bool {
        match self.hd_slot(n) {
            Some((cell, unit)) => {
                m.attach_disk(cell, unit, image);
                true
            }
            None => false,
        }
    }

    /// Put the CD-ROM drive in, with a disc or empty; false without a drive.
    pub fn attach_cd(&self, m: &mut Sawtooth, disc: Option<Vec<u8>>) -> bool {
        match self.cd_slot() {
            Some((cell, unit)) => {
                m.attach_cdrom(cell, unit, disc);
                true
            }
            None => false,
        }
    }
}

/// The Rage 128's video RAM (all presets).
pub const VRAM_BYTES: usize = rage128::VRAM_BYTES;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_preset_builds_its_processor_clock_memory_video_and_drives() {
        let expect = [
            (
                "g4-sawtooth-450",
                CpuModel::Ppc7400,
                450,
                128,
                [true, false, true],
            ),
            (
                "g4-sawtooth-500-max",
                CpuModel::Ppc7400,
                500,
                512,
                [true, true, true],
            ),
            (
                "g4-sawtooth-350-min",
                CpuModel::Ppc7400,
                350,
                64,
                [false, false, true],
            ),
            (
                "g4-sawtooth-750-compat",
                CpuModel::Ppc750,
                400,
                128,
                [true, false, true],
            ),
        ];
        for (id, cpu, mhz, mb, drives) in expect {
            let p = preset(id).expect(id);
            let mut m = p.build();
            assert_eq!(m.cpu.model, cpu, "{id}");
            assert_eq!(m.cpu_mhz(), mhz, "{id}");
            assert_eq!(m.bus.ram.len(), mb << 20, "{id}");
            assert_eq!(m.bus.rage_device, Some(VIDEO_DEVICE), "{id}");
            assert!(
                m.usb_keyboard().is_some() && m.usb_mouse().is_some(),
                "{id}"
            );
            assert_eq!(
                [
                    p.hd_slot(0).is_some(),
                    p.hd_slot(1).is_some(),
                    p.cd_slot().is_some()
                ],
                drives,
                "{id}"
            );
            // The drives land where Open Firmware's aliases point.
            if p.attach_hd(&mut m, 0, vec![0; 512 * 64]) {
                assert!(m.bus.keylargo.ata[0].drive(0).is_some(), "{id}: hd");
            }
            if p.attach_hd(&mut m, 1, vec![0; 512 * 64]) {
                assert!(m.bus.keylargo.ata[0].drive(1).is_some(), "{id}: hd2");
            }
            assert!(p.attach_cd(&mut m, None));
            assert!(m.bus.keylargo.ata[1].drive(0).is_some(), "{id}: cd");
            // The clock and the processor card survive a reset.
            m.reset();
            assert_eq!((m.cpu.model, m.cpu_mhz()), (cpu, mhz), "{id} after a reset");
        }
        assert!(!PRESETS[2].attach_hd(&mut PRESETS[2].build(), 0, vec![0; 512]));
        assert_eq!(SCREEN, (800, 600, 8));
    }

    #[test]
    fn a_preset_with_the_radeon_has_it_in_the_agp_slot() {
        let mut p = PRESETS[0];
        p.agp_device = RADEON_DEVICE;
        let mut m = p.build();
        assert_eq!(m.bus.rage_device, Some(RADEON_DEVICE));
        assert!(m.bus.rage.as_ref().is_some_and(|r| r.is_radeon()));
        m.reset();
        assert_eq!(m.bus.rage_device, Some(RADEON_DEVICE));
        assert!(m.bus.rage.as_ref().is_some_and(|r| r.is_radeon()));
    }

    #[test]
    fn a_preset_without_agp_video_has_no_rage_128() {
        let mut p = PRESETS[0];
        p.agp_video = false;
        let mut m = p.build();
        assert!(m.bus.rage.is_none() && m.bus.rage_device.is_none());
        // It still starts, takes input and resets.
        assert!(m.usb_mouse().is_some());
        m.reset();
        assert!(m.bus.rage.is_none());
    }

    #[test]
    fn the_pll_straps_give_the_clock_and_software_cannot_change_them() {
        let mut m = Sawtooth::new(64);
        assert!(m.set_cpu_mhz(450));
        assert_eq!(m.cpu.hid1 >> 28, 0b0111);
        // Not a PLL multiple of the 100 MHz bus.
        assert!(!m.set_cpu_mhz(433));
        assert_eq!(m.cpu_mhz(), 450);
        m.cpu.write_spr(ppc_core::spr::HID1, 0);
        assert_eq!(m.cpu_mhz(), 450, "read-only straps on the 7400");
    }
}
