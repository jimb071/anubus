//! A 3dfx Voodoo2 (`121A:0002`): a 3D-only PCI card with no expansion ROM
//! and no display of its own (on a real Mac it sits between the display
//! card and the monitor on a pass-through cable and takes the screen over
//! while it draws). Written from the Voodoo2 register interface and 3dfx's
//! released Glide source; 3dfx's "Voodoo2 beta 5" Glide 3 and OpenGL
//! renderer set it up and draw Quake II on it (untextured under Mac OS
//! 9.2.2's OpenGL 1.2.4, which the renderer misreads; textured with the
//! renderer patched: see `docs/ppc-g4.md`).
//!
//! PCI: vendor `121A`, device `0002`, class `040000`; BAR 0 the 16 MB
//! window: registers `000000-3FFFFF` (the register index in address bits
//! 9-2, a chip mask in bits 13-10 (0 = all; bit 0 the FBI, bits 1-2 the two
//! TMUs), bit 20 byte-swaps the data (big-endian hosts), bit 21 the command
//! FIFO while `fbiInit7` bit 8 enables it), the linear frame buffer
//! `400000-7FFFFF`, texture memory `800000-FFFFFF` (write only; the TMU by
//! number in address bits 22-21). The PCI configuration register
//! `initEnable` (`0x40`): bit 0 lets `fbiInit0-7` be written, bit 2 makes
//! a read of `fbiInit2` give the last DAC read, bits 19-12 the chip's
//! revision (read only); `siProcess` (`0x54`) measures at once.
//!
//! Memory: a frame buffer of up to three 1024x1024 16-bit colour buffers
//! and a 16-bit auxiliary (depth or alpha) buffer (the host only reaches
//! them through the linear frame buffer, so their layout is the model's),
//! and 4 MB of texture memory a TMU (8 MB). The model renders in `f64`
//! with the colour precision of the chip (8 bits a component in the
//! pipeline, RGB565 in the buffers), not bit for bit. Or the host GPU
//! draws, with the feature `gpu` and `VOODOO2_RASTER` (or
//! [`Voodoo2::set_raster_backend`]): a render pipeline or a compute
//! shader behind the same front end ([`raster`]).
//!
//! Drawing: triangles from the gradient registers (`triangleCMD`, and the
//! floating-point `ftriangleCMD` set) or from vertices through the setup
//! unit (`sSetupMode`, `sVx`.., `sBeginTriCMD`, `sDrawTriCMD`; strips and
//! fans), rasterized at pixel centres with a top-left rule; flat and
//! Gouraud colour, two TMUs with perspective correction, mipmap level
//! selection, bilinear filtering, clamping or wrapping, the texture formats
//! RGB332, A8, I8, AI44, P8, P8 with alpha, ARGB8332, RGB565, ARGB1555,
//! ARGB4444, AI88, AP88 and (approximately) the YIQ/NCC formats; the TMU
//! and FBI colour and alpha combine units; chroma key; alpha test; Z or W
//! depth with bias and all eight functions; fog (table, iterated alpha, Z
//! or W, constant); alpha blending with every factor; clipping; the Y
//! origin flip; ordered dither (4x4 or 2x2); `fastfillCMD`; the 2D
//! engine's SGRAM fill (`bltCommand` 3, how Glide clears buffers);
//! `swapbufferCMD` (the front buffer changes at once; written straight to
//! the register while the command FIFO is on, it only counts as pending);
//! the TMUs' configuration output (`trexInit1` bit 18); the beam position
//! from the sync timing; the linear frame buffer in every 16- and 32-bit
//! format, through the pixel pipeline or not. The command FIFO is a ring
//! (jumps to frame-memory addresses), with packets 0, 1, 3 (independent
//! triangles, strips and fans with the setup mode in the header), 4 and 5
//! (frame memory, 3D LFB, texture port); type 2 (2D) is skipped.

use crate::pci::{Measurement, PciCard, PciFunction};

#[cfg(feature = "gpu")]
mod gpu;
pub mod raster;
#[cfg(feature = "gpu")]
mod vsa_gpu;

use raster::{RasterBackend, State, Target, TriangleSetup, Voodoo2Rasterizer, VsaMirror};

pub const VENDOR: u16 = 0x121A;
pub const DEVICE: u16 = 0x0002;
pub const CLASS: u32 = 0x04_0000;
/// BAR 0.
pub const WINDOW: u32 = 16 << 20;
/// Frame-buffer memory the card reports (and its buffers' pixel limit).
pub const FB_BYTES: usize = 4 << 20;
/// Texture memory a TMU of a Voodoo2 card (the most `texBaseAddr`'s 19
/// bits of 8 bytes reach, and the most 3dfx's drivers look for).
pub const TEX_BYTES: usize = 4 << 20;
/// The most texture memory a TMU can be given
/// ([`Voodoo2::set_texture_memory`]): `texBaseAddr` then has 22 bits.
pub const TEX_BYTES_MAX: usize = 32 << 20;
/// The model's buffer size (pixels a side).
const BUF: usize = 1024;
/// The initEnable configuration register (`fbiInit` write enable in bit 0,
/// the `fbiInit2`/`fbiInit3` remap for DAC reads in bit 2).
pub const INIT_ENABLE: u8 = 0x40;
/// The FBI ("chuck") revision a Voodoo2 reports in initEnable bits 15-12.
pub const CHUCK_REVISION: u32 = 4;
/// The silicon-process measurement configuration register.
pub const SI_PROCESS: u8 = 0x54;
/// The oscillator count it reports.
pub const SI_PROCESS_COUNT: u32 = 5500;
/// A configuration register no Voodoo2 has, read-only: bit 0 says the
/// board is one of a scan-line interleaved pair (the cable between two
/// boards, which the chip reports in `fbiInit5` bit 14). It is in the
/// configuration space so that a save state keeps it without a field of
/// its own ([`Voodoo2::set_paired`]).
pub const PAIR_STRAP: u8 = 0x60;
/// What the TMUs send when asked for their configuration (trexInit1 bit
/// 18): TMU revision 1 (bits 2-0; Glide adds 3 for a Voodoo2), bit 4, and
/// bit 6 for a second TMU (as MAME's Voodoo2).
pub const TMU_CONFIG: u32 = 0x11 | 0x40;
/// Device cycles a frame (60 Hz at the G4's 7.8336 MHz device clock).
pub const FRAME_CYCLES: u32 = 7_833_600 / 60;

/// Register indexes (byte offset / 4).
pub mod reg {
    pub const STATUS: usize = 0; // 0x000
    pub const INTR_CTRL: usize = 1; // 0x004
    pub const VERTEX_AX: usize = 0x008 / 4;
    pub const START_R: usize = 0x020 / 4;
    pub const TRIANGLE_CMD: usize = 0x080 / 4;
    pub const F_VERTEX_AX: usize = 0x088 / 4;
    pub const F_TRIANGLE_CMD: usize = 0x100 / 4;
    pub const FBZ_COLOR_PATH: usize = 0x104 / 4;
    pub const FOG_MODE: usize = 0x108 / 4;
    pub const ALPHA_MODE: usize = 0x10C / 4;
    pub const FBZ_MODE: usize = 0x110 / 4;
    pub const LFB_MODE: usize = 0x114 / 4;
    pub const CLIP_LEFT_RIGHT: usize = 0x118 / 4;
    pub const CLIP_LOWY_HIGHY: usize = 0x11C / 4;
    pub const NOP_CMD: usize = 0x120 / 4;
    pub const FASTFILL_CMD: usize = 0x124 / 4;
    pub const SWAPBUFFER_CMD: usize = 0x128 / 4;
    pub const FOG_COLOR: usize = 0x12C / 4;
    pub const ZA_COLOR: usize = 0x130 / 4;
    pub const CHROMA_KEY: usize = 0x134 / 4;
    pub const CHROMA_RANGE: usize = 0x138 / 4;
    pub const STIPPLE: usize = 0x140 / 4;
    pub const COLOR0: usize = 0x144 / 4;
    pub const COLOR1: usize = 0x148 / 4;
    pub const FBI_PIXELS_IN: usize = 0x14C / 4;
    pub const FBI_CHROMA_FAIL: usize = 0x150 / 4;
    pub const FBI_ZFUNC_FAIL: usize = 0x154 / 4;
    pub const FBI_AFUNC_FAIL: usize = 0x158 / 4;
    pub const FBI_PIXELS_OUT: usize = 0x15C / 4;
    pub const FOG_TABLE: usize = 0x160 / 4;
    pub const CMD_FIFO_BASE_ADDR: usize = 0x1E0 / 4;
    pub const CMD_FIFO_BUMP: usize = 0x1E4 / 4;
    pub const CMD_FIFO_RD_PTR: usize = 0x1E8 / 4;
    pub const CMD_FIFO_A_MIN: usize = 0x1EC / 4;
    pub const CMD_FIFO_A_MAX: usize = 0x1F0 / 4;
    pub const CMD_FIFO_DEPTH: usize = 0x1F4 / 4;
    pub const CMD_FIFO_HOLES: usize = 0x1F8 / 4;
    pub const FBI_INIT4: usize = 0x200 / 4;
    pub const V_RETRACE: usize = 0x204 / 4;
    pub const BACK_PORCH: usize = 0x208 / 4;
    pub const VIDEO_DIMENSIONS: usize = 0x20C / 4;
    pub const FBI_INIT0: usize = 0x210 / 4;
    pub const FBI_INIT1: usize = 0x214 / 4;
    pub const FBI_INIT2: usize = 0x218 / 4;
    pub const FBI_INIT3: usize = 0x21C / 4;
    pub const H_SYNC: usize = 0x220 / 4;
    pub const V_SYNC: usize = 0x224 / 4;
    pub const CLUT_DATA: usize = 0x228 / 4;
    pub const DAC_DATA: usize = 0x22C / 4;
    pub const MAX_RGB_DELTA: usize = 0x230 / 4;
    pub const HV_RETRACE: usize = 0x240 / 4;
    pub const FBI_INIT5: usize = 0x244 / 4;
    pub const FBI_INIT6: usize = 0x248 / 4;
    pub const FBI_INIT7: usize = 0x24C / 4;
    pub const S_SETUP_MODE: usize = 0x260 / 4;
    pub const S_VX: usize = 0x264 / 4;
    pub const S_VY: usize = 0x268 / 4;
    pub const S_ARGB: usize = 0x26C / 4;
    pub const S_RED: usize = 0x270 / 4;
    pub const S_GREEN: usize = 0x274 / 4;
    pub const S_BLUE: usize = 0x278 / 4;
    pub const S_ALPHA: usize = 0x27C / 4;
    pub const S_VZ: usize = 0x280 / 4;
    pub const S_WB: usize = 0x284 / 4;
    pub const S_WTMU0: usize = 0x288 / 4;
    pub const S_S_W0: usize = 0x28C / 4;
    pub const S_T_W0: usize = 0x290 / 4;
    pub const S_WTMU1: usize = 0x294 / 4;
    pub const S_S_WTMU1: usize = 0x298 / 4;
    pub const S_T_WTMU1: usize = 0x29C / 4;
    pub const S_DRAW_TRI_CMD: usize = 0x2A0 / 4;
    pub const S_BEGIN_TRI_CMD: usize = 0x2A4 / 4;
    pub const BLT_DST_XY: usize = 0x2E4 / 4;
    pub const BLT_SIZE: usize = 0x2E8 / 4;
    pub const BLT_COLOR: usize = 0x2F0 / 4;
    pub const BLT_COMMAND: usize = 0x2F8 / 4;
    pub const TEXTURE_MODE: usize = 0x300 / 4;
    pub const T_LOD: usize = 0x304 / 4;
    pub const T_DETAIL: usize = 0x308 / 4;
    pub const TEX_BASE_ADDR: usize = 0x30C / 4;
    pub const TEX_BASE_ADDR_1: usize = 0x310 / 4;
    pub const TEX_BASE_ADDR_2: usize = 0x314 / 4;
    pub const TEX_BASE_ADDR_3_8: usize = 0x318 / 4;
    pub const TREX_INIT0: usize = 0x31C / 4;
    pub const TREX_INIT1: usize = 0x320 / 4;
    pub const NCC_TABLE0: usize = 0x324 / 4;
    pub const NCC_TABLE1: usize = 0x354 / 4;

    // The VSA-100's 3D registers where the Voodoo2 has its command FIFO,
    // init and video registers (Glide 3's `h3regs.h` for the h5 family).
    /// Pixel format (bits 1-0: 0 RGB565, 1 RGB555, 2 ARGB8888), the Y
    /// origin's top line (bits 15-3).
    pub const RENDER_MODE: usize = 0x1E0 / 4;
    pub const STENCIL_MODE: usize = 0x1E4 / 4;
    pub const STENCIL_OP: usize = 0x1E8 / 4;
    /// The colour and auxiliary buffers drawn into: a byte address in the
    /// card's memory (bits 25-0), and a stride (bits 13-0 linear bytes; bit
    /// 15 tiled, bits 6-0 then tiles of 128 bytes by 32 lines a row).
    pub const COL_BUFFER_ADDR: usize = 0x1EC / 4;
    pub const COL_BUFFER_STRIDE: usize = 0x1F0 / 4;
    pub const AUX_BUFFER_ADDR: usize = 0x1F4 / 4;
    pub const AUX_BUFFER_STRIDE: usize = 0x1F8 / 4;
    pub const COMBINE_MODE: usize = 0x208 / 4;
    /// A VSA-100's `sliCtrl`: which lines of the picture this chip draws
    /// (see [`super::Sli`]).
    pub const SLI_CTRL: usize = 0x20C / 4;
    pub const CHIP_MASK: usize = 0x214 / 4;
    pub const LEFT_DESKTOP_BUF: usize = 0x218 / 4;
    pub const SWAP_BUFFER_PEND: usize = 0x24C / 4;
    /// The buffer a swap shows.
    pub const LEFT_OVERLAY_BUF: usize = 0x250 / 4;
    /// The VSA-100's registers that are only kept (`0x1E0-0x25C`).
    pub const VSA_KEPT: std::ops::RangeInclusive<usize> = 0x1E0 / 4..=0x25C / 4;
}

/// The setup parameters (index within the 32 from `vertexAx`): vertices
/// A, B, C (x, y), then start, d/dx and d/dy of R, G, B, Z, A, S, T, W.
mod p {
    pub const AX: usize = 0;
    pub const R: usize = 6;
    pub const Z: usize = 9;
    pub const A: usize = 10;
    pub const W: usize = 13;
    /// From a start index to its d/dx and d/dy.
    pub const DX: usize = 8;
    pub const DY: usize = 16;
}

/// What a fixed-point setup register's units are worth (its scale).
fn fixed_scale(i: usize) -> f64 {
    match i {
        0..=5 => 16.0,
        _ => match (i - 6) % 8 {
            0..=4 => 4096.0,
            5 | 6 => (1u64 << 18) as f64,
            _ => (1u64 << 30) as f64,
        },
    }
}

/// A TMU's state.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Tmu {
    /// Its registers `0x300-0x3FC` (index from `textureMode`).
    regs: Vec<u32>,
    /// S, T, W setup values as the TMU has them (start, d/dx, d/dy).
    st: [f64; 9],
    mem: Vec<u8>,
    palette: Vec<u32>,
    /// A VSA-100 TMU's own chromaKey, chromaRange and combineMode (its
    /// constant colours and extended combine; written with its chip bit).
    #[serde(default)]
    vsa: [u32; 3],
}

/// A TMU's registers as one triangle uses them, decoded once: they cannot
/// change while it is drawn.
#[derive(Clone, Copy)]
struct TexUnit {
    /// `textureMode`, and its format (bits 11-8).
    mode: u32,
    format: u32,
    /// Bytes a texel: 1, 2, or 4 (a VSA-100's ARGB8888).
    bpp: usize,
    /// The highest level: 8 (256 a side), or 11 on a VSA-100 with `tLOD`
    /// bit 30 (2048).
    top: u32,
    /// Compressed texels (a VSA-100's `textureMode` bit 31; not drawn).
    compressed: bool,
    /// A VSA-100 TMU's extended combine (`combineMode` with bit 31; 0
    /// without) and its chroma key and range (constant colours).
    ext: u32,
    ck: u32,
    cr: u32,
    /// The level of detail's limits and bias, in levels.
    lodmin: f64,
    lodmax: f64,
    bias: f64,
    /// Per level: where it starts in texture memory (bytes), its width and
    /// height.
    levels: [(usize, u32, u32); 12],
    /// TMU0 sending its configuration instead of texels (`trexInit1` bit
    /// 18; see [`Voodoo2::texture`]).
    config: bool,
    /// The level is `lodmin` whatever the texture's rate (the limits leave
    /// no room), and magnified or minified it is filtered alike: the rate
    /// need not be worked out.
    lod_fixed: bool,
}

impl TexUnit {
    /// TMU `n`'s registers decoded; `vsa` for a VSA-100's ([`tex_base`]).
    fn new(n: usize, regs: &[u32], vsa: bool) -> TexUnit {
        let mode = regs[0];
        let lod_reg = regs[reg::T_LOD - reg::TEXTURE_MODE];
        let format = mode >> 8 & 0xF;
        let bpp = match format {
            15 if vsa => 4,
            8.. => 2,
            _ => 1,
        };
        let big = vsa && lod_reg & 1 << 30 != 0;
        let top = if big { 11 } else { 8 };
        // A VSA-100 can give each of the first levels its own address
        // (tLOD bit 24): texBaseAddr level 0, texBaseAddr1 and 2 the next,
        // texBaseAddr38 the rest, following one another.
        let multi = vsa && lod_reg & 1 << 24 != 0;
        let base_of = |k: usize| tex_base(regs[reg::TEX_BASE_ADDR - reg::TEXTURE_MODE + k], vsa);
        let mut levels = [(0, 0, 0); 12];
        let mut addr = base_of(0);
        for (l, level) in levels.iter_mut().enumerate() {
            if multi && (1..=3).contains(&l) {
                addr = base_of(l);
            }
            let (w, h) = level_size(lod_reg, l as u32, big);
            *level = (addr, w, h);
            addr += (w * h) as usize * bpp;
        }
        let (lodmin, lodmax) = (
            f64::from(lod_reg & 0x3F) / 4.0,
            f64::from(lod_reg >> 6 & 0x3F) / 4.0,
        );
        TexUnit {
            mode,
            format,
            bpp,
            top,
            compressed: vsa && mode & 1 << 31 != 0,
            ext: 0,
            ck: 0,
            cr: 0,
            lodmin,
            lodmax,
            lod_fixed: lodmax <= lodmin && (mode & 2 != 0) == (mode & 4 != 0),
            bias: f64::from(((lod_reg >> 12 & 0x3F) as i32) << 26 >> 26) / 4.0,
            levels,
            config: n == 0 && regs[reg::TREX_INIT1 - reg::TEXTURE_MODE] & 1 << 18 != 0,
        }
    }

    /// Whether TMU0's combine unit reads what comes from TMU1 ("other"):
    /// its colour or alpha not zeroed, or a blend factor of other's
    /// alpha. When it does not, TMU1's texel is never looked at.
    fn uses_other(&self) -> bool {
        // (The extended combine can select it anywhere: taken as read.)
        if self.ext != 0 {
            return true;
        }
        let part = |base: u32| self.mode >> base & 1 == 0 || self.mode >> (base + 2) & 7 == 2;
        !self.config && (part(12) || part(21))
    }
}

/// A VSA-100's `texBaseAddr` as a byte address (bits 24-4, and bit 1
/// standing for address bit 25), or a Voodoo2's (8-byte units).
/// A VSA-100's `sliCtrl` with scan-line interleaving on (bit 26): the
/// chip draws the lines `y` of the picture with `y & render == compare`
/// (bits 7-0 and 15-8), bands of `scan + 1` lines (bits 23-16) taken in
/// turn by 2^`log2` chips (bits 25-24), and keeps only those, one after
/// the other, in its buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sli {
    render: i64,
    compare: i64,
    /// A band's lines and the chips, as powers of two.
    band: u32,
    log2: u32,
}

impl Sli {
    pub(crate) fn of(v: u32) -> Option<Sli> {
        (v & 1 << 26 != 0).then(|| Sli {
            render: i64::from(v & 0xFF),
            compare: i64::from(v >> 8 & 0xFF),
            band: (v >> 16 & 0xFF).trailing_ones(),
            log2: v >> 24 & 3,
        })
    }

    /// Whether line `y` of the picture is this chip's.
    pub(crate) fn owns(&self, y: i64) -> bool {
        y & self.render == self.compare
    }

    /// How many of the chip's lines come before line `y` of the picture:
    /// the row of its buffers line `y` is on, when it is the chip's.
    pub(crate) fn above(&self, y: i64) -> i64 {
        let y = y.max(0);
        let period = self.band + self.log2;
        let within = (y & ((1 << period) - 1)) - self.compare;
        ((y >> period) << self.band) + within.clamp(0, 1 << self.band)
    }
}

fn tex_base(v: u32, vsa: bool) -> usize {
    if vsa {
        ((v & 0x1FF_FFF0) | (v & 2) << 24) as usize
    } else {
        // 19 bits on a Voodoo2 (4 MB); a TMU with more memory decodes up
        // to 22, and the address wraps at the memory's size where it is
        // used.
        (v & 0x3F_FFFF) as usize * 8
    }
}

/// A colour register as an Rgba with its alpha (bits 31-24).
fn argb(v: u32) -> Rgba {
    Rgba {
        a: (v >> 24) as i32,
        ..Rgba::from_argb(v)
    }
}

fn blank_tex() -> Vec<u8> {
    vec![0; TEX_BYTES]
}

fn blank_buf() -> Vec<u16> {
    vec![0; BUF * BUF]
}

impl Default for Tmu {
    fn default() -> Self {
        Tmu {
            regs: vec![0; 64],
            st: [0.0; 9],
            mem: blank_tex(),
            palette: vec![0; 256],
            vsa: [0; 3],
        }
    }
}

/// A vertex as the setup unit has it.
#[derive(Clone, Copy, Default, Debug, serde::Serialize, serde::Deserialize)]
struct Vertex {
    x: f32,
    y: f32,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
    z: f32,
    wb: f32,
    w0: f32,
    s0: f32,
    t0: f32,
    w1: f32,
    s1: f32,
    t1: f32,
}

/// A triangle's planes: vertex A, then per parameter (value at A, d/dx,
/// d/dy); parameters R, G, B, Z, A, W (FBI), and S, T, W per TMU.
#[derive(Clone, Copy, Debug)]
struct Plane {
    at: f64,
    dx: f64,
    dy: f64,
}

impl Plane {
    fn eval(&self, dx: f64, dy: f64) -> f64 {
        self.at + self.dx * dx + self.dy * dy
    }
}

struct Tri {
    v: [(f64, f64); 3],
    rgbaz: [Plane; 5],
    w: Plane,
    tmu: [[Plane; 3]; 2],
}

/// Pixel colour in the pipeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rgba {
    r: i32,
    g: i32,
    b: i32,
    a: i32,
}

impl Rgba {
    fn from_argb(v: u32) -> Rgba {
        Rgba {
            a: (v >> 24 & 0xFF) as i32,
            r: (v >> 16 & 0xFF) as i32,
            g: (v >> 8 & 0xFF) as i32,
            b: (v & 0xFF) as i32,
        }
    }

    fn clamp(self) -> Rgba {
        Rgba {
            r: self.r.clamp(0, 255),
            g: self.g.clamp(0, 255),
            b: self.b.clamp(0, 255),
            a: self.a.clamp(0, 255),
        }
    }
}

fn rgb565(c: u16) -> Rgba {
    let (r, g, b) = (
        u32::from(c >> 11),
        u32::from(c >> 5 & 63),
        u32::from(c & 31),
    );
    Rgba {
        r: (r << 3 | r >> 2) as i32,
        g: (g << 2 | g >> 4) as i32,
        b: (b << 3 | b >> 2) as i32,
        a: 255,
    }
}

fn to565(c: Rgba) -> u16 {
    ((c.r as u16 >> 3) << 11) | ((c.g as u16 >> 2) << 5) | (c.b as u16 >> 3)
}

/// The ordered dither the chip applies on the way to RGB565 (`fbzMode` bit
/// 8; bit 11 picks the 2x2 matrix over the 4x4): the matrix entry for the
/// pixel's position is added before the low bits go. Each of 256 levels of
/// a 4x4 block sums differently once read back, which Glide relies on to
/// read the TMUs' configuration through rendered pixels (`initSumTables`).
const DITHER_4X4: [i32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
const DITHER_2X2: [i32; 16] = [8, 10, 8, 10, 11, 9, 11, 9, 8, 10, 8, 10, 11, 9, 11, 9];

fn dither565(c: Rgba, x: usize, y: usize, two_by_two: bool) -> u16 {
    let m = if two_by_two { &DITHER_2X2 } else { &DITHER_4X4 };
    let d = m[(y & 3) * 4 + (x & 3)];
    let rb = |v: i32| (((v << 1) - (v >> 4) + (v >> 7) + d) >> 1) >> 3;
    let g = |v: i32| (((v << 2) - (v >> 4) + (v >> 6) + d) >> 2) >> 2;
    (rb(c.r) as u16) << 11 | (g(c.g) as u16) << 5 | rb(c.b) as u16
}

/// A triangle as it was drawn (diagnostics): its vertices, the modes it
/// was drawn with, TMU0's S, T and W at its first vertex, the pixels it
/// wrote and the RGB565 colour at its centre afterwards.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub v: [(f64, f64); 3],
    pub fbz_color_path: u32,
    pub fbz_mode: u32,
    pub alpha_mode: u32,
    pub texture_mode: [u32; 2],
    pub t_lod: [u32; 2],
    pub tex_base: [u32; 2],
    pub stw0: [f64; 3],
    pub pixels: u64,
    pub centre: u16,
    /// clipLeftRight, clipLowYHighY and zaColor then; the pixels the
    /// depth, alpha and chroma-key tests threw away.
    pub clip: [u32; 3],
    pub fails: [u32; 3],
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Voodoo2 {
    cfg: PciFunction,
    /// The FBI's registers (`0x000-0x3FC`).
    regs: Vec<u32>,
    /// The setup parameters as the FBI has them (see [`p`]).
    setup: Vec<f64>,
    tmus: [Tmu; 2],
    /// Colour buffers (front, back, third) and the auxiliary buffer.
    color: Vec<Vec<u16>>,
    aux: Vec<u16>,
    /// Which colour buffer is shown.
    pub front: usize,
    /// DAC registers and the last DAC read.
    dac: [u8; 8],
    dac_read: u32,
    /// The setup unit's vertices and how many it has for the strip or fan.
    verts: [Vertex; 3],
    nverts: usize,
    /// The current strip's triangle is an odd one (its winding reversed).
    #[serde(default)]
    strip_odd: bool,
    current: Vertex,
    /// The command FIFO's memory (words, a ring over `cmdFifoBaseAddr`'s
    /// pages), where execution has got to and the word after the host's
    /// latest write (both indices into it), and the words written but not
    /// yet executed.
    fifo: Vec<u32>,
    #[serde(default)]
    fifo_rd: u32,
    #[serde(alias = "fifo_top")]
    fifo_wr: u32,
    #[serde(default)]
    fifo_pending: u32,
    /// The words of the packet being run (`run_fifo`'s buffer, kept so
    /// that a packet does not allocate).
    #[serde(skip)]
    packet_words: Vec<u32>,
    frame_pos: u32,
    /// Frames shown, buffer swaps, triangles, pixels written, fast fills
    /// (diagnostics).
    pub frames: u64,
    pub swaps: u64,
    pub triangles: u64,
    pub pixels: u64,
    pub fills: u64,
    /// 2D engine fills run (diagnostics).
    #[serde(default)]
    pub blits: u64,
    /// Triangles drawn with texturing on (`fbzColorPath` bit 27;
    /// diagnostics).
    #[serde(default)]
    pub textured: u64,
    /// Words written to each TMU's texture memory (diagnostics).
    #[serde(default)]
    pub tex_words: [u64; 2],
    /// Swaps written to the register but not yet run from the FIFO.
    #[serde(default)]
    swaps_pending: u32,
    /// Register reads and writes (diagnostics).
    pub reads: u64,
    pub writes: u64,
    /// The last 256 register accesses (diagnostics): the byte offset in the
    /// window, with bit 31 set for a read, and the value.
    pub log: std::collections::VecDeque<(u32, u32)>,
    /// The last 64 triangles drawn (diagnostics).
    #[serde(skip)]
    pub drawn: std::collections::VecDeque<Drawn>,
    /// The last 64 fills and swaps, with the buffers they touched
    /// (diagnostics).
    #[serde(skip)]
    pub events: std::collections::VecDeque<String>,
    /// A GPU rasteriser drawing in place of the model's own (see
    /// [`raster`]); `None` draws on the CPU. Behind a mutex so that the
    /// readers that take `&self` (`frame`, `pixel`, the linear frame
    /// buffer) can fetch its buffers.
    #[serde(skip)]
    raster: Option<std::sync::Mutex<Box<dyn Voodoo2Rasterizer>>>,
    /// Why the rasteriser asked for (`VOODOO2_RASTER`, or
    /// [`Voodoo2::choose_raster`]) is not the one drawing: the card draws
    /// on the CPU instead.
    #[serde(skip)]
    pub raster_note: Option<String>,
    /// With a GPU rasteriser: `color` and `aux` hold what the GPU has
    /// (`mirror_valid`), and which of them the host has changed since
    /// (sent before the GPU draws again); texture bytes (a range a TMU)
    /// and palettes not yet sent.
    #[serde(skip)]
    mirror_valid: bool,
    #[serde(skip)]
    mirror_dirty: [bool; 4],
    #[serde(skip)]
    tex_dirty: [Option<(usize, usize)>; 2],
    #[serde(skip)]
    palette_dirty: [bool; 2],
    /// Drawing as a VSA-100's 3D engine ([`Voodoo2::vsa100_engine`]): the
    /// buffers and textures in `vram`, the card's memory, at the addresses
    /// its registers give.
    #[serde(default)]
    vsa: bool,
    /// The VSA-100's memory, lent by the card for each operation.
    #[serde(skip)]
    pub(crate) vram: Vec<u8>,
    /// A VSA-100's GPU rasteriser and its copy of the card's memory
    /// (`None` draws on the CPU). See [`raster::VsaMirror`].
    #[serde(skip)]
    pub(crate) vsa_gpu: Option<Box<VsaMirror>>,
    /// The rasteriser a VSA-100 engine is to have once it has the card's
    /// memory (`VOODOO2_RASTER` at its making).
    #[serde(skip)]
    vsa_wanted: Option<RasterBackend>,
}

fn blank_bufs() -> Vec<Vec<u16>> {
    vec![blank_buf(), blank_buf(), blank_buf()]
}

impl Default for Voodoo2 {
    /// A card that draws on the CPU, or with the GPU rasteriser named by
    /// `VOODOO2_RASTER` (`cpu`, `render`, `compute`) when there is one
    /// (else on the CPU, with the reason in `raster_note`).
    fn default() -> Self {
        let mut card = Voodoo2::on_cpu();
        match RasterBackend::from_env() {
            Some((Some(b), _)) => card.choose_raster(b),
            Some((None, text)) => {
                card.raster_note = Some(format!(
                    "VOODOO2_RASTER={text:?} names no rasteriser (cpu, compute, render)"
                ));
            }
            None => {}
        }
        card
    }
}

impl Voodoo2 {
    fn on_cpu() -> Self {
        Voodoo2 {
            cfg: Voodoo2::config_space(),
            regs: vec![0; 256],
            setup: vec![0.0; 32],
            tmus: [Tmu::default(), Tmu::default()],
            color: blank_bufs(),
            aux: blank_buf(),
            front: 0,
            dac: [0; 8],
            dac_read: 0,
            verts: [Vertex::default(); 3],
            nverts: 0,
            strip_odd: false,
            current: Vertex::default(),
            fifo: Vec::new(),
            fifo_rd: 0,
            fifo_wr: 0,
            fifo_pending: 0,
            packet_words: Vec::new(),
            frame_pos: 0,
            frames: 0,
            swaps: 0,
            triangles: 0,
            pixels: 0,
            fills: 0,
            blits: 0,
            textured: 0,
            tex_words: [0; 2],
            swaps_pending: 0,
            reads: 0,
            writes: 0,
            log: std::collections::VecDeque::new(),
            drawn: std::collections::VecDeque::new(),
            events: std::collections::VecDeque::new(),
            raster: None,
            raster_note: None,
            mirror_valid: true,
            mirror_dirty: [false; 4],
            tex_dirty: [None; 2],
            palette_dirty: [false; 2],
            vsa: false,
            vram: Vec::new(),
            vsa_gpu: None,
            vsa_wanted: None,
        }
    }

    /// Register `i` (a word index, [`reg`]) as last written.
    pub fn reg_value(&self, i: usize) -> u32 {
        self.regs[i]
    }

    /// The 3D engine of a VSA-100 (Voodoo4/5): the same registers, setup
    /// unit and pixel pipeline, drawing into the card's memory (lent in
    /// `vram` for each operation) at `colBufferAddr`/`auxBufferAddr` in
    /// RGB565, RGB555 or ARGB8888 (`renderMode`), with textures there too
    /// (`texBaseAddr` a byte address; up to 2048 a side with `tLOD` bit 30;
    /// ARGB8888 texels). It draws on the CPU, or on the host GPU (the
    /// rasteriser `VOODOO2_RASTER` names, taken once the card lends its
    /// memory, or [`Voodoo2::choose_raster`]); it has no buffers or texture
    /// memory of its own, no video side and no FIFO (the card's).
    /// Whether this is a VSA-100's 3D engine and not a Voodoo2 card.
    pub fn is_vsa100(&self) -> bool {
        self.vsa
    }

    pub(crate) fn vsa100_engine() -> Voodoo2 {
        let mut c = Voodoo2::on_cpu();
        c.vsa = true;
        match RasterBackend::from_env() {
            Some((Some(b), _)) if b != RasterBackend::Cpu => c.vsa_wanted = Some(b),
            Some((None, text)) => {
                c.raster_note = Some(format!(
                    "VOODOO2_RASTER={text:?} names no rasteriser (cpu, compute, render)"
                ));
            }
            _ => {}
        }
        c.color = vec![Vec::new(); 3];
        c.aux = Vec::new();
        for t in &mut c.tmus {
            t.mem = Vec::new();
        }
        c
    }

    // ---- the rasteriser behind the front end ---------------------------

    /// A VSA-100 on the render backend: rectangles of the buffers copied
    /// into its targets, and back into the card's memory, and the runs
    /// of triangles drawn, so far.
    pub fn raster_copies(&self) -> (u64, u64, u64) {
        self.vsa_gpu.as_ref().map_or((0, 0, 0), |m| m.copies())
    }

    /// What the rasteriser is and runs on.
    pub fn raster_description(&self) -> String {
        if let Some(m) = &self.vsa_gpu {
            return m.describe();
        }
        self.gpu()
            .map_or_else(|| "cpu".to_string(), |g| g.describe())
    }

    /// Which rasteriser draws.
    pub fn raster_backend(&self) -> RasterBackend {
        if self.vsa {
            return self
                .vsa_gpu
                .as_ref()
                .map_or(RasterBackend::Cpu, |m| m.backend());
        }
        self.raster.as_ref().map_or(RasterBackend::Cpu, |r| {
            r.lock().unwrap_or_else(|e| e.into_inner()).backend()
        })
    }

    /// Draw with `backend` from now on; the buffers, texture memory and
    /// palettes carry over. A GPU backend that cannot be had (no `gpu`
    /// feature, no adapter) leaves the card as it was.
    pub fn set_raster_backend(&mut self, backend: RasterBackend) -> Result<(), String> {
        if self.vsa {
            return self.set_vsa_raster(backend);
        }
        self.pull_mirror();
        if backend == RasterBackend::Cpu {
            self.raster = None;
            return Ok(());
        }
        let r = raster::create(backend, self.tex_bytes())?;
        self.raster = Some(std::sync::Mutex::new(r));
        self.tex_dirty = [Some((0, self.tex_bytes())); 2];
        self.palette_dirty = [true; 2];
        self.mirror_valid = true;
        self.mirror_dirty = [true; 4];
        Ok(())
    }

    /// Texture memory a TMU, in bytes.
    /// Say whether the board is one of a scan-line interleaved pair
    /// ([`PAIR_STRAP`]): `fbiInit5` then reads with bit 14 set, which is
    /// how 3dfx's Glide takes two Voodoo2 boards for a pair.
    pub fn set_paired(&mut self, on: bool) {
        self.cfg.set_read_only(PAIR_STRAP, u32::MAX, u32::from(on));
    }

    /// Whether the board is one of a pair ([`Voodoo2::set_paired`]).
    pub fn paired(&self) -> bool {
        self.cfg.cfg[usize::from(PAIR_STRAP)] & 1 != 0
    }

    pub fn tex_bytes(&self) -> usize {
        self.tmus[0].mem.len()
    }

    /// Give each TMU `mb` megabytes of texture memory: 4 (a Voodoo2 card's,
    /// the least), 8, 16 or 32; another figure is the next of these. What
    /// the memory holds is kept as far as it fits. `texBaseAddr` reaches
    /// all of it (22 bits of 8 bytes at 32 MB); software that sizes the
    /// memory as 3dfx's does (textures at 0, 1 and 2 MB) finds 4 MB and
    /// uses that. Not for a VSA-100, whose textures are in the card's
    /// memory.
    pub fn set_texture_memory(&mut self, mb: u32) {
        let bytes = ((mb as usize).next_power_of_two() << 20).clamp(TEX_BYTES, TEX_BYTES_MAX);
        if self.vsa || bytes == self.tex_bytes() {
            return;
        }
        // A GPU rasteriser's copy is made for one size: bring everything
        // back, and start it again on the new memory.
        let backend = self.raster_backend();
        if backend != RasterBackend::Cpu {
            let _ = self.set_raster_backend(RasterBackend::Cpu);
        }
        for t in &mut self.tmus {
            t.mem.resize(bytes, 0);
        }
        if backend != RasterBackend::Cpu {
            self.choose_raster(backend);
        }
    }

    /// [`Voodoo2::set_raster_backend`], keeping why it failed in
    /// `raster_note` (the card then draws on the CPU).
    pub fn choose_raster(&mut self, backend: RasterBackend) {
        // (A choice made now stands over one waiting for the memory.)
        self.vsa_wanted = None;
        if backend == self.raster_backend() {
            self.raster_note = None;
            return;
        }
        self.raster_note = None;
        if let Err(e) = self.set_raster_backend(backend) {
            // Whatever drew before (a GPU that is still there) gives way
            // to the reference, so that the note and the drawing agree.
            let _ = self.set_raster_backend(RasterBackend::Cpu);
            self.raster_note = Some(e);
        }
    }

    /// A VSA-100's [`Voodoo2::set_raster_backend`]: the card's memory (lent
    /// in `vram`) comes back from the GPU being left, and goes up whole to
    /// the one taken.
    fn set_vsa_raster(&mut self, backend: RasterBackend) -> Result<(), String> {
        self.vsa_wanted = None;
        if let Some(mut m) = self.vsa_gpu.take() {
            m.pull_all(&mut self.vram);
        }
        if backend == RasterBackend::Cpu {
            return Ok(());
        }
        let r = raster::create_vsa(backend, self.vram.len())?;
        let mut m = Box::new(VsaMirror::new(r, &self.vram));
        for (n, tmu) in self.tmus.iter().enumerate().take(2) {
            m.palette(n, &tmu.palette);
        }
        self.palette_dirty = [false; 2];
        self.vsa_gpu = Some(m);
        Ok(())
    }

    /// A VSA-100 engine given the card's memory: the rasteriser asked for
    /// at its making, now that there is memory to copy.
    fn vsa_take_wanted(&mut self) {
        if let Some(b) = self.vsa_wanted.take() {
            if !self.vram.is_empty() {
                self.choose_raster(b);
            } else {
                self.vsa_wanted = Some(b);
            }
        }
    }

    /// With a VSA-100 GPU rasteriser: bytes `lo..hi` of the card's memory
    /// (`mem`, the card's own copy) brought up to what the GPU drew.
    pub(crate) fn vsa_pull(&mut self, mem: &mut [u8], lo: usize, hi: usize) {
        if let Some(m) = self.vsa_gpu.as_mut() {
            m.pull(mem, lo, hi);
        }
    }

    /// With a VSA-100 GPU rasteriser: the card wrote bytes `lo..hi` of its
    /// memory.
    pub(crate) fn vsa_wrote(&mut self, lo: usize, hi: usize) {
        if let Some(m) = self.vsa_gpu.as_mut() {
            m.host_wrote(lo, hi);
        }
    }

    /// Whether a VSA-100 draws on a GPU rasteriser.
    pub(crate) fn vsa_on_gpu(&self) -> bool {
        self.vsa_gpu.is_some()
    }

    fn gpu(&self) -> Option<std::sync::MutexGuard<'_, Box<dyn Voodoo2Rasterizer>>> {
        self.raster
            .as_ref()
            .map(|r| r.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Before a state is saved: with a GPU rasteriser, the buffers
    /// brought up to what it drew (a state holds the card's own copy).
    pub fn sync_raster(&mut self) {
        self.pull_mirror();
    }

    /// With a GPU rasteriser, bring `color` and `aux` up to what it has.
    fn pull_mirror(&mut self) {
        if self.mirror_valid {
            return;
        }
        if let Some(r) = self.raster.as_ref() {
            let mut g = r.lock().unwrap_or_else(|e| e.into_inner());
            for t in Target::ALL {
                let src = g.read(t);
                match t {
                    Target::Color(b) => self.color[b].copy_from_slice(src),
                    Target::Aux => self.aux.copy_from_slice(src),
                }
            }
        }
        self.mirror_valid = true;
    }

    /// Before the GPU draws: what the host changed, the texture bytes and
    /// palettes written since; after it, `color` and `aux` are behind.
    fn sync_gpu(&mut self) {
        let Some(r) = self.raster.as_ref() else {
            return;
        };
        let mut g = r.lock().unwrap_or_else(|e| e.into_inner());
        for t in Target::ALL {
            if std::mem::take(&mut self.mirror_dirty[t.index()]) {
                g.replace(
                    t,
                    match t {
                        Target::Color(b) => &self.color[b],
                        Target::Aux => &self.aux,
                    },
                );
            }
        }
        for n in 0..2 {
            if let Some((lo, hi)) = self.tex_dirty[n].take() {
                let (lo, hi) = (
                    lo & !3,
                    (hi.next_multiple_of(4)).min(self.tmus[n].mem.len()),
                );
                g.texture(n, lo, &self.tmus[n].mem[lo..hi]);
            }
            if std::mem::take(&mut self.palette_dirty[n]) {
                g.palette(n, &self.tmus[n].palette);
            }
        }
        self.mirror_valid = false;
    }

    /// A buffer as it is now (from the GPU when it is ahead).
    fn with_buffer<R>(&self, target: Target, f: impl FnOnce(&[u16]) -> R) -> R {
        if !self.mirror_valid {
            if let Some(mut g) = self.gpu() {
                return f(g.read(target));
            }
        }
        f(match target {
            Target::Color(b) => &self.color[b.min(2)],
            Target::Aux => &self.aux,
        })
    }

    /// The registers a GPU rasteriser draws a triangle with.
    fn raster_state(&self) -> State {
        use raster::*;
        let mut s = [0u32; STATE_WORDS];
        s[S_FCP] = self.r(reg::FBZ_COLOR_PATH);
        s[S_FBZ] = self.r(reg::FBZ_MODE);
        s[S_ALPHA] = self.r(reg::ALPHA_MODE);
        s[S_FOG] = self.r(reg::FOG_MODE);
        s[S_FOG_COLOR] = self.r(reg::FOG_COLOR);
        s[S_COLOR0] = self.r(reg::COLOR0);
        s[S_COLOR1] = self.r(reg::COLOR1);
        s[S_CHROMA] = self.r(reg::CHROMA_KEY);
        s[S_ZA] = self.r(reg::ZA_COLOR);
        s[S_BUFFER] = self.draw_buffer() as u32;
        s[S_FLIP_H] = self.r(reg::FBI_INIT3) >> 22 & 0x3FF;
        s[S_FOG_TABLE..S_FOG_TABLE + 32]
            .copy_from_slice(&self.regs[reg::FOG_TABLE..reg::FOG_TABLE + 32]);
        s[S_TMU0..S_TMU0 + 64].copy_from_slice(&self.tmus[0].regs[..64]);
        s[S_TMU1..S_TMU1 + 64].copy_from_slice(&self.tmus[1].regs[..64]);
        if self.vsa {
            s[S_FLIP_H] = self.r(reg::RENDER_MODE) >> 3 & 0x1FFF;
            s[S_COMBINE] = self.r(reg::COMBINE_MODE);
            s[S_RENDER] = self.r(reg::RENDER_MODE);
            s[S_COL_ADDR] = self.r(reg::COL_BUFFER_ADDR);
            s[S_COL_STRIDE] = self.r(reg::COL_BUFFER_STRIDE);
            s[S_AUX_ADDR] = self.r(reg::AUX_BUFFER_ADDR);
            s[S_AUX_STRIDE] = self.r(reg::AUX_BUFFER_STRIDE);
            s[S_SLI] = self.r(reg::SLI_CTRL);
            for (n, t) in self.tmus.iter().enumerate() {
                s[S_TMU_VSA + 3 * n..S_TMU_VSA + 3 * n + 3].copy_from_slice(&t.vsa);
            }
        }
        s
    }

    /// A VSA-100's buffer bytes that rows `y0..y1`, pixels `x0..x1` of it
    /// span (whole tile rows when tiled), as ranges in the card's memory
    /// (two when they run past its end and wrap).
    fn vsa_span(
        &self,
        addr: usize,
        stride: usize,
        rect: [u32; 4],
        bytes: usize,
    ) -> Vec<(usize, usize)> {
        let [x0, x1, y0, y1] = rect.map(|v| v as usize);
        if x0 >= x1 || y0 >= y1 {
            return Vec::new();
        }
        let base = (self.r(addr) & 0x3FF_FFFF) as usize;
        let s = self.r(stride);
        let (lo, hi) = if s & 0x8000 != 0 {
            let row = (s & 0x7F) as usize * 4096;
            (base + (y0 >> 5) * row, base + ((y1 - 1) >> 5) * row + row)
        } else {
            let line = (s & 0x3FFF) as usize;
            (
                base + y0 * line + x0 * bytes,
                base + (y1 - 1) * line + x1 * bytes,
            )
        };
        let len = self.vram.len().max(1);
        let (lo, hi) = (lo % len, lo % len + (hi - lo));
        if hi > len {
            vec![(lo, len), (0, (hi - len).min(len))]
        } else {
            vec![(lo, hi)]
        }
    }

    /// The bytes a VSA-100 drawing into `rect` with `fbzMode` may change.
    fn vsa_writes(&self, rect: [u32; 4], fbz: u32) -> Vec<(usize, usize)> {
        let bytes = if self.deep() { 4 } else { 2 };
        let mut w = Vec::new();
        if fbz & 0x200 != 0 {
            w.extend(self.vsa_span(reg::COL_BUFFER_ADDR, reg::COL_BUFFER_STRIDE, rect, bytes));
        }
        if fbz & 0x400 != 0 {
            w.extend(self.vsa_span(reg::AUX_BUFFER_ADDR, reg::AUX_BUFFER_STRIDE, rect, bytes));
        }
        w
    }

    /// Palettes changed since a VSA-100's GPU rasteriser last had them.
    fn vsa_palettes(&mut self) {
        if let Some(m) = self.vsa_gpu.as_mut() {
            for n in 0..2 {
                if std::mem::take(&mut self.palette_dirty[n]) {
                    m.palette(n, &self.tmus[n].palette);
                }
            }
        }
    }

    /// A VSA-100 triangle on its GPU rasteriser: the box of pixels it may
    /// cover (clipped, in the card's 2048 a side), where they land after
    /// the Y flip, and the bytes of the buffers that may change.
    fn draw_vsa_gpu(&mut self, t: &Tri) {
        let (a, b, c) = (t.v[0], t.v[1], t.v[2]);
        let area = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
        if area == 0.0 || !area.is_finite() {
            return;
        }
        let ext = self.extent();
        let fbz = self.r(reg::FBZ_MODE);
        let (mut x0, mut x1, mut y0, mut y1) = (0i64, ext, 0i64, ext);
        if fbz & 1 != 0 {
            (x0, x1, y0, y1) = self.clip();
        }
        let bounds = [
            (a.0.min(b.0).min(c.0).floor() as i64).max(x0).max(0),
            (a.0.max(b.0).max(c.0).ceil() as i64).min(x1).min(ext),
            (a.1.min(b.1).min(c.1).floor() as i64).max(y0),
            (a.1.max(b.1).max(c.1).ceil() as i64).min(y1),
        ];
        if bounds[0] >= bounds[1] || bounds[2] >= bounds[3] {
            return;
        }
        // The rows written: source row y lands on flip - y (of the
        // chip's own lines with scan-line interleaving).
        let (r0, r1) = self.rows(bounds[2].max(0), bounds[3].max(0), fbz & 1 << 17 != 0);
        let (r0, r1) = (r0.clamp(0, ext), r1.clamp(0, ext));
        if r0 >= r1 {
            return;
        }
        let rect = [bounds[0] as u32, bounds[1] as u32, r0 as u32, r1 as u32];
        let p = |pl: &Plane| [pl.at as f32, pl.dx as f32, pl.dy as f32];
        let setup = TriangleSetup {
            v: t.v.map(|(x, y)| [x as f32, y as f32]),
            planes: [
                p(&t.rgbaz[0]),
                p(&t.rgbaz[1]),
                p(&t.rgbaz[2]),
                p(&t.rgbaz[3]),
                p(&t.rgbaz[4]),
                p(&t.w),
                p(&t.tmu[0][0]),
                p(&t.tmu[0][1]),
                p(&t.tmu[0][2]),
                p(&t.tmu[1][0]),
                p(&t.tmu[1][1]),
                p(&t.tmu[1][2]),
            ],
            sign: area.signum() as f32,
            bounds: [
                bounds[0] as i32,
                bounds[1] as i32,
                bounds[2].clamp(-1, ext + 1) as i32,
                bounds[3].clamp(-1, ext + 1) as i32,
            ],
        };
        let state = self.raster_state();
        let writes = self.vsa_writes(rect, fbz);
        self.vsa_palettes();
        if let Some(m) = self.vsa_gpu.as_mut() {
            m.triangle(&self.vram, &setup, &state, rect, &writes);
        }
    }

    /// A triangle to the GPU rasteriser: its planes, the pixels it may
    /// cover (the bounding box, clipped) and the state.
    fn draw_gpu(&mut self, t: &Tri) {
        let (a, b, c) = (t.v[0], t.v[1], t.v[2]);
        let area = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
        if area == 0.0 || !area.is_finite() {
            return;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (0i64, BUF as i64, 0i64, BUF as i64);
        if self.r(reg::FBZ_MODE) & 1 != 0 {
            (x0, x1, y0, y1) = self.clip();
        }
        let bounds = [
            (a.0.min(b.0).min(c.0).floor() as i64).max(x0),
            (a.0.max(b.0).max(c.0).ceil() as i64).min(x1),
            (a.1.min(b.1).min(c.1).floor() as i64).max(y0),
            (a.1.max(b.1).max(c.1).ceil() as i64).min(y1),
        ];
        if bounds[0] >= bounds[1] || bounds[2] >= bounds[3] {
            return;
        }
        let p = |pl: &Plane| [pl.at as f32, pl.dx as f32, pl.dy as f32];
        let setup = TriangleSetup {
            v: t.v.map(|(x, y)| [x as f32, y as f32]),
            planes: [
                p(&t.rgbaz[0]),
                p(&t.rgbaz[1]),
                p(&t.rgbaz[2]),
                p(&t.rgbaz[3]),
                p(&t.rgbaz[4]),
                p(&t.w),
                p(&t.tmu[0][0]),
                p(&t.tmu[0][1]),
                p(&t.tmu[0][2]),
                p(&t.tmu[1][0]),
                p(&t.tmu[1][1]),
                p(&t.tmu[1][2]),
            ],
            sign: area.signum() as f32,
            bounds: bounds.map(|v| v.clamp(-1, BUF as i64 + 1) as i32),
        };
        let state = self.raster_state();
        self.sync_gpu();
        if let Some(mut g) = self.gpu() {
            g.triangle(&setup, &state);
        }
    }

    /// A fill of a rectangle (`x0, x1, y0, y1`) on the GPU rasteriser.
    fn fill_gpu(&mut self, target: Target, rect: [u32; 4], value: u16) {
        self.sync_gpu();
        if let Some(mut g) = self.gpu() {
            g.fill(target, rect, value);
        }
    }
}

impl Voodoo2 {
    fn config_space() -> PciFunction {
        let mut f = PciFunction::new(VENDOR, DEVICE, CLASS, 2);
        f.set_bar(0, WINDOW, 0x08);
        f.set_interrupt_pin(1);
        // initEnable's read-only top: the "chuck" (FBI) revision in bits
        // 15-12 and the manufacturing ID in 19-16. Glide keeps a board only
        // with a chuck revision of 4 or more (a Voodoo2; the PCI revision
        // ID still says 2), and drops it otherwise after mapping it.
        f.set_read_only(INIT_ENABLE, 0x000F_F000, CHUCK_REVISION << 12);
        // siProcess: Glide times the chip's NAND and NOR ring oscillators
        // against a PCI clock counter (bits 27-16) it starts with bit 28,
        // polling until the counter reaches zero, then reads the
        // oscillator's count (bits 15-0). A count of 5000 or more is a
        // normal-speed part to Glide's clock-delay choice.
        f.set_instant_measurement(Measurement {
            reg: SI_PROCESS,
            run: 1 << 28,
            counter: 0xFFF << 16,
            result: 0xFFFF,
            value: SI_PROCESS_COUNT,
        });
        f
    }

    /// Register `i` (its offset in the register window over 4) as the
    /// card holds it, without a read's side effects.
    pub fn reg(&self, i: usize) -> u32 {
        self.regs[i & 0xFF]
    }

    fn r(&self, i: usize) -> u32 {
        self.regs[i]
    }

    fn note(&mut self, off: u32, v: u32) {
        if self.log.len() >= 256 {
            self.log.pop_front();
        }
        self.log.push_back((off, v));
    }

    /// The colour buffers there are (three with triple buffering,
    /// `fbiInit2` bit 4).
    fn buffers(&self) -> usize {
        if self.r(reg::FBI_INIT2) & 0x10 != 0 {
            3
        } else {
            2
        }
    }

    fn back(&self) -> usize {
        (self.front + 1) % self.buffers()
    }

    /// The displayed size (`videoDimensions`: width in bits 9-0, height
    /// in bits 25-16; an odd width is one short).
    pub fn size(&self) -> (u32, u32) {
        let d = self.r(reg::VIDEO_DIMENSIONS);
        let mut w = d & 0x3FF;
        if w & 1 == 1 {
            w += 1;
        }
        let mut h = d >> 16 & 0x3FF;
        if self.interleaved() {
            h = h.saturating_sub(2);
        }
        (w.min(BUF as u32), h.min(BUF as u32))
    }

    /// Whether the board draws every other line of a picture it shares
    /// with a second board (`fbiInit1` bit 23, scan-line interleave).
    /// The pair's picture is twice as many lines as one board's memory
    /// holds, so a memory page is 64 picture lines high, and the frame
    /// has two more lines than are shown (`videoDimensions` says so): with
    /// the Y origin at the bottom, Glide sets `fbiInit3`'s origin to the
    /// height, not one less, so that a line keeps its parity when
    /// flipped, and line 0 is then the hidden one.
    fn interleaved(&self) -> bool {
        !self.vsa && self.r(reg::FBI_INIT1) & 1 << 23 != 0
    }

    /// The first line of the frame that is shown: 1 for a pair drawing
    /// with the Y origin at the bottom (see `interleaved`).
    fn first_line(&self) -> usize {
        usize::from(self.interleaved() && self.r(reg::FBZ_MODE) & 1 << 17 != 0)
    }

    /// Whether the card drives the monitor (`fbiInit0` bit 0; clear, the
    /// pass-through cable shows the display card).
    pub fn video_out(&self) -> bool {
        let (w, h) = self.size();
        self.r(reg::FBI_INIT0) & 1 != 0 && w > 0 && h > 0
    }

    /// The front buffer as `0x00RRGGBB` pixels into `out`: width and
    /// height, or `None` while the card does not drive the monitor.
    pub fn frame(&self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        if !self.video_out() {
            return None;
        }
        let (w, h) = self.size();
        out.clear();
        self.with_buffer(Target::Color(self.front), |buf| {
            let top = self.first_line();
            for y in top..top + h as usize {
                out.extend(buf[y * BUF..y * BUF + w as usize].iter().map(|&c| {
                    let p = rgb565(c);
                    (p.r as u32) << 16 | (p.g as u32) << 8 | p.b as u32
                }));
            }
        });
        Some((w, h))
    }

    /// A pixel of a colour buffer (RGB565), for tests and runners.
    pub fn pixel(&self, buffer: usize, x: usize, y: usize) -> u16 {
        self.with_buffer(Target::Color(buffer % 3), |b| b[(y % BUF) * BUF + x % BUF])
    }

    /// A value of the auxiliary (depth or alpha) buffer.
    pub fn depth(&self, x: usize, y: usize) -> u16 {
        self.with_buffer(Target::Aux, |b| b[(y % BUF) * BUF + x % BUF])
    }

    /// The rendering state in a line, for runners and failing tests: the
    /// FBI's paths and modes, each TMU's mode, level of detail and base,
    /// and how much of its memory has been written (non-zero bytes).
    pub fn describe(&self) -> String {
        let mut s = format!(
            "fbzColorPath {:08x} fbzMode {:08x} alphaMode {:08x} fogMode {:08x} lfbMode {:08x} front {} of {}",
            self.r(reg::FBZ_COLOR_PATH),
            self.r(reg::FBZ_MODE),
            self.r(reg::ALPHA_MODE),
            self.r(reg::FOG_MODE),
            self.r(reg::LFB_MODE),
            self.front,
            self.buffers()
        );
        for (b, buf) in self.color.iter().enumerate() {
            s += &format!(
                "; buffer {b}: {} pixels not black",
                buf.iter().filter(|&&p| p != 0).count()
            );
        }
        s += &format!(
            "; drawing into {}; texture words written {:?}",
            self.draw_buffer(),
            self.tex_words
        );
        for (n, t) in self.tmus.iter().enumerate() {
            let r = |i: usize| t.regs[i - reg::TEXTURE_MODE];
            s += &format!(
                "; TMU{n} textureMode {:08x} tLOD {:08x} texBaseAddr {:08x} memory {} bytes set",
                r(reg::TEXTURE_MODE),
                r(reg::T_LOD),
                r(reg::TEX_BASE_ADDR),
                t.mem.iter().filter(|&&b| b != 0).count()
            );
        }
        s
    }

    // ---- the vertical blank -------------------------------------------

    /// The beam's position (pixel in the line, line in the frame), counted
    /// from the syncs by the programmed timing: `hSync`/`vSync` hold the
    /// sync pulse (bits 7-0 or 12-0) and the rest of the line or frame
    /// (from bit 16). Glide's monitor detection waits for the beam inside
    /// the picture in both directions (`hvRetrace`).
    fn beam(&self) -> (u32, u32) {
        let (w, h) = self.size();
        let hs = self.r(reg::H_SYNC);
        let vs = self.r(reg::V_SYNC);
        let line = match (hs & 0x1FF) + (hs >> 16 & 0x7FF) {
            0 => w + 160,
            n => n + 2,
        };
        let lines = match (vs & 0x1FFF) + (vs >> 16 & 0x1FFF) {
            0 => h + 45,
            n => n + 2,
        }
        .max(1);
        let pos = u64::from(self.frame_pos) * u64::from(lines);
        let v = pos / u64::from(FRAME_CYCLES);
        let h = (pos % u64::from(FRAME_CYCLES)) * u64::from(line) / u64::from(FRAME_CYCLES);
        (h as u32, v as u32)
    }

    fn in_retrace(&self) -> bool {
        self.frame_pos >= FRAME_CYCLES / 20 * 19
    }

    fn status(&self) -> u32 {
        // PCI FIFO free (63), vertical retrace, idle, the displayed
        // buffer, the memory FIFO free, no swap pending.
        0x3F | u32::from(self.in_retrace()) << 6
            | (self.front as u32 & 3) << 10
            | 0xFFFF << 12
            | (self.swaps_pending & 7) << 28
    }

    // ---- registers --------------------------------------------------------

    fn read_reg(&mut self, i: usize) -> u32 {
        self.reads += 1;
        match i {
            reg::STATUS => self.status(),
            reg::FBI_INIT2 if self.cfg.cfg[usize::from(INIT_ENABLE)] & 4 != 0 => self.dac_read,
            reg::FBI_INIT5 if self.paired() => self.regs[i] | 1 << 14,
            reg::V_RETRACE => self.beam().1,
            reg::HV_RETRACE => {
                let (h, v) = self.beam();
                (h & 0x7FF) << 16 | v & 0x1FFF
            }
            // The read pointer, as a frame-memory byte address; aMax, the
            // highest address written (writes arrive in order, no holes).
            reg::CMD_FIFO_RD_PTR => self.fifo_base() + self.fifo_rd * 4,
            reg::CMD_FIFO_A_MAX => self.fifo_base() + self.fifo_wr.saturating_sub(1) * 4,
            // Every complete packet runs as it arrives: what is left is
            // the start of one still being written.
            reg::CMD_FIFO_DEPTH => self.fifo_pending,
            _ => self.regs[i],
        }
    }

    pub(crate) fn write_reg(&mut self, i: usize, v: u32, chips: u32) {
        self.writes += 1;
        if self.vsa_wanted.is_some() {
            self.vsa_take_wanted();
        }
        // A VSA-100 keeps its own registers where the Voodoo2 has its
        // FIFO, init and video ones; its card does the rest.
        if self.vsa {
            // A VSA-100's TMUs have their own constant colours and
            // extended combine, below the texture registers.
            let k = match i {
                reg::CHROMA_KEY => Some(0),
                reg::CHROMA_RANGE => Some(1),
                reg::COMBINE_MODE => Some(2),
                _ => None,
            };
            if let Some(k) = k {
                for (t, tmu) in self.tmus.iter_mut().enumerate().take(2) {
                    if chips & (2 << t) != 0 {
                        tmu.vsa[k] = v;
                    }
                }
            }
            // (The setup parameters below 0x104 go to the TMUs by chip as
            // on the Voodoo2.)
            if (reg::FBZ_COLOR_PATH..reg::TEXTURE_MODE).contains(&i) && chips & 1 == 0 {
                return;
            }
            if reg::VSA_KEPT.contains(&i) {
                self.regs[i] = v;
                return;
            }
        }
        // fbiInit0-7 take writes only while initEnable bit 0 allows.
        let init = matches!(
            i,
            reg::FBI_INIT0
                | reg::FBI_INIT1
                | reg::FBI_INIT2
                | reg::FBI_INIT3
                | reg::FBI_INIT4
                | reg::FBI_INIT5
                | reg::FBI_INIT6
                | reg::FBI_INIT7
        );
        if init && self.cfg.cfg[usize::from(INIT_ENABLE)] & 1 == 0 {
            return;
        }
        // The setup parameters, fixed and floating point.
        if (reg::VERTEX_AX..reg::TRIANGLE_CMD).contains(&i) {
            let k = i - reg::VERTEX_AX;
            let value = f64::from(v as i32) / fixed_scale(k);
            self.set_param(k, value, chips);
            self.regs[i] = v;
            return;
        }
        if (reg::F_VERTEX_AX..reg::F_TRIANGLE_CMD).contains(&i) {
            let k = i - reg::F_VERTEX_AX;
            self.set_param(k, f64::from(f32::from_bits(v)), chips);
            return;
        }
        if i >= reg::TEXTURE_MODE {
            for t in 0..2 {
                if chips & (2 << t) != 0 {
                    self.tmu_reg(t, i - reg::TEXTURE_MODE, v);
                }
            }
            if chips & 1 == 0 {
                return;
            }
        }
        match i {
            reg::TRIANGLE_CMD | reg::F_TRIANGLE_CMD => {
                let t = self.triangle_from_registers();
                self.draw(&t);
            }
            reg::NOP_CMD => {
                if v & 1 != 0 {
                    self.regs[reg::FBI_PIXELS_IN..=reg::FBI_PIXELS_OUT].fill(0);
                }
            }
            reg::FASTFILL_CMD => self.fastfill(),
            reg::BLT_COMMAND if !self.vsa => {
                self.regs[i] = v;
                if v & 0x8000_0000 != 0 {
                    self.blit();
                }
            }
            reg::SWAPBUFFER_CMD => self.swap(v),
            reg::DAC_DATA => self.dac_access(v),
            reg::S_SETUP_MODE => {
                self.regs[i] = v;
            }
            reg::S_VX..=reg::S_T_WTMU1 => self.setup_vertex(i, v),
            reg::S_BEGIN_TRI_CMD => self.begin_strip(self.current),
            reg::S_DRAW_TRI_CMD => self.setup_draw(),
            reg::CMD_FIFO_BASE_ADDR => {
                self.regs[i] = v;
                self.fifo = vec![0; self.fifo_words()];
                self.fifo_rd = 0;
                self.fifo_wr = 0;
                self.fifo_pending = 0;
            }
            reg::INTR_CTRL => self.regs[i] = v & !0x8000_0000,
            _ => self.regs[i] = v,
        }
    }

    fn set_param(&mut self, k: usize, value: f64, chips: u32) {
        if chips & 1 != 0 {
            self.setup[k] = value;
        }
        // S, T, W go to the TMUs as well (their own copies).
        let tmu_index = match k {
            11..=13 => Some(k - 11),
            19..=21 => Some(k - 19 + 3),
            27..=29 => Some(k - 27 + 6),
            _ => None,
        };
        if let Some(j) = tmu_index {
            for (t, tmu) in self.tmus.iter_mut().enumerate().take(2) {
                if chips & (2 << t) != 0 {
                    tmu.st[j] = value;
                }
            }
        }
    }

    fn tmu_reg(&mut self, t: usize, k: usize, v: u32) {
        let tmu = &mut self.tmus[t];
        tmu.regs[k] = v;
        // A write with bit 31 set to the I or Q entries of an NCC table
        // loads two palette entries' worth: index from bits 30-23 (even)
        // and the register's place, 0x00RRGGBB in bits 23-0.
        let ncc = k.checked_sub(reg::NCC_TABLE0 - reg::TEXTURE_MODE);
        if let Some(n) = ncc {
            let local = n % 12;
            if (4..12).contains(&local) && n < 24 && v & 0x8000_0000 != 0 {
                let index = (v >> 23 & 0xFE) as usize | (local & 1);
                tmu.palette[index] = v & 0xFF_FFFF;
                self.palette_dirty[t] = true;
            }
        }
    }

    fn dac_access(&mut self, v: u32) {
        let r = (v >> 8 & 7) as usize;
        if v & 0x800 != 0 {
            // A read: the result shows in fbiInit2 (with initEnable bit 2).
            self.dac_read = u32::from(match r {
                // The PLL's parameters, as ICS5342 start-up code expects.
                5 => match self.dac[7] {
                    0x01 => 0x55,
                    0x07 => 0x71,
                    0x0B => 0x79,
                    _ => self.dac[5],
                },
                _ => self.dac[r],
            });
        } else {
            self.dac[r] = v as u8;
        }
    }

    // ---- the command FIFO ---------------------------------------------

    fn fifo_base(&self) -> u32 {
        (self.r(reg::CMD_FIFO_BASE_ADDR) & 0x3FF) << 12
    }

    fn fifo_words(&self) -> usize {
        let b = self.r(reg::CMD_FIFO_BASE_ADDR);
        let (start, end) = (b & 0x3FF, b >> 16 & 0x3FF);
        ((end.saturating_sub(start) + 1) as usize * 4096 / 4).min(FB_BYTES / 4)
    }

    fn fifo_enabled(&self) -> bool {
        self.r(reg::FBI_INIT7) & 0x100 != 0
    }

    /// A host write into the command FIFO (word `w` of it, counted from
    /// its start), then whatever packets are complete. Glide writes the
    /// FIFO in order and, near its end, a jump back to the start.
    fn fifo_write(&mut self, w: usize, v: u32) {
        if self.fifo.is_empty() {
            self.fifo = vec![0; self.fifo_words().max(1024)];
        }
        // (Glide's words are inside the FIFO: no division for them.)
        let len = self.fifo.len();
        let w = if w < len { w } else { w % len };
        self.fifo[w] = v;
        self.fifo_wr = (w + 1) as u32;
        self.fifo_pending = (self.fifo_pending + 1).min(self.fifo.len() as u32);
        self.run_fifo();
    }

    /// Execute the packets from the read pointer up to the latest write,
    /// around the ring and through jumps.
    fn run_fifo(&mut self) {
        let len = self.fifo.len();
        if len == 0 {
            return;
        }
        let mut rd = self.fifo_rd as usize;
        if rd >= len {
            rd %= len;
        }
        let mut ret = None;
        for _ in 0..100_000 {
            let ready = self.fifo_pending as usize;
            if ready == 0 {
                break;
            }
            let h = self.fifo[rd];
            let Some(need) = packet_len(h, &self.fifo, rd) else {
                break;
            };
            if need > ready {
                break;
            }
            let mut words = std::mem::take(&mut self.packet_words);
            words.clear();
            match self.fifo.get(rd..rd + need) {
                Some(run) => words.extend_from_slice(run),
                // Around the ring's end.
                None => words.extend((0..need).map(|k| self.fifo[(rd + k) % len])),
            }
            rd = (rd + need) % len;
            self.fifo_pending -= need as u32;
            match h & 7 {
                // Type 0: NOP, JSR (1), RET (2), JMP local (3); the
                // address (from bit 6) is a frame-memory word address.
                0 => {
                    let target = || {
                        let word = i64::from(h >> 6 & 0xF_FFFF);
                        let base = i64::from(self.fifo_base() >> 2);
                        (word - base).rem_euclid(len as i64) as usize
                    };
                    match h >> 3 & 7 {
                        1 => {
                            ret = Some(rd);
                            rd = target();
                        }
                        2 => {
                            if let Some(r) = ret.take() {
                                rd = r;
                            }
                        }
                        3 => rd = target(),
                        _ => {}
                    }
                }
                _ => self.packet(&words),
            }
            self.packet_words = words;
        }
        self.fifo_rd = rd as u32;
        self.regs[reg::CMD_FIFO_RD_PTR] = self.fifo_base() + self.fifo_rd * 4;
    }

    fn packet(&mut self, words: &[u32]) {
        let h = words[0];
        match h & 7 {
            1 => {
                let base = (h >> 3 & 0xFFF) as usize;
                let inc = h & 0x8000 != 0;
                for (k, &v) in words[1..].iter().enumerate() {
                    let i = if inc { base + k } else { base };
                    self.write_reg(i & 0xFF, v, chips_of(i));
                }
            }
            3 => self.packet3(words),
            4 => {
                let base = (h >> 3 & 0xFFF) as usize;
                let mask = h >> 15 & 0x3FFF;
                let mut data = words[1..].iter();
                for bit in 0..14 {
                    if mask & 1 << bit != 0 {
                        if let Some(&v) = data.next() {
                            let i = base + bit;
                            self.write_reg(i & 0xFF, v, chips_of(i));
                        }
                    }
                }
            }
            // Type 5: a block of writes to one of the memory spaces (bits
            // 31-30): 0 the frame buffer's memory, 2 the 3D LFB (through
            // the pixel pipeline as lfbMode says), 3 the texture port (how
            // Glide downloads textures through the FIFO); the address,
            // the second word, is a byte offset in the space.
            5 => {
                let space = h >> 30;
                let addr = words[1] & 0x00FF_FFFF;
                for (k, &v) in words[2..].iter().enumerate() {
                    let a = addr + 4 * k as u32;
                    match space {
                        0 | 2 => self.lfb_write(a & 0x3F_FFFF, v, !0),
                        3 => self.tex_write(a & 0x7F_FFFF, v),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Type 3: vertices for the setup unit. Header bits 5-3 the command
    /// (0 independent triangles, 1 a strip, 2 a fan; bit 5 with 1/2: a new
    /// strip or fan continues), 9-6 the vertex count, 21-10 which values
    /// each vertex carries (XY always; RGB, alpha, Z, Wb, W0, S0T0, W1,
    /// S1T1), bit 28 colours packed as one ARGB word.
    pub(crate) fn packet3(&mut self, words: &[u32]) {
        if self.vsa_wanted.is_some() {
            self.vsa_take_wanted();
        }
        let h = words[0];
        let cmd = h >> 3 & 7;
        let n = (h >> 6 & 0xF) as usize;
        let mask = h >> 10 & 0xFFF;
        let packed = h & 1 << 28 != 0;
        // The header carries the setup mode: the parameter mask (bits
        // 17-10, the mode's bits 7-0) and fan, cull enable, cull sign and
        // ping-pong disable (bits 25-22, the mode's bits 19-16).
        self.regs[reg::S_SETUP_MODE] = (h >> 10 & 0xFF) | (h >> 6 & 0xF_0000);
        let mut data = words[1..].iter().copied();
        let mut f = || f32::from_bits(data.next().unwrap_or(0));
        for k in 0..n {
            let mut v = Vertex {
                x: f(),
                y: f(),
                ..self.current
            };
            if packed && mask & 3 != 0 {
                let c = f().to_bits();
                v.a = (c >> 24) as f32;
                v.r = (c >> 16 & 0xFF) as f32;
                v.g = (c >> 8 & 0xFF) as f32;
                v.b = (c & 0xFF) as f32;
            } else {
                if mask & 1 != 0 {
                    v.r = f();
                    v.g = f();
                    v.b = f();
                }
                if mask & 2 != 0 {
                    v.a = f();
                }
            }
            if mask & 4 != 0 {
                v.z = f();
            }
            if mask & 8 != 0 {
                v.wb = f();
            }
            if mask & 0x10 != 0 {
                v.w0 = f();
            }
            if mask & 0x20 != 0 {
                v.s0 = f();
                v.t0 = f();
            }
            if mask & 0x40 != 0 {
                v.w1 = f();
            }
            if mask & 0x80 != 0 {
                v.s1 = f();
                v.t1 = f();
            }
            self.current = v;
            // The command: 0 independent triangles (begin, draw, draw for
            // each three), 1 a new strip or fan (its first vertex begins
            // it), 2 more of the current one. Strip or fan by the mode.
            let fan = self.r(reg::S_SETUP_MODE) & 0x1_0000 != 0;
            if (cmd == 1 && k == 0) || (cmd == 0 && k % 3 == 0) {
                self.begin_strip(v);
                continue;
            }
            self.push_vertex(v, fan && cmd != 0);
        }
    }

    // ---- the setup unit -----------------------------------------------------

    fn setup_vertex(&mut self, i: usize, v: u32) {
        let f = f32::from_bits(v);
        let c = &mut self.current;
        match i {
            reg::S_VX => c.x = f,
            reg::S_VY => c.y = f,
            reg::S_ARGB => {
                c.a = (v >> 24) as f32;
                c.r = (v >> 16 & 0xFF) as f32;
                c.g = (v >> 8 & 0xFF) as f32;
                c.b = (v & 0xFF) as f32;
            }
            reg::S_RED => c.r = f,
            reg::S_GREEN => c.g = f,
            reg::S_BLUE => c.b = f,
            reg::S_ALPHA => c.a = f,
            reg::S_VZ => c.z = f,
            reg::S_WB => c.wb = f,
            reg::S_WTMU0 => c.w0 = f,
            reg::S_S_W0 => c.s0 = f,
            reg::S_T_W0 => c.t0 = f,
            reg::S_WTMU1 => c.w1 = f,
            reg::S_S_WTMU1 => c.s1 = f,
            reg::S_T_WTMU1 => c.t1 = f,
            _ => {}
        }
        self.regs[i] = v;
    }

    fn setup_draw(&mut self) {
        let v = self.current;
        let fan = self.r(reg::S_SETUP_MODE) & 0x1_0000 != 0;
        self.push_vertex(v, fan);
    }

    /// The first vertex of a strip, fan or independent triangle.
    fn begin_strip(&mut self, v: Vertex) {
        self.verts[0] = v;
        self.nverts = 1;
        self.strip_odd = false;
    }

    /// The next vertex of a strip or fan: a triangle once there are three.
    fn push_vertex(&mut self, v: Vertex, fan: bool) {
        let more = self.nverts == 3;
        if self.nverts < 3 {
            self.verts[self.nverts] = v;
            self.nverts += 1;
        } else if fan {
            self.verts[1] = self.verts[2];
            self.verts[2] = v;
        } else {
            self.verts[0] = self.verts[1];
            self.verts[1] = self.verts[2];
            self.verts[2] = v;
        }
        // A strip's triangles alternate in winding ("ping-pong"): every
        // other one counts the other way for culling unless the mode's
        // bit 19 turns that off.
        if more && !fan {
            self.strip_odd = !self.strip_odd;
        }
        if self.nverts == 3 {
            let mode = self.r(reg::S_SETUP_MODE);
            let [a, b, c] = self.verts;
            // Culling: bit 17 on, bit 18 which sign goes: set, a negative
            // area (Glide's SST_SETUP_CULL_NEGATIVE, and MAME's "our sign
            // matches the culling sign"); clear, a positive one.
            if mode & 0x2_0000 != 0 {
                let mut area = (f64::from(b.x) - f64::from(a.x))
                    * (f64::from(c.y) - f64::from(a.y))
                    - (f64::from(c.x) - f64::from(a.x)) * (f64::from(b.y) - f64::from(a.y));
                if self.strip_odd && mode & 0x8_0000 == 0 {
                    area = -area;
                }
                if (area < 0.0) == (mode & 0x4_0000 != 0) {
                    return;
                }
            }
            let t = triangle_from_vertices(&[a, b, c], mode);
            self.draw(&t);
        }
    }

    fn triangle_from_registers(&self) -> Tri {
        let s = &self.setup;
        let v = [(s[0], s[1]), (s[2], s[3]), (s[4], s[5])];
        let plane = |start: usize| Plane {
            at: s[start],
            dx: s[start + p::DX],
            dy: s[start + p::DY],
        };
        let tplane = |t: &Tmu, j: usize| Plane {
            at: t.st[j],
            dx: t.st[j + 3],
            dy: t.st[j + 6],
        };
        let _ = p::AX;
        Tri {
            v,
            rgbaz: [
                plane(p::R),
                plane(p::R + 1),
                plane(p::R + 2),
                plane(p::Z),
                plane(p::A),
            ],
            w: plane(p::W),
            tmu: [
                [
                    tplane(&self.tmus[0], 0),
                    tplane(&self.tmus[0], 1),
                    tplane(&self.tmus[0], 2),
                ],
                [
                    tplane(&self.tmus[1], 0),
                    tplane(&self.tmus[1], 1),
                    tplane(&self.tmus[1], 2),
                ],
            ],
        }
        .with_st_order()
    }

    // ---- drawing ------------------------------------------------------------

    fn clip(&self) -> (i64, i64, i64, i64) {
        let lr = self.r(reg::CLIP_LEFT_RIGHT);
        let ly = self.r(reg::CLIP_LOWY_HIGHY);
        // 12-bit fields on the VSA-100. A Voodoo2's are documented as 10
        // bits; 11 here, so that a right or bottom edge of 1024 (the whole
        // of a 1024-pixel buffer, which a scan-line interleaved pair's
        // Glide writes) is not 0.
        let m = if self.vsa { 0xFFF } else { 0x7FF };
        (
            i64::from(lr >> 16 & m),
            i64::from(lr & m),
            i64::from(ly >> 16 & m),
            i64::from(ly & m),
        )
    }

    fn draw_buffer(&self) -> usize {
        match self.r(reg::FBZ_MODE) >> 14 & 3 {
            0 => self.front,
            _ => self.back(),
        }
    }

    /// A VSA-100's scan-line interleaving, while it is on.
    fn sli(&self) -> Option<Sli> {
        if self.vsa {
            Sli::of(self.r(reg::SLI_CTRL))
        } else {
            None
        }
    }

    /// The buffer row line `y` of the picture is drawn on: with
    /// scan-line interleaving the chip's own count of its lines (`None`
    /// for another chip's line), then the Y flip.
    fn row(&self, y: i64, flip: bool) -> Option<i64> {
        match self.sli() {
            Some(s) => s.owns(y).then(|| self.y_flip(s.above(y), flip)),
            None => Some(self.y_flip(y, flip)),
        }
    }

    /// The buffer rows lines `y0..y1` of the picture are drawn on.
    fn rows(&self, y0: i64, y1: i64, flip: bool) -> (i64, i64) {
        let (a, b) = match self.sli() {
            Some(s) => (s.above(y0), s.above(y1)),
            None => (y0, y1),
        };
        if flip {
            (self.y_flip(b - 1, true), self.y_flip(a, true) + 1)
        } else {
            (a, b)
        }
    }

    fn y_flip(&self, y: i64, on: bool) -> i64 {
        if !on {
            y
        } else if self.vsa {
            i64::from(self.r(reg::RENDER_MODE) >> 3 & 0x1FFF) - y
        } else {
            i64::from(self.r(reg::FBI_INIT3) >> 22 & 0x3FF) - y
        }
    }

    // ---- the buffers, in either layout ----------------------------------------

    /// Pixels a side the buffers can be drawn in.
    fn extent(&self) -> i64 {
        if self.vsa {
            2048
        } else {
            BUF as i64
        }
    }

    /// A VSA-100 drawing 32 bits a pixel (ARGB8888 colour, 24-bit depth
    /// and 8-bit stencil).
    fn deep(&self) -> bool {
        self.vsa && self.r(reg::RENDER_MODE) & 3 == 2
    }

    /// A VSA-100 buffer's byte address of pixel (`x`, `y`), `bytes` a
    /// pixel: the address register's bits 25-0; its stride register's
    /// bits 13-0 the bytes a line, or with bit 15 tiles (128 bytes by 32
    /// lines, 4 KB each) with bits 6-0 tiles a row.
    fn vsa_addr(&self, addr: usize, stride: usize, x: usize, y: usize, bytes: usize) -> usize {
        let base = (self.r(addr) & 0x3FF_FFFF) as usize;
        let s = self.r(stride);
        let xb = x * bytes;
        let off = if s & 0x8000 != 0 {
            let tiles = (s & 0x7F) as usize;
            ((y >> 5) * tiles + (xb >> 7)) * 4096 + (y & 31) * 128 + (xb & 127)
        } else {
            y * (s & 0x3FFF) as usize + xb
        };
        base + off
    }

    fn vram_get(&self, a: usize, bytes: usize) -> u32 {
        let len = self.vram.len().max(1);
        (0..bytes).fold(0, |v, k| {
            v | u32::from(self.vram.get((a + k) % len).copied().unwrap_or(0)) << (8 * k)
        })
    }

    fn vram_put(&mut self, a: usize, bytes: usize, v: u32) {
        let len = self.vram.len();
        if len == 0 {
            return;
        }
        for k in 0..bytes {
            self.vram[(a + k) % len] = (v >> (8 * k)) as u8;
        }
    }

    /// The colour at (`x`, `y`) of buffer `buf` (alpha 255 where the
    /// buffer has none).
    fn color_at(&self, buf: usize, x: usize, y: usize) -> Rgba {
        if !self.vsa {
            return rgb565(self.color[buf][y * BUF + x]);
        }
        let deep = self.deep();
        let bytes = if deep { 4 } else { 2 };
        let a = self.vsa_addr(reg::COL_BUFFER_ADDR, reg::COL_BUFFER_STRIDE, x, y, bytes);
        let v = self.vram_get(a, bytes);
        match self.r(reg::RENDER_MODE) & 3 {
            2 => Rgba {
                a: (v >> 24) as i32,
                ..Rgba::from_argb(v)
            },
            1 => {
                let e = |c: u32| (c << 3 | c >> 2) as i32;
                Rgba {
                    r: e(v >> 10 & 31),
                    g: e(v >> 5 & 31),
                    b: e(v & 31),
                    a: 255,
                }
            }
            _ => rgb565(v as u16),
        }
    }

    /// Write colour `c` (clamped) at (`x`, `y`) of buffer `buf`, dithered
    /// to 16 bits when `fbzMode` asks.
    fn put_color(&mut self, buf: usize, x: usize, y: usize, c: Rgba, fbz: u32) {
        let dither = fbz & 1 << 8 != 0;
        let narrow = |c: Rgba| {
            if dither {
                dither565(c, x, y, fbz & 1 << 11 != 0)
            } else {
                to565(c)
            }
        };
        if !self.vsa {
            self.color[buf][y * BUF + x] = narrow(c);
            return;
        }
        let mode = self.r(reg::RENDER_MODE) & 3;
        let bytes = if mode == 2 { 4 } else { 2 };
        let a = self.vsa_addr(reg::COL_BUFFER_ADDR, reg::COL_BUFFER_STRIDE, x, y, bytes);
        let v = match mode {
            2 => (c.a as u32) << 24 | (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32,
            1 => {
                let p = narrow(c);
                // RGB565 to 555: green loses its lowest bit.
                u32::from(p >> 11) << 10 | u32::from(p >> 6 & 31) << 5 | u32::from(p & 31)
            }
            _ => u32::from(narrow(c)),
        };
        self.vram_put(a, bytes, v);
    }

    /// The auxiliary buffer (depth, alpha or, at 32 bits, depth and
    /// stencil) at (`x`, `y`).
    fn aux_at(&self, x: usize, y: usize) -> u32 {
        if !self.vsa {
            return u32::from(self.aux[y * BUF + x]);
        }
        let bytes = if self.deep() { 4 } else { 2 };
        let a = self.vsa_addr(reg::AUX_BUFFER_ADDR, reg::AUX_BUFFER_STRIDE, x, y, bytes);
        self.vram_get(a, bytes)
    }

    fn put_aux(&mut self, x: usize, y: usize, v: u32) {
        if !self.vsa {
            self.aux[y * BUF + x] = v as u16;
            return;
        }
        let bytes = if self.deep() { 4 } else { 2 };
        let a = self.vsa_addr(reg::AUX_BUFFER_ADDR, reg::AUX_BUFFER_STRIDE, x, y, bytes);
        self.vram_put(a, bytes, v);
    }

    /// The depth an auxiliary buffer value holds: 16 bits, or the low 24
    /// at 32 bits a pixel (the stencil above).
    fn aux_depth(&self, v: u32) -> i32 {
        if self.deep() {
            (v & 0xFF_FFFF) as i32
        } else {
            (v & 0xFFFF) as i32
        }
    }

    fn fastfill(&mut self) {
        self.fills += 1;
        let (fbz, buf) = (self.r(reg::FBZ_MODE), self.draw_buffer());
        self.event(format!("fastfill buffer {buf} fbzMode {fbz:08x}"));
        let fbz = self.r(reg::FBZ_MODE);
        let (l, r, lo, hi) = self.clip();
        let c = to565(Rgba::from_argb(self.r(reg::COLOR1)));
        let z = self.r(reg::ZA_COLOR) as u16;
        let buf = self.draw_buffer();
        if self.raster.is_some() {
            let rect = [l, r, lo, hi].map(|v| v.clamp(0, BUF as i64) as u32);
            if fbz & 0x200 != 0 {
                self.fill_gpu(Target::Color(buf), rect, c);
            }
            if fbz & 0x400 != 0 {
                self.fill_gpu(Target::Aux, rect, z);
            }
            return;
        }
        if self.vsa_gpu.is_some() {
            let ext = self.extent();
            let (lo, hi) = match self.sli() {
                Some(_) => self.rows(lo.clamp(0, ext), hi.clamp(0, ext), fbz & 1 << 17 != 0),
                None => (lo, hi),
            };
            let rect = [l, r, lo, hi].map(|v| v.clamp(0, ext) as u32);
            if fbz & 0x600 == 0 || rect[0] >= rect[1] || rect[2] >= rect[3] {
                return;
            }
            let state = self.raster_state();
            let writes = self.vsa_writes(rect, fbz);
            if let Some(m) = self.vsa_gpu.as_mut() {
                m.fill(&self.vram, &state, rect, &writes);
            }
            return;
        }
        if self.vsa {
            let ext = self.extent();
            let color = Rgba::from_argb(self.r(reg::COLOR1));
            let color = Rgba {
                a: (self.r(reg::COLOR1) >> 24) as i32,
                ..color
            };
            // At 32 bits zaColor holds depth and stencil whole.
            let za = if self.deep() {
                self.r(reg::ZA_COLOR)
            } else {
                u32::from(z)
            };
            // With scan-line interleaving the lines are the picture's,
            // as a triangle's are: this chip's only, on its own rows.
            let sli = self.sli().is_some();
            for y in lo.max(0)..hi.min(ext) {
                let y = if sli {
                    match self.row(y, fbz & 1 << 17 != 0) {
                        Some(r) if (0..ext).contains(&r) => r,
                        _ => continue,
                    }
                } else {
                    y
                };
                for x in l.max(0)..r.min(ext) {
                    let (x, y) = (x as usize, y as usize);
                    if fbz & 0x200 != 0 {
                        self.put_color(buf, x, y, color, fbz & !0x100);
                    }
                    if fbz & 0x400 != 0 {
                        self.put_aux(x, y, za);
                    }
                }
            }
            return;
        }
        for y in lo..hi {
            for x in l..r {
                let i = (y as usize % BUF) * BUF + x as usize % BUF;
                if fbz & 0x200 != 0 {
                    self.color[buf][i] = c;
                }
                if fbz & 0x400 != 0 {
                    self.aux[i] = z;
                }
            }
        }
    }

    /// The 2D engine's command (`bltCommand`, started by bit 31). Only the
    /// SGRAM fill (command 3) is here, which is how Glide clears whole
    /// buffers (`grBufferClear`): it fills memory pages, `bltDstXY`'s Y
    /// the first and `bltSize`'s height one less than how many, with
    /// `bltColor`. A page is 64x32 pixels (two 32x32 tiles side by side),
    /// a row of them spans the screen (half `fbiInit1`'s tiles across),
    /// each buffer takes `fbiInit2`'s buffer offset in pages, and the aux
    /// (depth) buffer follows the colour buffers.
    fn blit(&mut self) {
        let cmd = self.r(reg::BLT_COMMAND);
        if cmd & 7 != 3 {
            return;
        }
        self.blits += 1;
        let first = self.r(reg::BLT_DST_XY) >> 16 & 0x3FFF;
        let pages = (self.r(reg::BLT_SIZE) >> 16 & 0xFFF) + 1;
        let per_buffer = (self.r(reg::FBI_INIT2) >> 11 & 0x1FF).max(1);
        let tiles_x = (self.r(reg::FBI_INIT1) >> 4 & 0xF) << 1
            | (self.r(reg::FBI_INIT6) >> 30 & 1)
            | (self.r(reg::FBI_INIT1) >> 24 & 1) << 5;
        let row_pages = (tiles_x / 2).max(1);
        // A page is 32 of this board's lines: 64 of a pair's picture.
        let lines = if self.interleaved() { 64 } else { 32 };
        let colour = self.r(reg::BLT_COLOR) as u16;
        let buffers = self.buffers() as u32;
        self.event(format!(
            "fill pages {first}+{pages} (buffer {} to {}) with {colour:04x}",
            first / per_buffer,
            (first + pages - 1) / per_buffer
        ));
        if self.raster.is_some() {
            for p in first..first + pages {
                let (b, within) = (p / per_buffer, p % per_buffer);
                let (band, col) = (within / row_pages, within % row_pages);
                let target = match b {
                    b if b < buffers => Target::Color(b as usize),
                    b if b == buffers => Target::Aux,
                    _ => continue,
                };
                let rect = [col * 64, col * 64 + 64, band * lines, (band + 1) * lines];
                self.fill_gpu(target, rect.map(|v| v.min(BUF as u32)), colour);
            }
            return;
        }
        for p in first..first + pages {
            let (b, within) = (p / per_buffer, p % per_buffer);
            let (band, col) = (within / row_pages, within % row_pages);
            let target = match b {
                b if b < buffers => &mut self.color[b as usize],
                b if b == buffers => &mut self.aux,
                _ => continue,
            };
            for y in band * lines..(band + 1) * lines {
                for x in col * 64..col * 64 + 64 {
                    if let Some(px) = target.get_mut(y as usize * BUF + x as usize) {
                        *px = colour;
                    }
                }
            }
        }
    }

    /// `swapbufferCMD`: show the back buffer (bit 0 at the vertical
    /// retrace, bits 8-1 how many retraces apart). With bit 9 set it waits
    /// and counts like a swap but leaves the buffers as they are: Glide
    /// issues one of those after each real swap.
    fn swap(&mut self, v: u32) {
        if v & 1 << 9 != 0 {
            self.event(format!(
                "swap {v:x} (don't swap) after {} triangles",
                self.triangles
            ));
            return;
        }
        self.swaps += 1;
        self.swaps_pending = self.swaps_pending.saturating_sub(1);
        if let Some(m) = self.vsa_gpu.as_mut() {
            m.flush();
        }
        if self.vsa {
            // The card shows `leftOverlayBuf` (see `Vsa100`).
            self.event(format!(
                "swap {v:x}: shows {:x} after {} triangles",
                self.r(reg::LEFT_OVERLAY_BUF),
                self.triangles
            ));
            return;
        }
        self.front = self.back();
        if let Some(mut g) = self.gpu() {
            g.swap();
        }
        self.event(format!(
            "swap {v:x}: shows {} after {} triangles",
            self.front, self.triangles
        ));
    }

    fn event(&mut self, e: String) {
        if self.events.len() >= 64 {
            self.events.pop_front();
        }
        self.events.push_back(e);
    }

    fn draw(&mut self, t: &Tri) {
        self.triangles += 1;
        if self.r(reg::FBZ_COLOR_PATH) & 1 << 27 != 0 {
            self.textured += 1;
        }
        if self.raster.is_some() {
            self.draw_gpu(t);
            return;
        }
        if self.vsa_gpu.is_some() {
            self.draw_vsa_gpu(t);
            return;
        }
        let before = self.pixels;
        let fails_before = [
            self.regs[reg::FBI_ZFUNC_FAIL],
            self.regs[reg::FBI_AFUNC_FAIL],
            self.regs[reg::FBI_CHROMA_FAIL],
        ];
        let (a, b, c) = (t.v[0], t.v[1], t.v[2]);
        let area = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
        if area == 0.0 || !area.is_finite() {
            return;
        }
        // Edge functions oriented so the inside is positive.
        // Each edge's function at a pixel centre (px, py) is
        // ((q.0 - p.0) * (py - p.1) - (q.1 - p.1) * (px - p.0)) * s.
        let s = area.signum();
        // The top-left rule: a pixel on an edge is in on top and left
        // edges only.
        let top_left = |p: (f64, f64), q: (f64, f64)| {
            let (dx, dy) = ((q.0 - p.0) * s, (q.1 - p.1) * s);
            dy < 0.0 || (dy == 0.0 && dx > 0.0)
        };
        let edges = [(a, b), (b, c), (c, a)];
        let tl = [top_left(a, b), top_left(b, c), top_left(c, a)];
        let fbz = self.r(reg::FBZ_MODE);
        let ext = self.extent();
        let (mut x0, mut x1, mut y0, mut y1) = (0i64, ext, 0i64, ext);
        if fbz & 1 != 0 {
            let (l, r, lo, hi) = self.clip();
            x0 = l;
            x1 = r;
            y0 = lo;
            y1 = hi;
        }
        let min_x = (a.0.min(b.0).min(c.0).floor() as i64).max(x0);
        let max_x = (a.0.max(b.0).max(c.0).ceil() as i64).min(x1);
        let min_y = (a.1.min(b.1).min(c.1).floor() as i64).max(y0);
        let max_y = (a.1.max(b.1).max(c.1).ceil() as i64).min(y1);
        let mut units = [
            TexUnit::new(0, &self.tmus[0].regs, self.vsa),
            TexUnit::new(1, &self.tmus[1].regs, self.vsa),
        ];
        if self.vsa {
            for (u, tmu) in units.iter_mut().zip(&self.tmus) {
                let [ck, cr, cm] = tmu.vsa;
                if cm & 1 << 31 != 0 {
                    u.ext = cm;
                }
                (u.ck, u.cr) = (ck, cr);
            }
        }
        let sli = self.sli();
        for y in min_y..max_y {
            if sli.is_some_and(|s| !s.owns(y)) {
                continue;
            }
            let py = y as f64 + 0.5;
            // Each edge's term in y, once for the row (the arithmetic is
            // the same, in the same order).
            let row = edges.map(|(p, q)| (q.0 - p.0) * (py - p.1));
            let mut entered = false;
            for x in min_x..max_x {
                let px = x as f64 + 0.5;
                let inside = (0..3).all(|k| {
                    let (p, q) = edges[k];
                    let e = (row[k] - (q.1 - p.1) * (px - p.0)) * s;
                    e > 0.0 || (e == 0.0 && tl[k])
                });
                // Along a row each edge's test changes at most once (its
                // value is monotonic in x, rounding included), so the
                // pixels inside are one run: past its end, none follow.
                if !inside && entered {
                    break;
                }
                entered |= inside;
                if inside {
                    self.shade(t, &units, x, y, px - a.0, py - a.1);
                }
            }
        }
        // For diagnostics: the state it was drawn with, and the colour
        // now at its centre.
        let tm = |n: usize, i: usize| self.tmus[n].regs[i - reg::TEXTURE_MODE];
        let (cx, cy) = ((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0);
        let (cx, cy) = (
            cx.max(0.0) as usize % ext as usize,
            cy.max(0.0) as usize % ext as usize,
        );
        let centre = to565(self.color_at(self.draw_buffer(), cx, cy));
        if self.drawn.len() >= 64 {
            self.drawn.pop_front();
        }
        self.drawn.push_back(Drawn {
            v: t.v,
            fbz_color_path: self.r(reg::FBZ_COLOR_PATH),
            fbz_mode: self.r(reg::FBZ_MODE),
            alpha_mode: self.r(reg::ALPHA_MODE),
            texture_mode: [tm(0, reg::TEXTURE_MODE), tm(1, reg::TEXTURE_MODE)],
            t_lod: [tm(0, reg::T_LOD), tm(1, reg::T_LOD)],
            tex_base: [tm(0, reg::TEX_BASE_ADDR), tm(1, reg::TEX_BASE_ADDR)],
            stw0: [t.tmu[0][0].at, t.tmu[0][1].at, t.tmu[0][2].at],
            pixels: self.pixels - before,
            centre,
            clip: [
                self.r(reg::CLIP_LEFT_RIGHT),
                self.r(reg::CLIP_LOWY_HIGHY),
                self.r(reg::ZA_COLOR),
            ],
            fails: [
                self.regs[reg::FBI_ZFUNC_FAIL].wrapping_sub(fails_before[0]),
                self.regs[reg::FBI_AFUNC_FAIL].wrapping_sub(fails_before[1]),
                self.regs[reg::FBI_CHROMA_FAIL].wrapping_sub(fails_before[2]),
            ],
        });
    }

    /// One pixel of a triangle at (`x`, `y`), `dx`, `dy` from vertex A,
    /// with the TMUs' state for the triangle.
    fn shade(&mut self, t: &Tri, units: &[TexUnit; 2], x: i64, y: i64, dx: f64, dy: f64) {
        let fcp = self.r(reg::FBZ_COLOR_PATH);
        let it = |pl: &Plane| pl.eval(dx, dy);
        let iterated = Rgba {
            r: it(&t.rgbaz[0]) as i32,
            g: it(&t.rgbaz[1]) as i32,
            b: it(&t.rgbaz[2]) as i32,
            a: it(&t.rgbaz[4]) as i32,
        }
        .clamp();
        let z = it(&t.rgbaz[3]);
        let w = it(&t.w);
        // Without a chroma key or an alpha test nothing before the depth
        // test can throw the pixel away, and the depth test does not look
        // at the texel: a pixel it fails is counted and dropped before the
        // TMUs are asked, as `pixel_out` would have.
        if self.depth_fails_early(x, y, z, w) {
            self.regs[reg::FBI_PIXELS_IN] += 1;
            self.regs[reg::FBI_ZFUNC_FAIL] += 1;
            return;
        }
        // The TMUs: TMU1 feeds TMU0, when TMU0 looks at what it sends.
        let tex = if fcp & 1 << 27 != 0 {
            let up = if units[0].uses_other() {
                self.texture(1, &units[1], t, dx, dy, Rgba::default(), iterated)
            } else {
                Rgba::default()
            };
            Some(self.texture(0, &units[0], t, dx, dy, up, iterated))
        } else {
            None
        };
        let texel = tex.unwrap_or_default();
        // A VSA-100's extended combine, when on.
        let cm = self.r(reg::COMBINE_MODE);
        if self.vsa && cm & 1 << 31 != 0 {
            let (c0, c1) = (argb(self.r(reg::COLOR0)), argb(self.r(reg::COLOR1)));
            let out = fbi_combine_ext(cm, fcp, iterated, texel, c0, c1, z, w);
            let fbz = self.r(reg::FBZ_MODE);
            self.regs[reg::FBI_PIXELS_IN] += 1;
            if fbz & 2 != 0 {
                // The chroma key against what the unit takes as "other".
                let key = Rgba::from_argb(self.r(reg::CHROMA_KEY));
                let other = match cm & 7 {
                    1 => texel,
                    2 => c1,
                    _ => iterated,
                };
                if (other.r, other.g, other.b) == (key.r, key.g, key.b) {
                    self.regs[reg::FBI_CHROMA_FAIL] += 1;
                    return;
                }
            }
            self.pixel_out(x, y, out, z, w, iterated.a);
            return;
        }
        // The FBI's colour combine: "other" and "local".
        let c0 = Rgba::from_argb(self.r(reg::COLOR0));
        let c1 = Rgba::from_argb(self.r(reg::COLOR1));
        let other = match fcp & 3 {
            0 => iterated,
            1 => texel,
            2 => c1,
            _ => iterated,
        };
        let other_a = match fcp >> 2 & 3 {
            0 => iterated.a,
            1 => texel.a,
            2 => c1.a,
            _ => iterated.a,
        };
        let local_rgb = if (fcp >> 7 & 1 != 0 && texel.a & 0x80 != 0)
            || (fcp >> 7 & 1 == 0 && fcp >> 4 & 1 != 0)
        {
            c0
        } else {
            iterated
        };
        let local_a = match fcp >> 5 & 3 {
            0 => iterated.a,
            1 => c0.a,
            2 => (z as i64 >> 4 & 0xFF) as i32,
            _ => iterated.a,
        };
        let other = Rgba {
            a: other_a,
            ..other
        };
        // Chroma key against the "other" colour.
        let fbz = self.r(reg::FBZ_MODE);
        self.regs[reg::FBI_PIXELS_IN] += 1;
        if fbz & 2 != 0 {
            let key = Rgba::from_argb(self.r(reg::CHROMA_KEY));
            if (other.r, other.g, other.b) == (key.r, key.g, key.b) {
                self.regs[reg::FBI_CHROMA_FAIL] += 1;
                return;
            }
        }
        let local = Rgba {
            a: local_a,
            ..local_rgb
        };
        let out = combine(fcp, other, local, texel, false);
        self.pixel_out(x, y, out, z, w, iterated.a);
    }

    /// Whether [`Voodoo2::pixel_out`] would drop the pixel at its depth
    /// test, when no chroma key or alpha test comes first (`false` when
    /// one does, or the pixel is off the buffer).
    fn depth_fails_early(&self, x: i64, y: i64, z: f64, w: f64) -> bool {
        let fbz = self.r(reg::FBZ_MODE);
        if fbz & 2 != 0 || self.r(reg::ALPHA_MODE) & 1 != 0 {
            return false;
        }
        if fbz & 0x10 == 0 || fbz & 1 << 18 != 0 {
            return false;
        }
        let Some(y) = self.row(y, fbz & 1 << 17 != 0) else {
            return false;
        };
        let ext = self.extent();
        if !(0..ext).contains(&x) || !(0..ext).contains(&y) {
            return false;
        }
        let source = self.depth_source(fbz, z, w);
        let held = self.aux_depth(self.aux_at(x as usize, y as usize));
        !compare(fbz >> 5 & 7, source, held)
    }

    /// What the depth test compares: the pixel's depth, or zaColor's.
    fn depth_source(&self, fbz: u32, z: f64, w: f64) -> i32 {
        if fbz & 1 << 20 != 0 {
            self.aux_depth(self.r(reg::ZA_COLOR))
        } else {
            self.depth_of(fbz, z, w)
        }
    }

    /// The pixel's depth: Z, or W as the chip's 16-bit float; plus the
    /// bias. At 32 bits a pixel (a VSA-100) 24 bits: Z's eight fraction
    /// bits below, W's float and the bias moved up as far.
    fn depth_of(&self, fbz: u32, z: f64, w: f64) -> i32 {
        let deep = self.deep();
        let (shift, max) = if deep { (8, 0xFF_FFFF) } else { (0, 0xFFFF) };
        let depth = if fbz & 8 != 0 {
            i32::from(w_float(w)) << shift
        } else if deep {
            ((z * 256.0) as i64).clamp(0, max) as i32
        } else {
            (z as i64).clamp(0, 0xFFFF) as i32
        };
        if fbz & 1 << 16 != 0 {
            (depth + (i32::from(self.r(reg::ZA_COLOR) as i16) << shift)).clamp(0, max as i32)
        } else {
            depth
        }
    }

    /// The pixel's last stages: alpha test, depth, fog, blending, the
    /// write.
    fn pixel_out(&mut self, x: i64, y: i64, mut c: Rgba, z: f64, w: f64, iter_a: i32) {
        let fbz = self.r(reg::FBZ_MODE);
        let alpha = self.r(reg::ALPHA_MODE);
        let Some(y) = self.row(y, fbz & 1 << 17 != 0) else {
            return;
        };
        let ext = self.extent();
        if !(0..ext).contains(&x) || !(0..ext).contains(&y) {
            return;
        }
        let (ux, uy) = (x as usize, y as usize);
        // Alpha test.
        if alpha & 1 != 0 && !compare(alpha >> 1 & 7, c.a, (alpha >> 24) as i32) {
            self.regs[reg::FBI_AFUNC_FAIL] += 1;
            return;
        }
        let depth = self.depth_of(fbz, z, w);
        let alpha_planes = fbz & 1 << 18 != 0;
        let held = self.aux_at(ux, uy);
        if fbz & 0x10 != 0 && !alpha_planes {
            let source = self.depth_source(fbz, z, w);
            if !compare(fbz >> 5 & 7, source, self.aux_depth(held)) {
                self.regs[reg::FBI_ZFUNC_FAIL] += 1;
                return;
            }
        }
        // Fog.
        let fog = self.r(reg::FOG_MODE);
        if fog & 1 != 0 {
            let fc = Rgba::from_argb(self.r(reg::FOG_COLOR));
            if fog & 0x20 != 0 {
                c = Rgba {
                    r: c.r + fc.r,
                    g: c.g + fc.g,
                    b: c.b + fc.b,
                    a: c.a,
                }
                .clamp();
            } else {
                let f = match fog >> 3 & 3 {
                    1 => iter_a,
                    2 => (z as i64 >> 8 & 0xFF) as i32,
                    3 => (w_float(w) >> 8) as i32,
                    _ => self.fog_table(w),
                };
                let mix = |cv: i32, fv: i32| {
                    let target = if fog & 4 != 0 { 0 } else { fv };
                    let delta = if fog & 2 != 0 { target } else { target - cv };
                    let base = if fog & 4 != 0 { 0 } else { cv };
                    if fog & 4 != 0 {
                        (cv * (f + 1)) >> 8
                    } else {
                        base + ((delta * (f + 1)) >> 8)
                    }
                };
                c = Rgba {
                    r: mix(c.r, fc.r),
                    g: mix(c.g, fc.g),
                    b: mix(c.b, fc.b),
                    a: c.a,
                }
                .clamp();
            }
        }
        let buf = self.draw_buffer();
        // Alpha blending.
        if alpha & 0x10 != 0 {
            let mut d = self.color_at(buf, ux, uy);
            if alpha_planes {
                d.a = (held & 0xFF) as i32;
            } else if !self.deep() {
                d.a = 255;
            }
            c = blend(alpha, c, d);
        }
        self.pixels += 1;
        self.regs[reg::FBI_PIXELS_OUT] += 1;
        if fbz & 0x200 != 0 {
            self.put_color(buf, ux, uy, c.clamp(), fbz);
        }
        if fbz & 0x400 != 0 {
            let v = if alpha_planes {
                c.a as u32 & 0xFFFF
            } else if self.deep() {
                // The stencil (the top byte) stays.
                held & 0xFF00_0000 | depth as u32
            } else {
                depth as u32
            };
            self.put_aux(ux, uy, v);
        }
    }

    /// The fog table's value for `w` (64 entries in 32 registers: each
    /// entry's fog value and its delta to the next).
    fn fog_table(&self, w: f64) -> i32 {
        let wf = w_float(w);
        let idx = usize::from(wf >> 10);
        let reg = self.regs[reg::FOG_TABLE + idx / 2];
        let (fog, delta) = if idx & 1 == 0 {
            ((reg >> 8 & 0xFF) as i32, (reg & 0xFF) as i32)
        } else {
            ((reg >> 24) as i32, (reg >> 16 & 0xFF) as i32)
        };
        fog + ((delta * i32::from(wf >> 2 & 0xFF)) >> 8)
    }

    // ---- textures ---------------------------------------------------------

    /// TMU `n`'s output at the pixel: its texel combined with `other` (the
    /// TMU upstream's output).
    #[allow(clippy::too_many_arguments)] // The TMU's inputs at the pixel.
    fn texture(
        &self,
        n: usize,
        u: &TexUnit,
        t: &Tri,
        dx: f64,
        dy: f64,
        other: Rgba,
        iter: Rgba,
    ) -> Rgba {
        let mode = u.mode;
        // trexInit1 bit 18: the TMUs send their configuration down the
        // texture path instead of texels; Glide reads it back from the
        // rendered (dithered) pixels to count the TMUs and their revision.
        if u.config {
            let c = TMU_CONFIG;
            return Rgba {
                r: (c >> 16 & 0xFF) as i32,
                g: (c >> 8 & 0xFF) as i32,
                b: (c & 0xFF) as i32,
                a: 255,
            };
        }
        let it = |pl: &Plane, ddx: f64, ddy: f64| pl.eval(dx + ddx, dy + ddy);
        let st = |ddx: f64, ddy: f64| {
            let (s, tt, w) = (
                it(&t.tmu[n][0], ddx, ddy),
                it(&t.tmu[n][1], ddx, ddy),
                it(&t.tmu[n][2], ddx, ddy),
            );
            if mode & 1 != 0 && w != 0.0 {
                (s / w, tt / w)
            } else {
                (s, tt)
            }
        };
        let (s, tt) = st(0.0, 0.0);
        // The level of detail from how far the texture moves a pixel
        // (never NaN: `max` passes over a NaN, and a rate that is not
        // positive gives -8). Clamped to a single level and filtered the
        // same either way, it is that level.
        let (lod, minify) = if u.lod_fixed {
            (u.lodmin.floor() as u32, false)
        } else {
            let (sx, tx) = st(1.0, 0.0);
            let (sy, ty) = st(0.0, 1.0);
            let rate =
                ((sx - s).abs().max((tx - tt).abs())).max((sy - s).abs().max((ty - tt).abs()));
            let lod_f = if rate > 0.0 { rate.log2() } else { -8.0 } + u.bias;
            (
                lod_f.clamp(u.lodmin, u.lodmax.max(u.lodmin)).floor() as u32,
                lod_f > 0.0,
            )
        };
        let local = if u.compressed {
            Rgba::default()
        } else {
            self.sample(
                n,
                u,
                lod.min(u.top),
                s,
                tt,
                if minify { mode & 2 != 0 } else { mode & 4 != 0 },
            )
        };
        // The TMU's combine unit (textureMode bits 12-29) with the texel as
        // "local".
        if u.ext != 0 {
            return tmu_combine_ext(u.ext, mode, other, local, iter, argb(u.ck), argb(u.cr));
        }
        tmu_combine(mode, other, local)
    }

    /// A texel at (`s`, `t`) of level `lod` (coordinates in level-0 texels,
    /// 256 for the wider side), filtered or not.
    fn sample(&self, n: usize, u: &TexUnit, lod: u32, s: f64, t: f64, bilinear: bool) -> Rgba {
        let (_, w, h) = u.levels[lod as usize];
        let scale = f64::from(1u32 << lod);
        let (s, t) = (s / scale, t / scale);
        let mode = u.mode;
        let coord = |v: i64, size: u32, clamp: bool| -> u32 {
            if clamp {
                v.clamp(0, i64::from(size) - 1) as u32
            } else {
                // Level sizes are powers of two: the mask is the
                // Euclidean remainder.
                (v & (i64::from(size) - 1)) as u32
            }
        };
        let (cs, ct) = (mode & 0x40 != 0, mode & 0x80 != 0);
        if !bilinear {
            let (x, y) = (
                coord(s.floor() as i64, w, cs),
                coord(t.floor() as i64, h, ct),
            );
            return self.texel(n, u, lod, x, y);
        }
        let (fs, ft) = (s - 0.5, t - 0.5);
        let (x0, y0) = (fs.floor(), ft.floor());
        let (ax, ay) = (fs - x0, ft - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let get =
            |dx: i64, dy: i64| self.texel(n, u, lod, coord(x0 + dx, w, cs), coord(y0 + dy, h, ct));
        let (p00, p10, p01, p11) = (get(0, 0), get(1, 0), get(0, 1), get(1, 1));
        let lerp = |a: i32, b: i32, c: i32, d: i32| {
            let top = f64::from(a) * (1.0 - ax) + f64::from(b) * ax;
            let bot = f64::from(c) * (1.0 - ax) + f64::from(d) * ax;
            (top * (1.0 - ay) + bot * ay).round() as i32
        };
        Rgba {
            r: lerp(p00.r, p10.r, p01.r, p11.r),
            g: lerp(p00.g, p10.g, p01.g, p11.g),
            b: lerp(p00.b, p10.b, p01.b, p11.b),
            a: lerp(p00.a, p10.a, p01.a, p11.a),
        }
    }

    /// The texel at (`x`, `y`) of level `lod`, decoded.
    fn texel(&self, n: usize, u: &TexUnit, lod: u32, x: u32, y: u32) -> Rgba {
        let tmu = &self.tmus[n];
        let format = u.format;
        let (start, w, _) = u.levels[lod as usize];
        let bpp = u.bpp;
        // A Voodoo2's TMU has its own memory; a VSA-100's textures are in
        // the card's.
        let (mem, len) = if self.vsa {
            (&self.vram, self.vram.len().max(1))
        } else {
            (&tmu.mem, tmu.mem.len().max(1))
        };
        let addr = (start + (y * w + x) as usize * bpp) % len;
        let byte = |a: usize| u32::from(mem.get(a % len).copied().unwrap_or(0));
        let v = (0..bpp).fold(0, |v, k| v | byte(addr + k) << (8 * k));
        let ext = |v: u32, bits: u32| -> i32 {
            let max = (1 << bits) - 1;
            (v * 255 / max) as i32
        };
        let pal = |i: u32| tmu.palette[i as usize & 0xFF];
        match format {
            0 => Rgba {
                r: ext(v >> 5, 3),
                g: ext(v >> 2 & 7, 3),
                b: ext(v & 3, 2),
                a: 255,
            },
            1 | 9 => self.ncc(n, v & 0xFF, if format == 9 { (v >> 8) as i32 } else { 255 }),
            2 => Rgba {
                r: v as i32,
                g: v as i32,
                b: v as i32,
                a: v as i32,
            },
            3 => Rgba {
                r: v as i32,
                g: v as i32,
                b: v as i32,
                a: 255,
            },
            4 => {
                let i = ext(v & 15, 4);
                Rgba {
                    r: i,
                    g: i,
                    b: i,
                    a: ext(v >> 4, 4),
                }
            }
            5 => Rgba {
                a: 255,
                ..Rgba::from_argb(pal(v))
            },
            6 => {
                // P8 with the palette's alpha: entries as 6-6-6-6.
                let e = pal(v);
                Rgba {
                    a: ext(e >> 18 & 63, 6),
                    r: ext(e >> 12 & 63, 6),
                    g: ext(e >> 6 & 63, 6),
                    b: ext(e & 63, 6),
                }
            }
            8 => Rgba {
                a: (v >> 8) as i32,
                r: ext(v >> 5 & 7, 3),
                g: ext(v >> 2 & 7, 3),
                b: ext(v & 3, 2),
            },
            10 => rgb565(v as u16),
            11 => Rgba {
                a: if v & 0x8000 != 0 { 255 } else { 0 },
                r: ext(v >> 10 & 31, 5),
                g: ext(v >> 5 & 31, 5),
                b: ext(v & 31, 5),
            },
            12 => Rgba {
                a: ext(v >> 12, 4),
                r: ext(v >> 8 & 15, 4),
                g: ext(v >> 4 & 15, 4),
                b: ext(v & 15, 4),
            },
            13 => Rgba {
                r: (v & 0xFF) as i32,
                g: (v & 0xFF) as i32,
                b: (v & 0xFF) as i32,
                a: (v >> 8) as i32,
            },
            14 => Rgba {
                a: (v >> 8) as i32,
                ..Rgba::from_argb(pal(v & 0xFF))
            },
            // A VSA-100's 32-bit texels.
            15 if self.vsa => argb(v),
            _ => Rgba::default(),
        }
    }

    /// A YIQ (NCC) texel: Y from the table's 16 entries, I and Q from 4
    /// each (9-bit signed R, G, B parts), as the chip adds them.
    fn ncc(&self, n: usize, v: u32, a: i32) -> Rgba {
        let regs = &self.tmus[n].regs;
        let base = reg::NCC_TABLE0 - reg::TEXTURE_MODE + if regs[0] & 0x20 != 0 { 12 } else { 0 };
        let y = (regs[base + (v >> 4) as usize / 4] >> (8 * ((v >> 4) % 4))) & 0xFF;
        let iq = |e: u32| -> (i32, i32, i32) {
            let sx = |x: u32| ((x as i32) << 23) >> 23;
            (sx(e >> 18 & 0x1FF), sx(e >> 9 & 0x1FF), sx(e & 0x1FF))
        };
        let i = iq(regs[base + 4 + (v >> 2 & 3) as usize]);
        let q = iq(regs[base + 8 + (v & 3) as usize]);
        let y = y as i32;
        Rgba {
            r: (y + i.0 + q.0).clamp(0, 255),
            g: (y + i.1 + q.1).clamp(0, 255),
            b: (y + i.2 + q.2).clamp(0, 255),
            a,
        }
    }

    /// A host write into texture memory (`o` the offset in the texture
    /// window): word bits 6-0 give S (two 16-bit or four 8-bit texels a
    /// word), 14-7 T, 18-15 the level, 20-19 which TMUs (0: both).
    fn tex_write(&mut self, o: u32, v: u32) {
        let word = o >> 2;
        // Word bits 20-19 pick the TMU by number (Glide writes TMU n at
        // n << 19 words); there is no broadcast, and no third TMU here.
        let n = (word >> 19 & 3) as usize;
        if let Some(count) = self.tex_words.get_mut(n) {
            *count += 1;
        }
        if let Some(tmu) = self.tmus.get_mut(n) {
            let lod_reg = tmu.regs[reg::T_LOD - reg::TEXTURE_MODE];
            let mut v = v;
            if lod_reg & 1 << 25 != 0 {
                v = v.swap_bytes();
            }
            if lod_reg & 1 << 26 != 0 {
                v = v.rotate_left(16);
            }
            let wide = tmu.regs[0] >> 8 & 0xF >= 8;
            let lod = word >> 15 & 0xF;
            let t = word >> 7 & 0xFF;
            let (per, size) = if wide { (2u32, 2usize) } else { (4, 1) };
            let s = (word & 0x7F) * per;
            for k in 0..per {
                let a = texel_addr(&tmu.regs, lod, s + k, t, wide) % tmu.mem.len().max(1);
                let bits = v >> (k as usize * size * 8);
                for b in 0..size {
                    if let Some(m) = tmu.mem.get_mut(a + b) {
                        *m = (bits >> (8 * b)) as u8;
                    }
                }
                if self.raster.is_some() {
                    let end = (a + size).min(tmu.mem.len());
                    let d = &mut self.tex_dirty[n];
                    *d = Some(d.map_or((a, end), |(lo, hi)| (lo.min(a), hi.max(end))));
                }
            }
        }
    }

    // ---- the linear frame buffer ---------------------------------------

    fn lfb_write(&mut self, o: u32, v: u32, mask: u32) {
        let mode = self.r(reg::LFB_MODE);
        let mut v = v;
        if mode & 1 << 12 != 0 {
            v = v.swap_bytes();
        }
        if mode & 1 << 11 != 0 {
            v = v.rotate_left(16);
        }
        let format = mode & 0xF;
        let word = o >> 2;
        let pipeline = mode & 0x100 != 0;
        let buf = match mode >> 4 & 3 {
            0 => self.front,
            _ => self.back(),
        };
        // With a GPU rasteriser the write goes to the host's copy, sent
        // back before the GPU draws again.
        if self.raster.is_some() {
            self.pull_mirror();
            for t in [
                Target::Color(buf),
                Target::Color(self.draw_buffer()),
                Target::Aux,
            ] {
                self.mirror_dirty[t.index()] = true;
            }
        }
        let yflip = mode & 1 << 13 != 0;
        let lanes = mode >> 9 & 3;
        let order = |c: Rgba| -> Rgba {
            match lanes {
                1 => Rgba {
                    r: c.b,
                    b: c.r,
                    ..c
                },
                2 => Rgba {
                    a: c.b,
                    r: c.a,
                    g: c.r,
                    b: c.g,
                },
                3 => Rgba {
                    a: c.b,
                    b: c.a,
                    r: c.g,
                    g: c.r,
                },
                _ => c,
            }
        };
        let decode16 = |p: u32| -> Rgba {
            match format {
                1 | 13 => {
                    let (r, g, b) = (p >> 10 & 31, p >> 5 & 31, p & 31);
                    Rgba {
                        r: (r << 3 | r >> 2) as i32,
                        g: (g << 3 | g >> 2) as i32,
                        b: (b << 3 | b >> 2) as i32,
                        a: 255,
                    }
                }
                2 | 14 => {
                    let (r, g, b) = (p >> 10 & 31, p >> 5 & 31, p & 31);
                    Rgba {
                        r: (r << 3 | r >> 2) as i32,
                        g: (g << 3 | g >> 2) as i32,
                        b: (b << 3 | b >> 2) as i32,
                        a: if p & 0x8000 != 0 { 255 } else { 0 },
                    }
                }
                _ => rgb565(p as u16),
            }
        };
        let put = |me: &mut Self, x: u32, y: u32, c: Option<Rgba>, z: Option<u16>| {
            let y = me.y_flip(i64::from(y), yflip);
            if x as usize >= BUF || !(0..BUF as i64).contains(&y) {
                return;
            }
            let i = y as usize * BUF + x as usize;
            if pipeline {
                if let Some(c) = c {
                    let depth = z.map_or(f64::from(me.r(reg::ZA_COLOR) as u16), f64::from);
                    me.pixel_out(i64::from(x), y, order(c), depth, 1.0, c.a);
                }
                return;
            }
            if let Some(c) = c {
                me.color[buf][i] = to565(order(c));
            }
            if let Some(z) = z {
                me.aux[i] = z;
            }
        };
        match format {
            0..=2 => {
                let (x, y) = ((word << 1) & 0x3FE, word >> 9 & 0x3FF);
                if mask & 0xFFFF != 0 {
                    put(self, x, y, Some(decode16(v & 0xFFFF)), None);
                }
                if mask & 0xFFFF_0000 != 0 {
                    put(self, x + 1, y, Some(decode16(v >> 16)), None);
                }
            }
            4 | 5 => {
                let (x, y) = (word & 0x3FF, word >> 10 & 0x3FF);
                let mut c = Rgba::from_argb(v);
                if format == 4 {
                    c.a = 255;
                }
                put(self, x, y, Some(c), None);
            }
            12..=14 => {
                let (x, y) = (word & 0x3FF, word >> 10 & 0x3FF);
                put(
                    self,
                    x,
                    y,
                    Some(decode16(v & 0xFFFF)),
                    Some((v >> 16) as u16),
                );
            }
            15 => {
                let (x, y) = ((word << 1) & 0x3FE, word >> 9 & 0x3FF);
                put(self, x, y, None, Some(v as u16));
                put(self, x + 1, y, None, Some((v >> 16) as u16));
            }
            _ => {}
        }
    }

    fn lfb_read(&self, o: u32) -> u32 {
        let mode = self.r(reg::LFB_MODE);
        let word = o >> 2;
        let (x, y) = (((word << 1) & 0x3FE) as usize, (word >> 9 & 0x3FF) as i64);
        let y = self.y_flip(y, mode & 1 << 13 != 0);
        if !(0..BUF as i64).contains(&y) {
            return 0;
        }
        let row = y as usize * BUF;
        let target = match mode >> 6 & 3 {
            0 => Target::Color(self.front),
            1 => Target::Color(self.back()),
            _ => Target::Aux,
        };
        let mut v = self.with_buffer(target, |src| {
            let get = |x: usize| u32::from(src.get(row + x).copied().unwrap_or(0));
            get(x) | get(x + 1) << 16
        });
        if mode & 1 << 15 != 0 {
            v = v.rotate_left(16);
        }
        if mode & 1 << 16 != 0 {
            v = v.swap_bytes();
        }
        v
    }
}

impl Tri {
    /// (Kept for symmetry with the setup unit: the TMU planes are S, T,
    /// W in that order already.)
    fn with_st_order(self) -> Tri {
        self
    }
}

/// The register a type 1 or 4 packet's index reaches and its chip mask
/// (bits 11-8 of the index; 0: all).
fn chips_of(i: usize) -> u32 {
    match (i >> 8) & 0xF {
        0 => 0xF,
        m => m as u32,
    }
}

/// Words in the packet at `at` (header included), `None` for one whose
/// header cannot be read.
pub(crate) fn packet_len(h: u32, fifo: &[u32], at: usize) -> Option<usize> {
    let _ = (fifo, at);
    Some(match h & 7 {
        0 => 1,
        1 => 1 + (h >> 16) as usize,
        2 => 1 + (h >> 3).count_ones() as usize,
        3 => {
            let n = (h >> 6 & 0xF) as usize;
            let mask = h >> 10 & 0xFFF;
            let packed = h & 1 << 28 != 0;
            let mut per = 2;
            if packed && mask & 3 != 0 {
                per += 1;
            } else {
                per += if mask & 1 != 0 { 3 } else { 0 } + if mask & 2 != 0 { 1 } else { 0 };
            }
            per += [4, 8, 0x10, 0x40]
                .iter()
                .filter(|&&b| mask & b != 0)
                .count();
            per += [0x20, 0x80].iter().filter(|&&b| mask & b != 0).count() * 2;
            1 + n * per
        }
        4 => 1 + (h >> 15 & 0x3FFF).count_ones() as usize,
        5 => 2 + (h >> 3 & 0x7_FFFF) as usize,
        _ => 1,
    })
}

/// A triangle's planes from three setup-unit vertices.
fn triangle_from_vertices(v: &[Vertex; 3], _mode: u32) -> Tri {
    let pts = [
        (f64::from(v[0].x), f64::from(v[0].y)),
        (f64::from(v[1].x), f64::from(v[1].y)),
        (f64::from(v[2].x), f64::from(v[2].y)),
    ];
    let (a, b, c) = (pts[0], pts[1], pts[2]);
    let det = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
    let plane = |f: &dyn Fn(&Vertex) -> f32| -> Plane {
        let (va, vb, vc) = (
            f64::from(f(&v[0])),
            f64::from(f(&v[1])),
            f64::from(f(&v[2])),
        );
        if det == 0.0 {
            return Plane {
                at: va,
                dx: 0.0,
                dy: 0.0,
            };
        }
        let dx = ((vb - va) * (c.1 - a.1) - (vc - va) * (b.1 - a.1)) / det;
        let dy = ((vc - va) * (b.0 - a.0) - (vb - va) * (c.0 - a.0)) / det;
        Plane { at: va, dx, dy }
    };
    Tri {
        v: pts,
        rgbaz: [
            plane(&|x| x.r),
            plane(&|x| x.g),
            plane(&|x| x.b),
            plane(&|x| x.z),
            plane(&|x| x.a),
        ],
        w: plane(&|x| x.wb),
        tmu: [
            [plane(&|x| x.s0), plane(&|x| x.t0), plane(&|x| x.w0)],
            [plane(&|x| x.s1), plane(&|x| x.t1), plane(&|x| x.w1)],
        ],
    }
}

/// The eight compare functions (never, <, ==, <=, >, !=, >=, always).
fn compare(f: u32, a: i32, b: i32) -> bool {
    match f {
        0 => false,
        1 => a < b,
        2 => a == b,
        3 => a <= b,
        4 => a > b,
        5 => a != b,
        6 => a >= b,
        _ => true,
    }
}

/// W as the chip's 16-bit depth float (4 bits of exponent, 12 of
/// mantissa) of the 16.32 fixed-point 1/W.
fn w_float(w: f64) -> u16 {
    let fixed = (w * 4_294_967_296.0) as i64;
    if !(0..1 << 32).contains(&fixed) {
        return 0;
    }
    let t = fixed as u32;
    if t & 0xFFFF_0000 == 0 {
        return 0xFFFF;
    }
    let exp = t.leading_zeros();
    (((exp << 12) | ((!t >> (19 - exp)) & 0xFFF)) + 1).min(0xFFFF) as u16
}

/// The TMU's texture level sizes: (width, height) of level `lod` from
/// `tLOD`'s aspect (bits 22-21) and which side is wider (bit 20).
fn level_size(lod_reg: u32, lod: u32, big: bool) -> (u32, u32) {
    let aspect = lod_reg >> 21 & 3;
    let top = if big { 2048u32 } else { 256 };
    let wide = (top >> lod).max(1);
    let narrow = (wide >> aspect).max(1);
    if lod_reg & 1 << 20 != 0 {
        (wide, narrow)
    } else {
        (narrow, wide)
    }
}

/// Where texel (`x`, `y`) of level `lod` is in a TMU's memory: the base
/// (`texBaseAddr` in 8-byte units) points at level 0, the levels follow
/// one another.
/// (Not yet wrapped at the memory's size.)
fn texel_addr(regs: &[u32], lod: u32, x: u32, y: u32, wide: bool) -> usize {
    let lod_reg = regs[reg::T_LOD - reg::TEXTURE_MODE];
    let bpp = if wide { 2 } else { 1 };
    let base = tex_base(regs[reg::TEX_BASE_ADDR - reg::TEXTURE_MODE], false);
    let mut offset = 0usize;
    for l in 0..lod {
        let (w, h) = level_size(lod_reg, l, false);
        offset += (w * h) as usize * bpp;
    }
    let (w, _) = level_size(lod_reg, lod, false);
    base + offset + (y * w + x) as usize * bpp
}

/// One combine unit (the FBI's or a TMU's layout of bits; `fcp` holds the
/// colour part at bits 8-16 and the alpha part at 17-25).
fn combine(fcp: u32, other: Rgba, local: Rgba, texel: Rgba, _tmu: bool) -> Rgba {
    let part =
        |zero: bool, sub: bool, msel: u32, rev: bool, add: u32, inv: bool, ch: fn(Rgba) -> i32| {
            let mut v = if zero { 0 } else { ch(other) };
            if sub {
                v -= ch(local);
            }
            let mut f = match msel {
                0 => 0,
                1 => ch(local),
                2 => other.a,
                3 => local.a,
                4 => texel.a,
                5 => ch(texel),
                _ => 0,
            };
            if !rev {
                f ^= 0xFF;
            }
            v = (v * (f + 1)) >> 8;
            v += match add {
                1 => ch(local),
                2 => local.a,
                _ => 0,
            };
            let v = v.clamp(0, 255);
            if inv {
                v ^ 0xFF
            } else {
                v
            }
        };
    let c = |ch: fn(Rgba) -> i32| {
        part(
            fcp >> 8 & 1 != 0,
            fcp >> 9 & 1 != 0,
            fcp >> 10 & 7,
            fcp >> 13 & 1 != 0,
            fcp >> 14 & 3,
            fcp >> 16 & 1 != 0,
            ch,
        )
    };
    let a = part(
        fcp >> 17 & 1 != 0,
        fcp >> 18 & 1 != 0,
        fcp >> 19 & 7,
        fcp >> 22 & 1 != 0,
        fcp >> 23 & 3,
        fcp >> 25 & 1 != 0,
        |c| c.a,
    );
    Rgba {
        r: c(|c| c.r),
        g: c(|c| c.g),
        b: c(|c| c.b),
        a,
    }
}

/// One part (a colour channel or alpha) of a VSA-100's extended combine
/// (`combineMode` bit 31, Glide 3's `gr*CombineExt`): `(A' + B') * C + D`,
/// where A' and B' are the inputs `combineMode` selects transformed by its
/// invert codes, and the unit's classic bits (`fbzColorPath` or
/// `textureMode`) still zero the first, add the second, pick C (reversed
/// or not) and D, and invert the output; then the output shift.
struct ExtPart {
    a: i32,
    a_code: u32,
    zero_a: bool,
    b: i32,
    b_code: u32,
    add_b: bool,
    c: i32,
    reverse: bool,
    d: i32,
    d_invert: bool,
    shift: u32,
    invert: bool,
}

impl ExtPart {
    fn eval(&self) -> i32 {
        // "Other" by its code: x, 0 - x, 1 - x, x - 1/2; "local" the same
        // but with 0 meaning 0 - x (its default subtracts, as the classic
        // unit's sub_clocal) and 1 x.
        let t = |x: i32, code: u32| match code {
            0 => x,
            1 => -x,
            2 => 255 - x,
            _ => x - 128,
        };
        let mut v = if self.zero_a {
            0
        } else {
            t(self.a, self.a_code)
        };
        if self.add_b {
            let code = if self.b_code < 2 {
                self.b_code ^ 1
            } else {
                self.b_code
            };
            v += t(self.b, code);
        }
        let f = if self.reverse { self.c } else { self.c ^ 0xFF };
        v = (v * ((f & 0xFF) + 1)) >> 8;
        v += if self.d_invert { 255 - self.d } else { self.d };
        v <<= self.shift.min(2);
        let v = v.clamp(0, 255);
        if self.invert {
            v ^ 0xFF
        } else {
            v
        }
    }
}

/// The FBI's extended combine (`combineMode`, `fbzColorPath`): its inputs
/// are the iterated colour, the texel, color0/color1; Z and W for alpha.
#[allow(clippy::too_many_arguments)] // The unit's inputs, as the chip has them.
fn fbi_combine_ext(
    cm: u32,
    fcp: u32,
    iter: Rgba,
    tex: Rgba,
    c0: Rgba,
    c1: Rgba,
    z: f64,
    w: f64,
) -> Rgba {
    let a_alpha = match cm >> 16 & 3 {
        0 => iter.a,
        1 => tex.a,
        2 => c1.a,
        _ => 0,
    };
    let b_alpha = match cm >> 18 & 7 {
        0 => iter.a,
        1 => c0.a,
        2 => (z as i64 >> 12 & 0xFF) as i32,
        3 => (w_float(w) >> 8) as i32,
        4 => tex.a,
        _ => 0,
    };
    let colour = |ch: fn(Rgba) -> i32| {
        let a = match cm & 7 {
            0 => ch(iter),
            1 => ch(tex),
            2 => ch(c1),
            4 => iter.a,
            5 => tex.a,
            6 => c1.a,
            _ => 0,
        };
        let b = match cm >> 3 & 7 {
            0 => ch(iter),
            1 => ch(c0),
            2 => ch(tex),
            3 => iter.a,
            4 => c0.a,
            5 => tex.a,
            _ => 0,
        };
        let c = match fcp >> 10 & 7 {
            1 => b,
            2 => a_alpha,
            3 => b_alpha,
            4 => tex.a,
            5 => ch(tex),
            7 => match cm >> 6 & 3 {
                0 => ch(iter),
                1 => ch(c1),
                2 => iter.a,
                _ => c1.a,
            },
            _ => 0,
        };
        let d = match fcp >> 14 & 3 {
            1 => b,
            2 => b_alpha,
            3 => ch(tex),
            _ => 0,
        };
        ExtPart {
            a,
            a_code: cm >> 9 & 3,
            zero_a: fcp >> 8 & 1 != 0,
            b,
            b_code: cm >> 11 & 3,
            add_b: fcp >> 9 & 1 != 0,
            c,
            reverse: fcp >> 13 & 1 != 0,
            d,
            d_invert: cm >> 13 & 1 != 0,
            shift: cm >> 14 & 3,
            invert: fcp >> 16 & 1 != 0,
        }
        .eval()
    };
    let alpha = ExtPart {
        a: a_alpha,
        a_code: cm >> 21 & 3,
        zero_a: fcp >> 17 & 1 != 0,
        b: b_alpha,
        b_code: cm >> 23 & 3,
        add_b: fcp >> 18 & 1 != 0,
        c: match fcp >> 19 & 7 {
            1 | 3 => b_alpha,
            2 => a_alpha,
            4 => tex.a,
            5 => iter.a,
            6 => c1.a,
            _ => 0,
        },
        reverse: fcp >> 22 & 1 != 0,
        d: match fcp >> 23 & 3 {
            1 | 2 => b_alpha,
            3 => tex.a,
            _ => 0,
        },
        d_invert: cm >> 25 & 1 != 0,
        shift: cm >> 26 & 3,
        invert: fcp >> 25 & 1 != 0,
    }
    .eval();
    Rgba {
        r: colour(|c| c.r),
        g: colour(|c| c.g),
        b: colour(|c| c.b),
        a: alpha,
    }
}

/// A VSA-100 TMU's extended combine (its `combineMode`, `textureMode`):
/// the inputs are its texel (local), what comes from upstream (other), the
/// iterated colour, and its chroma key and range as constant colours.
fn tmu_combine_ext(
    cm: u32,
    mode: u32,
    other: Rgba,
    local: Rgba,
    iter: Rgba,
    ck: Rgba,
    cr: Rgba,
) -> Rgba {
    let a_alpha = match cm >> 16 & 3 {
        0 => other.a,
        1 => local.a,
        2 => iter.a,
        _ => cr.a,
    };
    let b_alpha = match cm >> 18 & 3 {
        0 => local.a,
        1 => other.a,
        2 => iter.a,
        _ => ck.a,
    };
    let add = |c: bool, a: bool, b: i32, both: i32| match (c, a) {
        (true, false) => b,
        (false, true) => local.a,
        (true, true) => both,
        _ => 0,
    };
    let colour = |ch: fn(Rgba) -> i32| {
        let a = match cm & 7 {
            0 => ch(other),
            1 => other.a,
            2 => ch(local),
            3 => local.a,
            4 => ch(iter),
            5 => iter.a,
            6 => ch(cr),
            _ => cr.a,
        };
        let b = match cm >> 3 & 7 {
            0 => ch(local),
            1 => local.a,
            2 => ch(other),
            3 => other.a,
            4 => ch(iter),
            5 => iter.a,
            6 => ch(ck),
            _ => ck.a,
        };
        let c = match mode >> 14 & 7 {
            1 => b,
            2 => other.a,
            3 => local.a,
            6 | 7 => match cm >> 6 & 7 {
                0 => ch(local),
                2 => ch(other),
                4 => ch(iter),
                5 => iter.a,
                6 => ch(cr),
                7 => cr.a,
                _ => 0,
            },
            _ => 0,
        };
        ExtPart {
            a,
            a_code: cm >> 9 & 3,
            zero_a: mode >> 12 & 1 != 0,
            b,
            b_code: cm >> 11 & 3,
            add_b: mode >> 13 & 1 != 0,
            c,
            reverse: mode >> 17 & 1 != 0,
            d: add(mode >> 18 & 1 != 0, mode >> 19 & 1 != 0, b, ch(iter)),
            d_invert: cm >> 13 & 1 != 0,
            shift: cm >> 14 & 3,
            invert: mode >> 20 & 1 != 0,
        }
        .eval()
    };
    let alpha = ExtPart {
        a: a_alpha,
        a_code: cm >> 21 & 3,
        zero_a: mode >> 21 & 1 != 0,
        b: b_alpha,
        b_code: cm >> 23 & 3,
        add_b: mode >> 22 & 1 != 0,
        c: match mode >> 23 & 7 {
            1 => b_alpha,
            2 => other.a,
            3 => local.a,
            6 => iter.a,
            7 => cr.a,
            _ => 0,
        },
        reverse: mode >> 26 & 1 != 0,
        d: add(mode >> 27 & 1 != 0, mode >> 28 & 1 != 0, b_alpha, iter.a),
        d_invert: cm >> 25 & 1 != 0,
        shift: cm >> 26 & 3,
        invert: mode >> 29 & 1 != 0,
    }
    .eval();
    Rgba {
        r: colour(|c| c.r),
        g: colour(|c| c.g),
        b: colour(|c| c.b),
        a: alpha,
    }
}

/// A TMU's combine unit from its `textureMode` (bits 12-20 colour, 21-29
/// alpha): its "add" is two bits (clocal, alocal).
fn tmu_combine(mode: u32, other: Rgba, local: Rgba) -> Rgba {
    let part = |base: u32, ch: fn(Rgba) -> i32| {
        let zero = mode >> base & 1 != 0;
        let sub = mode >> (base + 1) & 1 != 0;
        let msel = mode >> (base + 2) & 7;
        let rev = mode >> (base + 5) & 1 != 0;
        let add_c = mode >> (base + 6) & 1 != 0;
        let add_a = mode >> (base + 7) & 1 != 0;
        let inv = mode >> (base + 8) & 1 != 0;
        let mut v = if zero { 0 } else { ch(other) };
        if sub {
            v -= ch(local);
        }
        let mut f = match msel {
            0 => 0,
            1 => ch(local),
            2 => other.a,
            3 => local.a,
            _ => 0,
        };
        if !rev {
            f ^= 0xFF;
        }
        v = (v * (f + 1)) >> 8;
        if add_c {
            v += ch(local);
        }
        if add_a {
            v += local.a;
        }
        let v = v.clamp(0, 255);
        if inv {
            v ^ 0xFF
        } else {
            v
        }
    };
    Rgba {
        r: part(12, |c| c.r),
        g: part(12, |c| c.g),
        b: part(12, |c| c.b),
        a: part(21, |c| c.a),
    }
}

/// Alpha blending by `alphaMode`'s factors (source bits 11-8 and alpha
/// 19-16, destination 15-12 and 23-20).
fn blend(mode: u32, s: Rgba, d: Rgba) -> Rgba {
    let factor = |f: u32, src: bool, ch_s: i32, ch_d: i32| -> i32 {
        match f {
            0 => 0,
            1 => s.a,
            2 => {
                if src {
                    ch_d
                } else {
                    ch_s
                }
            }
            3 => d.a,
            4 => 255,
            5 => 255 - s.a,
            6 => {
                if src {
                    255 - ch_d
                } else {
                    255 - ch_s
                }
            }
            7 => 255 - d.a,
            15 => {
                if src {
                    s.a.min(255 - d.a)
                } else {
                    ch_s
                }
            }
            _ => 0,
        }
    };
    let (sf, df) = (mode >> 8 & 0xF, mode >> 12 & 0xF);
    let (saf, daf) = (mode >> 16 & 0xF, mode >> 20 & 0xF);
    let ch = |cs: i32, cd: i32| {
        ((cs * (factor(sf, true, cs, cd) + 1)) >> 8) + ((cd * (factor(df, false, cs, cd) + 1)) >> 8)
    };
    let alpha = |cs: i32, cd: i32| {
        let f = |k: u32| match k {
            0 => 0,
            4 => 255,
            1 => s.a,
            3 => d.a,
            5 => 255 - s.a,
            7 => 255 - d.a,
            _ => 0,
        };
        ((cs * (f(saf) + 1)) >> 8) + ((cd * (f(daf) + 1)) >> 8)
    };
    Rgba {
        r: ch(s.r, d.r),
        g: ch(s.g, d.g),
        b: ch(s.b, d.b),
        a: alpha(s.a, d.a),
    }
    .clamp()
}

impl PciCard for Voodoo2 {
    fn config(&self) -> &PciFunction {
        &self.cfg
    }

    fn config_mut(&mut self) -> &mut PciFunction {
        &mut self.cfg
    }

    fn read(&mut self, bar: usize, off: u32) -> u32 {
        if bar != 0 {
            return 0;
        }
        match off {
            0..=0x3F_FFFF => {
                let v = self.read_reg((off >> 2 & 0xFF) as usize);
                self.note(off | 0x8000_0000, v);
                if off & 0x10_0000 != 0 {
                    v.swap_bytes()
                } else {
                    v
                }
            }
            0x40_0000..=0x7F_FFFF => self.lfb_read(off - 0x40_0000),
            _ => 0,
        }
    }

    fn write(&mut self, bar: usize, off: u32, le: u32, mask: u32, _ram: &mut [u8]) {
        if bar != 0 {
            return;
        }
        match off {
            0..=0x3F_FFFF => {
                if off & 0x20_0000 != 0 && self.fifo_enabled() {
                    self.fifo_write(((off & 0x1F_FFFF) >> 2) as usize, le);
                    return;
                }
                let mut v = le;
                if off & 0x10_0000 != 0 {
                    v = v.swap_bytes();
                }
                self.note(off, v);
                let i = (off >> 2 & 0xFF) as usize;
                // With the command FIFO on, Glide also writes the swap
                // command straight to the register before putting it in
                // the FIFO: that write only counts a swap pending (status
                // bits 30-28); the FIFO's copy swaps.
                if i == reg::SWAPBUFFER_CMD && self.fifo_enabled() {
                    self.swaps_pending = (self.swaps_pending + 1).min(7);
                    return;
                }
                let merged = (self.regs[i] & !mask) | (v & mask);
                let chips = match off >> 10 & 0xF {
                    0 => 0xF,
                    m => m,
                };
                self.write_reg(i, merged, chips);
            }
            0x40_0000..=0x7F_FFFF => self.lfb_write(off - 0x40_0000, le, mask),
            _ => self.tex_write(off - 0x80_0000, le),
        }
    }

    fn advance(&mut self, cycles: u32, _ram: &mut [u8]) {
        self.frame_pos += cycles;
        while self.frame_pos >= FRAME_CYCLES {
            self.frame_pos -= FRAME_CYCLES;
            self.frames += 1;
        }
    }

    fn irq(&self) -> bool {
        false
    }

    fn reset(&mut self) {
        // The texture memory fitted and the cable to a second board are
        // the card's, not its state.
        let (vsa, mb, paired) = (self.vsa, (self.tex_bytes() >> 20) as u32, self.paired());
        *self = Voodoo2::default();
        if !vsa {
            self.set_texture_memory(mb);
            self.set_paired(paired);
        }
    }
}

#[cfg(test)]
mod tests;
