//! The Anubus Virtual Display (`AnubusGfx`): a display card that exists
//! only in this emulator, in the manner of UAE's `uaegfx`. A linear frame
//! buffer of any size up to 5120x1440 in 8-bit indexed colour, 16-bit
//! RGB555 or 32-bit XRGB8888, a small register block, a vertical-blank
//! interrupt and an optional hardware cursor. No real chip is imitated:
//! the registers are what a simple driver needs and nothing else.
//!
//! As a PCI card (`414E:4758`, class display) it has two memory windows:
//! BAR 0 the frame buffer (32 MB, prefetchable) and BAR 1 the registers
//! (4 KB). Its expansion ROM ([`crate::anubus_rom`]) is made here, not read
//! from a file: Open Firmware FCode that names the node and gives it a Mac
//! OS driver.
//!
//! # Frame buffer
//!
//! Bytes are in the guest's order: a pixel is stored big-endian, as a
//! PowerPC or 68k guest writes it. Row `y` starts at `y * STRIDE`.
//!
//! | `PIXEL_FORMAT` | Bytes | Pixel |
//! |---|---|---|
//! | 0 `CLUT8` | 1 | an index into the 256-entry palette |
//! | 1 `RGB555` | 2 | `0RRRRRGG GGGBBBBB` (bit 15 ignored) |
//! | 2 `XRGB8888` | 4 | `XX RR GG BB` (the first byte ignored) |
//!
//! # Registers (BAR 1; 32-bit, little-endian as PCI registers are)
//!
//! | Offset | Name | |
//! |---|---|---|
//! | `00` | `ID` | reads `414E4758` ("ANGX") |
//! | `04` | `VERSION` | reads 2 (1 before the command ring) |
//! | `08` | `CAPS` | bit 0 hardware cursor, bit 1 vertical-blank interrupt, bit 2 the command ring ([`ring`], registers `80`-`94`) |
//! | `0C` | `VRAM_SIZE` | bytes of frame buffer memory |
//! | `10` | `WIDTH` | the mode asked for, in pixels |
//! | `14` | `HEIGHT` | |
//! | `18` | `STRIDE` | read only: bytes a row of the mode asked for (0 when the width or format is not possible) |
//! | `1C` | `PIXEL_FORMAT` | 0, 1 or 2 (above) |
//! | `20` | `MODE_COUNT` | read only: entries in the mode list |
//! | `24` | `MODE_INDEX` | which entry `MODE_INFO` shows |
//! | `28` | `MODE_INFO_WIDTH` | read only |
//! | `2C` | `MODE_INFO_HEIGHT` | read only |
//! | `30` | `MODE_INFO_FORMATS` | read only: bit n set when format n fits the memory at this size |
//! | `34` | `MODE_SET` | write an index: `WIDTH` and `HEIGHT` take that entry's |
//! | `38` | `CONTROL` | bit 0 display on; write bit 1 to take the mode asked for (reads 0); bit 2 reads 1 when the last such write was refused |
//! | `3C` | `VBLANK_IRQ` | bit 0 pending (write 1 to clear), bit 1 enable |
//! | `40` | `VBLANK_COUNT` | read only: vertical blanks since reset |
//! | `44` | `PALETTE_INDEX` | 0-255 |
//! | `48` | `PALETTE_DATA` | `00RRGGBB` of the entry; the index then moves on |
//! | `50` | `CURSOR_CONTROL` | bit 0 cursor shown |
//! | `54` | `CURSOR_X` | signed: the hot spot's column |
//! | `58` | `CURSOR_Y` | signed |
//! | `5C` | `CURSOR_HOT` | the hot spot in the image: x in bits 0-7, y in bits 8-15 |
//! | `60` | `CURSOR_OFFSET` | where in the frame buffer memory the image is: 32x32 pixels of `AA RR GG BB` |
//! | `68` | `CUR_WIDTH` | read only: the mode shown |
//! | `6C` | `CUR_HEIGHT` | |
//! | `70` | `CUR_STRIDE` | |
//! | `74` | `CUR_FORMAT` | |
//!
//! A mode is asked for in `WIDTH`, `HEIGHT` and `PIXEL_FORMAT` (or
//! `MODE_SET`) and taken all at once by writing bit 1 of `CONTROL`, so no
//! half-set mode is ever shown. Any even width from 320 to 5120 and any
//! height from 200 to 2880 whose frame fits the memory is a mode: the list
//! is what a driver offers, not a limit.

use crate::pci::{PciCard, PciFunction};

pub mod payload;
pub mod raster3d;
pub mod ring;

/// Not a registered PCI vendor: "AN".
pub const VENDOR: u16 = 0x414E;
/// "GX".
pub const DEVICE: u16 = 0x4758;
pub const CLASS: u32 = 0x03_8000;
/// Frame buffer memory, and the size of its window (BAR 0).
pub const VRAM_BYTES: usize = 32 << 20;
/// The register window (BAR 1).
pub const MMIO_SIZE: u32 = 0x1000;
/// `ID`: "ANGX".
pub const ID: u32 = 0x414E_4758;
pub const VERSION: u32 = 2;
/// The PCI revision: 1, as the card was first made (the command ring did
/// not change what Open Firmware and the Mac OS driver see).
pub const REVISION: u8 = 1;
/// Device cycles (7.8336 MHz) a frame: 60 Hz.
pub const FRAME_CYCLES: u32 = 7_833_600 / 60;
/// The hardware cursor's side, in pixels.
pub const CURSOR_SIDE: u32 = 32;

/// Register offsets in BAR 1.
pub mod reg {
    pub const ID: u32 = 0x00;
    pub const VERSION: u32 = 0x04;
    pub const CAPS: u32 = 0x08;
    pub const VRAM_SIZE: u32 = 0x0C;
    pub const WIDTH: u32 = 0x10;
    pub const HEIGHT: u32 = 0x14;
    pub const STRIDE: u32 = 0x18;
    pub const PIXEL_FORMAT: u32 = 0x1C;
    pub const MODE_COUNT: u32 = 0x20;
    pub const MODE_INDEX: u32 = 0x24;
    pub const MODE_INFO_WIDTH: u32 = 0x28;
    pub const MODE_INFO_HEIGHT: u32 = 0x2C;
    pub const MODE_INFO_FORMATS: u32 = 0x30;
    pub const MODE_SET: u32 = 0x34;
    pub const CONTROL: u32 = 0x38;
    pub const VBLANK_IRQ: u32 = 0x3C;
    pub const VBLANK_COUNT: u32 = 0x40;
    pub const PALETTE_INDEX: u32 = 0x44;
    pub const PALETTE_DATA: u32 = 0x48;
    pub const CURSOR_CONTROL: u32 = 0x50;
    pub const CURSOR_X: u32 = 0x54;
    pub const CURSOR_Y: u32 = 0x58;
    pub const CURSOR_HOT: u32 = 0x5C;
    pub const CURSOR_OFFSET: u32 = 0x60;
    pub const CUR_WIDTH: u32 = 0x68;
    pub const CUR_HEIGHT: u32 = 0x6C;
    pub const CUR_STRIDE: u32 = 0x70;
    pub const CUR_FORMAT: u32 = 0x74;
}

/// `CAPS` bits.
pub const CAP_CURSOR: u32 = 1;
pub const CAP_VBLANK: u32 = 2;
pub const CAP_RING: u32 = 4;
/// `CONTROL` bits.
pub const CTL_ENABLE: u32 = 1;
pub const CTL_COMMIT: u32 = 2;
pub const CTL_REFUSED: u32 = 4;
/// `VBLANK_IRQ` bits.
pub const VBL_PENDING: u32 = 1;
pub const VBL_ENABLE: u32 = 2;

/// How a pixel is stored (`PIXEL_FORMAT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PixelFormat {
    /// One byte, an index into the palette.
    Clut8,
    /// Two bytes big-endian, five bits a channel.
    Rgb555,
    /// Four bytes: unused, red, green, blue.
    Xrgb8888,
}

impl PixelFormat {
    pub const ALL: [PixelFormat; 3] = [
        PixelFormat::Clut8,
        PixelFormat::Rgb555,
        PixelFormat::Xrgb8888,
    ];

    pub fn code(self) -> u32 {
        match self {
            PixelFormat::Clut8 => 0,
            PixelFormat::Rgb555 => 1,
            PixelFormat::Xrgb8888 => 2,
        }
    }

    pub fn from_code(c: u32) -> Option<PixelFormat> {
        PixelFormat::ALL.get(c as usize).copied()
    }

    pub fn bytes(self) -> u32 {
        match self {
            PixelFormat::Clut8 => 1,
            PixelFormat::Rgb555 => 2,
            PixelFormat::Xrgb8888 => 4,
        }
    }

    pub fn bits(self) -> u32 {
        self.bytes() * 8
    }
}

/// A video mode: size and pixel format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
}

impl Mode {
    /// Bytes a row: the pixels, rounded up to a multiple of four.
    pub fn stride(&self) -> u32 {
        stride(self.width, self.format)
    }

    /// Bytes the frame takes.
    pub fn bytes(&self) -> u64 {
        u64::from(self.stride()) * u64::from(self.height)
    }

    /// Whether the card can show it with `vram` bytes of memory.
    pub fn fits(&self, vram: usize) -> bool {
        size_ok(self.width, self.height) && self.bytes() <= vram as u64
    }
}

/// Bytes a row of `width` pixels takes in `format`.
pub fn stride(width: u32, format: PixelFormat) -> u32 {
    (width * format.bytes()).div_ceil(4) * 4
}

/// The sizes the card takes: an even width from 320 to 5120, a height from
/// 200 to 2880.
pub fn size_ok(width: u32, height: u32) -> bool {
    (320..=5120).contains(&width) && width.is_multiple_of(2) && (200..=2880).contains(&height)
}

/// The sizes a driver is offered, in the order of the mode list.
pub const MODES: [(u32, u32); 10] = [
    (640, 480),
    (800, 600),
    (1024, 768),
    (1280, 720),
    (1280, 1024),
    (1600, 1200),
    (1920, 1080),
    (2560, 1440),
    (3440, 1440),
    (5120, 1440),
];

/// The mode the card starts in.
pub const START: Mode = Mode {
    width: 640,
    height: 480,
    format: PixelFormat::Clut8,
};

#[derive(serde::Serialize, serde::Deserialize)]
pub struct AnubusGfx {
    cfg: PciFunction,
    /// Frame buffer memory, in the guest's byte order.
    pub vram: Vec<u8>,
    /// The mode list: [`MODES`], and a custom size after them if one was
    /// added.
    modes: Vec<(u32, u32)>,
    /// The mode shown.
    cur: Mode,
    /// The mode asked for (`WIDTH`, `HEIGHT`, `PIXEL_FORMAT`), as written.
    want: (u32, u32, u32),
    mode_index: u32,
    enabled: bool,
    refused: bool,
    vbl_pending: bool,
    vbl_enable: bool,
    vbl_count: u32,
    /// Device cycles into the frame.
    cycle: u32,
    /// 256 entries of `0x00RRGGBB`.
    palette: Vec<u32>,
    palette_index: u32,
    cursor_on: bool,
    cursor_pos: (i32, i32),
    cursor_hot: (u32, u32),
    cursor_offset: u32,
    /// The Mac OS driver's own state ([`crate::anubus_ndrv`]).
    #[serde(default)]
    pub driver: crate::anubus_ndrv::DriverState,
    /// Guest RAM the driver's calls wrote (physical byte ranges), until
    /// [`PciCard::take_writes`].
    #[serde(skip)]
    pub wrote: Vec<(u32, u32)>,
    /// What changed in the picture since a reader took it
    /// ([`AnubusGfx::frame_update`]): bytes of `vram`, or everything (the
    /// mode, the palette, the cursor, the display turned on or off).
    #[serde(skip)]
    changed: crate::pci::ChangeLog,
    /// The 3D engine, when the card has one ([`AnubusGfx::set_3d`]): a
    /// Voodoo2's, the card's second PCI function.
    #[serde(default)]
    engine: Option<Box<crate::voodoo2::Voodoo2>>,
    /// The engine's second board ([`AnubusGfx::set_3d_pair`]), the card's
    /// third PCI function: made when first asked for and not part of a
    /// save state (whether there is one is the engine's
    /// [`crate::voodoo2::PAIR_STRAP`]; a loaded state gets a board as it
    /// is after a reset, which is all a running game needs of it).
    #[serde(skip)]
    second: std::cell::OnceCell<Box<crate::voodoo2::Voodoo2>>,
    /// The command ring and what its commands set ([`ring`]): not saved,
    /// so that states made before it load (a driver sets it up again).
    #[serde(skip)]
    pub ring: ring::Ring,
}

/// Texture memory the built-in 3D engine's TMUs start with, megabytes each
/// ([`AnubusGfx::set_3d_texture_memory`]).
pub const ENGINE_TEX_MB: u32 = 16;

impl Default for AnubusGfx {
    fn default() -> Self {
        AnubusGfx::new()
    }
}

impl AnubusGfx {
    pub fn new() -> AnubusGfx {
        // A grey ramp until a driver sets colours.
        let palette: Vec<u32> = (0..256u32).map(|i| i * 0x01_0101).collect();
        AnubusGfx {
            cfg: AnubusGfx::config_space(),
            vram: vec![0; VRAM_BYTES],
            modes: MODES.to_vec(),
            cur: START,
            want: (START.width, START.height, START.format.code()),
            mode_index: 0,
            enabled: false,
            refused: false,
            vbl_pending: false,
            vbl_enable: false,
            vbl_count: 0,
            cycle: 0,
            palette,
            palette_index: 0,
            cursor_on: false,
            cursor_pos: (0, 0),
            cursor_hot: (0, 0),
            cursor_offset: 0,
            driver: crate::anubus_ndrv::DriverState::default(),
            wrote: Vec::new(),
            changed: crate::pci::ChangeLog::new(),
            engine: None,
            second: std::cell::OnceCell::new(),
            ring: ring::Ring::default(),
        }
    }

    /// A card whose mode list ends with a custom size (ignored when the
    /// card cannot show it or the list has it already).
    pub fn with_custom(width: u32, height: u32) -> AnubusGfx {
        let mut c = AnubusGfx::new();
        c.add_mode(width, height);
        c
    }

    /// Add a size to the mode list; `false` when it is not one the card
    /// takes in any format. A size already listed is not added twice.
    pub fn add_mode(&mut self, width: u32, height: u32) -> bool {
        if self.formats(width, height) == 0 {
            return false;
        }
        if !self.modes.contains(&(width, height)) {
            self.modes.push((width, height));
        }
        true
    }

    fn config_space() -> PciFunction {
        let mut f = PciFunction::new(VENDOR, DEVICE, CLASS, REVISION);
        f.set_bar(0, VRAM_BYTES as u32, 0x08);
        f.set_bar(1, MMIO_SIZE, 0x00);
        f.set_interrupt_pin(1);
        f
    }

    /// Give the card its 3D engine or take it away: a Voodoo2's chips as
    /// the card's second PCI function (`121A:0002`), so that the 3dfx
    /// Glide, OpenGL and RAVE drivers a guest has for a Voodoo2 draw
    /// through this card with no other card in the machine. The header
    /// then says the card has several functions. For a machine that is
    /// not running (firmware has to probe the function).
    pub fn set_3d(&mut self, on: bool) {
        if on != self.engine.is_some() {
            self.engine = on.then(|| {
                let mut e = Box::<crate::voodoo2::Voodoo2>::default();
                e.set_texture_memory(ENGINE_TEX_MB);
                e
            });
            self.second = std::cell::OnceCell::new();
        }
        self.cfg.cfg[0x0E] = if on { 0x80 } else { 0 };
    }

    /// Make the 3D engine a scan-line interleaved pair of Voodoo2 boards
    /// to the guest, or a single board again: a second `121A:0002`, the
    /// card's third function, and the pair reported in both boards'
    /// `fbiInit5`. 3dfx's Glide allows 1024x768 with a depth buffer only on
    /// a pair. The second board takes what Glide does to set a pair up
    /// (it is reset, sized and told to follow the first) and draws
    /// nothing: the engine draws every line of the picture itself.
    /// Nothing without the engine; for a machine that is not running.
    pub fn set_3d_pair(&mut self, on: bool) {
        if let Some(e) = self.engine.as_deref_mut() {
            e.set_paired(on);
        }
        self.second = std::cell::OnceCell::new();
    }

    /// Whether the engine is a pair to the guest ([`Self::set_3d_pair`]).
    pub fn pair_3d(&self) -> bool {
        self.engine.as_deref().is_some_and(|e| e.paired())
    }

    /// The engine's second board, if it is a pair.
    pub fn second(&self) -> Option<&crate::voodoo2::Voodoo2> {
        let e = self.engine.as_deref().filter(|e| e.paired())?;
        Some(self.second.get_or_init(|| {
            let mut v = Box::<crate::voodoo2::Voodoo2>::default();
            v.choose_raster(crate::voodoo2::raster::RasterBackend::Cpu);
            v.set_texture_memory((e.tex_bytes() >> 20) as u32);
            v.set_paired(true);
            v
        }))
    }

    /// Whether a read of the second board's register window at `off` is
    /// answered by the engine: while 3dfx's Glide has the second board
    /// snoop the first one's window (`initEnable` bit 23) it runs the same
    /// commands, so its status, its swap count and its command FIFO's
    /// pointers are the first board's (Glide waits for both boards to
    /// have run what it wrote). The init and video registers (`$200` to
    /// `$24C`) stay each board's own.
    fn second_follows(&self, off: u32) -> bool {
        let snoops = self.second.get().is_some_and(|s| {
            s.config().cfg[usize::from(crate::voodoo2::INIT_ENABLE) + 2] & 0x80 != 0
        });
        snoops && off < 0x40_0000 && !(0x200..0x250).contains(&(off & 0x3FC))
    }

    fn second_mut(&mut self) -> Option<&mut crate::voodoo2::Voodoo2> {
        self.second()?;
        self.second.get_mut().map(|b| &mut **b)
    }

    /// Texture memory for each of the engine's two TMUs, in megabytes: 4
    /// (a Voodoo2 card's), 8, 16 (what [`AnubusGfx::set_3d`] gives) or 32
    /// (`Voodoo2::set_texture_memory`). Nothing without the engine.
    pub fn set_3d_texture_memory(&mut self, mb: u32) {
        if let Some(e) = self.engine.as_deref_mut() {
            e.set_texture_memory(mb);
        }
    }

    /// The 3D engine, if the card has one.
    pub fn engine(&self) -> Option<&crate::voodoo2::Voodoo2> {
        self.engine.as_deref()
    }

    pub fn engine_mut(&mut self) -> Option<&mut crate::voodoo2::Voodoo2> {
        self.engine.as_deref_mut()
    }

    /// The mode list.
    pub fn modes(&self) -> &[(u32, u32)] {
        &self.modes
    }

    /// The formats the memory holds at a size: bit n for format n.
    pub fn formats(&self, width: u32, height: u32) -> u32 {
        PixelFormat::ALL
            .iter()
            .filter(|&&format| {
                Mode {
                    width,
                    height,
                    format,
                }
                .fits(self.vram.len())
            })
            .fold(0, |m, f| m | 1 << f.code())
    }

    /// The mode shown.
    pub fn mode(&self) -> Mode {
        self.cur
    }

    /// Whether the display is on.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, on: bool) {
        if self.enabled != on {
            self.changed.all();
        }
        self.enabled = on;
    }

    /// Bytes `lo..hi` of `vram` were written (by anything but a store
    /// through the frame buffer window, which notes it itself).
    pub fn touched(&mut self, lo: usize, hi: usize) {
        self.changed.span(lo as u32, hi.min(self.vram.len()) as u32);
    }

    /// Anything in the picture may have changed (`vram` written without
    /// saying where).
    pub fn touched_all(&mut self) {
        self.changed.all();
    }

    /// Show `mode`: `false`, and nothing changes, when the card cannot.
    pub fn set_mode(&mut self, mode: Mode) -> bool {
        if !mode.fits(self.vram.len()) {
            return false;
        }
        if self.cur != mode {
            self.changed.all();
        }
        self.cur = mode;
        self.want = (mode.width, mode.height, mode.format.code());
        true
    }

    /// Where the bus put the frame buffer window (BAR 0), once assigned.
    pub fn frame_base(&self) -> Option<u32> {
        self.cfg.memory_window(0).map(|w| w.0)
    }

    /// Palette entry `i` as `0x00RRGGBB`.
    pub fn palette(&self, i: u8) -> u32 {
        self.palette[usize::from(i)]
    }

    pub fn set_palette(&mut self, i: u8, rgb: u32) {
        let rgb = rgb & 0x00FF_FFFF;
        if self.palette[usize::from(i)] != rgb {
            self.palette[usize::from(i)] = rgb;
            self.changed.all();
        }
    }

    /// Whether the vertical-blank interrupt is enabled.
    pub fn vbl_enabled(&self) -> bool {
        self.vbl_enable
    }

    pub fn set_vbl_enabled(&mut self, on: bool) {
        self.vbl_enable = on;
    }

    /// Vertical blanks since reset.
    pub fn vbl_count(&self) -> u32 {
        self.vbl_count
    }

    /// A vertical blank: counted, and pending until acknowledged.
    pub fn vblank(&mut self) {
        self.vbl_count = self.vbl_count.wrapping_add(1);
        self.vbl_pending = true;
    }

    /// The card is interrupting: a blank is pending and the interrupt is
    /// enabled.
    pub fn irq_pending(&self) -> bool {
        self.vbl_pending && self.vbl_enable
    }

    /// Acknowledge the vertical-blank interrupt.
    pub fn vbl_ack(&mut self) {
        self.vbl_pending = false;
    }

    fn wanted(&self) -> Option<Mode> {
        Some(Mode {
            width: self.want.0,
            height: self.want.1,
            format: PixelFormat::from_code(self.want.2)?,
        })
    }

    /// A register read.
    pub fn reg_read(&mut self, off: u32) -> u32 {
        let info = self.modes.get(self.mode_index as usize).copied();
        if let Some(v) = self.ring_read(off & !3) {
            return v;
        }
        match off & !3 {
            reg::ID => ID,
            reg::VERSION => VERSION,
            reg::CAPS => CAP_CURSOR | CAP_VBLANK | CAP_RING,
            reg::VRAM_SIZE => self.vram.len() as u32,
            reg::WIDTH => self.want.0,
            reg::HEIGHT => self.want.1,
            reg::STRIDE => self
                .wanted()
                .filter(|m| size_ok(m.width, 200))
                .map_or(0, |m| m.stride()),
            reg::PIXEL_FORMAT => self.want.2,
            reg::MODE_COUNT => self.modes.len() as u32,
            reg::MODE_INDEX => self.mode_index,
            reg::MODE_INFO_WIDTH => info.map_or(0, |m| m.0),
            reg::MODE_INFO_HEIGHT => info.map_or(0, |m| m.1),
            reg::MODE_INFO_FORMATS => info.map_or(0, |m| self.formats(m.0, m.1)),
            reg::CONTROL => {
                u32::from(self.enabled) * CTL_ENABLE + u32::from(self.refused) * CTL_REFUSED
            }
            reg::VBLANK_IRQ => {
                u32::from(self.vbl_pending) * VBL_PENDING + u32::from(self.vbl_enable) * VBL_ENABLE
            }
            reg::VBLANK_COUNT => self.vbl_count,
            reg::PALETTE_INDEX => self.palette_index,
            reg::PALETTE_DATA => {
                let v = self.palette[(self.palette_index & 0xFF) as usize];
                self.palette_index = (self.palette_index + 1) & 0xFF;
                v
            }
            reg::CURSOR_CONTROL => u32::from(self.cursor_on),
            reg::CURSOR_X => self.cursor_pos.0 as u32,
            reg::CURSOR_Y => self.cursor_pos.1 as u32,
            reg::CURSOR_HOT => self.cursor_hot.0 | self.cursor_hot.1 << 8,
            reg::CURSOR_OFFSET => self.cursor_offset,
            reg::CUR_WIDTH => self.cur.width,
            reg::CUR_HEIGHT => self.cur.height,
            reg::CUR_STRIDE => self.cur.stride(),
            reg::CUR_FORMAT => self.cur.format.code(),
            _ => 0,
        }
    }

    /// A register write.
    pub fn reg_write(&mut self, off: u32, v: u32) {
        match off & !3 {
            reg::WIDTH => self.want.0 = v,
            reg::HEIGHT => self.want.1 = v,
            reg::PIXEL_FORMAT => self.want.2 = v,
            reg::MODE_INDEX => self.mode_index = v,
            reg::MODE_SET => {
                if let Some(&(w, h)) = self.modes.get(v as usize) {
                    self.want.0 = w;
                    self.want.1 = h;
                }
            }
            reg::CONTROL => {
                self.set_enabled(v & CTL_ENABLE != 0);
                if v & CTL_COMMIT != 0 {
                    self.refused = !self.wanted().is_some_and(|m| self.set_mode(m));
                }
            }
            reg::VBLANK_IRQ => {
                self.vbl_enable = v & VBL_ENABLE != 0;
                if v & VBL_PENDING != 0 {
                    self.vbl_pending = false;
                }
            }
            reg::PALETTE_INDEX => self.palette_index = v & 0xFF,
            reg::PALETTE_DATA => {
                self.set_palette(self.palette_index as u8, v);
                self.palette_index = (self.palette_index + 1) & 0xFF;
            }
            reg::CURSOR_CONTROL
            | reg::CURSOR_X
            | reg::CURSOR_Y
            | reg::CURSOR_HOT
            | reg::CURSOR_OFFSET => {
                let was = (
                    self.cursor_on,
                    self.cursor_pos,
                    self.cursor_hot,
                    self.cursor_offset,
                );
                match off & !3 {
                    reg::CURSOR_CONTROL => self.cursor_on = v & 1 != 0,
                    reg::CURSOR_X => self.cursor_pos.0 = v as i32,
                    reg::CURSOR_Y => self.cursor_pos.1 = v as i32,
                    reg::CURSOR_HOT => self.cursor_hot = (v & 0xFF, v >> 8 & 0xFF),
                    _ => self.cursor_offset = v,
                }
                let now = (
                    self.cursor_on,
                    self.cursor_pos,
                    self.cursor_hot,
                    self.cursor_offset,
                );
                if was != now {
                    self.changed.all();
                }
            }
            _ => {}
        }
    }

    /// What the card shows as `0x00RRGGBB` words into `out`, with its size:
    /// `None` while the display is off.
    pub fn frame(&self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        if !self.enabled {
            return None;
        }
        let m = self.cur;
        out.clear();
        out.reserve((m.width * m.height) as usize);
        let stride = m.stride() as usize;
        for y in 0..m.height as usize {
            let row = &self.vram[y * stride..];
            convert_row(row, m.width as usize, m.format, &self.palette, out);
        }
        self.draw_ring_overlay(out);
        if self.cursor_on {
            self.draw_cursor(out);
        }
        Some((m.width, m.height))
    }

    /// [`AnubusGfx::frame`] for a reader that keeps `out` between calls:
    /// `out` holds the picture as of `seen` (the reader's token,
    /// `u64::MAX` when it holds nothing of this card's), and only the rows
    /// written since are converted. Gives the size and what changed, in
    /// rows; `None` while the display is off. With the hardware cursor on,
    /// any change converts the whole picture (the cursor is blended into
    /// `out`, so the rows under it cannot be kept).
    pub fn frame_update(
        &mut self,
        out: &mut Vec<u32>,
        seen: &mut u64,
    ) -> Option<((u32, u32), crate::pci::PictureChange)> {
        use crate::pci::PictureChange;
        if !self.enabled {
            return None;
        }
        let m = self.cur;
        let size = (m.width, m.height);
        let stride = m.stride();
        let mut change = self.changed.take(seen);
        if out.len() != (m.width * m.height) as usize {
            change = PictureChange::All;
        }
        if let PictureChange::Rows(lo, hi) = change {
            // Bytes to rows; a write past the picture changes nothing seen
            // (but the cursor's image, when it is on).
            let (a, b) = (lo / stride, hi.div_ceil(stride).min(m.height));
            change = if self.cursor_on || self.ring.overlay.is_some() {
                PictureChange::All
            } else if a >= b {
                PictureChange::Same
            } else {
                PictureChange::Rows(a, b)
            };
        }
        match change {
            PictureChange::Same => {}
            PictureChange::All => {
                self.frame(out);
            }
            PictureChange::Rows(a, b) => {
                let (w, stride) = (m.width as usize, stride as usize);
                for y in a as usize..b as usize {
                    convert_row_into(
                        &self.vram[y * stride..],
                        m.format,
                        &self.palette,
                        &mut out[y * w..(y + 1) * w],
                    );
                }
            }
        }
        Some((size, change))
    }

    /// The hardware cursor over the picture: each of its pixels blended by
    /// its alpha.
    fn draw_cursor(&self, out: &mut [u32]) {
        let (w, h) = (self.cur.width as i32, self.cur.height as i32);
        let (x0, y0) = (
            self.cursor_pos.0 - self.cursor_hot.0 as i32,
            self.cursor_pos.1 - self.cursor_hot.1 as i32,
        );
        for cy in 0..CURSOR_SIDE {
            for cx in 0..CURSOR_SIDE {
                let (x, y) = (x0 + cx as i32, y0 + cy as i32);
                if x < 0 || y < 0 || x >= w || y >= h {
                    continue;
                }
                let at = self.cursor_offset as usize + ((cy * CURSOR_SIDE + cx) * 4) as usize;
                let Some(p) = self.vram.get(at..at + 4) else {
                    continue;
                };
                let a = u32::from(p[0]);
                let i = (y * w + x) as usize;
                let under = out[i];
                let mix = |s: usize, sh: u32| {
                    let (c, u) = (u32::from(p[s]), under >> sh & 0xFF);
                    ((c * a + u * (255 - a) + 127) / 255) << sh
                };
                out[i] = mix(1, 16) | mix(2, 8) | mix(3, 0);
            }
        }
    }
}

/// A row of `out.len()` pixels in `format` at the start of `row`, into
/// `out` as `0x00RRGGBB` words.
pub fn convert_row_into(row: &[u8], format: PixelFormat, palette: &[u32], out: &mut [u32]) {
    let width = out.len();
    match format {
        PixelFormat::Clut8 => {
            for (d, &i) in out.iter_mut().zip(&row[..width]) {
                *d = palette[usize::from(i)];
            }
        }
        PixelFormat::Rgb555 => {
            for (d, p) in out.iter_mut().zip(row[..width * 2].as_chunks::<2>().0) {
                let v = u32::from(u16::from_be_bytes(*p));
                let c = |sh: u32| {
                    let f = v >> sh & 0x1F;
                    f << 3 | f >> 2
                };
                *d = c(10) << 16 | c(5) << 8 | c(0);
            }
        }
        PixelFormat::Xrgb8888 => {
            for (d, p) in out.iter_mut().zip(row[..width * 4].as_chunks::<4>().0) {
                *d = u32::from_be_bytes(*p) & 0x00FF_FFFF;
            }
        }
    }
}

/// A row of `width` pixels in `format` at the start of `row`, appended to
/// `out` as `0x00RRGGBB` words.
pub fn convert_row(
    row: &[u8],
    width: usize,
    format: PixelFormat,
    palette: &[u32],
    out: &mut Vec<u32>,
) {
    match format {
        PixelFormat::Clut8 => out.extend(row[..width].iter().map(|&i| palette[usize::from(i)])),
        PixelFormat::Rgb555 => out.extend(row[..width * 2].as_chunks::<2>().0.iter().map(|p| {
            let v = u32::from(u16::from_be_bytes(*p));
            // Five bits to eight: the top bits repeated below.
            let c = |sh: u32| {
                let f = v >> sh & 0x1F;
                f << 3 | f >> 2
            };
            c(10) << 16 | c(5) << 8 | c(0)
        })),
        PixelFormat::Xrgb8888 => out.extend(
            row[..width * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from_be_bytes(*p) & 0x00FF_FFFF),
        ),
    }
}

impl PciCard for AnubusGfx {
    fn config(&self) -> &PciFunction {
        &self.cfg
    }

    fn config_mut(&mut self) -> &mut PciFunction {
        &mut self.cfg
    }

    fn functions(&self) -> u8 {
        1 + u8::from(self.engine.is_some()) + u8::from(self.pair_3d())
    }

    fn function(&self, f: u8) -> Option<&PciFunction> {
        match f {
            0 => Some(&self.cfg),
            1 => self.engine.as_deref().map(PciCard::config),
            2 => self.second().map(PciCard::config),
            _ => None,
        }
    }

    fn function_mut(&mut self, f: u8) -> Option<&mut PciFunction> {
        match f {
            0 => Some(&mut self.cfg),
            1 => self.engine.as_deref_mut().map(PciCard::config_mut),
            2 => self.second_mut().map(PciCard::config_mut),
            _ => None,
        }
    }

    /// Windows 8 to 15 are the 3D engine's (function 1's), 16 and up its
    /// second board's (function 2's).
    fn read(&mut self, bar: usize, off: u32) -> u32 {
        match bar {
            16.. => {
                if bar == 16 && self.second_follows(off) {
                    return self.engine.as_deref_mut().map_or(0, |e| e.read(0, off));
                }
                self.second_mut().map_or(0, |e| e.read(bar - 16, off))
            }
            8.. => self
                .engine
                .as_deref_mut()
                .map_or(0, |e| e.read(bar - 8, off)),
            0 => {
                let i = (off & !3) as usize;
                self.vram
                    .get(i..i + 4)
                    .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            }
            1 => self.reg_read(off),
            _ => 0,
        }
    }

    fn read_byte(&mut self, bar: usize, off: u32) -> u8 {
        match bar {
            16.. => self.second_mut().map_or(0, |e| e.read_byte(bar - 16, off)),
            8.. => self
                .engine
                .as_deref_mut()
                .map_or(0, |e| e.read_byte(bar - 8, off)),
            0 => self.vram.get(off as usize).copied().unwrap_or(0),
            // A byte of a register, without the side effect a read of
            // `PALETTE_DATA` has but for its first byte.
            _ if off & 3 != 0 && off & !3 == reg::PALETTE_DATA => {
                (self.palette[(self.palette_index & 0xFF) as usize] >> (8 * (off & 3))) as u8
            }
            _ => (self.read(bar, off & !3) >> (8 * (off & 3))) as u8,
        }
    }

    fn write(&mut self, bar: usize, off: u32, le: u32, mask: u32, ram: &mut [u8]) {
        match bar {
            16.. => {
                if let Some(e) = self.second_mut() {
                    e.write(bar - 16, off, le, mask, ram);
                }
            }
            8.. => {
                if let Some(e) = self.engine.as_deref_mut() {
                    e.write(bar - 8, off, le, mask, ram);
                }
            }
            0 => {
                let i = (off & !3) as usize;
                if let Some(b) = self.vram.get_mut(i..i + 4) {
                    let old = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    let new = (old & !mask) | (le & mask);
                    // (A store of what is there already changes nothing
                    // a reader has to convert again.)
                    if new != old {
                        b.copy_from_slice(&new.to_le_bytes());
                        self.changed.span(i as u32, i as u32 + 4);
                    }
                }
            }
            1 => {
                // A narrow store changes the bytes it names of what the
                // register holds (not of what it reads: `PALETTE_DATA`).
                let old = match off & !3 {
                    _ if mask == u32::MAX => 0,
                    reg::PALETTE_DATA => self.palette[(self.palette_index & 0xFF) as usize],
                    reg::CONTROL => u32::from(self.enabled) * CTL_ENABLE,
                    reg::VBLANK_IRQ => u32::from(self.vbl_enable) * VBL_ENABLE,
                    o => self.reg_read(o),
                };
                let v = (old & !mask) | (le & mask);
                if !self.ring_write(off & !3, v, ram) {
                    self.reg_write(off, v);
                }
            }
            _ => {}
        }
    }

    fn advance(&mut self, cycles: u32, ram: &mut [u8]) {
        if let Some(e) = self.engine.as_deref_mut() {
            e.advance(cycles, ram);
        }
        if let Some(e) = self.second.get_mut() {
            e.advance(cycles, ram);
        }
        self.cycle += cycles;
        while self.cycle >= FRAME_CYCLES {
            self.cycle -= FRAME_CYCLES;
            self.vblank();
        }
    }

    fn irq(&self) -> bool {
        self.irq_pending()
    }

    fn take_writes(&mut self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.wrote)
    }

    fn reset(&mut self) {
        let modes = std::mem::take(&mut self.modes);
        let vram = std::mem::take(&mut self.vram);
        // The configuration the Mac OS saved is kept, as a card's
        // non-volatile memory would keep it.
        let preferred = self.driver.preferred;
        // The 3D engine stays on the card, reset, drawing with what it
        // drew with.
        let engine = self.engine.take().map(|mut e| {
            let (backend, note) = (e.raster_backend(), e.raster_note.take());
            e.reset();
            e.choose_raster(backend);
            if e.raster_note.is_none() {
                e.raster_note = note;
            }
            e
        });
        *self = AnubusGfx::new();
        self.set_3d(engine.is_some());
        self.engine = engine;
        self.modes = modes;
        self.driver.preferred = preferred;
        self.changed.all();
        // The memory keeps what it held (the picture is off until a driver
        // turns the display on).
        self.vram = vram;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rd(c: &mut AnubusGfx, off: u32) -> u32 {
        c.read(1, off)
    }

    fn wr(c: &mut AnubusGfx, off: u32, v: u32) {
        c.write(1, off, v, u32::MAX, &mut []);
    }

    #[test]
    fn the_identity_registers_and_the_configuration_space() {
        let mut c = AnubusGfx::new();
        assert_eq!(rd(&mut c, reg::ID), 0x414E_4758);
        assert_eq!(&rd(&mut c, reg::ID).to_be_bytes(), b"ANGX");
        assert_eq!(rd(&mut c, reg::VERSION), 2);
        assert_eq!(rd(&mut c, reg::CAPS), CAP_CURSOR | CAP_VBLANK | CAP_RING);
        assert_eq!(rd(&mut c, reg::VRAM_SIZE), 32 << 20);
        // Read-only registers ignore writes.
        wr(&mut c, reg::ID, 0);
        wr(&mut c, reg::VRAM_SIZE, 7);
        wr(&mut c, reg::MODE_COUNT, 99);
        assert_eq!(rd(&mut c, reg::ID), ID);
        assert_eq!(rd(&mut c, reg::VRAM_SIZE), 32 << 20);
        assert_eq!(rd(&mut c, reg::MODE_COUNT), 10);
        let f = c.config();
        assert_eq!(f.read(0), 0x4758_414E, "device and vendor");
        assert_eq!(f.read(8) >> 8, 0x03_8000, "a display");
        assert_eq!(f.read(0x3C) >> 8 & 0xFF, 1, "INTA#");
        // BAR 0 sizes as 32 MB of prefetchable memory, BAR 1 as 4 KB.
        let mut f = f.clone();
        f.write(0x10, u32::MAX);
        assert_eq!(f.read(0x10), 0xFE00_0008);
        f.write(0x14, u32::MAX);
        assert_eq!(f.read(0x14), 0xFFFF_F000);
    }

    /// The 3D engine as a pair: a second Voodoo2 as the card's third
    /// function, both boards reporting the pair; once Glide has the
    /// second board snoop the first one's window, its registers read as
    /// the first board's (Glide waits on both), but for the init and
    /// video registers, which stay its own. Without the engine, or as a
    /// single board again, there is no third function.
    #[test]
    fn the_3d_engine_as_a_pair_is_a_third_function_that_follows_the_first() {
        use crate::voodoo2::reg;
        let at = |r: usize| (r * 4) as u32;
        let mut c = AnubusGfx::default();
        c.set_3d(true);
        assert_eq!(c.functions(), 2);
        assert!(c.function(2).is_none() && c.second().is_none());
        c.set_3d_pair(true);
        assert!(c.pair_3d());
        assert_eq!(c.functions(), 3);
        let id = c.function(2).expect("the second board").cfg[..4].to_vec();
        assert_eq!(id, [0x1A, 0x12, 0x02, 0x00], "a Voodoo2");
        assert_ne!(c.read(8, at(reg::FBI_INIT5)) & 1 << 14, 0);
        assert_ne!(c.read(16, at(reg::FBI_INIT5)) & 1 << 14, 0);
        // Each board has its own registers until the second one snoops.
        c.write(8, at(reg::COLOR0), 0x0012_3456, u32::MAX, &mut []);
        c.write(8, at(reg::FBI_INIT3), 0, u32::MAX, &mut []);
        assert_eq!(c.read(8, at(reg::COLOR0)), 0x0012_3456);
        assert_eq!(c.read(16, at(reg::COLOR0)), 0);
        let own = c.read(16, at(reg::FBI_INIT3));
        let snoop = usize::from(crate::voodoo2::INIT_ENABLE) + 2;
        c.function_mut(2).expect("the second board").cfg[snoop] |= 0x80;
        assert_eq!(c.read(16, at(reg::COLOR0)), 0x0012_3456, "the first's");
        assert_eq!(c.read(16, at(reg::FBI_INIT3)), own, "its own");
        // A single board again, and no engine.
        c.set_3d_pair(false);
        assert_eq!(c.functions(), 2);
        assert_eq!(c.read(8, at(reg::FBI_INIT5)) & 1 << 14, 0);
        c.set_3d_pair(true);
        c.set_3d(false);
        assert_eq!(c.functions(), 1);
        assert!(!c.pair_3d() && c.second().is_none());
    }

    #[test]
    fn the_mode_list_is_read_through_mode_index() {
        let mut c = AnubusGfx::new();
        assert_eq!(rd(&mut c, reg::MODE_COUNT), 10);
        let mut seen = Vec::new();
        for i in 0..rd(&mut c, reg::MODE_COUNT) {
            wr(&mut c, reg::MODE_INDEX, i);
            assert_eq!(rd(&mut c, reg::MODE_INDEX), i);
            seen.push((
                rd(&mut c, reg::MODE_INFO_WIDTH),
                rd(&mut c, reg::MODE_INFO_HEIGHT),
                rd(&mut c, reg::MODE_INFO_FORMATS),
            ));
        }
        assert_eq!(
            seen,
            [
                (640, 480, 7),
                (800, 600, 7),
                (1024, 768, 7),
                (1280, 720, 7),
                (1280, 1024, 7),
                (1600, 1200, 7),
                (1920, 1080, 7),
                (2560, 1440, 7),
                (3440, 1440, 7),
                // 5120x1440 at 32 bits is 29.5 MB: it fits 32 MB.
                (5120, 1440, 7),
            ]
        );
        // Past the end: nothing.
        wr(&mut c, reg::MODE_INDEX, 10);
        assert_eq!(rd(&mut c, reg::MODE_INFO_WIDTH), 0);
        assert_eq!(rd(&mut c, reg::MODE_INFO_FORMATS), 0);
    }

    #[test]
    fn a_custom_size_joins_the_list_when_the_card_can_show_it() {
        let mut c = AnubusGfx::with_custom(1366, 768);
        assert_eq!(rd(&mut c, reg::MODE_COUNT), 11);
        wr(&mut c, reg::MODE_INDEX, 10);
        assert_eq!(rd(&mut c, reg::MODE_INFO_WIDTH), 1366);
        assert_eq!(rd(&mut c, reg::MODE_INFO_HEIGHT), 768);
        assert_eq!(rd(&mut c, reg::MODE_INFO_FORMATS), 7);
        // One already listed is not listed twice; an odd width, a size too
        // small or too large is refused.
        assert!(c.add_mode(640, 480));
        assert_eq!(c.modes().len(), 11);
        assert!(!c.add_mode(641, 480));
        assert!(!c.add_mode(300, 200));
        assert!(!c.add_mode(5122, 1440));
        assert!(!c.add_mode(640, 3000));
        assert_eq!(c.modes().len(), 11);
        // 5120x2880 fits in 8 and 16 bits (14.7 and 29.5 MB), not in 32.
        assert!(c.add_mode(5120, 2880));
        assert_eq!(c.formats(5120, 2880), 3);
        // The list survives a reset.
        c.reset();
        assert_eq!(c.modes().len(), 12);
    }

    #[test]
    fn stride_is_the_rows_bytes_rounded_to_four() {
        assert_eq!(stride(640, PixelFormat::Clut8), 640);
        assert_eq!(stride(640, PixelFormat::Rgb555), 1280);
        assert_eq!(stride(640, PixelFormat::Xrgb8888), 2560);
        assert_eq!(stride(1366, PixelFormat::Clut8), 1368);
        assert_eq!(stride(1366, PixelFormat::Rgb555), 2732);
        assert_eq!(stride(5120, PixelFormat::Xrgb8888), 20480);
        // The register follows what is asked for, before it is taken.
        let mut c = AnubusGfx::new();
        assert_eq!(rd(&mut c, reg::STRIDE), 640);
        wr(&mut c, reg::WIDTH, 1366);
        assert_eq!(rd(&mut c, reg::STRIDE), 1368);
        wr(&mut c, reg::PIXEL_FORMAT, 1);
        assert_eq!(rd(&mut c, reg::STRIDE), 2732);
        wr(&mut c, reg::PIXEL_FORMAT, 2);
        assert_eq!(rd(&mut c, reg::STRIDE), 5464);
        // An impossible width or format: 0.
        wr(&mut c, reg::WIDTH, 6000);
        assert_eq!(rd(&mut c, reg::STRIDE), 0);
        wr(&mut c, reg::WIDTH, 800);
        wr(&mut c, reg::PIXEL_FORMAT, 3);
        assert_eq!(rd(&mut c, reg::STRIDE), 0);
        // The mode shown has not moved.
        assert_eq!(rd(&mut c, reg::CUR_WIDTH), 640);
        assert_eq!(rd(&mut c, reg::CUR_STRIDE), 640);
    }

    #[test]
    fn a_mode_is_taken_whole_or_refused() {
        let mut c = AnubusGfx::new();
        assert_eq!(c.mode(), START);
        wr(&mut c, reg::MODE_SET, 6);
        assert_eq!(
            (rd(&mut c, reg::WIDTH), rd(&mut c, reg::HEIGHT)),
            (1920, 1080)
        );
        wr(&mut c, reg::PIXEL_FORMAT, 2);
        // Asked for, not yet shown.
        assert_eq!(c.mode(), START);
        wr(&mut c, reg::CONTROL, CTL_ENABLE | CTL_COMMIT);
        assert_eq!(rd(&mut c, reg::CONTROL), CTL_ENABLE, "commit reads 0");
        assert_eq!(
            c.mode(),
            Mode {
                width: 1920,
                height: 1080,
                format: PixelFormat::Xrgb8888
            }
        );
        assert_eq!(rd(&mut c, reg::CUR_WIDTH), 1920);
        assert_eq!(rd(&mut c, reg::CUR_HEIGHT), 1080);
        assert_eq!(rd(&mut c, reg::CUR_STRIDE), 7680);
        assert_eq!(rd(&mut c, reg::CUR_FORMAT), 2);
        // Too big for the memory: refused, the mode shown stays.
        wr(&mut c, reg::WIDTH, 5120);
        wr(&mut c, reg::HEIGHT, 2880);
        wr(&mut c, reg::CONTROL, CTL_ENABLE | CTL_COMMIT);
        assert_eq!(rd(&mut c, reg::CONTROL), CTL_ENABLE | CTL_REFUSED);
        assert_eq!(rd(&mut c, reg::CUR_WIDTH), 1920);
        // An unknown format, an odd width: refused.
        for (w, h, f) in [(800, 600, 9), (801, 600, 0), (800, 100, 0)] {
            wr(&mut c, reg::WIDTH, w);
            wr(&mut c, reg::HEIGHT, h);
            wr(&mut c, reg::PIXEL_FORMAT, f);
            wr(&mut c, reg::CONTROL, CTL_COMMIT);
            assert_eq!(rd(&mut c, reg::CONTROL) & CTL_REFUSED, CTL_REFUSED);
            assert_eq!(rd(&mut c, reg::CUR_WIDTH), 1920);
        }
        // A custom size that is not in the list is still a mode.
        wr(&mut c, reg::WIDTH, 1366);
        wr(&mut c, reg::HEIGHT, 768);
        wr(&mut c, reg::PIXEL_FORMAT, 1);
        wr(&mut c, reg::CONTROL, CTL_ENABLE | CTL_COMMIT);
        assert_eq!(rd(&mut c, reg::CONTROL), CTL_ENABLE, "refused is cleared");
        assert_eq!(rd(&mut c, reg::CUR_WIDTH), 1366);
        assert_eq!(rd(&mut c, reg::CUR_STRIDE), 2732);
        // MODE_SET past the list changes nothing.
        wr(&mut c, reg::MODE_SET, 77);
        assert_eq!(rd(&mut c, reg::WIDTH), 1366);
    }

    #[test]
    fn the_frame_buffer_window_keeps_the_guests_byte_order() {
        let mut c = AnubusGfx::new();
        // A big-endian guest stores the word 11223344 at 8: the bus hands
        // the card its bytes in memory order as a little-endian word.
        c.write(
            0,
            8,
            u32::from_le_bytes([0x11, 0x22, 0x33, 0x44]),
            u32::MAX,
            &mut [],
        );
        assert_eq!(&c.vram[8..12], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(c.read(0, 8), u32::from_le_bytes([0x11, 0x22, 0x33, 0x44]));
        assert_eq!(c.read_byte(0, 9), 0x22);
        // A byte store changes its byte alone.
        c.write(0, 8, 0xAA << 16, 0xFF << 16, &mut []);
        assert_eq!(&c.vram[8..12], &[0x11, 0x22, 0xAA, 0x44]);
        // Past the memory: nothing, and zero.
        c.write(0, VRAM_BYTES as u32, 1, u32::MAX, &mut []);
        assert_eq!(c.read(0, VRAM_BYTES as u32), 0);
    }

    /// A reader that keeps the picture has only the rows written since
    /// converted, and nothing at all when nothing was; the result is the
    /// whole conversion's every time.
    #[test]
    fn only_what_changed_is_converted_for_a_reader_that_keeps_the_picture() {
        use crate::pci::PictureChange::{All, Rows, Same};
        let mut c = AnubusGfx::new();
        let (mut out, mut seen) = (Vec::new(), u64::MAX);
        assert_eq!(c.frame_update(&mut out, &mut seen), None, "off");
        wr(&mut c, reg::WIDTH, 5120);
        wr(&mut c, reg::HEIGHT, 1440);
        wr(&mut c, reg::PIXEL_FORMAT, PixelFormat::Xrgb8888.code());
        wr(&mut c, reg::CONTROL, CTL_ENABLE | CTL_COMMIT);
        let size = (5120, 1440);
        let stride = 5120 * 4;
        let whole = |c: &AnubusGfx| {
            let mut v = Vec::new();
            c.frame(&mut v);
            v
        };
        assert_eq!(c.frame_update(&mut out, &mut seen), Some((size, All)));
        assert_eq!(out.len(), 5120 * 1440);
        // An idle screen: not converted (a sentinel in the copy stays).
        out[9] = 0xDEAD;
        for _ in 0..3 {
            assert_eq!(c.frame_update(&mut out, &mut seen), Some((size, Same)));
        }
        assert_eq!(out[9], 0xDEAD);
        out[9] = 0;
        // A store of what is there already changes nothing.
        c.write(0, 64, 0, u32::MAX, &mut []);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some((size, Same)));
        // Stores in rows 100 and 102, between two frames: rows 100-102.
        let px = u32::from_le_bytes([0, 0x12, 0x34, 0x56]);
        c.write(0, stride * 100 + 40, px, u32::MAX, &mut []);
        c.write(0, stride * 102 + 4, px, u32::MAX, &mut []);
        assert_eq!(
            c.frame_update(&mut out, &mut seen),
            Some((size, Rows(100, 103)))
        );
        assert_eq!(out[5120 * 100 + 10], 0x12_3456);
        assert_eq!(out, whole(&c));
        // The last row; and a store past the picture, which is not seen.
        c.write(0, stride * 1439, px, u32::MAX, &mut []);
        assert_eq!(
            c.frame_update(&mut out, &mut seen),
            Some((size, Rows(1439, 1440)))
        );
        c.write(0, stride * 1440 + 16, px, u32::MAX, &mut []);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some((size, Same)));
        assert_eq!(out, whole(&c));
        // The driver's grey page says what it wrote.
        c.touched(0, 8);
        assert_eq!(
            c.frame_update(&mut out, &mut seen),
            Some((size, Rows(0, 1)))
        );
        // A copy of another size (the reader showed something else) is
        // made anew, whatever the token says.
        out.truncate(100);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some((size, All)));
        assert_eq!(out, whole(&c));
        // A mode change, in 256 colours a palette entry, the display off
        // and on: everything. The same palette entry again: nothing.
        wr(&mut c, reg::WIDTH, 640);
        wr(&mut c, reg::HEIGHT, 480);
        wr(&mut c, reg::PIXEL_FORMAT, PixelFormat::Clut8.code());
        wr(&mut c, reg::CONTROL, CTL_ENABLE | CTL_COMMIT);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some(((640, 480), All)));
        wr(&mut c, reg::PALETTE_INDEX, 0);
        wr(&mut c, reg::PALETTE_DATA, 0x11_2233);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some(((640, 480), All)));
        assert_eq!(out[0], 0x11_2233);
        wr(&mut c, reg::PALETTE_INDEX, 0);
        wr(&mut c, reg::PALETTE_DATA, 0x11_2233);
        assert_eq!(
            c.frame_update(&mut out, &mut seen),
            Some(((640, 480), Same))
        );
        wr(&mut c, reg::CONTROL, 0);
        assert_eq!(c.frame_update(&mut out, &mut seen), None);
        wr(&mut c, reg::CONTROL, CTL_ENABLE);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some(((640, 480), All)));
        // With the hardware cursor on, a changed row converts everything
        // (the cursor is blended into the copy), and so does moving it.
        wr(&mut c, reg::CURSOR_CONTROL, 1);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some(((640, 480), All)));
        c.write(0, 640 * 7, 0xFF, 0xFF, &mut []);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some(((640, 480), All)));
        wr(&mut c, reg::CURSOR_X, 30);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some(((640, 480), All)));
        wr(&mut c, reg::CURSOR_X, 30);
        assert_eq!(
            c.frame_update(&mut out, &mut seen),
            Some(((640, 480), Same))
        );
        assert_eq!(out, whole(&c));
        // A second reader is not told "nothing" because the first is up to
        // date; nor is the first after a reset.
        let (mut out2, mut seen2) = (Vec::new(), u64::MAX);
        assert_eq!(
            c.frame_update(&mut out2, &mut seen2),
            Some(((640, 480), All))
        );
        c.reset();
        c.set_enabled(true);
        assert_eq!(c.frame_update(&mut out, &mut seen), Some(((640, 480), All)));
    }

    #[test]
    fn each_format_converts_to_xrgb() {
        let mut c = AnubusGfx::new();
        let mut out = Vec::new();
        assert_eq!(c.frame(&mut out), None, "off until enabled");
        // 8-bit: through the palette. A 322-pixel row is 324 bytes: the
        // second row starts at 324, not 322.
        assert!(c.set_mode(Mode {
            width: 322,
            height: 200,
            format: PixelFormat::Clut8
        }));
        c.set_enabled(true);
        wr(&mut c, reg::PALETTE_INDEX, 5);
        wr(&mut c, reg::PALETTE_DATA, 0xFF12_3456);
        wr(&mut c, reg::PALETTE_DATA, 0x00AB_CDEF);
        assert_eq!(rd(&mut c, reg::PALETTE_INDEX), 7, "the index moves on");
        assert_eq!((c.palette(5), c.palette(6)), (0x12_3456, 0xAB_CDEF));
        c.vram[0] = 5;
        c.vram[321] = 6;
        c.vram[322] = 6; // padding: never shown
        c.vram[324] = 6;
        assert_eq!(c.frame(&mut out), Some((322, 200)));
        assert_eq!(out.len(), 322 * 200);
        assert_eq!(
            (out[0], out[321], out[322]),
            (0x12_3456, 0xAB_CDEF, 0xAB_CDEF)
        );
        assert_eq!(out[1], 0, "palette entry 0 of the grey ramp");

        // RGB555, big-endian: 0RRRRRGG GGGBBBBB.
        assert!(c.set_mode(Mode {
            width: 320,
            height: 200,
            format: PixelFormat::Rgb555
        }));
        c.vram[..8].copy_from_slice(&[0x7C, 0x00, 0x03, 0xE0, 0x00, 0x1F, 0xFF, 0xFF]);
        c.vram[640..642].copy_from_slice(&[0x42, 0x10]); // 10000 each
        c.frame(&mut out);
        assert_eq!(&out[..4], &[0xFF_0000, 0x00_FF00, 0x00_00FF, 0xFF_FFFF]);
        assert_eq!(out[320], 0x84_8484, "five bits widened to eight");

        // XRGB8888: the first byte is not shown.
        assert!(c.set_mode(Mode {
            width: 320,
            height: 200,
            format: PixelFormat::Xrgb8888
        }));
        c.vram[..8].copy_from_slice(&[0xFF, 0x12, 0x34, 0x56, 0x00, 0xAB, 0xCD, 0xEF]);
        c.vram[1280..1284].copy_from_slice(&[0x80, 1, 2, 3]);
        c.frame(&mut out);
        assert_eq!(&out[..2], &[0x12_3456, 0xAB_CDEF]);
        assert_eq!(out[320], 0x01_0203);
    }

    #[test]
    fn the_largest_mode_converts_from_the_end_of_its_frame() {
        let mut c = AnubusGfx::new();
        let m = Mode {
            width: 5120,
            height: 1440,
            format: PixelFormat::Xrgb8888,
        };
        assert_eq!(m.bytes(), 29_491_200);
        assert!(c.set_mode(m));
        c.set_enabled(true);
        let last = (m.bytes() - 4) as usize;
        c.vram[last..last + 4].copy_from_slice(&[0, 9, 8, 7]);
        let mut out = Vec::new();
        assert_eq!(c.frame(&mut out), Some((5120, 1440)));
        assert_eq!(out.len(), 5120 * 1440);
        assert_eq!(*out.last().unwrap(), 0x09_0807);
    }

    #[test]
    fn the_vertical_blank_interrupts_when_enabled_until_acknowledged() {
        let mut c = AnubusGfx::new();
        assert!(!c.irq());
        c.advance(FRAME_CYCLES - 1, &mut []);
        assert_eq!(rd(&mut c, reg::VBLANK_COUNT), 0);
        c.advance(1, &mut []);
        assert_eq!(rd(&mut c, reg::VBLANK_COUNT), 1);
        // Pending, but not enabled: no interrupt.
        assert_eq!(rd(&mut c, reg::VBLANK_IRQ), VBL_PENDING);
        assert!(!c.irq());
        wr(&mut c, reg::VBLANK_IRQ, VBL_ENABLE);
        assert_eq!(rd(&mut c, reg::VBLANK_IRQ), VBL_PENDING | VBL_ENABLE);
        assert!(c.irq(), "enabled while one is pending");
        // Writing 1 to the pending bit acknowledges; the enable stays as
        // written with it.
        wr(&mut c, reg::VBLANK_IRQ, VBL_ENABLE | VBL_PENDING);
        assert_eq!(rd(&mut c, reg::VBLANK_IRQ), VBL_ENABLE);
        assert!(!c.irq());
        // Sixty a second of device time; reading does not acknowledge.
        c.advance(7_833_600, &mut []);
        assert_eq!(rd(&mut c, reg::VBLANK_COUNT), 61);
        assert!(c.irq());
        assert!(c.irq());
        // Disabled: the line drops, the blank stays pending.
        wr(&mut c, reg::VBLANK_IRQ, 0);
        assert!(!c.irq());
        assert_eq!(rd(&mut c, reg::VBLANK_IRQ), VBL_PENDING);
        // A byte store to the enable does not acknowledge.
        c.write(1, reg::VBLANK_IRQ, VBL_ENABLE, 0xFF, &mut []);
        assert!(c.irq());
        // A reset: off, nothing pending.
        c.reset();
        assert!(!c.irq());
        assert_eq!(rd(&mut c, reg::VBLANK_IRQ), 0);
        assert_eq!(rd(&mut c, reg::VBLANK_COUNT), 0);
    }

    #[test]
    fn the_hardware_cursor_is_blended_over_the_picture_and_clipped() {
        let mut c = AnubusGfx::new();
        assert!(c.set_mode(Mode {
            width: 320,
            height: 200,
            format: PixelFormat::Xrgb8888
        }));
        c.set_enabled(true);
        // A white picture; the cursor image after the frame: opaque red at
        // (0,0), half-transparent blue at (1,0), the rest transparent.
        let frame = 320 * 200 * 4;
        c.vram[..frame].fill(0xFF);
        c.vram[frame..frame + 8].copy_from_slice(&[0xFF, 0xFF, 0, 0, 0x80, 0, 0, 0xFF]);
        wr(&mut c, reg::CURSOR_OFFSET, frame as u32);
        wr(&mut c, reg::CURSOR_X, 10);
        wr(&mut c, reg::CURSOR_Y, 20);
        let mut out = Vec::new();
        c.frame(&mut out);
        assert_eq!(out[20 * 320 + 10], 0xFF_FFFF, "not shown yet");
        wr(&mut c, reg::CURSOR_CONTROL, 1);
        c.frame(&mut out);
        assert_eq!(out[20 * 320 + 10], 0xFF_0000);
        assert_eq!(out[20 * 320 + 11], 0x7F_7FFF, "half blue over white");
        assert_eq!(out[20 * 320 + 12], 0xFF_FFFF, "transparent");
        // The hot spot moves the image, and a cursor off the edge is
        // clipped, not wrapped.
        wr(&mut c, reg::CURSOR_HOT, 1);
        c.frame(&mut out);
        assert_eq!(out[20 * 320 + 9], 0xFF_0000);
        wr(&mut c, reg::CURSOR_X, 0);
        c.frame(&mut out);
        assert_eq!(out[20 * 320], 0x7F_7FFF, "the second column at 0");
        assert_eq!(out[19 * 320 + 319], 0xFF_FFFF, "no wrap to the row above");
        wr(&mut c, reg::CURSOR_X, (-40i32) as u32);
        wr(&mut c, reg::CURSOR_Y, 5000);
        assert_eq!(rd(&mut c, reg::CURSOR_X) as i32, -40);
        c.frame(&mut out);
        assert!(out.iter().all(|&p| p == 0xFF_FFFF));
    }
}
