//! Ready-made machine configurations, one per era: compact 68000 and
//! 68030, modular colour 68k, late 68k (Quadra), early PowerPC, PowerPC G3
//! and PowerPC G4. Each records the hardware it describes (processor and
//! exact clock, ROM, RAM sizes the board takes, address bits, FPU, PMMU,
//! Color QuickDraw, screen, devices) and the systems it starts
//! (`compat::os_range`), and becomes a profile seeded into `configs/` as
//! `<id>.toml`.
//!
//! A preset whose model does not run yet (`available: false` in the model
//! table; none at present) is not seeded, and `build_machine` and the F12
//! panel refuse it with what is missing (`config::not_emulated_why`). The
//! four G4 presets are the `ppc_g4::presets` table (processor card, PLL
//! clock, RAM, drive wiring).

#[cfg(test)]
use crate::compat::{self, OsRange};
use crate::config::{self, NetworkCfg, Profile, VideoCfg};
use crate::validate;

/// The hardware a preset describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hardware {
    pub cpu: &'static str,
    /// Processor clock in kHz (the SE's 68000 runs at 7,833.6 kHz).
    pub clock_khz: u32,
    pub rom_kb: usize,
    /// RAM sizes the board takes (KB), smallest to largest.
    pub ram_kb: &'static [usize],
    pub address_bits: u8,
    pub fpu: bool,
    pub mmu: bool,
    pub color_quickdraw: bool,
    /// Level-2 cache (KB; 0 = none).
    pub l2_kb: usize,
    /// The screen at start-up: width, height, bits per pixel.
    pub screen: (u32, u32, u8),
    /// Sound: bits per sample, channels.
    pub audio: (u8, u8),
    /// What is wired up.
    pub devices: &'static [&'static str],
}

impl Hardware {
    #[cfg(test)]
    pub fn max_ram_mb(&self) -> usize {
        self.ram_kb.last().copied().unwrap_or(0) / 1024
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachinePreset {
    pub id: &'static str,
    pub name: &'static str,
    /// `config::MODELS` id.
    pub model: &'static str,
    pub hw: Hardware,
    /// RAM the profile starts with (KB; one of `hw.ram_kb`).
    pub ram_kb: usize,
    /// The G4's `ppc_g4::presets` entry.
    pub g4: Option<&'static str>,
}

const MB: usize = 1024;

/// PC133 DIMMs in four slots: up to 512 MB in one, then 512 MB DIMMs
/// (`ppc_g4::i2c::dimms`) to the board's 2 GB.
const G4_RAM: &[usize] = &[
    64 * MB,
    128 * MB,
    256 * MB,
    512 * MB,
    768 * MB,
    1024 * MB,
    1536 * MB,
    2048 * MB,
];
const G4_DEVICES: &[&str] = &[
    "ATA hard disk",
    "ATAPI CD-ROM",
    "Rage 128",
    "Screamer sound",
    "USB keyboard and mouse",
];

const fn g4(cpu: &'static str, mhz: u32, devices: &'static [&'static str]) -> Hardware {
    Hardware {
        cpu,
        clock_khz: mhz * 1000,
        rom_kb: 1024,
        ram_kb: G4_RAM,
        address_bits: 32,
        fpu: true,
        mmu: true,
        color_quickdraw: true,
        l2_kb: 1024,
        screen: (800, 600, 8),
        audio: (16, 2),
        devices,
    }
}

pub const PRESETS: [MachinePreset; 26] = [
    MachinePreset {
        id: "mac-se-8",
        name: "Macintosh SE FDHD (8 MHz, 4 MB)",
        model: "sefdhd",
        hw: Hardware {
            cpu: "68000",
            clock_khz: 7834,
            rom_kb: 256,
            ram_kb: &[MB, 2 * MB, 2 * MB + 512, 4 * MB],
            address_bits: 24,
            fpu: false,
            mmu: false,
            color_quickdraw: false,
            l2_kb: 0,
            screen: (512, 342, 1),
            audio: (8, 1),
            devices: &[
                "SWIM 1.44 MB SuperDrive",
                "NCR 5380 SCSI",
                "ADB",
                "SCC serial",
            ],
        },
        ram_kb: 4 * MB,
        g4: None,
    },
    MachinePreset {
        id: "mac-se30-16",
        name: "Macintosh SE/30 (16 MHz, 8 MB)",
        model: "se30",
        hw: Hardware {
            cpu: "68030",
            clock_khz: 15_667,
            rom_kb: 256,
            ram_kb: &[
                MB,
                2 * MB,
                4 * MB,
                5 * MB,
                8 * MB,
                16 * MB,
                32 * MB,
                64 * MB,
                128 * MB,
            ],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (512, 342, 1),
            audio: (8, 2),
            devices: &[
                "68882 FPU",
                "SuperDrive",
                "SCSI",
                "ADB",
                "SCC serial",
                "PDS slot",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "mac-iici-25",
        name: "Macintosh IIci (25 MHz, 8 MB, System 7)",
        model: "iici",
        hw: Hardware {
            cpu: "68030",
            clock_khz: 25_000,
            rom_kb: 512,
            ram_kb: &[8 * MB, 16 * MB, 32 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "68882 FPU",
                "SuperDrive",
                "SCSI",
                "RBV video",
                "NuBus C-E",
                "ADB",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "mac-iisi-20",
        name: "Macintosh IIsi (20 MHz, 8 MB, System 7)",
        model: "iisi",
        hw: Hardware {
            cpu: "68030",
            clock_khz: 20_000,
            rom_kb: 512,
            ram_kb: &[2 * MB, 5 * MB, 8 * MB, 17 * MB],
            address_bits: 32,
            fpu: false,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI",
                "RBV video",
                "Egret (ADB, clock, soft power)",
                "PDS slot",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "mac-classic-ii",
        name: "Macintosh Classic II (16 MHz, 4 MB, System 7)",
        model: "classicii",
        hw: Hardware {
            cpu: "68030",
            clock_khz: 15_667,
            rom_kb: 512,
            // 2 MB on the board and a card of 2, 4 or 8 MB.
            ram_kb: &[2 * MB, 4 * MB, 6 * MB, 10 * MB],
            address_bits: 32,
            fpu: false,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (512, 342, 1),
            audio: (8, 1),
            devices: &["SuperDrive", "SCSI", "Egret (ADB, clock, soft power)"],
        },
        ram_kb: 4 * MB,
        g4: None,
    },
    MachinePreset {
        id: "mac-lc-ii",
        name: "Macintosh LC II (16 MHz, 4 MB, System 7)",
        model: "lcii",
        hw: Hardware {
            cpu: "68030",
            clock_khz: 15_667,
            rom_kb: 512,
            // 4 MB on the board and a pair of SIMMs; the V8 shows 10 MB of 12.
            ram_kb: &[4 * MB, 6 * MB, 8 * MB, 12 * MB],
            address_bits: 32,
            fpu: false,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 1),
            devices: &[
                "SuperDrive",
                "SCSI",
                "V8 video (512 KB VRAM)",
                "Egret (ADB, clock, soft power)",
            ],
        },
        ram_kb: 4 * MB,
        g4: None,
    },
    MachinePreset {
        id: "mac-lc-iii",
        name: "Macintosh LC III (25 MHz, 4 MB, System 7.5)",
        model: "lciii",
        hw: Hardware {
            cpu: "68030",
            clock_khz: 25_000,
            rom_kb: 1024,
            // 4 MB on the board and one SIMM of 2 to 32 MB.
            ram_kb: &[4 * MB, 6 * MB, 8 * MB, 12 * MB, 20 * MB, 36 * MB],
            address_bits: 32,
            fpu: false,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            // The ASC is stereo; the emulator plays it mixed to mono (`MacIIci::step_frame`).
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI",
                "Sonora video (1 MB VRAM)",
                "Egret (ADB, clock, PRAM)",
            ],
        },
        ram_kb: 4 * MB,
        g4: None,
    },
    MachinePreset {
        id: "quadra-700-25",
        name: "Macintosh Quadra 700 (25 MHz, 8 MB)",
        model: "quadra700",
        hw: Hardware {
            cpu: "68040",
            clock_khz: 25_000,
            rom_kb: 1024,
            // 20 MB stalls the ROM's RAM sizing (validate.rs); the board's
            // Ethernet (SONIC) is not emulated.
            ram_kb: &[4 * MB, 8 * MB, 16 * MB, 68 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI (53C96)",
                "DAFB video (2 MB VRAM)",
                "NuBus D-E",
                "ADB",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "quadra-900-25",
        name: "Macintosh Quadra 900 (25 MHz, 16 MB)",
        model: "quadra900",
        hw: Hardware {
            cpu: "68040",
            clock_khz: 25_000,
            rom_kb: 1024,
            // Banks of 4 MB x 2^n: every power of two the ROM's sizing
            // accepts (validate.rs).
            ram_kb: &[
                4 * MB,
                8 * MB,
                16 * MB,
                32 * MB,
                64 * MB,
                128 * MB,
                256 * MB,
            ],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive (SWIM IOP)",
                "SCSI (two 53C96)",
                "DAFB video (2 MB VRAM)",
                "NuBus A-E",
                "Egret (ADB, clock, PRAM, soft power)",
                "SCC IOP serial",
            ],
        },
        ram_kb: 16 * MB,
        g4: None,
    },
    MachinePreset {
        id: "quadra-950-33",
        name: "Macintosh Quadra 950 (33 MHz, 16 MB)",
        model: "quadra950",
        hw: Hardware {
            cpu: "68040",
            clock_khz: 33_000,
            rom_kb: 1024,
            // Banks of 4 MB x 2^n: every power of two the ROM's sizing
            // accepts (validate.rs).
            ram_kb: &[
                4 * MB,
                8 * MB,
                16 * MB,
                32 * MB,
                64 * MB,
                128 * MB,
                256 * MB,
            ],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive (SWIM IOP)",
                "SCSI (two 53C96)",
                "DAFB video (2 MB VRAM)",
                "NuBus A-E",
                "Egret (ADB, clock, PRAM, soft power)",
                "SCC IOP serial",
            ],
        },
        ram_kb: 16 * MB,
        g4: None,
    },
    MachinePreset {
        id: "quadra-650-33",
        name: "Macintosh Quadra 650 (33 MHz, 8 MB)",
        model: "quadra650",
        hw: Hardware {
            cpu: "68040",
            clock_khz: 33_000,
            rom_kb: 1024,
            // 8 MB on the board and four SIMM slots (validate.rs).
            ram_kb: &validate::WOMBAT_RAM_KB,
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI (53C96)",
                "DAFB II video (1 MB VRAM)",
                "Ethernet (Sonic)",
                "NuBus C-E",
                "ADB",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "quadra-800-33",
        name: "Macintosh Quadra 800 (33 MHz, 8 MB)",
        model: "quadra800",
        hw: Hardware {
            cpu: "68040",
            clock_khz: 33_000,
            rom_kb: 1024,
            // 8 MB on the board and four SIMM slots (validate.rs).
            ram_kb: &validate::WOMBAT_RAM_KB,
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI (53C96)",
                "DAFB II video (1 MB VRAM)",
                "Ethernet (Sonic)",
                "NuBus C-E",
                "ADB",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "centris-610-20",
        name: "Macintosh Centris 610 (20 MHz, 8 MB)",
        model: "centris610",
        hw: Hardware {
            cpu: "68LC040",
            clock_khz: 20_000,
            rom_kb: 1024,
            // 4 MB on the board and two SIMM slots (validate.rs).
            ram_kb: &validate::WOMBAT_610_RAM_KB,
            address_bits: 32,
            fpu: false,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI (53C96)",
                "DAFB II video (1 MB VRAM)",
                "Ethernet (Sonic)",
                "NuBus E (adapter)",
                "ADB",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "quadra-610-25",
        name: "Macintosh Quadra 610 (25 MHz, 8 MB)",
        model: "quadra610",
        hw: Hardware {
            cpu: "68040",
            clock_khz: 25_000,
            rom_kb: 1024,
            // 4 MB on the board and two SIMM slots (validate.rs).
            ram_kb: &validate::WOMBAT_610_RAM_KB,
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI (53C96)",
                "DAFB II video (1 MB VRAM)",
                "Ethernet (Sonic)",
                "NuBus E (adapter)",
                "ADB",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    MachinePreset {
        id: "centris-650-25",
        name: "Macintosh Centris 650 (25 MHz, 8 MB)",
        model: "centris650",
        hw: Hardware {
            cpu: "68040",
            clock_khz: 25_000,
            rom_kb: 1024,
            // 8 MB on the board and four SIMM slots (validate.rs).
            ram_kb: &validate::WOMBAT_RAM_KB,
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (8, 2),
            devices: &[
                "SuperDrive",
                "SCSI (53C96)",
                "DAFB II video (1 MB VRAM)",
                "Ethernet (Sonic)",
                "NuBus C-E",
                "ADB",
            ],
        },
        ram_kb: 8 * MB,
        g4: None,
    },
    // The NuBus Power Macintoshes on the PDM ROM (9FEB69B3): the 6100/60,
    // the 7100/66 (the later 7100/80 has another ROM) and the 8100/80. No
    // disk, as the 8500's.
    MachinePreset {
        id: "pmac-6100-60",
        name: "Power Macintosh 6100/60 (60 MHz, 40 MB, 13-inch display)",
        model: "pm6100",
        hw: Hardware {
            cpu: "601",
            clock_khz: 60_000,
            rom_kb: 4096,
            // (`validate::PM6100_RAM_KB`: the board's 8 MB and one pair of
            // SIMMs.)
            ram_kb: &[8 * MB, 16 * MB, 24 * MB, 40 * MB, 72 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            // No cache card in its slot as shipped.
            l2_kb: 0,
            screen: (640, 480, 8),
            audio: (16, 2),
            devices: &[
                "Curio 53C94 SCSI",
                "On-board video (13-inch display)",
                "AWACS sound",
                "ADB",
                "SCC serial",
            ],
        },
        ram_kb: 40 * MB,
        g4: None,
    },
    MachinePreset {
        id: "pmac-7100-66",
        name: "Power Macintosh 7100/66 (66 MHz, 40 MB, 13-inch display)",
        model: "pm7100",
        hw: Hardware {
            cpu: "601",
            clock_khz: 66_000,
            rom_kb: 4096,
            // (`validate::PDM_RAM_KB`: the board's 8 MB and SIMMs.)
            ram_kb: &[16 * MB, 24 * MB, 32 * MB, 40 * MB, 72 * MB, 128 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 256,
            screen: (640, 480, 8),
            audio: (16, 2),
            devices: &[
                "Curio 53C94 SCSI",
                "On-board video (13-inch display)",
                "AWACS sound",
                "ADB",
                "SCC serial",
            ],
        },
        ram_kb: 40 * MB,
        g4: None,
    },
    MachinePreset {
        id: "pmac-8100-80",
        name: "Power Macintosh 8100/80 (80 MHz, 40 MB, 13-inch display)",
        model: "pm8100",
        hw: Hardware {
            cpu: "601",
            clock_khz: 80_000,
            rom_kb: 4096,
            // (`validate::PDM_RAM_KB`: the board's 8 MB and SIMMs.)
            ram_kb: &[16 * MB, 24 * MB, 32 * MB, 40 * MB, 72 * MB, 128 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 256,
            screen: (640, 480, 8),
            audio: (16, 2),
            devices: &[
                "Curio 53C94 SCSI",
                "On-board video (13-inch display)",
                "AWACS sound",
                "ADB",
                "SCC serial",
            ],
        },
        ram_kb: 40 * MB,
        g4: None,
    },
    MachinePreset {
        id: "pmac-8500-120",
        name: "Power Macintosh 8500/120 (120 MHz, 64 MB, 13-inch display)",
        model: "pm8500",
        hw: Hardware {
            cpu: "604",
            clock_khz: 120_000,
            rom_kb: 4096,
            // (`validate::PM8500_RAM_KB`.)
            ram_kb: &[
                16 * MB,
                32 * MB,
                64 * MB,
                128 * MB,
                256 * MB,
                512 * MB,
                1024 * MB,
            ],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 256,
            screen: (640, 480, 8),
            audio: (16, 2),
            devices: &[
                "MESH SCSI (internal)",
                "53C94 SCSI (external)",
                "Control video (2 MB VRAM)",
                "AWACS sound",
                "ADB",
            ],
        },
        ram_kb: 64 * MB,
        g4: None,
    },
    MachinePreset {
        id: "g3-beige-desktop",
        name: "Power Macintosh G3 Desktop (64 MB, DDC monitor, Ethernet)",
        model: "g3beige",
        hw: Hardware {
            cpu: "750",
            // Nominal: the G3's clock is not set by the emulator.
            clock_khz: 266_000,
            rom_kb: 4096,
            ram_kb: &[32 * MB, 64 * MB, 128 * MB, 256 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 512,
            screen: (640, 480, 8),
            audio: (16, 2),
            devices: &[
                "ATA hard disk",
                "ATAPI CD-ROM",
                "Floppy (MFM)",
                "ATI Rage II+ (DDC, up to 1600x1200)",
                "Screamer sound",
                "BMAC Ethernet (NAT)",
                "ADB",
            ],
        },
        ram_kb: 64 * MB,
        g4: None,
    },
    MachinePreset {
        id: "g3-blue-white",
        name: "Power Macintosh G3 Blue & White (128 MB, Rage 128 card)",
        model: "g3bw",
        hw: Hardware {
            cpu: "750",
            // Nominal (the machine shipped at 300 to 450 MHz): the G3's
            // clock is not set by the emulator.
            clock_khz: 350_000,
            rom_kb: 1024,
            ram_kb: &[64 * MB, 128 * MB, 256 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 1024,
            screen: (640, 480, 8),
            audio: (16, 2),
            devices: &[
                "ATA hard disk (Paddington's ATA bus)",
                "ATAPI CD-ROM",
                "ATI Rage 128 card in the 66 MHz PCI slot (DDC)",
                "Burgundy sound",
                "BMAC+ Ethernet (NAT)",
                "ADB",
                "USB (OHCI)",
            ],
        },
        ram_kb: 128 * MB,
        g4: None,
    },
    MachinePreset {
        id: "g4-pci",
        name: "Power Macintosh G4/400 (PCI Graphics, 128 MB)",
        model: "g4yikes",
        hw: Hardware {
            cpu: "7400",
            // Nominal (the machine shipped at 350 and 400 MHz): the
            // clock is not set by the emulator.
            clock_khz: 400_000,
            rom_kb: 1024,
            ram_kb: &[64 * MB, 128 * MB, 256 * MB],
            address_bits: 32,
            fpu: true,
            mmu: true,
            color_quickdraw: true,
            l2_kb: 1024,
            screen: (640, 480, 8),
            audio: (16, 2),
            devices: &[
                "Ultra ATA hard disk (CMD646)",
                "ATAPI CD-ROM",
                "ATI Rage 128 card in the 66 MHz PCI slot (DDC)",
                "Burgundy sound",
                "BMAC+ Ethernet (NAT)",
                "ADB",
                "USB (OHCI)",
            ],
        },
        ram_kb: 128 * MB,
        g4: None,
    },
    MachinePreset {
        id: "g4-sawtooth-450",
        name: "Power Macintosh G4/450 (AGP Graphics, 128 MB)",
        model: "g4sawtooth",
        hw: g4("7400", 450, G4_DEVICES),
        ram_kb: 128 * MB,
        g4: Some("g4-sawtooth-450"),
    },
    MachinePreset {
        id: "g4-sawtooth-500-max",
        name: "Power Macintosh G4/500 (AGP Graphics, 512 MB, two hard disks)",
        model: "g4sawtooth",
        hw: g4(
            "7400",
            500,
            &[
                "ATA hard disk",
                "ATA hard disk (slave)",
                "ATAPI CD-ROM",
                "Rage 128",
                "Screamer sound",
                "USB keyboard and mouse",
            ],
        ),
        ram_kb: 512 * MB,
        g4: Some("g4-sawtooth-500-max"),
    },
    MachinePreset {
        id: "g4-sawtooth-350-min",
        name: "Power Macintosh G4/350 (AGP Graphics, 64 MB, CD only)",
        model: "g4sawtooth",
        hw: g4(
            "7400",
            350,
            &[
                "ATAPI CD-ROM",
                "Rage 128",
                "Screamer sound",
                "USB keyboard and mouse",
            ],
        ),
        ram_kb: 64 * MB,
        g4: Some("g4-sawtooth-350-min"),
    },
    MachinePreset {
        id: "g4-sawtooth-750-compat",
        name: "Power Macintosh G4 board with a G3 (750) card, 400 MHz",
        model: "g4sawtooth",
        hw: g4("750", 400, G4_DEVICES),
        ram_kb: 128 * MB,
        g4: Some("g4-sawtooth-750-compat"),
    },
];

#[cfg(test)]
pub fn preset(id: &str) -> Option<&'static MachinePreset> {
    PRESETS.iter().find(|p| p.id == id)
}

impl MachinePreset {
    /// The model is emulated.
    pub fn available(&self) -> bool {
        config::model_info(self.model).is_some_and(|m| m.available)
    }

    /// The systems the model starts.
    #[cfg(test)]
    pub fn os(&self) -> Option<OsRange> {
        compat::os_range(self.model)
    }

    /// The profile this preset stands for. No media are named: insert a
    /// disk or CD image from the menus (the G4 presets keep their drive
    /// wiring in `g4_preset`).
    pub fn profile(&self) -> Profile {
        let info = config::model_info(self.model).expect("a known model");
        let mut p = config::model_profile(info);
        p.name = self.name.into();
        p.ram_kb = self.ram_kb;
        p.scsi_hd = None;
        p.fpu = self.hw.fpu;
        let (w, h, depth) = self.hw.screen;
        if depth > 1 {
            p.video = VideoCfg {
                width: w,
                height: h,
                depth,
                ..p.video
            };
        } else {
            p.video = VideoCfg::default();
        }
        match self.model {
            "g3beige" => {
                p.network = NetworkCfg {
                    ethernet: true,
                    ..NetworkCfg::default()
                };
            }
            "g4sawtooth" => {
                p.rom = Some(ppc_g4::presets::ROM_FILE.into());
                p.g4_preset = self.g4.unwrap_or_default().into();
                p.cpu_mhz = self.hw.clock_khz / 1000;
                p.cpu_card = if self.hw.cpu == "750" {
                    "750".into()
                } else {
                    String::new()
                };
            }
            _ => {}
        }
        p
    }
}

/// The profiles seeded into `configs/` (only the models that run).
pub fn seed_profiles() -> Vec<(&'static str, Profile)> {
    PRESETS
        .iter()
        .filter(|p| p.available())
        .map(|p| {
            let file: &'static str = Box::leak(format!("{}.toml", p.id).into_boxed_str());
            (file, p.profile())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_core::sysver::{BootSystem, Version};

    #[test]
    fn each_preset_has_its_era_s_processor_clock_memory_and_screen() {
        type Row = (&'static str, &'static str, u32, usize, (u32, u32, u8));
        let expect: [Row; 26] = [
            ("mac-se-8", "68000", 7834, 4, (512, 342, 1)),
            ("mac-se30-16", "68030", 15_667, 8, (512, 342, 1)),
            ("mac-iici-25", "68030", 25_000, 8, (640, 480, 8)),
            ("mac-iisi-20", "68030", 20_000, 8, (640, 480, 8)),
            ("mac-classic-ii", "68030", 15_667, 4, (512, 342, 1)),
            ("mac-lc-ii", "68030", 15_667, 4, (640, 480, 8)),
            ("mac-lc-iii", "68030", 25_000, 4, (640, 480, 8)),
            ("quadra-700-25", "68040", 25_000, 8, (640, 480, 8)),
            ("quadra-900-25", "68040", 25_000, 16, (640, 480, 8)),
            ("quadra-950-33", "68040", 33_000, 16, (640, 480, 8)),
            ("quadra-650-33", "68040", 33_000, 8, (640, 480, 8)),
            ("quadra-800-33", "68040", 33_000, 8, (640, 480, 8)),
            ("centris-610-20", "68LC040", 20_000, 8, (640, 480, 8)),
            ("quadra-610-25", "68040", 25_000, 8, (640, 480, 8)),
            ("centris-650-25", "68040", 25_000, 8, (640, 480, 8)),
            ("pmac-6100-60", "601", 60_000, 40, (640, 480, 8)),
            ("pmac-7100-66", "601", 66_000, 40, (640, 480, 8)),
            ("pmac-8100-80", "601", 80_000, 40, (640, 480, 8)),
            ("pmac-8500-120", "604", 120_000, 64, (640, 480, 8)),
            ("g3-beige-desktop", "750", 266_000, 64, (640, 480, 8)),
            ("g3-blue-white", "750", 350_000, 128, (640, 480, 8)),
            ("g4-pci", "7400", 400_000, 128, (640, 480, 8)),
            ("g4-sawtooth-450", "7400", 450_000, 128, (800, 600, 8)),
            ("g4-sawtooth-500-max", "7400", 500_000, 512, (800, 600, 8)),
            ("g4-sawtooth-350-min", "7400", 350_000, 64, (800, 600, 8)),
            ("g4-sawtooth-750-compat", "750", 400_000, 128, (800, 600, 8)),
        ];
        assert_eq!(PRESETS.len(), expect.len());
        for (id, cpu, khz, mb, screen) in expect {
            let p = preset(id).expect(id);
            assert_eq!(
                (p.hw.cpu, p.hw.clock_khz, p.ram_kb / MB, p.hw.screen),
                (cpu, khz, mb, screen),
                "{id}"
            );
            assert!(
                p.hw.ram_kb.contains(&p.ram_kb),
                "{id}: a size the board takes"
            );
            assert!(
                p.hw.ram_kb.windows(2).all(|w| w[0] < w[1]),
                "{id}: sizes in order"
            );
            assert!(p.os().is_some(), "{id}: an OS range");
            let model = config::model_info(p.model).expect("model");
            if p.model != "g4sawtooth" {
                assert_eq!(model.cpu, cpu, "{id}");
            }
        }
    }

    /// The SE FDHD's ceilings: 4 MB on a 24-bit bus, no FPU, no PMMU, no
    /// Color QuickDraw, and System 6.0.3 to 7.5.5.
    #[test]
    fn the_mac_se_8_preset_encodes_the_68000_compact_ceilings() {
        let se = preset("mac-se-8").unwrap();
        let hw = se.hw;
        assert_eq!(hw.max_ram_mb(), 4);
        assert_eq!(hw.ram_kb, &[1024, 2048, 2560, 4096]);
        assert_eq!(se.ram_kb, 4096);
        assert_eq!(hw.address_bits, 24);
        assert!(!hw.fpu && !hw.mmu && !hw.color_quickdraw);
        assert_eq!(
            (hw.rom_kb, hw.screen, hw.audio),
            (256, (512, 342, 1), (8, 1))
        );
        for d in [
            "SWIM 1.44 MB SuperDrive",
            "NCR 5380 SCSI",
            "ADB",
            "SCC serial",
        ] {
            assert!(hw.devices.contains(&d), "{d}");
        }
        let os = se.os().unwrap();
        assert_eq!(
            (os.min, os.max),
            (Version::new(6, 0, 3), Version::new(7, 5, 5))
        );
        let l = validate::limits("sefdhd");
        assert_eq!(
            (l.max_ram_kb, l.fpu, l.max_depth, l.max_res),
            (4096, false, 1, (512, 342))
        );
        assert_eq!(l.ram_kb, hw.ram_kb);
        // The OS guard: 6.0.8, 7.1 and 7.5.5 start; 7.6, 8.1 and 9.2.2 do not.
        for (ok, s) in [
            (true, Version::new(6, 0, 8)),
            (true, Version::new(7, 1, 0)),
            (true, Version::new(7, 5, 5)),
            (false, Version::new(7, 6, 0)),
            (false, Version::new(8, 1, 0)),
            (false, Version::new(9, 2, 2)),
        ] {
            let r = compat::check(se.model, BootSystem::Hfs(s));
            assert_eq!(r.is_ok(), ok, "{s}: {r:?}");
        }
        assert!(
            compat::check(se.model, BootSystem::Hfs(Version::new(7, 6, 0)))
                .unwrap_err()
                .contains("requires a 68030 or later: unsupported on the Macintosh SE FDHD")
        );
    }

    #[test]
    fn the_runnable_presets_make_valid_profiles_and_the_others_refuse_to_boot() {
        for p in &PRESETS {
            let prof = p.profile();
            assert_eq!(
                (prof.model.as_str(), prof.ram_kb),
                (p.model, p.ram_kb),
                "{}",
                p.id
            );
            let issues = validate::check(&prof);
            if p.available() {
                let blockers = validate::config_blockers(&prof);
                assert!(blockers.is_empty(), "{}: {blockers:?}", p.id);
            } else {
                // Blocked in the panel, with what is missing...
                assert!(
                    issues.iter().any(|i| i.text.contains("not emulated yet: ")),
                    "{}: {issues:?}",
                    p.id
                );
                // ...and refused by the machine builder before any ROM is read.
                let err = crate::build_machine(&prof).err().expect("refused");
                assert!(err.contains("is not emulated yet"), "{}: {err}", p.id);
                assert!(config::not_emulated_why(p.model).is_some(), "{}", p.id);
            }
        }
        let names: Vec<&str> = seed_profiles().iter().map(|(f, _)| *f).collect();
        for f in [
            "g4-sawtooth-450.toml",
            "quadra-700-25.toml",
            "quadra-900-25.toml",
            "quadra-950-33.toml",
            "quadra-650-33.toml",
            "quadra-800-33.toml",
            "mac-iici-25.toml",
            "mac-se30-16.toml",
            "mac-iisi-20.toml",
            "mac-classic-ii.toml",
            "mac-lc-iii.toml",
            "g3-beige-desktop.toml",
            "g3-blue-white.toml",
            "mac-se-8.toml",
            "pmac-8500-120.toml",
            "pmac-6100-60.toml",
            "pmac-7100-66.toml",
            "pmac-8100-80.toml",
        ] {
            assert!(names.contains(&f), "{f} seeded");
        }
    }

    #[test]
    fn the_devices_are_wired_as_each_preset_says() {
        let g3 = preset("g3-beige-desktop").unwrap().profile();
        assert!(g3.network.ethernet, "NAT Ethernet");
        assert!(!g3.video.no_ddc, "DDC monitor, modes up to 1600x1200");
        assert_eq!(validate::limits("g3beige").max_res, (1600, 1200));
        // The Blue and White: its screen is the Rage 128 card in the 66 MHz
        // slot (there is no video on the board), its ROM the 1 MB boot ROM,
        // its memory and slots the board's.
        let bw = preset("g3-blue-white").unwrap();
        let p = bw.profile();
        assert!(p.is_g3bw() && !crate::config::g3_onboard_video(&p));
        assert_eq!(
            p.slots.pci.get("J12").map(String::as_str),
            Some("rage128-pci")
        );
        assert_eq!(
            p.rom.as_deref(),
            Some("roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom")
        );
        assert_eq!(bw.hw.rom_kb * 1024, ppc_g3::yosemite::ROM_SIZE);
        assert_eq!(bw.hw.ram_kb, validate::limits("g3bw").ram_kb);
        assert!(p.network.ethernet && !p.video.no_ddc);
        assert!(p.scsi_hd.is_none(), "no media named: mount a disk or CD");
        assert!(bw.hw.devices.contains(&"Burgundy sound"));
        let q = preset("quadra-700-25").unwrap();
        assert!(q.profile().fpu && !q.profile().network.ethernet);
        assert_eq!(q.hw.ram_kb, validate::limits("quadra700").ram_kb);
        assert_eq!(validate::limits("quadra700").nubus, &["D", "E"]);
        let q9 = preset("quadra-900-25").unwrap();
        assert!(q9.profile().fpu && q9.hw.mmu);
        assert_eq!(q9.hw.ram_kb, validate::limits("quadra900").ram_kb);
        assert!(validate::limits("quadra900").ram_kb.contains(&q9.ram_kb));
        assert_eq!(
            validate::limits("quadra900").nubus,
            &["A", "B", "C", "D", "E"]
        );
        // The Quadra 650 and 800: the Wombat board's memory, slots and
        // built-in Ethernet (the Sonic, joined to the host by the NAT).
        for (id, model) in [
            ("quadra-650-33", "quadra650"),
            ("quadra-800-33", "quadra800"),
        ] {
            let q = preset(id).unwrap();
            let p = q.profile();
            assert_eq!(p.model, model);
            assert!(p.fpu && p.network.ethernet && p.slots.nubus.is_empty());
            assert_eq!(q.hw.ram_kb, validate::limits(model).ram_kb);
            assert_eq!(validate::limits(model).nubus, &["C", "D", "E"]);
            assert_eq!(
                p.rom.as_deref(),
                Some("roms/68040/MacQuadra650_F1ACAD13.rom")
            );
            assert!(!validate::blocked(&p), "{id}");
        }
        // The Centris and the 610s: the same ROM, each board's memory and
        // slots, the Centris 610's 68LC040 without an FPU, the preset's
        // clock the board's own.
        for (id, model, fpu, nubus) in [
            ("centris-610-20", "centris610", false, &["E"][..]),
            ("quadra-610-25", "quadra610", true, &["E"][..]),
            ("centris-650-25", "centris650", true, &["C", "D", "E"][..]),
        ] {
            let q = preset(id).unwrap();
            let p = q.profile();
            let w = p.wombat().expect("the Wombat board");
            assert_eq!((p.model.as_str(), p.fpu, q.hw.fpu), (model, fpu, fpu));
            assert_eq!(q.hw.clock_khz * 1000, w.hz(), "{id}");
            assert_eq!(q.hw.ram_kb, validate::limits(model).ram_kb);
            assert!(q.hw.ram_kb.contains(&q.ram_kb), "{id}");
            assert_eq!(validate::limits(model).nubus, nubus);
            assert!(p.network.ethernet && p.slots.nubus.is_empty());
            assert_eq!(
                p.rom.as_deref(),
                Some("roms/68040/MacQuadra650_F1ACAD13.rom")
            );
            assert!(!validate::blocked(&p), "{id}");
        }
        let ci = preset("mac-iici-25").unwrap();
        assert_eq!(validate::limits("iici").nubus, &["C", "D", "E"]);
        assert!(ci.profile().fpu && ci.hw.mmu && ci.hw.color_quickdraw);
        // The Classic II: its board's RAM sizes, no FPU, the built-in
        // 512x342 1-bit screen, no slot and no Ethernet.
        let c2 = preset("mac-classic-ii").unwrap();
        assert_eq!(c2.hw.ram_kb, validate::limits("classicii").ram_kb);
        let p = c2.profile();
        assert!(!p.fpu && !p.network.ethernet && p.slots.nubus.is_empty());
        assert_eq!(p.video, VideoCfg::default());
        // The LC III: its board's RAM sizes, no FPU, the 13-inch monitor.
        let lc = preset("mac-lc-iii").unwrap();
        assert_eq!(lc.hw.ram_kb, validate::limits("lciii").ram_kb);
        let p = lc.profile();
        assert!(!p.fpu && !p.network.ethernet && p.slots.nubus.is_empty());
        assert_eq!((p.video.width, p.video.height), (640, 480));
        // The 7100 and 8100: their board's RAM sizes, the 13-inch
        // display, no floppy drive, no disk.
        for (id, l2, most) in [
            ("pmac-6100-60", 0, 72),
            ("pmac-7100-66", 256, 128),
            ("pmac-8100-80", 256, 128),
        ] {
            let pdm = preset(id).unwrap();
            assert_eq!((pdm.hw.l2_kb, pdm.hw.rom_kb), (l2, 4096), "{id}");
            assert_eq!(pdm.hw.ram_kb, validate::limits(pdm.model).ram_kb, "{id}");
            assert_eq!(pdm.hw.max_ram_mb(), most, "{id}");
            let p = pdm.profile();
            assert_eq!((p.video.width, p.video.height), (640, 480), "{id}");
            assert!(p.floppy1.is_none() && p.scsi_hd.is_none() && !p.network.ethernet);
        }
        // The 8500: its board's RAM sizes, the 13-inch display on 2 MB of
        // video RAM, no floppy drive.
        let p8500 = preset("pmac-8500-120").unwrap();
        assert_eq!(p8500.hw.ram_kb, validate::limits("pm8500").ram_kb);
        let p = p8500.profile();
        assert_eq!(
            (p.video.width, p.video.height, p.video.vram_kb),
            (640, 480, 0)
        );
        assert!(p.floppy1.is_none() && !p.network.ethernet);
        // Each G4 profile names its ppc-g4 preset, and that preset wires the
        // drives, processor card and clock.
        for id in [
            "g4-sawtooth-450",
            "g4-sawtooth-500-max",
            "g4-sawtooth-350-min",
            "g4-sawtooth-750-compat",
        ] {
            let mp = preset(id).unwrap();
            let prof = mp.profile();
            assert_eq!(prof.g4_preset, id);
            assert_eq!(prof.rom.as_deref(), Some(ppc_g4::presets::ROM_FILE));
            let g = ppc_g4::presets::preset(id).unwrap();
            assert_eq!((g.mhz * 1000, g.ram_mb * MB), (mp.hw.clock_khz, mp.ram_kb));
            assert_eq!(g.cpu == ppc_core::CpuModel::Ppc750, mp.hw.cpu == "750");
            assert_eq!(g.hd2, mp.hw.devices.contains(&"ATA hard disk (slave)"));
            assert_eq!(g.hd, mp.hw.devices.contains(&"ATA hard disk"));
            assert!(mp.hw.ram_kb.contains(&mp.ram_kb));
        }
    }
}
