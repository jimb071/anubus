//! The 3D and compositing backend: triangles and quads drawn into a
//! surface in a card's memory, with a viewport transform, a scissor,
//! up to two textures (ARGB8888, RGB565, ARGB1555 or A8, any size, not
//! only powers of two), nearest or bilinear filtering, clamped, repeated
//! or mirrored coordinates, a texture combiner per stage, an alpha test,
//! blending (premultiplied alpha included) and an optional depth buffer.
//!
//! It knows no chip: a card turns its registers and packets into a
//! [`State`] and [`Vertex`]es (the Radeon 7500's are in
//! `crate::radeon_3d`). Memory is the card's own, pixels little-endian as
//! the chips read them.
//!
//! Rasterisation samples pixel centres (x + 0.5, y + 0.5) and follows the
//! top-left rule, so two triangles sharing an edge draw each pixel of it
//! once. Colours, texture coordinates and depth are interpolated
//! perspective-correctly when the vertices carry a w other than 1.

/// A pixel format of a colour surface or a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    /// 32 bits, `AARRGGBB`.
    Argb8888,
    /// 32 bits, the alpha byte ignored (reads as opaque).
    Xrgb8888,
    /// 32 bits, `RRGGBBAA`: the Radeon's `RGBA8888` (format 7), alpha in
    /// the low byte.
    Rgba8888,
    /// 16 bits, `RRRRRGGGGGGBBBBB`.
    Rgb565,
    /// 16 bits, `ARRRRRGGGGGBBBBB`.
    Argb1555,
    /// 16 bits, `AAAARRRRGGGGBBBB`.
    Argb4444,
    /// 4:2:2 video, two pixels in four bytes U, Y0, V, Y1 (ATI's
    /// `YVYU422`, named most significant first): BT.601 video range, read
    /// as a texture only.
    Uyvy,
    /// 4:2:2 video, Y0, U, Y1, V in memory (ATI's `VYUY422`).
    Yuyv,
    /// 8 bits of alpha (the colour reads as black; as a target, the alpha
    /// is stored).
    A8,
    /// 8 bits of luminance (a grey colour, opaque).
    L8,
    /// S3TC blocks of 4x4 texels, read as a texture only: DXT1 (8 bytes a
    /// block: two RGB565 colours and 2 bits a texel; with the first colour
    /// not above the second, index 3 is clear black), DXT3 (16 bytes: 4
    /// bits of alpha a texel, then a DXT1 block of four colours) and DXT5
    /// (16 bytes: two alphas and 3 bits a texel between them, then the
    /// colours). A surface's pitch is the bytes of a row of blocks.
    Dxt1,
    Dxt3,
    Dxt5,
}

impl Format {
    pub fn bytes(self) -> usize {
        match self {
            Format::Argb8888 | Format::Xrgb8888 | Format::Rgba8888 => 4,
            Format::Rgb565 | Format::Argb1555 | Format::Argb4444 | Format::Uyvy | Format::Yuyv => 2,
            Format::A8 | Format::L8 => 1,
            // Not a size of a pixel: see `block_bytes`.
            Format::Dxt1 | Format::Dxt3 | Format::Dxt5 => 1,
        }
    }

    /// Bytes of a 4x4 block of a compressed format.
    pub fn block_bytes(self) -> Option<usize> {
        match self {
            Format::Dxt1 => Some(8),
            Format::Dxt3 | Format::Dxt5 => Some(16),
            _ => None,
        }
    }
}

/// Texel (x, y) (0 to 3) of an S3TC block.
fn s3tc(block: &[u8], format: Format, x: u32, y: u32) -> [f32; 4] {
    let texel = (y * 4 + x) as usize;
    let (alpha, colour) = match format {
        Format::Dxt1 => (None, block),
        Format::Dxt3 => {
            let a = block[texel / 2] >> (4 * (texel % 2)) & 0xF;
            (Some(f32::from(a) / 15.0), &block[8..])
        }
        _ => {
            let (a0, a1) = (f32::from(block[0]), f32::from(block[1]));
            let bits = block[2..8]
                .iter()
                .rev()
                .fold(0u64, |v, &b| v << 8 | u64::from(b));
            let k = (bits >> (3 * texel)) & 7;
            let a = match k {
                0 => a0,
                1 => a1,
                _ if a0 > a1 => ((8 - k) as f32 * a0 + (k - 1) as f32 * a1) / 7.0,
                6 => 0.0,
                7 => 255.0,
                _ => ((6 - k) as f32 * a0 + (k - 1) as f32 * a1) / 5.0,
            };
            (Some(a / 255.0), &block[8..])
        }
    };
    let (c0, c1) = (
        u16::from_le_bytes([colour[0], colour[1]]),
        u16::from_le_bytes([colour[2], colour[3]]),
    );
    let (p0, p1) = (
        unpack(u32::from(c0), Format::Rgb565),
        unpack(u32::from(c1), Format::Rgb565),
    );
    let index = colour[4 + y as usize] >> (2 * x) & 3;
    let mix = |a: f32, b: f32| [0, 1, 2].map(|k| p0[k] * a + p1[k] * b);
    // DXT1 with the first colour not above the second: three colours and
    // clear black. DXT3 and DXT5 always have four colours.
    let four = format != Format::Dxt1 || c0 > c1;
    let (rgb, clear) = match index {
        0 => ([p0[0], p0[1], p0[2]], false),
        1 => ([p1[0], p1[1], p1[2]], false),
        2 if four => (mix(2.0 / 3.0, 1.0 / 3.0), false),
        2 => (mix(0.5, 0.5), false),
        _ if four => (mix(1.0 / 3.0, 2.0 / 3.0), false),
        _ => ([0.0; 3], true),
    };
    let a = alpha.unwrap_or(if clear { 0.0 } else { 1.0 });
    [rgb[0], rgb[1], rgb[2], a]
}

/// A rectangle of pixels in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    /// Byte offset of pixel (0, 0).
    pub offset: usize,
    /// Bytes from one row to the next.
    pub pitch: usize,
    pub width: u32,
    pub height: u32,
    pub format: Format,
}

impl Surface {
    fn at(&self, x: u32, y: u32) -> usize {
        self.offset + y as usize * self.pitch + x as usize * self.format.bytes()
    }

    /// The colour at (x, y), RGBA from 0 to 1 (black where memory ends).
    pub fn read(&self, mem: &[u8], x: u32, y: u32) -> [f32; 4] {
        if let Some(n) = self.format.block_bytes() {
            let i = self.offset + (y / 4) as usize * self.pitch + (x / 4) as usize * n;
            return match mem.get(i..i + n) {
                Some(block) => s3tc(block, self.format, x % 4, y % 4),
                None => [0.0; 4],
            };
        }
        if matches!(self.format, Format::Uyvy | Format::Yuyv) {
            // The pair (x even, x odd) shares its U and V.
            let i = self.at(x & !1, y);
            let Some(b) = mem.get(i..i + 4) else {
                return [0.0; 4];
            };
            let (u, y0, v, y1) = if self.format == Format::Uyvy {
                (b[0], b[1], b[2], b[3])
            } else {
                (b[1], b[0], b[3], b[2])
            };
            return yuv(if x & 1 == 0 { y0 } else { y1 }, u, v);
        }
        let i = self.at(x, y);
        let n = self.format.bytes();
        let Some(b) = mem.get(i..i + n) else {
            return [0.0; 4];
        };
        let v = match n {
            4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            2 => u32::from(u16::from_le_bytes([b[0], b[1]])),
            _ => u32::from(b[0]),
        };
        unpack(v, self.format)
    }

    /// Store RGBA (0 to 1) at (x, y) (nothing for the video formats,
    /// which are only read).
    pub fn write(&self, mem: &mut [u8], x: u32, y: u32, c: [f32; 4]) {
        if matches!(self.format, Format::Uyvy | Format::Yuyv) || self.format.block_bytes().is_some()
        {
            return;
        }
        let i = self.at(x, y);
        let n = self.format.bytes();
        let v = pack(c, self.format);
        if let Some(b) = mem.get_mut(i..i + n) {
            b.copy_from_slice(&v.to_le_bytes()[..n]);
        }
    }
}

/// BT.601 video-range Y'CbCr (16-235 luma, 16-240 chroma) as RGBA,
/// opaque.
fn yuv(y: u8, u: u8, v: u8) -> [f32; 4] {
    let c = 1.164 * (f32::from(y) - 16.0);
    let (d, e) = (f32::from(u) - 128.0, f32::from(v) - 128.0);
    let k = |x: f32| (x / 255.0).clamp(0.0, 1.0);
    [
        k(c + 1.596 * e),
        k(c - 0.392 * d - 0.813 * e),
        k(c + 2.017 * d),
        1.0,
    ]
}

/// `v / (2^bits - 1)` for every `v` of `bits` bits: a table, since a
/// division a channel was most of a texel's read.
const fn units<const N: usize>() -> [f32; N] {
    let mut t = [0.0; N];
    let mut v = 0;
    while v < N {
        t[v] = v as f32 / (N - 1) as f32;
        v += 1;
    }
    t
}
const UNIT4: [f32; 16] = units();
const UNIT5: [f32; 32] = units();
const UNIT6: [f32; 64] = units();
const UNIT8: [f32; 256] = units();

fn unit(v: u32, bits: u32) -> f32 {
    let v = v as usize;
    match bits {
        8 => UNIT8[v & 0xFF],
        6 => UNIT6[v & 0x3F],
        5 => UNIT5[v & 0x1F],
        4 => UNIT4[v & 0xF],
        _ => v as f32 / ((1u32 << bits) - 1) as f32,
    }
}

fn quant(c: f32, bits: u32) -> u32 {
    let max = ((1u32 << bits) - 1) as f32;
    (c.clamp(0.0, 1.0) * max + 0.5) as u32
}

/// A stored pixel as RGBA from 0 to 1.
pub fn unpack(v: u32, f: Format) -> [f32; 4] {
    match f {
        Format::Argb8888 | Format::Xrgb8888 => [
            unit(v >> 16 & 0xFF, 8),
            unit(v >> 8 & 0xFF, 8),
            unit(v & 0xFF, 8),
            if f == Format::Argb8888 {
                unit(v >> 24, 8)
            } else {
                1.0
            },
        ],
        Format::Rgba8888 => [
            unit(v >> 24, 8),
            unit(v >> 16 & 0xFF, 8),
            unit(v >> 8 & 0xFF, 8),
            unit(v & 0xFF, 8),
        ],
        Format::Rgb565 => [
            unit(v >> 11 & 0x1F, 5),
            unit(v >> 5 & 0x3F, 6),
            unit(v & 0x1F, 5),
            1.0,
        ],
        Format::Argb1555 => [
            unit(v >> 10 & 0x1F, 5),
            unit(v >> 5 & 0x1F, 5),
            unit(v & 0x1F, 5),
            (v >> 15 & 1) as f32,
        ],
        Format::Argb4444 => [
            unit(v >> 8 & 0xF, 4),
            unit(v >> 4 & 0xF, 4),
            unit(v & 0xF, 4),
            unit(v >> 12 & 0xF, 4),
        ],
        // (Read through `Surface::read`, which takes the pair or the
        // block.)
        Format::Uyvy | Format::Yuyv | Format::Dxt1 | Format::Dxt3 | Format::Dxt5 => {
            [0.0, 0.0, 0.0, 1.0]
        }
        Format::A8 => [0.0, 0.0, 0.0, unit(v & 0xFF, 8)],
        Format::L8 => {
            let l = unit(v & 0xFF, 8);
            [l, l, l, 1.0]
        }
    }
}

/// RGBA from 0 to 1 as a stored pixel.
pub fn pack(c: [f32; 4], f: Format) -> u32 {
    match f {
        Format::Argb8888 | Format::Xrgb8888 => {
            let a = if f == Format::Argb8888 {
                quant(c[3], 8)
            } else {
                0xFF
            };
            a << 24 | quant(c[0], 8) << 16 | quant(c[1], 8) << 8 | quant(c[2], 8)
        }
        Format::Rgba8888 => {
            quant(c[0], 8) << 24 | quant(c[1], 8) << 16 | quant(c[2], 8) << 8 | quant(c[3], 8)
        }
        Format::Rgb565 => quant(c[0], 5) << 11 | quant(c[1], 6) << 5 | quant(c[2], 5),
        Format::Argb1555 => {
            u32::from(c[3] >= 0.5) << 15
                | quant(c[0], 5) << 10
                | quant(c[1], 5) << 5
                | quant(c[2], 5)
        }
        Format::Argb4444 => {
            quant(c[3], 4) << 12 | quant(c[0], 4) << 8 | quant(c[1], 4) << 4 | quant(c[2], 4)
        }
        Format::Uyvy | Format::Yuyv | Format::Dxt1 | Format::Dxt3 | Format::Dxt5 => 0,
        Format::A8 => quant(c[3], 8),
        Format::L8 => quant(0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2], 8),
    }
}

/// How a texture is sampled between texels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    Nearest,
    Bilinear,
}

/// What a coordinate outside 0..1 becomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

/// A texture: a surface and how it is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texture {
    pub surface: Surface,
    pub filter: Filter,
    pub wrap_s: Wrap,
    pub wrap_t: Wrap,
}

fn wrap_texel(i: i64, n: u32, w: Wrap) -> u32 {
    // Repeat across a power of two is a mask (the same as `rem_euclid`).
    if w == Wrap::Repeat && n.is_power_of_two() {
        return (i & i64::from(n - 1)) as u32;
    }
    let n = i64::from(n.max(1));
    (match w {
        Wrap::Clamp => i.clamp(0, n - 1),
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::Mirror => {
            let p = i.rem_euclid(2 * n);
            if p < n {
                p
            } else {
                2 * n - 1 - p
            }
        }
    }) as u32
}

/// `x.floor() as i64` without the library call baseline x86-64 makes of
/// `floor` (no SSE4.1): the same for every |x| below 2^31 (and for NaN, 0);
/// beyond, it stops at the `i32` limits, whose low bits a power-of-two
/// repeat keeps alike and a clamp takes to the same edge.
fn floor(x: f32) -> i64 {
    let t = x as i32;
    i64::from(if (t as f32) > x { t - 1 } else { t })
}

impl Texture {
    /// The colour at texture coordinates (s, t), 0 to 1 across the
    /// texture.
    pub fn sample(&self, mem: &[u8], s: f32, t: f32) -> [f32; 4] {
        let (w, h) = (self.surface.width, self.surface.height);
        let x = s * w as f32 - 0.5;
        let y = t * h as f32 - 0.5;
        let texel = |i: i64, j: i64| {
            self.surface.read(
                mem,
                wrap_texel(i, w, self.wrap_s),
                wrap_texel(j, h, self.wrap_t),
            )
        };
        match self.filter {
            Filter::Nearest => texel(floor(x + 0.5), floor(y + 0.5)),
            Filter::Bilinear => {
                let (i, j) = (floor(x), floor(y));
                let (fx, fy) = (x - i as f32, y - j as f32);
                let (i0, i1) = (
                    wrap_texel(i, w, self.wrap_s),
                    wrap_texel(i + 1, w, self.wrap_s),
                );
                let (j0, j1) = (
                    wrap_texel(j, h, self.wrap_t),
                    wrap_texel(j + 1, h, self.wrap_t),
                );
                let read = |x: u32, y: u32| self.surface.read(mem, x, y);
                let (a, b, c, d) = (read(i0, j0), read(i1, j0), read(i0, j1), read(i1, j1));
                let mut o = [0.0; 4];
                for k in 0..4 {
                    let top = a[k] + (b[k] - a[k]) * fx;
                    let bottom = c[k] + (d[k] - c[k]) * fx;
                    o[k] = top + (bottom - top) * fy;
                }
                o
            }
        }
    }
}

/// An input of a texture stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arg {
    /// The interpolated vertex colour.
    #[default]
    Diffuse,
    /// The interpolated second (specular) colour.
    Specular,
    /// Texture `n`'s sample.
    Texture(u8),
    /// The previous stage's result (the diffuse colour at stage 0).
    Previous,
    /// The stage's constant colour.
    Constant,
    Zero,
    One,
}

/// What a stage does with its inputs `a`, `b` and `c`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Op {
    /// `a`.
    #[default]
    Select,
    /// `a * b`.
    Modulate,
    /// `a + b`, saturated.
    Add,
    /// `a + b - 0.5`.
    AddSigned,
    /// `a - b`.
    Subtract,
    /// `a * c + b * (1 - c)` (`c` an alpha or colour).
    Lerp,
    /// `a * b + c`.
    MultiplyAdd,
    /// `a * b - c`.
    MultiplySubtract,
    /// `a * b + c - 0.5`.
    MultiplyAddSigned,
}

impl Op {
    /// How many of `a`, `b` and `c` the operation reads.
    fn inputs(self) -> usize {
        match self {
            Op::Select => 1,
            Op::Modulate | Op::Add | Op::AddSigned | Op::Subtract => 2,
            Op::Lerp | Op::MultiplyAdd | Op::MultiplySubtract | Op::MultiplyAddSigned => 3,
        }
    }
}

/// One input with its modifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    pub arg: Arg,
    /// Take 1 - the value.
    pub invert: bool,
    /// Use the alpha in every channel.
    pub alpha: bool,
}

impl Input {
    pub fn of(arg: Arg) -> Input {
        Input {
            arg,
            ..Input::default()
        }
    }
}

/// One half (colour or alpha) of a texture stage.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Combine {
    pub op: Op,
    pub a: Input,
    pub b: Input,
    pub c: Input,
    /// Multiply the result by 1, 2 or 4.
    pub scale: f32,
}

impl Combine {
    pub fn select(a: Arg) -> Combine {
        Combine {
            op: Op::Select,
            a: Input::of(a),
            scale: 1.0,
            ..Combine::default()
        }
    }

    pub fn modulate(a: Arg, b: Arg) -> Combine {
        Combine {
            op: Op::Modulate,
            a: Input::of(a),
            b: Input::of(b),
            scale: 1.0,
            ..Combine::default()
        }
    }
}

/// A texture stage: how its colour and alpha are made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub color: Combine,
    pub alpha: Combine,
    pub constant: [f32; 4],
}

impl Stage {
    /// The vertex colour as it is.
    pub fn diffuse() -> Stage {
        Stage {
            color: Combine::select(Arg::Diffuse),
            alpha: Combine::select(Arg::Diffuse),
            constant: [0.0; 4],
        }
    }

    /// Texture `n` times the previous colour (the usual textured draw).
    pub fn modulate_texture(n: u8) -> Stage {
        Stage {
            color: Combine::modulate(Arg::Texture(n), Arg::Previous),
            alpha: Combine::modulate(Arg::Texture(n), Arg::Previous),
            constant: [0.0; 4],
        }
    }

    /// Texture `n` alone (compositing a surface).
    pub fn texture(n: u8) -> Stage {
        Stage {
            color: Combine::select(Arg::Texture(n)),
            alpha: Combine::select(Arg::Texture(n)),
            constant: [0.0; 4],
        }
    }
}

/// A blend factor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Factor {
    Zero,
    #[default]
    One,
    SrcColor,
    OneMinusSrcColor,
    SrcAlpha,
    OneMinusSrcAlpha,
    DstAlpha,
    OneMinusDstAlpha,
    DstColor,
    OneMinusDstColor,
    /// min(src alpha, 1 - dst alpha) for colour, 1 for alpha.
    SrcAlphaSaturate,
}

/// How a fragment is combined with the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blend {
    pub src: Factor,
    pub dst: Factor,
}

impl Blend {
    /// Straight alpha: `src * a + dst * (1 - a)`.
    pub const ALPHA: Blend = Blend {
        src: Factor::SrcAlpha,
        dst: Factor::OneMinusSrcAlpha,
    };
    /// Premultiplied alpha: `src + dst * (1 - a)`, as Quartz composites.
    pub const PREMULTIPLIED: Blend = Blend {
        src: Factor::One,
        dst: Factor::OneMinusSrcAlpha,
    };
}

/// A comparison (depth and alpha tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compare {
    Never,
    Less,
    LessEqual,
    Equal,
    GreaterEqual,
    Greater,
    NotEqual,
    #[default]
    Always,
}

impl Compare {
    pub fn test<T: PartialOrd>(self, new: T, old: T) -> bool {
        match self {
            Compare::Never => false,
            Compare::Less => new < old,
            Compare::LessEqual => new <= old,
            Compare::Equal => new == old,
            Compare::GreaterEqual => new >= old,
            Compare::Greater => new > old,
            Compare::NotEqual => new != old,
            Compare::Always => true,
        }
    }
}

/// A depth buffer: 16 bits, or 24 of depth under 8 of stencil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depth {
    pub offset: usize,
    /// Bytes a row.
    pub pitch: usize,
    /// 16 or 32 bits a pixel.
    pub bits: u8,
    pub func: Compare,
    pub write: bool,
}

impl Depth {
    fn max(&self) -> u32 {
        if self.bits == 16 {
            0xFFFF
        } else {
            0xFF_FFFF
        }
    }

    fn at(&self, x: u32, y: u32) -> usize {
        self.offset + y as usize * self.pitch + x as usize * usize::from(self.bits / 8)
    }

    pub fn read(&self, mem: &[u8], x: u32, y: u32) -> u32 {
        let i = self.at(x, y);
        if self.bits == 16 {
            mem.get(i..i + 2)
                .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])))
        } else {
            mem.get(i..i + 4).map_or(0, |b| {
                u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & 0xFF_FFFF
            })
        }
    }

    pub fn write(&self, mem: &mut [u8], x: u32, y: u32, z: u32) {
        let i = self.at(x, y);
        if self.bits == 16 {
            if let Some(b) = mem.get_mut(i..i + 2) {
                b.copy_from_slice(&(z as u16).to_le_bytes());
            }
        } else if let Some(b) = mem.get_mut(i..i + 4) {
            // The stencil byte (the top one) is kept.
            let old = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            b.copy_from_slice(&((old & 0xFF00_0000) | (z & 0xFF_FFFF)).to_le_bytes());
        }
    }

    /// Fill a rectangle (exclusive bounds) with `z` (a clear).
    pub fn clear(&self, mem: &mut [u8], (x0, y0, x1, y1): (u32, u32, u32, u32), z: u32) {
        for y in y0..y1 {
            for x in x0..x1 {
                self.write(mem, x, y, z);
            }
        }
    }
}

/// The viewport transform: window = ndc * scale + offset, per axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub scale: [f32; 3],
    pub offset: [f32; 3],
}

impl Viewport {
    /// The usual mapping of -1..1 onto a `width` x `height` window, y up,
    /// depth 0..1.
    pub fn window(x: f32, y: f32, width: f32, height: f32) -> Viewport {
        Viewport {
            scale: [width / 2.0, -height / 2.0, 0.5],
            offset: [x + width / 2.0, y + height / 2.0, 0.5],
        }
    }
}

/// Everything a draw depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub target: Surface,
    /// None: the vertices are already in window coordinates (x, y in
    /// pixels, z from 0 to 1).
    pub viewport: Option<Viewport>,
    /// Divide x, y and z by w before the viewport (clip coordinates);
    /// false when the vertices carry window positions and w only for the
    /// perspective of their attributes.
    pub project: bool,
    /// Pixels drawn: x0, y0 inclusive to x1, y1 exclusive.
    pub scissor: (i32, i32, i32, i32),
    pub textures: [Option<Texture>; 2],
    /// Run in order; none means the diffuse colour as it is.
    pub stages: Vec<Stage>,
    /// None: the fragment replaces the target.
    pub blend: Option<Blend>,
    /// Fragments whose alpha fails `func` against the reference are
    /// dropped.
    pub alpha_test: Option<(Compare, f32)>,
    pub depth: Option<Depth>,
    /// Bits of the stored pixel that change (all ones: every bit).
    pub write_mask: u32,
    /// Draw only the triangles facing this way: Some(true) clockwise in
    /// window coordinates (y down), Some(false) anticlockwise.
    pub cull: Option<bool>,
    /// Flat shading: the colour of the last vertex everywhere.
    pub flat: bool,
}

impl State {
    /// Drawing into `target`, everything else off.
    pub fn new(target: Surface) -> State {
        State {
            target,
            viewport: None,
            project: true,
            scissor: (0, 0, target.width as i32, target.height as i32),
            textures: [None, None],
            stages: Vec::new(),
            blend: None,
            alpha_test: None,
            depth: None,
            write_mask: !0,
            cull: None,
            flat: false,
        }
    }
}

/// A vertex: position (x, y, z, w), diffuse and specular RGBA, two sets of
/// texture coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 4],
    pub color: [f32; 4],
    pub specular: [f32; 4],
    pub uv: [[f32; 2]; 2],
}

impl Vertex {
    /// A vertex at window position (x, y, z) with a colour.
    pub fn at(x: f32, y: f32, z: f32, color: [f32; 4]) -> Vertex {
        Vertex {
            pos: [x, y, z, 1.0],
            color,
            ..Vertex::default()
        }
    }

    pub fn uv(mut self, s: f32, t: f32) -> Vertex {
        self.uv[0] = [s, t];
        self
    }
}

/// What a draw did (for statistics and presentation).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub pixels: u64,
    /// The rows written, first and last + 1 (empty when none).
    pub rows: (u32, u32),
}

impl Drawn {
    fn add(&mut self, o: Drawn) {
        if o.pixels == 0 {
            return;
        }
        if self.pixels == 0 {
            self.rows = o.rows;
        } else {
            self.rows = (self.rows.0.min(o.rows.0), self.rows.1.max(o.rows.1));
        }
        self.pixels += o.pixels;
    }
}

/// A vertex in window coordinates, with 1/w for perspective.
#[derive(Clone, Copy)]
struct Win {
    x: f32,
    y: f32,
    z: f32,
    q: f32,
    v: Vertex,
}

fn to_window(s: &State, v: &Vertex) -> Win {
    let w = if v.pos[3] == 0.0 { 1.0 } else { v.pos[3] };
    let q = 1.0 / w;
    let (mut x, mut y, mut z) = (v.pos[0], v.pos[1], v.pos[2]);
    if s.project {
        (x, y, z) = (x * q, y * q, z * q);
    }
    if let Some(vp) = s.viewport {
        x = x * vp.scale[0] + vp.offset[0];
        y = y * vp.scale[1] + vp.offset[1];
        z = z * vp.scale[2] + vp.offset[2];
    }
    Win { x, y, z, q, v: *v }
}

fn factor(f: Factor, src: [f32; 4], dst: [f32; 4], k: usize) -> f32 {
    match f {
        Factor::Zero => 0.0,
        Factor::One => 1.0,
        Factor::SrcColor => src[k],
        Factor::OneMinusSrcColor => 1.0 - src[k],
        Factor::SrcAlpha => src[3],
        Factor::OneMinusSrcAlpha => 1.0 - src[3],
        Factor::DstAlpha => dst[3],
        Factor::OneMinusDstAlpha => 1.0 - dst[3],
        Factor::DstColor => dst[k],
        Factor::OneMinusDstColor => 1.0 - dst[k],
        Factor::SrcAlphaSaturate => {
            if k == 3 {
                1.0
            } else {
                src[3].min(1.0 - dst[3])
            }
        }
    }
}

/// The colour a fragment gets from the stages.
fn combine(
    s: &State,
    mem: &[u8],
    diffuse: [f32; 4],
    specular: [f32; 4],
    uv: [[f32; 2]; 2],
) -> [f32; 4] {
    if s.stages.is_empty() {
        return diffuse;
    }
    let mut samples: [Option<[f32; 4]>; 2] = [None, None];
    let mut prev = diffuse;
    for st in &s.stages {
        let mut get = |inp: Input| -> [f32; 4] {
            let mut c = match inp.arg {
                Arg::Diffuse => diffuse,
                Arg::Specular => specular,
                Arg::Previous => prev,
                Arg::Constant => st.constant,
                Arg::Zero => [0.0; 4],
                Arg::One => [1.0; 4],
                Arg::Texture(n) => {
                    let n = usize::from(n & 1);
                    *samples[n].get_or_insert_with(|| {
                        s.textures[n].map_or([1.0; 4], |t| t.sample(mem, uv[n][0], uv[n][1]))
                    })
                }
            };
            if inp.alpha {
                c = [c[3]; 4];
            }
            if inp.invert {
                c = c.map(|x| 1.0 - x);
            }
            c
        };
        // Only the inputs the operation reads (a sample is the cost).
        let mut inputs = |cm: &Combine| {
            let n = cm.op.inputs();
            let a = get(cm.a);
            let b = if n > 1 { get(cm.b) } else { [0.0; 4] };
            let c = if n > 2 { get(cm.c) } else { [0.0; 4] };
            (a, b, c)
        };
        let ca = inputs(&st.color);
        let aa = inputs(&st.alpha);
        let apply = |cm: &Combine, (a, b, c): ([f32; 4], [f32; 4], [f32; 4]), k: usize| {
            let v = match cm.op {
                Op::Select => a[k],
                Op::Modulate => a[k] * b[k],
                Op::Add => a[k] + b[k],
                Op::AddSigned => a[k] + b[k] - 0.5,
                Op::Subtract => a[k] - b[k],
                Op::Lerp => a[k] * c[k] + b[k] * (1.0 - c[k]),
                Op::MultiplyAdd => a[k] * b[k] + c[k],
                Op::MultiplySubtract => a[k] * b[k] - c[k],
                Op::MultiplyAddSigned => a[k] * b[k] + c[k] - 0.5,
            };
            let scale = if cm.scale == 0.0 { 1.0 } else { cm.scale };
            (v * scale).clamp(0.0, 1.0)
        };
        prev = [
            apply(&st.color, ca, 0),
            apply(&st.color, ca, 1),
            apply(&st.color, ca, 2),
            apply(&st.alpha, aa, 3),
        ];
    }
    prev
}

/// `a` and `b` mixed: `t` of the way from `a` to `b`, every attribute.
fn mix(a: &Vertex, b: &Vertex, t: f32) -> Vertex {
    let m = |x: [f32; 4], y: [f32; 4]| -> [f32; 4] {
        std::array::from_fn(|k| x[k] + (y[k] - x[k]) * t)
    };
    let m2 = |x: [f32; 2], y: [f32; 2]| -> [f32; 2] {
        [x[0] + (y[0] - x[0]) * t, x[1] + (y[1] - x[1]) * t]
    };
    Vertex {
        pos: m(a.pos, b.pos),
        color: m(a.color, b.color),
        specular: m(a.specular, b.specular),
        uv: [m2(a.uv[0], b.uv[0]), m2(a.uv[1], b.uv[1])],
    }
}

/// A triangle in clip coordinates cut to the near and far planes
/// (-w <= z <= w), as a convex polygon in the same winding (empty when
/// nothing is left).
fn clip(v: &[Vertex; 3]) -> Vec<Vertex> {
    let mut poly = v.to_vec();
    let planes: [fn(&Vertex) -> f32; 2] = [|p| p.pos[3] + p.pos[2], |p| p.pos[3] - p.pos[2]];
    for dist in planes {
        let mut out = Vec::with_capacity(poly.len() + 1);
        for (k, a) in poly.iter().enumerate() {
            let b = &poly[(k + 1) % poly.len()];
            let (da, db) = (dist(a), dist(b));
            if da >= 0.0 {
                out.push(*a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                out.push(mix(a, b, da / (da - db)));
            }
        }
        poly = out;
        if poly.len() < 3 {
            return Vec::new();
        }
    }
    poly
}

/// Draw one triangle. Vertices in clip coordinates (projected, with a
/// viewport) are first cut to the near and far planes, as the chips do:
/// a triangle reaching behind the eye would otherwise come out inverted
/// across the screen with depths below 0 (Quake III Arena's walls under
/// Mac OS 9 covered the screen and its depth buffer so).
pub fn triangle(mem: &mut [u8], s: &State, v: &[Vertex; 3]) -> Drawn {
    let outside = |p: &Vertex| p.pos[3] + p.pos[2] < 0.0 || p.pos[3] - p.pos[2] < 0.0;
    if s.project && s.viewport.is_some() && v.iter().any(outside) {
        let poly = clip(v);
        let mut d = Drawn::default();
        for k in 1..poly.len().saturating_sub(1) {
            d.add(raster(mem, s, &[poly[0], poly[k], poly[k + 1]]));
        }
        return d;
    }
    raster(mem, s, v)
}

/// A triangle put in the window: its corners clockwise (y down), twice
/// its area, the pixels it may cover (`x0, y0, x1, y1`, ends exclusive:
/// its box within the scissor and the target), and the vertex flat
/// shading takes its colour from.
struct Placed {
    a: Win,
    b: Win,
    c: Win,
    area: f32,
    bounds: (i32, i32, i32, i32),
    last: Vertex,
}

/// `v` in the window, unless it has no area, is culled or covers no pixel
/// of the scissor and the target.
fn place(s: &State, v: &[Vertex; 3]) -> Option<Placed> {
    let w = [
        to_window(s, &v[0]),
        to_window(s, &v[1]),
        to_window(s, &v[2]),
    ];
    // Twice the signed area: positive when clockwise with y down.
    let area = (w[1].x - w[0].x) * (w[2].y - w[0].y) - (w[2].x - w[0].x) * (w[1].y - w[0].y);
    if area == 0.0 || !area.is_finite() {
        return None;
    }
    if let Some(cw) = s.cull {
        if (area > 0.0) != cw {
            return None;
        }
    }
    // Orient the edges so that the inside is where all three are >= 0.
    let (a, b, c) = if area > 0.0 {
        (w[0], w[1], w[2])
    } else {
        (w[0], w[2], w[1])
    };
    let t = &s.target;
    let (sx0, sy0, sx1, sy1) = s.scissor;
    let x0 = (a.x.min(b.x).min(c.x).floor() as i32).max(sx0).max(0);
    let y0 = (a.y.min(b.y).min(c.y).floor() as i32).max(sy0).max(0);
    let x1 = (a.x.max(b.x).max(c.x).ceil() as i32 + 1)
        .min(sx1)
        .min(t.width as i32);
    let y1 = (a.y.max(b.y).max(c.y).ceil() as i32 + 1)
        .min(sy1)
        .min(t.height as i32);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some(Placed {
        a,
        b,
        c,
        area: area.abs(),
        bounds: (x0, y0, x1, y1),
        last: w[2].v,
    })
}

/// A corner of a triangle in the window, as a GPU draws it: `pos` is x
/// and y in pixels, z (0 to 1 is the depth range) and q (1/w, for
/// perspective-correct attributes); the attributes as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WinVertex {
    pub pos: [f32; 4],
    pub color: [f32; 4],
    pub specular: [f32; 4],
    pub uv: [[f32; 2]; 2],
}

/// A triangle ready for a GPU: what [`triangle`] would draw, after the
/// cut to the near and far planes, culling and flat shading, with the
/// pixels it may cover (`x0, y0, x1, y1`, ends exclusive).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WinTriangle {
    pub v: [WinVertex; 3],
    pub bounds: [i32; 4],
}

/// The triangles [`triangle`] would draw for `v`, in the window, added to
/// `out` (none when it is culled or covers nothing).
pub fn window_triangles(s: &State, v: &[Vertex; 3], out: &mut Vec<WinTriangle>) {
    let mut add = |t: &[Vertex; 3]| {
        let Some(p) = place(s, t) else {
            return;
        };
        let corner = |w: &Win| {
            let (color, specular) = if s.flat {
                (p.last.color, p.last.specular)
            } else {
                (w.v.color, w.v.specular)
            };
            WinVertex {
                pos: [w.x, w.y, w.z, w.q],
                color,
                specular,
                uv: w.v.uv,
            }
        };
        let (x0, y0, x1, y1) = p.bounds;
        out.push(WinTriangle {
            v: [corner(&p.a), corner(&p.b), corner(&p.c)],
            bounds: [x0, y0, x1, y1],
        });
    };
    let outside = |p: &Vertex| p.pos[3] + p.pos[2] < 0.0 || p.pos[3] - p.pos[2] < 0.0;
    if s.project && s.viewport.is_some() && v.iter().any(outside) {
        let poly = clip(v);
        for k in 1..poly.len().saturating_sub(1) {
            add(&[poly[0], poly[k], poly[k + 1]]);
        }
        return;
    }
    add(v);
}

/// Draw one triangle as it is.
fn raster(mem: &mut [u8], s: &State, v: &[Vertex; 3]) -> Drawn {
    let Some(Placed {
        a,
        b,
        c,
        area,
        bounds: (x0, y0, x1, y1),
        last,
    }) = place(s, v)
    else {
        return Drawn::default();
    };
    // Edge e(p) = (to - from) x (p - from), positive inside once the
    // triangle is put clockwise (y down); a pixel exactly on an edge is
    // inside only on a top or left edge.
    let edge = |from: Win, to: Win| {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let top_left = (dy == 0.0 && dx > 0.0) || dy < 0.0;
        move |px: f32, py: f32| -> (f32, bool) {
            let e = (py - from.y) * dx - (px - from.x) * dy;
            (e, e > 0.0 || (e == 0.0 && top_left))
        }
    };
    // Weights of a, b, c at a point: the edges opposite each.
    let e_a = edge(b, c);
    let e_b = edge(c, a);
    let e_c = edge(a, b);
    let perspective = a.q != 1.0 || b.q != 1.0 || c.q != 1.0;
    let mut drawn = Drawn::default();
    let edges = [(b, c), (c, a), (a, b)];
    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        let mut row = 0u64;
        let (lo, hi) = row_span(&edges, fy, x0, x1);
        // Each edge's test is monotonic along the row (float rounding
        // keeps the order), so the covered pixels are one run: once in,
        // the first pixel out ends it.
        let mut inside = false;
        for px in lo..hi {
            let fx = px as f32 + 0.5;
            let ((wa, ia), (wb, ib), (wc, ic)) = (e_a(fx, fy), e_b(fx, fy), e_c(fx, fy));
            if !(ia && ib && ic) {
                if inside {
                    break;
                }
                continue;
            }
            inside = true;
            let (la, lb, lc) = (wa / area, wb / area, wc / area);
            let z = la * a.z + lb * b.z + lc * c.z;
            // Perspective-correct weights for the attributes (the area
            // divides out).
            let (pa, pb, pc) = if perspective {
                let (qa, qb, qc) = (wa * a.q, wb * b.q, wc * c.q);
                let r = 1.0 / (qa + qb + qc);
                (qa * r, qb * r, qc * r)
            } else {
                (la, lb, lc)
            };
            let lerp4 = |f: fn(&Vertex) -> [f32; 4]| {
                let (x, y, z) = (f(&a.v), f(&b.v), f(&c.v));
                [0, 1, 2, 3].map(|k| pa * x[k] + pb * y[k] + pc * z[k])
            };
            if let Some(d) = s.depth {
                let zi = (z.clamp(0.0, 1.0) * d.max() as f32) as u32;
                if !d.func.test(zi, d.read(mem, px as u32, py as u32)) {
                    continue;
                }
                if d.write {
                    d.write(mem, px as u32, py as u32, zi);
                }
            }
            let diffuse = if s.flat {
                last.color
            } else {
                lerp4(|v| v.color)
            };
            let specular = if s.flat {
                last.specular
            } else {
                lerp4(|v| v.specular)
            };
            let uv = [0, 1]
                .map(|n| [0, 1].map(|k| pa * a.v.uv[n][k] + pb * b.v.uv[n][k] + pc * c.v.uv[n][k]));
            let src = combine(s, mem, diffuse, specular, uv);
            if let Some((func, reference)) = s.alpha_test {
                if !func.test(src[3], reference) {
                    continue;
                }
            }
            store(mem, s, px as u32, py as u32, src);
            row += 1;
        }
        if row > 0 {
            drawn.add(Drawn {
                pixels: row,
                rows: (py as u32, py as u32 + 1),
            });
        }
    }
    drawn
}

/// The pixels of row `fy` (centres) worth testing against the edges
/// (`from`, `to`, inside on the right, as in `raster`): `x0..x1` cut to
/// where each slanted edge crosses the row, a pixel wider on each side.
/// A cut is kept only when the pixel beyond it is out by that edge's own
/// test, so no covered pixel is ever left out.
fn row_span(edges: &[(Win, Win); 3], fy: f32, x0: i32, x1: i32) -> (i32, i32) {
    let (mut lo, mut hi) = (x0, x1);
    for &(from, to) in edges {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        if dy == 0.0 {
            continue;
        }
        let top_left = dy < 0.0;
        let out = |px: i32| {
            let e = (fy - from.y) * dx - (px as f32 + 0.5 - from.x) * dy;
            !(e > 0.0 || (e == 0.0 && top_left))
        };
        let cross = from.x + (fy - from.y) * dx / dy - 0.5;
        if !cross.is_finite() || cross.abs() > 1.0e6 {
            continue;
        }
        let at = cross.floor() as i32;
        if dy < 0.0 {
            // Inside to the right of the crossing.
            let cut = at - 1;
            if cut > lo && out(cut - 1) {
                lo = cut;
            }
        } else {
            let cut = at + 2;
            if cut < hi && out(cut) {
                hi = cut;
            }
        }
    }
    (lo, hi.max(lo))
}

/// Blend `src` with the target at (x, y) and store it under the write
/// mask.
fn store(mem: &mut [u8], s: &State, x: u32, y: u32, src: [f32; 4]) {
    let t = &s.target;
    let out = match s.blend {
        None => src,
        Some(b) => {
            let dst = t.read(mem, x, y);
            [0, 1, 2, 3].map(|k| {
                (src[k] * factor(b.src, src, dst, k) + dst[k] * factor(b.dst, src, dst, k))
                    .clamp(0.0, 1.0)
            })
        }
    };
    if s.write_mask == !0 {
        t.write(mem, x, y, out);
        return;
    }
    let n = t.format.bytes();
    let i = t.at(x, y);
    let Some(b) = mem.get_mut(i..i + n) else {
        return;
    };
    let mut old = [0u8; 4];
    old[..n].copy_from_slice(b);
    let old = u32::from_le_bytes(old);
    let v = (pack(out, t.format) & s.write_mask) | (old & !s.write_mask);
    b.copy_from_slice(&v.to_le_bytes()[..n]);
}

/// Draw a quad: (v0, v1, v2) and (v0, v2, v3).
pub fn quad(mem: &mut [u8], s: &State, v: &[Vertex; 4]) -> Drawn {
    let mut d = triangle(mem, s, &[v[0], v[1], v[2]]);
    d.add(triangle(mem, s, &[v[0], v[2], v[3]]));
    d
}

/// Copy `src` (a rectangle of a surface, x, y, w, h) onto the target at
/// (x, y), scaled to `w` x `h`, through the state's blend: the
/// compositing a window server does. Texture 0, its filter and wrapping
/// are the state's; the stage samples it alone.
pub fn composite(
    mem: &mut [u8],
    s: &State,
    src: Texture,
    (sx, sy, sw, sh): (f32, f32, f32, f32),
    (dx, dy, dw, dh): (f32, f32, f32, f32),
) -> Drawn {
    let mut st = s.clone();
    st.viewport = None;
    st.textures[0] = Some(src);
    st.stages = vec![Stage::texture(0)];
    let (tw, th) = (src.surface.width as f32, src.surface.height as f32);
    let (s0, t0, s1, t1) = (sx / tw, sy / th, (sx + sw) / tw, (sy + sh) / th);
    let white = [1.0; 4];
    quad(
        mem,
        &st,
        &[
            Vertex::at(dx, dy, 0.0, white).uv(s0, t0),
            Vertex::at(dx + dw, dy, 0.0, white).uv(s1, t0),
            Vertex::at(dx + dw, dy + dh, 0.0, white).uv(s1, t1),
            Vertex::at(dx, dy + dh, 0.0, white).uv(s0, t1),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 16;

    fn target(format: Format) -> Surface {
        Surface {
            offset: 0,
            pitch: W as usize * format.bytes(),
            width: W,
            height: W,
            format,
        }
    }

    fn px(mem: &[u8], s: &Surface, x: u32, y: u32) -> u32 {
        pack(s.read(mem, x, y), s.format)
    }

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    /// Two triangles sharing a diagonal cover a rectangle exactly once:
    /// the top-left rule draws the shared edge's pixels in one of them.
    #[test]
    fn a_quad_covers_its_pixels_once() {
        let t = target(Format::Argb8888);
        let mut mem = vec![0u8; 4 * 16 * 16];
        let mut s = State::new(t);
        s.blend = Some(Blend {
            src: Factor::One,
            dst: Factor::One,
        });
        let c = [0.25, 0.0, 0.0, 0.0];
        let d = quad(
            &mut mem,
            &s,
            &[
                Vertex::at(2.0, 2.0, 0.0, c),
                Vertex::at(10.0, 2.0, 0.0, c),
                Vertex::at(10.0, 8.0, 0.0, c),
                Vertex::at(2.0, 8.0, 0.0, c),
            ],
        );
        assert_eq!(d.pixels, 8 * 6);
        assert_eq!(d.rows, (2, 8));
        for y in 0..16 {
            for x in 0..16 {
                let inside = (2..10).contains(&x) && (2..8).contains(&y);
                let want = if inside { 0x40_0000 } else { 0 };
                assert_eq!(px(&mem, &t, x, y), want, "({x}, {y})");
            }
        }
    }

    /// Each row is scanned only across the span its edges allow
    /// (`row_span`), ending at the first pixel out: thin, steep, large
    /// and off-target triangles cover exactly the pixels the edge test
    /// over their whole bounding box gives.
    #[test]
    fn row_spans_leave_out_no_covered_pixel() {
        let n = 64u32;
        let t = Surface {
            offset: 0,
            pitch: 4 * n as usize,
            width: n,
            height: n,
            format: Format::Argb8888,
        };
        let mut seed = 0x2545_F491u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 2000) as f32 / 10.0 - 68.0
        };
        for k in 0..3000 {
            let p: [(f32, f32); 3] = std::array::from_fn(|_| (next(), next()));
            // Every fourth triangle a sliver: one corner next to another.
            let p = if k % 4 == 0 {
                [p[0], p[1], (p[0].0 + 0.3, p[0].1 + 40.0)]
            } else {
                p
            };
            let mut mem = vec![0u8; 4 * (n * n) as usize];
            let v = p.map(|(x, y)| Vertex::at(x, y, 0.0, [1.0; 4]));
            let d = triangle(&mut mem, &State::new(t), &v);
            // The edge test of `raster`, over every pixel.
            let area =
                (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
            let (a, b, c) = if area > 0.0 {
                (p[0], p[1], p[2])
            } else {
                (p[0], p[2], p[1])
            };
            let inside = |from: (f32, f32), to: (f32, f32), x: f32, y: f32| {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let top_left = (dy == 0.0 && dx > 0.0) || dy < 0.0;
                let e = (y - from.1) * dx - (x - from.0) * dy;
                e > 0.0 || (e == 0.0 && top_left)
            };
            let mut want = 0;
            for y in 0..n {
                for x in 0..n {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let covered = area != 0.0
                        && inside(b, c, fx, fy)
                        && inside(c, a, fx, fy)
                        && inside(a, b, fx, fy);
                    want += u64::from(covered);
                    let drawn = px(&mem, &t, x, y) != 0;
                    assert_eq!(drawn, covered, "triangle {k} {p:?} at ({x}, {y})");
                }
            }
            assert_eq!(d.pixels, want, "triangle {k}");
        }
    }

    /// The scissor and the target's edges clip; culling drops the back
    /// faces; the viewport maps -1..1 onto the window, y up.
    #[test]
    fn scissor_culling_and_the_viewport() {
        let t = target(Format::Rgb565);
        let mut mem = vec![0u8; 2 * 16 * 16];
        let mut s = State::new(t);
        s.scissor = (4, 4, 8, 8);
        let tri = [
            Vertex::at(-5.0, -5.0, 0.0, RED),
            Vertex::at(30.0, -5.0, 0.0, RED),
            Vertex::at(-5.0, 30.0, 0.0, RED),
        ];
        assert_eq!(triangle(&mut mem, &s, &tri).pixels, 16);
        assert_eq!(px(&mem, &t, 4, 4), 0xF800);
        assert_eq!(px(&mem, &t, 3, 4), 0);
        s.cull = Some(false);
        assert_eq!(
            triangle(&mut mem, &s, &tri).pixels,
            0,
            "clockwise is culled"
        );
        // The viewport: the lower left quarter of NDC is the bottom left
        // of the window.
        let mut mem = vec![0u8; 2 * 16 * 16];
        let mut s = State::new(t);
        s.viewport = Some(Viewport::window(0.0, 0.0, 16.0, 16.0));
        let q = |x: f32, y: f32| Vertex::at(x, y, 0.0, BLUE);
        quad(
            &mut mem,
            &s,
            &[q(-1.0, -1.0), q(0.0, -1.0), q(0.0, 0.0), q(-1.0, 0.0)],
        );
        assert_eq!(px(&mem, &t, 0, 15), 0x001F);
        assert_eq!(px(&mem, &t, 7, 8), 0x001F);
        assert_eq!(px(&mem, &t, 8, 8), 0);
        assert_eq!(px(&mem, &t, 7, 7), 0);
    }

    /// A 3x2 texture (not a power of two) in each format, nearest: each
    /// texel lands on its share of a 6x4 quad; bilinear halfway between
    /// two texels is their mean; wrap and clamp outside 0..1.
    /// 4:2:2 video textures: a pair of pixels shares U and V; white,
    /// black and a saturated red in BT.601 video range.
    #[test]
    fn yuv_pairs_read_as_rgb() {
        let s = |format| Surface {
            offset: 0,
            pitch: 8,
            width: 4,
            height: 1,
            format,
        };
        // U, Y0, V, Y1: white then black; then red (Y 81, U 90, V 240).
        let mem = [128, 235, 128, 16, 90, 81, 240, 81];
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.02);
        assert!(near(s(Format::Uyvy).read(&mem, 0, 0), [1.0; 4]));
        assert!(near(s(Format::Uyvy).read(&mem, 1, 0), [0.0, 0.0, 0.0, 1.0]));
        assert!(near(s(Format::Uyvy).read(&mem, 3, 0), [1.0, 0.0, 0.0, 1.0]));
        // Y0, U, Y1, V: the same pixels.
        let mem = [235, 128, 16, 128, 81, 90, 81, 240];
        assert!(near(s(Format::Yuyv).read(&mem, 0, 0), [1.0; 4]));
        assert!(near(s(Format::Yuyv).read(&mem, 2, 0), [1.0, 0.0, 0.0, 1.0]));
    }

    /// ARGB4444 keeps alpha in the top four bits, then red, green, blue.
    #[test]
    fn argb4444_packs_alpha_first() {
        assert_eq!(pack([1.0, 0.0, 0.0, 0.0], Format::Argb4444), 0x0F00);
        assert_eq!(pack([0.0, 0.0, 1.0, 1.0], Format::Argb4444), 0xF00F);
        assert_eq!(
            unpack(0x8F40, Format::Argb4444),
            [1.0, 4.0 / 15.0, 0.0, 8.0 / 15.0]
        );
    }

    /// RGBA8888 keeps alpha in the low byte, red at the top.
    #[test]
    fn rgba8888_packs_alpha_last() {
        assert_eq!(pack([1.0, 0.0, 0.0, 0.0], Format::Rgba8888), 0xFF00_0000);
        assert_eq!(pack([0.0, 0.0, 1.0, 1.0], Format::Rgba8888), 0x0000_FFFF);
        assert_eq!(
            unpack(0x00FF_0080, Format::Rgba8888),
            [0.0, 1.0, 0.0, 128.0 / 255.0]
        );
    }

    /// S3TC blocks: DXT1 with four colours and with three and clear black,
    /// DXT3's four bits of alpha, DXT5's interpolated alpha.
    #[test]
    fn s3tc_blocks_are_read_texel_by_texel() {
        let near = |a: [f32; 4], b: [f32; 4]| (0..4).all(|k| (a[k] - b[k]).abs() < 0.01);
        let surface = |format: Format| Surface {
            offset: 0,
            pitch: 2 * format.block_bytes().unwrap(),
            width: 8,
            height: 4,
            format,
        };
        // Red (F800) above blue (001F): four colours. Row 0 holds indices
        // 0, 1, 2, 3; the second block is all colour 1.
        let mut mem = vec![0x00, 0xF8, 0x1F, 0x00, 0b1110_0100, 0, 0, 0];
        mem.extend_from_slice(&[0x00, 0xF8, 0x1F, 0x00, 0x55, 0x55, 0x55, 0x55]);
        let s = surface(Format::Dxt1);
        assert!(near(s.read(&mem, 0, 0), [1.0, 0.0, 0.0, 1.0]));
        assert!(near(s.read(&mem, 1, 0), [0.0, 0.0, 1.0, 1.0]));
        assert!(near(s.read(&mem, 2, 0), [2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0]));
        assert!(near(s.read(&mem, 3, 0), [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0]));
        assert!(near(s.read(&mem, 5, 3), [0.0, 0.0, 1.0, 1.0]), "block 2");
        // Blue first: three colours, index 3 clear.
        let mem = [0x1F, 0x00, 0x00, 0xF8, 0b1110_0100, 0, 0, 0];
        assert!(near(s.read(&mem, 2, 0), [0.5, 0.0, 0.5, 1.0]));
        assert!(near(s.read(&mem, 3, 0), [0.0; 4]));
        // DXT3: alpha nibbles F, 0, 8 for the first three texels.
        let mut mem = vec![0x0F, 0x08, 0, 0, 0, 0, 0, 0];
        mem.extend_from_slice(&[0x1F, 0x00, 0x00, 0xF8, 0, 0, 0, 0]);
        let s = surface(Format::Dxt3);
        assert!(near(s.read(&mem, 0, 0), [0.0, 0.0, 1.0, 1.0]));
        assert!(near(s.read(&mem, 1, 0), [0.0, 0.0, 1.0, 0.0]));
        assert!(near(s.read(&mem, 2, 0), [0.0, 0.0, 1.0, 8.0 / 15.0]));
        // DXT5: alphas 255 and 0, indices 0, 1, 2 (6/7 of the first).
        let mut mem = vec![0xFF, 0x00, 0b1000_1000, 0, 0, 0, 0, 0];
        mem.extend_from_slice(&[0x00, 0xF8, 0x1F, 0x00, 0, 0, 0, 0]);
        let s = surface(Format::Dxt5);
        assert!(near(s.read(&mem, 0, 0), [1.0, 0.0, 0.0, 1.0]));
        assert!(near(s.read(&mem, 1, 0), [1.0, 0.0, 0.0, 0.0]));
        assert!(near(s.read(&mem, 2, 0), [1.0, 0.0, 0.0, 6.0 / 7.0]));
        // Past the end of memory: clear.
        assert_eq!(s.read(&mem, 4, 0), [0.0; 4]);
    }

    #[test]
    fn textures_in_every_format_and_filter() {
        for format in [
            Format::Argb8888,
            Format::Rgba8888,
            Format::Rgb565,
            Format::Argb1555,
            Format::Argb4444,
            Format::A8,
        ] {
            let tex = Surface {
                offset: 0x400,
                pitch: 3 * format.bytes(),
                width: 3,
                height: 2,
                format,
            };
            let mut mem = vec![0u8; 0x800];
            let colours = [
                RED,
                BLUE,
                [0.0, 1.0, 0.0, 1.0],
                [1.0; 4],
                [0.0, 0.0, 0.0, 1.0],
                [1.0, 1.0, 0.0, 0.0],
            ];
            for (k, c) in colours.iter().enumerate() {
                tex.write(&mut mem, k as u32 % 3, k as u32 / 3, *c);
            }
            let t = target(Format::Argb8888);
            let mut s = State::new(t);
            s.textures[0] = Some(Texture {
                surface: tex,
                filter: Filter::Nearest,
                wrap_s: Wrap::Repeat,
                wrap_t: Wrap::Clamp,
            });
            s.stages = vec![Stage::texture(0)];
            let v = |x: f32, y: f32, u: f32, w: f32| Vertex::at(x, y, 0.0, [1.0; 4]).uv(u, w);
            quad(
                &mut mem,
                &s,
                &[
                    v(0.0, 0.0, 0.0, 0.0),
                    v(6.0, 0.0, 1.0, 0.0),
                    v(6.0, 4.0, 1.0, 1.0),
                    v(0.0, 4.0, 0.0, 1.0),
                ],
            );
            for (k, c) in colours.iter().enumerate() {
                let want = pack(unpack(pack(*c, format), format), Format::Argb8888);
                let (x, y) = (2 * (k as u32 % 3), 2 * (k as u32 / 3));
                assert_eq!(px(&mem, &t, x + 1, y + 1), want, "{format:?} texel {k}");
            }
            // Repeat in s: 1..2 shows the texture again.
            quad(
                &mut mem,
                &s,
                &[
                    v(8.0, 0.0, 1.0, 0.0),
                    v(14.0, 0.0, 2.0, 0.0),
                    v(14.0, 4.0, 2.0, 1.0),
                    v(8.0, 4.0, 1.0, 1.0),
                ],
            );
            assert_eq!(
                px(&mem, &t, 9, 1),
                px(&mem, &t, 1, 1),
                "{format:?} repeated"
            );
        }
        // Bilinear between a black and a white texel.
        let tex = Surface {
            offset: 0x400,
            pitch: 8,
            width: 2,
            height: 1,
            format: Format::Argb8888,
        };
        let mut mem = vec![0u8; 0x800];
        tex.write(&mut mem, 0, 0, [0.0, 0.0, 0.0, 1.0]);
        tex.write(&mut mem, 1, 0, [1.0; 4]);
        let tx = Texture {
            surface: tex,
            filter: Filter::Bilinear,
            wrap_s: Wrap::Clamp,
            wrap_t: Wrap::Clamp,
        };
        let mid = tx.sample(&mem, 0.5, 0.5);
        assert!((mid[0] - 0.5).abs() < 1e-6, "{mid:?}");
        assert_eq!(tx.sample(&mem, -3.0, 0.5)[0], 0.0, "clamped");
        let mut m = tx;
        m.wrap_s = Wrap::Mirror;
        assert_eq!(m.sample(&mem, 1.25, 0.5)[0], 1.0, "mirrored");
        m.filter = Filter::Nearest;
        assert_eq!(
            m.sample(&mem, 1.75, 0.5)[0],
            0.0,
            "mirrored back to texel 0"
        );
    }

    /// Straight and premultiplied alpha over a known background, a
    /// modulating combiner, the alpha test.
    #[test]
    fn blending_combiners_and_the_alpha_test() {
        let t = target(Format::Argb8888);
        let mut mem = vec![0u8; 4 * 16 * 16];
        let fill = |mem: &mut Vec<u8>, s: &State, c: [f32; 4]| {
            quad(
                mem,
                s,
                &[
                    Vertex::at(0.0, 0.0, 0.0, c),
                    Vertex::at(1.0, 0.0, 0.0, c),
                    Vertex::at(1.0, 1.0, 0.0, c),
                    Vertex::at(0.0, 1.0, 0.0, c),
                ],
            )
        };
        let mut s = State::new(t);
        fill(&mut mem, &s, BLUE);
        s.blend = Some(Blend::ALPHA);
        fill(&mut mem, &s, [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(px(&mem, &t, 0, 0), 0xBF80_0080);
        let mut mem = vec![0u8; 4 * 16 * 16];
        s.blend = None;
        fill(&mut mem, &s, BLUE);
        s.blend = Some(Blend::PREMULTIPLIED);
        // Half-transparent red, premultiplied.
        fill(&mut mem, &s, [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(px(&mem, &t, 0, 0), 0xFF80_0080);
        // A constant times the vertex colour.
        s.blend = None;
        s.stages = vec![Stage {
            color: Combine::modulate(Arg::Constant, Arg::Previous),
            alpha: Combine::select(Arg::Previous),
            constant: [0.5, 0.5, 0.5, 1.0],
        }];
        fill(&mut mem, &s, [1.0; 4]);
        assert_eq!(px(&mem, &t, 0, 0), 0xFF80_8080);
        s.stages.clear();
        s.alpha_test = Some((Compare::Greater, 0.5));
        assert_eq!(fill(&mut mem, &s, [0.0, 0.0, 0.0, 0.25]).pixels, 0);
        assert_eq!(fill(&mut mem, &s, [0.0, 0.0, 0.0, 0.75]).pixels, 1);
    }

    /// The depth buffer keeps the nearer of two overlapping triangles
    /// whichever is drawn first, at 16 and 24 bits; the stencil byte
    /// survives; without depth writes the buffer stays as cleared.
    /// In clip coordinates a triangle is cut at the near plane (z = -w):
    /// one vertex in front of it draws only the part in front, and one
    /// wholly behind it draws nothing (before, both came out across the
    /// screen with depths below 0).
    #[test]
    fn triangles_are_cut_at_the_near_and_far_planes() {
        let t = target(Format::Argb8888);
        let mut mem = vec![0u8; 4 * 16 * 16];
        let mut s = State::new(t);
        s.viewport = Some(Viewport::window(0.0, 0.0, 16.0, 16.0));
        let v = |x: f32, y: f32, z: f32| Vertex {
            pos: [x, y, z, 1.0],
            color: RED,
            ..Vertex::default()
        };
        // Behind the near plane at x = 1: the cut is a third of the way
        // from x = -1, at window x 5.3.
        let d = triangle(
            &mut mem,
            &s,
            &[v(-1.0, -1.0, 0.0), v(-1.0, 1.0, 0.0), v(1.0, 0.0, -3.0)],
        );
        assert!(d.pixels > 0);
        assert_eq!(px(&mem, &t, 1, 8), 0xFFFF_0000, "in front: drawn");
        assert_eq!(px(&mem, &t, 7, 8), 0, "behind: not drawn");
        // Wholly behind the near plane, or beyond the far one: nothing.
        let behind = [v(-1.0, -1.0, -2.0), v(-1.0, 1.0, -2.0), v(1.0, 0.0, -3.0)];
        assert_eq!(triangle(&mut mem, &s, &behind).pixels, 0);
        let beyond = [v(-1.0, -1.0, 2.0), v(-1.0, 1.0, 2.0), v(1.0, 0.0, 3.0)];
        assert_eq!(triangle(&mut mem, &s, &beyond).pixels, 0);
        // Window coordinates (no viewport) are not cut.
        s.viewport = None;
        let win = [
            Vertex::at(0.0, 0.0, -5.0, BLUE),
            Vertex::at(8.0, 0.0, -5.0, BLUE),
            Vertex::at(0.0, 8.0, -5.0, BLUE),
        ];
        assert!(triangle(&mut mem, &s, &win).pixels > 0);
    }

    #[test]
    fn the_depth_buffer_keeps_the_nearest() {
        for bits in [16u8, 32] {
            let t = target(Format::Argb8888);
            let mut mem = vec![0u8; 0x2000];
            let d = Depth {
                offset: 0x1000,
                pitch: 16 * usize::from(bits / 8),
                bits,
                func: Compare::Less,
                write: true,
            };
            if bits == 32 {
                mem[0x1000 + 3] = 0xAB;
            }
            d.clear(&mut mem, (0, 0, 16, 16), d.max());
            let mut s = State::new(t);
            s.depth = Some(d);
            let q = |z: f32, c: [f32; 4]| {
                [
                    Vertex::at(0.0, 0.0, z, c),
                    Vertex::at(8.0, 0.0, z, c),
                    Vertex::at(8.0, 8.0, z, c),
                    Vertex::at(0.0, 8.0, z, c),
                ]
            };
            quad(&mut mem, &s, &q(0.25, RED));
            quad(&mut mem, &s, &q(0.75, BLUE));
            assert_eq!(px(&mem, &t, 0, 0), 0xFFFF_0000, "{bits}: the nearer stays");
            quad(&mut mem, &s, &q(0.1, BLUE));
            assert_eq!(px(&mem, &t, 0, 0), 0xFF00_00FF, "{bits}: a nearer one wins");
            if bits == 32 {
                assert_eq!(mem[0x1000 + 3], 0xAB, "stencil kept");
            }
            let before = d.read(&mem, 9, 9);
            let mut nw = d;
            nw.write = false;
            s.depth = Some(nw);
            quad(
                &mut mem,
                &s,
                &[
                    Vertex::at(8.0, 8.0, 0.5, RED),
                    Vertex::at(16.0, 8.0, 0.5, RED),
                    Vertex::at(16.0, 16.0, 0.5, RED),
                    Vertex::at(8.0, 16.0, 0.5, RED),
                ],
            );
            assert_eq!(d.read(&mem, 9, 9), before);
            assert_eq!(px(&mem, &t, 9, 9), 0xFFFF_0000);
        }
    }

    /// Colours and texture coordinates follow the perspective: halfway
    /// across the screen between a near and a far vertex is not halfway
    /// between their attributes.
    #[test]
    fn interpolation_is_perspective_correct() {
        let t = target(Format::Argb8888);
        let mut mem = vec![0u8; 4 * 16 * 16];
        let s = State::new(t);
        // w = 1 at the left, 3 at the right: the screen midpoint is a
        // quarter of the way from the left in attribute space.
        let mut l = Vertex::at(0.0, 0.0, 0.0, [0.0, 0.0, 0.0, 1.0]);
        let mut r = Vertex::at(16.0 * 3.0, 0.0, 0.0, [1.0, 0.0, 0.0, 1.0]);
        r.pos[3] = 3.0;
        let mut r2 = Vertex::at(16.0 * 3.0, 16.0 * 3.0, 0.0, [1.0, 0.0, 0.0, 1.0]);
        r2.pos[3] = 3.0;
        let mut l2 = Vertex::at(0.0, 16.0, 0.0, [0.0, 0.0, 0.0, 1.0]);
        l.pos[3] = 1.0;
        l2.pos[3] = 1.0;
        let mut st = s.clone();
        st.viewport = Some(Viewport {
            scale: [1.0, 1.0, 1.0],
            offset: [0.0; 3],
        });
        quad(&mut mem, &st, &[l, r, r2, l2]);
        let red = (px(&mem, &t, 8, 8) >> 16) & 0xFF;
        // Screen x = 8.5 of 16: attribute ≈ (8.5/16) / (3 - 2 * 8.5/16).
        let f = 8.5 / 16.0;
        let want = (f / (3.0 - 2.0 * f) * 255.0f32).round() as u32;
        assert!(red.abs_diff(want) <= 1, "{red} vs {want}");
        assert!(red < 0x60, "well under halfway");
    }

    /// Compositing scales a source rectangle onto the target through the
    /// blend.
    #[test]
    fn composite_scales_a_surface() {
        let t = target(Format::Argb8888);
        let src = Surface {
            offset: 0x800,
            pitch: 8,
            width: 2,
            height: 2,
            format: Format::Argb8888,
        };
        let mut mem = vec![0u8; 0x1000];
        for (k, c) in [RED, BLUE, BLUE, RED].iter().enumerate() {
            src.write(&mut mem, k as u32 % 2, k as u32 / 2, *c);
        }
        let mut s = State::new(t);
        s.blend = Some(Blend::PREMULTIPLIED);
        let tx = Texture {
            surface: src,
            filter: Filter::Nearest,
            wrap_s: Wrap::Clamp,
            wrap_t: Wrap::Clamp,
        };
        let d = composite(&mut mem, &s, tx, (0.0, 0.0, 2.0, 2.0), (4.0, 4.0, 8.0, 8.0));
        assert_eq!(d.pixels, 64);
        assert_eq!(px(&mem, &t, 5, 5), 0xFFFF_0000);
        assert_eq!(px(&mem, &t, 9, 5), 0xFF00_00FF);
        assert_eq!(px(&mem, &t, 11, 11), 0xFFFF_0000);
    }
}
