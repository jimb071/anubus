//! ATI Rage 128 Pro (PCI `1002:5046`): the chip model shared by the G4's
//! built-in AGP card (`ppc-g4`, UniNorth's AGP bus, device `0x10`) and the
//! PCI Rage 128 card ([`crate::rage128_pci`]).
//!
//! Base address registers: BAR0 the frame buffer (64 MB, prefetchable;
//! [`VRAM_BYTES`] of it are video RAM), BAR1 256 bytes of I/O, BAR2 the
//! 16 KB register block. Registers are little-endian words; most are
//! stored as written. Behaviour so far: `CLOCK_CNTL_INDEX`/`DATA` reach
//! 64 PLL registers (the index's bit 7 enables writes), `CONFIG_MEMSIZE`
//! reports the video RAM, `PALETTE_INDEX`/`PALETTE_DATA` fill a 256-entry
//! palette, `GUI_STAT` reports an idle engine with a free FIFO, and
//! `GEN_INT_STATUS` shows the vertical blank once a frame. The drawing
//! engine, DDC and the CRTC's output are not modelled yet.

/// Video RAM.
pub const VRAM_BYTES: usize = 16 << 20;
/// The frame-buffer BAR's window.
pub const FB_WINDOW: u32 = 64 << 20;
/// The register BAR's size.
pub const MMIO_SIZE: u32 = 0x4000;
/// The register file: 8 KB, which the register BAR holds twice (the
/// second copy at `REG_FILE`). `CONFIG_REG_APER_SIZE` reads this.
pub const REG_FILE: u32 = 0x2000;
/// PCI identity.
pub const VENDOR: u16 = 0x1002;
pub const DEVICE: u16 = 0x5046;

pub mod reg {
    pub const CLOCK_CNTL_INDEX: u32 = 0x0008;
    pub const CLOCK_CNTL_DATA: u32 = 0x000C;
    pub const GEN_INT_CNTL: u32 = 0x0040;
    pub const GEN_INT_STATUS: u32 = 0x0044;
    pub const CRTC_GEN_CNTL: u32 = 0x0050;
    pub const DAC_CNTL: u32 = 0x0058;
    /// The colour the DAC is forced to for its load test (the ATI Mac OS
    /// driver writes it before it reads the comparator; the register's
    /// name in ATI's documents was not checked).
    pub const DAC_CMP_COLOUR: u32 = 0x0230;
    pub const CRTC_STATUS: u32 = 0x005C;
    pub const PALETTE_INDEX: u32 = 0x00B0;
    pub const PALETTE_DATA: u32 = 0x00B4;
    pub const CONFIG_CNTL: u32 = 0x00E0;
    pub const CONFIG_MEMSIZE: u32 = 0x00F8;
    pub const CONFIG_APER_0_BASE: u32 = 0x0100;
    pub const CONFIG_APER_1_BASE: u32 = 0x0104;
    pub const CONFIG_APER_SIZE: u32 = 0x0108;
    pub const CONFIG_REG_1_BASE: u32 = 0x010C;
    pub const CONFIG_REG_APER_SIZE: u32 = 0x0110;
    pub const CRTC_H_TOTAL_DISP: u32 = 0x0200;
    pub const CRTC_V_TOTAL_DISP: u32 = 0x0208;
    pub const CRTC_VLINE_CRNT_VLINE: u32 = 0x0210;
    pub const CUR_OFFSET: u32 = 0x0260;
    pub const CUR_HORZ_VERT_POSN: u32 = 0x0264;
    pub const CUR_HORZ_VERT_OFF: u32 = 0x0268;
    pub const CUR_CLR0: u32 = 0x026C;
    pub const CUR_CLR1: u32 = 0x0270;
    pub const CRTC_OFFSET: u32 = 0x0224;
    pub const CRTC_PITCH: u32 = 0x022C;
    pub const PM4_STAT: u32 = 0x07B8;
    pub const PM4_IW_INDOFF: u32 = 0x0738;
    pub const PM4_IW_INDSIZE: u32 = 0x073C;
    pub const PCI_GART_PAGE: u32 = 0x017C;
    pub const PM4_FIFO_DATA_EVEN: u32 = 0x1000;
    pub const PM4_FIFO_DATA_ODD: u32 = 0x1004;
    /// The end of the command FIFO's port: every dword from
    /// `PM4_FIFO_DATA_EVEN` up to here is the next of the stream (ATI's
    /// Mac OS driver for `ATY,Rage128y` writes packets as 32-byte bursts,
    /// `0x1000` to `0x101C`; how far the real port reaches was not checked).
    pub const PM4_FIFO_DATA_END: u32 = 0x1080;
    pub const SRC_PITCH_OFFSET: u32 = 0x1428;
    pub const DST_PITCH_OFFSET: u32 = 0x142C;
    /// The source's (x<<16 | y) of a copy the registers start.
    pub const SRC_X_Y: u32 = 0x1590;
    /// The destination's x<<16 | y.
    pub const DST_X_Y: u32 = 0x1594;
    /// Width<<16 | height: a write starts the copy (or fill).
    pub const DST_WIDTH_HEIGHT: u32 = 0x1598;
    /// The source scissor's bottom-right (bottom<<16 | right, inclusive).
    pub const SRC_SC_BOTTOM_RIGHT: u32 = 0x16F4;
    /// The scaler: the source's height<<16 | width, byte offset, pitch in
    /// units of 8 pixels, the steps per destination pixel (16.16), the
    /// accumulators' start, the destination's x<<16 | y and height<<16 |
    /// width (a write starts the scaled copy).
    pub const SCALE_SRC_HEIGHT_WIDTH: u32 = 0x1994;
    pub const SCALE_OFFSET_0: u32 = 0x1998;
    pub const SCALE_PITCH: u32 = 0x199C;
    pub const SCALE_X_INC: u32 = 0x19A0;
    pub const SCALE_Y_INC: u32 = 0x19A4;
    pub const SCALE_HACC: u32 = 0x19A8;
    pub const SCALE_DST_X_Y: u32 = 0x19B0;
    pub const SCALE_DST_HEIGHT_WIDTH: u32 = 0x19B4;
    /// The scaler's source pixel format (bits 3-0).
    pub const SCALE_3D_DATATYPE: u32 = 0x1A20;
    /// The scaler's control: bit 8 `SCALE_PIX_REPLICATE` (clear: filtered,
    /// `SCALE_PIX_BLEND`), bit 10 `APPLE_YUV_MODE` (Mac OS X leaves it
    /// clear), bit 30 the alpha from the texture.
    pub const SCALE_3D_CNTL: u32 = 0x1A00;
    /// The `_C` copies of the destination pitch/offset, the GMC and the
    /// scissor: written, they set those registers.
    pub const DST_PITCH_OFFSET_C: u32 = 0x1C80;
    /// Bits 19-16 and 23-20: the blend's source and destination factors.
    pub const MISC_3D_STATE_CNTL_REG: u32 = 0x1CA0;
    pub const DP_GUI_MASTER_CNTL_C: u32 = 0x1C84;
    pub const SC_TOP_LEFT_C: u32 = 0x1C88;
    pub const SC_BOTTOM_RIGHT_C: u32 = 0x1C8C;
    pub const DST_Y_X: u32 = 0x1438;
    pub const SRC_Y_X: u32 = 0x1434;
    /// The Radeon's halves of `DST_PITCH_OFFSET` and `SRC_PITCH_OFFSET`:
    /// the offset (a GPU address in bytes) and the pitch (bytes).
    pub const DST_OFFSET: u32 = 0x1404;
    pub const DST_PITCH: u32 = 0x1408;
    pub const SRC_OFFSET: u32 = 0x15AC;
    pub const SRC_PITCH: u32 = 0x15B0;
    pub const DST_HEIGHT_WIDTH: u32 = 0x143C;
    pub const DP_GUI_MASTER_CNTL: u32 = 0x146C;
    pub const BRUSH_Y_X: u32 = 0x1474;
    pub const DP_BRUSH_BKGD_CLR: u32 = 0x1478;
    pub const DP_BRUSH_FRGD_CLR: u32 = 0x147C;
    pub const BRUSH_DATA0: u32 = 0x1480;
    pub const BRUSH_DATA1: u32 = 0x1484;
    pub const CLR_CMP_CNTL: u32 = 0x15C0;
    /// The colours a one-bit host source expands to.
    pub const DP_SRC_FRGD_CLR: u32 = 0x15D8;
    pub const DP_SRC_BKGD_CLR: u32 = 0x15DC;
    pub const CLR_CMP_CLR_DST: u32 = 0x15C8;
    pub const CLR_CMP_MASK: u32 = 0x15CC;
    pub const DP_WRITE_MASK: u32 = 0x16CC;
    pub const SC_TOP_LEFT: u32 = 0x16EC;
    pub const SC_BOTTOM_RIGHT: u32 = 0x16F0;
    pub const DP_DATATYPE: u32 = 0x16C4;
    pub const DEFAULT_OFFSET: u32 = 0x16E0;
    pub const DEFAULT_PITCH: u32 = 0x16E4;
    pub const DEFAULT_SC_BOTTOM_RIGHT: u32 = 0x16E8;
    pub const GUI_STAT: u32 = 0x1740;
    /// The pixels of a blit started through the registers: `HOST_DATA0`
    /// to `HOST_DATA7` (eight in a row, a 32-byte burst), the last dword
    /// through `HOST_DATA_LAST`.
    pub const HOST_DATA0: u32 = 0x17C0;
    pub const HOST_DATA7: u32 = 0x17DC;
    pub const HOST_DATA_LAST: u32 = 0x17E0;
}

/// Each of the two frame-buffer apertures in the BAR0 window: aperture 1
/// follows aperture 0, both show the same video RAM.
pub const APERTURE: u32 = 32 << 20;

/// Which chip the model is: the Rage 128 (the G4's own AGP card and the
/// PCI card), or the Radeon 7500 (RV200) offered in its place on the G4's
/// AGP bus. Not in a save state: the machine knows it from the card's PCI
/// device ID ([`Chip::of_device`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Chip {
    #[default]
    Rage128,
    Radeon7500,
}

impl Chip {
    /// The chip a PCI device ID (vendor ATI) names on the G4's AGP bus.
    pub fn of_device(device: u16) -> Chip {
        if device == radeon::DEVICE {
            Chip::Radeon7500
        } else {
            Chip::Rage128
        }
    }
}

/// The Radeon 7500 (RV200, `1002:5157`): what differs from the Rage 128.
///
/// BAR0 is a 128 MB prefetchable window holding two 64 MB apertures of
/// the same 64 MB of video RAM; BAR1 256 bytes of I/O; BAR2 64 KB of
/// registers (one register file, not two copies). The memory controller
/// places video RAM in the chip's own address space (`MC_FB_LOCATION`),
/// and the CRTC reads from `DISPLAY_BASE_ADDR` plus `CRTC_OFFSET` in that
/// space. Byte swapping in the apertures comes from `SURFACE_CNTL`, not
/// `CONFIG_CNTL`. The drawing engine reports idle in `RBBM_STATUS`.
/// The video overlay's registers (`OV0_*`; the Radeon's, at the Rage 128's
/// offsets).
pub mod ov0 {
    /// The window on the screen: x in bits 11-0, y in bits 27-16. The
    /// Radeon counts x from 8 pixels left of the picture.
    pub const Y_X_START: u32 = 0x0400;
    pub const Y_X_END: u32 = 0x0404;
    /// Bit 30: the scaler on. Bits 11-8: the source's format (3 15-bit
    /// RGB, 4 16-bit, 6 32-bit, 10 planar 4:2:0, 11 4:2:2 as Y0 U Y1 V, 12
    /// as U Y0 V Y1).
    pub const SCALE_CNTL: u32 = 0x0420;
    pub const SCALER_ENABLE: u32 = 1 << 30;
    /// Source lines a screen line, 20 bits of fraction.
    pub const V_INC: u32 = 0x0424;
    /// The source's planes: byte offsets in video RAM (bits 25-4).
    pub const VID_BUF0_BASE_ADRS: u32 = 0x0440;
    pub const VID_BUF1_BASE_ADRS: u32 = 0x0444;
    pub const VID_BUF2_BASE_ADRS: u32 = 0x0448;
    /// Bytes a line of plane 0, and of planes 1 and 2.
    pub const VID_BUF_PITCH0_VALUE: u32 = 0x0460;
    pub const VID_BUF_PITCH1_VALUE: u32 = 0x0464;
    /// The source's first and last column (bits 27-16 and 11-0).
    pub const P1_X_START_END: u32 = 0x0494;
    /// The graphics colour key's range, 8 bits a channel.
    pub const GRPH_KEY_CLR_LOW: u32 = 0x04EC;
    pub const GRPH_KEY_CLR_HIGH: u32 = 0x04F0;
    /// Bits 2-0 the video key's function and bits 6-4 the graphics key's
    /// (0 never, 1 always, 4 inside the range, 5 outside); bit 8: both
    /// must hold (clear: either).
    pub const KEY_CNTL: u32 = 0x04F4;
}

/// The video overlay as its registers describe it ([`Rage128::overlay`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overlay {
    /// The window on the screen: left, top, right, bottom (the last two
    /// not included).
    pub window: (i32, i32, i32, i32),
    pub format: u32,
    /// The source's size in pixels.
    pub source: (u32, u32),
    /// Its first column.
    pub left: u32,
    /// The planes' offsets in video RAM and the two pitches.
    pub planes: [usize; 3],
    pub pitches: [usize; 2],
}

impl Overlay {
    /// The byte ranges of video RAM the source takes.
    pub fn ranges(&self) -> Vec<(usize, usize)> {
        let (w, h) = (self.source.0 as usize, self.source.1 as usize);
        let cols = self.left as usize + w;
        match self.format {
            10 => {
                let c = h.div_ceil(2) * self.pitches[1];
                vec![
                    (self.planes[0], self.planes[0] + h * self.pitches[0]),
                    (self.planes[1], self.planes[1] + c),
                    (self.planes[2], self.planes[2] + c),
                ]
            }
            _ => {
                let row = self.pitches[0].max(cols * 4);
                vec![(self.planes[0], self.planes[0] + h * row)]
            }
        }
    }
}

/// BT.601 video-range Y'CbCr as 0x00RRGGBB.
fn yuv_xrgb(y: u8, u: u8, v: u8) -> u32 {
    let c = 298 * (i32::from(y) - 16) + 128;
    let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
    let k = |x: i32| (x >> 8).clamp(0, 255) as u32;
    k(c + 409 * e) << 16 | k(c - 100 * d - 208 * e) << 8 | k(c + 516 * d)
}

pub mod radeon {
    pub const DEVICE: u16 = 0x5157;
    /// The PCI revision of the RV200 parts ATI shipped.
    pub const REVISION: u8 = 0x00;
    /// Subsystem vendor and ID: ATI's own, as ATI's Mac Edition boards
    /// carry (`1002:5157` with subsystem `1002:013A`; not checked against
    /// a real board's configuration space).
    pub const SUBSYSTEM_VENDOR: u16 = 0x1002;
    pub const SUBSYSTEM: u16 = 0x013A;
    pub const VRAM_BYTES: usize = 64 << 20;
    pub const FB_WINDOW: u32 = 128 << 20;
    pub const APERTURE: u32 = 64 << 20;
    pub const MMIO_SIZE: u32 = 0x1_0000;
    pub const MC_FB_LOCATION: u32 = 0x0148;
    pub const DISPLAY_BASE_ADDR: u32 = 0x023C;
    pub const CRTC_EXT_CNTL: u32 = 0x0054;
    pub const SURFACE_CNTL: u32 = 0x0B00;
    pub const RBBM_STATUS: u32 = 0x0E40;
    /// The memory controller's status: bits 0 and 1 the power-up of the
    /// two channels complete, bit 2 idle. ATI's driver polls it after it
    /// programs `MEM_SDRAM_MODE_REG`.
    pub const MC_STATUS: u32 = 0x0150;
    pub const GPIO_VGA_DDC: u32 = 0x0060;
    pub const GPIO_DVI_DDC: u32 = 0x0064;
    /// `CRTC_GEN_CNTL` bits 22-20: the cursor's format, 0 the 2-bit AND
    /// and XOR masks (as the Rage 128's), else 32-bit ARGB pixels (Mac OS
    /// X's ATI driver sets 3, premultiplied alpha; what 1 and 2 differ in
    /// was not checked against ATI's documents).
    pub const CUR_MODE_SHIFT: u32 = 20;
    /// The palette's 30-bit data port: 10 bits of red (29-20), green
    /// (19-10) and blue (9-0) for the entry `PALETTE_INDEX` names, which
    /// then advances. ATI's Mac OS driver loads its colour tables and
    /// gamma ramps here, not through the 8-bit `PALETTE_DATA`.
    pub const PALETTE_30_DATA: u32 = 0x00B8;
    /// `SURFACE_CNTL`: swapping outside any surface, per aperture.
    pub const NONSURF_AP0_SWP_16BPP: u32 = 1 << 20;
    pub const NONSURF_AP0_SWP_32BPP: u32 = 1 << 21;
    pub const NONSURF_AP1_SWP_16BPP: u32 = 1 << 22;
    pub const NONSURF_AP1_SWP_32BPP: u32 = 1 << 23;
}

/// Device cycles (7,833,600 a second) in one frame of the display: 60 Hz.
pub const FRAME_CYCLES: u32 = 7_833_600 / 60;
/// The OpenPIC source of the AGP slot's INTA# (the AGP bridge's
/// `interrupt-map` in Open Firmware: device `0x10` -> `0x30`).
pub const IRQ: u32 = 0x30;

/// The DDC lines on `GPIO_MONID` of the AGP boards: pin 3 is SCL, pin 0
/// SDA (the wiring XFree86's `r128` driver uses). A board can wire them
/// elsewhere: [`Rage128::ddc_pins`].
pub const DDC_SCL: u32 = 3;
pub const DDC_SDA: u32 = 0;

/// `DAC_CNTL`'s comparator enable (bit 3) and output (bit 7), as on the
/// Radeon that followed the chip.
pub const DAC_CMP_EN: u32 = 1 << 3;
pub const DAC_CMP_OUTPUT: u32 = 1 << 7;

/// `GEN_INT_STATUS` / `GEN_INT_CNTL` bit of the vertical blank.
pub const VBLANK_INT: u32 = 0x01;

/// PLL register indexes.
pub mod pll {
    pub const PPLL_REF_DIV: usize = 0x03;
    /// The first of the four pixel-clock dividers (`PPLL_DIV_0` to `_3`).
    pub const PPLL_DIV_0: usize = 0x04;
}

/// Saved (in a PCI card's save state): the registers, the PLL, the
/// palette and the display's timing; not the video RAM (a restored card
/// shows black until the Mac OS draws again), the monitor's EDID or the
/// diagnostics.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Rage128 {
    /// The chip (set by the machine from the card's device ID).
    #[serde(skip)]
    pub chip: Chip,
    regs: Vec<u8>,
    pub vram: Vec<u8>,
    #[serde(with = "pll_words")]
    pll: [u32; 64],
    #[serde(with = "crate::bytes::palette")]
    pub palette: [[u8; 3]; 256],
    pal_index: u8,
    pal_phase: u8,
    /// Register writes (offset, value), the first 4096, for diagnostics.
    #[serde(skip)]
    pub log: Vec<(u32, u32)>,
    /// How many writes `log` keeps (4096 unless a diagnostic asks more).
    #[serde(skip, default = "default_log_limit")]
    pub log_limit: usize,
    /// Accesses to `GPIO_MONID`: (is write, value), the first 20,000.
    #[serde(skip)]
    pub gpio_log: Vec<(bool, u32)>,
    /// Frame-buffer window writes per megabyte of the window (diagnostics).
    #[serde(skip, default = "no_counts")]
    pub fb_writes: [u64; 64],
    /// The Radeon's 3D on the host GPU, and the GPU's copy of video RAM
    /// (`None`: drawn on the CPU). Not state: a loaded state's card takes
    /// the one drawing before ([`Rage128::adopt_3d`]).
    #[serde(skip)]
    pub gpu3d: Option<Box<crate::radeon_raster::RadeonMirror>>,
    /// Why the GPU asked for is not drawing (no adapter, no `gpu`
    /// feature).
    #[serde(skip)]
    pub gpu3d_note: Option<String>,
    /// The GPU is wanted and is taken at the first 3D draw
    /// ([`Rage128::want_3d`]).
    #[serde(skip)]
    pub gpu3d_wanted: bool,
    /// Reads per register offset (diagnostics).
    #[serde(skip)]
    pub reads: std::collections::BTreeMap<u32, u64>,
    /// The monitor on the connector (its sense lines).
    pub monitor: crate::ddc::Monitor,
    /// The monitor's DDC EEPROM (its EDID) on the `GPIO_MONID` pins
    /// `ddc_pins`; an empty image is a monitor without DDC.
    #[serde(skip, default = "monitor_edid")]
    pub ddc: crate::ddc::Eeprom,
    /// The `GPIO_MONID` pins the board wires to the DDC lines: (SCL, SDA).
    /// The board's wiring, not state: a restored chip has the AGP boards'
    /// until its card sets its own.
    #[serde(skip, default = "agp_ddc_pins")]
    pub ddc_pins: (u32, u32),
    /// The monitor's EEPROM starts the block again after its header
    /// ([`crate::ddc::Eeprom::header_restart`]): on for the PCI card, whose
    /// Mac OS 9 driver reads it that way. The card's setting, not state.
    #[serde(skip)]
    pub ddc_header_restart: bool,
    /// The frame of the last search for Open Firmware's EDID.
    edid_scanned: u64,
    /// Device cycles into the current frame.
    frame_pos: u32,
    /// The PCI base addresses the bus assigned: frame buffer (BAR0) and
    /// registers (BAR2); `CONFIG_APER_*` and `CONFIG_REG_*` read them.
    pub bars: (u32, u32),
    /// Frames shown (vertical blanks).
    pub frames: u64,
    /// Vertical blanks the driver acknowledged (a write of the pending
    /// `GEN_INT_STATUS` bit back; diagnostics).
    #[serde(skip)]
    pub vblank_acks: u64,
    /// Command-stream dwords written to the PM4 FIFO and not executed yet
    /// (an incomplete packet).
    cce: Vec<u32>,
    /// An indirect buffer the command stream asked for (bus-master offset
    /// and size in dwords): the machine fetches it through the GART
    /// ([`Rage128::gart_address`]) and hands it to
    /// [`Rage128::execute_buffer`]; the PIO stream waits until then.
    pub pending_ib: Option<(u32, u32)>,
    /// Indirect buffers executed (diagnostics).
    pub indirect_buffers: u64,
    /// Type-3 packets executed, by opcode (diagnostics).
    #[serde(skip)]
    pub cce_ops: std::collections::BTreeMap<u32, u64>,
    /// The first type-3 packets the engine does not draw: header and data
    /// (diagnostics).
    #[serde(skip)]
    pub cce_unknown: Vec<Vec<u32>>,
    /// Pixels the 2D engine drew.
    pub engine_pixels: u64,
    /// Writes to the engine's registers (`0x1400` and up, through the
    /// registers or the command stream), by register (diagnostics).
    #[serde(skip)]
    pub engine_writes: std::collections::BTreeMap<u32, u64>,
    /// Drawing packets by brush: (brush type, and for the 8x8 one-bit
    /// brushes the pattern's two dwords) and how often (diagnostics).
    #[serde(skip)]
    pub brushes: std::collections::BTreeMap<(u32, u32, u32), u64>,
    /// While `Some`: every command-stream packet, header first, as executed
    /// (diagnostics; the first 50,000).
    #[serde(skip)]
    pub packets: Option<Vec<Vec<u32>>>,
    /// Rectangles filled by a write to `DST_HEIGHT_WIDTH` (diagnostics).
    pub register_fills: u64,
    /// A blit started through the registers, waiting for its pixels.
    host_blit: Option<HostBlit>,
    /// Blits from host data started through the registers (diagnostics).
    #[serde(skip)]
    pub register_blits: u64,
    /// Copies and fills started by `DST_WIDTH_HEIGHT` (diagnostics).
    #[serde(skip)]
    pub register_copies: u64,
    /// Scaled copies started by `SCALE_DST_HEIGHT_WIDTH` (diagnostics).
    #[serde(skip)]
    pub register_scales: u64,
    /// Where the last small `ARGB4444` or `ARGB8888` picture was scaled to (x, y of its
    /// top left): Mac OS X's pointer when its WindowServer draws it
    /// itself (the I-beam, for one) and leaves the hardware cursor off.
    /// Diagnostics, and where a headless run finds the pointer.
    #[serde(skip)]
    pub sw_cursor: Option<(i32, i32, i32, i32)>,
    /// The Radeon's command processor ([`crate::radeon_cp`]).
    #[serde(skip)]
    pub cp: crate::radeon_cp::CpState,
}

/// A host-data blit started by a write to `DST_HEIGHT_WIDTH`: the
/// `HOSTDATA_BLT` packet the registers describe, and its pixels as they
/// come through `HOST_DATA0`-`7` and `HOST_DATA_LAST`.
#[derive(serde::Serialize, serde::Deserialize)]
struct HostBlit {
    /// The packet's dwords up to and including the count.
    head: Vec<u32>,
    /// Dwords of pixels the rectangle takes.
    need: usize,
    data: Vec<u32>,
}

fn default_log_limit() -> usize {
    4096
}

fn no_counts() -> [u64; 64] {
    [0; 64]
}

fn monitor_edid() -> crate::ddc::Eeprom {
    crate::ddc::Eeprom::new(crate::ddc::edid())
}

fn agp_ddc_pins() -> (u32, u32) {
    (DDC_SCL, DDC_SDA)
}

/// The 64 PLL registers as a list of words.
mod pll_words {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u32; 64], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u32; 64], D::Error> {
        Vec::<u32>::deserialize(d)?
            .try_into()
            .map_err(|_| serde::de::Error::custom("64 PLL registers"))
    }
}

impl Rage128 {
    pub fn new() -> Rage128 {
        let mut r = Rage128 {
            chip: Chip::Rage128,
            regs: vec![0; MMIO_SIZE as usize],
            vram: vec![0; VRAM_BYTES],
            pll: [0; 64],
            palette: [[0; 3]; 256],
            pal_index: 0,
            pal_phase: 0,
            log: Vec::new(),
            log_limit: default_log_limit(),
            gpio_log: Vec::new(),
            fb_writes: [0; 64],
            gpu3d: None,
            gpu3d_note: None,
            gpu3d_wanted: false,
            reads: std::collections::BTreeMap::new(),
            // A VGA monitor with DDC: no sense line is grounded (pin 0 is
            // also SDA). The Mac OS driver goes by the EDID, not the sense code.
            monitor: crate::ddc::Monitor::VGA,
            ddc: crate::ddc::Eeprom::new(crate::ddc::edid()),
            ddc_pins: agp_ddc_pins(),
            ddc_header_restart: false,
            edid_scanned: 0,
            frame_pos: 0,
            bars: (0, 0),
            frames: 0,
            vblank_acks: 0,
            cce: Vec::new(),
            cp: Default::default(),
            pending_ib: None,
            indirect_buffers: 0,
            cce_ops: std::collections::BTreeMap::new(),
            cce_unknown: Vec::new(),
            engine_writes: std::collections::BTreeMap::new(),
            brushes: std::collections::BTreeMap::new(),
            packets: None,
            register_fills: 0,
            host_blit: None,
            register_blits: 0,
            register_copies: 0,
            register_scales: 0,
            sw_cursor: None,
            engine_pixels: 0,
        };
        // Every bit of a pixel is compared and written until the driver
        // says otherwise.
        r.store(reg::CLR_CMP_MASK, !0);
        r.store(reg::DP_WRITE_MASK, !0);
        r
    }

    /// The Radeon 7500: 64 MB of video RAM and a 64 KB register file;
    /// the memory controller places video RAM at 0 in the chip's space.
    pub fn radeon7500() -> Rage128 {
        let mut r = Rage128::new();
        r.chip = Chip::Radeon7500;
        r.regs = vec![0; radeon::MMIO_SIZE as usize];
        r.vram = vec![0; radeon::VRAM_BYTES];
        r.store(reg::CLR_CMP_MASK, !0);
        r.store(reg::DP_WRITE_MASK, !0);
        r.store(
            radeon::MC_FB_LOCATION,
            ((radeon::VRAM_BYTES as u32 - 1) >> 16) << 16,
        );
        r
    }

    /// Make a model of `chip` out of one restored from a save state (which
    /// does not say): the Radeon's register file is the larger one, so a
    /// state that has it needs nothing more than the tag.
    pub fn set_chip(&mut self, chip: Chip) {
        self.chip = chip;
    }

    pub fn is_radeon(&self) -> bool {
        self.chip == Chip::Radeon7500
    }

    /// The frame-buffer BAR's window.
    pub fn fb_window(&self) -> u32 {
        if self.is_radeon() {
            radeon::FB_WINDOW
        } else {
            FB_WINDOW
        }
    }

    /// The register BAR's size.
    pub fn mmio_size(&self) -> u32 {
        if self.is_radeon() {
            radeon::MMIO_SIZE
        } else {
            MMIO_SIZE
        }
    }

    /// Each of the two apertures in the frame-buffer window.
    pub fn aperture(&self) -> u32 {
        if self.is_radeon() {
            radeon::APERTURE
        } else {
            APERTURE
        }
    }

    /// The register file's span: the Rage 128's 8 KB file shows twice in
    /// its BAR; the Radeon's fills its 64 KB.
    fn reg_span(&self) -> u32 {
        if self.is_radeon() {
            radeon::MMIO_SIZE
        } else {
            REG_FILE
        }
    }

    /// A register's stored value, without the side effects of a read.
    pub fn reg(&self, off: u32) -> u32 {
        self.stored(off)
    }

    fn stored(&self, off: u32) -> u32 {
        let o = off as usize & (self.regs.len() - 4);
        u32::from_le_bytes([
            self.regs[o],
            self.regs[o + 1],
            self.regs[o + 2],
            self.regs[o + 3],
        ])
    }

    /// The register file's length in bytes.
    pub(crate) fn reg_file_len(&self) -> usize {
        self.regs.len()
    }

    /// Grow the Radeon's register file to twice the registers the bus
    /// reaches, room for the TCL unit's vector memory (a state saved
    /// before it was kept there has the registers alone).
    pub(crate) fn reserve_tcl(&mut self) {
        let want = 2 * radeon::MMIO_SIZE as usize;
        if self.regs.len() < want {
            self.regs.resize(want, 0);
        }
    }

    /// Store a register's value without a write's side effects.
    pub(crate) fn store_reg(&mut self, off: u32, v: u32) {
        self.store(off, v);
    }

    fn store(&mut self, off: u32, v: u32) {
        let o = off as usize & (self.regs.len() - 4);
        self.regs[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// A register read (the little-endian word).
    pub fn read(&mut self, off: u32) -> u32 {
        let off = off & (self.reg_span() - 1);
        let n = self.reads.entry(off & !3).or_insert(0);
        *n += 1;
        // Engine-area reads, the first few of each, in the write log with
        // bit 31 of the offset set (diagnostics).
        if off & !3 >= 0x700 && *n <= 4 && self.log.len() < self.log_limit {
            let v = self.stored(off & !3);
            self.log.push((off & !3 | 0x8000_0000, v));
        }
        if (0x60..0x70).contains(&(off & !3)) && self.gpio_log.len() < 20_000 {
            let v = if self.is_radeon() && off & !3 != 0x68 {
                self.radeon_gpio(off & !3)
            } else {
                self.read_gpio_monid()
            };
            self.gpio_log.push((false, v | (off & 0xC) << 28));
        }
        if self.is_radeon() {
            if let Some(v) = self.radeon_read(off & !3) {
                return v;
            }
        }
        match off & !3 {
            0x68 => self.read_gpio_monid(),
            reg::DAC_CNTL => {
                // The DAC's load comparator: with DAC_CMP_EN set and a
                // test colour forced, the output is high while a monitor
                // loads the DAC.
                let v = self.stored(reg::DAC_CNTL) & !DAC_CMP_OUTPUT;
                let loaded = v & DAC_CMP_EN != 0
                    && self.stored(reg::DAC_CMP_COLOUR) & 0xFF_FFFF != 0
                    && self.monitor_attached();
                v | if loaded { DAC_CMP_OUTPUT } else { 0 }
            }
            reg::CRTC_STATUS => {
                // Bit 1: in the vertical blank now (the last 5% of the
                // frame); bit 0 latches each vertical blank until cleared.
                let now = u32::from(self.frame_pos >= FRAME_CYCLES / 20 * 19) << 1;
                self.stored(reg::CRTC_STATUS) & 1 | now
            }
            reg::CRTC_VLINE_CRNT_VLINE => {
                // The scan line being drawn (bits 26-16) and the vertical
                // total in the low bits, as the CRTC is programmed.
                let total = (self.stored(reg::CRTC_V_TOTAL_DISP) & 0x7FF) + 1;
                let line =
                    (u64::from(self.frame_pos) * u64::from(total) / u64::from(FRAME_CYCLES)) as u32;
                line.min(0x7FF) << 16 | self.stored(reg::CRTC_VLINE_CRNT_VLINE) & 0x7FF
            }
            reg::CLOCK_CNTL_DATA => {
                let i = (self.stored(reg::CLOCK_CNTL_INDEX) & 0x3F) as usize;
                // PPLL_REF_DIV's ATOMIC_UPDATE bit (15): the update the
                // driver asked for is done at once.
                if i == pll::PPLL_REF_DIV {
                    self.pll[i] & !0x8000
                } else {
                    self.pll[i]
                }
            }
            reg::CONFIG_MEMSIZE => VRAM_BYTES as u32,
            // Where the apertures are. The Mac OS driver finds the second,
            // byte-swapping aperture here when it leaves 8 bits a pixel; a
            // 0 had it paint the grey screen over the system's low memory.
            reg::CONFIG_APER_0_BASE => self.bars.0,
            reg::CONFIG_APER_1_BASE => self.bars.0.wrapping_add(APERTURE),
            reg::CONFIG_APER_SIZE => APERTURE,
            reg::CONFIG_REG_1_BASE => self.bars.1,
            reg::CONFIG_REG_APER_SIZE => REG_FILE,
            reg::PALETTE_DATA => {
                let c = self.palette[usize::from(self.pal_index)];
                u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2])
            }
            // Idle, 64 FIFO slots free.
            reg::GUI_STAT => 0x40,
            // The command processor: idle, its 192-entry FIFO empty. The
            // Mac OS driver waits here for free entries before it draws.
            reg::PM4_STAT => 192,
            o => self.stored(o),
        }
    }

    /// A register write (the little-endian word; `mask` selects the bytes
    /// written).
    pub fn write(&mut self, off: u32, v: u32, mask: u32) {
        let o = off & (self.reg_span() - 4);
        if self.log.len() < self.log_limit {
            // (Left out: the palette's data port and what the vertical-blank
            // handler writes each frame.)
            if !matches!(
                o,
                reg::PALETTE_DATA
                    | radeon::PALETTE_30_DATA
                    | reg::GEN_INT_STATUS
                    | 0x90C
                    | 0xC4C
                    | 0xC50
            ) {
                self.log.push((o, v & mask));
            }
        }
        let merged = (self.stored(o) & !mask) | (v & mask);
        if (0x60..0x70).contains(&o) && self.gpio_log.len() < 20_000 {
            self.gpio_log.push((true, merged | (o & 0xC) << 28));
        }
        if self.is_radeon() && matches!(o, radeon::GPIO_VGA_DDC | radeon::GPIO_DVI_DDC) {
            self.store(o, merged);
            self.radeon_ddc_lines();
            return;
        }
        if self.is_radeon() && o == radeon::PALETTE_30_DATA {
            // The entry's top 8 bits of each component, then the next.
            let c = |shift: u32| (merged >> shift >> 2) as u8;
            self.palette[usize::from(self.pal_index)] = [c(20), c(10), c(0)];
            self.pal_index = self.pal_index.wrapping_add(1);
            return;
        }
        if self.is_radeon() {
            if o == reg::GEN_INT_STATUS && self.stored(o) & v & mask & VBLANK_INT != 0 {
                self.vblank_acks += 1;
            }
            if self.radeon_cp_write(o, merged) {
                return;
            }
            if self.radeon_tcl_write(o, merged) {
                return;
            }
        }
        if o == 0x68 && !self.is_radeon() {
            // The DDC lines as the driver leaves them: open drain, a line
            // is low while its output is enabled with a 0 written.
            let low = |pin: u32| merged >> 16 & (1 << pin) != 0 && merged & (1 << pin) == 0;
            let (scl, sda) = self.ddc_pins;
            self.ddc.header_restart = self.ddc_header_restart;
            self.ddc.lines(!low(scl), !low(sda));
        }
        if o >= 0x1400 && mask == 0xFFFF_FFFF {
            *self.engine_writes.entry(o).or_insert(0) += 1;
        }
        match o {
            reg::PM4_FIFO_DATA_EVEN..reg::PM4_FIFO_DATA_END => {
                self.cce.push(merged);
                self.run_cce();
            }
            reg::HOST_DATA0..=reg::HOST_DATA_LAST => {
                self.store(o, merged);
                self.host_data(merged, o == reg::HOST_DATA_LAST);
            }
            reg::PM4_IW_INDSIZE => {
                self.store(o, merged);
                let off = self.stored(reg::PM4_IW_INDOFF);
                self.pending_ib = Some((off, merged & 0xF_FFFF));
            }
            reg::CLOCK_CNTL_DATA => {
                let idx = self.stored(reg::CLOCK_CNTL_INDEX);
                // Bit 7 of the index enables PLL writes.
                if idx & 0x80 != 0 {
                    let i = (idx & 0x3F) as usize;
                    self.pll[i] = (self.pll[i] & !mask) | (v & mask);
                }
            }
            reg::GEN_INT_STATUS | reg::CRTC_STATUS => {
                // Writing ones acknowledges.
                if o == reg::GEN_INT_STATUS && self.stored(o) & v & mask & VBLANK_INT != 0 {
                    self.vblank_acks += 1;
                }
                let s = self.stored(o) & !(v & mask);
                self.store(o, s);
            }
            reg::PALETTE_INDEX => {
                self.pal_index = merged as u8;
                self.store(o, merged);
            }
            reg::PALETTE_DATA => {
                // One write per entry: 0x00RRGGBB, then the index advances.
                let e = &mut self.palette[usize::from(self.pal_index)];
                *e = [(merged >> 16) as u8, (merged >> 8) as u8, merged as u8];
                self.pal_index = self.pal_index.wrapping_add(1);
                self.pal_phase = 0;
            }
            reg::DP_GUI_MASTER_CNTL => {
                self.store(o, merged);
                self.master_cntl(merged);
            }
            reg::DST_PITCH_OFFSET | reg::SRC_PITCH_OFFSET if self.is_radeon() => {
                self.set_radeon_pitch_offset(o, merged);
            }
            reg::DST_OFFSET | reg::DST_PITCH | reg::SRC_OFFSET | reg::SRC_PITCH
                if self.is_radeon() =>
            {
                self.store(o, merged);
                let po = if matches!(o, reg::DST_OFFSET | reg::DST_PITCH) {
                    reg::DST_PITCH_OFFSET
                } else {
                    reg::SRC_PITCH_OFFSET
                };
                let old = self.stored(po);
                let v = if matches!(o, reg::DST_OFFSET | reg::SRC_OFFSET) {
                    old & !0x3F_FFFF | (merged >> 10) & 0x3F_FFFF
                } else {
                    old & !(0xFF << 22) | ((merged / 64) & 0xFF) << 22
                };
                self.store(po, v);
            }
            reg::DST_HEIGHT_WIDTH => {
                self.store(o, merged);
                if mask == 0xFFFF_FFFF {
                    self.register_draw();
                }
            }
            reg::DST_WIDTH_HEIGHT => {
                self.store(o, merged);
                if mask == 0xFFFF_FFFF {
                    self.register_copy();
                }
            }
            reg::SCALE_DST_HEIGHT_WIDTH => {
                self.store(o, merged);
                if mask == 0xFFFF_FFFF {
                    self.register_scale();
                }
            }
            reg::DST_PITCH_OFFSET_C
            | reg::DP_GUI_MASTER_CNTL_C
            | reg::SC_TOP_LEFT_C
            | reg::SC_BOTTOM_RIGHT_C => {
                self.store(o, merged);
                let to = match o {
                    reg::DST_PITCH_OFFSET_C => reg::DST_PITCH_OFFSET,
                    reg::DP_GUI_MASTER_CNTL_C => reg::DP_GUI_MASTER_CNTL,
                    reg::SC_TOP_LEFT_C => reg::SC_TOP_LEFT,
                    _ => reg::SC_BOTTOM_RIGHT,
                };
                if to == reg::DST_PITCH_OFFSET && self.is_radeon() {
                    self.set_radeon_pitch_offset(to, merged);
                } else {
                    self.store(to, merged);
                }
                if to == reg::DP_GUI_MASTER_CNTL {
                    self.master_cntl(merged);
                }
            }
            _ => self.store(o, merged),
        }
    }

    /// What a `DP_GUI_MASTER_CNTL` word does to other registers, written
    /// by itself or at the head of a drawing packet: bit 28 turns the
    /// colour compare off (`CLR_CMP_CNTL` 0, `CLR_CMP_MASK` all ones) and
    /// bit 30 sets `DP_WRITE_MASK` to all ones. A later write to those
    /// registers stands: the Mac OS driver's highlight writes the control
    /// word with both bits, then the compare and the mask it wants.
    fn master_cntl(&mut self, gmc: u32) {
        if gmc & 1 << 28 != 0 {
            self.store(reg::CLR_CMP_CNTL, 0);
            self.store(reg::CLR_CMP_MASK, !0);
        }
        if gmc & 1 << 30 != 0 {
            self.store(reg::DP_WRITE_MASK, !0);
        }
    }

    /// The registers a drawing operation falls back on.
    fn engine_defaults(&self) -> crate::r128_engine::Defaults {
        let radeon_fb = self
            .is_radeon()
            .then(|| (self.stored(radeon::MC_FB_LOCATION) & 0xFFFF) << 16);
        crate::r128_engine::Defaults {
            offset: self.stored(reg::DEFAULT_OFFSET),
            pitch8: self.stored(reg::DEFAULT_PITCH) & 0x3FF,
            radeon_fb,
            sc_bottom_right: self.stored(reg::DEFAULT_SC_BOTTOM_RIGHT),
            // The Radeon also takes the swap from `DP_SRC_ENDIAN` (bits
            // 1-0: 1 within 16-bit pixels, 2 within 32-bit ones): ATI's
            // Mac OS 9 driver sends its host-data pixels little-endian
            // with 2 there.
            host_big_endian: self.stored(reg::DP_DATATYPE) & 1 << 29 != 0
                || (self.is_radeon() && self.stored(crate::radeon_cp::SRC_ENDIAN) & 3 != 0),
            compare: crate::r128_engine::Compare {
                cntl: self.stored(reg::CLR_CMP_CNTL),
                dst: self.stored(reg::CLR_CMP_CLR_DST),
                mask: self.stored(reg::CLR_CMP_MASK),
            },
            write_mask: self.stored(reg::DP_WRITE_MASK),
            // Source factor SRCALPHA (4), destination INVSRCALPHA (5).
            alpha_blend: self.stored(reg::MISC_3D_STATE_CNTL_REG) >> 16 & 0xFF == 0x54,
            scale_filter: None,
            pitch_bytes: None,
            offset_low: (0, 0),
        }
    }

    /// A write to the Radeon's `SRC_PITCH_OFFSET` or `DST_PITCH_OFFSET`
    /// (`o`): the byte registers `SRC_OFFSET`/`SRC_PITCH` or
    /// `DST_OFFSET`/`DST_PITCH` follow, so they always hold the last
    /// address and pitch written either way (see `register_defaults`).
    fn set_radeon_pitch_offset(&mut self, o: u32, v: u32) {
        self.store(o, v);
        let (offset, pitch) = if o == reg::DST_PITCH_OFFSET {
            (reg::DST_OFFSET, reg::DST_PITCH)
        } else {
            (reg::SRC_OFFSET, reg::SRC_PITCH)
        };
        self.store(offset, (v & 0x3F_FFFF) << 10);
        self.store(pitch, ((v >> 22) & 0xFF) * 64);
    }

    /// [`Rage128::engine_defaults`] for an operation the registers start:
    /// on the Radeon with the exact pitches of `SRC_PITCH` and `DST_PITCH`,
    /// and the parts of `SRC_OFFSET` and `DST_OFFSET` below the 1 KB units
    /// of a pitch/offset dword.
    fn register_defaults(&self) -> crate::r128_engine::Defaults {
        let mut d = self.engine_defaults();
        if self.is_radeon() {
            d.pitch_bytes = Some((
                self.stored(reg::SRC_PITCH) & 0x3FFF,
                self.stored(reg::DST_PITCH) & 0x3FFF,
            ));
            d.offset_low = (
                self.stored(reg::SRC_OFFSET) & 0x3FF,
                self.stored(reg::DST_OFFSET) & 0x3FF,
            );
        }
        d
    }

    /// A write to `DST_HEIGHT_WIDTH` (height<<16 | width) draws that
    /// rectangle at `DST_Y_X` (y<<16 | x) as the registers stand. With the
    /// host as the source (`DP_GUI_MASTER_CNTL` bits 26-24 = 3) it is a
    /// blit whose pixels follow through `HOST_DATA0`-`7`: ATI's driver for
    /// `ATY,Rage128y` draws the Appearance Manager's pictures this way
    /// (icons, radio buttons, pop-up menus, list rows). Otherwise it is a
    /// fill with the brush: the Mac OS drivers draw selection highlights
    /// this way, not with packets.
    fn register_draw(&mut self) {
        if let Some(b) = self.host_blit.take() {
            // A blit left short: draw what came.
            self.finish_host_blit(b);
        }
        let gmc = self.stored(reg::DP_GUI_MASTER_CNTL);
        if (gmc >> 24) & 7 == 3 {
            self.start_host_blit();
        } else {
            self.register_fill();
        }
    }

    /// The head of a drawing packet the registers describe: the control
    /// word, the pitch/offset and scissor dwords it asks for, the brush.
    fn register_packet_head(&self) -> Vec<u32> {
        let gmc = self.stored(reg::DP_GUI_MASTER_CNTL);
        let mut d = vec![gmc];
        if gmc & 1 != 0 {
            d.push(self.stored(reg::SRC_PITCH_OFFSET));
        }
        if gmc & 2 != 0 {
            d.push(self.stored(reg::DST_PITCH_OFFSET));
        }
        if gmc & 4 != 0 {
            d.push(self.stored(reg::SRC_SC_BOTTOM_RIGHT));
        }
        if gmc & 8 != 0 {
            d.push(self.stored(reg::SC_TOP_LEFT));
            d.push(self.stored(reg::SC_BOTTOM_RIGHT));
        }
        let (fg, bg) = (
            self.stored(reg::DP_BRUSH_FRGD_CLR),
            self.stored(reg::DP_BRUSH_BKGD_CLR),
        );
        let pattern = [self.stored(reg::BRUSH_DATA0), self.stored(reg::BRUSH_DATA1)];
        match (gmc >> 4) & 0xF {
            0 => d.extend([bg, fg, pattern[0], pattern[1]]),
            1 => d.extend([fg, pattern[0], pattern[1]]),
            13 => d.push(fg),
            _ => {}
        }
        if gmc & 1 << 31 != 0 {
            d.push(self.stored(reg::BRUSH_Y_X));
        }
        d
    }

    /// The fill of [`Rage128::register_draw`], or with a ROP3 that reads
    /// the source the copy (`BITBLT`) from `SRC_Y_X` (y<<16 | x) to
    /// `DST_Y_X`: Mac OS X 10.2's Radeon driver moves windows and fills
    /// surfaces from one another this way.
    fn register_fill(&mut self) {
        let gmc = self.stored(reg::DP_GUI_MASTER_CNTL);
        let rop = (gmc >> 16) & 0xFF;
        let mut d = self.register_packet_head();
        let yx = self.stored(reg::DST_Y_X);
        let hw = self.stored(reg::DST_HEIGHT_WIDTH);
        let reads_source = (rop >> 2) & 0x33 != rop & 0x33;
        let defaults = self.register_defaults();
        let op = if reads_source {
            // BITBLT's words: source and destination as x<<16 | y, then
            // width<<16 | height.
            let swap = |v: u32| v.rotate_left(16);
            d.extend([swap(self.stored(reg::SRC_Y_X)), swap(yx), swap(hw)]);
            0x92
        } else {
            // PAINT's corners: y1<<16 | x1, then y2<<16 | x2.
            d.push(yx);
            d.push(yx.wrapping_add(hw & 0xFFFF_0000) & 0xFFFF_0000 | (yx + hw) & 0xFFFF);
            0x91
        };
        let drawn = self.engine_packet(op, &d, &defaults);
        self.register_fills += 1;
        if !drawn && self.cce_unknown.len() < 64 {
            d.insert(0, reg::DST_HEIGHT_WIDTH);
            self.cce_unknown.push(d);
        }
    }

    /// A write to `DST_WIDTH_HEIGHT` (width<<16 | height): the copy from
    /// `SRC_X_Y` to `DST_X_Y` (each x<<16 | y) the registers describe, the
    /// `BITBLT` packet they make; a fill (`PAINT_MULTI`) when the ROP
    /// leaves the source out. Mac OS X 10.2's `ATIRage128` driver puts
    /// every window on the screen this way: a copy from the window's
    /// surface in video RAM (`SRC_PITCH_OFFSET`) to the screen
    /// (`DST_PITCH_OFFSET`), under the `_C` GMC and scissor.
    fn register_copy(&mut self) {
        let gmc = self.stored(reg::DP_GUI_MASTER_CNTL);
        let rop = (gmc >> 16) & 0xFF;
        let reads_source = (rop >> 2) & 0x33 != rop & 0x33;
        let mut d = self.register_packet_head();
        let op = if reads_source {
            d.push(self.stored(reg::SRC_X_Y));
            0x92
        } else {
            0x9A
        };
        d.push(self.stored(reg::DST_X_Y));
        d.push(self.stored(reg::DST_WIDTH_HEIGHT));
        self.register_copies += 1;
        let defaults = self.register_defaults();
        let drawn = self.engine_packet(op, &d, &defaults);
        if !drawn && self.cce_unknown.len() < 64 {
            d.insert(0, reg::DST_WIDTH_HEIGHT);
            self.cce_unknown.push(d);
        }
    }

    /// A write to `SCALE_DST_HEIGHT_WIDTH`: the scaled copy the scaler's
    /// registers describe, from `SCALE_OFFSET_0` in the format of
    /// `SCALE_3D_DATATYPE` to `DST_PITCH_OFFSET` under the GMC and scissor:
    /// the `SCALE` packet they make ([`crate::r128_engine::Canvas::scale`]).
    /// Mac OS X's Setup Assistant plays its film this way (a 400x300
    /// `VYUY422` picture drawn at 800x600), filtered (`SCALE_3D_CNTL` = 2:
    /// `SCALE_PIX_BLEND`). The blend factors `SCALE_3D_CNTL` can hold
    /// (bits 23-16) are not modelled; Mac OS X puts them in
    /// `MISC_3D_STATE_CNTL_REG`, which is. Nor are the accumulators'
    /// starting values (`SCALE_HACC`/`VACC`, almost always 0).
    fn register_scale(&mut self) {
        let mut d = self.register_packet_head();
        d.extend([
            0,
            0,
            0,
            self.stored(reg::SCALE_3D_DATATYPE) & 0xF,
            self.stored(reg::SCALE_OFFSET_0),
            self.stored(reg::SCALE_PITCH) & 0x3FF,
            self.stored(reg::SCALE_HACC),
            self.stored(reg::SCALE_X_INC),
            self.stored(reg::SCALE_Y_INC),
            self.stored(reg::SCALE_DST_X_Y),
            self.stored(reg::SCALE_DST_HEIGHT_WIDTH),
        ]);
        self.register_scales += 1;
        let (xy, hw) = (
            self.stored(reg::SCALE_DST_X_Y),
            self.stored(reg::SCALE_DST_HEIGHT_WIDTH),
        );
        if matches!(self.stored(reg::SCALE_3D_DATATYPE) & 0xF, 6 | 15)
            && hw & 0xFFFF <= 64
            && hw >> 16 <= 64
        {
            self.sw_cursor = Some((
                i32::from((xy >> 16) as i16),
                i32::from(xy as i16),
                (hw & 0xFFFF) as i32,
                (hw >> 16) as i32,
            ));
        }
        let mut defaults = self.engine_defaults();
        if self.stored(reg::SCALE_3D_CNTL) & 1 << 8 == 0 {
            let src = self.stored(reg::SCALE_SRC_HEIGHT_WIDTH);
            defaults.scale_filter = Some((src & 0xFFFF, src >> 16));
        }
        let drawn = self.engine_packet(0x96, &d, &defaults);
        if !drawn && self.cce_unknown.len() < 64 {
            d.insert(0, reg::SCALE_DST_HEIGHT_WIDTH);
            self.cce_unknown.push(d);
        }
    }

    /// The blit of [`Rage128::register_draw`]: the `HOSTDATA_BLT` packet
    /// the registers describe, waiting for its pixels. A rectangle takes
    /// its width times its height in pixels of the source, packed (colour
    /// in the destination's format, or one bit each expanded to
    /// `DP_SRC_FRGD_CLR`/`DP_SRC_BKGD_CLR`).
    fn start_host_blit(&mut self) {
        let gmc = self.stored(reg::DP_GUI_MASTER_CNTL);
        let mut head = self.register_packet_head();
        let yx = self.stored(reg::DST_Y_X);
        let hw = self.stored(reg::DST_HEIGHT_WIDTH);
        let bits = if (gmc >> 12) & 3 == 3 {
            crate::r128_engine::bytes_per_pixel((gmc >> 8) & 0xF) * 8
        } else {
            1
        };
        let pixels = u64::from(hw & 0xFFFF) * u64::from(hw >> 16);
        let need = (pixels * u64::from(bits)).div_ceil(32) as usize;
        head.extend([
            self.stored(reg::DP_SRC_FRGD_CLR),
            self.stored(reg::DP_SRC_BKGD_CLR),
            yx,
            hw,
            need as u32,
        ]);
        self.register_blits += 1;
        let blit = HostBlit {
            head,
            need,
            data: Vec::with_capacity(need.min(1 << 16)),
        };
        if need == 0 {
            self.finish_host_blit(blit);
        } else {
            self.host_blit = Some(blit);
        }
    }

    /// A dword through `HOST_DATA0`-`7` or (`last`) `HOST_DATA_LAST`.
    fn host_data(&mut self, v: u32, last: bool) {
        let Some(b) = self.host_blit.as_mut() else {
            return;
        };
        b.data.push(v);
        if last || b.data.len() >= b.need {
            let b = self.host_blit.take().expect("a blit");
            self.finish_host_blit(b);
        }
    }

    fn finish_host_blit(&mut self, b: HostBlit) {
        let mut d = b.head;
        d.extend(b.data);
        let defaults = self.register_defaults();
        let drawn = self.engine_packet(0x94, &d, &defaults);
        if !drawn && self.cce_unknown.len() < 64 {
            d.truncate(16);
            d.insert(0, reg::HOST_DATA0);
            self.cce_unknown.push(d);
        }
    }

    /// Where a byte of the frame-buffer window lands in video RAM: the
    /// window holds two apertures of the same video RAM, each with the byte
    /// swapping `CONFIG_CNTL` gives it (bits 1-0 for aperture 0, 3-2 for
    /// aperture 1: 0 none, 1 within 16-bit pixels, 2 within 32-bit pixels).
    /// Video RAM holds pixels as the chip reads them, little-endian; the
    /// Mac OS writes big-endian pixels through a swapping aperture.
    fn fb_index(&self, o: u32) -> usize {
        ((o % self.aperture()) ^ self.fb_swap(o)) as usize
    }

    /// The byte-address XOR of the aperture `o` is in (0, 1 or 3).
    fn fb_swap(&self, o: u32) -> u32 {
        if self.is_radeon() {
            let s = self.stored(radeon::SURFACE_CNTL);
            let (b16, b32) = if o >= radeon::APERTURE {
                (radeon::NONSURF_AP1_SWP_16BPP, radeon::NONSURF_AP1_SWP_32BPP)
            } else {
                (radeon::NONSURF_AP0_SWP_16BPP, radeon::NONSURF_AP0_SWP_32BPP)
            };
            return if s & b32 != 0 {
                3
            } else if s & b16 != 0 {
                1
            } else {
                0
            };
        }
        let mode = (self.stored(reg::CONFIG_CNTL) >> if o >= APERTURE { 2 } else { 0 }) & 3;
        match mode {
            1 => 1,
            2 => 3,
            _ => 0,
        }
    }

    /// An aligned word's place in video RAM and how its big-endian bytes
    /// are laid there (the swap), when all four are in video RAM: the
    /// direct path of word loads and stores, the same bytes as four
    /// [`Rage128::fb_index`] lookups.
    fn fb_word(&self, o: u32) -> Option<(usize, u32)> {
        let a = (o % self.aperture()) as usize;
        (o & 3 == 0 && a + 4 <= self.vram.len()).then(|| (a, self.fb_swap(o)))
    }

    /// The big-endian bytes of `v` reordered by `swap` (an involution).
    fn swap_word(v: u32, swap: u32) -> u32 {
        match swap {
            0 => v,
            1 => (v >> 8) & 0x00FF_00FF | (v << 8) & 0xFF00_FF00,
            _ => v.swap_bytes(),
        }
    }

    /// A read of `size` bytes from the frame-buffer window at `o`, as a
    /// big-endian value (what the GPU drew there brought down first).
    pub fn fb_read(&mut self, o: u32, size: u8) -> u32 {
        if self.gpu3d.as_ref().is_some_and(|m| m.gpu_pages() != 0) {
            let a = self.fb_index(o) & !3;
            if let Some(m) = self.gpu3d.as_mut() {
                m.pull(&mut self.vram, a, a + 8);
            }
        }
        self.fb_peek(o, size)
    }

    /// [`Rage128::fb_read`] of video RAM as the host has it, without
    /// bringing down what the GPU drew (a debugger's view).
    pub fn fb_peek(&self, o: u32, size: u8) -> u32 {
        if size == 4 {
            if let Some((a, swap)) = self.fb_word(o) {
                let w = &self.vram[a..a + 4];
                return Self::swap_word(u32::from_be_bytes([w[0], w[1], w[2], w[3]]), swap);
            }
        }
        (0..u32::from(size)).fold(0, |v, k| {
            let b = self.vram.get(self.fb_index(o + k)).copied().unwrap_or(0);
            v << 8 | u32::from(b)
        })
    }

    /// A write of `size` bytes (`v`, big-endian) into the frame-buffer
    /// window at `o`.
    pub fn fb_write(&mut self, o: u32, v: u32, size: u8) {
        self.fb_writes[(o >> 20) as usize & 63] += 1;
        if self.gpu3d.is_some() {
            let a = self.fb_index(o) & !3;
            if let Some(m) = self.gpu3d.as_mut() {
                m.pull(&mut self.vram, a, a + 8);
                m.host_wrote(a, a + 8);
            }
        }
        if size == 4 {
            if let Some((a, swap)) = self.fb_word(o) {
                self.vram[a..a + 4].copy_from_slice(&Self::swap_word(v, swap).to_be_bytes());
                return;
            }
        }
        for k in 0..u32::from(size) {
            let i = self.fb_index(o + k);
            if let Some(b) = self.vram.get_mut(i) {
                *b = (v >> (8 * (u32::from(size) - 1 - k))) as u8;
            }
        }
    }

    /// Execute the complete packets of the command stream (the Concurrent
    /// Command Engine fed by PIO through `PM4_FIFO_DATA_EVEN`/`ODD`).
    ///
    /// Packet headers: bits 31-30 the type. Type 0: bits 29-16 the count
    /// less one, bits 14-0 the first register's dword index, bit 15 "the
    /// same register each time"; the data follow. Type 1: two registers
    /// (dword indexes in bits 10-0 and 21-11), two data. Type 2: a filler.
    /// Type 3: bits 15-8 the operation, bits 29-16 the count less one.
    pub fn run_cce(&mut self) {
        loop {
            if self.pending_ib.is_some() {
                // The indirect buffer first: the rest waits.
                return;
            }
            let Some(&h) = self.cce.first() else {
                return;
            };
            let count = ((h >> 16) & 0x3FFF) as usize + 1;
            let need = match h >> 30 {
                0 | 3 => 1 + count,
                1 => 3,
                _ => 1,
            };
            if self.cce.len() < need {
                return;
            }
            let p: Vec<u32> = self.cce.drain(..need).collect();
            self.packet(&p, &mut crate::radeon_cp::Ram(&mut []));
        }
    }

    /// The bus-master address of dword offset `off` of the GART space: the
    /// table at `PCI_GART_PAGE` holds one little-endian page address per
    /// 4 KB page. `entry` reads a word of the table from system memory.
    pub fn gart_address(&self, off: u32, entry: impl Fn(u32) -> u32) -> u32 {
        let table = self.stored(reg::PCI_GART_PAGE) & !0xFFF;
        let page = entry(table.wrapping_add((off >> 12) * 4));
        (page & !0xFFF) | (off & 0xFFF)
    }

    /// Execute an indirect buffer (its dwords, as the card read them), then
    /// carry on with the PIO stream.
    pub fn execute_buffer(&mut self, dwords: &[u32]) {
        self.execute_buffer_with(dwords, &mut crate::radeon_cp::Ram(&mut []));
    }

    /// [`Rage128::execute_buffer`] with the system memory the card's bus
    /// master reaches (`mem`, at bus address 0): a Rage 128 vertex array
    /// behind the PCI GART is read there (`r128_3d`).
    pub fn execute_buffer_with(
        &mut self,
        dwords: &[u32],
        mem: &mut dyn crate::radeon_cp::BusMaster,
    ) {
        self.indirect_buffers += 1;
        let mut at = 0;
        while at < dwords.len() {
            let h = dwords[at];
            let count = ((h >> 16) & 0x3FFF) as usize + 1;
            let need = match h >> 30 {
                0 | 3 => 1 + count,
                1 => 3,
                _ => 1,
            };
            let end = (at + need).min(dwords.len());
            let p = dwords[at..end].to_vec();
            at = end;
            if p.len() == need {
                self.packet(&p, mem);
            }
        }
        self.run_cce();
    }

    /// One complete packet from the Radeon's command processor, which can
    /// reach memory outside video RAM.
    pub(crate) fn radeon_packet(&mut self, p: &[u32], mem: &mut dyn crate::radeon_cp::BusMaster) {
        if p[0] >> 30 == 0 {
            // Register writes; a copy they start from AGP memory reads it
            // through the bus master ([`Rage128::radeon_agp_source`]).
            if let Some(t) = self.packets.as_mut().filter(|t| t.len() < 50_000) {
                t.push(p.to_vec());
            }
            let h = p[0];
            let base = (h & 0x7FFF) << 2;
            for (k, &v) in p[1..].iter().enumerate() {
                let r = if h & 0x8000 != 0 {
                    base
                } else {
                    base + 4 * k as u32
                };
                let staged = if matches!(r, reg::DST_HEIGHT_WIDTH | reg::DST_WIDTH_HEIGHT) {
                    self.radeon_agp_source(r, v, mem)
                } else {
                    None
                };
                self.write(r, v, 0xFFFF_FFFF);
                if let Some((src_po, len)) = staged {
                    self.store(reg::SRC_PITCH_OFFSET, src_po);
                    self.vram.truncate(len);
                }
            }
            return;
        }
        if p[0] >> 30 == 3 && self.radeon_packet3_3d((p[0] >> 8) & 0xFF, &p[1..], mem) {
            if let Some(t) = self.packets.as_mut().filter(|t| t.len() < 50_000) {
                t.push(p.to_vec());
            }
            return;
        }
        self.packet(p, mem);
    }

    /// One complete packet; `mem` is what the card's bus master reaches
    /// outside video RAM (nothing for the PIO stream).
    fn packet(&mut self, p: &[u32], mem: &mut dyn crate::radeon_cp::BusMaster) {
        let h = p[0];
        if let Some(t) = self.packets.as_mut().filter(|t| t.len() < 50_000) {
            t.push(p.to_vec());
        }
        {
            match h >> 30 {
                0 => {
                    let base = (h & 0x7FFF) << 2;
                    let same = h & 0x8000 != 0;
                    for (k, &v) in p[1..].iter().enumerate() {
                        let r = if same { base } else { base + 4 * k as u32 };
                        self.write(r, v, 0xFFFF_FFFF);
                    }
                }
                1 => {
                    self.write((h & 0x7FF) << 2, p[1], 0xFFFF_FFFF);
                    self.write(((h >> 11) & 0x7FF) << 2, p[2], 0xFFFF_FFFF);
                }
                2 => {}
                _ => {
                    let op = (h >> 8) & 0xFF;
                    *self.cce_ops.entry(op).or_insert(0) += 1;
                    // (A 3D packet fed by PIO: `mem` is empty, its memory
                    // video RAM alone.)
                    if self.is_radeon() && self.radeon_packet3_3d(op, &p[1..], mem) {
                        return;
                    }
                    let n = self.cce_ops[&op];
                    if !self.packet3(op, &p[1..], mem) && n <= 6 && self.cce_unknown.len() < 64 {
                        self.cce_unknown.push(p.to_vec());
                    }
                }
            }
        }
    }

    /// A type-3 packet; false for an operation the engine does not draw.
    fn packet3(
        &mut self,
        op: u32,
        data: &[u32],
        mem: &mut dyn crate::radeon_cp::BusMaster,
    ) -> bool {
        if !self.is_radeon() && matches!(op, 0x23 | 0x25) {
            return self.r128_packet3_3d(op, data, mem);
        }
        let drawing = matches!(op, 0x91 | 0x92 | 0x94 | 0x96 | 0x9A | 0x9B | 0x9C);
        if let Some(&gmc) = data.first().filter(|_| drawing) {
            self.master_cntl(gmc);
        }
        let defaults = self.engine_defaults();
        if let Some(&gmc) = data.first().filter(|_| drawing) {
            let brush = (gmc >> 4) & 0xF;
            let pattern = match crate::r128_engine::setup(data, &defaults) {
                Some(s) if brush <= 1 => {
                    let p = s.pattern;
                    (
                        u32::from_le_bytes([p[0], p[1], p[2], p[3]]),
                        u32::from_le_bytes([p[4], p[5], p[6], p[7]]),
                    )
                }
                _ => (0, 0),
            };
            *self
                .brushes
                .entry((brush, pattern.0, pattern.1))
                .or_insert(0) += 1;
        }
        self.engine_packet(op, data, &defaults)
    }

    /// Whether a monitor is plugged in: one with sense lines or an EDID.
    /// The Radeon's own answers to a register read (`None`: as the Rage
    /// 128 answers, or the stored value).
    fn radeon_read(&mut self, o: u32) -> Option<u32> {
        if let Some(v) = self.radeon_cp_read(o) {
            return Some(v);
        }
        Some(match o {
            reg::CONFIG_MEMSIZE => radeon::VRAM_BYTES as u32,
            reg::CONFIG_APER_0_BASE => self.bars.0,
            reg::CONFIG_APER_1_BASE => self.bars.0.wrapping_add(radeon::APERTURE),
            reg::CONFIG_APER_SIZE => radeon::APERTURE,
            reg::CONFIG_REG_APER_SIZE => radeon::MMIO_SIZE,
            // The engine idle, 64 command FIFO entries free.
            radeon::RBBM_STATUS => 0x40,
            radeon::MC_STATUS => 0x07,
            radeon::GPIO_VGA_DDC | radeon::GPIO_DVI_DDC => self.radeon_gpio(o),
            radeon::PALETTE_30_DATA => {
                let c = self.palette[usize::from(self.pal_index)].map(|x| u32::from(x) << 2);
                c[0] << 20 | c[1] << 10 | c[2]
            }
            _ => return None,
        })
    }

    /// A Radeon DDC port as read: the outputs (bit 0 SDA, bit 1 SCL) and
    /// their enables (bits 16, 17) as written, and in bits 8 and 9 the
    /// lines' levels. The monitor's EEPROM is on the VGA connector's port
    /// ([`radeon::GPIO_VGA_DDC`]); a line is low while its output is
    /// enabled with a 0 written, or (SDA) while the EEPROM pulls it down.
    fn radeon_gpio(&self, o: u32) -> u32 {
        let r = self.stored(o);
        let level = |pin: u32| !(r >> 16 & (1 << pin) != 0 && r & (1 << pin) == 0);
        let mut y = u32::from(level(0)) | u32::from(level(1)) << 1;
        if o == radeon::GPIO_VGA_DDC && self.ddc.sda_low && !self.ddc.image.is_empty() {
            y &= !1;
        }
        (r & !0x300) | y << 8
    }

    /// The VGA port's lines as the driver leaves them, to the EEPROM.
    fn radeon_ddc_lines(&mut self) {
        let r = self.stored(radeon::GPIO_VGA_DDC);
        let low = |pin: u32| r >> 16 & (1 << pin) != 0 && r & (1 << pin) == 0;
        self.ddc.lines(!low(1), !low(0));
    }

    fn monitor_attached(&self) -> bool {
        self.monitor != crate::ddc::Monitor::NONE || !self.ddc.image.is_empty()
    }

    /// `GPIO_MONID` as read: the stored output values (bits 3-0), output
    /// enables (19-16) and pin mask (27-24), and in bits 11-8 the level of
    /// each pin. Pins 1, 2 and 0 are the Apple sense lines A, B and C, each
    /// pulled up: low when the driver drives it low, when the monitor
    /// grounds it, or when the line the driver holds low pulls it down.
    fn read_gpio_monid(&self) -> u32 {
        const LINES: [u32; 3] = [1 << 1, 1 << 2, 1 << 0];
        let r = self.stored(0x68);
        let (out, en) = (r & 0xF, (r >> 16) & 0xF);
        let driven_low = |n: usize| en & LINES[n] != 0 && out & LINES[n] == 0;
        let mut level = (out & en) | (!en & 0xF);
        for (n, &bit) in LINES.iter().enumerate() {
            if en & bit != 0 {
                continue;
            }
            let grounded = self.monitor.grounded & (4 >> n) != 0;
            let pulled = (0..3).any(|m| m != n && driven_low(m) && self.monitor.linked(m, n));
            if grounded || pulled {
                level &= !bit;
            }
        }
        // The EEPROM answers on SDA.
        let sda = self.ddc_pins.1;
        if self.ddc.sda_low && !self.ddc.image.is_empty() && en & (1 << sda) == 0 {
            level &= !(1 << sda);
        }
        (r & !0xF00) | level << 8
    }

    /// The vertical blank (once a frame): `GEN_INT_STATUS` bit 0 and the
    /// latched bit of `CRTC_STATUS`; with `GEN_INT_CNTL` bit 0 set the card
    /// interrupts until the driver writes the status bit back.
    pub fn vblank(&mut self) {
        let s = self.stored(reg::GEN_INT_STATUS) | VBLANK_INT;
        self.store(reg::GEN_INT_STATUS, s);
        let c = self.stored(reg::CRTC_STATUS) | 1;
        self.store(reg::CRTC_STATUS, c);
        self.frames += 1;
    }

    /// Advance the display by `cycles` device cycles: a vertical blank
    /// every [`FRAME_CYCLES`].
    pub fn advance(&mut self, cycles: u32) {
        self.frame_pos += cycles;
        while self.frame_pos >= FRAME_CYCLES {
            self.frame_pos -= FRAME_CYCLES;
            self.vblank();
        }
    }

    /// Whether to look for Open Firmware's built-in EDID now: ten times a
    /// guest second, while a monitor with an EDID is attached and before
    /// the Mac OS driver has enabled the card's interrupt.
    pub fn firmware_edid_due(&mut self) -> bool {
        if self.ddc.image.is_empty()
            || self.stored(reg::GEN_INT_CNTL) != 0
            || self.frames < self.edid_scanned + 6
        {
            return false;
        }
        self.edid_scanned = self.frames;
        true
    }

    /// Put the monitor's EDID in place of the one Open Firmware made up.
    ///
    /// Open Firmware's driver for this chip (`ATY,Rage128k`, written for
    /// the iMac) does not read DDC: it gives the node an `EDID` property of
    /// the iMac's built-in display (Apple `0610:9D03`: 640x480 at 117 Hz,
    /// 800x600 at 95 Hz, 1024x768 at 75 Hz), and the Mac OS ATI driver,
    /// which does not read DDC either, offers those modes and calls the
    /// display "iMac". With the property's bytes replaced before the Mac
    /// OS copies the device tree, Monitors offers the attached monitor's
    /// modes. The property lives in Open Firmware's memory at the top of
    /// RAM; the search covers the last 8 MB. Returns the blocks replaced.
    pub fn replace_firmware_edid(&self, ram: &mut [u8]) -> usize {
        const IMAC: [u8; 12] = [
            0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x06, 0x10, 0x03, 0x9D,
        ];
        let e = &self.ddc.image;
        if e.len() < 128 {
            return 0;
        }
        let from = ram.len().saturating_sub(8 << 20);
        // An EDID header (00 FF FF FF FF FF FF 00) at any alignment puts an
        // aligned word of FFFFFFFF or 00FFFFFF inside it, starting 0 to 3
        // bytes after the header: look at aligned words (a quarter of the
        // steps of a byte-by-byte search; this runs ten times a guest
        // second until the driver starts) and check those starts.
        let aligned = (from + 3) & !3;
        let hits: Vec<usize> = ram[aligned..]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                let w = u32::from_be_bytes(**w);
                w == 0xFFFF_FFFF || w == 0x00FF_FFFF
            })
            .map(|(k, _)| aligned + 4 * k)
            .collect();
        let mut n = 0;
        let mut next = from;
        for p in hits {
            for a in p.saturating_sub(3).max(next)..=p {
                if a + 128 <= ram.len() && ram[a..a + 12] == IMAC {
                    ram[a..a + 128].copy_from_slice(&e[..128]);
                    n += 1;
                    next = a + 128;
                    break;
                }
            }
        }
        n
    }

    /// The interrupt line (PCI INTA#): an enabled status bit that the
    /// driver has not acknowledged yet.
    pub fn irq(&self) -> bool {
        let sources = if self.is_radeon() {
            0xFFFF | crate::radeon_cp::cp::SW_INT
        } else {
            0xFFFF
        };
        self.stored(reg::GEN_INT_STATUS) & self.stored(reg::GEN_INT_CNTL) & sources != 0
    }

    /// PLL register `index` (0-63).
    pub fn pll(&self, index: usize) -> u32 {
        self.pll[index & 0x3F]
    }

    /// The pixel clock in kHz from the pixel PLL and a reference of
    /// `reference_khz`: `PPLL_DIV_n` chosen by `CLOCK_CNTL_INDEX` bits 9-8
    /// (feedback divider in bits 10-0, post divider code in 18-16) over
    /// `PPLL_REF_DIV`. The Mac OS driver's clocks come out at the VESA
    /// values with a 29.5 MHz reference (25.12 MHz for 640x480 at 60 Hz,
    /// 135 MHz for 1280x1024 at 75 Hz). `None` with no divider set.
    pub fn pixel_clock(&self, reference_khz: u32) -> Option<u32> {
        let sel = (self.stored(reg::CLOCK_CNTL_INDEX) >> 8) & 3;
        let div = self.pll[pll::PPLL_DIV_0 + sel as usize];
        let reference = self.pll[pll::PPLL_REF_DIV] & 0x3FF;
        let post = [1, 2, 4, 8, 3, 0, 6, 12][(div >> 16 & 7) as usize];
        let feedback = div & 0x7FF;
        (reference != 0 && post != 0 && feedback != 0).then(|| {
            (u64::from(reference_khz) * u64::from(feedback) / u64::from(reference * post)) as u32
        })
    }

    /// The displayed mode: (width, height, bits per pixel, frame offset,
    /// pitch in bytes), from the CRTC registers, if the CRTC is on.
    pub fn mode(&self) -> Option<(u32, u32, u32, u32, u32)> {
        let gen = self.stored(reg::CRTC_GEN_CNTL);
        // CRTC_EN (bit 25).
        if gen & (1 << 25) == 0 {
            return None;
        }
        let h = self.stored(reg::CRTC_H_TOTAL_DISP);
        let v = self.stored(reg::CRTC_V_TOTAL_DISP);
        let width = ((h >> 16) & 0x1FF) * 8 + 8;
        let height = ((v >> 16) & 0x7FF) + 1;
        // CRTC_PIX_WIDTH, bits 10-8: 2 = 8, 3 = 15, 4 = 16, 5 = 24, 6 = 32
        // (15 is 1-5-5-5 and 16 is 5-6-5, both two bytes a pixel).
        let bpp: u32 = match (gen >> 8) & 7 {
            2 => 8,
            3 => 15,
            4 => 16,
            5 => 24,
            6 => 32,
            _ => 8,
        };
        let offset = if self.is_radeon() {
            // DISPLAY_BASE_ADDR in the chip's space, less where the memory
            // controller put video RAM there, plus the CRTC's offset.
            let fb = (self.stored(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
            let base = self.stored(radeon::DISPLAY_BASE_ADDR).wrapping_sub(fb);
            base.wrapping_add(self.stored(reg::CRTC_OFFSET) & 0x07FF_FFFF) % self.vram.len() as u32
        } else {
            self.stored(reg::CRTC_OFFSET) & 0x03FF_FFFF
        };
        // CRTC_PITCH: units of 8 pixels.
        let pitch = (self.stored(reg::CRTC_PITCH) & 0x3FF) * 8 * bpp.div_ceil(8);
        Some((width, height, bpp, offset, pitch))
    }
}

impl Rage128 {
    /// The displayed picture as 0x00RRGGBB pixels, row after row, with its
    /// width and height (`None` while the CRTC is off).
    pub fn frame_xrgb(&self) -> Option<(u32, u32, Vec<u32>)> {
        let mut out = Vec::new();
        let (w, h) = self.render_xrgb(&mut out)?;
        Some((w, h, out))
    }

    /// [`Rage128::frame_xrgb`] into a buffer the caller keeps (resized to
    /// the picture), so a frame a sixtieth of a second costs no allocation;
    /// the width and height, or `None` while the CRTC is off. A row that
    /// runs off the end of video RAM shows black from there on.
    pub fn render_xrgb(&self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        let (w, h, bpp, offset, pitch) = self.mode()?;
        let (wu, bytes) = (w as usize, bpp.div_ceil(8) as usize);
        out.clear();
        out.resize(wu * h as usize, 0);
        let clut: [u32; 256] = std::array::from_fn(|i| {
            let [r, g, b] = self.palette[i];
            u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
        });
        for (y, dst) in out.chunks_exact_mut(wu).enumerate() {
            let row = offset as usize + y * pitch as usize;
            let src = self.vram.get(row..).unwrap_or_default();
            let src = &src[..src.len().min(wu * bytes)];
            match bpp {
                8 => {
                    for (d, &i) in dst.iter_mut().zip(src) {
                        *d = clut[usize::from(i)];
                    }
                }
                15 => {
                    // x1r5g5b5, little-endian as the chip reads it.
                    for (d, p) in dst.iter_mut().zip(src.as_chunks::<2>().0) {
                        let v = usize::from(u16::from_le_bytes(*p));
                        *d = EXPAND5[v >> 10 & 31] << 16
                            | EXPAND5[v >> 5 & 31] << 8
                            | EXPAND5[v & 31];
                    }
                }
                16 => {
                    // r5g6b5.
                    for (d, p) in dst.iter_mut().zip(src.as_chunks::<2>().0) {
                        let v = usize::from(u16::from_le_bytes(*p));
                        *d = EXPAND5[v >> 11 & 31] << 16
                            | EXPAND6[v >> 5 & 63] << 8
                            | EXPAND5[v & 31];
                    }
                }
                24 => {
                    // B, G, R in memory order.
                    for (d, p) in dst.iter_mut().zip(src.as_chunks::<3>().0) {
                        *d = u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]);
                    }
                }
                _ => {
                    // xRGB as a little-endian word: B, G, R, x.
                    for (d, p) in dst.iter_mut().zip(src.as_chunks::<4>().0) {
                        *d = u32::from_le_bytes(*p) & 0xFF_FFFF;
                    }
                }
            }
        }
        if self.is_radeon() {
            self.draw_overlay(w, h, bpp, out);
        }
        self.draw_cursor(w, h, out);
        Some((w, h))
    }

    /// What a presentation pass on the host GPU needs to make the picture
    /// [`Self::render_xrgb`] makes (`radeon_present.wgsl`): the mode
    /// (width, height, depth, offset, pitch), the overlay at word 5 (on,
    /// window, format, source size, first column, planes, pitches, key
    /// control, key range), the cursor at 22 (on, image, position, the
    /// hidden columns and rows, colour mode, `CUR_CLR0`, `CUR_CLR1`), the
    /// palette at 32. `None` while the CRTC is off.
    pub fn present_words(&self) -> Option<Vec<u32>> {
        let (w, h, bpp, offset, pitch) = self.mode()?;
        let mut p = vec![0u32; 32 + 256];
        p[..5].copy_from_slice(&[w, h, bpp, offset, pitch]);
        if let Some(o) = self.overlay().filter(|_| self.is_radeon()) {
            let (x0, y0, x1, y1) = o.window;
            p[5..22].copy_from_slice(&[
                1,
                x0 as u32,
                y0 as u32,
                x1 as u32,
                y1 as u32,
                o.format,
                o.source.0,
                o.source.1,
                o.left,
                o.planes[0] as u32,
                o.planes[1] as u32,
                o.planes[2] as u32,
                o.pitches[0] as u32,
                o.pitches[1] as u32,
                self.stored(ov0::KEY_CNTL),
                self.stored(ov0::GRPH_KEY_CLR_LOW) & 0xFF_FFFF,
                self.stored(ov0::GRPH_KEY_CLR_HIGH) & 0xFF_FFFF,
            ]);
        }
        if self.stored(reg::CRTC_GEN_CNTL) & 1 << 16 != 0 {
            let mut base = (self.stored(reg::CUR_OFFSET) & 0x03FF_FFF0) as usize;
            let mut mode = 0;
            if self.is_radeon() {
                let fb = (self.stored(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
                let display = self.stored(radeon::DISPLAY_BASE_ADDR).wrapping_sub(fb);
                base = (base + display as usize) % self.vram.len().max(1);
                mode = self.stored(reg::CRTC_GEN_CNTL) >> radeon::CUR_MODE_SHIFT & 7;
            }
            let posn = self.stored(reg::CUR_HORZ_VERT_POSN);
            let off = self.stored(reg::CUR_HORZ_VERT_OFF);
            p[22..31].copy_from_slice(&[
                1,
                base as u32,
                posn >> 16 & 0x7FF,
                posn & 0xFFF,
                off >> 16 & 0x3F,
                off & 0x3F,
                mode,
                self.stored(reg::CUR_CLR0) & 0xFF_FFFF,
                self.stored(reg::CUR_CLR1) & 0xFF_FFFF,
            ]);
        }
        for (i, [r, g, b]) in self.palette.iter().enumerate() {
            p[32 + i] = u32::from(*r) << 16 | u32::from(*g) << 8 | u32::from(*b);
        }
        Some(p)
    }

    /// The video overlay, while `OV0_SCALE_CNTL` turns its scaler on
    /// (registers: [`ov0`]). Not modelled: the video key, the filters (the
    /// source is sampled at the nearest pixel), brightness and saturation,
    /// and the accumulators' sub-pixel starts.
    pub fn overlay(&self) -> Option<Overlay> {
        let cntl = self.stored(ov0::SCALE_CNTL);
        if cntl & ov0::SCALER_ENABLE == 0 {
            return None;
        }
        let (start, end) = (self.stored(ov0::Y_X_START), self.stored(ov0::Y_X_END));
        let xy = |v: u32| ((v & 0xFFF) as i32 - 8, (v >> 16 & 0xFFF) as i32);
        let ((x0, y0), (x1, y1)) = (xy(start), xy(end));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let cols = self.stored(ov0::P1_X_START_END);
        let (left, right) = (cols >> 16 & 0xFFF, cols & 0xFFF);
        let width = (right + 1).saturating_sub(left).max(1);
        let v_inc = match self.stored(ov0::V_INC) & 0x03FF_FFFF {
            0 => 1 << 20,
            v => u64::from(v),
        };
        let height = ((y1 - y0) as u64 * v_inc).div_ceil(1 << 20).clamp(1, 4096) as u32;
        let len = self.vram.len().max(1);
        let plane = |r: u32| (self.stored(r) & 0x03FF_FFF0) as usize % len;
        Some(Overlay {
            window: (x0, y0, x1, y1),
            format: cntl >> 8 & 15,
            source: (width, height),
            left,
            planes: [
                plane(ov0::VID_BUF0_BASE_ADRS),
                plane(ov0::VID_BUF1_BASE_ADRS),
                plane(ov0::VID_BUF2_BASE_ADRS),
            ],
            pitches: [
                (self.stored(ov0::VID_BUF_PITCH0_VALUE) & 0xFFFF) as usize,
                (self.stored(ov0::VID_BUF_PITCH1_VALUE) & 0xFFFF) as usize,
            ],
        })
    }

    /// The overlay's video over the picture, where the keys let it show:
    /// with the graphics key's function 4, where the picture's colour is
    /// inside `OV0_GRPH_KEY_CLR_LOW` to `HIGH` (compared in the bits the
    /// picture's depth has).
    fn draw_overlay(&self, w: u32, h: u32, bpp: u32, out: &mut [u32]) {
        let Some(o) = self.overlay() else {
            return;
        };
        let key = self.stored(ov0::KEY_CNTL);
        let (low, high) = (
            self.stored(ov0::GRPH_KEY_CLR_LOW) & 0xFF_FFFF,
            self.stored(ov0::GRPH_KEY_CLR_HIGH) & 0xFF_FFFF,
        );
        // The bits of a channel the picture's depth holds: red, green,
        // blue.
        let bits: [u32; 3] = match bpp {
            15 => [0xF8; 3],
            16 => [0xF8, 0xFC, 0xF8],
            _ => [0xFF; 3],
        };
        let inside = |p: u32| {
            (0..3).all(|k| {
                let (shift, m) = (16 - 8 * k, bits[k as usize]);
                let c = |v: u32| v >> shift & m;
                (c(low)..=c(high)).contains(&c(p))
            })
        };
        let test = |f: u32, p: u32| match f & 7 {
            1 => true,
            4 => inside(p),
            5 => !inside(p),
            _ => false,
        };
        let shows = |p: u32| {
            // The video key compares the video's own colour: only its
            // constant functions are told apart.
            let (video, graphics) = (key & 7 == 1, test(key >> 4, p));
            if key & 1 << 8 != 0 {
                video && graphics
            } else {
                video || graphics
            }
        };
        let byte = |at: usize| self.vram.get(at).copied().unwrap_or(0);
        let word =
            |at: usize, n: usize| (0..n).fold(0u32, |v, k| v | u32::from(byte(at + k)) << (8 * k));
        let (x0, y0, x1, y1) = o.window;
        let (dw, dh) = ((x1 - x0) as u64, (y1 - y0) as u64);
        let (sw, sh) = (u64::from(o.source.0), u64::from(o.source.1));
        for y in y0.max(0)..y1.min(h as i32) {
            let sy = ((y - y0) as u64 * sh / dh) as usize;
            for x in x0.max(0)..x1.min(w as i32) {
                let p = &mut out[(y as u32 * w + x as u32) as usize];
                if !shows(*p) {
                    continue;
                }
                let sx = o.left as usize + ((x - x0) as u64 * sw / dw) as usize;
                let row = o.planes[0] + sy * o.pitches[0];
                *p = match o.format {
                    3 => {
                        let v = word(row + 2 * sx, 2) as usize;
                        EXPAND5[v >> 10 & 31] << 16 | EXPAND5[v >> 5 & 31] << 8 | EXPAND5[v & 31]
                    }
                    4 => {
                        let v = word(row + 2 * sx, 2) as usize;
                        EXPAND5[v >> 11 & 31] << 16 | EXPAND6[v >> 5 & 63] << 8 | EXPAND5[v & 31]
                    }
                    6 => word(row + 4 * sx, 4) & 0xFF_FFFF,
                    10 => {
                        let c = (sy / 2) * o.pitches[1] + sx / 2;
                        yuv_xrgb(byte(row + sx), byte(o.planes[1] + c), byte(o.planes[2] + c))
                    }
                    11 | 12 => {
                        // Two pixels in four bytes share their U and V.
                        let at = row + 4 * (sx / 2);
                        let b = [0, 1, 2, 3].map(|k| byte(at + k));
                        let (ys, u, v) = if o.format == 11 {
                            ([b[0], b[2]], b[1], b[3])
                        } else {
                            ([b[1], b[3]], b[0], b[2])
                        };
                        yuv_xrgb(ys[sx & 1], u, v)
                    }
                    _ => continue,
                };
            }
        }
    }

    /// The hardware cursor over the picture, while `CRTC_GEN_CNTL` bit 16
    /// enables it: 64x64 pixels at `CUR_OFFSET` in video RAM, each row eight
    /// bytes of AND mask then eight of XOR mask, most significant bit first
    /// (AND 0 shows `CUR_CLR0` or, with XOR 1, `CUR_CLR1`; AND 1 leaves the
    /// screen, or inverts it with XOR 1). `CUR_HORZ_VERT_POSN` places it
    /// (x<<16|y); `CUR_HORZ_VERT_OFF` skips its first columns and rows when
    /// it hangs off the top or left edge, the rows also skipped through
    /// `CUR_OFFSET`. The offset's low four bits are not used: a row is 16
    /// bytes. (Mac OS X 10.2's driver adds 2 bytes per row hidden at the top
    /// edge, 8 for 4; taken as an address, the AND mask came from the XOR
    /// plane and the cursor showed as a black square.)
    fn draw_cursor(&self, w: u32, h: u32, out: &mut [u32]) {
        if self.stored(reg::CRTC_GEN_CNTL) & 1 << 16 == 0 {
            return;
        }
        let mut base = (self.stored(reg::CUR_OFFSET) & 0x03FF_FFF0) as usize;
        let posn = self.stored(reg::CUR_HORZ_VERT_POSN);
        let off = self.stored(reg::CUR_HORZ_VERT_OFF);
        let (px, py) = ((posn >> 16 & 0x7FF) as i32, (posn & 0xFFF) as i32);
        let (ox, oy) = ((off >> 16 & 0x3F) as i32, (off & 0x3F) as i32);
        if self.is_radeon() {
            // The Radeon's cursor image is counted from the displayed
            // frame's base (`DISPLAY_BASE_ADDR`, less where video RAM sits
            // in the chip's space).
            let fb = (self.stored(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
            let display = self.stored(radeon::DISPLAY_BASE_ADDR).wrapping_sub(fb);
            base = (base + display as usize) % self.vram.len();
            let mode = self.stored(reg::CRTC_GEN_CNTL) >> radeon::CUR_MODE_SHIFT & 7;
            if mode != 0 {
                self.draw_argb_cursor(base, (px, py), (ox, oy), mode, (w, h), out);
                return;
            }
        }
        let colour = |r: u32| self.stored(r) & 0xFF_FFFF;
        let (c0, c1) = (colour(reg::CUR_CLR0), colour(reg::CUR_CLR1));
        for row in 0..64 - oy {
            let line = base + row as usize * 16;
            for col in ox..64 {
                let bit = |k: usize| {
                    let b = self
                        .vram
                        .get(line + k + col as usize / 8)
                        .copied()
                        .unwrap_or(0);
                    b >> (7 - col % 8) & 1 != 0
                };
                let (and, xor) = (bit(0), bit(8));
                let (x, y) = (px + col - ox, py + row);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let p = &mut out[(y as u32 * w + x as u32) as usize];
                *p = match (and, xor) {
                    (false, false) => c0,
                    (false, true) => c1,
                    (true, false) => *p,
                    (true, true) => !*p & 0xFF_FFFF,
                };
            }
        }
    }

    /// The Radeon's 64x64 colour cursor: one little-endian ARGB word a
    /// pixel, 256 bytes a row, blended over the picture by its alpha
    /// (`mode` 3: the colour is already multiplied by the alpha, as Mac OS
    /// X's ATI driver writes it; 1 and 2: not). Pixels of alpha 0 are left
    /// out in every mode (Mac OS 9's driver writes its cursor in mode 3
    /// with straight colour: opaque pixels and clear white ones).
    fn draw_argb_cursor(
        &self,
        base: usize,
        (px, py): (i32, i32),
        (ox, oy): (i32, i32),
        mode: u32,
        (w, h): (u32, u32),
        out: &mut [u32],
    ) {
        for row in 0..64 - oy {
            for col in ox..64 {
                let (x, y) = (px + col - ox, py + row);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let at = base + (row as usize * 64 + col as usize) * 4;
                let Some(b) = self.vram.get(at..at + 4) else {
                    continue;
                };
                let argb = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                let a = argb >> 24;
                // A clear pixel leaves the picture alone in every mode: ATI's
                // Mac OS 9 driver uses mode 3 too, with straight colour, and
                // its clear pixels are white with alpha 0.
                if a == 0 {
                    continue;
                }
                let p = &mut out[(y as u32 * w + x as u32) as usize];
                let blend = |shift: u32| {
                    let (s, d) = (argb >> shift & 0xFF, *p >> shift & 0xFF);
                    let s = if mode == 3 { s } else { s * a / 255 };
                    (s + d * (255 - a) / 255).min(255) << shift
                };
                *p = blend(16) | blend(8) | blend(0);
            }
        }
    }
}

/// A 5-bit colour component scaled to 8 bits (`c * 255 / 31`).
static EXPAND5: [u32; 32] = expand::<32>();
/// A 6-bit one (`c * 255 / 63`).
static EXPAND6: [u32; 64] = expand::<64>();

const fn expand<const N: usize>() -> [u32; N] {
    let mut t = [0; N];
    let mut c = 0;
    while c < N {
        t[c] = (c * 255 / (N - 1)) as u32;
        c += 1;
    }
    t
}

impl Default for Rage128 {
    fn default() -> Self {
        Rage128::new()
    }
}

/// Where Mac OS X's arrow pointer is drawn in an `XRGB` frame `w` pixels
/// wide: its tip, the hot spot. The arrow is black with a white outline;
/// its first eight rows are 1 to 8 black pixels from the tip's column,
/// each run followed by a white one (and, off the screen's left edge, a
/// white one before it). Of several matches, the one nearest `near`.
pub fn find_arrow(w: u32, h: u32, px: &[u32], near: Option<(i32, i32)>) -> Option<(i32, i32)> {
    let (w, h) = (w as usize, h as usize);
    let channels = |p: u32| [p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF];
    let black = |p: u32| channels(p).iter().all(|&c| c < 0x30);
    let white = |p: u32| channels(p).iter().all(|&c| c > 0xE0);
    let at = |x: usize, y: usize| px[y * w + x];
    let mut best: Option<((i32, i32), i64)> = None;
    for y in 0..h.saturating_sub(8) {
        for x in 0..w.saturating_sub(9) {
            if !black(at(x, y)) {
                continue;
            }
            let arrow = (0..8).all(|k| {
                (0..=k).all(|j| black(at(x + j, y + k)))
                    && white(at(x + k + 1, y + k))
                    && (x == 0 || white(at(x - 1, y + k)))
            });
            if arrow {
                let p = (x as i32, y as i32);
                let d = near.map_or(0, |(nx, ny)| {
                    i64::from(nx - p.0).pow(2) + i64::from(ny - p.1).pow(2)
                });
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((p, d));
                }
            }
        }
    }
    best.map(|(p, _)| p)
}

#[cfg(test)]
mod tests;
