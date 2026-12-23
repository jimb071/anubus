//! The Radeon 7500's 3D engine: its state registers turned into a
//! [`raster3d::State`] and its vertex packets into triangles, drawn by the
//! Anubus 3D backend ([`crate::anubus_gfx::raster3d`]).
//!
//! **State** (all plain registers, so a save state keeps them):
//! - `RB3D_CNTL` (`0x1C3C`): bit 0 blending, bit 1 the plane mask, bit 8
//!   the depth buffer, bits 13-10 the colour format (3 ARGB1555, 4 RGB565,
//!   6 ARGB8888, 8 Y8). `RB3D_COLOROFFSET` (`0x1C40`, a GPU address) and
//!   `RB3D_COLORPITCH` (`0x1C48`, pixels in bits 12-3) place the target.
//! - `RB3D_BLENDCNTL` (`0x1C20`): source factor in bits 21-16, destination
//!   in bits 29-24 (32 zero, 33 one, 34 source colour, 35 one minus it, 36
//!   destination colour, 37, 38 source alpha, 39, 40 destination alpha,
//!   41, 42 source alpha saturated). Only the adding combine (`COMB_FCN`
//!   0 and 1) is drawn; the subtracting ones add as well (not seen yet).
//! - `RB3D_ZSTENCILCNTL` (`0x1C2C`): bits 3-0 the depth format (0 16-bit,
//!   2 24-bit under 8 of stencil), bits 6-4 the test, bit 30 depth writes;
//!   `RB3D_DEPTHOFFSET` (`0x1C24`) and `RB3D_DEPTHPITCH` (`0x1C28`).
//! - `PP_CNTL` (`0x1C38`): textures enabled (bits 4-5), texture stages
//!   enabled (bits 12-13), the alpha test (bit 23, function and reference
//!   in `PP_MISC`, `0x1C14`).
//! - Per texture unit `n` (registers `0x18` apart): `PP_TXFILTER` (bit 0
//!   bilinear magnification; s wrap in bits 25-23, t in 29-27: 0 repeat, 1
//!   mirror, otherwise clamp), `PP_TXFORMAT` (bits 4-0 the format: 0 I8, as
//!   A8 with bit 6 `ALPHA_IN_MAP`, 3 ARGB1555, 4 RGB565, 5 ARGB4444, 6
//!   ARGB8888, 10 and 11 4:2:2 YUV (Y0 U Y1 V; U Y0 V Y1); the
//!   log2 size in bits 11-8 and 15-12, or with bit 7 `NON_POWER2` the size
//!   in `PP_TEX_SIZE` (`0x1D04 + 8n`, width - 1 and height - 1) and the
//!   pitch in `PP_TEX_PITCH` (`0x1D08 + 8n`, bytes less 32)),
//!   `PP_TXOFFSET` (a GPU address), `PP_TXCBLEND` and `PP_TXABLEND` (the
//!   stage: A * B + C, A * B - C, A * B + C - 0.5 or the blend A * B +
//!   C * (1 - B), inputs complemented by bits 17-15, scaled by bits
//!   22-21), `PP_TFACTOR` (the stage's constant, ARGB).
//! - `SE_CNTL` (`0x1C4C`): culling (bit 0 the front face's winding, bits
//!   2-1 and 4-3 whether back and front faces are drawn), flat shading
//!   (bits 9-8 = 1), the viewport transform (bit 24 x and y, bit 25 z, with
//!   `SE_VPORT_*` from `0x1D98`, floats). `SE_COORD_FMT` (`0x1C50`): bit 0,
//!   x and y divided by w; bits 9-8, the texture coordinates of units 0
//!   and 1 non-parametric (in texels, divided here by the texture's size;
//!   Mac OS X's window server sends them so); bit 16, w given as w rather
//!   than 1/w.
//! - The TCL unit: with `VF_CNTL` bit 9 a vertex's position goes through
//!   the matrix `SE_TCL_MATRIX_SELECT_1` bits 3-0 name (`MODELPROJECT_0`,
//!   in fours of vectors) to clip coordinates, which are cut at the near
//!   and far planes and divided by w before the viewport. The vector memory is loaded through
//!   `SE_TCL_VECTOR_INDX_REG` (`0x2200`: the first vector in bits 15-0,
//!   the step from one group of four dwords to the next in 23-16) and
//!   `SE_TCL_VECTOR_DATA_REG` (`0x2204`), a matrix as four rows of four
//!   floats; it is kept past the registers in the register file, so a
//!   save state has it. Lighting ([`Rage128::tcl_lighting`]: ambient
//!   and diffuse light from the normal, with `SE_TCL_LIGHT_MODEL_CTL`
//!   bit 0) and a unit's texture matrix (`SE_TCL_MATRIX_SELECT_1` bits
//!   19-16 and 23-20, with `SE_TCL_OUTPUT_VTX_SEL` bit 3 of the unit's
//!   field from bit 16 and `SE_TCL_TEXTURE_PROC_CTL` bit 4 + n) are
//!   applied; specular and spot lights, fog, generated texture
//!   coordinates and vertex blending are not modelled (Mac OS X 10.2's
//!   Quartz Extreme lights nothing; Warcraft III lights its models and
//!   picks its pointer from a sheet with a texture matrix).
//!   `SE_CNTL_STATUS` (`0x2140`) bits 1-0 swap the vertex data fetched
//!   from memory (2: within 32 bits).
//! - The scissor: `RE_TOP_LEFT` (`0x26C0`) to `RE_WIDTH_HEIGHT` (`0x1C44`),
//!   both x | y << 16, inclusive.
//!
//! **Packets** (type 3): `3D_DRAW_IMMD` (`0x29`: vertex format, control,
//! the vertices; Mac OS X 10.2's driver sends the same payload with
//! opcode `0x25`), `3D_DRAW_VBUF` (`0x28`: format, control; the vertices
//! from the array `3D_LOAD_VBPNTR` (`0x2F`) set), `3D_DRAW_INDX` (`0x2A`:
//! format, control, 16-bit indices into that array, two a dword, the
//! first in the low half), `3D_RNDR_GEN_INDX_PRIM` (`0x23`: the array's
//! address, its vertex count, format, control, then indices when the
//! control walks indices). The control word: bits 3-0 the primitive (4
//! triangle list, 5 fan, 6 strip, 8 rectangle list: three corners, the
//! fourth opposite the second; 13 quad list), bits 5-4 the walk (1
//! indices, 2 a list), bit 6 packed colours in RGBA order rather than
//! BGRA, bits 31-16 the vertex count. Points and lines are not drawn.
//! `3D_CLEAR_ZMASK` (`0x32`: first tile, count, mask) clears the depth
//! buffer to `RB3D_DEPTHCLEARVALUE` (`0x1C30`): HyperZ marks the tiles
//! cleared, and the buffer here is kept uncompressed, so it is filled
//! (`Rage128::radeon_clear_zmask`; ATI's RAVE engine for Mac OS 9 clears
//! this way). `INDX_BUFFER` (`0x33`) and `3D_CLEAR_HIZ` (`0x37`), which
//! later chips have, and `WAIT_FOR_IDLE` (`0x26`) are accepted and do
//! nothing.
//!
//! A vertex holds, in order and as the format's bits say: x, y, z (bit
//! 31), w (bit 0), blend weights (their count in bits 17-15), a normal
//! of three floats (bit 18), a float colour r, g, b (bit 1) and alpha (bit 2), a
//! packed colour (bit 3), a float specular r, g, b (bit 4), fog (bit 5), a
//! packed specular (bit 6), s, t of unit 0 (bit 7) and 1 (bit 8), q1 (bit
//! 9), s, t of unit 2 (bit 10), q2 (11), unit 3 (12), q3 (13), q0 (14).
//! A unit's q follows its s and t (s and t are divided by it). The control
//! word's bit 6 orders the float colour as it does the packed ones: r, g,
//! b with it set, b, g, r without (ATI's RAVE engine for Mac OS 9 clears
//! it and sends blue first; Mac OS X 10.2's float colours are greys).

use crate::anubus_gfx::raster3d::{
    self, Arg, Blend, Combine, Compare, Depth, Factor, Filter, Format, Input, Op, Stage, State,
    Surface, Texture, Vertex, Viewport, Wrap,
};
use crate::radeon_cp::{cp, BusMaster, Target};
use crate::rage128::Rage128;

/// The 3D registers.
pub mod r3d {
    pub const PP_MISC: u32 = 0x1C14;
    pub const RB3D_BLENDCNTL: u32 = 0x1C20;
    pub const RB3D_DEPTHOFFSET: u32 = 0x1C24;
    pub const RB3D_DEPTHPITCH: u32 = 0x1C28;
    pub const RB3D_ZSTENCILCNTL: u32 = 0x1C2C;
    /// The value `3D_CLEAR_ZMASK` clears the depth buffer to (the R100's
    /// address; the R200 has it at `0x3230`).
    pub const RB3D_DEPTHCLEARVALUE: u32 = 0x1C30;
    pub const PP_CNTL: u32 = 0x1C38;
    pub const RB3D_CNTL: u32 = 0x1C3C;
    pub const RB3D_COLOROFFSET: u32 = 0x1C40;
    pub const RE_WIDTH_HEIGHT: u32 = 0x1C44;
    pub const RB3D_COLORPITCH: u32 = 0x1C48;
    pub const SE_CNTL: u32 = 0x1C4C;
    pub const SE_COORD_FMT: u32 = 0x1C50;
    /// Texture unit 0's registers; unit n's are `0x18 * n` on.
    pub const PP_TXFILTER_0: u32 = 0x1C54;
    pub const PP_TXFORMAT_0: u32 = 0x1C58;
    pub const PP_TXOFFSET_0: u32 = 0x1C5C;
    pub const PP_TXCBLEND_0: u32 = 0x1C60;
    pub const PP_TXABLEND_0: u32 = 0x1C64;
    pub const PP_TFACTOR_0: u32 = 0x1C68;
    /// Unit n's at `8 * n` on.
    pub const PP_TEX_SIZE_0: u32 = 0x1D04;
    pub const PP_TEX_PITCH_0: u32 = 0x1D08;
    pub const RB3D_PLANEMASK: u32 = 0x1D84;
    pub const SE_VPORT_XSCALE: u32 = 0x1D98;
    pub const SE_CNTL_STATUS: u32 = 0x2140;
    /// The TCL unit's vector memory: `SE_TCL_VECTOR_INDX_REG` (bits 15-0
    /// the first vector, 23-16 the vectors from one group of four dwords
    /// to the next), then `SE_TCL_VECTOR_DATA_REG` written dword by dword.
    pub const SE_TCL_VECTOR_INDX: u32 = 0x2200;
    pub const SE_TCL_VECTOR_DATA: u32 = 0x2204;
    /// Bits 3-0: the matrix (in fours of vectors) that takes a vertex to
    /// clip coordinates (`MODELPROJECT_0`; `SE_TCL_MATRIX_SELECT_0` holds
    /// the model-view ones, not used without lighting).
    pub const SE_TCL_MATRIX_SELECT_1: u32 = 0x2260;
    /// Bits 3-0: the model-view matrix; bits 19-16: the matrix for
    /// normals. Used by lighting.
    pub const SE_TCL_MATRIX_SELECT_0: u32 = 0x225C;
    /// Bit 0: lighting; bit 3: normals made unit length; the colour
    /// sources in bits 21-16 ([`super::Lighting`]).
    pub const SE_TCL_LIGHT_MODEL_CTL: u32 = 0x226C;
    pub const SE_TCL_PER_LIGHT_CTL_0: u32 = 0x2270;
    /// Bits 19-16, 23-20: where the output's texture coordinates of units
    /// 0 and 1 come from (0-2 a unit's own, 8-10 the computed ones).
    pub const SE_TCL_OUTPUT_VTX_SEL: u32 = 0x2258;
    /// Bit 4 + n: unit n's texture matrix (`SE_TCL_MATRIX_SELECT_1` bits
    /// 19-16 and 23-20 name the matrices).
    pub const SE_TCL_TEXTURE_PROC_CTL: u32 = 0x2268;
    /// The material's emissive colour (four floats); ambient `0x10` on,
    /// diffuse `0x20`, specular `0x30`.
    pub const SE_TCL_MATERIAL_EMISSIVE: u32 = 0x2210;
    /// `VF_CNTL` bit 9: the vertices go through the TCL unit.
    pub const VF_TCL: u32 = 1 << 9;
    pub const RE_TOP_LEFT: u32 = 0x26C0;

    pub const RNDR_GEN_INDX_PRIM: u32 = 0x23;
    pub const DRAW_VBUF: u32 = 0x28;
    pub const DRAW_IMMD: u32 = 0x29;
    /// What ATI's Mac OS X 10.2 driver sends for its immediate-mode
    /// draws: the same payload as `3D_DRAW_IMMD` (vertex format,
    /// `VF_CNTL`, the vertices).
    pub const DRAW_IMMD_MAC: u32 = 0x25;
    pub const DRAW_INDX: u32 = 0x2A;
    /// `WAIT_FOR_IDLE` (one word of payload): the engine waits for the
    /// earlier packets to finish. Quake III Arena's OpenGL renderer under
    /// Mac OS 9 sends it; here every packet is done before the next is
    /// read, so there is nothing to wait for.
    pub const WAIT_FOR_IDLE: u32 = 0x26;
    pub const LOAD_VBPNTR: u32 = 0x2F;
    pub const CLEAR_ZMASK: u32 = 0x32;
    pub const INDX_BUFFER: u32 = 0x33;
    pub const CLEAR_HIZ: u32 = 0x37;

    /// Vertex format bits.
    pub const VF_W0: u32 = 1 << 0;
    pub const VF_FPCOLOR: u32 = 1 << 1;
    pub const VF_FPALPHA: u32 = 1 << 2;
    pub const VF_PKCOLOR: u32 = 1 << 3;
    pub const VF_FPSPEC: u32 = 1 << 4;
    pub const VF_FPFOG: u32 = 1 << 5;
    pub const VF_PKSPEC: u32 = 1 << 6;
    pub const VF_ST0: u32 = 1 << 7;
    pub const VF_ST1: u32 = 1 << 8;
    pub const VF_Q1: u32 = 1 << 9;
    pub const VF_ST2: u32 = 1 << 10;
    pub const VF_Q2: u32 = 1 << 11;
    pub const VF_ST3: u32 = 1 << 12;
    pub const VF_Q3: u32 = 1 << 13;
    pub const VF_Q0: u32 = 1 << 14;
    pub const VF_N0: u32 = 1 << 18;
    pub const VF_XY1: u32 = 1 << 27;
    pub const VF_Z1: u32 = 1 << 28;
    pub const VF_W1: u32 = 1 << 29;
    pub const VF_N1: u32 = 1 << 30;
    pub const VF_Z: u32 = 1 << 31;
}

use r3d::*;

/// Where the TCL unit's vector memory is kept in the register file: past
/// the registers the bus reaches, 1024 vectors of four dwords.
const TCL_VECTORS: u32 = crate::rage128::radeon::MMIO_SIZE;
const TCL_DWORDS: u32 = 4096;

/// The vertex array `3D_LOAD_VBPNTR` set: its GPU address and the dwords
/// from one vertex to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VertexArray {
    pub addr: u32,
    pub stride: u32,
}

/// Dwords a vertex of format `f` takes.
pub fn vertex_dwords(f: u32) -> usize {
    let mut n = 2;
    let add = |bit: u32, k: usize| if f & bit != 0 { k } else { 0 };
    n += add(VF_Z, 1) + add(VF_W0, 1) + add(VF_FPCOLOR, 3) + add(VF_FPALPHA, 1);
    n += add(VF_PKCOLOR, 1) + add(VF_FPSPEC, 3) + add(VF_FPFOG, 1) + add(VF_PKSPEC, 1);
    n += add(VF_ST0, 2) + add(VF_ST1, 2) + add(VF_Q1, 1) + add(VF_ST2, 2) + add(VF_Q2, 1);
    n += add(VF_ST3, 2) + add(VF_Q3, 1) + add(VF_Q0, 1);
    n += ((f >> 15) & 7) as usize + add(VF_N0, 3);
    n += add(VF_XY1, 2) + add(VF_Z1, 1) + add(VF_W1, 1) + add(VF_N1, 3);
    n
}

/// A packed colour as RGBA from 0 to 1.
pub(crate) fn packed(v: u32, rgba: bool) -> [f32; 4] {
    let b = v.to_le_bytes().map(|x| f32::from(x) / 255.0);
    if rgba {
        // R in the low byte.
        [b[0], b[1], b[2], b[3]]
    } else {
        // BGRA: B in the low byte, A in the top.
        [b[2], b[1], b[0], b[3]]
    }
}

/// Decode one vertex of format `f` from its dwords.
pub fn decode_vertex(d: &[u32], f: u32, rgba: bool, w_is_w: bool) -> Vertex {
    decode_lit_vertex(d, f, rgba, w_is_w).0
}

/// Decode one vertex of format `f` from its dwords, with its normal (zero
/// when the format has none).
pub fn decode_lit_vertex(d: &[u32], f: u32, rgba: bool, w_is_w: bool) -> (Vertex, [f32; 3]) {
    let mut i = 0;
    let mut next = || {
        let v = d.get(i).copied().unwrap_or(0);
        i += 1;
        v
    };
    let fl = |v: u32| f32::from_bits(v);
    let mut v = Vertex {
        color: [1.0; 4],
        ..Vertex::default()
    };
    v.pos[0] = fl(next());
    v.pos[1] = fl(next());
    v.pos[3] = 1.0;
    if f & VF_Z != 0 {
        v.pos[2] = fl(next());
    }
    if f & VF_W0 != 0 {
        let w = fl(next());
        v.pos[3] = if w_is_w || w == 0.0 { w } else { 1.0 / w };
    }
    // Blend weights, then the normal: before the colours.
    for _ in 0..(f >> 15) & 7 {
        next();
    }
    let mut normal = [0.0; 3];
    if f & VF_N0 != 0 {
        normal = [fl(next()), fl(next()), fl(next())];
    }
    if f & VF_FPCOLOR != 0 {
        // In the order the control word's bit 6 gives packed colours too:
        // blue first while it is clear (ATI's RAVE engine for Mac OS 9
        // sends a red face's colour so; Mesa sets the bit and sends red
        // first).
        let (a, g, b) = (fl(next()), fl(next()), fl(next()));
        v.color[..3].copy_from_slice(&if rgba { [a, g, b] } else { [b, g, a] });
    }
    if f & VF_FPALPHA != 0 {
        v.color[3] = fl(next());
    }
    if f & VF_PKCOLOR != 0 {
        v.color = packed(next(), rgba);
    }
    if f & VF_FPSPEC != 0 {
        v.specular = [fl(next()), fl(next()), fl(next()), 0.0];
    }
    if f & VF_FPFOG != 0 {
        next();
    }
    if f & VF_PKSPEC != 0 {
        v.specular = packed(next(), rgba);
    }
    // A projective coordinate's q follows its s and t.
    let mut st = |q: bool| {
        let (s, t) = (fl(next()), fl(next()));
        let q = if q { fl(next()) } else { 1.0 };
        if q == 0.0 || q == 1.0 {
            [s, t]
        } else {
            [s / q, t / q]
        }
    };
    if f & VF_ST0 != 0 {
        v.uv[0] = st(f & VF_Q0 != 0);
    }
    if f & VF_ST1 != 0 {
        v.uv[1] = st(f & VF_Q1 != 0);
    }
    (v, normal)
}

/// The TCL unit's lighting state ([`Rage128::tcl_lighting`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    /// The model-view matrix and the matrix for normals (the inverse
    /// transpose's rows).
    pub model_view: [[f32; 4]; 4],
    pub normal_matrix: [[f32; 4]; 4],
    pub normalize: bool,
    /// The sources of the emissive, ambient and diffuse colours
    /// (`SE_TCL_LIGHT_MODEL_CTL` bits 17-16, 19-18, 21-20: 0 the state
    /// already multiplied into the lights, 1 the material registers, 2 the
    /// vertex's colour, 3 its specular colour).
    pub sources: [u32; 3],
    pub emissive: [f32; 4],
    pub ambient: [f32; 4],
    pub diffuse: [f32; 4],
    /// The scene's ambient light (vector 122).
    pub global_ambient: [f32; 3],
    /// The eight lights, the enabled ones `Some`.
    pub lights: [Option<Light>; 8],
}

/// The lists a draw works in, kept between draws so that a draw
/// allocates nothing once they have grown to the largest one (in
/// [`crate::radeon_cp::CpState`], not saved).
#[derive(Default)]
pub struct DrawBuffers {
    /// The packet's vertices with their normals, as decoded.
    pub(crate) lit: Vec<(Vertex, [f32; 3])>,
    /// The same lit, transformed and scaled, as the rasteriser takes them.
    pub(crate) verts: Vec<Vertex>,
    /// The primitive's triangles.
    pub(crate) tris: Vec<[Vertex; 3]>,
    /// The draw state's texture stages.
    pub(crate) stages: Vec<Stage>,
    /// The Rage 128's indexed draws: the indices in the walk's order, and
    /// those of the primitives kept, as a list.
    pub(crate) indices: Vec<u32>,
    pub(crate) kept: Vec<u32>,
}

/// One enabled light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    /// Its position in eye space, or with `local` clear the direction to
    /// it.
    pub position: [f32; 3],
    pub local: bool,
    /// Quadratic, linear and constant attenuation.
    pub attenuation: [f32; 3],
}

impl Lighting {
    /// The colour of a vertex at `pos` (object space) with `normal`, whose
    /// own colours are `color` and `specular`.
    pub fn shade(
        &self,
        pos: [f32; 4],
        normal: [f32; 3],
        color: [f32; 4],
        specular: [f32; 4],
    ) -> [f32; 4] {
        let eye: [f32; 3] =
            std::array::from_fn(|r| (0..4).map(|k| self.model_view[r][k] * pos[k]).sum());
        let mut n: [f32; 3] =
            std::array::from_fn(|r| (0..3).map(|k| self.normal_matrix[r][k] * normal[k]).sum());
        let len = n.iter().map(|x| x * x).sum::<f32>().sqrt();
        if self.normalize && len > 0.0 {
            n.iter_mut().for_each(|x| *x /= len);
        }
        let source = |k: usize, state: [f32; 4]| match self.sources[k] {
            0 => [1.0; 4],
            1 => state,
            2 => color,
            _ => specular,
        };
        let emissive = match self.sources[0] {
            // Already in the scene's ambient light.
            0 => [0.0; 4],
            _ => source(0, self.emissive),
        };
        let (amb, dif) = (source(1, self.ambient), source(2, self.diffuse));
        let mut out = [0.0f32; 4];
        for c in 0..3 {
            out[c] = emissive[c] + self.global_ambient[c] * amb[c];
        }
        for l in self.lights.iter().flatten() {
            let (dir, att) = if l.local {
                let d: [f32; 3] = std::array::from_fn(|k| l.position[k] - eye[k]);
                let dist = d.iter().map(|x| x * x).sum::<f32>().sqrt();
                if dist == 0.0 {
                    continue;
                }
                let [q, lin, con] = l.attenuation;
                let den = con + lin * dist + q * dist * dist;
                (
                    [d[0] / dist, d[1] / dist, d[2] / dist],
                    if den > 0.0 { 1.0 / den } else { 1.0 },
                )
            } else {
                let len = l.position.iter().map(|x| x * x).sum::<f32>().sqrt();
                if len == 0.0 {
                    continue;
                }
                (l.position.map(|x| x / len), 1.0)
            };
            let nl = (0..3).map(|k| n[k] * dir[k]).sum::<f32>().max(0.0);
            for c in 0..3 {
                out[c] += att * (l.ambient[c] * amb[c] + nl * l.diffuse[c] * dif[c]);
            }
        }
        // The alpha is the diffuse colour's: the vertex's own when that is
        // the source, the material's otherwise. (Taking the vertex's alpha
        // with source 0 loses Warcraft III's lit models and panels: their
        // vertices carry an alpha of 0 there.)
        out[3] = match self.sources[2] {
            2 => color[3],
            3 => specular[3],
            _ => self.diffuse[3],
        };
        out.map(|x| x.clamp(0.0, 1.0))
    }
}

pub(crate) fn compare(v: u32) -> Compare {
    [
        Compare::Never,
        Compare::Less,
        Compare::LessEqual,
        Compare::Equal,
        Compare::GreaterEqual,
        Compare::Greater,
        Compare::NotEqual,
        Compare::Always,
    ][(v & 7) as usize]
}

fn blend_factor(v: u32) -> Factor {
    match v & 63 {
        32 => Factor::Zero,
        34 => Factor::SrcColor,
        35 => Factor::OneMinusSrcColor,
        36 => Factor::DstColor,
        37 => Factor::OneMinusDstColor,
        38 => Factor::SrcAlpha,
        39 => Factor::OneMinusSrcAlpha,
        40 => Factor::DstAlpha,
        41 => Factor::OneMinusDstAlpha,
        42 => Factor::SrcAlphaSaturate,
        _ => Factor::One,
    }
}

fn wrap(v: u32) -> Wrap {
    match v & 7 {
        0 => Wrap::Repeat,
        1 => Wrap::Mirror,
        _ => Wrap::Clamp,
    }
}

/// A colour input of a stage (`PP_TXCBLEND`'s 5-bit codes).
fn color_arg(v: u32) -> Input {
    let (arg, alpha) = match v & 0x1F {
        2 => (Arg::Previous, false),
        3 => (Arg::Previous, true),
        4 => (Arg::Diffuse, false),
        5 => (Arg::Diffuse, true),
        6 => (Arg::Specular, false),
        7 => (Arg::Specular, true),
        8 => (Arg::Constant, false),
        9 => (Arg::Constant, true),
        10 => (Arg::Texture(0), false),
        11 => (Arg::Texture(0), true),
        12 => (Arg::Texture(1), false),
        13 => (Arg::Texture(1), true),
        _ => (Arg::Zero, false),
    };
    Input {
        arg,
        alpha,
        invert: false,
    }
}

/// An alpha input (`PP_TXABLEND`'s 4-bit codes).
fn alpha_arg(v: u32) -> Input {
    let arg = match v & 0xF {
        1 => Arg::Previous,
        2 => Arg::Diffuse,
        3 => Arg::Specular,
        4 => Arg::Constant,
        5 => Arg::Texture(0),
        6 => Arg::Texture(1),
        _ => Arg::Zero,
    };
    Input {
        arg,
        alpha: true,
        invert: false,
    }
}

/// A stage half from its blend register: three inputs (decoded by `arg`
/// from fields `shift` bits apart), complements in bits 17-15, the
/// operation in bits 20-18, the scale in bits 22-21.
fn combine(v: u32, shift: u32, mask: u32, arg: fn(u32) -> Input) -> Combine {
    let mut ins = [0, 1, 2].map(|k| {
        let mut i = arg((v >> (shift * k)) & mask);
        i.invert = v & (1 << (15 + k)) != 0;
        i
    });
    let op = match (v >> 18) & 7 {
        1 => Op::MultiplySubtract,
        2 => Op::MultiplyAddSigned,
        3 => {
            // A * B + C * (1 - B): the lerp a * c + b * (1 - c) with B as
            // the factor.
            ins = [ins[0], ins[2], ins[1]];
            Op::Lerp
        }
        _ => Op::MultiplyAdd,
    };
    let scale = [1.0, 2.0, 4.0, 1.0][((v >> 21) & 3) as usize];
    Combine {
        op,
        a: ins[0],
        b: ins[1],
        c: ins[2],
        scale,
    }
}

impl Rage128 {
    /// The video RAM offset of GPU address `a`, when it is in video RAM.
    fn vram_offset(&self, a: u32) -> Option<usize> {
        let v = self.reg(cp::MC_FB_LOCATION);
        let (lo, hi) = ((v & 0xFFFF) << 16, (v & 0xFFFF_0000) | 0xFFFF);
        (lo..=hi).contains(&a).then(|| (a - lo) as usize)
    }

    fn texture_unit(&self, n: u32) -> Option<Texture> {
        let r = |o: u32| self.reg(o + 0x18 * n);
        let fmt = r(PP_TXFORMAT_0);
        let format = match fmt & 0x1F {
            0 if fmt & (1 << 6) != 0 => Format::A8,
            0 => Format::L8,
            3 => Format::Argb1555,
            4 => Format::Rgb565,
            // Quake III Arena's 16-bit textures under Mac OS 9.
            5 => Format::Argb4444,
            6 => Format::Argb8888,
            // Return to Castle Wolfenstein's textures under Mac OS X (its
            // films and menus; `PP_TXFORMAT` `0x8000_8947`).
            7 => Format::Rgba8888,
            // 4:2:2 video: QuickTime's movies through ATI's video driver
            // under Mac OS 9 (`YVYU422`, format 11).
            10 => Format::Yuyv,
            11 => Format::Uyvy,
            // S3TC (`DXT1`, `DXT23`, `DXT45`). No guest was seen to send
            // them; the blocks are read in memory order.
            12 => Format::Dxt1,
            14 => Format::Dxt3,
            15 => Format::Dxt5,
            _ => return None,
        };
        let (width, height, pitch) = if fmt & (1 << 7) != 0 {
            let size = self.reg(PP_TEX_SIZE_0 + 8 * n);
            let (w, h) = ((size & 0x7FF) + 1, ((size >> 16) & 0x7FF) + 1);
            let pitch = (self.reg(PP_TEX_PITCH_0 + 8 * n) & 0x3FE0) as usize + 32;
            (w, h, pitch)
        } else {
            let (w, h) = (1u32 << ((fmt >> 8) & 15), 1u32 << ((fmt >> 12) & 15));
            let pitch = match format.block_bytes() {
                Some(n) => w.div_ceil(4) as usize * n,
                None => w as usize * format.bytes(),
            };
            (w, h, pitch)
        };
        let offset = match self.cp.agp_textures[n as usize] {
            Some(o) => o,
            None => self.vram_offset(r(PP_TXOFFSET_0) & !0x1F)?,
        };
        let filter = r(PP_TXFILTER_0);
        Some(Texture {
            surface: Surface {
                offset,
                pitch,
                width,
                height,
                format,
            },
            filter: if filter & 1 != 0 {
                Filter::Bilinear
            } else {
                Filter::Nearest
            },
            wrap_s: wrap(filter >> 23),
            wrap_t: wrap(filter >> 27),
        })
    }

    /// The draw state the registers describe (None: no target the
    /// rasteriser can draw).
    pub fn radeon_3d_state(&self) -> Option<State> {
        self.radeon_3d_state_in(Vec::new())
    }

    /// [`Self::radeon_3d_state`] with `stages` (emptied) as its list of
    /// texture stages, so that a draw need not allocate one.
    fn radeon_3d_state_in(&self, mut stages: Vec<Stage>) -> Option<State> {
        let cntl = self.reg(RB3D_CNTL);
        let format = match (cntl >> 10) & 15 {
            3 => Format::Argb1555,
            4 => Format::Rgb565,
            6 => Format::Argb8888,
            8 => Format::L8,
            _ => return None,
        };
        let offset = self.vram_offset(self.reg(RB3D_COLOROFFSET) & !0xF)?;
        let pitch_px = self.reg(RB3D_COLORPITCH) & 0x1FF8;
        if pitch_px == 0 {
            return None;
        }
        let pitch = pitch_px as usize * format.bytes();
        let height = ((self.vram.len().saturating_sub(offset)) / pitch).min(8192) as u32;
        let mut s = State::new(Surface {
            offset,
            pitch,
            width: pitch_px,
            height,
            format,
        });
        stages.clear();
        s.stages = stages;
        let (tl, br) = (self.reg(RE_TOP_LEFT), self.reg(RE_WIDTH_HEIGHT));
        if br != 0 {
            s.scissor = (
                (tl & 0xFFFF) as i32,
                (tl >> 16) as i32,
                (br & 0xFFFF) as i32 + 1,
                (br >> 16) as i32 + 1,
            );
        }
        if cntl & 1 != 0 {
            let b = self.reg(RB3D_BLENDCNTL);
            s.blend = Some(Blend {
                src: blend_factor(b >> 16),
                dst: blend_factor(b >> 24),
            });
        }
        if cntl & 2 != 0 {
            s.write_mask = self.reg(RB3D_PLANEMASK);
        }
        if cntl & (1 << 8) != 0 {
            let z = self.reg(RB3D_ZSTENCILCNTL);
            let bits = if z & 0xF == 0 { 16 } else { 32 };
            if let Some(offset) = self.vram_offset(self.reg(RB3D_DEPTHOFFSET)) {
                s.depth = Some(Depth {
                    offset,
                    pitch: (self.reg(RB3D_DEPTHPITCH) & 0x1FF8) as usize * usize::from(bits / 8),
                    bits,
                    func: compare(z >> 4),
                    write: z & (1 << 30) != 0,
                });
            }
        }
        let pp = self.reg(PP_CNTL);
        if pp & (1 << 23) != 0 {
            let m = self.reg(PP_MISC);
            s.alpha_test = Some((compare(m >> 8), (m & 0xFF) as f32 / 255.0));
        }
        for n in 0..2 {
            if pp & (1 << (4 + n)) != 0 {
                s.textures[n as usize] = self.texture_unit(n);
            }
        }
        for n in 0..3 {
            if pp & (1 << (12 + n)) == 0 {
                continue;
            }
            let c = self.reg(PP_TXCBLEND_0 + 0x18 * n);
            let a = self.reg(PP_TXABLEND_0 + 0x18 * n);
            let f = self.reg(PP_TFACTOR_0 + 0x18 * n);
            s.stages.push(Stage {
                color: combine(c, 5, 0x1F, color_arg),
                alpha: combine(a, 4, 0xF, alpha_arg),
                constant: packed(f, false),
            });
        }
        let se = self.reg(SE_CNTL);
        let (back, front) = ((se >> 1) & 3 == 3, (se >> 3) & 3 == 3);
        let front_cw = se & 1 == 0;
        s.cull = match (front, back) {
            (true, true) => None,
            (true, false) => Some(front_cw),
            (false, true) => Some(!front_cw),
            (false, false) => return None,
        };
        s.flat = (se >> 8) & 3 == 1;
        let coord = self.reg(SE_COORD_FMT);
        s.project = coord & 1 != 0;
        if se & (3 << 24) != 0 {
            let f = |k: u32| f32::from_bits(self.reg(SE_VPORT_XSCALE + 4 * k));
            let mut vp = Viewport {
                scale: [f(0), f(2), f(4)],
                offset: [f(1), f(3), f(5)],
            };
            if se & (1 << 24) == 0 {
                vp.scale[..2].copy_from_slice(&[1.0, 1.0]);
                vp.offset[..2].copy_from_slice(&[0.0, 0.0]);
            }
            if se & (1 << 25) == 0 {
                vp.scale[2] = 1.0;
                vp.offset[2] = 0.0;
            }
            s.viewport = Some(vp);
        }
        Some(s)
    }

    /// A write to the TCL unit's vector registers (true: handled). The
    /// vector memory is kept past the registers in the register file
    /// ([`TCL_VECTORS`]), so a save state has it.
    pub(crate) fn radeon_tcl_write(&mut self, o: u32, v: u32) -> bool {
        match o {
            SE_TCL_VECTOR_INDX => {
                self.store_reg(o, v);
                self.cp.tcl_written = 0;
            }
            SE_TCL_VECTOR_DATA => {
                let indx = self.reg(SE_TCL_VECTOR_INDX);
                let n = self.cp.tcl_written;
                self.cp.tcl_written += 1;
                let stride = ((indx >> 16) & 0xFF).max(1);
                let vector = (indx & 0xFFFF) + (n / 4) * stride;
                let dword = vector * 4 + n % 4;
                if dword < TCL_DWORDS {
                    self.tcl_store(dword, v);
                }
            }
            _ => return false,
        }
        true
    }

    fn tcl_store(&mut self, dword: u32, v: u32) {
        self.reserve_tcl();
        self.store_reg(TCL_VECTORS + 4 * dword, v);
    }

    fn tcl_load(&self, dword: u32) -> u32 {
        if self.reg_file_len() < (TCL_VECTORS + 4 * TCL_DWORDS) as usize {
            0
        } else {
            self.reg(TCL_VECTORS + 4 * dword)
        }
    }

    /// Matrix `n` of the vector memory: four rows of four floats.
    pub fn tcl_matrix(&self, n: u32) -> [[f32; 4]; 4] {
        let mut m = [[0.0; 4]; 4];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, e) in row.iter_mut().enumerate() {
                *e = f32::from_bits(self.tcl_load(n * 16 + r as u32 * 4 + c as u32));
            }
        }
        m
    }

    /// The TCL unit's lighting, when `SE_TCL_LIGHT_MODEL_CTL` bit 0 turns
    /// it on. The lights are vectors of the vector memory, eight of each
    /// kind: ambient colours from 64, diffuse from 72, positions (or, with
    /// `IS_LOCAL` clear, directions) from 88, attenuations (quadratic,
    /// linear, constant) from 104; vector 122 is the scene's ambient
    /// light. `SE_TCL_PER_LIGHT_CTL_0`-`3` (`0x2270`) hold two lights each,
    /// 16 bits a light: bit 0 on, bit 3 local. The material is in
    /// `SE_TCL_MATERIAL_*` (`0x2210` emissive, `0x2220` ambient, `0x2230`
    /// diffuse, four floats each). Mac OS X's OpenGL driver leaves the
    /// colour sources at 0 and loads the lights already multiplied by the
    /// material, with the emissive colour in the scene's ambient light.
    /// Not modelled: specular light, spot lights, the range cut-off and
    /// two-sided lighting.
    pub fn tcl_lighting(&self) -> Option<Lighting> {
        let ctl = self.reg(SE_TCL_LIGHT_MODEL_CTL);
        if ctl & 1 == 0 {
            return None;
        }
        let select = self.reg(SE_TCL_MATRIX_SELECT_0);
        let vector =
            |n: u32| -> [f32; 4] { [0, 1, 2, 3].map(|k| f32::from_bits(self.tcl_load(n * 4 + k))) };
        let rgb = |v: [f32; 4]| [v[0], v[1], v[2]];
        let material =
            |o: u32| -> [f32; 4] { [0, 4, 8, 12].map(|k| f32::from_bits(self.reg(o + k))) };
        let lights = std::array::from_fn(|i| {
            let i = i as u32;
            let per = self.reg(SE_TCL_PER_LIGHT_CTL_0 + 4 * (i / 2)) >> (16 * (i % 2));
            (per & 1 != 0).then(|| Light {
                ambient: rgb(vector(64 + i)),
                diffuse: rgb(vector(72 + i)),
                position: rgb(vector(88 + i)),
                local: per & (1 << 3) != 0,
                attenuation: rgb(vector(104 + i)),
            })
        });
        Some(Lighting {
            model_view: self.tcl_matrix(select & 15),
            normal_matrix: self.tcl_matrix((select >> 16) & 15),
            normalize: ctl & (1 << 3) != 0,
            sources: [(ctl >> 16) & 3, (ctl >> 18) & 3, (ctl >> 20) & 3],
            emissive: material(SE_TCL_MATERIAL_EMISSIVE),
            ambient: material(SE_TCL_MATERIAL_EMISSIVE + 0x10),
            diffuse: material(SE_TCL_MATERIAL_EMISSIVE + 0x20),
            global_ambient: rgb(vector(122)),
            lights,
        })
    }

    /// Draw the vertices (with their normals) in `buf`'s `lit` list as
    /// primitive `prim` (the control word's bits 3-0), through the TCL
    /// unit with `tcl`. The vertices are lit, transformed and scaled in
    /// place in its `verts` list: no allocation once the lists have grown
    /// to the largest draw.
    fn radeon_draw_from(&mut self, prim: u32, tcl: bool, buf: &mut DrawBuffers) {
        // Through the TCL unit with lighting on, a vertex's colour is the
        // light it receives.
        let lighting = if tcl { self.tcl_lighting() } else { None };
        buf.verts.clear();
        buf.verts.extend(buf.lit.iter().map(|&(mut v, normal)| {
            if let Some(l) = &lighting {
                v.color = l.shade(v.pos, normal, v.color, v.specular);
                v.specular = [0.0; 4];
            }
            v
        }));
        let Some(mut s) = self.radeon_3d_state_in(std::mem::take(&mut buf.stages)) else {
            self.cp.draws_skipped += 1;
            return;
        };
        let pp = self.reg(PP_CNTL);
        if pp & (1 << 4) != 0 && self.cp.textures_used.len() < 4096 {
            let t = (
                self.reg(PP_TXOFFSET_0),
                self.reg(PP_TXFORMAT_0),
                self.reg(PP_TEX_SIZE_0),
                self.reg(PP_TEX_PITCH_0),
            );
            self.cp.textures_used.insert(t);
        }
        for n in 0..2u32 {
            if pp & (1 << (4 + n)) != 0 && s.textures[n as usize].is_none() {
                let key = (
                    n,
                    self.reg(PP_TXOFFSET_0 + 0x18 * n),
                    self.reg(PP_TXFORMAT_0 + 0x18 * n),
                );
                *self.cp.textures_missing.entry(key).or_insert(0) += 1;
            }
        }
        // Texture coordinates `SE_COORD_FMT` marks non-parametric are in
        // texels (Mac OS X's window server sends them so): made 0 to 1.
        // Through the TCL unit: positions by the model-projection matrix
        // to clip coordinates.
        if tcl {
            let m = self.tcl_matrix(self.reg(SE_TCL_MATRIX_SELECT_1) & 15);
            // A unit's coordinates through its texture matrix, when the
            // output takes the computed ones (`SE_TCL_OUTPUT_VTX_SEL` bit 3
            // of the unit's field) and `SE_TCL_TEXTURE_PROC_CTL` turns the
            // matrix on.
            let (sel, proc) = (
                self.reg(SE_TCL_OUTPUT_VTX_SEL),
                self.reg(SE_TCL_TEXTURE_PROC_CTL),
            );
            let texmat = [0u32, 1].map(|n| {
                (sel & (8 << (16 + 4 * n)) != 0 && proc & (1 << (4 + n)) != 0).then(|| {
                    self.tcl_matrix((self.reg(SE_TCL_MATRIX_SELECT_1) >> (16 + 4 * n)) & 15)
                })
            });
            s.project = true;
            // The TCL unit clips to the view volume, so nothing it draws
            // lands outside the viewport's rectangle (Warcraft III draws
            // its world, and each portrait with a backdrop larger than its
            // window, in viewports of their own inside the screen).
            if let Some(vp) = s
                .viewport
                .as_ref()
                .filter(|_| self.reg(SE_CNTL) & (1 << 24) != 0)
            {
                let edges = |k: usize| {
                    let (o, h) = (vp.offset[k], vp.scale[k].abs());
                    ((o - h).round() as i32, (o + h).round() as i32)
                };
                let ((x0, x1), (y0, y1)) = (edges(0), edges(1));
                s.scissor = (
                    s.scissor.0.max(x0),
                    s.scissor.1.max(y0),
                    s.scissor.2.min(x1),
                    s.scissor.3.min(y1),
                );
            }
            for v in buf.verts.iter_mut() {
                {
                    let p = v.pos;
                    for (o, row) in v.pos.iter_mut().zip(m) {
                        *o = (0..4).map(|k| row[k] * p[k]).sum();
                    }
                    for (uv, m) in v.uv.iter_mut().zip(&texmat) {
                        if let Some(m) = m {
                            // (s, t, 0, 1) in; s, t and q out.
                            let row = |r: usize| m[r][0] * uv[0] + m[r][1] * uv[1] + m[r][3];
                            let (s, t, q) = (row(0), row(1), row(2));
                            *uv = if q == 0.0 || q == 1.0 {
                                [s, t]
                            } else {
                                [s / q, t / q]
                            };
                        }
                    }
                }
            }
        }
        let coord = self.reg(SE_COORD_FMT);
        if (0..2).any(|n| coord & (1 << (8 + n)) != 0) {
            let size = |n: usize| {
                s.textures[n]
                    .as_ref()
                    .filter(|_| coord & (1 << (8 + n)) != 0)
                    .map(|t| (t.surface.width as f32, t.surface.height as f32))
            };
            let sizes = [size(0), size(1)];
            for v in buf.verts.iter_mut() {
                for (uv, size) in v.uv.iter_mut().zip(sizes) {
                    if let Some((w, h)) = size {
                        uv[0] /= w;
                        uv[1] /= h;
                    }
                }
            }
        }
        self.draw_prims(&mut s, prim, &buf.verts, &mut buf.tris);
        buf.stages = std::mem::take(&mut s.stages);
    }

    /// Draw `verts` (as the rasteriser takes them) as primitive `prim`
    /// under `s`: on the host GPU when it draws, or here, with `tris` as
    /// the list of triangles (emptied first; kept by the caller for the
    /// next draw). (The Rage 128's 3D engine draws through this too:
    /// `r128_3d`.)
    pub(crate) fn draw_prims(
        &mut self,
        s: &mut State,
        prim: u32,
        verts: &[Vertex],
        tris: &mut Vec<[Vertex; 3]>,
    ) {
        // Lines are drawn as thin quads, whichever way they face: culling
        // off for them (and back on after).
        let cull = if matches!(prim, 2 | 3) {
            s.cull.take()
        } else {
            None
        };
        self.draw_prims_as(s, prim, verts, tris);
        if cull.is_some() {
            s.cull = cull;
        }
    }

    fn draw_prims_as(
        &mut self,
        s: &State,
        prim: u32,
        verts: &[Vertex],
        tris: &mut Vec<[Vertex; 3]>,
    ) {
        tris.clear();
        match prim {
            // Line list and line strip (Warcraft III's selection box and
            // the minimap's view).
            2 | 3 => {
                let step = if prim == 2 { 2 } else { 1 };
                for k in (0..verts.len().saturating_sub(1)).step_by(step) {
                    tris.extend(line_quad(s, verts[k], verts[k + 1]).into_iter().flatten());
                }
            }
            4 => tris.extend(verts.as_chunks::<3>().0.iter().copied()),
            5 => {
                for k in 1..verts.len().saturating_sub(1) {
                    tris.push([verts[0], verts[k], verts[k + 1]]);
                }
            }
            6 => {
                for k in 0..verts.len().saturating_sub(2) {
                    // Every other triangle reversed keeps the winding.
                    if k % 2 == 0 {
                        tris.push([verts[k], verts[k + 1], verts[k + 2]]);
                    } else {
                        tris.push([verts[k + 1], verts[k], verts[k + 2]]);
                    }
                }
            }
            8 => {
                for r in verts.as_chunks::<3>().0 {
                    // The fourth corner opposite the second.
                    let mut d = r[0];
                    let lerp = |a: f32, b: f32, c: f32| a + c - b;
                    for k in 0..4 {
                        d.pos[k] = lerp(r[0].pos[k], r[1].pos[k], r[2].pos[k]);
                        d.color[k] = lerp(r[0].color[k], r[1].color[k], r[2].color[k]);
                    }
                    for n in 0..2 {
                        for k in 0..2 {
                            d.uv[n][k] = lerp(r[0].uv[n][k], r[1].uv[n][k], r[2].uv[n][k]);
                        }
                    }
                    tris.push([r[0], r[1], r[2]]);
                    tris.push([r[0], r[2], d]);
                }
            }
            13 => {
                for q in verts.as_chunks::<4>().0 {
                    tris.push([q[0], q[1], q[2]]);
                    tris.push([q[0], q[2], q[3]]);
                }
            }
            _ => {
                self.cp.draws_skipped += 1;
                return;
            }
        }
        self.cp.prims_3d += tris.len() as u64;
        // On the host GPU (its pixels are not counted), or here.
        if self.gpu_draw_3d(s, tris) {
            return;
        }
        let mut drawn_rows: Option<(u32, u32)> = None;
        for t in tris.iter() {
            let d = raster3d::triangle(&mut self.vram, s, t);
            if d.pixels > 0 {
                drawn_rows = Some(match drawn_rows {
                    Some((a, b)) => (a.min(d.rows.0), b.max(d.rows.1)),
                    None => d.rows,
                });
            }
            self.engine_pixels += d.pixels;
            self.cp.pixels_3d += d.pixels;
            *self
                .cp
                .targets_3d
                .entry((s.target.offset, s.target.pitch))
                .or_insert(0) += d.pixels;
            if d.pixels > 0 {
                let base = (s.target.offset / s.target.pitch) as u32;
                let rows = (base + d.rows.0, base + d.rows.1);
                self.cp.rows_3d = Some(match self.cp.rows_3d {
                    Some((a, b)) => (a.min(rows.0), b.max(rows.1)),
                    None => rows,
                });
            }
        }
        if let Some(rows) = drawn_rows {
            self.cpu_drew_3d(s, rows);
        }
    }

    /// Vertex `i` of the array `3D_LOAD_VBPNTR` set.
    fn array_vertex(
        &self,
        i: u32,
        f: u32,
        rgba: bool,
        mem: &mut dyn BusMaster,
    ) -> (Vertex, [f32; 3]) {
        let VertexArray { addr, stride } = self.cp.vertex_array;
        let n = vertex_dwords(f);
        let stride = if stride == 0 { n as u32 } else { stride };
        let swap = self.reg(SE_CNTL_STATUS) & 3;
        // (At most 43 dwords: `vertex_dwords`.)
        let mut d = [0u32; 64];
        let n = n.min(d.len());
        for (k, w) in d[..n].iter_mut().enumerate() {
            let v = self.gpu_read32(addr.wrapping_add(4 * (i * stride + k as u32)), mem);
            *w = crate::radeon_cp::swap(v, swap);
        }
        decode_lit_vertex(&d[..n], f, rgba, self.reg(SE_COORD_FMT) & (1 << 16) != 0)
    }

    /// A 3D type-3 packet; false when `op` is not one.
    /// `3D_CLEAR_ZMASK` (first tile, count, mask): with HyperZ's depth
    /// compression (`RB3D_ZSTENCILCNTL` bits 28 and 31) the chip clears
    /// the depth buffer by marking its tiles cleared, after which they
    /// read as `RB3D_DEPTHCLEARVALUE`. The buffer here is kept
    /// uncompressed, so the tiles are filled with that value. A unit of
    /// the count is two 8x8 tiles side by side, 16 pixels of one band of
    /// 8 rows, the bands in order down the buffer (ATI's RAVE engine for
    /// Mac OS 9 clears a 384x222 buffer with a count of 672: 24 units a
    /// band, 28 bands); the first tile is counted in 8x8 tiles (only 0
    /// was seen). The mask, the hierarchical Z pattern, does not matter
    /// here. Nothing happens while no depth buffer is set.
    fn radeon_clear_zmask(&mut self, d: &[u32]) {
        let (Some(&first), Some(&count)) = (d.first(), d.get(1)) else {
            return;
        };
        let pitch = (self.reg(RB3D_DEPTHPITCH) & 0x1FF8) as usize;
        let units_a_band = pitch / 16;
        let Some(offset) = self.vram_offset(self.reg(RB3D_DEPTHOFFSET)) else {
            return;
        };
        if units_a_band == 0 {
            return;
        }
        let bytes = if self.reg(RB3D_ZSTENCILCNTL) & 0xF == 0 {
            2
        } else {
            4
        };
        let value = self.reg(RB3D_DEPTHCLEARVALUE).to_le_bytes();
        let start = first as usize / 2;
        if self.gpu3d.is_some() {
            // On the GPU: a rectangle a band (the units in order down
            // the buffer), within video RAM.
            let row_bytes = pitch * bytes;
            let rows = (self.vram.len().saturating_sub(offset) / row_bytes) as u32;
            let (mut k, end) = (start, start + count as usize);
            while k < end {
                let (band, unit) = (k / units_a_band, k % units_a_band);
                let last = (end - k).min(units_a_band - unit);
                let y0 = (band * 8) as u32;
                if y0 + 8 > rows {
                    break;
                }
                let rect = [(unit * 16) as u32, y0, ((unit + last) * 16) as u32, y0 + 8];
                self.gpu_fill((offset, row_bytes, bytes), rect, u32::from_le_bytes(value));
                k += last;
            }
            return;
        }
        for k in start..start + count as usize {
            let (band, unit) = (k / units_a_band, k % units_a_band);
            for y in band * 8..band * 8 + 8 {
                let row = offset + (y * pitch + unit * 16) * bytes;
                let Some(px) = self.vram.get_mut(row..row + 16 * bytes) else {
                    return;
                };
                for p in px.chunks_exact_mut(bytes) {
                    p.copy_from_slice(&value[..bytes]);
                }
            }
        }
    }

    /// Before a draw: a unit's texture that is not in video RAM (Mac OS
    /// X's OpenGL leaves a movie's frames in the application's memory,
    /// which the card reads through AGP: Warcraft III's films, 4:2:2
    /// rectangle textures at `PP_TXOFFSET` in AGP space) is fetched through
    /// the bus master into a stretch past the end of video RAM, its bytes
    /// in memory order, and `texture_unit` reads it there. Some(video RAM's
    /// length) when anything was fetched: `radeon_packet3_3d` cuts video
    /// RAM back to it after the draw.
    fn fetch_agp_textures(&mut self, mem: &mut dyn BusMaster) -> Option<usize> {
        let pp = self.reg(PP_CNTL);
        let len = self.vram.len();
        for n in 0..2u32 {
            if pp & (1 << (4 + n)) == 0 {
                continue;
            }
            let gpu = self.reg(PP_TXOFFSET_0 + 0x18 * n) & !0x1F;
            if self.vram_offset(gpu).is_some() {
                continue;
            }
            // Its size, as if it lay at the start of video RAM.
            self.cp.agp_textures[n as usize] = Some(0);
            let size = self
                .texture_unit(n)
                .map(|t| t.surface.pitch * t.surface.height as usize);
            self.cp.agp_textures[n as usize] = None;
            let Some(bytes) = size.map(|b| (b + 3) & !3).filter(|b| *b <= 32 << 20) else {
                continue;
            };
            if !matches!(self.gpu_target(gpu, mem), Target::Bus(_)) {
                continue;
            }
            if self.vram.len() == len {
                // Video RAM as the GPU left it, before it grows.
                self.host_access(0, len, false);
            }
            let at = self.vram.len();
            self.vram.resize(at + bytes, 0);
            for i in (0..bytes).step_by(4) {
                if let Target::Bus(b) = self.gpu_target(gpu.wrapping_add(i as u32), mem) {
                    let w = mem.read32(b);
                    self.vram[at + i..at + i + 4].copy_from_slice(&w.to_le_bytes());
                }
            }
            self.cp.agp_textures[n as usize] = Some(at);
        }
        (self.vram.len() != len).then_some(len)
    }

    pub(crate) fn radeon_packet3_3d(
        &mut self,
        op: u32,
        d: &[u32],
        mem: &mut dyn BusMaster,
    ) -> bool {
        let fetched = if matches!(
            op,
            DRAW_IMMD | DRAW_IMMD_MAC | DRAW_VBUF | DRAW_INDX | RNDR_GEN_INDX_PRIM
        ) {
            self.fetch_agp_textures(mem)
        } else {
            None
        };
        let taken = self.radeon_packet3_3d_drawn(op, d, mem);
        if let Some(len) = fetched {
            self.vram.truncate(len);
            self.cp.agp_textures = [None; 2];
            self.cp.agp_texture_draws += 1;
        }
        taken
    }

    fn radeon_packet3_3d_drawn(&mut self, op: u32, d: &[u32], mem: &mut dyn BusMaster) -> bool {
        let w_is_w = self.reg(SE_COORD_FMT) & (1 << 16) != 0;
        if matches!(
            op,
            DRAW_IMMD | DRAW_IMMD_MAC | DRAW_VBUF | DRAW_INDX | RNDR_GEN_INDX_PRIM
        ) {
            let (f, c) = if op == RNDR_GEN_INDX_PRIM {
                (d.get(2), d.get(3))
            } else {
                (d.first(), d.get(1))
            };
            let arrays = if matches!(op, DRAW_VBUF | DRAW_INDX) {
                self.cp.vbpntr_words
            } else {
                [0; 9]
            };
            let key = (
                op,
                f.copied().unwrap_or(0),
                c.copied().unwrap_or(0) & 0xFFFF,
                arrays,
                [self.reg(PP_CNTL), self.reg(0x2254), self.reg(0x226C)],
            );
            if self.cp.draw_kinds.len() < 512 || self.cp.draw_kinds.contains_key(&key) {
                *self.cp.draw_kinds.entry(key).or_insert(0) += 1;
            }
        }
        // Index `k` of the 16-bit indices packed two to a word in `words`.
        let index = |words: &[u32], k: usize| -> Option<u32> {
            words.get(k / 2).map(|w| {
                if k.is_multiple_of(2) {
                    w & 0xFFFF
                } else {
                    w >> 16
                }
            })
        };
        match op {
            DRAW_IMMD | DRAW_IMMD_MAC => {
                let (Some(&f), Some(&c)) = (d.first(), d.get(1)) else {
                    return true;
                };
                let n = vertex_dwords(f);
                let count = (c >> 16) as usize;
                let rgba = c & (1 << 6) != 0;
                let mut buf = std::mem::take(&mut self.cp.draw_buffers);
                buf.lit.clear();
                buf.lit.extend(
                    d[2..]
                        .chunks_exact(n)
                        .take(count)
                        .map(|v| decode_lit_vertex(v, f, rgba, w_is_w)),
                );
                self.radeon_draw_from(c & 15, c & VF_TCL != 0, &mut buf);
                self.cp.draw_buffers = buf;
            }
            DRAW_VBUF | DRAW_INDX => {
                let (Some(&f), Some(&c)) = (d.first(), d.get(1)) else {
                    return true;
                };
                let count = (c >> 16) as usize;
                let rgba = c & (1 << 6) != 0;
                let mut buf = std::mem::take(&mut self.cp.draw_buffers);
                buf.lit.clear();
                for k in 0..count {
                    let i = if op == DRAW_INDX {
                        match index(&d[2..], k) {
                            Some(i) => i,
                            None => break,
                        }
                    } else {
                        k as u32
                    };
                    buf.lit.push(self.array_vertex(i, f, rgba, mem));
                }
                self.radeon_draw_from(c & 15, c & VF_TCL != 0, &mut buf);
                self.cp.draw_buffers = buf;
            }
            RNDR_GEN_INDX_PRIM => {
                if d.len() < 4 {
                    return true;
                }
                let (addr, f, c) = (d[0], d[2], d[3]);
                let saved = self.cp.vertex_array;
                self.cp.vertex_array = VertexArray {
                    addr,
                    stride: vertex_dwords(f) as u32,
                };
                let count = (c >> 16) as usize;
                let rgba = c & (1 << 6) != 0;
                let indexed = (c >> 4) & 3 == 1;
                let mut buf = std::mem::take(&mut self.cp.draw_buffers);
                buf.lit.clear();
                for k in 0..count {
                    let i = if indexed {
                        match index(&d[4..], k) {
                            Some(i) => i,
                            None => break,
                        }
                    } else {
                        k as u32
                    };
                    buf.lit.push(self.array_vertex(i, f, rgba, mem));
                }
                self.cp.vertex_array = saved;
                self.radeon_draw_from(c & 15, c & VF_TCL != 0, &mut buf);
                self.cp.draw_buffers = buf;
            }
            LOAD_VBPNTR => {
                // The arrays' count, then per pair of arrays a word of
                // (size | stride << 8) for each half and their addresses:
                // only the first array is used (the vertices interleaved).
                let count = d.first().copied().unwrap_or(0) as usize;
                let mut words = [0u32; 9];
                words[0] = count as u32;
                for (k, w) in words[1..].iter_mut().enumerate().take(count.div_ceil(2)) {
                    *w = d.get(1 + 3 * k).copied().unwrap_or(0);
                }
                self.cp.vbpntr_words = words;
                if let (Some(&sizes), Some(&addr)) = (d.get(1), d.get(2)) {
                    self.cp.vertex_array = VertexArray {
                        addr,
                        stride: (sizes >> 8) & 0xFF,
                    };
                }
            }
            CLEAR_ZMASK => self.radeon_clear_zmask(d),
            INDX_BUFFER | CLEAR_HIZ | WAIT_FOR_IDLE => {}
            _ => return false,
        }
        true
    }
}

/// A line from `a` to `b` as two triangles a pixel wide, reaching half a
/// pixel past each end (the rasteriser draws triangles only). The offsets
/// are made in window pixels and taken back through the viewport and, for
/// clip coordinates, `w`. None for a line of no length.
fn line_quad(s: &State, a: Vertex, b: Vertex) -> Option<[[Vertex; 3]; 2]> {
    let scale = s
        .viewport
        .as_ref()
        .map_or([1.0, 1.0], |vp| [vp.scale[0], vp.scale[1]]);
    if scale[0] == 0.0 || scale[1] == 0.0 {
        return None;
    }
    let w = |v: &Vertex| {
        if s.project && v.pos[3] != 0.0 {
            v.pos[3]
        } else {
            1.0
        }
    };
    let win = |v: &Vertex| [v.pos[0] / w(v) * scale[0], v.pos[1] / w(v) * scale[1]];
    let (pa, pb) = (win(&a), win(&b));
    let (dx, dy) = (pb[0] - pa[0], pb[1] - pa[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len == 0.0 || !len.is_finite() {
        return None;
    }
    // Half a pixel along the line and across it.
    let (ux, uy) = (dx / len * 0.5, dy / len * 0.5);
    let corner = |v: &Vertex, along: f32, across: f32| {
        let mut out = *v;
        let (ox, oy) = (ux * along - uy * across, uy * along + ux * across);
        out.pos[0] += ox / scale[0] * w(v);
        out.pos[1] += oy / scale[1] * w(v);
        out
    };
    let (a0, a1) = (corner(&a, -1.0, 1.0), corner(&a, -1.0, -1.0));
    let (b0, b1) = (corner(&b, 1.0, 1.0), corner(&b, 1.0, -1.0));
    Some([[a0, a1, b1], [a0, b1, b0]])
}

#[cfg(test)]
mod tests;
