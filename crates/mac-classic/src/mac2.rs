//! Macintosh IIci: 68030 + 68882 at 25 MHz, 32-bit physical map, VIA1, RBV
//! (VIA2 + video), SCC, NCR 5380, ASC, ADB and an on-board colour display.
//!
//! Physical map (32-bit): RAM at $0000_0000 (the ROM is overlaid there at
//! reset), ROM at $4000_0000, I/O at $50F0_0000, NuBus super slots at
//! $s000_0000 and standard slots at $Fs00_0000 (slots 9-E; slot $D is the
//! built-in video).

use crate::media68k::{FloppyBay, Guest68k};
use mac_core::colorfb::{default_clut, Clut, ColorFrame, Depth};
use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_cpu_68k::fpu::Fpu;
use mac_cpu_68k::{Bus, Cpu, Variant};
use mac_devices::asc::Asc;
use mac_devices::egret::PowerRequest;
use mac_devices::nubus::NubusSlots;
use mac_devices::via6522::{IRQ_CA1, IRQ_CA2, IRQ_CB1};
use mac_devices::{AdbTransceiver, Iwm, Ncr5380, Rtc, Scc, Via6522};

const STATE_MAGIC: &[u8; 8] = b"IICISAV\x06";

/// Cheap identity of a ROM image.
fn rom_sum(rom: &[u8]) -> u32 {
    rom.iter().enumerate().fold(rom.len() as u32, |a, (i, &b)| {
        a.rotate_left(5) ^ u32::from(b).wrapping_add(i as u32)
    })
}

/// The `.Sony` driver drive numbers for the internal and external floppy.
const INT_DRIVE: u16 = 1;
const EXT_DRIVE: u16 = 2;
/// Bodies of the ROM driver Prime and Control (24-bit logical addresses,
/// where the 24-bit-mode OS runs the ROM) and the common completion path
/// that takes D0 as the result: each entry stub in the driver header is a
/// patch vector, and the body starts 6 bytes after it.
#[derive(Clone, Copy)]
struct SonyHooks {
    /// The ROM (its checksum, the first long) the addresses belong to.
    rom: u32,
    prime: u32,
    control: u32,
    epilogue: u32,
}

/// The `.Sony` hook addresses of each ROM: the IIci's (`368CADFE`), and
/// the SE/30's, IIx's and IIcx's (`97221136`, the driver at `$82_D72C`),
/// whose Prime, Control and completion code are the IIci's byte for byte;
/// the IIsi's ROM has that code at the IIci's addresses.
const SONY_HOOKS: [SonyHooks; 6] = [
    SonyHooks {
        rom: 0x368C_ADFE,
        prime: 0x86_CE9A,
        control: 0x86_CBC0,
        epilogue: 0x86_CF56,
    },
    SonyHooks {
        rom: 0x9722_1136,
        prime: 0x82_DB7C,
        control: 0x82_D8F8,
        epilogue: 0x82_DC2E,
    },
    SonyHooks {
        rom: IISI_ROM,
        prime: 0x86_CE9A,
        control: 0x86_CBC0,
        epilogue: 0x86_CF56,
    },
    // The Classic II's ROM has the same code at the same offsets; its ROM
    // is at `$A0_0000` in the 24-bit map (`Board::rom24`).
    SonyHooks {
        rom: CLASSIC_II_ROM,
        prime: 0x86_CE9A,
        control: 0x86_CBC0,
        epilogue: 0x86_CF56,
    },
    // The LC II's ROM has it at the Classic II's offsets.
    SonyHooks {
        rom: LC_II_ROM,
        prime: 0x86_CE9A,
        control: 0x86_CBC0,
        epilogue: 0x86_CF56,
    },
    // The LC III's ROM has the Quadra 700's driver, two bytes lower.
    SonyHooks {
        rom: LC_III_ROM,
        prime: 0x86_CE98,
        control: 0x86_CBBE,
        epilogue: 0x86_CF54,
    },
];
/// The LC III's ROM (its checksum).
pub const LC_III_ROM: u32 = 0xECBB_C41C;
/// The IIsi's ROM (its checksum).
const IISI_ROM: u32 = 0x36B7_FB6C;
/// The Classic II's ROM (its checksum).
pub const CLASSIC_II_ROM: u32 = 0x3193_670E;
/// The LC II's ROM (its checksum).
pub const LC_II_ROM: u32 = 0x35C2_8F5F;
/// The IIsi ROM's parameter RAM routine builds a request block and issues
/// the Egret trap (`$A092`) here, as the Quadra 900's does at the same
/// address; see `serve_egret_pram`.
const EGRET_PRAM_TRAP: u32 = 0x4081_524E;
/// The LC III ROM's parameter RAM routine's Egret trap.
const LC_III_EGRET_PRAM_TRAP: u32 = 0x408B_37FA;
/// Frames a requested eject waits for the guest before the disk is forced out.
const EJECT_PATIENCE: u32 = 90;
/// Frames a swapped-out drive stays empty before the new disk goes in.
const SWAP_GAP: u32 = 30;
/// The IIci floppy drive reads 800K disks.
const MAX_FLOPPY: usize = 1_474_560;

/// An item of a folder as the guest's File Manager reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub name: String,
    /// The folder's ID, or the file's number (`ioDirID` on return).
    pub id: u32,
    pub is_dir: bool,
    pub file_type: [u8; 4],
    pub creator: [u8; 4],
    pub data_len: u32,
    pub rsrc_len: u32,
}

/// 25 MHz processor clock.
pub const IICI_HZ: u32 = 25_000_000;
/// The IIsi's processor clock.
pub const IISI_HZ: u32 = 20_000_000;
/// The SE/30's, IIx's and IIcx's 15.6672 MHz processor clock (twice the
/// compact Macs' 7.8336 MHz).
pub const IIX_HZ: u32 = 15_667_200;

/// The logic board: the IIci's (RBV, built-in colour video), or the
/// `97221136` ROM's family, whose glue chip (GLUE) has a discrete VIA2
/// where the IIci has the RBV. The SE/30 has built-in 512x342 video
/// behind slot `$E`; the IIx (slots `$9`-`$E`) and IIcx (`$9`-`$B`) have
/// none and need a video card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Board {
    #[default]
    Iici,
    Se30,
    Iix,
    Iicx,
    /// The IIsi: the IIci's decoder and RBV with Egret in place of the
    /// clock chip and the ADB transceiver, a 68030 at 20 MHz without a
    /// floating-point unit, and one slot (`$9`, a processor direct slot
    /// that takes a NuBus card through an adapter). ROM `36B7FB6C`.
    Iisi,
    /// The Classic II (Performa 200): the Eagle gate array, the V8's
    /// monochrome relative (its RAM controller, VIA1 and the pseudo-VIA at
    /// `$50F2_6000`; a 512x342 1-bit screen read from the board's RAM),
    /// Egret, a 68030 at 15.6672 MHz without a floating-point unit, no
    /// slot. ROM `3193670E` at `$40A0_0000`.
    ClassicII,
    /// The LC III: the Sonora chip (linear RAM from 0, VIA1, the
    /// pseudo-VIA at `$50F2_6000`, built-in colour video from its own 1 MB
    /// of video RAM at `$6000_0000` for monitors up to 832x624), Egret, a
    /// 68030 at 25 MHz without a floating-point unit, a processor direct
    /// slot (not modelled). ROM `ECBBC41C` (1 MB) at `$4000_0000`.
    LcIII,
    /// The LC II: the V8 (the Classic II's decoder, sound and pseudo-VIA)
    /// with its colour video (512 KB of video RAM at `$F4_0000`,
    /// the Ariel palette at `$F2_4000`, monitors up to 640x480), 4 MB on
    /// the board, Egret, a 68030 at 15.6672 MHz without a floating-point
    /// unit, a processor direct slot (not modelled). ROM `35C28F5F`.
    LcII,
}

impl Board {
    /// The machine, for a message.
    fn name(self) -> &'static str {
        match self {
            Board::Iici => "Macintosh IIci",
            Board::Se30 => "Macintosh SE/30",
            Board::Iix => "Macintosh IIx",
            Board::Iicx => "Macintosh IIcx",
            Board::Iisi => "Macintosh IIsi",
            Board::ClassicII => "Macintosh Classic II",
            Board::LcIII => "Macintosh LC III",
            Board::LcII => "Macintosh LC II",
        }
    }

    /// The processor clock.
    pub const fn hz(self) -> u32 {
        match self {
            Board::Iici | Board::LcIII => IICI_HZ,
            Board::Iisi => IISI_HZ,
            // The LC's and LC II's 15.6672 MHz, as the IIx's.
            _ => IIX_HZ,
        }
    }

    /// The RBV (the IIci and IIsi) or a discrete VIA2 (the others).
    pub const fn has_rbv(self) -> bool {
        matches!(self, Board::Iici | Board::Iisi)
    }

    /// Egret (the IIsi, the Classic II) holds the clock and parameter
    /// RAM, bridges the ADB and switches the power, where the others have
    /// a clock chip and an ADB transceiver on VIA1.
    pub const fn has_egret(self) -> bool {
        matches!(
            self,
            Board::Iisi | Board::ClassicII | Board::LcIII | Board::LcII
        )
    }

    /// A floating-point unit on the board (the IIsi's is an option on its
    /// slot's adapter card, the Classic II's and the LC III's an empty
    /// socket).
    pub const fn has_fpu(self) -> bool {
        !matches!(
            self,
            Board::Iisi | Board::ClassicII | Board::LcIII | Board::LcII
        )
    }

    /// The LC III's Sonora: linear RAM, its own video RAM and video.
    pub const fn is_sonora(self) -> bool {
        matches!(self, Board::LcIII)
    }

    /// A pseudo-VIA in the RBV's place and no VIA2 (the V8 family,
    /// Sonora), and the I/O decoded once at `$50F0_0000`.
    pub const fn has_pvia(self) -> bool {
        matches!(self, Board::ClassicII | Board::LcIII | Board::LcII)
    }

    /// The V8 family's decoder (the Classic II's Eagle, the LC's and LC
    /// II's V8): its RAM controller and the pseudo-VIA in the RBV's place,
    /// no VIA2.
    pub const fn is_v8(self) -> bool {
        matches!(self, Board::ClassicII | Board::LcII)
    }

    /// The V8's colour video (the LC II's): its own video RAM at
    /// `$F4_0000`, the Ariel palette, the monitor sense in the pseudo-VIA.
    pub const fn is_v8_color(self) -> bool {
        matches!(self, Board::LcII)
    }

    /// Video RAM of the board's own (the Sonora's, the V8's).
    pub const fn has_vram(self) -> bool {
        self.is_sonora() || self.is_v8_color()
    }

    /// The Ariel palette DAC at `$50F2_4000` (index, data, control), with
    /// the pixel in the high bits of the palette index below 8 bits.
    pub const fn has_ariel(self) -> bool {
        self.is_sonora() || self.is_v8_color()
    }

    /// The V8 family's RAM soldered to the logic board: 4 MB on the LC II,
    /// 2 MB on the Classic II.
    pub const fn v8_board_ram(self) -> usize {
        match self {
            Board::LcII => 2 * V8_BOARD_RAM,
            _ => V8_BOARD_RAM,
        }
    }

    /// The ROM leaves `$0` at the first read of the ROM at its own address
    /// (the IIsi; the V8 family): VIA1 PA4 is no overlay latch there.
    const fn rom_read_ends_overlay(self) -> bool {
        matches!(
            self,
            Board::Iisi | Board::ClassicII | Board::LcIII | Board::LcII
        )
    }

    /// Where the ROM is in the 24-bit map the Mac OS runs in (and the base
    /// of its 32-bit address, `$4000_0000` above): `$80_0000`, or the V8
    /// family's `$A0_0000` (RAM reaches 10 MB there).
    pub const fn rom24(self) -> u32 {
        if self.is_v8() {
            0xA0_0000
        } else {
            0x80_0000
        }
    }

    /// The NuBus slots whose address space reaches a card (the SE/30's
    /// slot `$E` is its built-in video).
    pub const fn slots(self) -> (u8, u8) {
        match self {
            Board::Iici => (0xC, 0xE),
            Board::Iisi => (0x9, 0x9),
            Board::Se30 => (0xE, 0xE),
            Board::Iix => (0x9, 0xE),
            Board::Iicx => (0x9, 0xB),
            // None: the first slot after the last.
            Board::ClassicII | Board::LcIII | Board::LcII => (0xF, 0xE),
        }
    }

    /// The ROM the board runs: 512 KB for the IIci, IIsi and Classic II,
    /// 256 KB for the others.
    pub const fn rom_size(self) -> usize {
        match self {
            Board::Iici | Board::Iisi | Board::ClassicII | Board::LcII => 0x8_0000,
            Board::LcIII => 0x10_0000,
            _ => 0x4_0000,
        }
    }

    /// A slot that this board has.
    pub const fn has_slot(self, slot: u8) -> bool {
        let (first, last) = self.slots();
        slot >= first && slot <= last
    }

    /// The memory sizes the GLUE boards take, in megabytes: bank A alone
    /// (1, 4, 16, 64 MB of 256K, 1M, 4M or 16M SIMMs), both banks filled
    /// alike, or 4 MB with 1 MB in bank B (5 MB). Sizes the ROM's start-up
    /// test accepts (its table at `$4080_3A00` also has 17, 20, 65, 68 and
    /// 80 MB).
    pub const RAM_MB: [u32; 9] = [1, 2, 4, 5, 8, 16, 32, 64, 128];
}

/// Bank A's size for `len` bytes of RAM on a GLUE board: a size the
/// SIMMs make in bank A alone, otherwise half (the two banks alike), or
/// the largest SIMM bank that fits.
pub fn glue_bank_a(len: usize) -> usize {
    const MB: usize = 1 << 20;
    match len / MB {
        1 | 4 | 16 | 64 => len,
        2 | 8 | 32 | 128 => len / 2,
        _ => [64, 16, 4, 1]
            .into_iter()
            .map(|m| m * MB)
            .find(|&a| a <= len)
            .unwrap_or(len.max(1)),
    }
}

/// VIA2 port A bits 6-7 on a GLUE board: the SIMM size in bank A
/// (0 1 MB, 1 4 MB, 2 16 MB, 3 64 MB), which the ROM's start-up test
/// reads to know where bank B begins.
fn glue_ram_bits(bank_a: usize) -> u8 {
    let code = match bank_a >> 20 {
        0..=1 => 0,
        2..=4 => 1,
        5..=16 => 2,
        _ => 3,
    };
    code << 6
}

/// The V8 family's RAM on the logic board (the Classic II's 2 MB): the
/// first bytes of `ram`, the SIMMs after it. (MAME gives the Classic II
/// 4 MB on the board; its ROM's table of configurations, at `$4AC37`,
/// writes `$60`, 2 MB of SIMMs and 2 MB on the board, for 4 MB in all.)
pub const V8_BOARD_RAM: usize = 0x20_0000;

/// The Classic II's memory sizes in megabytes: the board's 2 MB alone, or
/// with a pair of 1, 2 or 4 MB SIMMs (2, 4 or 8 MB more).
pub const CLASSIC_II_RAM_MB: [u32; 4] = [2, 4, 6, 10];

/// The LC II's memory installed, in megabytes: the board's 4 MB alone or
/// with a pair of 1, 2 or 4 MB SIMMs. The V8 reaches 10 MB: with 8 MB of
/// SIMMs it shows only the first 2 MB of the board's RAM, at `$80_0000`
/// (the ROM's table at `$4A8FC` writes `$C0`).
pub const LC_II_RAM_MB: [u32; 4] = [4, 6, 8, 12];

/// The V8's video RAM: 512 KB (the LC II's 256 KB with the 512 KB
/// upgrade), at `$F4_0000`-`$FB_FFFF`. The ROM tells 256 from 512 KB by
/// whether a long written at the base repeats 256 KB above it, and keeps
/// the answer in bits 2-1 of the pseudo-VIA's register 1 (`$04` for
/// 512 KB; routine at `$467C0`).
pub const V8_VRAM: usize = 0x8_0000;

/// The V8's row of pixels in video RAM, whatever the depth: 1,024 bytes
/// with 512 KB (the ROM's sResources `$A2`, `$A3`, `$A6`), 512 with
/// 256 KB.
pub const V8_ROW_BYTES: usize = 1024;

/// Where the V8's video RAM starts in its 24-bit map, and where `decode`
/// puts it (the Sonora's video RAM region).
const V8_VRAM_AT: u32 = 0xF4_0000;

/// The V8's monitors, as the sense lines read in bits 5-3 of the
/// pseudo-VIA's register `$10`; the ROM picks the video sResource from
/// them (code 6 sRsrc `$A6`, 640x480; code 2 sRsrc `$A2`, 512x384).
pub mod v8_monitor {
    /// 12" RGB, 512x384.
    pub const RGB_12: u8 = 2;
    /// 13" RGB, 640x480.
    pub const RGB_13: u8 = 6;

    /// The monitor of `width` x `height` pixels.
    pub fn for_size(width: u32, height: u32) -> Option<u8> {
        match (width, height) {
            (512, 384) => Some(RGB_12),
            (640, 480) => Some(RGB_13),
            _ => None,
        }
    }

    /// The screen of monitor `code`.
    pub fn size(code: u8) -> (u32, u32) {
        match code {
            RGB_12 => (512, 384),
            _ => (640, 480),
        }
    }
}

/// The LC III's memory sizes in megabytes: the board's 4 MB alone, or
/// with a 72-pin SIMM of 2, 4, 8, 16 or 32 MB.
pub const LC_III_RAM_MB: [u32; 6] = [4, 6, 8, 12, 20, 36];

/// The LC III's machine identification long (MAME's `maclc3_map`).
const LC_III_MACHINE_ID: u32 = 0xA55A_0001;

/// Where the Sonora's video registers live in `Rbv::regs` (above the
/// pseudo-VIA's): the mode (bits 4-0 its id, bit 7 blanking), the depth
/// (0-4: 1 to 16 bits), the monitor sense lines the ROM drives (bit 3
/// clear: bits 2-0 driven low), the test bit; and the DAC's control.
const SN_MODE: usize = 0xE0;
const SN_DEPTH: usize = 0xE1;
const SN_MONITOR_ID: usize = 0xE2;
const SN_VTEST: usize = 0xE3;
const SN_DAC_CONTROL: usize = 0xE4;

/// The Sonora's video modes: (mode id, width, height). MAME's
/// `mac_video_sonora_device::modelines`.
const SONORA_MODES: [(u8, u32, u32); 5] = [
    (0x02, 512, 384),
    (0x06, 640, 480),
    (0x01, 640, 870),
    (0x09, 832, 624),
    (0x0B, 640, 480),
];

/// Monitors for the LC III's video, as their sense lines read: a plain code
/// (bits 2-0), or an extended-sense signature (bit 6 set; the pairs b-c,
/// a-c, a-b in bits 5-4, 3-2, 1-0).
pub mod sonora_monitor {
    /// 12" RGB, 512x384.
    pub const RGB_12: u8 = 2;
    /// 13" RGB, 640x480 (the only mode with 16 bits a pixel).
    pub const RGB_13: u8 = 6;
    /// 15" portrait, 640x870, monochrome.
    pub const PORTRAIT: u8 = 1;
    /// 16" RGB, 832x624.
    pub const RGB_16: u8 = 0x40 | 2 << 4 | 3 << 2 | 1;
    /// VGA, 640x480.
    pub const VGA: u8 = 0x40 | 1 << 4 | 1 << 2 | 3;

    /// The monitor whose screen is `w` x `h`.
    pub fn for_size(w: u32, h: u32) -> Option<u8> {
        Some(match (w, h) {
            (512, 384) => RGB_12,
            (640, 480) => RGB_13,
            (640, 870) => PORTRAIT,
            (832, 624) => RGB_16,
            _ => return None,
        })
    }
}

/// Where the Eagle reads its 512x342 1-bit screen: this far into the
/// board's RAM (physical `$9F_9A80`, its image at `$80_0000`), 64 bytes a
/// row (MAME's `eagle_device::screen_update`; the ROM's video record for
/// the Classic II has the same base).
pub const EAGLE_SCREEN: usize = 0x1F_9A80;

/// The Classic II's screen.
pub const EAGLE_W: u32 = 512;
pub const EAGLE_H: u32 = 342;

/// The pseudo-VIA's register 1 on the V8 family: bits 7-6 the SIMM size
/// the ROM found (0 none, 1 2 MB, 2 4 MB, 3 8 MB), bit 5 two megabytes of
/// board RAM. Bit 2 always reads 1.
const PV_CONFIG: usize = 1;

/// Where V8-family RAM byte `a` (a physical address) is in `ram` (`n`
/// bytes: the logic board's, then the SIMMs'), for the RAM configuration
/// `config`. The board's first 2 MB always shows at `$80_0000`; the
/// SIMMs, once configured, start at 0, and the board's RAM (2 MB of it
/// with bit 5) follows the size configured for them, unless that is 8 MB.
/// MAME's `v8_device::ram_size`; the ROM's RAM record has the banks
/// `$0-$80_0000` and `$80_0000-$A0_0000`.
fn v8_ram_index(a: usize, n: usize, config: u8, board_ram: usize) -> Option<usize> {
    let board = board_ram.min(n);
    if (0x80_0000..0xA0_0000).contains(&a) {
        return (a - 0x80_0000 < board).then_some(a - 0x80_0000);
    }
    if a >= 0x80_0000 {
        return None;
    }
    let (simm, simm_at) = (n - board, board);
    let banked = config & 0xC0;
    let simms_on = simm > 0 && banked != 0;
    if banked != 0xC0 {
        // The board's RAM is installed after the SIMMs, over them.
        let at = if simms_on {
            [0, 0x20_0000, 0x40_0000, 0x80_0000][usize::from(banked >> 6)]
        } else {
            0
        };
        let size = if config & 0x20 != 0 {
            board.min(0x20_0000)
        } else {
            board
        };
        if (at..at + size).contains(&a) {
            return Some(a - at);
        }
    }
    (simms_on && a < simm).then_some(simm_at + a)
}

/// The peripherals are timed in 7.8336 MHz units (the VIA/SCC/ADB clock).
const DEV_HZ: u64 = 7_833_600;

const PB_RTC_DATA: u8 = 0x01;
const PB_RTC_CLK: u8 = 0x02;
/// VIA1 PA4 read as an input: the CPU ID bit of the IIci with the parity
/// chip (see `Mac2Bus::reset`).
const PA_CPUID_PARITY: u8 = 0x10;
const PB_RTC_ENB: u8 = 0x04;

/// RBV register file (the VIA2 look-alike plus video control).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Rbv {
    pub regs: Vec<u8>,
    /// Value read from the monitor-sense register ($10).
    pub monitor_sense: u8,
    /// Vertical blanking (RBV register 2 bit 6), driven by the machine's frame timer.
    pub vbl: bool,
    /// VDAC palette (256 RGB entries), the index and which colour comes next.
    pub vdac: Vec<[u8; 3]>,
    pub vdac_index: u8,
    pub vdac_phase: u8,
    pub vdac_written: bool,
    /// Interrupt flags: bit 1 = slot (vertical blank), bit 2 = SCSI, ...
    pub ifr: u8,
    pub ier: u8,
    /// Slot interrupt flags (bit n = slot $9+n) and enables.
    pub sifr: u8,
    pub sier: u8,
}

impl Default for Rbv {
    fn default() -> Self {
        Rbv {
            regs: vec![0; 256],
            // Sense lines 110: the Apple 13" RGB display (640x480). With 000
            // (nothing attached) the ROM leaves the video alone.
            monitor_sense: 0x30,
            vbl: false,
            vdac: vec![[0; 3]; 256],
            vdac_index: 0,
            vdac_phase: 0,
            vdac_written: false,
            ifr: 0,
            ier: 0,
            sifr: 0,
            sier: 0,
        }
    }
}

fn blank_clut() -> Clut {
    [[0; 3]; 256]
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Mac2Bus {
    /// Which logic board (an IIci's state has none: `Board::Iici`).
    #[serde(default)]
    pub board: Board,
    /// The slot interrupt lines last seen on VIA2 port A (boards without
    /// the RBV): CA1 is raised when one goes low.
    #[serde(default)]
    slot_lines: u8,
    /// The ASC's interrupt line last seen (boards without the RBV: it is
    /// VIA2 CB1, raised when the line goes active).
    #[serde(default)]
    asc_line: bool,
    pub ram: Vec<u8>,
    #[serde(skip)]
    pub rom: Vec<u8>,
    pub vram: Vec<u8>,
    pub via: Via6522,
    /// The VIA2 the ROM samples at $50F0_2000 (interrupt flags for slots and SCSI).
    pub via2: Via6522,
    pub rbv: Rbv,
    pub rtc: Rtc,
    pub scc: Scc,
    pub iwm: Iwm,
    pub scsi: Ncr5380,
    pub adb: AdbTransceiver,
    /// The IIsi's Egret (unused on the other boards).
    pub egret: mac_devices::egret::Egret,
    pub asc: Asc,
    /// NuBus cards in slots $C-$E (not part of a save state).
    #[serde(skip)]
    pub nubus: NubusSlots,
    /// Reads of slot space (address, pc), first 4000 (diagnostics).
    #[serde(skip)]
    pub nubus_log: Vec<(u32, u32)>,
    /// A video card is the main display (the on-board video senses no monitor).
    pub card_is_main: bool,
    /// Disks in the internal and external floppy drives (512-byte sectors).
    pub floppy: Option<Vec<u8>>,
    pub floppy2: Option<Vec<u8>>,
    /// RAM offset of logical address 0 (the ROM maps the OS RAM above the
    /// frame buffer); refreshed every frame.
    pub low_base: u32,
    fault: bool,
    /// RESET instructions run (the ROM's at each start, a restart's too).
    #[serde(default)]
    pub resets: u32,
    pub bus_errors: u32,
    pub fault_log: Vec<u32>,
    pub last_fault: u32,
    /// The PC of the first faulting accesses (diagnostics).
    #[serde(skip)]
    pub fault_pcs: Vec<u32>,
    /// ROM overlay at $0: set at reset, follows VIA1 PA4 while that is an output.
    overlay: bool,
    last_pb: u8,
    pub cur_pc: u32,
    /// (pc, address, value, is_write) of I/O accesses, while `io_log_limit` > 0.
    /// The palette as colorfb wants it (rebuilt from `rbv.vdac`).
    #[serde(skip, default = "blank_clut")]
    clut: Clut,
    #[serde(skip)]
    pub io_log: Vec<(u32, u32, u32, bool)>,
    pub io_log_limit: usize,
}

impl Mac2Bus {
    /// The V8 family decodes A31 and A23-A0 only (MAME `maclc.cpp`:
    /// `global_mask(0x80ffffff)`): RAM below `$A0_0000`, the ROM at
    /// `$A0_0000`, the I/O at `$F0_0000`. Gives the address the rest of the
    /// bus knows the same thing by (`$40A0_0000`, `$50F0_0000`); other
    /// boards' addresses pass unchanged.
    #[inline]
    fn decode(&self, a: u32) -> u32 {
        if !self.board.is_v8() {
            return a;
        }
        let a = a & 0x80FF_FFFF;
        match a {
            0..=0x9F_FFFF => a,
            0xA0_0000..=0xAF_FFFF => 0x4000_0000 | a,
            // The V8's video RAM, through `$FB_FFFF` (`$60F4_0000` decodes to
            // itself: `write32` decodes again in `write16`).
            0xF4_0000..=0xFB_FFFF if self.board.is_v8_color() => 0x6000_0000 | a,
            0xF0_0000..=0xFF_FFFF => 0x5000_0000 | a,
            // Nothing answers (no PDS card in a Classic II).
            _ => 0x8000_0000 | a,
        }
    }

    /// What a read of `a` would return, for RAM, ROM and the NuBus cards'
    /// memory only, without a read's side effects: `None` for the devices
    /// and the cards' registers. A debugger's view.
    pub fn peek8(&self, a: u32) -> Option<u8> {
        let a = self.decode(a);
        if self.board.is_v8() && a >> 28 == 0 && self.overlay {
            return Some(self.rom[(a as usize) & (self.rom.len() - 1)]);
        }
        match a >> 28 {
            0 if self.overlay() && (a as usize) < self.rom.len() => Some(self.rom[a as usize]),
            0 => Some(self.ram_index(a).map_or(0, |i| self.ram[i])),
            6 if self.board.has_vram() => Some(self.vram[self.vram_index(a)]),
            4 | 6 => Some(self.rom[(a as usize) & (self.rom.len() - 1)]),
            0xF if (a >> 24) == 0xFB && (a & 0xFF_FFFF) < 0xF0_0000 => {
                Some(self.ram.get((a & 0xFF_FFFF) as usize).copied().unwrap_or(0))
            }
            0x9..=0xF => self.nubus.peek8(a),
            _ => None,
        }
    }

    /// Where physical RAM address `a` (below `$4000_0000`) is in `ram`.
    /// On the IIci only the installed RAM answers. The GLUE decodes bank A
    /// at 0 and bank B after it: bank B repeats over a window as large as
    /// bank A, and the pair repeats above that (the ROM's start-up test
    /// checks both: a write past the top of 8 MB lands at 0).
    #[inline]
    fn ram_index(&self, a: u32) -> Option<usize> {
        let a = a as usize;
        let n = self.ram.len();
        if self.board.is_v8() {
            // While the ROM is at 0 the controller has no RAM mapped
            // (writes are lost); see `v8_ram_index`.
            if self.overlay {
                return None;
            }
            return v8_ram_index(a, n, self.rbv.regs[PV_CONFIG], self.board.v8_board_ram());
        }
        if self.board.is_sonora() && self.overlay {
            // The ROM is at 0 and RAM is not mapped until the switch
            // (MAME's `sonora_device::rom_switch_r`).
            return None;
        }
        if a < n {
            return Some(a);
        }
        if self.board.has_rbv() || self.board.is_sonora() || n == 0 {
            return None;
        }
        let bank_a = glue_bank_a(n);
        let x = a % (2 * bank_a);
        if x < bank_a {
            Some(x)
        } else if n > bank_a {
            Some(bank_a + (x - bank_a) % (n - bank_a))
        } else {
            None
        }
    }

    /// Where video RAM address `a` (region 6) is in `vram`: the Sonora's
    /// 1 MB repeated over `$6xxx_xxxx`; the V8's 512 KB from `$F4_0000`
    /// to `$FB_FFFF` (`$60F4_0000` once decoded).
    #[inline]
    fn vram_index(&self, a: u32) -> usize {
        if self.board.is_v8_color() {
            ((a & 0xFF_FFFF).wrapping_sub(V8_VRAM_AT) as usize) & (V8_VRAM - 1)
        } else {
            (a & 0xF_FFFF) as usize
        }
    }

    /// The IIci's bus.
    pub fn new(rom: Vec<u8>, ram: usize) -> Self {
        Self::new_board(Board::Iici, rom, ram)
    }

    pub fn new_board(board: Board, rom: Vec<u8>, ram: usize) -> Self {
        assert!(
            rom.len() >= board.rom_size() && rom.len().is_power_of_two(),
            "the {board:?}'s ROM is {} KB",
            board.rom_size() / 1024
        );
        let mut b = Mac2Bus {
            board,
            slot_lines: 0,
            asc_line: false,
            ram: vec![0; ram],
            rom,
            vram: vec![0; 0x10_0000],
            via: Via6522::new(),
            via2: Via6522::new(),
            rbv: Rbv::default(),
            rtc: Rtc::with_default_pram(),
            scc: Scc::new(),
            iwm: Iwm::new(),
            scsi: Ncr5380::default(),
            adb: AdbTransceiver::new(),
            egret: mac_devices::egret::Egret::new(),
            asc: if board.is_sonora() {
                Asc::new_sonora(DEV_HZ as u32)
            } else if board.is_v8() {
                Asc::new_v8(DEV_HZ as u32)
            } else {
                Asc::new(DEV_HZ as u32)
            },
            nubus: NubusSlots::new(),
            nubus_log: Vec::new(),
            card_is_main: false,
            floppy: None,
            floppy2: None,
            low_base: 0,
            fault: false,
            resets: 0,
            bus_errors: 0,
            fault_log: Vec::new(),
            last_fault: 0,
            fault_pcs: Vec::new(),
            overlay: true,
            last_pb: 0,
            cur_pc: 0,
            clut: blank_clut(),
            io_log: Vec::new(),
            io_log_limit: 0,
        };
        if board.is_sonora() {
            b.rbv.monitor_sense = sonora_monitor::RGB_13;
        }
        if board.is_v8_color() {
            b.rbv.monitor_sense = v8_monitor::RGB_13;
        }
        b.reset();
        b
    }

    /// Parameter RAM names the start-up screen by slot (`$80`) and spID
    /// (`$81`), and the ROM opens that video sResource. A video card with
    /// monitor settings is one sResource per setting, so when the card is
    /// that screen (or the only one), the spID is made the setting the card
    /// starts with: what a card's PrimaryInit does on real hardware. Done
    /// at a reset (the IIci's ROM reads the two bytes before it scans the
    /// slots) and again when the Slot Manager scans the slot, which is
    /// after the ROM has checked parameter RAM (a first start clears it).
    pub fn name_start_up_screen(&mut self) {
        let Some((slot, card)) = self.nubus.video_card() else {
            return;
        };
        let Some(id) = card.start_id() else {
            return;
        };
        if self.card_is_main || self.rtc.pram[0x80] == slot {
            self.rtc.pram[0x80] = slot;
            self.rtc.pram[0x81] = id;
        }
    }

    pub fn reset(&mut self) {
        self.nubus.reset();
        self.name_start_up_screen();
        self.via.reset();
        // PA4, once the ROM has made it an input (it drives the overlay
        // latch at power-on), is a CPU ID bit: 1 is the IIci with the
        // optional parity chip (PGC), whose System then tests parity
        // checking on every start with valid PRAM, finds no chip answering
        // and says "Parity has been disabled because the parity circuitry
        // is not functioning". This is the plain IIci: 0.
        self.via.pa_in = !PA_CPUID_PARITY;
        if self.board == Board::Iisi {
            // The IIsi's ID (the ROM's product table: mask `$56`, match
            // `$16`): PA6 low, PA4, PA2 and PA1 high.
            self.via.pa_in = !0x40;
        }
        if self.board == Board::ClassicII {
            // The Eagle's port A (MAME's `eagle_device::via_in_a`, `$92`,
            // bit 0 high: no diagnostic mode); the ROM's product record for
            // box 17 matches `$12` under the mask `$56`: PA4 and PA1 high,
            // PA6 and PA2 low.
            self.via.pa_in = 0x93;
        }
        if self.board.is_v8_color() {
            // The V8's port A (MAME's `v8_device::via_in_a`, `$D5`): the
            // ROM's only V8 record, box 13 (the LC; the LC II's ROM has no
            // record of its own), matches `$54` under the mask `$56`: PA6,
            // PA4 and PA2 high, PA1 low.
            self.via.pa_in = 0xD5;
        }
        if self.board.is_sonora() {
            // MAME's `sonora_device::via_in_a`.
            self.via.pa_in = 0x80;
        }
        self.via.pb_in = 0xFF;
        self.via2.pa_in = 0xFF;
        self.via2.pb_in = 0xFF;
        if !self.board.has_rbv() && !self.board.has_pvia() {
            self.via2.pa_in = 0x3F | glue_ram_bits(glue_bank_a(self.ram.len()));
            // The model, which the ROM's start-up code puts in `BoxFlag`
            // ($CB3, 1 IIx, 2 IIcx, 3 SE/30): VIA1 PA6 high on the IIcx and
            // SE/30, VIA2 PB3 high on the IIcx (the IIcx and the Mac II).
            self.via.pa_in = if self.board == Board::Iix {
                !0x40
            } else {
                0xFF
            };
            if self.board != Board::Iicx {
                self.via2.pb_in = !0x08;
            }
        }
        self.via2.reset();
        // The sound chip comes out of reset empty and quiet, its interrupt
        // down (a beep cut off by a restart left FIFO A and the V8's line).
        self.asc.reset();
        self.sync_asc_irq();
        self.slot_lines = 0;
        // The monitor on the built-in video stays what it was: with a
        // display card as the only screen there is none, and a reset that
        // brought one back would start the Mac on the built-in video.
        let monitor_sense = self.rbv.monitor_sense;
        self.rbv = Rbv::default();
        self.rbv.monitor_sense = monitor_sense;
        if self.board.has_pvia() {
            // The pseudo-VIA's slot lines (register 2) are low while
            // asserted: none is.
            self.rbv.regs[2] = 0x7F;
        }
        if self.board.is_sonora() {
            // Blanked, no mode, 1 bit, no sense line driven (MAME's
            // `mac_video_sonora_device::device_reset`).
            self.rbv.regs[SN_MODE] = 0x9F;
            self.rbv.regs[SN_MONITOR_ID] = 8;
        }
        self.overlay = true;
        self.adb = AdbTransceiver::new();
        // (The reset line ends any Egret session; the clock and parameter
        // RAM, in `rtc`, stay.)
        self.egret = mac_devices::egret::Egret::new();
        self.last_pb = self.via.pb_pins();
    }

    /// The palette colorfb indexes: with fewer than 8 bits per pixel the
    /// VDAC sees the pixel in its low bits and ones above them, so pixel
    /// `p` at depth `d` reads entry `(0xFF << d | p) & 0xFF`.
    /// Guest memory through the OS 24-bit logical map: RAM sits `low_base`
    /// bytes above its logical address, the ROM at $800000.
    pub fn l8(&self, a: u32) -> u8 {
        let a = a & 0xFF_FFFF;
        let rom = self.board.rom24();
        if a >= rom {
            return self
                .rom
                .get((a - rom) as usize % self.rom.len())
                .copied()
                .unwrap_or(0);
        }
        self.low_index(a).map_or(0, |i| self.ram[i])
    }

    /// Where 24-bit logical RAM address `a` is in `ram`: `low_base` above
    /// it, through the board's RAM decode on the V8 family.
    fn low_index(&self, a: u32) -> Option<usize> {
        let p = self.low_base.wrapping_add(a);
        if self.board.is_v8() {
            return v8_ram_index(
                p as usize,
                self.ram.len(),
                self.rbv.regs[PV_CONFIG],
                self.board.v8_board_ram(),
            );
        }
        Some(p as usize % self.ram.len().max(1))
    }

    pub fn l16(&self, a: u32) -> u16 {
        u16::from_be_bytes([self.l8(a), self.l8(a + 1)])
    }

    pub fn l32(&self, a: u32) -> u32 {
        u32::from(self.l16(a)) << 16 | u32::from(self.l16(a + 2))
    }

    pub fn w8(&mut self, a: u32, v: u8) {
        let a = a & 0xFF_FFFF;
        if a < self.board.rom24() {
            if let Some(i) = self.low_index(a) {
                self.ram[i] = v;
            }
        }
    }

    pub fn w16(&mut self, a: u32, v: u16) {
        self.w8(a, (v >> 8) as u8);
        self.w8(a + 1, v as u8);
    }

    pub fn w32(&mut self, a: u32, v: u32) {
        self.w16(a, (v >> 16) as u16);
        self.w16(a + 2, v as u16);
    }

    /// A word of guest low memory (logical address, 24-bit).
    fn low16(&self, a: u32) -> u16 {
        if self.board.is_v8() {
            return self.l16(a);
        }
        let i = (self.low_base + (a & 0xFF_FFFF)) as usize;
        self.ram
            .get(i..i + 2)
            .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
    }

    /// The `.Sony` driver's current drive number (word at +18 of its globals,
    /// which low-memory pointer $134 points to).
    pub fn sony_current_drive(&self) -> u16 {
        let g = if self.board.is_v8() {
            self.l32(0x134) & 0xFF_FFFF
        } else {
            let i = (self.low_base + 0x134) as usize;
            let Some(b) = self.ram.get(i..i + 4) else {
                return 0;
            };
            u32::from_be_bytes([b[0], b[1], b[2], b[3]]) & 0xFF_FFFF
        };
        if g < 0x1000 {
            return 0;
        }
        self.low16(g + 18)
    }

    /// What the IWM needs to know from the rest of the machine.
    fn iwm_glue(&mut self) {
        self.iwm.sel = self.via.pa_pins() & 0x20 != 0;
        self.iwm.internal_selected = !self.iwm.drive_line();
        self.iwm.drive = self.sony_current_drive();
    }

    fn rebuild_clut(&mut self) {
        let d = self.video_depth().storage_bits().min(8);
        let ariel = self.board.has_ariel();
        let mono_monitor =
            self.board.is_sonora() && self.rbv.monitor_sense == sonora_monitor::PORTRAIT;
        for p in 0..256usize {
            let idx = if d >= 8 {
                p
            } else if ariel {
                // The Sonora and the V8 put the pixel in the high bits,
                // ones below (MAME's `mac_video_sonora_device` and
                // `v8_device` `screen_update`).
                ((p & ((1 << d) - 1)) << (8 - d) | 0xFF >> d) & 0xFF
            } else {
                (0xFF << d | (p & ((1 << d) - 1))) & 0xFF
            };
            self.clut[p] = self.rbv.vdac[idx];
            if mono_monitor {
                // A monochrome monitor shows one line of the three: the
                // Mac OS puts the grey level in blue and leaves red and
                // green dark (seen on the LC III's portrait monitor).
                let b = self.clut[p][2];
                self.clut[p] = [b, b, b];
            }
        }
    }

    /// The ROM overlay at $0 (see the field).
    pub fn overlay(&self) -> bool {
        self.overlay
    }

    fn sync_via_pins(&mut self) {
        if self.board.has_egret() {
            if std::mem::take(&mut self.via.sr_written) {
                self.egret.sr_written(self.via.sr, self.via.acr);
            }
            self.egret.pb_changed(
                self.via.pb_pins(),
                self.via.acr,
                &mut self.rtc,
                &mut self.adb,
            );
            self.update_adb_int();
            return;
        }
        if std::mem::take(&mut self.via.sr_written) {
            self.adb.sr_pc = self.cur_pc;
            self.adb.sr_written(self.via.sr, self.via.acr);
        }
        self.adb
            .set_state((self.via.pb_pins() >> 4) & 3, self.via.acr);
        self.update_adb_int();
        let pb = self.via.pb_pins();
        if pb != self.last_pb || self.via.ddrb != 0 {
            let enb_low = pb & PB_RTC_ENB == 0;
            self.rtc
                .update(enb_low, pb & PB_RTC_CLK != 0, pb & PB_RTC_DATA != 0);
            self.last_pb = pb;
        }
    }

    /// Pixel depth of the on-board display (RBV register $10, bits 2-0).
    pub fn video_depth(&self) -> Depth {
        if self.board.has_ariel() {
            let reg = if self.board.is_sonora() {
                self.rbv.regs[SN_DEPTH]
            } else {
                self.rbv.regs[0x10]
            };
            return match reg & 7 {
                1 => Depth::Bpp2,
                2 => Depth::Bpp4,
                3 => Depth::Bpp8,
                4 => Depth::Bpp16,
                _ => Depth::Bpp1,
            };
        }
        match self.rbv.regs[0x10] & 7 {
            1 => Depth::Bpp2,
            2 => Depth::Bpp4,
            3 => Depth::Bpp8,
            _ => Depth::Bpp1,
        }
    }

    pub fn update_adb_int(&mut self) {
        let level = if self.board.has_egret() {
            self.egret.treq_high()
        } else {
            self.adb.int_level()
        };
        self.via.pb_in = (self.via.pb_in & !0x08) | if level { 0x08 } else { 0 };
    }

    pub fn advance_adb(&mut self, cycles: u32) {
        let done = if self.board.has_egret() {
            self.egret.poll_adb(cycles, &mut self.adb);
            self.egret.advance(cycles, &self.rtc)
        } else {
            self.adb.advance(cycles)
        };
        if let Some(done) = done {
            if let Some(v) = done.value {
                self.via.sr = v;
            }
            self.via.raise(mac_devices::via6522::IRQ_SR);
            self.update_adb_int();
        }
    }

    /// Interrupt priority level: SCC 4, RBV or VIA2 2, VIA1 1.
    pub fn ipl(&self) -> u8 {
        if self.scc.irq() {
            4
        } else if self.board.has_pvia() && self.pvia_irq()
            || self.board.has_rbv() && self.rbv_irq()
            || self.via2.irq()
        {
            2
        } else {
            u8::from(self.via.irq())
        }
    }

    /// The slot flags of the NuBus cards (bits 3-5 = slots $C-$E) follow the
    /// cards' interrupt lines; bit 6 (built-in video) is latched elsewhere.
    ///
    /// Without the RBV, the lines are VIA2 PA0-PA5 (slots `$9`-`$E`, low
    /// while the card interrupts), and the glue pulls CA1 when any is low:
    /// the interrupt is raised when a line goes low.
    pub fn sync_card_irqs(&mut self) {
        if self.board.has_pvia() {
            return; // no slot
        }
        let lines = self.nubus.irq_lines() & 0x3F;
        if self.board.has_rbv() {
            self.rbv.sifr = (self.rbv.sifr & !0x38) | (lines & 0x38);
            return;
        }
        self.via2.pa_in = (self.via2.pa_in & 0xC0) | (!lines & 0x3F);
        if lines & !self.slot_lines != 0 {
            self.via2.raise(IRQ_CA1);
        }
        self.slot_lines = lines;
    }

    /// The ASC's interrupt to VIA2 CB1 on the boards without the RBV (the
    /// Sound Manager's FIFO playback waits for it).
    pub fn sync_asc_irq(&mut self) {
        if self.board.has_rbv() {
            return;
        }
        if self.board.has_pvia() {
            // The pseudo-VIA's CB1 flag (bit 4 of register 3) follows the
            // ASC's line.
            let line = self.asc.irq();
            if line {
                self.rbv.ifr |= 0x10;
            } else {
                self.rbv.ifr &= !0x10;
            }
            self.asc_line = line;
            return;
        }
        let line = self.asc.irq();
        if line && !self.asc_line {
            self.via2.raise(IRQ_CB1);
        }
        self.asc_line = line;
    }

    /// The V8 family's pseudo-VIA (MAME's `pseudovia_device`): register 2
    /// the slot lines, low while asserted (bit 6 the built-in video's
    /// vertical blanking), register `$12` their enables; register 3 the
    /// flags (bit 1 a slot, 3 SCSI, 4 the ASC), `$13` their enables. The
    /// flags and enables are `rbv.ifr`/`rbv.ier`, the slot enables
    /// `rbv.sier`, the rest in `rbv.regs`.
    fn pvia_flags(&self) -> u8 {
        let slots = !self.rbv.regs[2] & 0x78 & self.rbv.sier;
        (self.rbv.ifr & !0x02) | if slots != 0 { 0x02 } else { 0 }
    }

    fn pvia_irq(&self) -> bool {
        self.pvia_flags() & self.rbv.ier & 0x1B != 0
    }

    fn pvia_read(&mut self, r: u32) -> u8 {
        match r & 0x1F {
            // Bit 2 of the configuration always reads 1.
            1 => self.rbv.regs[PV_CONFIG] | 0x04,
            3 => self.pvia_flags() | if self.pvia_irq() { 0x80 } else { 0 },
            // The V8 reads its monitor's sense lines in bits 5-3; the
            // Eagle reads none (zero).
            0x10 if self.board.is_v8_color() => {
                self.rbv.regs[0x10] & !0x38 | (self.rbv.monitor_sense & 7) << 3
            }
            0x10 => self.rbv.regs[0x10] & !0x38,
            0x12 => self.rbv.sier & 0x7F,
            0x13 => self.rbv.ier & 0x7F,
            r => self.rbv.regs[r as usize],
        }
    }

    fn pvia_write(&mut self, r: u32, v: u8) {
        let set_clear = |reg: &mut u8| {
            if v & 0x80 != 0 {
                *reg |= v & 0x7F;
            } else {
                *reg &= !(v & 0x7F);
            }
        };
        match r & 0x1F {
            // A write to the configuration rearranges RAM (`v8_ram_index`).
            1 => self.rbv.regs[PV_CONFIG] = v,
            // Writing bit 6 ends the vertical blanking interrupt.
            2 => self.rbv.regs[2] |= v & 0x40,
            // Writing ones clears flags (the ASC's follows its line).
            3 => self.rbv.ifr &= !(v & 0x6D),
            0x12 => set_clear(&mut self.rbv.sier),
            0x13 => set_clear(&mut self.rbv.ier),
            // The V8's video configuration: the depth in bits 2-0.
            0x10 => {
                self.rbv.regs[0x10] = v;
                if self.board.is_v8_color() {
                    self.rebuild_clut();
                }
            }
            r => self.rbv.regs[r as usize] = v,
        }
    }

    fn rbv_irq(&self) -> bool {
        self.via2.irq()
            || (self.rbv.ier & 0x02 != 0 && self.rbv.sifr & self.rbv.sier & 0x7F != 0)
            || (self.rbv.ifr & self.rbv.ier & 0x7D != 0)
    }

    fn unmapped(&mut self, a: u32) -> u8 {
        self.bus_errors += 1;
        self.last_fault = a;
        if self.fault_pcs.len() < 64 {
            self.fault_pcs.push(self.cur_pc);
        }
        if self.fault_log.len() < 64 {
            self.fault_log.push(a);
        }
        self.fault = true;
        0
    }

    fn log(&mut self, a: u32, v: u32, w: bool) {
        if self.io_log.len() < self.io_log_limit {
            self.io_log.push((self.cur_pc, a, v, w));
        }
    }

    fn io_read(&mut self, a: u32) -> u8 {
        // The V8 and the Sonora decode their I/O once (the ROM tells them
        // from the IIci's glue by that: `$50F4_1C00` is not VIA1's
        // interrupt enable, nor are `$5010_1C00` and `$50F8_1C00` on the
        // Sonora).
        if self.board.has_pvia() && a & 0x00FC_0000 != 0x00F0_0000 {
            return 0;
        }
        // The glue ignores A18 and above: VIA1 shows up again at $50F4_xxxx.
        let off = a & 0x3_FFFF;
        let v = match off >> 13 {
            0 => {
                let reg = ((off >> 9) & 0xF) as u8;
                if reg == 0 && self.via.ddrb & PB_RTC_DATA == 0 && !self.board.has_egret() {
                    let level = self.rtc.data_out();
                    self.via.pb_in = (self.via.pb_in & !PB_RTC_DATA) | u8::from(level);
                }
                let v = self.via.read(reg);
                self.sync_via_pins();
                v
            }
            2 => {
                let ch = ((off >> 1) & 1) as usize;
                if (off >> 2) & 1 != 0 {
                    self.scc.read_data(ch)
                } else {
                    self.scc.read_ctrl(ch)
                }
            }
            // $50F0_6000: the 5380 with the DRQ handshake (a data access
            // acknowledges the byte; the SCSI Manager's long-word moves and
            // Apple's CD-ROM driver read data here), $50F1_0000 its registers.
            3 => self.scsi.read(((off >> 4) & 7) as u8, true),
            8 => self.scsi.read(((off >> 4) & 7) as u8, off & 0x200 != 0),
            // The pseudo-DMA data port.
            9 => self.scsi.read(((off >> 4) & 7) as u8, true),
            10 => {
                let v = self.asc.read(off & 0x1FFF);
                self.sync_asc_irq();
                v
            }
            11 => {
                self.iwm_glue();
                self.iwm.read(((off >> 9) & 0xF) as u8)
            }
            // VIA2 at $50F0_2000 on the boards without the RBV.
            1 if !self.board.has_rbv() && !self.board.has_pvia() => {
                let v = self.via2.read(((off >> 9) & 0xF) as u8);
                self.sync_card_irqs();
                v
            }
            19 if self.board.has_rbv() => self.rbv_read(off & 0xFF),
            19 if self.board.has_pvia() => self.pvia_read(off & 0xFF),
            12 | 15 => 0,
            18 if self.board.has_ariel() && off & 3 == 2 => self.rbv.regs[SN_DAC_CONTROL],
            20 if self.board.is_sonora() => self.sonora_vctrl_read(off & 7),
            18 => 0,
            _ => 0,
        };
        self.log(a, u32::from(v), false);
        v
    }

    fn io_write(&mut self, a: u32, v: u8) {
        self.log(a, u32::from(v), true);
        if self.board.has_pvia() && a & 0x00FC_0000 != 0x00F0_0000 {
            return; // see `io_read`
        }
        let off = a & 0x3_FFFF;
        match off >> 13 {
            0 => {
                let reg = ((off >> 9) & 0xF) as u8;
                self.via.write(reg, v);
                // The overlay latch follows PA4 while it is an output; with
                // PA4 an input it keeps its state. (The IIsi's is not on
                // PA4: `rom_switch`.)
                if matches!(reg, 1 | 3 | 15)
                    && self.via.ddra & 0x10 != 0
                    && !self.board.rom_read_ends_overlay()
                {
                    self.overlay = self.via.ora & 0x10 != 0;
                }
                // The SE/30's PA6 picks the screen buffer once it is an
                // output: low is the alternate one.
                if self.board == Board::Se30 && matches!(reg, 1 | 3 | 15) {
                    let alt = self.via.ddra & 0x40 != 0 && self.via.ora & 0x40 == 0;
                    if let Some(card) = self.nubus.video_card_mut() {
                        card.set_alt_page(alt);
                    }
                }
                self.sync_via_pins();
            }
            2 => {
                let ch = ((off >> 1) & 1) as usize;
                if (off >> 2) & 1 != 0 {
                    self.scc.write_data(ch, v);
                } else {
                    self.scc.write_ctrl(ch, v);
                }
            }
            3 => self.scsi.write(((off >> 4) & 7) as u8, true, v),
            8 => self.scsi.write(((off >> 4) & 7) as u8, off & 0x200 != 0, v),
            9 => self.scsi.write(((off >> 4) & 7) as u8, true, v),
            10 => {
                self.asc.write(off & 0x1FFF, v);
                self.sync_asc_irq();
            }
            11 => {
                self.iwm_glue();
                self.iwm.write(((off >> 9) & 0xF) as u8, v);
            }
            1 if !self.board.has_rbv() && !self.board.has_pvia() => {
                self.via2.write(((off >> 9) & 0xF) as u8, v);
                self.sync_card_irqs();
            }
            19 if self.board.has_rbv() => self.rbv_write(off & 0xFF, v),
            19 if self.board.has_pvia() => self.pvia_write(off & 0xFF, v),
            12 | 15 => {}
            // The Sonora's DAC: an index at `$50F2_4000`, red, green and
            // blue in turn at `$50F2_4001`, a control register at
            // `$50F2_4002`.
            18 if self.board.has_ariel() => match off & 3 {
                0 => {
                    self.rbv.vdac_index = v;
                    self.rbv.vdac_phase = 0;
                }
                1 => self.vdac_data(v),
                2 => self.rbv.regs[SN_DAC_CONTROL] = v,
                _ => {}
            },
            20 if self.board.is_sonora() => self.sonora_vctrl_write(off & 7, v),
            // The VDAC: $50F2_4000 selects the palette index, $50F2_4004 takes
            // red, green and blue in turn (the index then moves on).
            18 if self.board.has_rbv() => match off & 0x1FFF {
                0 => {
                    self.rbv.vdac_index = v;
                    self.rbv.vdac_phase = 0;
                }
                4 => self.vdac_data(v),
                _ => {}
            },
            _ => {}
        }
    }

    /// A palette component: red, green and blue of the entry the index
    /// names, in turn; the index then moves on.
    fn vdac_data(&mut self, v: u8) {
        let (i, ph) = (
            usize::from(self.rbv.vdac_index),
            usize::from(self.rbv.vdac_phase),
        );
        self.rbv.vdac[i][ph] = v;
        self.rbv.vdac_written = true;
        self.rbv.vdac_phase += 1;
        if self.rbv.vdac_phase == 3 {
            self.rbv.vdac_phase = 0;
            self.rbv.vdac_index = self.rbv.vdac_index.wrapping_add(1);
        }
        self.rebuild_clut();
    }

    /// The Sonora's video mode, if its mode register names one: (width,
    /// height). MAME's `vctrl_w`.
    pub fn sonora_mode(&self) -> Option<(u32, u32)> {
        let id = self.rbv.regs[SN_MODE] & 0x1F;
        SONORA_MODES
            .iter()
            .find(|m| m.0 == id)
            .map(|&(_, w, h)| (w, h))
    }

    /// The Sonora's video control registers at `$50F2_8000`: mode, depth,
    /// the monitor sense lines, the test bit, then the beam position.
    fn sonora_vctrl_read(&self, r: u32) -> u8 {
        match r {
            0 => self.rbv.regs[SN_MODE],
            1 => self.rbv.regs[SN_DEPTH],
            2 => {
                // MAME's `vctrl_r`: undriven lines read the monitor's code;
                // with an extended-sense monitor, a line driven low pulls
                // down the ones the monitor ties to it.
                let id = self.rbv.regs[SN_MONITOR_ID];
                let mon = self.rbv.monitor_sense;
                let bit = |n: u8| (mon >> n) & 1;
                let res = if mon & 0x40 != 0 {
                    let mut res = 7;
                    if id & 0xC == 0 {
                        res &= 4 | bit(5) << 1 | bit(4);
                    }
                    if id & 0xA == 0 {
                        res &= bit(3) << 2 | 2 | bit(2);
                    }
                    if id & 0x9 == 0 {
                        res &= bit(1) << 2 | bit(0) << 1 | 1;
                    }
                    res
                } else if id & 8 == 0 {
                    mon & id & 7
                } else {
                    mon & 7
                };
                id | res << 4
            }
            3 => self.rbv.regs[SN_VTEST],
            _ => 0,
        }
    }

    fn sonora_vctrl_write(&mut self, r: u32, v: u8) {
        match r {
            0 => self.rbv.regs[SN_MODE] = v & 0x9F,
            1 => {
                self.rbv.regs[SN_DEPTH] = v & 7;
                self.rebuild_clut();
            }
            2 => self.rbv.regs[SN_MONITOR_ID] = v & 0xF,
            3 => self.rbv.regs[SN_VTEST] = v & 1,
            _ => {}
        }
    }

    /// The RBV interrupt registers, as the ROM's own level 2 handler reads
    /// them (it ANDs registers $03 and $13): $02/$12 are the slot interrupt
    /// flags and enables (bit 6 = the built-in video's vertical blank), $03/$13
    /// the main flags and enables (bit 1 = "a slot interrupts"). Enables work
    /// like a VIA IER: bit 7 selects set or clear.
    fn rbv_read(&mut self, r: u32) -> u8 {
        match r {
            // The blanking level is what the start-up code polls; the
            // latched flag is what interrupts.
            // Bits 3-5 are the interrupt lines of slots $C-$E, low while a
            // card interrupts (the ROM's slot dispatcher looks for zeros).
            0x02 => {
                (self.rbv.regs[2] & !0x78)
                    | if self.rbv.vbl { 0x40 } else { 0 }
                    | (!self.nubus.irq_lines() & 0x38)
            }
            0x03 => {
                let slot = self.rbv.sifr & self.rbv.sier & 0x7F != 0;
                (self.rbv.ifr & 0x7F) | if slot { 0x02 } else { 0 }
            }
            0x12 => self.rbv.sier | 0x80,
            0x13 => self.rbv.ier | 0x80,
            0x10 => self.rbv.monitor_sense,
            _ => self.rbv.regs[r as usize],
        }
    }

    fn rbv_write(&mut self, r: u32, v: u8) {
        let set_clear = |reg: &mut u8| {
            if v & 0x80 != 0 {
                *reg |= v & 0x7F;
            } else {
                *reg &= !(v & 0x7F);
            }
        };
        match r {
            // Writing a one acknowledges a slot flag.
            0x02 => {
                self.rbv.regs[2] = v;
                self.rbv.sifr &= !(v & 0x7F);
            }
            0x03 => self.rbv.ifr &= !(v & 0x7F),
            // $FF is the ROM's start-up value, not a request to take the
            // video interrupt before the OS has a handler for it.
            // The NuBus slots' enables are taken: a card only interrupts once
            // its driver has installed a handler and switched it on.
            0x12 if v == 0xFF => self.rbv.sier = 0x38,
            0x12 => set_clear(&mut self.rbv.sier),
            0x13 => set_clear(&mut self.rbv.ier),
            _ => {
                self.rbv.regs[r as usize] = v;
                if r == 0x10 {
                    self.rebuild_clut();
                }
            }
        }
    }

    fn read_byte(&mut self, a: u32) -> u8 {
        if self.board.is_v8() && a >> 31 == 1 {
            // Nothing there, and no fault: the ROM sets the stack to 0
            // around its FPU probe, and the probe's exception frame goes
            // below it, to `$80FF_FFxx` once decoded.
            return 0;
        }
        if self.board.is_v8() && a >> 28 == 0 {
            // At reset the ROM answers in all of RAM's space: the ROM's
            // code at `$4080_xxxx` is RAM's `$80_xxxx` to the V8.
            return if self.overlay {
                self.rom[(a as usize) & (self.rom.len() - 1)]
            } else {
                self.ram_index(a).map_or(0, |i| self.ram[i])
            };
        }
        match a >> 28 {
            0..=3 if a < 0x1000_0000 || !self.board.has_rbv() => {
                if self.overlay() && a < 0x1000_0000 && (a as usize) < self.rom.len() {
                    self.rom[a as usize]
                } else if let Some(i) = self.ram_index(a) {
                    self.ram[i]
                } else {
                    0 // no RAM there: the memory controller does not fault
                }
            }
            // The Sonora's video RAM, 1 MB repeated over `$6xxx_xxxx`.
            6 if self.board.has_vram() => self.vram[self.vram_index(a)],
            4 | 6 => self.rom[(a as usize) & (self.rom.len() - 1)],
            5 if self.board.is_sonora() && a >= 0x5FFF_FFFC => {
                LC_III_MACHINE_ID.to_be_bytes()[(a & 3) as usize]
            }
            5 | 7 => self.io_read(a),
            // NuBus standard slot space of the board's slots and their super slots.
            0xF if self.board.has_slot((a >> 24) as u8 & 0xF) && a >> 24 != 0xFF => {
                if self.nubus_log.len() < 4000 {
                    self.nubus_log.push((a, self.cur_pc));
                }
                let v = self.nubus.read8(a);
                // The Slot Manager scanning a slot (it starts at the last
                // byte): after the ROM has checked parameter RAM, which a
                // first start clears.
                if a & 0x00FF_FFFF == 0x00FF_FFFF {
                    self.name_start_up_screen();
                }
                if NubusSlots::is_register(a) {
                    self.sync_card_irqs();
                }
                match v {
                    Some(v) => v,
                    None => self.unmapped(a),
                }
            }
            0x9..=0xE if self.board.has_slot((a >> 28) as u8) => match self.nubus.read8(a) {
                Some(v) => v,
                None => self.unmapped(a),
            },
            // The built-in video: slot $B space is the frame buffer in Bank A RAM.
            0xF if self.board.has_rbv() && (a >> 24) == 0xFB && (a & 0xFF_FFFF) < 0xF0_0000 => {
                self.ram.get((a & 0xFF_FFFF) as usize).copied().unwrap_or(0)
            }
            _ => self.unmapped(a),
        }
    }

    fn write_byte(&mut self, a: u32, v: u8) {
        if self.board.is_v8() && a >> 31 == 1 {
            return; // see `read_byte`
        }
        match a >> 28 {
            0..=3 if a < 0x1000_0000 || !self.board.has_rbv() => {
                if let Some(i) = self.ram_index(a) {
                    self.ram[i] = v;
                }
            }
            6 if self.board.has_vram() => {
                let i = self.vram_index(a);
                self.vram[i] = v;
            }
            4 | 6 => {}
            5 | 7 => self.io_write(a, v),
            0xF if self.board.has_slot((a >> 24) as u8 & 0xF) && a >> 24 != 0xFF => {
                if !self.nubus.write8(a, v) {
                    self.unmapped(a);
                }
                if NubusSlots::is_register(a) {
                    self.sync_card_irqs();
                }
            }
            0x9..=0xE if self.board.has_slot((a >> 28) as u8) => {
                if !self.nubus.write8(a, v) {
                    self.unmapped(a);
                }
            }
            0xF if self.board.has_rbv() && (a >> 24) == 0xFB && (a & 0xFF_FFFF) < 0xF0_0000 => {
                if let Some(b) = self.ram.get_mut((a & 0xFF_FFFF) as usize) {
                    *b = v;
                }
            }
            _ => {
                self.unmapped(a);
            }
        }
    }

    /// The IIsi's overlay: its VIA1 PA4 is an identification input, and the
    /// ROM leaves `$0` on the first read of the ROM at its own address.
    #[inline]
    fn rom_switch(&mut self, a: u32) {
        // On the V8 family only the ROM's own space (`$A0_0000`) is region
        // 4 here (`decode`): `$4080_xxxx` is RAM's space, where the ROM
        // also answers until this switch.
        if self.overlay && a >> 28 == 4 && self.board.rom_read_ends_overlay() {
            self.overlay = false;
            if self.board.is_v8() {
                // The V8's controller maps all the RAM it can at the
                // switch (MAME: `ram_size(0xc0)`); the ROM's sizing then
                // writes the configuration it found.
                self.rbv.regs[PV_CONFIG] = 0xC0;
            }
        }
    }

    /// Plain memory (RAM or ROM) containing `a..a+n`, for the fast paths.
    fn mem(&self, a: u32, n: usize) -> Option<&[u8]> {
        let i = a as usize;
        if self.board.is_v8() && a >> 28 == 0 {
            if self.overlay {
                let m = i & (self.rom.len() - 1);
                return (m + n <= self.rom.len()).then(|| &self.rom[m..m + n]);
            }
            // Within one stretch of the decode (they are megabyte-aligned).
            let lo = self.ram_index(a)?;
            let hi = self.ram_index(a + n as u32 - 1)?;
            return (hi == lo + n - 1).then(|| &self.ram[lo..=hi]);
        }
        match a >> 28 {
            0 if !self.overlay() && i + n <= self.ram.len() => Some(&self.ram[i..i + n]),
            0 if self.overlay() && i + n <= self.rom.len() => Some(&self.rom[i..i + n]),
            6 if self.board.has_vram() => {
                let m = self.vram_index(a);
                (m + n <= self.vram.len()).then(|| &self.vram[m..m + n])
            }
            4 | 6 => {
                let m = i & (self.rom.len() - 1);
                (m + n <= self.rom.len()).then(|| &self.rom[m..m + n])
            }
            _ => None,
        }
    }
}

impl Bus for Mac2Bus {
    fn read8(&mut self, a: u32) -> u8 {
        let a = self.decode(a);
        self.rom_switch(a);
        self.read_byte(a)
    }

    fn read16(&mut self, a: u32) -> u16 {
        let a = self.decode(a);
        self.rom_switch(a);
        if let Some(m) = self.mem(a, 2) {
            return u16::from_be_bytes([m[0], m[1]]);
        }
        if self.board.is_sonora() && a >= 0x5FFF_FFFC {
            return u16::from(self.read_byte(a)) << 8 | u16::from(self.read_byte(a + 1));
        }
        if matches!(a >> 28, 5 | 7) {
            let v = self.read_byte(a);
            return u16::from(v) << 8 | u16::from(v);
        }
        u16::from(self.read_byte(a)) << 8 | u16::from(self.read_byte(a.wrapping_add(1)))
    }

    fn read32(&mut self, a: u32) -> u32 {
        let a = self.decode(a);
        self.rom_switch(a);
        if let Some(m) = self.mem(a, 4) {
            return u32::from_be_bytes([m[0], m[1], m[2], m[3]]);
        }
        if self.board.is_sonora() && a == 0x5FFF_FFFC {
            return LC_III_MACHINE_ID;
        }
        if matches!(a >> 28, 5 | 7) {
            let v = u32::from(self.read_byte(a));
            return v << 24 | v << 16 | v << 8 | v;
        }
        let hi = u32::from(self.read16(a));
        hi << 16 | u32::from(self.read16(a.wrapping_add(2)))
    }

    fn write8(&mut self, a: u32, v: u8) {
        let a = self.decode(a);
        self.write_byte(a, v);
    }

    fn write16(&mut self, a: u32, v: u16) {
        let a = self.decode(a);
        if matches!(a >> 28, 5 | 7) {
            self.write_byte(a, if a & 1 == 0 { (v >> 8) as u8 } else { v as u8 });
            return;
        }
        self.write_byte(a, (v >> 8) as u8);
        self.write_byte(a.wrapping_add(1), v as u8);
    }

    fn write32(&mut self, a: u32, v: u32) {
        let a = self.decode(a);
        if matches!(a >> 28, 5 | 7) {
            self.write_byte(a, (v >> 24) as u8);
            return;
        }
        self.write16(a, (v >> 16) as u16);
        self.write16(a.wrapping_add(2), v as u16);
    }

    fn reset_devices(&mut self) {
        // The ROM's RESET instruction at start-up (also after a restart from
        // the Finder): NuBus cards stop interrupting.
        self.nubus.reset();
        self.name_start_up_screen();
        self.sync_card_irqs();
        self.resets = self.resets.wrapping_add(1);
    }

    fn take_bus_error(&mut self) -> bool {
        std::mem::take(&mut self.fault)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct MacIIci {
    pub cpu: Cpu,
    pub bus: Mac2Bus,
    frame_carry: u32,
    /// Cycles into the current video frame (for the blanking flag).
    frame_pos: u32,
    dev_accum: u64,
    second_accum: u32,
    pub frames: u64,
    audio: Vec<i16>,
    /// A second floppy waiting for the Finder (see `queue_floppy2`).
    pending_floppy2: Option<Vec<u8>>,
    /// How many times the ROM's ADB scan was steered off an empty address
    /// (see `unwedge_adb`; diagnostics, not in save states).
    #[serde(skip)]
    pub adb_unwedged: u32,
    /// A disk for the internal drive waiting for the Finder (see
    /// `queue_floppy`; not in save states).
    #[serde(skip)]
    pending_floppy1: Option<Vec<u8>>,
    /// A drive whose disk is to be ejected at the next event call.
    pending_eject: Option<u16>,
    eject_wait: u32,
    /// SCSI volumes the boot left unmounted: 0 waiting for the Finder,
    /// 1 mount at the next event call, 2 done, 3 restarted (waiting for the
    /// old Finder's name to leave low memory, then 0 again).
    #[serde(default)]
    scsi_mount: u8,
    /// `bus.resets` when last looked at.
    #[serde(default)]
    resets_seen: u32,
    #[serde(default)]
    scsi_mount_wait: u32,
    /// A disk waiting to go into a drive that was just emptied.
    pending_swap: Option<(u8, Vec<u8>, u32)>,
    /// Disks that left a drive (index 0 = internal, 1 = external).
    ejected: [Option<Vec<u8>>; 2],
    /// `.Sony` Control calls seen (drive, csCode), diagnostics.
    #[serde(skip)]
    pub control_log: Vec<(u16, u16)>,
    /// 512-byte sectors moved by the floppy driver: `[drive][read, write]`.
    pub fd_io: [[u64; 2]; 2],
    /// Palette used until the guest programs the VDAC.
    #[serde(skip, default = "blank_clut")]
    default_clut: Clut,
    /// The Mac OS switched the machine off (the IIsi: Egret's power-down
    /// command, the end of Special > Shut Down). Nothing runs until a
    /// reset.
    pub powered_off: bool,
    /// Restarts Egret carried out (the IIsi's Special > Restart).
    pub restarts: u32,
}

impl MacIIci {
    /// The Macintosh IIci.
    pub fn new(rom: Vec<u8>, ram: usize) -> Self {
        Self::new_board(Board::Iici, rom, ram)
    }

    /// A machine of `board`: the IIci, or the SE/30, IIx or IIcx (the
    /// `97221136` ROM).
    pub fn new_board(board: Board, rom: Vec<u8>, ram: usize) -> Self {
        let mut cpu = Cpu::with_variant(Variant::M68030);
        if board.has_fpu() {
            cpu.fpu = Fpu::attached();
        }
        let mut m = MacIIci {
            cpu,
            bus: Mac2Bus::new_board(board, rom, ram),
            frame_carry: 0,
            frame_pos: 0,
            dev_accum: 0,
            second_accum: 0,
            frames: 0,
            audio: Vec::new(),
            pending_floppy2: None,
            adb_unwedged: 0,
            pending_floppy1: None,
            pending_eject: None,
            eject_wait: 0,
            scsi_mount: 0,
            resets_seen: 0,
            scsi_mount_wait: 0,
            pending_swap: None,
            ejected: [None, None],
            control_log: Vec::new(),
            fd_io: [[0; 2]; 2],
            default_clut: default_clut(Depth::Bpp1),
            powered_off: false,
            restarts: 0,
        };
        m.bus.iwm.int_drive = INT_DRIVE;
        m.bus.iwm.ext_drive = EXT_DRIVE;
        m.bus.iwm.ext_present = true;
        if !board.has_rbv() && !board.has_pvia() {
            // No RBV video: the screen is a slot's (the SE/30's built-in
            // video in slot $E, the IIx's or IIcx's card).
            m.bus.card_is_main = true;
            m.bus.iwm.line_selects_drive = true;
        }
        if board == Board::Se30 {
            m.bus
                .nubus
                .install(0xE, Box::new(mac_devices::nubus::VideoCard::se30()));
        }
        m.reset();
        m
    }

    /// The ROM is the one the driver hooks belong to (see
    /// [`crate::media68k::rom_id`]). With any other ROM the driver runs as it is.
    fn hle(&self) -> bool {
        self.sony_hooks().is_some()
    }

    fn sony_hooks(&self) -> Option<SonyHooks> {
        let id = crate::media68k::rom_id(&self.bus.rom);
        SONY_HOOKS.iter().copied().find(|h| h.rom == id)
    }

    /// Whether the floppy driver hooks (HLE) are in force: they are tied to
    /// one ROM, and with any other the driver runs as it is (for the
    /// desktop's debug console).
    pub fn hle_active(&self) -> bool {
        self.hle()
    }

    /// Run one instruction and advance the peripherals.
    pub fn step(&mut self) -> u32 {
        if self.powered_off {
            // Nothing runs; the frames still pass for the frontend.
            return self.frame_cycles();
        }
        self.bus.cur_pc = self.cpu.pc;
        // The hooks' addresses are with the ROM at `$80_0000`; the V8
        // family's is at `$A0_0000` (`Board::rom24`).
        let rom24 = self.bus.board.rom24();
        let pc = self.cpu.pc & 0xFF_FFFF;
        if pc & 0xF0_0000 == rom24 {
            let pc = pc - rom24 + 0x80_0000;
            if let Some(h) = self.sony_hooks() {
                if pc == h.prime && self.sony_serves_drive() {
                    self.serve_sony_prime();
                } else if pc == h.control {
                    self.serve_sony_control();
                }
            }
        }
        if self.scsi_mount == 1 && self.at_event_call() {
            self.scsi_mount = 2;
            self.mount_scsi_volumes();
        }
        if self.pending_eject.is_some() && self.at_event_call() {
            if let Some(drive) = self.pending_eject.take() {
                self.run_eject(drive);
            }
        }
        if self.bus.board.has_egret() && Some(self.cpu.pc) == self.egret_pram_trap() {
            self.serve_egret_pram();
        }
        let c = self.cpu.step(&mut self.bus);
        if self.bus.board.has_egret() {
            match self.bus.egret.take_power_request() {
                Some(PowerRequest::Off) => self.powered_off = true,
                Some(PowerRequest::Restart) => {
                    // Egret pulls the reset line: the processor starts
                    // over at the reset vector; RAM and parameter RAM
                    // keep their contents.
                    self.restarts += 1;
                    Machine::reset(self);
                    return 1;
                }
                None => {}
            }
        }
        let (hz, frame) = (self.bus.board.hz(), self.frame_cycles());
        self.frame_pos = (self.frame_pos + c) % frame;
        self.bus.rbv.vbl = self.frame_pos > frame / 100 * 94;
        self.dev_accum += u64::from(c) * DEV_HZ;
        let d = (self.dev_accum / u64::from(hz)) as u32;
        self.dev_accum %= u64::from(hz);
        if d > 0 {
            self.bus.via.advance(d);
            self.bus.via2.advance(d);
            self.bus.advance_adb(d);
            self.bus.scc.advance(d);
            self.bus.asc.tick(d);
            self.bus.sync_asc_irq();
        }
        self.second_accum += c;
        if self.second_accum >= hz {
            self.second_accum -= hz;
            self.bus.rtc.tick_second();
            if self.bus.board.has_egret() {
                // Egret's one-second packet carries the tick.
                self.bus.egret.second();
            } else {
                self.bus.via.raise(IRQ_CA2);
            }
        }
        self.cpu.set_ipl(self.bus.ipl());
        c
    }

    /// A byte of RAM at a logical address, through the processor's MMU.
    fn ram_at(&mut self, a: u32) -> Option<usize> {
        let p = self.cpu.mmu.translate(&mut self.bus, a, 5, false).ok()?;
        self.bus.ram_index(p)
    }

    /// Complete a parameter RAM read or write at once. The ROM asks the
    /// Egret Manager for the bytes while interrupts are still masked, and
    /// the manager only queues the request: the data would arrive after the
    /// Memory Manager has read the byte (`$1EFC`, PRAM `$8A`) it chooses its
    /// zone layout from. The request block (A0): type, command (2 read, 8
    /// write), address word (+`$100`), length word at +6, buffer pointer at
    /// +8.
    fn serve_egret_pram(&mut self) {
        let block = self.cpu.a[0];
        let mut head = [0u8; 12];
        for (i, b) in head.iter_mut().enumerate() {
            let Some(p) = self.ram_at(block.wrapping_add(i as u32)) else {
                return;
            };
            *b = self.bus.ram[p];
        }
        let cmd = head[1];
        if head[0] != 1 || !matches!(cmd, 2 | 8) {
            return;
        }
        let addr = usize::from(u16::from_be_bytes([head[2], head[3]]) & 0xFF);
        let len = usize::from(u16::from_be_bytes([head[6], head[7]]));
        let buf = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
        for i in 0..len {
            let Some(p) = self.ram_at(buf.wrapping_add(i as u32)) else {
                continue;
            };
            if cmd == 2 {
                self.bus.ram[p] = self.bus.rtc.pram.get(addr + i).copied().unwrap_or(0xFF);
            } else if let Some(slot) = self.bus.rtc.pram.get_mut(addr + i) {
                *slot = self.bus.ram[p];
            }
        }
        // Skip the trap with the trap's result, no error (the IIsi's caller
        // clears D0 next anyway).
        self.cpu.d[0] = 0;
        self.cpu.pc += 2;
    }

    /// Where this ROM's parameter RAM routine issues the Egret trap: the
    /// IIsi's `EGRET_PRAM_TRAP` (the Classic II's ROM has the routine at the
    /// same offset), or the LC III's, which builds the same request block on
    /// the stack.
    fn egret_pram_trap(&self) -> Option<u32> {
        let at = match crate::media68k::rom_id(&self.bus.rom) {
            // The LC II's ROM has the routine there too.
            IISI_ROM | CLASSIC_II_ROM | LC_II_ROM => EGRET_PRAM_TRAP,
            LC_III_ROM => LC_III_EGRET_PRAM_TRAP,
            _ => return None,
        };
        Some(at - 0x80_0000 + self.bus.board.rom24())
    }

    /// Processor cycles in a 60 Hz frame.
    fn frame_cycles(&self) -> u32 {
        self.bus.board.hz() / 60
    }

    /// The logic board.
    pub fn board(&self) -> Board {
        self.bus.board
    }

    /// Replace the machine with a state from [`MacIIci::save_state`] (same
    /// board and ROM). Installed NuBus cards come back with their video RAM, CLUT and
    /// mode; cards the state does not have are removed.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        mac_core::state::strip_magic(data, STATE_MAGIC)?;
        if data.len() < 16 {
            return Err("damaged state: truncated".into());
        }
        let sum = u32::from_le_bytes(data[8..12].try_into().expect("4 bytes"));
        if sum != rom_sum(&self.bus.rom) {
            return Err("the state was saved with a different ROM".into());
        }
        let n = u32::from_le_bytes(data[12..16].try_into().expect("4 bytes")) as usize;
        let body = data.get(16..16 + n).ok_or("damaged state: truncated")?;
        let cards: Vec<(u8, String, Vec<u8>)> =
            postcard::from_bytes(&data[16 + n..]).map_err(|e| format!("damaged state: {e}"))?;
        let mut new: MacIIci =
            postcard::from_bytes(body).map_err(|e| format!("damaged state: {e}"))?;
        // (The SE/30, IIx and IIcx share a ROM.)
        if new.bus.board != self.bus.board {
            return Err(mac_core::state::wrong_machine(
                new.bus.board.name(),
                self.bus.board.name(),
            ));
        }
        new.bus.rom = std::mem::take(&mut self.bus.rom);
        // A state from a build that kept the traditional PRAM bytes at $00.
        mac_devices::rtc::migrate_pram(&mut new.bus.rtc.pram);
        let mut slots = NubusSlots::new();
        for (slot, kind, bytes) in &cards {
            if !mac_devices::nubus::is_video_card(kind)
                && kind != mac_devices::nubus::SE30_VIDEO_KIND
            {
                return Err(format!("unknown NuBus card {kind}"));
            }
            let card = mac_devices::nubus::VideoCard::from_state(bytes)
                .ok_or("damaged state: NuBus card")?;
            if !slots.install(*slot, Box::new(card)) {
                return Err("damaged state: NuBus slot".into());
            }
        }
        new.bus.nubus = slots;
        new.bus.rebuild_clut();
        new.default_clut = self.default_clut;
        *self = new;
        Ok(())
    }

    /// The whole machine (CPU, RAM, devices, disks, NuBus cards) as bytes.
    pub fn save_state(&self) -> Vec<u8> {
        let body = postcard::to_stdvec(self).expect("state serializes");
        let cards: Vec<(u8, String, Vec<u8>)> = self
            .bus
            .nubus
            .iter()
            .filter(|(_, c)| !c.kind().is_empty())
            .map(|(slot, c)| (slot, c.kind().to_string(), c.save_state()))
            .collect();
        let mut out = STATE_MAGIC.to_vec();
        out.extend_from_slice(&rom_sum(&self.bus.rom).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend(body);
        out.extend(postcard::to_stdvec(&cards).expect("cards serialize"));
        out
    }

    // ---- floppy drives: HLE of the `.Sony` driver ---------------------------

    /// `_MountVol` for every SCSI drive the boot did not mount; returns the
    /// (drive, result) pairs.
    pub fn mount_scsi_volumes(&mut self) -> Vec<(u16, i32)> {
        let mut out = Vec::new();
        for drive in self.unmounted_fixed_drives() {
            let r = self.run_trap(0xA00F, drive);
            out.push((drive, r));
        }
        out
    }

    /// The CPU is about to run `_GetNextEvent` / `_WaitNextEvent`: the
    /// Toolbox is idle, so a trap can be run from outside.
    fn at_event_call(&mut self) -> bool {
        matches!(self.bus.l16(self.cpu.pc), 0xA860 | 0xA970)
    }

    /// `_UnmountVol` then `_Eject`, like dragging the disk to the Trash.
    fn run_eject(&mut self, drive: u16) {
        for trap in [0xA00Eu16, 0xA017] {
            self.run_trap(trap, drive);
        }
        if self.finish_cd_eject(drive) {
            return;
        }
        self.remove_media(drive);
    }

    /// Run an OS trap from outside the program with an I/O parameter block
    /// whose `ioVRefNum` is `vref`; the interrupted state is restored.
    fn run_trap(&mut self, trap: u16, vref: u16) -> i32 {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let handler = self.bus.l32(0x400 + 4 * u32::from(trap & 0xFF)) & 0xFF_FFFF;
        let sp = self.cpu.a[7].wrapping_sub(84);
        for i in 0..84 {
            self.bus.w8(sp + i, 0);
        }
        self.bus.w32(sp, SENTINEL);
        self.cpu.a[7] = sp;
        self.bus.w16(sp + 4 + 22, vref);
        self.cpu.a[0] = sp + 4;
        self.cpu.d[0] = 0;
        self.cpu.d[1] = u32::from(trap);
        self.cpu.pc = handler;
        for _ in 0..4_000_000 {
            if self.cpu.pc & 0xFF_FFFF == SENTINEL {
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i32;
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        result
    }

    /// Step until the program is about to ask for an event (`_GetNextEvent`,
    /// `_WaitNextEvent`, `_OSEventAvail`, `_GetOSEvent`: it is between Toolbox
    /// calls, so a trap can be run from outside); false when `max`
    /// instructions pass without that.
    pub fn step_to_event_call(&mut self, max: u32) -> bool {
        for _ in 0..max {
            if matches!(self.bus.l16(self.cpu.pc), 0xA860 | 0xA970 | 0xA030 | 0xA031) {
                return true;
            }
            self.step();
        }
        false
    }

    /// Ask the guest's File Manager for the `index`th item (1-based) of the
    /// folder `dir_id` on volume `vref` (`PBGetCatInfo` through
    /// `_HFSDispatch`). Call it when the Toolbox is idle
    /// ([`MacIIci::step_to_event_call`]); the File Manager's error code when the call fails
    /// (`fnfErr` -43 past the last item).
    pub fn catalog_entry(
        &mut self,
        vref: i16,
        dir_id: u32,
        index: u16,
    ) -> Result<CatalogEntry, i32> {
        const SENTINEL: u32 = 0x0000_01FE;
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let handler = self.bus.l32(0x400 + 4 * 0x60) & 0xFF_FFFF; // trap $A260
        let sp = self.cpu.a[7].wrapping_sub(256) & !3;
        for i in 0..256 {
            self.bus.w8(sp + i, 0);
        }
        let (block, name_buf) = (sp + 4, sp + 4 + 112);
        self.bus.w32(sp, SENTINEL);
        self.bus.w32(block + 18, name_buf);
        self.bus.w16(block + 22, vref as u16);
        self.bus.w16(block + 28, index);
        self.bus.w32(block + 48, dir_id);
        self.cpu.a[7] = sp;
        self.cpu.a[0] = block;
        self.cpu.d[0] = 9; // GetCatInfo
        self.cpu.d[1] = 0xA260;
        self.cpu.pc = handler;
        for _ in 0..4_000_000 {
            if self.cpu.pc & 0xFF_FFFF == SENTINEL {
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i32;
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        if result != 0 {
            return Err(result);
        }
        let n = usize::from(self.bus.l8(name_buf)).min(31);
        let name = (0..n)
            .map(|i| char::from(self.bus.l8(name_buf + 1 + i as u32)))
            .collect();
        let is_dir = self.bus.l8(block + 30) & 0x10 != 0;
        let four = |a: u32| -> [u8; 4] { std::array::from_fn(|i| self.bus.l8(a + i as u32)) };
        Ok(CatalogEntry {
            name,
            id: self.bus.l32(block + 48),
            is_dir,
            file_type: four(block + 32),
            creator: four(block + 36),
            data_len: self.bus.l32(block + 54),
            rsrc_len: self.bus.l32(block + 64),
        })
    }

    /// A blank disk drive queue element has size 0; give it the image size.
    fn fill_missing_drive_sizes(&mut self) {
        for (drive, len) in [
            (INT_DRIVE, self.bus.floppy.as_ref().map(Vec::len)),
            (EXT_DRIVE, self.bus.floppy2.as_ref().map(Vec::len)),
        ] {
            let Some(len) = len else { continue };
            let mut q = self.bus.l32(0x30A) & 0xFF_FFFF;
            for _ in 0..32 {
                if q == 0 || q >= 0x80_0000 {
                    break;
                }
                if self.bus.l16(q + 6) == drive {
                    if self.bus.l16(q + 12) == 0 && self.bus.l16(q + 14) == 0 {
                        let blocks = (len / 512) as u32;
                        self.bus.w16(q + 12, blocks as u16);
                        self.bus.w16(q + 14, (blocks >> 16) as u16);
                    }
                    break;
                }
                q = self.bus.l32(q) & 0xFF_FFFF;
            }
        }
    }

    /// Once per frame: swaps, forced ejects, a queued second disk.
    fn floppy_housekeeping(&mut self) {
        if let Some((slot, image, wait)) = self.pending_swap.take() {
            if self.floppy_data(slot).is_some() {
                self.pending_swap = Some((slot, image, wait));
            } else if wait > 0 {
                self.pending_swap = Some((slot, image, wait - 1));
            } else {
                self.insert_floppy_now(slot, image);
            }
        }
        if let Some(drive) = self.pending_eject {
            self.eject_wait += 1;
            if self.eject_wait > EJECT_PATIENCE {
                self.pending_eject = None;
                self.remove_media(drive);
            }
        }
        if self.pending_floppy1.is_some() && self.frames.is_multiple_of(30) && self.finder_running()
        {
            if let Some(image) = self.pending_floppy1.take() {
                self.mount_floppy(image, false);
            }
        }
        if self.pending_floppy2.is_some() && self.frames.is_multiple_of(30) && self.finder_running()
        {
            if let Some(image) = self.pending_floppy2.take() {
                self.mount_floppy2(image);
            }
        }
        if self.frames.is_multiple_of(15) {
            self.fill_missing_drive_sizes();
        }
        self.unwedge_adb();
    }

    /// The ROM's ADB manager can end up polling one empty address forever
    /// while the mouse or keyboard has input waiting: with a service
    /// request flagged it polls the address after the last command's, an
    /// empty one (4, after the mouse at 3) answers with a time-out, and the
    /// manager sends that same Talk again instead of moving on. The mouse and
    /// keyboard then stop until a restart (seen in Cap'n Magneto's Save
    /// dialog; any burst of mouse, button and key input does it).
    ///
    /// The IIci ROM keeps its ADB globals at `($CF8)` in the same layout as
    /// the compact Macs' ROMs (`Mac68k::unwedge_adb`): byte +$15C is the
    /// last command, +$16C the next address to poll and +$16E the command
    /// restored after an aborted one. When the same command repeats with
    /// input pending, pretend the last command went to the address before
    /// the device with data, so the next poll reaches it.
    fn unwedge_adb(&mut self) {
        const STUCK_AFTER: u32 = 12;
        if self.bus.adb.repeats < STUCK_AFTER {
            return;
        }
        let Some(addr) = self.bus.adb.pending_input_address() else {
            return;
        };
        self.bus.adb.repeats = 0;
        self.adb_unwedged += 1;
        let g = self.bus.l32(0xCF8) & 0x00FF_FFFF;
        if g > 0x1000 && g + 0x170 < 0x80_0000 {
            let before = (addr.wrapping_sub(1) & 0x0F) << 4 | 0x0C;
            self.bus.w8(g + 0x15C, before);
            self.bus.w8(g + 0x16E, before);
            self.bus.w8(g + 0x16C, addr);
        }
    }

    /// Mount a disk image (raw or Disk Copy 4.2) in the internal drive.
    pub fn mount_floppy(&mut self, image: Vec<u8>, _force: bool) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false; // this drive cannot read the disk
        }
        self.bus
            .iwm
            .set_disk(true, disk.data.len() >= 800 * 1024, false);
        // A disk put in by hand replaces one waiting for the Finder.
        self.pending_floppy1 = None;
        self.bus.floppy = Some(disk.data);
        true
    }

    /// Mount a disk image in the external drive.
    pub fn mount_floppy2(&mut self, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        self.bus
            .iwm
            .set_ext_disk(disk.data.len() >= 800 * 1024, false);
        self.bus.floppy2 = Some(disk.data);
        true
    }

    /// Hold a disk for the external drive until the Finder runs, then insert it.
    pub fn queue_floppy2(&mut self, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        self.pending_floppy2 = Some(image);
        true
    }

    /// Hold a disk for floppy drive `slot` (1 = internal, 2 = external) until
    /// the Finder runs, then insert it. A disk in the internal drive at
    /// power-on that is not a startup disk is ejected by the ROM, as on a
    /// real Mac; the desktop holds such a disk back while a hard disk starts
    /// the machine. Returns false if the drive cannot read the image.
    /// A disk is waiting for the Finder to go into drive `slot`
    /// (see [`Self::queue_floppy`]).
    pub fn floppy_held(&self, slot: u8) -> bool {
        if slot == 1 {
            self.pending_floppy1.is_some()
        } else {
            self.pending_floppy2.is_some()
        }
    }

    /// A swap into drive `slot` is under way (the old disk is out, the new
    /// one not yet in).
    pub fn floppy_swapping(&self, slot: u8) -> bool {
        self.pending_swap.as_ref().is_some_and(|s| s.0 == slot)
    }

    /// Forget a disk waiting for drive `slot`.
    pub fn drop_held_floppy(&mut self, slot: u8) {
        if slot == 1 {
            self.pending_floppy1 = None;
        } else {
            self.pending_floppy2 = None;
        }
    }

    pub fn queue_floppy(&mut self, slot: u8, image: Vec<u8>) -> bool {
        if slot != 1 {
            return self.queue_floppy2(image);
        }
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        self.pending_floppy1 = Some(image);
        true
    }

    pub fn insert_floppy_now(&mut self, slot: u8, image: Vec<u8>) -> bool {
        if slot == 1 {
            self.mount_floppy(image, false)
        } else {
            self.mount_floppy2(image)
        }
    }

    /// Ask the Mac OS to eject the disk in `slot` at its next event call.
    pub fn eject_floppy(&mut self, slot: u8) -> u16 {
        let drive = if slot == 1 { INT_DRIVE } else { EXT_DRIVE };
        self.pending_eject = Some(drive);
        self.eject_wait = 0;
        drive
    }

    /// The final contents of the disk that last left `slot`, once.
    pub fn take_ejected(&mut self, slot: u8) -> Option<Vec<u8>> {
        self.ejected[usize::from(slot != 1)].take()
    }

    /// Take the disk out now, whatever the guest is doing.
    pub fn force_eject(&mut self, slot: u8) {
        let drive = if slot == 1 { INT_DRIVE } else { EXT_DRIVE };
        if self.pending_eject == Some(drive) {
            self.pending_eject = None;
        }
        self.remove_media(drive);
    }

    /// Replace the disk in `slot`: eject, then insert the new one a moment
    /// later so the driver sees the drive empty.
    pub fn swap_floppy(&mut self, slot: u8, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        if self.floppy_data(slot).is_some() {
            self.eject_floppy(slot);
            self.pending_swap = Some((slot, image, SWAP_GAP));
            true
        } else {
            self.insert_floppy_now(slot, image)
        }
    }

    // ---- the calls the desktop frontend makes on every machine -------------

    /// The 256 bytes of parameter RAM.
    pub fn pram(&self) -> &[u8; 256] {
        &self.bus.rtc.pram
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.bus.rtc.pram = *pram;
    }

    /// Start from the disk at SCSI `id` (the Startup Disk control panel's
    /// choice, made from outside): the record goes into PRAM when the ROM
    /// first asks for it ([`mac_devices::rtc::Rtc::startup_record`]).
    pub fn set_startup_scsi_id(&mut self, id: u8) {
        self.bus.rtc.startup_record = Some(mac_devices::rtc::startup_record_for_scsi(id));
    }

    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.bus.rtc.seconds = (unix_secs + 2_082_844_800) as u32;
    }

    pub fn mouse_rearm(&mut self) {
        self.bus.adb.mouse_rearm();
    }

    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.scsi.attach_disk(id, image);
    }

    /// Why the processor stopped for good, if it did.
    pub fn fault(&self) -> Option<&'static str> {
        self.cpu
            .halted
            .then_some("the processor halted after a double bus or address error")
    }

    /// The Finder is the running application (low-memory `CurApName`).
    pub fn finder_running(&mut self) -> bool {
        use mac_cpu_68k::Bus;
        let base = if self.cpu.mmu.active {
            self.cpu.mmu.test(&mut self.bus, 0, 5, false).1.phys
        } else {
            0
        };
        let mut name = [0u8; 7];
        for (i, b) in name.iter_mut().enumerate() {
            *b = self.bus.read8(base + 0x910 + i as u32);
        }
        &name == b"Finder"
    }

    /// True once the ROM has started reading the boot disk.
    pub fn boot_pacing_done(&self) -> bool {
        self.bus.scsi.blocks_read > 0
    }

    /// The disk in floppy drive `slot` (1 = internal, 2 = external), if any.
    pub fn floppy_data(&self, slot: u8) -> Option<&[u8]> {
        match slot {
            1 => self.bus.floppy.as_deref(),
            _ => self.bus.floppy2.as_deref(),
        }
    }

    /// Put a card in NuBus slot `slot` ("C", "D" or "E"): "anubus-gfx" is
    /// the Anubus Virtual Display's NuBus card ("color-video", its older
    /// name, is taken too) with `vram_kb` of video RAM. A video card
    /// becomes the main display; the on-board video then senses no monitor.
    /// The screen size a video card with monitor settings starts with at the
    /// next start-up (what the guest chose last).
    pub fn card_selected_size(&self) -> Option<(u32, u32)> {
        self.bus.nubus.video_card()?.1.selected_size()
    }

    pub fn install_card(&mut self, slot: &str, card: &str, vram_kb: usize) -> bool {
        self.install_card_sized(slot, card, vram_kb, None)
    }

    /// Every screen QuickDraw has, in the order of its device list
    /// (`DeviceList`, $8A8, each `GDevice`'s `gdNextGD`): the driver's
    /// reference number, the pixel map's `baseAddr`, `rowBytes` without its
    /// flag bits and `pixelSize`, and the screen's place on the desktop
    /// (`gdRect`: top, left, bottom, right). For a Mac OS with 24-bit
    /// addressing (handles and pointers are masked).
    pub fn screens(&self) -> Vec<(crate::quadra700::ScreenInfo, [i16; 4])> {
        const MASK: u32 = 0x00FF_FFFF;
        let b = &self.bus;
        let mut out = Vec::new();
        let mut h = b.l32(0x8A8) & MASK;
        while h != 0 && out.len() < 8 {
            let gd = b.l32(h) & MASK;
            let pm = b.l32(b.l32(gd + 22) & MASK) & MASK;
            out.push((
                (
                    b.l16(gd) as i16,
                    b.l32(pm),
                    b.l16(pm + 4) & 0x3FFF,
                    b.l16(pm + 32),
                ),
                [0, 2, 4, 6].map(|i| b.l16(gd + 34 + i) as i16),
            ));
            h = b.l32(gd + 30) & MASK;
        }
        out
    }

    /// Leave the on-board video's monitor connected beside a video card
    /// (installing a card unplugs it): the Mac then has two screens, and
    /// the picture given here is the on-board one.
    /// The monitor on the LC III's video port, by its sense code
    /// ([`sonora_monitor`]); the ROM reads it at the next start.
    pub fn set_sonora_monitor(&mut self, code: u8) {
        if self.bus.board.is_sonora() {
            self.bus.rbv.monitor_sense = code;
        }
    }

    /// The monitor on the LC II's video port, by its sense code
    /// ([`v8_monitor`]); the ROM reads it at the next start.
    pub fn set_v8_monitor(&mut self, code: u8) {
        if self.bus.board.is_v8_color() {
            self.bus.rbv.monitor_sense = code;
        }
    }

    pub fn keep_onboard_video(&mut self) {
        if !self.bus.board.has_rbv() {
            return; // no on-board video beside a card (the SE/30's is a card)
        }
        self.bus.card_is_main = false;
        self.bus.rbv.monitor_sense = 0x30;
    }

    /// [`Self::install_card`] with a fixed screen size for a video card (a
    /// monitor of `size` pixels: the card starts there and lists only that
    /// size's depths); `None` is the multi-resolution card that starts at
    /// 640x480.
    pub fn install_card_sized(
        &mut self,
        slot: &str,
        card: &str,
        vram_kb: usize,
        size: Option<(u32, u32)>,
    ) -> bool {
        let Some(n) = slot
            .chars()
            .next()
            .and_then(|c| c.to_digit(16))
            .filter(|&n| {
                let n = n as u8;
                slot.len() == 1
                    && self.bus.board.has_slot(n)
                    && !(self.bus.board == Board::Se30 && n == 0xE)
            })
        else {
            return false;
        };
        match card {
            c if mac_devices::nubus::is_video_card(c) => {
                let video = match size {
                    Some((w, h)) => {
                        match mac_devices::nubus::VideoCard::with_resolution(vram_kb, w, h) {
                            Some(v) => v,
                            None => return false,
                        }
                    }
                    None => mac_devices::nubus::VideoCard::new(vram_kb),
                };
                // The IIx-family ROM's Slot Manager reaches a card only
                // through its standard space.
                let video = if self.bus.board.has_rbv() {
                    video
                } else {
                    video.in_standard_space()
                };
                let ok = self.bus.nubus.install(n as u8, Box::new(video));
                if ok {
                    self.bus.card_is_main = true;
                    self.bus.rbv.monitor_sense = 0x38; // no on-board monitor
                }
                ok
            }
            _ => false,
        }
    }

    /// Screen size in pixels.
    pub fn screen_size(&self) -> (u32, u32) {
        if self.bus.board == Board::ClassicII {
            return (EAGLE_W, EAGLE_H);
        }
        if self.bus.board.is_sonora() {
            return self.bus.sonora_mode().unwrap_or((640, 480));
        }
        if self.bus.board.is_v8_color() && !self.bus.card_is_main {
            return v8_monitor::size(self.bus.rbv.monitor_sense);
        }
        match self.bus.nubus.color_frame() {
            Some(f) if self.bus.card_is_main => (f.width, f.height),
            _ => (640, 480),
        }
    }

    pub fn vblank(&mut self) {
        self.frames += 1;
        self.bus.low_base = if self.cpu.mmu.active {
            self.cpu.mmu.test(&mut self.bus, 0, 5, false).1.phys
        } else {
            0
        };
        self.floppy_housekeeping();
        self.bus.via.raise(IRQ_CA1);
        // Slot $D (built-in video) vertical blank.
        if self.bus.board.has_rbv() {
            self.bus.rbv.sifr |= 0x40;
        }
        // The V8 family's and the Sonora's: the pseudo-VIA's slot line 6
        // goes low until the handler writes it back.
        if self.bus.board.has_pvia() {
            self.bus.rbv.regs[2] &= !0x40;
        }
        self.bus.nubus.vblank();
        self.bus.sync_card_irqs();
        self.cpu.set_ipl(self.bus.ipl());
    }
}

impl Guest68k for MacIIci {
    /// Through the OS's 24-bit map (RAM sits `low_base` above its logical
    /// address).
    fn g8(&mut self, a: u32) -> u8 {
        self.bus.l8(a)
    }

    fn p8(&mut self, a: u32, v: u8) {
        self.bus.w8(a, v);
    }

    fn link(&self, p: u32) -> Option<u32> {
        let p = p & 0x00FF_FFFF;
        (p != 0 && p < 0x80_0000).then_some(p)
    }

    fn scsi(&self) -> &Ncr5380 {
        &self.bus.scsi
    }

    fn scsi_mut(&mut self) -> &mut Ncr5380 {
        &mut self.bus.scsi
    }

    fn floppy_drives(&self) -> (u16, u16) {
        (INT_DRIVE, EXT_DRIVE)
    }

    fn floppy_bay(&mut self) -> FloppyBay<'_> {
        FloppyBay {
            internal: &mut self.bus.floppy,
            external: &mut self.bus.floppy2,
            ejected: &mut self.ejected,
            iwm: &mut self.bus.iwm,
            swim: None,
        }
    }

    fn request_eject(&mut self, drive: u16) {
        self.pending_eject = Some(drive);
        self.eject_wait = 0;
    }

    fn sony_block(&self) -> u32 {
        self.cpu.a[0]
    }

    fn sony_moved(&mut self, ext: bool, write: bool, blocks: u32) {
        self.fd_io[usize::from(ext)][usize::from(write)] += u64::from(blocks);
    }

    /// The driver's own completion code, in the half of the address space
    /// the driver was called in: with 32-bit addressing the ROM runs at
    /// $408x_xxxx and $0086_xxxx is RAM, not the 24-bit alias of the ROM.
    fn sony_finish(&mut self, d0: u32) {
        self.cpu.d[0] = d0;
        let sr = self.cpu.sr() & 0xF8FF;
        self.cpu.set_sr(sr);
        let epilogue = self.sony_hooks().map_or(0, |h| h.epilogue);
        let epilogue = epilogue - 0x80_0000 + self.bus.board.rom24();
        self.cpu.pc = (self.cpu.pc & 0xFF00_0000) | epilogue;
    }

    fn sony_saw_control(&mut self, drive: u16, code: u16) {
        if self.control_log.len() < 100 {
            self.control_log.push((drive, code));
        }
    }
}

impl Machine for MacIIci {
    fn step_frame(&mut self) {
        let frame = self.frame_cycles();
        let mut done = self.frame_carry;
        while done < frame {
            done += self.step();
        }
        self.frame_carry = done - frame;
        self.vblank();
        // Two seconds after the Finder starts, mount the SCSI volumes the
        // boot left alone; again after each restart, whose System leaves
        // the same ones (it was once per machine: after a Restart a second
        // SCSI disk was gone). At the restart's RESET the old Finder's
        // `CurApName` is still in RAM until the ROM rewrites low memory.
        if self.bus.resets != self.resets_seen {
            self.resets_seen = self.bus.resets;
            if self.scsi_mount != 0 {
                self.scsi_mount = 3;
            }
        }
        if self.scsi_mount == 3 && !self.finder_running() {
            self.scsi_mount = 0;
            self.scsi_mount_wait = 0;
        }
        if self.scsi_mount == 0 && self.frames.is_multiple_of(30) && self.finder_running() {
            self.scsi_mount_wait += 30;
            if self.scsi_mount_wait >= 120 {
                self.scsi_mount = 1;
            }
        }
        for (l, r) in self.bus.asc.take_samples() {
            self.audio.push(((i32::from(l) + i32::from(r)) / 2) as i16);
        }
    }

    fn framebuffer(&self) -> FrameBuffer<'_> {
        if self.bus.board == Board::ClassicII {
            // The Eagle's screen, in the board's RAM (1 is black).
            let n = (EAGLE_W / 8 * EAGLE_H) as usize;
            return FrameBuffer {
                width: EAGLE_W,
                height: EAGLE_H,
                stride: EAGLE_W / 8,
                format: PixelFormat::Mono1,
                data: &self.bus.ram[EAGLE_SCREEN..EAGLE_SCREEN + n],
            };
        }
        FrameBuffer {
            width: 640,
            height: 480,
            stride: 80,
            format: PixelFormat::Mono1,
            data: &self.bus.vram[..80 * 480],
        }
    }

    fn color_frame(&self) -> Option<ColorFrame<'_>> {
        if self.bus.card_is_main {
            if let Some(f) = self.bus.nubus.color_frame() {
                return Some(f);
            }
        }
        let clut = if self.bus.rbv.vdac_written {
            &self.bus.clut
        } else {
            &self.default_clut
        };
        if self.bus.board.is_sonora() {
            // The Sonora's own video RAM; nothing on the screen until the
            // ROM has set a mode.
            let (w, h) = self.bus.sonora_mode()?;
            let depth = self.bus.video_depth();
            let n = mac_core::colorfb::vram_required(w, h, depth);
            return Some(ColorFrame {
                width: w,
                height: h,
                depth,
                stride: mac_core::colorfb::row_bytes(w, depth),
                vram: self.bus.vram.get(..n)?,
                clut,
            });
        }
        if self.bus.board.is_v8_color() {
            // The V8's own video RAM, 1,024 bytes a row whatever the depth
            // (the ROM's video parameters for 512 KB of video RAM).
            let (w, h) = v8_monitor::size(self.bus.rbv.monitor_sense);
            let n = V8_ROW_BYTES * h as usize;
            return Some(ColorFrame {
                width: w,
                height: h,
                depth: self.bus.video_depth(),
                stride: V8_ROW_BYTES,
                vram: self.bus.vram.get(..n)?,
                clut,
            });
        }
        if !self.bus.board.has_rbv() {
            // A IIx or IIcx without a video card; the Classic II's 1-bit
            // screen is `framebuffer`.
            return None;
        }
        let depth = self.bus.video_depth();
        let (w, h) = (640u32, 480u32);
        Some(ColorFrame {
            width: w,
            height: h,
            depth,
            stride: mac_core::colorfb::row_bytes(w, depth),
            vram: &self.bus.ram[..mac_core::colorfb::vram_required(w, h, depth)],
            clut,
        })
    }

    fn drain_audio(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.audio);
    }

    fn audio_sample_rate(&self) -> u32 {
        22_254
    }

    fn key_event(&mut self, adb_code: u8, down: bool) {
        self.bus.adb.key_event(adb_code, down);
    }

    fn mouse_move(&mut self, dx: i16, dy: i16) {
        self.bus.adb.mouse_move(i32::from(dx), i32::from(dy));
    }

    fn mouse_button(&mut self, down: bool) {
        self.bus.adb.mouse_button(down);
    }

    fn insert_floppy(&mut self, _drive: usize, _image: Vec<u8>) {}

    fn reset(&mut self) {
        self.powered_off = false;
        self.bus.reset();
        self.cpu.reset(&mut self.bus);
        self.frame_carry = 0;
        self.dev_accum = 0;
        self.second_accum = 0;
    }
}

#[cfg(test)]
mod tests;
