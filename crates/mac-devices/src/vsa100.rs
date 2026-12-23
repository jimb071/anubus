//! A 3dfx Voodoo4 4500 or Voodoo5 5500 PCI card (VSA-100, `121A:0009`),
//! Mac edition: the display side, enough for the card's expansion ROM (the
//! MacVoodoo FCode with its `driver,AAPL,MacOS,PowerPC`) and the Mac OS to
//! run it as a monitor. Written from the Banshee/Voodoo3 family's register
//! interface, which the VSA-100 extends; what the Mac driver was seen to use
//! is in `docs/ppc-g4.md`.
//!
//! PCI: class `030000`; BAR 0 the 32 MB register window (I/O registers
//! `0000000-007FFFF`, the command FIFO's `0080000-00FFFFF`, the 2D engine
//! `0100000-01FFFFF`, the 3D registers `0200000-05FFFFF`), BAR 1 the linear
//! frame buffer (the chip's memory, 32 MB), BAR 2 256 bytes of I/O (the
//! I/O registers again), INTA#.
//!
//! The Voodoo5 5500 has two VSA-100s, each with its own registers, command
//! FIFOs and 32 MB (64 MB on the card): the master is PCI function 0, the
//! second chip function 1 (`Vsa100::slave`; its windows are the card's
//! windows 8 and up: its registers, its memory raw, and the I/O window it
//! shares with the master, software turning their I/O decoding on one at a
//! time). The second chip takes the writes the bus carries to the
//! master's windows while `cfgInitEnable` has it snoop them ([`cfg`]):
//! that is how both get the same registers, command FIFO words and
//! textures. `chipMask` (3D register `214`) chooses which chips take 3D
//! register writes, triangles and memory packets; `sliCtrl` (`20C`), set
//! for each chip through it, has each draw only its bands of lines and
//! keep them one after another in its own memory
//! (`voodoo2::Sli`); `cfgVideoCtrl0`-`2` have the master show each line
//! from the chip that drew it ([`Vsa100::frame`]). Without that the
//! master alone draws and shows, as for the desktop.
//!
//! The I/O registers: `status` (`00`: FIFO free, the vertical retrace,
//! idle), the init, PLL and DRAM registers kept as written, `dacAddr`/
//! `dacData` (`50`/`54`) the 512-entry colour table, `vidProcCfg` (`5C`:
//! bit 0 the video processor on, bit 1 the cursor's mode (0 AND/XOR, 1 two
//! colours), bits 20-18 the desktop's pixel format (8 bits through the
//! colour table, 16 RGB565, 24, 32), bit 13 the table's upper half, bit 27
//! the hardware cursor on), `hwCurPatAddr`/`hwCurLoc`/`hwCurC0`/`hwCurC1`
//! (`60-6C`: a 64x64 two-plane pattern placed with its bottom-right corner
//! at the location, less 63), `vidCurrentLine` (`94`), `vidScreenSize`
//! (`98`: width bits 11-0, height 23-12), `vidDesktopStartAddr` (`E4`),
//! `vidDesktopOverlayStride` (`E8`: the desktop's bytes a line in bits
//! 14-0). `miscInit0` bit 30 swaps the 16-bit halves and bit 31 the bytes of
//! host accesses to the frame buffer (a big-endian host's pixels). Register
//! `38` reads back with bit 22 set, which MacVoodoo's Mac OS driver waits
//! for. `intrCtrl` (3D register 1): the vertical sync's rising (bit 2,
//! status bit 8) and falling (bit 3, status bit 9) edges pull the
//! interrupt pin (bit 31, active low), which software writes high again.
//!
//! The 2D engine: `dstBaseAddr`, `dstFormat` (stride bits 13-0, pixel
//! format 18-16), `srcBaseAddr`/`srcFormat`, `srcXY`, `dstSize`, `dstXY`,
//! `colorFore`/`colorBack`, the clip rectangles `clip0Min`/`clip0Max` and
//! `clip1Min`/`clip1Max`, `command` (bits 3-0: 1 screen-to-screen blit, 3
//! host-to-screen blit, 5 rectangle fill; bit 8 starts it at once, else
//! `dstXY` or the launch area does, and a host blit takes its data
//! through the launch area from the command on; bit 16 a monochrome source's 0s left
//! alone; bit 23 the clip rectangle; bits 31-24 the ROP3, applied for all
//! 256 values with a solid pattern of `colorFore`). A screen-to-screen or
//! host blit's source may be monochrome (`srcFormat` 0), expanded to
//! `colorFore`/`colorBack`. Patterns other than solid, lines and polygons
//! are taken and dropped. The command FIFOs report themselves drained; the 3D
//! registers are kept, nothing is drawn with them.

use crate::pci::{PciCard, PciFunction};

pub const VENDOR: u16 = 0x121A;
pub const DEVICE: u16 = 0x0009;
pub const CLASS: u32 = 0x03_0000;
pub const REG_WINDOW: u32 = 32 << 20;
/// swapbufferCMD's word in the 3D registers.
const SWAPBUFFER_CMD: usize = 0x128 / 4;
/// Device cycles a frame (60 Hz at the G4's 7.8336 MHz device clock).
pub const FRAME_CYCLES: u32 = 7_833_600 / 60;

/// The frame buffer's window (BAR 1): the card's memory, and from
/// [`LFB_SWAPPED`] up the same memory with each word's bytes reversed.
pub const LFB_WINDOW: u32 = 128 << 20;
/// Where the byte-reversed view of the memory starts in the window.
pub const LFB_SWAPPED: u32 = 64 << 20;
/// A second chip's own frame buffer window (function 1's BAR 1).
pub const SLAVE_LFB_WINDOW: u32 = 64 << 20;

/// The colour level from which the DAC's sense comparator trips with a
/// monitor's load on the output.
pub const SENSE_LEVEL: u32 = 0x80;

/// I/O register byte offsets.
pub mod io {
    pub const STATUS: u32 = 0x00;
    pub const PCI_INIT0: u32 = 0x04;
    pub const LFB_MEMORY_CONFIG: u32 = 0x0C;
    pub const MISC_INIT0: u32 = 0x10;
    pub const MISC_INIT1: u32 = 0x14;
    pub const DRAM_INIT0: u32 = 0x18;
    pub const DRAM_INIT1: u32 = 0x1C;
    pub const VGA_INIT0: u32 = 0x28;
    pub const VGA_INIT1: u32 = 0x2C;
    /// Not in the Banshee/Voodoo3 register list (reserved there). MacVoodoo's
    /// Mac OS driver writes 1 here after setting the desktop mode and
    /// requires bit 22 ([`REG_38_READY`]) when it reads the register back,
    /// else it fails the open. What the bit reports on the VSA-100 is not
    /// known; the model always shows it.
    pub const REG_38: u32 = 0x38;
    /// The bit of [`REG_38`] the driver waits for.
    pub const REG_38_READY: u32 = 1 << 22;
    pub const PLL_CTRL0: u32 = 0x40;
    pub const DAC_MODE: u32 = 0x4C;
    pub const DAC_ADDR: u32 = 0x50;
    pub const DAC_DATA: u32 = 0x54;
    pub const VID_PROC_CFG: u32 = 0x5C;
    pub const HW_CUR_PAT_ADDR: u32 = 0x60;
    pub const HW_CUR_LOC: u32 = 0x64;
    pub const HW_CUR_C0: u32 = 0x68;
    pub const HW_CUR_C1: u32 = 0x6C;
    pub const VID_CURRENT_LINE: u32 = 0x94;
    pub const VID_SCREEN_SIZE: u32 = 0x98;
    pub const VID_DESKTOP_START_ADDR: u32 = 0xE4;
    pub const VID_DESKTOP_OVERLAY_STRIDE: u32 = 0xE8;
}

/// intrCtrl (3D register 1) bits.
pub mod intr {
    /// The vertical sync's rising edge interrupts; its status.
    pub const VSYNC_RISE: u32 = 1 << 2;
    pub const VSYNC_RISE_SEEN: u32 = 1 << 8;
    /// The falling edge (the end of the retrace); its status.
    pub const VSYNC_FALL: u32 = 1 << 3;
    pub const VSYNC_FALL_SEEN: u32 = 1 << 9;
    /// The interrupt pin, active low: the chip clears it to interrupt,
    /// software sets it again when it has handled the interrupt.
    pub const PIN_INACTIVE: u32 = 1 << 31;
}

/// Command FIFO register word indices (from `0080000`).
pub mod cmd {
    pub const BASE_ADDR0: usize = 0x20 / 4;
    pub const BASE_SIZE0: usize = 0x24 / 4;
    pub const BUMP0: usize = 0x28 / 4;
    pub const RD_PTR_L0: usize = 0x2C / 4;
    pub const A_MAX0: usize = 0x3C / 4;
    pub const DEPTH0: usize = 0x44 / 4;
    /// FIFO 1's registers are FIFO 0's, this many words on (`0x50`).
    pub const FIFO_STRIDE: usize = 0x30 / 4;
}

/// 2D register byte offsets (from `0100000`).
pub mod r2d {
    pub const STATUS: u32 = 0x00;
    pub const CLIP0_MIN: u32 = 0x08;
    pub const CLIP0_MAX: u32 = 0x0C;
    pub const DST_BASE_ADDR: u32 = 0x10;
    pub const DST_FORMAT: u32 = 0x14;
    pub const SRC_BASE_ADDR: u32 = 0x34;
    pub const CLIP1_MIN: u32 = 0x4C;
    pub const CLIP1_MAX: u32 = 0x50;
    pub const SRC_FORMAT: u32 = 0x54;
    pub const SRC_XY: u32 = 0x5C;
    pub const COLOR_BACK: u32 = 0x60;
    pub const COLOR_FORE: u32 = 0x64;
    pub const DST_SIZE: u32 = 0x68;
    pub const DST_XY: u32 = 0x6C;
    pub const COMMAND: u32 = 0x70;
}

/// Which card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Model {
    Voodoo4,
    Voodoo5,
}

/// One VSA-100's memory. The Voodoo5's 64 MB is two chips' 32 MB, each
/// its own (`Vsa100::slave`'s is the second). MacVoodoo writes through
/// either half of the master's frame buffer window (its command FIFO's
/// words through the second), and both halves reach the master's memory.
pub const CHIP_MEMORY: usize = 32 << 20;

impl Model {
    /// The card's memory, all chips together.
    pub fn memory(self) -> usize {
        match self {
            Model::Voodoo4 => 32 << 20,
            Model::Voodoo5 => 64 << 20,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Vsa100 {
    cfg: PciFunction,
    pub model: Model,
    io: Vec<u32>,
    r2d: Vec<u32>,
    r3d: Vec<u32>,
    cmd: Vec<u32>,
    clut: Vec<u32>,
    /// VGA register files (sequencer, CRTC, graphics, attribute) and their
    /// indexes.
    vga: Vec<u8>,
    vga_index: [u8; 4],
    /// The VGA DAC's write and read indexes and the colour component next
    /// (0-2).
    #[serde(default)]
    vga_dac: (u8, u8, u8),
    pub mem: Vec<u8>,
    frame_pos: u32,
    /// In the vertical retrace at the last `advance` (for its edges).
    #[serde(default)]
    was_retrace: bool,
    /// Frames shown, register reads and writes, 2D commands run
    /// (diagnostics).
    pub frames: u64,
    pub reads: u64,
    pub writes: u64,
    pub blits: u64,
    /// Words written to the command FIFO registers and to the 2D
    /// registers (diagnostics).
    #[serde(default)]
    pub fifo_writes: u64,
    #[serde(default)]
    pub r2d_writes: u64,
    /// Words bumped into command FIFO 0 and not yet run; packets run.
    #[serde(default)]
    cmd_pending: u32,
    /// The same for command FIFO 1.
    #[serde(default)]
    cmd_pending1: u32,
    /// The words of the packet being run (`run_cmd_fifo`'s buffer, kept
    /// so that a packet does not allocate).
    #[serde(skip)]
    packet_words: Vec<u32>,
    /// Per command FIFO, the packet `run_cmd_fifo` stopped at for want of
    /// words: where its header is, the header and the words it needs
    /// (0: nothing remembered). While the header still reads the same, a
    /// word written by hole counting that does not complete the packet
    /// has nothing to run. Forgotten at any write to the FIFOs'
    /// registers.
    #[serde(skip)]
    fifo_wait: [FifoWait; 2],
    #[serde(default)]
    pub cmd_packets: u64,
    /// A host-to-screen blit under way: the bytes of its data taken so far.
    #[serde(default)]
    host: Option<usize>,
    /// 2D commands run, by command number (diagnostics).
    #[serde(skip)]
    pub commands_2d: [u64; 16],
    /// The last register writes: (BAR 0 offset, value), at most 256.
    #[serde(skip)]
    pub log: std::collections::VecDeque<(u32, u32)>,
    /// What the drivers sent by register and packet (diagnostics).
    #[serde(skip)]
    pub traffic: Traffic,
    /// The 3D engine: the Voodoo2's registers, setup unit and pixel
    /// pipeline, drawing into `mem` (lent to it for each operation).
    engine: Box<crate::voodoo2::Voodoo2>,
    /// The overlay's buffer: `leftOverlayBuf` at the last 3D swap.
    #[serde(default)]
    overlay_addr: u32,
    /// Which of the card's chips this is: 0 the master (PCI function 0,
    /// the one the monitor is on), 1 the Voodoo5's second.
    #[serde(default)]
    chip: u8,
    /// `chipMask`: bit `chip` lets this chip take 3D register writes,
    /// triangles and memory packets.
    #[serde(default = "all_chips")]
    chip_mask: u32,
    /// The Voodoo5's second chip, PCI function 1.
    #[serde(default)]
    slave: Option<Box<Vsa100>>,
}

fn all_chips() -> u32 {
    !0
}

/// Configuration registers of the VSA-100 (Glide 3's `h3regs.h` and
/// `h3defs.h` for the h5 family).
pub mod cfg {
    /// `cfgInitEnable` (its byte 0 the fab ID): the bits below, as the
    /// register holds them.
    pub const INIT_ENABLE: u32 = 0x40;
    /// The chip takes writes it sees on the bus to another's windows.
    pub const SNOOP: u32 = 1 << 11;
    /// ... to the register window, and to the frame buffer's.
    pub const SNOOP_MEMBASE0: u32 = 1 << 12;
    pub const SNOOP_MEMBASE1: u32 = 1 << 13;
    /// The register window snooped: its address's top ten bits.
    pub const SNOOP_BASE0_SHIFT: u32 = 15;
    /// The card answers as a multi-function device.
    pub const MULTI_FUNCTION: u32 = 1 << 28;
    /// The I/O (init) registers are snooped too.
    pub const SNOOP_INIT: u32 = 1 << 30;
    /// `cfgPciDecode`: bits 27-18 the top ten bits of the frame buffer
    /// window snooped.
    pub const PCI_DECODE: u32 = 0x48;
    pub const SNOOP_BASE1_SHIFT: u32 = 18;
    /// `cfgVideoCtrl0`: bit 0 the chips' video outputs are combined,
    /// bits 5-4 what is shown where [`VIDEO_CTRL2`]'s test holds (2: the
    /// other chip's lines).
    pub const VIDEO_CTRL0: u32 = 0x80;
    /// `cfgVideoCtrl1`: bits 7-0 the mask and 15-8 the value of the lines
    /// this chip fetches from its memory.
    pub const VIDEO_CTRL1: u32 = 0x84;
    /// `cfgVideoCtrl2`: bits 7-0 the mask and 15-8 the value of the lines
    /// taken from the other chip.
    pub const VIDEO_CTRL2: u32 = 0x88;
    /// `cfgSliLfbCtrl`: the frame buffer window's own interleaving (kept
    /// only).
    pub const SLI_LFB_CTRL: u32 = 0x8C;
}

/// The Voodoo5 5500's subsystem ID and vendor (`0003`, `121A`).
pub const VOODOO5_SUBSYSTEM: u32 = 0x0003_121A;

/// Line `y` of the picture as a chip counts its own lines: the bits of
/// `mask` (the lines' chip number) taken out.
fn own_line(y: usize, mask: u32) -> usize {
    if mask == 0 {
        return y;
    }
    let (lo, n) = (mask.trailing_zeros(), mask.count_ones());
    ((y >> (lo + n)) << lo) | (y & ((1 << lo) - 1))
}

fn engine() -> Box<crate::voodoo2::Voodoo2> {
    Box::new(crate::voodoo2::Voodoo2::vsa100_engine())
}

/// The card's traffic by kind, for bringing up what the drivers use
/// (diagnostics, not part of a state).
#[derive(Default, Debug)]
pub struct Traffic {
    /// 3D register writes, straight to BAR 0 or through a command FIFO,
    /// by byte offset from `0200000` (with the chip bits): how many, the
    /// last value.
    pub r3d: std::collections::BTreeMap<u32, (u64, u32)>,
    /// Command FIFO packets run, by type (0-7).
    pub packets: [u64; 8],
    /// Command FIFO register writes by byte offset from `0080000`.
    pub cmd: std::collections::BTreeMap<u32, u64>,
    /// BAR 0 accesses the model does not decode, by 4 KB page: reads,
    /// writes.
    pub elsewhere: std::collections::BTreeMap<u32, (u64, u64)>,
    /// Writes to the card's memory inside a command FIFO's area while
    /// that FIFO is not in bump mode (hole counting), by FIFO.
    pub fifo_area_writes: [u64; 2],
    /// Packets 5 by address space (header bits 31-30).
    pub packet5_spaces: [u64; 4],
}

impl Traffic {
    fn r3d(&mut self, off: u32, v: u32) {
        let e = self.r3d.entry(off).or_insert((0, 0));
        e.0 += 1;
        e.1 = v;
    }
}

impl Vsa100 {
    pub fn new(model: Model) -> Vsa100 {
        let mut c = Vsa100::one_chip(model, 0);
        if model == Model::Voodoo5 {
            c.slave = Some(Box::new(Vsa100::one_chip(model, 1)));
        }
        c
    }

    /// Chip `chip` of a card, alone.
    fn one_chip(model: Model, chip: u8) -> Vsa100 {
        let mut c = Vsa100 {
            cfg: Vsa100::config_space(model, chip),
            model,
            io: vec![0; 64],
            r2d: r2d_at_reset(),
            r3d: vec![0; 256],
            cmd: vec![0; 128],
            clut: vec![0; 512],
            vga: vec![0; 4 * 256],
            vga_index: [0; 4],
            vga_dac: (0, 0, 0),
            mem: Vec::new(),
            frame_pos: 0,
            was_retrace: false,
            frames: 0,
            reads: 0,
            writes: 0,
            blits: 0,
            fifo_writes: 0,
            r2d_writes: 0,
            cmd_pending: 0,
            cmd_pending1: 0,
            packet_words: Vec::new(),
            fifo_wait: [FifoWait::default(); 2],
            cmd_packets: 0,
            host: None,
            commands_2d: [0; 16],
            log: std::collections::VecDeque::new(),
            traffic: Traffic::default(),
            engine: engine(),
            overlay_addr: 0,
            chip,
            chip_mask: !0,
            slave: None,
        };
        c.mem = vec![0; CHIP_MEMORY];
        c
    }

    /// Chip `chip`'s configuration space: the master's as before; a
    /// second chip's (function 1) with the register window, its own
    /// memory raw in a 64 MB window, the I/O registers, and no interrupt
    /// or ROM. The registers from `40` up are kept as written
    /// ([`cfg`]).
    fn config_space(model: Model, chip: u8) -> PciFunction {
        let mut f = PciFunction::new(VENDOR, DEVICE, CLASS, 1);
        if model == Model::Voodoo5 {
            f.cfg[0x2C..0x30].copy_from_slice(&VOODOO5_SUBSYSTEM.to_le_bytes());
        }
        f.set_bar(0, REG_WINDOW, 0x00);
        if chip != 0 {
            f.set_bar(1, SLAVE_LFB_WINDOW, 0x08);
            f.set_bar(2, 0x100, 0x01);
            return f;
        }
        // The frame buffer: the memory, and from 64 MB up the same memory
        // byte-swapped (a big-endian processor's pixels land in the
        // little-endian order the display reads; MacVoodoo's QuickDraw
        // draws there).
        f.set_bar(1, LFB_WINDOW, 0x08);
        f.set_bar(2, 0x100, 0x01);
        f.set_interrupt_pin(1);
        f
    }

    /// The command FIFO registers as last written (diagnostics).
    pub fn cmd_regs(&self) -> &[u32] {
        &self.cmd
    }

    /// Colour table entry `i` (0-511), `0x00RRGGBB`.
    pub fn palette(&self, i: usize) -> u32 {
        self.clut[i % 512]
    }

    /// The I/O register at byte offset `off` (`io::*`) as last written.
    pub fn io(&self, off: u32) -> u32 {
        self.io[(off as usize >> 2) & 63]
    }

    fn in_retrace(&self) -> bool {
        self.frame_pos >= FRAME_CYCLES / 20 * 19
    }

    /// The display is blanked: in a line's horizontal blank (its last
    /// quarter) or the vertical retrace (VGA input status 1, bit 0).
    fn in_blank(&self) -> bool {
        let lines = u64::from(self.size().map_or(480, |s| s.1) + 45);
        let pos = u64::from(self.frame_pos) * lines % u64::from(FRAME_CYCLES);
        self.in_retrace() || pos * 4 >= u64::from(FRAME_CYCLES) * 3
    }

    /// The DAC's sense comparator (VGA input status 0, bit 4) with a
    /// monitor on the output: set while the colour being sent (the colour
    /// table's entry 0, which a detection sweep fills with the rest) stays
    /// under [`SENSE_LEVEL`], clear from it up. MacVoodoo's driver sweeps
    /// red, then green, through all levels and counts a monitor as there
    /// when both trip at 0x60 or above.
    fn sense(&self) -> bool {
        let c = self.clut[0];
        let top = (c >> 16 & 0xFF).max(c >> 8 & 0xFF).max(c & 0xFF);
        top < SENSE_LEVEL
    }

    /// The desktop's size, or `None` while the video processor is off.
    pub fn size(&self) -> Option<(u32, u32)> {
        let s = self.io(io::VID_SCREEN_SIZE);
        let (w, h) = (s & 0xFFF, s >> 12 & 0xFFF);
        (self.io(io::VID_PROC_CFG) & 1 != 0 && w > 0 && h > 0).then_some((w, h))
    }

    /// The screen shows full-screen 3D: the video processor is on with the
    /// overlay alone (bit 8 without the desktop's bit 7), as Glide shows
    /// its frames.
    pub fn shows_3d(&self) -> bool {
        let cfg = self.io(io::VID_PROC_CFG);
        self.size().is_some() && cfg & 1 << 8 != 0 && cfg & 1 << 7 == 0
    }

    /// The bits a pixel of the desktop.
    pub fn depth(&self) -> u32 {
        match self.io(io::VID_PROC_CFG) >> 18 & 7 {
            1 | 4 => 16,
            2 => 24,
            3 => 32,
            _ => 8,
        }
    }

    /// The surface the screen shows: start, format (the desktop's
    /// numbering), tiled or not, stride (linear bytes, or with tiles their
    /// number a row in bits 6-0), bytes a pixel.
    fn shown(&self, w: u32) -> (usize, u32, bool, usize, usize) {
        let cfg = self.io(io::VID_PROC_CFG);
        let strides = self.io(io::VID_DESKTOP_OVERLAY_STRIDE);
        let overlay = cfg & 1 << 8 != 0 && cfg & 1 << 7 == 0;
        // The surface: start, pixel format, tiled or not, stride (linear
        // bytes, or tiles a row: 128 bytes by 32 lines each).
        let (base, format, tiled, stride) = if overlay {
            // Overlay formats (bits 23-21): 0 and 2 RGB1555, 1 and 7 RGB565,
            // 3 RGB32; as the desktop's numbering here.
            let format = match cfg >> 21 & 7 {
                1 | 7 => 1,
                3 => 3,
                _ => 4,
            };
            (
                self.overlay_addr as usize,
                format,
                cfg & 1 << 25 != 0,
                (strides >> 16 & 0x7FFF) as usize,
            )
        } else {
            (
                (self.io(io::VID_DESKTOP_START_ADDR) & 0xFF_FFFF) as usize,
                cfg >> 18 & 7,
                cfg & 1 << 24 != 0,
                (strides & 0x7FFF) as usize,
            )
        };
        let bytes = match format {
            1 | 4 => 2,
            2 => 3,
            3 => 4,
            _ => 1,
        };
        let stride = if stride == 0 {
            w as usize * bytes
        } else {
            stride
        };
        (base, format, tiled, stride, bytes)
    }

    /// With a GPU rasteriser: what the screen shows brought up to what the
    /// GPU drew (at a 3D swap and each frame, so that [`Vsa100::frame`],
    /// which reads the card's own copy, shows it).
    fn pull_shown(&mut self) {
        if !self.engine.vsa_on_gpu() {
            return;
        }
        let Some((w, h)) = self.size() else {
            return;
        };
        let (base, _, tiled, stride, _) = self.shown(w);
        let span = if tiled {
            (h as usize).div_ceil(32) * (stride & 0x7F) * 4096
        } else {
            h as usize * stride
        };
        let len = self.mem.len();
        let lo = base % len;
        let combined = self.sli_video().is_some();
        self.pull_span(lo, span);
        if let Some(s) = self.slave.as_deref_mut().filter(|_| combined) {
            s.pull_span(lo, span);
        }
    }

    /// `span` bytes of memory from `lo`, wrapping, brought up to what
    /// the GPU drew.
    fn pull_span(&mut self, lo: usize, span: usize) {
        let len = self.mem.len();
        self.engine.vsa_pull(&mut self.mem, lo, lo + span);
        if lo + span > len {
            self.engine.vsa_pull(&mut self.mem, 0, lo + span - len);
        }
    }

    /// The second chip (the Voodoo5's).
    pub fn slave(&self) -> Option<&Vsa100> {
        self.slave.as_deref()
    }

    /// This chip's configuration register at `reg` ([`cfg`]).
    pub fn cfg_reg(&self, reg: u32) -> u32 {
        self.cfg.read(reg)
    }

    /// With both chips' video combined (`cfgVideoCtrl0` bit 0 on the
    /// master, its bits 5-4 choosing the other chip's output where
    /// `cfgVideoCtrl2`'s test holds): the mask and value of the lines the
    /// second chip shows, and the masks by which the master and the
    /// second chip fetch their own lines (`cfgVideoCtrl1`).
    fn sli_video(&self) -> Option<(u32, u32, u32, u32)> {
        let s = self.slave.as_deref()?;
        let c0 = self.cfg.read(cfg::VIDEO_CTRL0);
        if c0 & 1 == 0 || c0 >> 4 & 3 != 2 {
            return None;
        }
        let c2 = self.cfg.read(cfg::VIDEO_CTRL2);
        Some((
            c2 & 0xFF,
            c2 >> 8 & 0xFF,
            self.cfg.read(cfg::VIDEO_CTRL1) & 0xFF,
            s.cfg.read(cfg::VIDEO_CTRL1) & 0xFF,
        ))
    }

    /// Whether this chip (a second one) takes a write the bus carries to
    /// the master's window `bar` at `off`: `cfgInitEnable`'s snoop bits,
    /// with the window's address (`cfgInitEnable` for the registers',
    /// `cfgPciDecode` for the frame buffer's) the master's. The I/O
    /// registers (the window's first 512 KB) only with their own bit.
    fn snoops(&self, master: &PciFunction, bar: usize, off: u32) -> bool {
        let e = self.cfg.read(cfg::INIT_ENABLE);
        if e & cfg::SNOOP == 0 {
            return false;
        }
        let top = |n: u32| master.read(0x10 + 4 * n) >> 22;
        match bar {
            0 => {
                e & cfg::SNOOP_MEMBASE0 != 0
                    && e >> cfg::SNOOP_BASE0_SHIFT & 0x3FF == top(0)
                    && (off >= 0x8_0000 || e & cfg::SNOOP_INIT != 0)
            }
            1 => {
                e & cfg::SNOOP_MEMBASE1 != 0
                    && self.cfg.read(cfg::PCI_DECODE) >> cfg::SNOOP_BASE1_SHIFT & 0x3FF == top(1)
            }
            _ => false,
        }
    }

    /// What the screen shows, `0x00RRGGBB` pixels into `out`, with the
    /// hardware cursor over it: width and height, or `None` while nothing
    /// is shown. The desktop (`vidProcCfg` bit 7, or with neither on); or,
    /// with only the overlay on (bit 8), the overlay: the buffer the last
    /// 3D swap named (`leftOverlayBuf`), as Glide shows its frames.
    pub fn frame(&self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        let (w, h) = self.size()?;
        let cfg = self.io(io::VID_PROC_CFG);
        let (base, format, tiled, stride, bytes) = self.shown(w);
        let tiles = stride & 0x7F;
        let upper = if cfg & 1 << 13 != 0 { 256 } else { 0 };
        out.clear();
        out.reserve((w * h) as usize);
        let video = self.sli_video();
        for line in 0..h as usize {
            // With the chips' outputs combined, each line comes from the
            // chip that drew it, which keeps its lines one after another.
            let (mem, y) = match (video, self.slave.as_deref()) {
                (Some((mask, value, own, other)), Some(s)) => {
                    if line as u32 & mask == value {
                        (&s.mem, own_line(line, other))
                    } else {
                        (&self.mem, own_line(line, own))
                    }
                }
                _ => (&self.mem, line),
            };
            let byte = |a: usize| u32::from(mem.get(a % mem.len()).copied().unwrap_or(0));
            let row = base + y * stride;
            for x in 0..w as usize {
                let a = if tiled {
                    let xb = x * bytes;
                    base + ((y >> 5) * tiles + (xb >> 7)) * 4096 + (y & 31) * 128 + (xb & 127)
                } else {
                    row + x * bytes
                };
                out.push(match format {
                    0 => self.clut[upper + byte(a) as usize] & 0xFF_FFFF,
                    4 => {
                        let v = byte(a) | byte(a + 1) << 8;
                        let e = |c: u32| c << 3 | c >> 2;
                        e(v >> 10 & 31) << 16 | e(v >> 5 & 31) << 8 | e(v & 31)
                    }
                    1 => {
                        let v = byte(a) | byte(a + 1) << 8;
                        let (r, g, b) = (v >> 11, v >> 5 & 63, v & 31);
                        (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
                    }
                    2 => byte(a) | byte(a + 1) << 8 | byte(a + 2) << 16,
                    _ => (byte(a) | byte(a + 1) << 8 | byte(a + 2) << 16) & 0xFF_FFFF,
                });
            }
        }
        if cfg & 1 << 27 != 0 {
            self.draw_cursor(w, h, out);
        }
        Some((w, h))
    }

    /// The hardware cursor: 64x64, each line 8 bytes of plane 0 then 8 of
    /// plane 1 at `hwCurPatAddr`; `hwCurLoc` gives its bottom-right corner
    /// plus one (x bits 10-0, y 26-16), as the chips place it.
    fn draw_cursor(&self, w: u32, h: u32, out: &mut [u32]) {
        let base = (self.io(io::HW_CUR_PAT_ADDR) & 0xFF_FFFF) as usize;
        let loc = self.io(io::HW_CUR_LOC);
        let (cx, cy) = ((loc & 0x7FF) as i32 - 63, (loc >> 16 & 0x7FF) as i32 - 63);
        let (c0, c1) = (
            self.io(io::HW_CUR_C0) & 0xFF_FFFF,
            self.io(io::HW_CUR_C1) & 0xFF_FFFF,
        );
        let x11 = self.io(io::VID_PROC_CFG) & 2 != 0;
        for row in 0..64 {
            for col in 0..64 {
                let bit = |plane: usize| {
                    let a = base + row * 16 + plane * 8 + col / 8;
                    self.mem.get(a).copied().unwrap_or(0) >> (7 - col % 8) & 1 != 0
                };
                let (p0, p1) = (bit(0), bit(1));
                let (x, y) = (cx + col as i32, cy + row as i32);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let p = &mut out[(y as u32 * w + x as u32) as usize];
                *p = if x11 {
                    match (p0, p1) {
                        (false, _) => *p,
                        (true, false) => c0,
                        (true, true) => c1,
                    }
                } else {
                    match (p0, p1) {
                        (false, false) => c0,
                        (false, true) => c1,
                        (true, false) => *p,
                        (true, true) => !*p & 0xFF_FFFF,
                    }
                };
            }
        }
    }

    // ---- registers --------------------------------------------------------

    fn io_read(&mut self, off: u32) -> u32 {
        let off = off & 0xFF;
        match off {
            io::STATUS => self.status(),
            io::DAC_DATA => self.clut[(self.io(io::DAC_ADDR) & 0x1FF) as usize],
            io::REG_38 => self.io(off) | io::REG_38_READY,
            io::VID_CURRENT_LINE => {
                let lines = self.size().map_or(480, |s| s.1) + 45;
                (u64::from(self.frame_pos) * u64::from(lines) / u64::from(FRAME_CYCLES)) as u32
            }
            // The VGA ports (3B0-3DF at B0-DF): the data registers read
            // what was written at their index.
            0xB0..=0xDF => {
                let port = off & !3;

                (0..4).fold(0u32, |v, k| {
                    v | u32::from(self.vga_read(port + k)) << (8 * k)
                })
            }
            _ => self.io(off),
        }
    }

    fn status(&self) -> u32 {
        0x1F | u32::from(self.in_retrace()) << 6
    }

    fn vga_file(port: u32) -> Option<usize> {
        match port {
            0xC4 | 0xC5 => Some(0),
            0xD4 | 0xD5 | 0xB4 | 0xB5 => Some(1),
            0xCE | 0xCF => Some(2),
            0xC0 | 0xC1 => Some(3),
            _ => None,
        }
    }

    fn vga_read(&self, port: u32) -> u8 {
        match Vsa100::vga_file(port) {
            Some(f) if port & 1 == 1 || f == 3 && port == 0xC1 => {
                self.vga[f * 256 + usize::from(self.vga_index[f])]
            }
            Some(f) => self.vga_index[f],
            // Input status 1: the vertical retrace in bit 3, the display
            // blanked in bit 0.
            None if port == 0xDA || port == 0xBA => {
                u8::from(self.in_retrace()) << 3 | u8::from(self.in_blank())
            }
            // Input status 0: the DAC's sense comparator in bit 4.
            None if port == 0xC2 => u8::from(self.sense()) << 4,
            None => 0,
        }
    }

    fn vga_write(&mut self, port: u32, v: u8) {
        // The VGA DAC (3C8 the write index, 3C7 the read index, 3C9 red,
        // green, blue in turn) reaches the colour table's lower half; 6-bit
        // components unless vgaInit0 bit 2 asks for 8.
        match port {
            0xC8 => {
                self.vga_dac = (v, self.vga_dac.1, 0);
                return;
            }
            0xC7 => {
                self.vga_dac = (self.vga_dac.0, v, 0);
                return;
            }
            0xC9 => {
                let (i, r, k) = self.vga_dac;
                let wide = self.io(io::VGA_INIT0) & 4 != 0;
                let c = u32::from(if wide {
                    v
                } else {
                    (v & 63) << 2 | (v & 63) >> 4
                });
                let e = &mut self.clut[usize::from(i)];
                let shift = 16 - 8 * u32::from(k);
                *e = (*e & !(0xFF << shift)) | c << shift;
                self.vga_dac = if k == 2 {
                    (i.wrapping_add(1), r, 0)
                } else {
                    (i, r, k + 1)
                };
                return;
            }
            _ => {}
        }
        if let Some(f) = Vsa100::vga_file(port) {
            if port & 1 == 1 {
                self.vga[f * 256 + usize::from(self.vga_index[f])] = v;
            } else {
                self.vga_index[f] = v;
            }
        }
    }

    fn io_write(&mut self, off: u32, v: u32, mask: u32) {
        let off = off & 0xFC;
        if (0xB0..=0xDC).contains(&off) {
            for k in 0..4 {
                if mask >> (8 * k) & 0xFF != 0 {
                    self.vga_write(off + k, (v >> (8 * k)) as u8);
                }
            }
            return;
        }
        let i = (off >> 2) as usize;
        let merged = (self.io[i] & !mask) | (v & mask);
        match off {
            io::STATUS => {}
            io::DAC_DATA => {
                let a = (self.io(io::DAC_ADDR) & 0x1FF) as usize;
                self.clut[a] = merged & 0xFF_FFFF;
            }
            _ => self.io[i] = merged,
        }
    }

    fn note(&mut self, off: u32, v: u32) {
        // Colour table loads would crowd out everything else.
        if matches!(off & 0x7FFF_FFFF, io::DAC_ADDR | io::DAC_DATA) {
            return;
        }
        if self.log.len() >= 256 {
            self.log.pop_front();
        }
        self.log.push_back((off, v));
    }

    // ---- the frame buffer -----------------------------------------------

    /// A host word's bytes as they land in memory: the swizzles of
    /// `miscInit0` (bit 31 bytes, bit 30 halves).
    fn swizzle(&self, v: u32) -> u32 {
        let m = self.io(io::MISC_INIT0);
        let mut v = v;
        if m & 1 << 31 != 0 {
            v = v.swap_bytes();
        }
        if m & 1 << 30 != 0 {
            v = v.rotate_left(16);
        }
        v
    }

    /// A word of the card's memory as the chip reads it (raw, little-endian).
    pub fn mem_word(&self, off: u32) -> u32 {
        let a = off as usize & !3;
        // (A whole word inside the memory: every word a command FIFO
        // holds.)
        if let Some(b) = self.mem.get(a..a + 4) {
            return u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        (0..4).fold(0u32, |v, k| {
            v | u32::from(self.mem.get((a + k) % self.mem.len()).copied().unwrap_or(0)) << (8 * k)
        })
    }

    fn mem_read(&mut self, off: u32) -> u32 {
        let a = off as usize & !3;
        let at = a % self.mem.len();
        self.engine.vsa_pull(&mut self.mem, at, at + 4);
        let w = (0..4).fold(0u32, |v, k| {
            v | u32::from(self.mem.get((a + k) % self.mem.len()).copied().unwrap_or(0)) << (8 * k)
        });
        let w = self.swizzle(w);
        if off & LFB_SWAPPED != 0 {
            w.swap_bytes()
        } else {
            w
        }
    }

    /// `a` wrapped into the card's memory (`a % len`, without the
    /// division for the sizes the cards have).
    #[inline]
    fn in_mem(&self, a: usize) -> usize {
        let len = self.mem.len();
        if len.is_power_of_two() {
            a & (len - 1)
        } else {
            a % len
        }
    }

    fn mem_write(&mut self, off: u32, le: u32, mask: u32) {
        let (le, mask) = if off & LFB_SWAPPED != 0 {
            (le.swap_bytes(), mask.swap_bytes())
        } else {
            (le, mask)
        };
        // (A whole word's mask is the same however it is swizzled.)
        let (v, mask) = if mask == !0 {
            (self.swizzle(le), mask)
        } else {
            (self.swizzle(le), self.swizzle(mask))
        };
        let a = off as usize & !3;
        let len = self.mem.len();
        let at = self.in_mem(a);
        if self.engine.vsa_on_gpu() {
            self.engine.vsa_pull(&mut self.mem, at, at + 4);
            // The command FIFOs' words are the card's to read, never the
            // GPU's: they need not go up.
            if !self.in_fifo_area(at as u32) {
                self.engine.vsa_wrote(at, at + 4);
            }
        }
        // A whole word, as nearly every store is (a command FIFO's are).
        if mask == !0 {
            if let Some(b) = self.mem.get_mut(at..at + 4) {
                b.copy_from_slice(&v.to_le_bytes());
                return;
            }
        }
        for k in 0..4 {
            if mask >> (8 * k) & 0xFF != 0 {
                self.mem[(a + k) % len] = (v >> (8 * k)) as u8;
            }
        }
    }

    /// Whether `a` is in an enabled command FIFO's area.
    fn in_fifo_area(&self, a: u32) -> bool {
        (0..2).any(|n| {
            let (lo, len) = self.cmd_fifo_area(n);
            self.cmd[cmd::BASE_SIZE0 + cmd::FIFO_STRIDE * n] & 0x100 != 0
                && (lo..lo + len).contains(&a)
        })
    }

    // ---- the command FIFO -----------------------------------------------------

    /// A write to the command FIFO's registers (`0x80000` up, word `i`):
    /// FIFO 0's base page (`cmdBaseAddr0`), size and enable
    /// (`cmdBaseSize0`: pages less one in bits 7-0, enable bit 8), read
    /// pointer (`cmdRdPtrL0`, a memory address) and bump (`cmdBump0`: that
    /// many more words written, the mode MacVoodoo uses with hole counting
    /// off). A bump runs every complete packet.
    fn cmd_write(&mut self, i: usize, v: u32) {
        self.fifo_wait = [FifoWait::default(); 2];
        self.cmd[i] = v;
        for n in 0..2 {
            let r = |k: usize| k + cmd::FIFO_STRIDE * n;
            if i == r(cmd::RD_PTR_L0) {
                self.set_pending(n, 0);
            } else if i == r(cmd::BUMP0) {
                self.set_pending(n, self.pending(n).saturating_add(v & 0xFFFF));
                self.run_cmd_fifo(n);
            }
        }
    }

    fn pending(&self, n: usize) -> u32 {
        if n == 0 {
            self.cmd_pending
        } else {
            self.cmd_pending1
        }
    }

    fn set_pending(&mut self, n: usize, v: u32) {
        if n == 0 {
            self.cmd_pending = v;
        } else {
            self.cmd_pending1 = v;
        }
    }

    /// Whether FIFO `n` is on, and working by hole counting
    /// (`cmdBaseSize` bit 8 on, bit 10 clear) rather than by bumps.
    fn hole_counting(&self, n: usize) -> bool {
        let s = self.cmd[cmd::BASE_SIZE0 + cmd::FIFO_STRIDE * n];
        s & 0x100 != 0 && s & 0x400 == 0
    }

    /// A frame buffer write (already in memory) that lands in a command
    /// FIFO working by hole counting: the host writes the FIFO's words in
    /// order, and each one written makes one more word to run (the chip
    /// runs up to the first hole; the model takes the writes as having
    /// none).
    fn fifo_area_write(&mut self, off: u32) {
        let a = self.in_mem((off & (LFB_SWAPPED - 1)) as usize) as u32;
        for n in 0..2 {
            if !self.hole_counting(n) {
                continue;
            }
            let (lo, len) = self.cmd_fifo_area(n);
            if (lo..lo + len).contains(&a) {
                self.traffic.fifo_area_writes[n] += 1;
                let pending = self.pending(n) + 1;
                self.set_pending(n, pending);
                self.cmd[cmd::A_MAX0 + cmd::FIFO_STRIDE * n] = a;
                // Most words are in the middle of a packet: the one at the
                // read pointer is still short of its words, so all there
                // is to do is count this one.
                let w = self.fifo_wait[n];
                if w.need > pending && self.mem_word(w.rd) == w.header {
                    self.cmd[cmd::DEPTH0 + cmd::FIFO_STRIDE * n] = pending;
                } else {
                    self.run_cmd_fifo(n);
                }
            }
        }
    }

    /// FIFO `n`'s start and length in the card's memory.
    fn cmd_fifo_area(&self, n: usize) -> (u32, u32) {
        let base = (self.cmd[cmd::BASE_ADDR0 + cmd::FIFO_STRIDE * n] & 0xFF_FFFF) << 12;
        let pages = (self.cmd[cmd::BASE_SIZE0 + cmd::FIFO_STRIDE * n] & 0xFF) + 1;
        (base, pages << 12)
    }

    /// Run FIFO `n`'s packets between its read pointer and the words
    /// written (bumped in, or by hole counting): type 0 (NOP, jumps), 1 and
    /// 4 (register writes; register bits 11-8 the chip field, 8 the 2D
    /// registers), 2 (2D registers by mask: header bit n writes register
    /// n - 1), 3 (triangles, to the 3D engine), 5 (writes to the card's
    /// memory). The read pointer wraps at the FIFO's end. Only the header
    /// is read until the whole packet is in.
    fn run_cmd_fifo(&mut self, n: usize) {
        let k = |r: usize| r + cmd::FIFO_STRIDE * n;
        self.fifo_wait[n] = FifoWait::default();
        if self.cmd[k(cmd::BASE_SIZE0)] & 0x100 == 0 {
            return;
        }
        let (base, len) = self.cmd_fifo_area(n);
        let wrap = move |a: u32| {
            if a >= base + len || a < base {
                base + a.wrapping_sub(base) % len
            } else {
                a
            }
        };
        for _ in 0..100_000 {
            let pending = self.pending(n) as usize;
            if pending == 0 {
                break;
            }
            let rd = wrap(self.cmd[k(cmd::RD_PTR_L0)]);
            let h = self.mem_word(rd);
            let need = match h & 7 {
                4 => 1 + (h >> 15 & 0x3FFF).count_ones() as usize + (h >> 29) as usize,
                _ => crate::voodoo2::packet_len(h, &[], 0).unwrap_or(1),
            };
            if need > pending {
                self.fifo_wait[n] = FifoWait {
                    rd,
                    header: h,
                    need: need as u32,
                };
                break;
            }
            // The packet's words, header first, in a buffer kept from
            // one packet to the next.
            let mut words = std::mem::take(&mut self.packet_words);
            words.clear();
            words.push(h);
            words.extend((1..need).map(|i| self.mem_word(wrap(rd + 4 * i as u32))));
            let data = &words[1..];
            self.set_pending(n, (pending - need) as u32);
            self.cmd[k(cmd::RD_PTR_L0)] = wrap(rd + 4 * need as u32);
            self.cmd_packets += 1;
            self.traffic.packets[(h & 7) as usize] += 1;
            match h & 7 {
                0 if matches!(h >> 3 & 7, 3 | 4) => {
                    // A jump in the card's memory (a word address).
                    self.cmd[k(cmd::RD_PTR_L0)] = wrap((h >> 6 & 0xFF_FFFF) << 2);
                }
                1 => {
                    let mut reg = h >> 3 & 0xFFF;
                    for &v in data {
                        self.cmd_reg_write(reg, v);
                        if h & 1 << 15 != 0 {
                            reg += 1;
                        }
                    }
                }
                2 => {
                    let mut data = data.iter().copied();
                    for bit in 3..32 {
                        if h & 1 << bit != 0 {
                            if let Some(v) = data.next() {
                                self.write_2d((bit - 1) << 2, v);
                            }
                        }
                    }
                }
                3 => self.packet3(&words),
                4 => {
                    let base_reg = h >> 3 & 0xFFF;
                    let mut data = data.iter().copied();
                    for bit in 0..14 {
                        if h >> 15 & 1 << bit != 0 {
                            if let Some(v) = data.next() {
                                self.cmd_reg_write(base_reg + bit, v);
                            }
                        }
                    }
                }
                5 => self.packet5(h, data),
                _ => {}
            }
            self.packet_words = words;
        }
        self.cmd[k(cmd::DEPTH0)] = self.pending(n);
    }

    // ---- the 3D engine --------------------------------------------------------

    /// The 3D engine (its counters and diagnostics).
    pub fn engine(&self) -> &crate::voodoo2::Voodoo2 {
        &self.engine
    }

    /// Draw the 3D engine's pixels with `backend` from now on (the card's
    /// memory carries over); one that cannot be had leaves the CPU drawing
    /// with the reason in the engine's `raster_note`.
    pub fn choose_raster(&mut self, backend: crate::voodoo2::raster::RasterBackend) {
        self.with_engine(|e| e.choose_raster(backend));
        if let Some(s) = self.slave.as_mut() {
            s.choose_raster(backend);
        }
    }

    /// Which rasteriser draws the 3D engine's pixels, what it runs on, and
    /// why it is not the one asked for (if it is not).
    pub fn raster_backend(&self) -> crate::voodoo2::raster::RasterBackend {
        self.engine.raster_backend()
    }

    pub fn raster_description(&self) -> String {
        self.engine.raster_description()
    }

    pub fn raster_note(&self) -> Option<String> {
        self.engine.raster_note.clone()
    }

    /// Why the 3D engine draws on the CPU, when the card was told so
    /// rather than finding it out (a loaded state's card, from the one
    /// before it).
    pub fn keep_raster_note(&mut self, note: Option<String>) {
        self.engine.raster_note = note;
    }

    /// With a GPU rasteriser: all it drew brought into the card's memory
    /// (both chips'), as a saved state needs it.
    pub fn sync_raster(&mut self) {
        self.pull_for_2d();
        if let Some(s) = self.slave.as_mut() {
            s.pull_for_2d();
        }
    }

    /// Run `f` on the 3D engine with the card's memory lent to it.
    fn with_engine<R>(&mut self, f: impl FnOnce(&mut crate::voodoo2::Voodoo2) -> R) -> R {
        self.engine.vram = std::mem::take(&mut self.mem);
        let r = f(&mut self.engine);
        self.mem = std::mem::take(&mut self.engine.vram);
        r
    }

    /// A 3D register write (word `i` of the block, chip bits as the
    /// address gives them: 1 the FBI, 2 and 4 the TMUs, 0 all). intrCtrl
    /// is the card's; a swap makes `leftOverlayBuf` (where Glide writes
    /// the buffer to show first) the overlay's buffer.
    fn write_3d(&mut self, i: usize, v: u32, chips: u32) {
        // chipMask: which of the card's chips take what follows.
        if i == crate::voodoo2::reg::CHIP_MASK {
            self.chip_mask = v;
        } else if !self.selected() {
            return;
        }
        self.r3d[i & 0xFF] = v;
        if i == 1 {
            return;
        }
        let chips = if chips == 0 { 0xF } else { chips };
        self.with_engine(|e| e.write_reg(i, v, chips));
        if i == SWAPBUFFER_CMD && v & 1 << 9 == 0 && chips & 1 != 0 {
            let show = self.engine.reg_value(crate::voodoo2::reg::LEFT_OVERLAY_BUF);
            self.overlay_addr = show & 0x3FF_FFFF;
            self.pull_shown();
        }
    }

    /// Whether `chipMask` has this chip take 3D register writes,
    /// triangles and memory packets.
    fn selected(&self) -> bool {
        self.chip_mask >> self.chip & 1 != 0
    }

    /// A packet 3: triangles (strips, fans) for the 3D engine's setup unit.
    /// (`words`: the header, then the packet's data.)
    fn packet3(&mut self, words: &[u32]) {
        if !self.selected() {
            return;
        }
        self.with_engine(|e| e.packet3(words));
    }

    /// A packet 5: words written to memory, the address in the second
    /// word (bits 24-0) and the space in bits 31-30 of the header (0 the
    /// card's memory; others counted by space).
    fn packet5(&mut self, h: u32, data: &[u32]) {
        let Some((&addr, words)) = data.split_first() else {
            return;
        };
        let space = (h >> 30) as usize;
        self.traffic.packet5_spaces[space] += 1;
        if space != 0 || !self.selected() {
            return;
        }
        let addr = addr & 0x1FF_FFFF;
        if self.engine.vsa_on_gpu() {
            let (lo, hi) = (addr as usize, addr as usize + 4 * words.len());
            let len = self.mem.len();
            for (lo, hi) in [
                (lo % len, (lo % len + (hi - lo)).min(len)),
                (0, (lo % len + (hi - lo)).saturating_sub(len)),
            ] {
                self.engine.vsa_pull(&mut self.mem, lo, hi);
                self.engine.vsa_wrote(lo, hi);
            }
        }
        for (k, &v) in words.iter().enumerate() {
            let a = (addr as usize + 4 * k) % self.mem.len();
            for (b, byte) in v.to_le_bytes().into_iter().enumerate() {
                let i = (a + b) % self.mem.len();
                self.mem[i] = byte;
            }
        }
    }

    /// A register write from the command FIFO: address bit 11 the 2D
    /// registers, else the 3D ones.
    fn cmd_reg_write(&mut self, reg: u32, v: u32) {
        if reg & 0x800 != 0 {
            self.write_2d((reg & 0x7F) << 2, v);
        } else {
            self.traffic.r3d((reg & 0x7FF) << 2, v);
            self.write_3d((reg & 0xFF) as usize, v, reg >> 8 & 7);
        }
    }

    // ---- the 2D engine ------------------------------------------------------

    fn r2(&self, off: u32) -> u32 {
        self.r2d[(off as usize >> 2) & 127]
    }

    fn write_2d(&mut self, off: u32, v: u32) {
        let off = off & 0x1FC;
        if off >= 0x100 {
            // The colour pattern.
            self.r2d[64 + ((off as usize - 0x100) >> 2) % 64] = v;
            return;
        }
        if (0x80..0x100).contains(&off) {
            // The launch area: dstXY for the pending command, or a host
            // blit's data.
            if self.r2(r2d::COMMAND) & 0xF != 3 {
                self.r2d[(r2d::DST_XY >> 2) as usize] = v;
                self.run_2d();
            } else {
                self.host_data(v);
            }
            return;
        }
        self.r2d[(off >> 2) as usize] = v;
        match off {
            // A host-to-screen blit waits for its data from the command
            // on, launched or not.
            r2d::COMMAND if v & 0x100 != 0 || v & 0xF == 3 => self.run_2d(),
            r2d::DST_XY if self.r2(r2d::COMMAND) & 0x100 == 0 => self.run_2d(),
            _ => {}
        }
    }

    /// Before the 2D engine reads or writes bytes `lo..hi` of the card's
    /// memory (wrapping at its end): what the 3D engine's GPU drew there
    /// brought up. Only those bytes: MacVoodoo loads its textures with
    /// host blits while a game draws, and bringing up everything for each
    /// made every one wait for the GPU and read both buffers back.
    fn pull_2d(&mut self, lo: usize, hi: usize) {
        if !self.engine.vsa_on_gpu() || lo >= hi {
            return;
        }
        let len = self.mem.len();
        if hi - lo >= len {
            return self.pull_for_2d();
        }
        let at = lo % len;
        let mut m = std::mem::take(&mut self.mem);
        self.engine.vsa_pull(&mut m, at, (at + (hi - lo)).min(len));
        self.engine
            .vsa_pull(&mut m, 0, (at + (hi - lo)).saturating_sub(len));
        self.mem = m;
    }

    /// All the 3D engine's GPU drew brought up into the card's memory.
    fn pull_for_2d(&mut self) {
        if self.engine.vsa_on_gpu() {
            let mut m = std::mem::take(&mut self.mem);
            let len = m.len();
            self.engine.vsa_pull(&mut m, 0, len);
            self.mem = m;
        }
    }

    fn run_2d(&mut self) {
        let cmd = self.r2(r2d::COMMAND);
        self.commands_2d[(cmd & 0xF) as usize] += 1;
        let rop = cmd >> 24;
        let dst = self.dst();
        let size = self.r2(r2d::DST_SIZE);
        let (w, h) = ((size & 0x1FFF) as usize, (size >> 16 & 0x1FFF) as usize);
        let fore = self.r2(r2d::COLOR_FORE);
        match cmd & 0xF {
            // Rectangle fill: the pattern is colorFore.
            5 => {
                self.blits += 1;
                let (lo, hi) = dst.span(w, h);
                self.pull_2d(lo, hi);
                for y in 0..h {
                    for x in 0..w {
                        // The fill's source and pattern are both colorFore
                        // (MacVoodoo fills with SRCCOPY, 0xCC).
                        self.plot(&dst, x, y, |d| rop3(rop, fore, fore, d));
                    }
                }
            }
            // Screen-to-screen: through a copy, so overlapping is right.
            1 => {
                self.blits += 1;
                let (sbase, sfmt) = (
                    (self.r2(r2d::SRC_BASE_ADDR) & 0xFF_FFFF) as usize,
                    self.r2(r2d::SRC_FORMAT),
                );
                let sstride = (sfmt & 0x3FFF) as usize;
                let sxy = self.r2(r2d::SRC_XY);
                let (sx, sy) = ((sxy & 0x1FFF) as usize, (sxy >> 16 & 0x1FFF) as usize);
                let mono = sfmt >> 16 & 0xF == 0;
                let (lo, hi) = dst.span(w, h);
                self.pull_2d(lo, hi);
                if w > 0 && h > 0 {
                    // The source's bytes: bits when it is a bit a pixel.
                    let (first, last) = (sbase + sy * sstride, sbase + (sy + h - 1) * sstride);
                    if mono {
                        self.pull_2d(first + sx / 8, last + (sx + w).div_ceil(8));
                    } else {
                        self.pull_2d(first + sx * dst.bpp, last + (sx + w) * dst.bpp);
                    }
                }
                let src: Vec<Option<u32>> = (0..h)
                    .flat_map(|y| (0..w).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        if mono {
                            // A bit a pixel, the first the byte's top bit:
                            // srcXY's x counts bits.
                            let (row, bit) = (sbase + (sy + y) * sstride, sx + x);
                            let b = self.mem[(row + bit / 8) % self.mem.len()];
                            self.expand(cmd, b >> (7 - bit % 8) & 1 != 0)
                        } else {
                            Some(self.get(sbase + (sy + y) * sstride + (sx + x) * dst.bpp, dst.bpp))
                        }
                    })
                    .collect();
                for y in 0..h {
                    for x in 0..w {
                        if let Some(s) = src[y * w + x] {
                            self.plot(&dst, x, y, |d| rop3(rop, fore, s, d));
                        }
                    }
                }
            }
            // Host-to-screen: the pixels follow through the launch area.
            3 => {
                self.blits += 1;
                self.host = Some(0);
            }
            _ => {}
        }
    }

    /// The destination of the current command, with the clip rectangle
    /// `command` bit 23 selects (0: `clip0Min`/`clip0Max`, 1:
    /// `clip1Min`/`clip1Max`; x in bits 12-0, y in 28-16, the maximum
    /// outside).
    fn dst(&self) -> Dst {
        let fmt = self.r2(r2d::DST_FORMAT);
        let dxy = self.r2(r2d::DST_XY);
        let (lo, hi) = if self.r2(r2d::COMMAND) & 1 << 23 != 0 {
            (r2d::CLIP1_MIN, r2d::CLIP1_MAX)
        } else {
            (r2d::CLIP0_MIN, r2d::CLIP0_MAX)
        };
        let xy = |v: u32| ((v & 0x1FFF) as usize, (v >> 16 & 0x1FFF) as usize);
        Dst {
            base: (self.r2(r2d::DST_BASE_ADDR) & 0xFF_FFFF) as usize,
            stride: (fmt & 0x3FFF) as usize,
            bpp: bytes_of(fmt >> 16 & 7),
            at: xy(dxy),
            min: xy(self.r2(lo)),
            max: xy(self.r2(hi)),
        }
    }

    /// A pixel of `bpp` bytes from the card's memory.
    fn get(&self, a: usize, bpp: usize) -> u32 {
        let len = self.mem.len();
        (0..bpp).fold(0u32, |v, k| {
            v | u32::from(self.mem[(a + k) % len]) << (8 * k)
        })
    }

    /// Pixel (`x`, `y`) of the destination rectangle, replaced by `f` of
    /// what is there, unless it is outside the clip rectangle.
    fn plot(&mut self, dst: &Dst, x: usize, y: usize, f: impl FnOnce(u32) -> u32) {
        let (x, y) = (dst.at.0 + x, dst.at.1 + y);
        if x < dst.min.0 || y < dst.min.1 || x >= dst.max.0 || y >= dst.max.1 {
            return;
        }
        let a = dst.base + y * dst.stride + x * dst.bpp;
        let v = f(self.get(a, dst.bpp));
        let len = self.mem.len();
        if self.engine.vsa_on_gpu() {
            self.engine.vsa_wrote(a % len, a % len + dst.bpp);
        }
        for k in 0..dst.bpp {
            self.mem[(a + k) % len] = (v >> (8 * k)) as u8;
        }
    }

    /// A monochrome source pixel: colorFore for a 1, colorBack for a 0,
    /// or nothing for a 0 when `command` bit 16 makes the source's
    /// background transparent (the Finder's text on the desktop).
    fn expand(&self, cmd: u32, bit: bool) -> Option<u32> {
        if bit {
            Some(self.r2(r2d::COLOR_FORE))
        } else if cmd & 1 << 16 != 0 {
            None
        } else {
            Some(self.r2(r2d::COLOR_BACK))
        }
    }

    /// A word of a host-to-screen blit's data, in the source format
    /// (`srcFormat` bits 19-16: 0 a bit a pixel, the first the top bit of
    /// a byte, expanded as [`Self::expand`]; 1, 3, 4, 5 eight, 16, 24 and
    /// 32-bit pixels, little-endian), after `srcFormat`'s swizzles (bit 20
    /// the word's bytes, bit 21 its halves: a big-endian host's order).
    /// Each line of the rectangle takes `srcFormat`'s stride of bytes
    /// (bits 23-22 = 0) or its pixels packed to the next byte, 16-bit or
    /// 32-bit word (1, 2, 3), so a line's padding is skipped. Placed with
    /// the ROP; data past the rectangle is dropped. MacVoodoo loads the
    /// glyphs it draws text with this way, eight-bit and a line a word.
    fn host_data(&mut self, word: u32) {
        let Some(done) = self.host else {
            return;
        };
        let cmd = self.r2(r2d::COMMAND);
        let rop = cmd >> 24;
        let dst = self.dst();
        let size = self.r2(r2d::DST_SIZE);
        let (w, h) = ((size & 0x1FFF) as usize, (size >> 16 & 0x1FFF) as usize);
        let (lo, hi) = dst.span(w, h);
        self.pull_2d(lo, hi);
        let fore = self.r2(r2d::COLOR_FORE);
        let sfmt = self.r2(r2d::SRC_FORMAT);
        let mut word = word;
        if sfmt & 1 << 20 != 0 {
            word = word.swap_bytes();
        }
        if sfmt & 1 << 21 != 0 {
            word = word.rotate_left(16);
        }
        let bytes = word.to_le_bytes();
        let format = sfmt >> 16 & 0xF;
        // Bits a pixel, and bytes a line of the data.
        let bits = if format == 0 { 1 } else { 8 * bytes_of(format) };
        let packed = (w * bits).div_ceil(8);
        let line = match sfmt >> 22 & 3 {
            0 if sfmt & 0x3FFF != 0 => (sfmt & 0x3FFF) as usize,
            1 | 0 => packed,
            2 => packed.next_multiple_of(2),
            _ => packed.next_multiple_of(4),
        };
        if w == 0 || h == 0 || line == 0 {
            self.host = None;
            return;
        }
        for (k, &b) in bytes.iter().enumerate() {
            let at = done + k;
            let (y, col) = (at / line, at % line);
            if y >= h {
                break;
            }
            if bits == 1 {
                for i in 0..8 {
                    let x = col * 8 + i;
                    if x < w {
                        if let Some(p) = self.expand(cmd, b >> (7 - i) & 1 != 0) {
                            self.plot(&dst, x, y, |d| rop3(rop, fore, p, d));
                        }
                    }
                }
            } else {
                // A pixel is placed at its last byte, from this word's bytes
                // (a 24-bit pixel split between two words is dropped).
                let n = bits / 8;
                let x = col / n;
                if col % n == n - 1 && x < w && k + 1 >= n {
                    let p =
                        (0..n).fold(0u32, |v, i| v | u32::from(bytes[k + 1 - n + i]) << (8 * i));
                    self.plot(&dst, x, y, |d| rop3(rop, fore, p, d));
                }
            }
        }
        let done = done + 4;
        self.host = (done < h * line).then_some(done);
    }
}

/// Where a 2D command draws: base, bytes a line and a pixel, the
/// rectangle's corner and the clip rectangle.
struct Dst {
    base: usize,
    stride: usize,
    bpp: usize,
    at: (usize, usize),
    min: (usize, usize),
    max: (usize, usize),
}

impl Dst {
    /// The bytes a rectangle of `w` by `h` pixels at the corner spans
    /// (before clipping, which only takes pixels away).
    fn span(&self, w: usize, h: usize) -> (usize, usize) {
        if w == 0 || h == 0 {
            return (0, 0);
        }
        let first = self.base + self.at.1 * self.stride;
        (
            first + self.at.0 * self.bpp,
            first + (h - 1) * self.stride + (self.at.0 + w) * self.bpp,
        )
    }
}

/// The 2D registers at reset: both clip rectangles the whole space (an
/// assumption: MacVoodoo sets clip 0 so before it draws).
fn r2d_at_reset() -> Vec<u32> {
    let mut r = vec![0; 128];
    for max in [r2d::CLIP0_MAX, r2d::CLIP1_MAX] {
        r[(max >> 2) as usize] = 0x1FFF_1FFF;
    }
    r
}

fn bytes_of(format: u32) -> usize {
    match format {
        1 => 1,
        3 => 2,
        4 => 3,
        5 => 4,
        _ => 1,
    }
}

/// A ROP3 over pattern, source and destination, bit by bit.
fn rop3(rop: u32, p: u32, s: u32, d: u32) -> u32 {
    (0..8).fold(0u32, |out, i| {
        if rop >> i & 1 == 0 {
            return out;
        }
        let pick = |bit: u32, v: u32| if i & bit != 0 { v } else { !v };
        out | (pick(4, p) & pick(2, s) & pick(1, d))
    })
}

impl Vsa100 {
    /// A read of this chip's window `bar` (0 the registers, 1 its
    /// memory, 2 the I/O registers).
    fn chip_read(&mut self, bar: usize, off: u32) -> u32 {
        self.reads += 1;
        if bar != 1 {
            // (Reads in the log with bit 31 of the offset set.)
            self.note(off | 0x8000_0000 | (bar as u32) << 28, 0);
        }
        match bar {
            0 => match off {
                0..=0x7_FFFF => self.io_read(off),
                // The command FIFOs: drained (read pointer at the top).
                0x8_0000..=0xF_FFFF => self.cmd[(off as usize >> 2) & 127],
                0x10_0000..=0x1F_FFFF => match off & 0x1FC {
                    r2d::STATUS => self.status(),
                    o => self.r2(o),
                },
                0x20_0000..=0x5F_FFFF => match off & 0x3FC {
                    0 => self.status(),
                    o => self.r3d[(o >> 2) as usize],
                },
                _ => {
                    self.traffic.elsewhere.entry(off & !0xFFF).or_default().0 += 1;
                    0
                }
            },
            1 => self.mem_read(off),
            2 => self.io_read(off),
            _ => 0,
        }
    }

    fn chip_write(&mut self, bar: usize, off: u32, le: u32, mask: u32) {
        self.writes += 1;
        match bar {
            0 => {
                self.note(off, le);
                match off {
                    0..=0x7_FFFF => self.io_write(off, le, mask),
                    0x8_0000..=0xF_FFFF => {
                        let i = (off as usize >> 2) & 127;
                        self.fifo_writes += 1;
                        *self.traffic.cmd.entry(off & 0x1FC).or_default() += 1;
                        self.cmd_write(i, le);
                    }
                    0x10_0000..=0x1F_FFFF => {
                        self.r2d_writes += 1;
                        self.write_2d(off & 0xFFFF, le)
                    }
                    0x20_0000..=0x5F_FFFF => {
                        self.traffic.r3d(off - 0x20_0000, le);
                        // intrCtrl (3D register 1) takes what is written:
                        // software acknowledges by writing the status bits
                        // clear and bit 31 (the pin, active low) set.
                        // Address bits 13-10 are the chip field.
                        let i = ((off >> 2) & 0xFF) as usize;
                        self.write_3d(i, le, off >> 10 & 7);
                    }
                    _ => self.traffic.elsewhere.entry(off & !0xFFF).or_default().1 += 1,
                }
            }
            1 => {
                self.mem_write(off, le, mask);
                self.fifo_area_write(off);
            }
            2 => {
                self.note(off | 0x2000_0000, le);
                self.io_write(off, le, mask)
            }
            _ => {}
        }
    }
}

/// See [`Vsa100::fifo_wait`].
#[derive(Clone, Copy, Default)]
struct FifoWait {
    rd: u32,
    header: u32,
    need: u32,
}

impl PciCard for Vsa100 {
    /// MacVoodoo's driver finds the monitor through the VGA ports in the
    /// card's I/O window.
    fn io_space(&self) -> bool {
        true
    }

    fn config(&self) -> &PciFunction {
        &self.cfg
    }

    /// (The header type follows `cfgInitEnable`'s multi-function bit as
    /// last written.)
    fn config_mut(&mut self) -> &mut PciFunction {
        let multi = self.cfg.read(cfg::INIT_ENABLE) & cfg::MULTI_FUNCTION != 0;
        self.cfg.cfg[0x0E] = if multi { 0x80 } else { 0 };
        &mut self.cfg
    }

    fn functions(&self) -> u8 {
        1 + u8::from(self.slave.is_some())
    }

    fn function(&self, f: u8) -> Option<&PciFunction> {
        match f {
            0 => Some(&self.cfg),
            1 => self.slave.as_deref().map(|s| &s.cfg),
            _ => None,
        }
    }

    fn function_mut(&mut self, f: u8) -> Option<&mut PciFunction> {
        match f {
            0 => Some(self.config_mut()),
            1 => self.slave.as_deref_mut().map(|s| &mut s.cfg),
            _ => None,
        }
    }

    /// Windows 8 and up are the second chip's (function 1's).
    fn read(&mut self, bar: usize, off: u32) -> u32 {
        match (bar >= 8, self.slave.as_deref_mut()) {
            (false, _) => self.chip_read(bar, off),
            (true, Some(s)) => s.chip_read(bar - 8, off),
            (true, None) => 0,
        }
    }

    /// A write to the second chip's windows is its own; one to the
    /// master's also reaches the second chip while it snoops them (how
    /// both get the same registers, command FIFO and textures).
    fn write(&mut self, bar: usize, off: u32, le: u32, mask: u32, _ram: &mut [u8]) {
        if let Some(s) = self.slave.as_deref_mut() {
            if bar >= 8 {
                s.chip_write(bar - 8, off, le, mask);
                return;
            }
            if s.snoops(&self.cfg, bar, off) {
                s.chip_write(bar, off, le, mask);
            }
        }
        if bar < 8 {
            self.chip_write(bar, off, le, mask);
        }
    }

    fn advance(&mut self, cycles: u32, _ram: &mut [u8]) {
        self.frame_pos += cycles;
        while self.frame_pos >= FRAME_CYCLES {
            self.frame_pos -= FRAME_CYCLES;
            self.frames += 1;
            self.pull_shown();
        }
        // The vertical sync's edges: rising (intrCtrl bit 2 enables, bit 8
        // its status) and falling (bit 3, bit 9). Either pulls the
        // interrupt pin (bit 31, active low).
        let retrace = self.in_retrace();
        if retrace != self.was_retrace {
            let (enable, status) = if retrace {
                (intr::VSYNC_RISE, intr::VSYNC_RISE_SEEN)
            } else {
                (intr::VSYNC_FALL, intr::VSYNC_FALL_SEEN)
            };
            if self.r3d[1] & enable != 0 {
                self.r3d[1] = (self.r3d[1] | status) & !intr::PIN_INACTIVE;
            }
            self.was_retrace = retrace;
        }
    }

    fn irq(&self) -> bool {
        let r = self.r3d[1];
        let raised = |enable, status| r & enable != 0 && r & status != 0;
        r & intr::PIN_INACTIVE == 0
            && (raised(intr::VSYNC_RISE, intr::VSYNC_RISE_SEEN)
                || raised(intr::VSYNC_FALL, intr::VSYNC_FALL_SEEN))
    }

    fn reset(&mut self) {
        *self = Vsa100::new(self.model);
    }
}

#[cfg(test)]
mod tests;
