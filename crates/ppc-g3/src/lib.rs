//! The Old World Beige Power Macintosh G3 ("Gossamer"): a PowerPC 750 on a
//! Motorola MPC106 "Grackle" PCI host bridge, an Apple Heathrow Mac I/O
//! controller (interrupt controller, Z8530 SCC, VIA with the Cuda
//! microcontroller, NVRAM), 4 MB of boot ROM at the top of the address space
//! and RAM at 0.
//!
//! What exists: the memory map, Grackle's configuration mechanism (map A
//! and map B) with Heathrow and the on-board ATI video chip behind it, the
//! Heathrow interrupt controller driving the CPU's external interrupt, the
//! SCC (Open Firmware's `ttya`), the VIA with the Cuda microcontroller
//! ([`cuda`]: ADB keyboard and mouse, clock, PRAM, the DIMMs' I2C EEPROMs),
//! NVRAM with Open Firmware's variable block ([`nvram`]), the ATI Rage II+
//! frame buffer ([`ati`]) and a text read-back of the firmware console
//! ([`screen`]). The real Gossamer ROM boots to the Open Firmware `0 >`
//! prompt on the screen or the serial port (`tests/open_firmware.rs`) and
//! into the Mac OS ROM's 68k emulator, which starts the Mac OS from an ATA
//! disk or CD ([`ata`], [`dbdma`]) and plays its sound through the Screamer
//! codec ([`screamer`]), or from a SCSI disk on MESH ([`mesh`]). Not done:
//! SWIM3 (800 KB floppies).
//!
//! # Memory map (CPU physical)
//!
//! | Range | What |
//! |---|---|
//! | `0x0000_0000`.. | RAM (up to 768 MB; default 64 MB) |
//! | `0x8000_0CF8` / `0x8000_0CFC` | Grackle CONFIG_ADDR / CONFIG_DATA, map A |
//! | `0x8000_0000`..`0xFDFF_FFFF` | PCI memory space (the ATI chip's windows, where the firmware assigns them: frame buffer at `0x8200_0000` with ROM 79D68D63) |
//! | `0xF300_0000`..`0xF307_FFFF` | Heathrow (`HEATHROW_BASE`) |
//! | `0xFE00_0000`..`0xFE7F_FFFF` | PCI I/O space (the ATI chip's I/O window, assigned at `0x400`) |
//! | `0xFEC0_0000` / `0xFEE0_0000` | Grackle CONFIG_ADDR / CONFIG_DATA, map B |
//! | `0xFFC0_0000`..`0xFFFF_FFFF` | 4 MB boot ROM (reset vector `0xFFF0_0100`) |
//! | `0xFFE0_0000`.. | (not used) |
//!
//! Heathrow registers (offsets from its base): interrupt bank 1 at `0x10`
//! (event, enable, ack, level) and bank 0 at `0x20`; feature control `0x34` /
//! `0x38`; the sound cell (DAVBus, Screamer codec) at `0x14000` with its
//! DBDMA channels at `0x8800` (output) and `0x8900` (input); SCC at
//! `0x13000` (channel B control `+0x00`, data `+0x10`; channel A control
//! `+0x20`, data `+0x30`); VIA at `0x16000` (register
//! *n* at `+0x200*n`); NVRAM at `0x60000` (one byte every 16 bytes).

use mac_devices::{Scc, Via6522};
use pci::{Card, PciFunction, PciSlots, SlotInfo};

pub mod ati;
pub mod ati2d;
pub mod bmac;
pub use mac_devices::cuda;
pub mod fdc;
pub use mac_devices::mesh;
pub mod nvram;
pub mod nvram_chrp;
pub mod screen;

mod bus;
mod dma;
mod drives;
mod grackle;
mod heathrow;
mod input;
mod interrupts;
mod machine;
mod state;
mod timing;

pub use machine::BeigeG3;

// The I/O cells this machine shares with later Power Macs (KeyLargo has the
// same ones) live in `mac-devices`; the old paths keep working.
pub use mac_devices::ata::{ATA_COMMAND_CYCLES, ATA_STATUS_CYCLES, ATA_STEP_CYCLES};
pub(crate) use mac_devices::bytes;
pub use mac_devices::console::plain_text;
pub use mac_devices::{ata, dbdma, ddc, hid, ohci, pci, screamer, usb_card};

pub const ROM_BASE: u32 = 0xFFC0_0000;
pub const ROM_SIZE: usize = 0x40_0000;
pub const HEATHROW_BASE: u32 = 0xF300_0000;
pub const HEATHROW_SIZE: u32 = 0x8_0000;

fn heathrow_base() -> u32 {
    HEATHROW_BASE
}
pub const GRACKLE_ADDR_B: u32 = 0xFEC0_0000;
pub const GRACKLE_DATA_B: u32 = 0xFEE0_0000;
pub const GRACKLE_ADDR_A: u32 = 0x8000_0CF8;
pub const GRACKLE_DATA_A: u32 = 0x8000_0CFC;
/// PCI device number of Heathrow behind Grackle (AD16).
pub const HEATHROW_DEV: u32 = 16;

/// Which logic board the bus is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Board {
    /// The Beige G3 ("Gossamer"): Heathrow at device 16 of the one PCI bus,
    /// the ATI chip on the board, a 4 MB Old World ROM.
    #[default]
    Gossamer,
    /// The Blue and White G3 ("Yosemite", `PowerMac1,1`): a DEC 21154
    /// bridge at device 13, and behind it, on bus 1, Paddington (the
    /// Heathrow of this board) with the other built-in devices; a 1 MB New
    /// World boot ROM. See [`yosemite`].
    Yosemite,
}

impl Board {
    /// The time base's rate in guest time with [`BeigeG3::set_mips`], in
    /// MHz: [`TIME_BASE_MHZ`] on the Beige G3, [`yosemite::TIME_BASE_MHZ`]
    /// on the Blue and White G3.
    pub fn time_base_mhz(self) -> u32 {
        match self {
            Board::Gossamer => TIME_BASE_MHZ,
            Board::Yosemite => yosemite::TIME_BASE_MHZ,
        }
    }

    /// The fewest instructions a tick of the time base takes with
    /// [`BeigeG3::set_mips`]: one on the Beige G3,
    /// [`yosemite::TIME_BASE_DIV_MIN`] on the Blue and White G3.
    pub fn time_base_div_min(self) -> u32 {
        match self {
            Board::Gossamer => 1,
            Board::Yosemite => yosemite::TIME_BASE_DIV_MIN,
        }
    }
}

/// The Blue and White G3's fixed points.
pub mod yosemite {
    /// The time base's rate in guest time, in MHz. Three things bound it.
    /// Open Firmware 3.1.1 measures the bus clock (four times this) and
    /// reports no more than 140 MHz, so above 35 MHz the Mac OS is told a
    /// slower time base than it has and its clock runs fast. Mac OS 9
    /// appears to keep sixteen VIA clocks (12,533,760 Hz) over the time
    /// base's rate as a 32-bit fraction (inferred from the rates measured
    /// at seven time bases, not read in its code): under that rate the
    /// fraction wraps and its time runs slow (5.4 times at 10 MHz: `Ticks`, the
    /// clock, every timed wait; Mac OS Install never finished "Updating
    /// Apple hard disk drivers"). And the Mac OS X kernel needs
    /// [`TIME_BASE_DIV_MIN`] instructions a tick. A real machine's is
    /// 16.7 or 25 MHz; 14 MHz is nineteen instructions a tick at the 266
    /// MIPS a new machine runs at.
    pub const TIME_BASE_MHZ: u32 = 14;
    /// The fewest instructions a tick of the time base may take. The Mac
    /// OS X kernel (`PE_Determine_Clock_Speeds`) counts the time base over
    /// a loop of 11.25 million instructions and multiplies the count by
    /// `0xBF401675E5D` in 64 bits: over 1.4 million ticks the product
    /// overflows, the kernel takes the bus for 1 MHz and every timeout
    /// comes some hundreds of times early. Nine instructions a tick or
    /// more keep it under (a real machine has about 14). With
    /// [`TIME_BASE_MHZ`] that makes 126 MIPS the slowest rate
    /// [`BeigeG3::set_mips`](crate::BeigeG3::set_mips) gives this board.
    pub const TIME_BASE_DIV_MIN: u32 = 9;
    /// The DEC 21154 PCI-to-PCI bridge, on bus 0.
    pub const BRIDGE_DEV: u32 = 13;
    /// Paddington (`106B:0017`), behind the bridge.
    pub const MAC_IO_DEV: u32 = 5;
    /// Open Firmware's paths to the drives on Paddington's ATA bus (`ide0`,
    /// `ata-3@20000`), as `boot-device` values: the master (the firmware's
    /// `cd` alias) and the slave (`zip`). The machine's own `hd` alias is
    /// the first disk of the Ultra ATA controller ([`BOOT_ULTRA`]). The two
    /// backslashes name the blessed folder; with one the firmware looks in
    /// the root folder, fails, and finds the system by its own search some
    /// five billion instructions later.
    pub const BOOT_MASTER: &str = "/pci/@d/mac-io/ata-3@20000/disk@0:,\\\\:tbxi";
    /// The CD-ROM drive (the master there) by the firmware's own alias. With
    /// [`BOOT_MASTER`], the path the alias stands for, Mac OS 9's CD starts
    /// but Mac OS X 10.2's stops at a prohibitory sign.
    pub const BOOT_CD: &str = "cd:,\\\\:tbxi";
    pub const BOOT_SLAVE: &str = "/pci/@d/mac-io/ata-3@20000/disk@1:,\\\\:tbxi";
    /// The master on the Ultra ATA controller's first bus (the firmware's
    /// `hd` alias, where the machine's own hard disk is).
    pub const BOOT_ULTRA: &str = "/pci/@d/pci-ata@1/ata-4@0/disk@0:,\\\\:tbxi";
    /// The 66 MHz slot (`J12`), on bus 0.
    pub const SLOT_66_DEV: u32 = 16;
    /// The built-in USB controller, behind the bridge, and its interrupt
    /// (the firmware's `interrupt-map`: device 6 is `0x1C`).
    pub const USB: mac_devices::pci::SlotInfo = mac_devices::pci::SlotInfo {
        name: "USB",
        dev: 6,
        irq: 28,
    };
    /// The Ultra ATA controller (a CMD646, `pci-ata@1`), behind the
    /// bridge, and its interrupt.
    pub const ULTRA_ATA: mac_devices::pci::SlotInfo = mac_devices::pci::SlotInfo {
        name: "ATA",
        dev: 1,
        irq: 26,
    };
    /// The boot ROM image: 1 MB at the top of the address space.
    pub const ROM_SIZE: usize = 0x10_0000;
    /// What the Power Mac G4 (PCI Graphics, "Yikes!") is called in the
    /// device tree: this board with a 7400.
    pub const G4_MODEL: &str = "PowerMac1,2";
    /// The `nvramrc` line that names the machine [`G4_MODEL`] in the
    /// device tree (`model`, and the first string of `compatible`), for
    /// the Blue and White G3's firmware running the board as a G4: that
    /// firmware says `PowerMac1,1` (see `BeigeG3::load_g4_rom`). That name
    /// stays, second in `compatible`: Mac OS X's `AudioDeviceTreeUpdater`
    /// goes by it to describe the sound outputs (`sound-objects`), which
    /// this firmware does not and a real G4's must (the updater does not
    /// list `PowerMac1,2`). Without them the volume could not be set.
    pub const G4_NVRAMRC: &str = concat!(
        "dev / \" PowerMac1,2\" encode-string 2dup \" model\" property",
        " \" PowerMac1,1\" encode-string encode+",
        " \" MacRISC\" encode-string encode+",
        " \" Power Macintosh\" encode-string encode+",
        " \" compatible\" property device-end"
    );
    /// How every line of this kind starts, those of earlier versions kept
    /// in a profile's NVRAM too.
    pub const G4_NVRAMRC_START: &str = "dev / \" PowerMac1,2\" encode-string";
}
/// ADB key codes of Command, Option, O and F: held at power-on they make the
/// firmware stop in Open Firmware.
pub const ADB_OPEN_FIRMWARE: [u8; 4] = [0x37, 0x3A, 0x1F, 0x03];
/// PCI device number of the on-board ATI video chip.
pub const ATI_DEV: u32 = 0x12;
/// The three PCI slots: their `AAPL,slot-name`s, the device numbers the
/// firmware's `slot-names` (`0x0000E000`) lists, and the Heathrow
/// interrupts their nodes get (`AAPL,interrupts` 0x17 to 0x19). Read from
/// Open Firmware with dummy cards (`docs/ppc-g3.md`, "Phase 0").
pub const PCI_SLOTS: [SlotInfo; 3] = [
    SlotInfo {
        name: "A1",
        dev: 0x0D,
        irq: 23,
    },
    SlotInfo {
        name: "B1",
        dev: 0x0E,
        irq: 24,
    },
    SlotInfo {
        name: "C1",
        dev: 0x0F,
        irq: 25,
    },
];
/// The Blue and White G3's PCI slots, and the interrupts Open Firmware's
/// `interrupt-map` properties give them: `J12`, the 66 MHz slot the
/// machine's Rage 128 card sits in, is device 16 on bus 0; the three
/// 33 MHz slots are devices 2 to 4 behind the 21154. (No device number
/// here is used on both buses, so [`PciSlots`] keeps one list.)
pub const YOSEMITE_SLOTS: [SlotInfo; 4] = [
    SlotInfo {
        name: "J12",
        dev: 16,
        irq: 22,
    },
    SlotInfo {
        name: "J11",
        dev: 2,
        irq: 23,
    },
    SlotInfo {
        name: "J10",
        dev: 3,
        irq: 24,
    },
    SlotInfo {
        name: "J9",
        dev: 4,
        irq: 25,
    },
];

/// The PCI slots of `board`.
pub fn pci_slots(board: Board) -> &'static [SlotInfo] {
    match board {
        Board::Gossamer => &PCI_SLOTS,
        Board::Yosemite => &YOSEMITE_SLOTS,
    }
}

/// The first of the two ATA buses of the Blue and White G3's Ultra ATA
/// controller, as [`G3Bus::attach_drive`] numbers them.
pub const ULTRA_ATA_CELL: usize = 2;

/// Where the CPU sees PCI I/O space (Grackle address map B).
pub const PCI_IO_BASE: u32 = 0xFE00_0000;
pub const PCI_IO_SIZE: u32 = 0x0080_0000;
/// Board strap registers (bus clock selection).
pub const STRAP_BASE: u32 = 0xFF00_0000;

/// Heathrow interrupt sources (bit numbers of the 64-bit event register).
pub mod irq {
    /// The DBDMA channels of the two ATA cells (`AAPL,interrupts` of the
    /// `ide` nodes: 13 and 2, 14 and 3).
    pub const ATA0_DMA: u32 = 2;
    pub const ATA1_DMA: u32 = 3;
    pub const ATA0: u32 = 13;
    pub const ATA1: u32 = 14;
    pub const SCC_B: u32 = 15;
    pub const SCC_A: u32 = 16;
    pub const VIA: u32 = 18;
    /// The MESH SCSI cell and its DBDMA channel.
    pub const MESH: u32 = 12;
    pub const MESH_DMA: u32 = 0;
    /// The on-board ATI video chip (`AAPL,interrupts` 0x16).
    pub const VIDEO: u32 = 22;
    /// The sound cell (`davbus`: `AAPL,interrupts` 0x11, 8, 9): the codec
    /// and its output and input DBDMA channels.
    pub const SOUND: u32 = 17;
    pub const SOUND_OUT_DMA: u32 = 8;
    pub const SOUND_IN_DMA: u32 = 9;
    /// The serial ports' DBDMA channels: channel A transmit and receive,
    /// channel B transmit and receive (lines 4 to 7).
    pub const SCC_DMA: u32 = 4;
    /// The PC-style floppy controller (`fdc`: `AAPL,interrupts` 0x13, 1)
    /// and its DBDMA channel.
    pub const FDC: u32 = 19;
    pub const FDC_DMA: u32 = 1;
    /// The BMAC Ethernet cell (`AAPL,interrupts` 0x2A) and its transmit
    /// and receive DBDMA channels (0x20, 0x21): Heathrow's second bank.
    pub const BMAC: u32 = 42;
    pub const BMAC_TX_DMA: u32 = 32;
    pub const BMAC_RX_DMA: u32 = 33;
}

/// The floppy drive the Mac OS driver uses: unit 1 of the controller.
pub const FLOPPY_UNIT: usize = 1;

/// Device cycles (7.8336 MHz) in a 60 Hz video frame.
pub const FRAME_CYCLES: u32 = 130_560;

/// Instructions the real machine retires in a second, in millions.
pub const REAL_MIPS: u32 = 266;

/// The time base's rate in guest time with [`BeigeG3::set_mips`] (50 MHz:
/// two instructions a tick at 100 MIPS).
pub const TIME_BASE_MHZ: u32 = 50;

/// How long the processor runs at the real machine's rate after the sound
/// output channel starts, in device cycles: 25 ms, a little more than the
/// two half-buffers (512 frames each at 44,100 Hz) of the Mac OS's output
/// ring. See [`G3Bus::sound_boost`].
pub const SOUND_BOOST_CYCLES: u32 = 195_840;

/// Heathrow offsets of the two ATA cells and of their DBDMA channels.
pub const ATA_BASE: [u32; 2] = [0x20000, 0x21000];
pub const ATA_DMA_BASE: [u32; 2] = [0x8B00, 0x8C00];
/// Heathrow offset of the serial ports' four DBDMA channels (0x100 apart:
/// channel A transmit, A receive, B transmit, B receive).
pub const SCC_DMA_BASE: u32 = 0x8400;

/// Heathrow offsets of the sound cell and of its output and input DBDMA
/// channels.
pub const SOUND_BASE: u32 = 0x14000;
pub const SOUND_DMA_BASE: [u32; 2] = [0x8800, 0x8900];

/// Everything on the bus except the processor.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct G3Bus {
    pub ram: Vec<u8>,
    #[serde(skip)]
    pub rom: Vec<u8>,
    /// Grackle's CONFIG_ADDR as software wrote it (byte-swapped PCI format).
    config_addr: u32,
    host: PciFunction,
    heathrow_cfg: PciFunction,
    /// The logic board.
    #[serde(default)]
    pub board: Board,
    /// The Blue and White G3's PCI-to-PCI bridge (`None` on the Beige G3).
    #[serde(default)]
    pub bridge: Option<mac_devices::pci_bridge::PciBridge>,
    /// Where the I/O cells answer. The Beige G3's Heathrow stays at
    /// [`HEATHROW_BASE`]; the Blue and White G3's Open Firmware moves
    /// Paddington (to `0x8080_0000`), and the cells follow its base
    /// address register.
    #[serde(default = "heathrow_base")]
    pub mio_base: u32,
    /// The on-board video chip (`None` = a machine without a display: Open
    /// Firmware then uses the serial port as its console).
    pub ati: Option<ati::AtiRage>,
    /// Configuration accesses: (device, register, is write, value), capped
    /// (with `trace_io`).
    #[serde(skip)]
    pub pci_log: Vec<(u32, u32, bool, u32)>,
    /// The last writes to the interrupt controller: (offset, value, bank 0
    /// events before, bank 0 levels), with `trace_io` (the `g3` runner's
    /// `IRQLOG`).
    #[serde(skip)]
    pub irq_log: std::collections::VecDeque<(u32, u32, u32, u32)>,
    /// Configuration spaces with nothing behind them, by device number
    /// (diagnostics: what Open Firmware probes and which nodes it builds;
    /// the `g3` runner's `PCIDUMMY`).
    #[serde(skip)]
    pub probe_funcs: Vec<(u32, PciFunction)>,
    /// The cards in the PCI slots ([`PCI_SLOTS`]).
    pub slots: PciSlots,
    /// The slot card window the last card access fell in, tried before
    /// the built-in devices: a 3D card's command stream is millions of
    /// stores to one window. Only a window that shares no address with a
    /// built-in device is kept (`keep_slot_window`); a configuration write
    /// drops it (base address registers and decode enables are the only
    /// things that move a window), and so does the start of every
    /// [`BeigeG3::run`] (cards change between runs).
    #[serde(skip)]
    slot_window: Option<mac_devices::pci::Window>,
    /// Heathrow interrupt controller: [bank0, bank1] events (latched edges
    /// and levels), enables and the current input levels.
    int_event: [u32; 2],
    int_enable: [u32; 2],
    int_level: [u32; 2],
    fcr: [u32; 2],
    /// The board's system register (the halfword at `0xFF00_0004`).
    pub sysreg: u16,
    /// The sound cell at `+0x14000` (DAVBus registers and the Screamer
    /// codec), its output and input DBDMA channels at `+0x8800` and
    /// `+0x8900`, and their interrupt pulses (device cycles left).
    pub screamer: screamer::Screamer,
    pub sound_dma: [dbdma::Channel; 2],
    sound_dma_line: [u32; 2],
    /// The serial ports' DBDMA channels at `+0x8400` to `+0x8700` and
    /// their interrupt pulses.
    pub scc_dma: [dbdma::Channel; 4],
    scc_dma_line: [u32; 4],
    /// Device cycles left during which the processor runs at
    /// [`REAL_MIPS`] although `mips` is lower. The Mac OS starts its
    /// output program and then finishes setting the sound up; the handler
    /// of the first half-buffer interrupt (11.6 ms later) has to open the
    /// program's next gate before the second half ends, or the channel
    /// runs into a STOP and the driver starts over with 23 ms of silence
    /// in the middle of the sound. The real machine makes that deadline;
    /// a processor slowed to what the host interprets in real time does
    /// not, so it gets the real rate for the start of each sound.
    pub sound_boost: u32,
    pub scc: Scc,
    pub via: Via6522,
    pub cuda: cuda::Cuda,
    /// The two ATA channels (`ide@20000`: the internal hard disk,
    /// `ide@21000`: the CD-ROM drive) and their DBDMA channels.
    pub ata: [ata::AtaChannel; 2],
    pub ata_dma: [dbdma::Channel; 2],
    /// Device cycles into the current video frame, and frames so far.
    frame_accum: u32,
    pub frames: u64,
    /// The DBDMA channels' interrupt pulses: device cycles left.
    ata_dma_line: [u32; 2],
    /// Device cycles until a cell's drive is done with what it was given:
    /// until then its DBDMA channel moves nothing and its interrupt does
    /// not reach Heathrow. A real drive takes a fraction of a millisecond
    /// at the very least; with none at all the interrupt arrived on the
    /// instruction after the one that wrote the command register, before
    /// the code that issued the command had returned to whoever waits for
    /// it. The Mac OS's virtual memory pager, which reads its pages with
    /// interrupts handled as they come, lost track of its page-ins that
    /// way and ended every start-up with virtual memory on in a bus error.
    pub ata_busy: [u32; 2],
    /// The drives' interrupt lines as last seen (to time a new assertion).
    ata_line: [bool; 2],
    /// The access being handled is the host's (not time passing): a new
    /// interrupt it causes comes a step later.
    ata_step: [bool; 2],
    /// The MESH SCSI cell at `+0x10000`, its DBDMA channel at `+0x8000`
    /// and the targets on its bus (the chip model of `scsi` is not used,
    /// only its disks and CD-ROM drives).
    pub mesh: mesh::Mesh,
    pub mesh_dma: dbdma::Channel,
    /// The floppy controller at `+0x15000` (registers 16 bytes apart) and
    /// its DBDMA channel at `+0x8100`, with the channel's interrupt pulse.
    pub fdc: fdc::Fdc,
    pub fdc_dma: dbdma::Channel,
    fdc_dma_line: u32,
    /// The BMAC Ethernet controller at `+0x11000` and its transmit and
    /// receive DBDMA channels at `+0x8200` / `+0x8300`, with their pulses.
    pub bmac: bmac::Bmac,
    pub bmac_dma: [dbdma::Channel; 2],
    bmac_dma_line: [u32; 2],
    /// Interrupts raised by the BMAC's transmit and receive channels
    /// (diagnostics).
    #[serde(skip)]
    pub bmac_irqs: [u64; 2],
    /// A DBDMA channel may have written RAM since the machine last looked
    /// (set where channels run or take register writes; the machine then
    /// collects their write lists for the processor's instruction cache).
    #[serde(skip)]
    pub dma_maybe: bool,
    mesh_dma_line: u32,
    pub scsi: mac_devices::Ncr5380,
    /// Accesses to the ATA cells and their DBDMA channels (`'R'`/`'W'`,
    /// Heathrow offset, value), the last 4000 (with `trace_io`).
    #[serde(skip)]
    pub ata_log: Vec<(char, u32, u32)>,
    pub nvram: Vec<u8>,
    /// The start-up disk chosen from outside ([`nvram::startup_record_for_ata`],
    /// [`nvram::startup_record_for_scsi`]), put into the extended PRAM when
    /// the ROM reads its record there ([`G3Bus::read_nvram`]).
    #[serde(skip)]
    pub startup_record: Option<[u8; 4]>,
    /// Bytes the guest wrote to SCC channel A (the Open Firmware console).
    pub console: Vec<u8>,
    scc_accum: u64,
    /// Instructions the processor retires in a guest second, in millions
    /// (default 266, a 266 MHz G3). A frontend lowers it to what the host
    /// can interpret in real time: the timers, the 60 Hz frame and the
    /// clock then keep real time and the guest just computes more slowly.
    pub mips: u32,
    /// Bytes waiting to be typed into SCC channel A (the chip's receive
    /// FIFO holds three, so they are fed one at a time as the guest reads).
    pub serial_in: std::collections::VecDeque<u8>,
    /// A fed byte the guest has not read yet.
    serial_outstanding: Option<u8>,
    /// Cycles since the guest last read or wrote a console byte: the next
    /// byte is typed only into a quiet line (Open Firmware keeps a 16-byte
    /// type-ahead ring that a faster typist overruns while it echoes).
    serial_quiet: u32,
    /// Accesses nothing answered (diagnostics, capped).
    #[serde(skip)]
    pub unmapped: Vec<(u32, bool)>,
    /// When set, count device accesses by (physical address, is write).
    #[serde(skip)]
    pub trace_io: bool,
    #[serde(skip)]
    pub io_counts: std::collections::BTreeMap<(u32, bool), u64>,
    /// VIA register accesses (`'R'`/`'W'`, register, value), the last 400 (with `trace_io`).
    #[serde(skip)]
    pub via_log: Vec<(char, u8, u8)>,
    /// Writes to the host bridge's registers: (register, value), capped.
    #[serde(skip)]
    pub grackle_log: Vec<(u32, u32)>,
}

impl G3Bus {
    pub fn new(ram_mb: usize) -> G3Bus {
        G3Bus::for_board(Board::Gossamer, ram_mb)
    }

    /// The bus of `board` with `ram_mb` of memory.
    pub fn for_board(board: Board, ram_mb: usize) -> G3Bus {
        let mut bus = G3Bus::gossamer(ram_mb);
        if board == Board::Yosemite {
            bus.board = board;
            // Paddington in Heathrow's place, behind the bridge.
            let mut mio = PciFunction::new(0x106B, 0x0017, 0xFF_0000, 0);
            mio.set_bar(0, HEATHROW_SIZE, 0);
            mio.cfg[0x10..0x14].copy_from_slice(&HEATHROW_BASE.to_le_bytes());
            bus.heathrow_cfg = mio;
            bus.bridge = Some(mac_devices::pci_bridge::PciBridge::dec21154());
            // No video chip on the board: the Rage 128 is a card.
            bus.ati = None;
            bus.cuda.i2c_errors = true;
            // The codec is a Burgundy.
            bus.screamer = screamer::Screamer::burgundy();
            // The USB controller is on the board.
            if let Some(usb) = Card::by_name("usb") {
                bus.slots.insert(yosemite::USB, usb);
            }
            // So is the Ultra ATA controller.
            bus.slots
                .insert(yosemite::ULTRA_ATA, Card::Ata(Box::default()));
        }
        bus
    }

    fn gossamer(ram_mb: usize) -> G3Bus {
        let mut host = PciFunction::new(0x1057, 0x0002, 0x06_0000, 0x40);
        host.cfg[0x04] = 0x06; // memory + bus master enabled
        let mut heathrow_cfg = PciFunction::new(0x106B, 0x0010, 0xFF_0000, 1);
        heathrow_cfg.set_bar(0, HEATHROW_SIZE, 0);
        heathrow_cfg.cfg[0x10..0x14].copy_from_slice(&HEATHROW_BASE.to_le_bytes());
        let ram_mb = ram_mb.clamp(1, 768);
        let mut cuda = cuda::Cuda::new();
        // The RAM as DIMMs: the largest power of two that fits, in up to three slots.
        let mut left = ram_mb as u32;
        for dimm in cuda.dimms.iter_mut().take(3) {
            if left == 0 {
                break;
            }
            let mb = (1u32 << left.ilog2()).min(256);
            *dimm = Some(cuda::spd_for_mb(mb));
            left -= mb;
        }
        G3Bus {
            ram: vec![0; ram_mb << 20],
            rom: vec![0xFF; ROM_SIZE],
            config_addr: 0,
            host,
            heathrow_cfg,
            board: Board::Gossamer,
            bridge: None,
            mio_base: HEATHROW_BASE,
            ati: Some(ati::AtiRage::new(2)),
            pci_log: Vec::new(),
            irq_log: Default::default(),
            int_event: [0; 2],
            int_enable: [0; 2],
            int_level: [0; 2],
            fcr: [0; 2],
            sysreg: 0x0004,
            screamer: screamer::Screamer::new(),
            sound_dma: [dbdma::Channel::new(), dbdma::Channel::new()],
            sound_dma_line: [0; 2],
            scc_dma: std::array::from_fn(|_| dbdma::Channel::new()),
            scc_dma_line: [0; 4],
            sound_boost: 0,
            scc: Scc::new(),
            via: Via6522::new(),
            cuda,
            ata: [ata::AtaChannel::new(), ata::AtaChannel::new()],
            ata_dma: [dbdma::Channel::new(), dbdma::Channel::new()],
            frame_accum: 0,
            frames: 0,
            ata_dma_line: [0; 2],
            ata_busy: [0; 2],
            ata_line: [false; 2],
            ata_step: [false; 2],
            mesh: mesh::Mesh::new(),
            mesh_dma: dbdma::Channel::new(),
            fdc: fdc::Fdc::new(),
            fdc_dma: dbdma::Channel::new(),
            fdc_dma_line: 0,
            bmac: bmac::Bmac::new(bmac::DEFAULT_MAC),
            bmac_dma: std::array::from_fn(|_| dbdma::Channel::new()),
            bmac_dma_line: [0; 2],
            bmac_irqs: [0; 2],
            dma_maybe: false,
            mesh_dma_line: 0,
            scsi: mac_devices::Ncr5380::default(),
            ata_log: Vec::new(),
            nvram: vec![0; 8192],
            startup_record: None,
            console: Vec::new(),
            scc_accum: 0,
            mips: 266,
            serial_in: std::collections::VecDeque::new(),
            serial_outstanding: None,
            serial_quiet: 0,
            unmapped: Vec::new(),
            grackle_log: Vec::new(),
            probe_funcs: Vec::new(),
            slot_window: None,
            slots: PciSlots {
                io_base: Some(PCI_IO_BASE),
                ..PciSlots::new()
            },
            trace_io: false,
            io_counts: std::collections::BTreeMap::new(),
            via_log: Vec::new(),
        }
    }

    /// The MPC106's 256 configuration bytes (diagnostics).
    pub fn grackle_regs(&self) -> &[u8; 256] {
        &self.host.cfg
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_macos;
#[cfg(test)]
mod tests_scsi;
