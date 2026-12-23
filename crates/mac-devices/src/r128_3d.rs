//! The Rage 128's 3D engine: its context registers turned into a
//! [`raster3d::State`] and its vertex packets into triangles, drawn as
//! the Radeon's are ([`Rage128::draw_prims`]: on the host GPU when one
//! draws the card's 3D, or by the software rasteriser).
//!
//! The register and bit names are those of the X.org driver's
//! `r128_reg.h`; what ATI's RAVE engine for Mac OS 9 sets was read from a
//! run (docs/ppc-g3.md, "The Rage 128's 3D engine").
//!
//! **State** (plain registers, so a save state keeps them):
//! - `DST_PITCH_OFFSET_C` (`0x1C80`): the target's offset in units of 32
//!   bytes (bits 20-0) and its pitch in units of 8 pixels (bits 30-21);
//!   `DP_GUI_MASTER_CNTL_C` (`0x1C84`) bits 11-8 its format (3 ARGB1555, 4
//!   RGB565, 6 ARGB8888). `SC_TOP_LEFT_C`/`SC_BOTTOM_RIGHT_C` (`0x1C88`,
//!   `0x1C8C`: x | y << 16, both inclusive) the scissor.
//! - `Z_OFFSET_C` (`0x1C90`, bytes), `Z_PITCH_C` (`0x1C94`, units of 8
//!   pixels), `Z_STEN_CNTL_C` (`0x1C98`: bits 2-1 the width, 0 16 bits,
//!   otherwise a 32-bit cell with 24 bits of depth; bits 6-4 the test).
//! - `TEX_CNTL_C` (`0x1C9C`): bit 0 the depth test, 1 depth writes, 4 the
//!   first texture, 5 the second, 9 blending, 10 the alpha test.
//! - `MISC_3D_STATE_CNTL_REG` (`0x1CA0`): the alpha reference in bits
//!   7-0, the blend's source factor in bits 19-16 and destination in
//!   23-20 (0 zero, 1 one, 2 source colour, 3 one minus it, 4 source
//!   alpha, 5, 6 destination alpha, 7, 8 destination colour, 9, 10 source
//!   alpha saturated), the alpha test in bits 26-24.
//! - `PRIM_TEX_CNTL_C` (`0x1CB0`) and `SEC_TEX_CNTL_C` (`0x1D00`): the
//!   magnification filter in bits 6-4 (0 nearest), the s wrap in bits 9-8
//!   and t in 12-11 (0 repeat, 1 mirror, otherwise clamp), the format in
//!   bits 19-16 (3 ARGB1555, 4 RGB565, 6 ARGB8888, 8 Y8, 15 ARGB4444).
//!   `TEX_SIZE_PITCH_C` (`0x1CB8`): log2 of the width in bits 3-0 and of
//!   the height in 11-8 (the second texture's 16 bits up).
//!   `PRIM_TEX_0_OFFSET_C` (`0x1CBC`) and `SEC_TEX_0_OFFSET_C` (`0x1D08`):
//!   the largest level, a byte offset in video RAM.
//! - `PRIM_TEXTURE_COMBINE_CNTL_C` (`0x1CB4`) and `SEC_TEX_COMBINE_CNTL_C`
//!   (`0x1D04`): the colour function in bits 3-0 with its texture factor
//!   in 7-4 and input factor in 13-10, the alpha function in 17-14 with
//!   its factors in 21-18 and 27-25; `CONSTANT_COLOR_C` (`0x1D34`, ARGB).
//! - `PM4_VC_FPU_SETUP` (`0x071C`): bit 0 the front face anticlockwise,
//!   bits 2-1 and 4-3 whether back and front faces are drawn (3: solid),
//!   bits 6-5 = 1 flat shading.
//!
//! **Packets**: `3D_RNDR_GEN_PRIM` (`0x25`: the vertex format, the
//! control word, the vertices). `3D_RNDR_GEN_INDX_PRIM` (`0x23`: the
//! vertex array's address, its vertex count, the format, the control word,
//! then with the walk of indices the 16-bit indices, two a dword, the
//! first in the low half, the last dword's high half padding when the
//! count is odd), as the Linux DRM's `r128_cce_dispatch_indices` (walk 1,
//! the count given as `R128_MAX_VB_VERTS`) and `r128_cce_dispatch_vertex`
//! (walk 2, the array's vertices in order) send it; no Mac OS guest was
//! seen to. A primitive naming a vertex at or past the array's count is
//! left out (counted in `draws_skipped`). The array is read through the
//! PCI GART (`PCI_GART_PAGE`, as the indirect buffers are) once the driver
//! has set the table, otherwise from video RAM at that offset: which space
//! a real chip reads with the table set was not checked. The control
//! word: bits 3-0 the primitive (2 line list, 3 line strip, 4 triangle
//! list, 5 fan, 6 strip; points are not drawn), bits 5-4 the walk (1
//! indices, 2 a list), bits 31-16 the vertex or index count. A vertex is
//! x, y, z in window coordinates (z from 0 to 1), then
//! as the format's bits say: 1/w (bit 0), a float colour b, g, r (bit 1)
//! and alpha (bit 2), a packed ARGB colour (bit 3), a float specular
//! colour (bit 4), fog (bit 5), a packed specular colour (bit 6), s, t
//! (bit 7), a second s, t (bit 8) and 1/w (bit 9): the Radeon's layout
//! with z always there.
//!
//! Not modelled: points (lines are drawn as the Radeon's are, thin quads),
//! fog, the specular colour, the stencil, mip maps, palette textures,
//! textures in AGP memory, the window offset (`WINDOW_XY_OFFSET`, zero in
//! the runs seen), the ring walk (3) of `3D_RNDR_GEN_INDX_PRIM`.

use crate::anubus_gfx::raster3d::{
    Arg, Blend, Combine, Depth, Factor, Filter, Format, Input, Op, Stage, State, Surface, Texture,
    Wrap,
};
use crate::radeon_3d::{compare, decode_vertex, packed, r3d, vertex_dwords};
use crate::radeon_cp::BusMaster;
use crate::rage128::Rage128;

/// The 3D context registers.
pub mod reg {
    pub const PM4_VC_FPU_SETUP: u32 = 0x071C;
    pub const SETUP_CNTL: u32 = 0x1BC4;
    pub const DST_PITCH_OFFSET_C: u32 = 0x1C80;
    pub const DP_GUI_MASTER_CNTL_C: u32 = 0x1C84;
    pub const SC_TOP_LEFT_C: u32 = 0x1C88;
    pub const SC_BOTTOM_RIGHT_C: u32 = 0x1C8C;
    pub const Z_OFFSET_C: u32 = 0x1C90;
    pub const Z_PITCH_C: u32 = 0x1C94;
    pub const Z_STEN_CNTL_C: u32 = 0x1C98;
    pub const TEX_CNTL_C: u32 = 0x1C9C;
    pub const MISC_3D_STATE_CNTL: u32 = 0x1CA0;
    pub const PRIM_TEX_CNTL_C: u32 = 0x1CB0;
    pub const PRIM_TEXTURE_COMBINE_CNTL_C: u32 = 0x1CB4;
    pub const TEX_SIZE_PITCH_C: u32 = 0x1CB8;
    pub const PRIM_TEX_0_OFFSET_C: u32 = 0x1CBC;
    pub const SEC_TEX_CNTL_C: u32 = 0x1D00;
    pub const SEC_TEX_COMBINE_CNTL_C: u32 = 0x1D04;
    pub const SEC_TEX_0_OFFSET_C: u32 = 0x1D08;
    pub const CONSTANT_COLOR_C: u32 = 0x1D34;
    pub const PLANE_3D_MASK_C: u32 = 0x1D44;
    /// `TEX_CNTL_C`'s bits.
    pub const Z_ENABLE: u32 = 1 << 0;
    pub const Z_WRITE_ENABLE: u32 = 1 << 1;
    pub const TEXMAP_ENABLE: u32 = 1 << 4;
    pub const SEC_TEXMAP_ENABLE: u32 = 1 << 5;
    pub const ALPHA_ENABLE: u32 = 1 << 9;
    pub const ALPHA_TEST_ENABLE: u32 = 1 << 10;
    /// The packets.
    pub const RNDR_GEN_INDX_PRIM: u32 = 0x23;
    pub const RNDR_GEN_PRIM: u32 = 0x25;
}
use reg::*;

fn blend_factor(v: u32) -> Factor {
    match v & 15 {
        0 => Factor::Zero,
        2 => Factor::SrcColor,
        3 => Factor::OneMinusSrcColor,
        4 => Factor::SrcAlpha,
        5 => Factor::OneMinusSrcAlpha,
        6 => Factor::DstAlpha,
        7 => Factor::OneMinusDstAlpha,
        8 => Factor::DstColor,
        9 => Factor::OneMinusDstColor,
        10 => Factor::SrcAlphaSaturate,
        _ => Factor::One,
    }
}

fn wrap(v: u32) -> Wrap {
    match v & 3 {
        0 => Wrap::Repeat,
        1 => Wrap::Mirror,
        _ => Wrap::Clamp,
    }
}

/// One half of a combine register: function `f`, the texture's input and
/// the other input (the vertex colour, the constant or the stage before).
fn combine(f: u32, tex: Input, inp: Input, unit: u8) -> Combine {
    let alpha_of = |arg: Arg| Input {
        arg,
        invert: false,
        alpha: true,
    };
    let two = |op: Op, scale: f32| Combine {
        op,
        a: tex,
        b: inp,
        c: Input::default(),
        scale,
    };
    // a * c + b * (1 - c).
    let lerp = |c: Input| Combine {
        op: Op::Lerp,
        a: tex,
        b: inp,
        c,
        scale: 1.0,
    };
    match f & 15 {
        // Off, or the input alone.
        0 | 2 => Combine {
            op: Op::Select,
            a: inp,
            scale: 1.0,
            ..Combine::default()
        },
        1 => Combine {
            op: Op::Select,
            a: tex,
            scale: 1.0,
            ..Combine::default()
        },
        3 => two(Op::Modulate, 1.0),
        4 => two(Op::Modulate, 2.0),
        5 => two(Op::Modulate, 4.0),
        6 => two(Op::Add, 1.0),
        7 => two(Op::AddSigned, 1.0),
        14 => two(Op::AddSigned, 2.0),
        8 => lerp(alpha_of(Arg::Diffuse)),
        9 => lerp(alpha_of(Arg::Texture(unit))),
        10 | 15 => lerp(alpha_of(Arg::Constant)),
        12 => lerp(alpha_of(Arg::Previous)),
        // The texture, already multiplied by its alpha, over the input:
        // input * (1 - texture alpha) + texture.
        11 | 13 => Combine {
            op: Op::MultiplyAdd,
            a: inp,
            b: Input {
                arg: Arg::Texture(unit),
                invert: f & 15 == 11,
                alpha: true,
            },
            c: tex,
            scale: 1.0,
        },
        _ => two(Op::Modulate, 1.0),
    }
}

impl Rage128 {
    fn r128_texture(&self, sec: bool) -> Option<Texture> {
        let (cntl, offset, shift) = if sec {
            (SEC_TEX_CNTL_C, SEC_TEX_0_OFFSET_C, 16)
        } else {
            (PRIM_TEX_CNTL_C, PRIM_TEX_0_OFFSET_C, 0)
        };
        let cntl = self.reg(cntl);
        let format = match (cntl >> 16) & 15 {
            3 => Format::Argb1555,
            4 => Format::Rgb565,
            6 => Format::Argb8888,
            8 => Format::L8,
            15 => Format::Argb4444,
            _ => return None,
        };
        let size = self.reg(TEX_SIZE_PITCH_C) >> shift;
        let (width, height) = (1u32 << (size & 15), 1u32 << ((size >> 8) & 15));
        let offset = (self.reg(offset) & 0x03FF_FFFF) as usize;
        let pitch = width as usize * format.bytes();
        if offset + pitch * height as usize > self.vram.len() {
            return None;
        }
        Some(Texture {
            surface: Surface {
                offset,
                pitch,
                width,
                height,
                format,
            },
            filter: if (cntl >> 4) & 7 != 0 {
                Filter::Bilinear
            } else {
                Filter::Nearest
            },
            wrap_s: wrap(cntl >> 8),
            wrap_t: wrap(cntl >> 11),
        })
    }

    fn r128_stage(&self, sec: bool) -> Stage {
        let unit = u8::from(sec);
        let c = self.reg(if sec {
            SEC_TEX_COMBINE_CNTL_C
        } else {
            PRIM_TEXTURE_COMBINE_CNTL_C
        });
        let input = |arg: Arg, invert: bool, alpha: bool| Input { arg, invert, alpha };
        let tex = Arg::Texture(unit);
        // The first stage's "previous" is the vertex colour.
        let color_tex = match (c >> 4) & 15 {
            0 => input(Arg::Constant, false, false),
            1 => input(Arg::Constant, true, false),
            5 => input(tex, true, false),
            6 => input(tex, false, true),
            7 => input(tex, true, true),
            8 => input(Arg::Previous, false, false),
            _ => input(tex, false, false),
        };
        let color_inp = match (c >> 10) & 15 {
            2 => input(Arg::Constant, false, false),
            3 => input(Arg::Constant, false, true),
            5 => input(Arg::Diffuse, false, true),
            8 => input(Arg::Previous, false, false),
            9 => input(Arg::Previous, false, true),
            _ => input(Arg::Diffuse, false, false),
        };
        let alpha_tex = input(tex, (c >> 18) & 15 == 7, true);
        let alpha_inp = match (c >> 25) & 7 {
            1 => input(Arg::Constant, false, true),
            4 => input(Arg::Previous, false, true),
            _ => input(Arg::Diffuse, false, true),
        };
        Stage {
            color: combine(c, color_tex, color_inp, unit),
            alpha: combine(c >> 14, alpha_tex, alpha_inp, unit),
            constant: packed(self.reg(CONSTANT_COLOR_C), false),
        }
    }

    /// The draw state the Rage 128's context registers describe (None: no
    /// target the rasteriser can draw).
    pub fn r128_3d_state(&self) -> Option<State> {
        self.r128_3d_state_in(Vec::new())
    }

    /// [`Self::r128_3d_state`] with `stages` (emptied) as its list of
    /// texture stages, so that a draw need not allocate one.
    fn r128_3d_state_in(&self, mut stages: Vec<Stage>) -> Option<State> {
        let format = match (self.reg(DP_GUI_MASTER_CNTL_C) >> 8) & 15 {
            3 => Format::Argb1555,
            4 => Format::Rgb565,
            6 => Format::Argb8888,
            _ => return None,
        };
        let po = self.reg(DST_PITCH_OFFSET_C);
        let offset = ((po & 0x1F_FFFF) as usize) << 5;
        let pitch_px = ((po >> 21) & 0x3FF) * 8;
        if pitch_px == 0 || offset >= self.vram.len() {
            return None;
        }
        let pitch = pitch_px as usize * format.bytes();
        let height = ((self.vram.len() - offset) / pitch).min(8192) as u32;
        let mut s = State::new(Surface {
            offset,
            pitch,
            width: pitch_px,
            height,
            format,
        });
        stages.clear();
        s.stages = stages;
        // Window coordinates as they are; w only for perspective.
        s.project = false;
        let (tl, br) = (self.reg(SC_TOP_LEFT_C), self.reg(SC_BOTTOM_RIGHT_C));
        if br != 0 {
            s.scissor = (
                (tl & 0x3FFF) as i32,
                ((tl >> 16) & 0x3FFF) as i32,
                (br & 0x3FFF) as i32 + 1,
                ((br >> 16) & 0x3FFF) as i32 + 1,
            );
        }
        let tex = self.reg(TEX_CNTL_C);
        let misc = self.reg(MISC_3D_STATE_CNTL);
        if tex & ALPHA_ENABLE != 0 {
            s.blend = Some(Blend {
                src: blend_factor(misc >> 16),
                dst: blend_factor(misc >> 20),
            });
        }
        if tex & ALPHA_TEST_ENABLE != 0 {
            s.alpha_test = Some((compare(misc >> 24), (misc & 0xFF) as f32 / 255.0));
        }
        s.write_mask = self.reg(PLANE_3D_MASK_C);
        if tex & Z_ENABLE != 0 {
            let z = self.reg(Z_STEN_CNTL_C);
            let bits = if (z >> 1) & 3 == 0 { 16 } else { 32 };
            let offset = (self.reg(Z_OFFSET_C) & 0x03FF_FFFF) as usize;
            let pitch = ((self.reg(Z_PITCH_C) & 0xFFF) * 8) as usize * usize::from(bits / 8);
            if pitch != 0 && offset < self.vram.len() {
                s.depth = Some(Depth {
                    offset,
                    pitch,
                    bits,
                    func: compare(z >> 4),
                    write: tex & Z_WRITE_ENABLE != 0,
                });
            }
        }
        for (n, bit) in [TEXMAP_ENABLE, SEC_TEXMAP_ENABLE].into_iter().enumerate() {
            // (The second texture only on top of the first.)
            if tex & bit != 0 && (n == 0 || s.textures[0].is_some()) {
                s.textures[n] = self.r128_texture(n == 1);
                if s.textures[n].is_some() {
                    s.stages.push(self.r128_stage(n == 1));
                }
            }
        }
        let fpu = self.reg(PM4_VC_FPU_SETUP);
        let (back, front) = ((fpu >> 1) & 3 == 3, (fpu >> 3) & 3 == 3);
        let front_cw = fpu & 1 == 0;
        s.cull = match (front, back) {
            (true, true) => None,
            (true, false) => Some(front_cw),
            (false, true) => Some(!front_cw),
            (false, false) => return None,
        };
        s.flat = (fpu >> 5) & 3 == 1;
        Some(s)
    }

    /// A dword of a vertex array at address `a` (see the module's notes):
    /// through the PCI GART in system memory once the driver has set the
    /// table up, otherwise video RAM at that offset; 0 past either.
    fn r128_array_word(&self, a: u32, mem: &mut dyn BusMaster) -> u32 {
        let table = self.reg(crate::rage128::reg::PCI_GART_PAGE) & !0xFFF;
        if table != 0 {
            let page = mem.read32(table.wrapping_add((a >> 12) * 4));
            return mem.read32((page & !0xFFF) | (a & 0xFFF));
        }
        let i = a as usize;
        self.vram
            .get(i..i.saturating_add(4))
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A 3D packet of the Rage 128's command stream (`data` after the
    /// header; `mem` the system memory its bus master reaches): true when
    /// it was taken.
    pub(crate) fn r128_packet3_3d(
        &mut self,
        op: u32,
        data: &[u32],
        mem: &mut dyn BusMaster,
    ) -> bool {
        // The lists the draw works in, kept from draw to draw.
        let mut buf = std::mem::take(&mut self.cp.draw_buffers);
        let taken = self.r128_packet3_3d_in(op, data, mem, &mut buf);
        self.cp.draw_buffers = buf;
        taken
    }

    fn r128_packet3_3d_in(
        &mut self,
        op: u32,
        data: &[u32],
        mem: &mut dyn BusMaster,
        buf: &mut crate::radeon_3d::DrawBuffers,
    ) -> bool {
        let d = data;
        buf.verts.clear();
        let prim = match op {
            RNDR_GEN_PRIM => {
                let (Some(&f), Some(&c)) = (d.first(), d.get(1)) else {
                    return true;
                };
                // The Radeon's format word with z always there.
                let f = (f & 0x3FF) | r3d::VF_Z;
                let n = vertex_dwords(f);
                let count = (c >> 16) as usize;
                buf.verts.extend(
                    d[2..]
                        .chunks_exact(n)
                        .take(count)
                        .map(|v| decode_vertex(v, f, false, false)),
                );
                c & 15
            }
            RNDR_GEN_INDX_PRIM => {
                let &[addr, max, f, c, ref words @ ..] = d else {
                    return true;
                };
                let f = (f & 0x3FF) | r3d::VF_Z;
                let n = vertex_dwords(f) as u32;
                let count = (c >> 16) as usize;
                buf.indices.clear();
                match (c >> 4) & 3 {
                    // Indices, two a dword, the first in the low half.
                    WALK_INDICES => buf
                        .indices
                        .extend(words.iter().flat_map(|w| [w & 0xFFFF, w >> 16]).take(count)),
                    WALK_LIST => buf.indices.extend(0..count as u32),
                    _ => {
                        self.cp.draws_skipped += 1;
                        return true;
                    }
                }
                let Some((prim, dropped)) = assemble(c & 15, &buf.indices, max, &mut buf.kept)
                else {
                    self.cp.draws_skipped += 1;
                    return true;
                };
                // (Primitives naming a vertex past the array's end are
                // left out, and counted.)
                self.cp.draws_skipped += dropped;
                // (At most 43 dwords a vertex: `vertex_dwords`.)
                let mut v = [0u32; 64];
                let n = n.min(v.len() as u32);
                for &i in &buf.kept {
                    let at = addr.wrapping_add(4 * i.wrapping_mul(n));
                    for (k, w) in v[..n as usize].iter_mut().enumerate() {
                        *w = self.r128_array_word(at.wrapping_add(4 * k as u32), mem);
                    }
                    buf.verts
                        .push(decode_vertex(&v[..n as usize], f, false, false));
                }
                prim
            }
            _ => return false,
        };
        let Some(mut s) = self.r128_3d_state_in(std::mem::take(&mut buf.stages)) else {
            self.cp.draws_skipped += 1;
            return true;
        };
        self.take_wanted_3d();
        match prim {
            2..=6 => self.draw_prims(&mut s, prim, &buf.verts, &mut buf.tris),
            _ => self.cp.draws_skipped += 1,
        }
        buf.stages = std::mem::take(&mut s.stages);
        true
    }
}

/// The walks of `3D_RNDR_GEN_INDX_PRIM`'s control word (bits 5-4): the
/// vertices named by the indices that follow, or the array's first ones in
/// order.
const WALK_INDICES: u32 = 1;
const WALK_LIST: u32 = 2;

/// The vertices of indexed primitive `prim` (`order`: the indices in the
/// order the walk gives them) as a plain list the rasteriser takes, into
/// `kept` (emptied first): a triangle list (4) for lists, fans and strips (a
/// strip's every other triangle reversed, as [`Rage128::draw_prims`] does),
/// a line list (2) for lines and line strips. A primitive naming an index at
/// or past `max` (the array's vertex count) is left out; the second value
/// counts those. `None` for a primitive not drawn (points and the rest).
fn assemble(prim: u32, order: &[u32], max: u32, kept: &mut Vec<u32>) -> Option<(u32, u64)> {
    kept.clear();
    let mut dropped = 0u64;
    let mut add = |g: &[u32]| {
        if g.iter().all(|&i| i < max) {
            kept.extend_from_slice(g);
        } else {
            dropped += 1;
        }
    };
    let n = order.len();
    match prim {
        2 => order.as_chunks::<2>().0.iter().for_each(|p| add(p)),
        3 => order.windows(2).for_each(&mut add),
        4 => order.as_chunks::<3>().0.iter().for_each(|p| add(p)),
        5 => (1..n.saturating_sub(1)).for_each(|k| add(&[order[0], order[k], order[k + 1]])),
        6 => (0..n.saturating_sub(2)).for_each(|k| {
            if k % 2 == 0 {
                add(&[order[k], order[k + 1], order[k + 2]]);
            } else {
                add(&[order[k + 1], order[k], order[k + 2]]);
            }
        }),
        _ => return None,
    }
    Some((if matches!(prim, 2 | 3) { 2 } else { 4 }, dropped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radeon_cp::Ram;

    fn f(v: f32) -> u32 {
        v.to_bits()
    }

    /// A Rage 128 as ATI's RAVE engine sets it for a model without
    /// textures: a 32-bit target 64 pixels wide at 1 MB, a 32-bit depth
    /// buffer at 2 MB under LESS, both faces drawn, smooth shading.
    fn chip() -> Rage128 {
        let mut r = Rage128::new();
        r.write(DST_PITCH_OFFSET_C, 8 << 21 | (0x10_0000 >> 5), !0);
        r.write(DP_GUI_MASTER_CNTL_C, 0x28CC_36DB, !0);
        r.write(SC_TOP_LEFT_C, 0, !0);
        r.write(SC_BOTTOM_RIGHT_C, 31 << 16 | 47, !0);
        r.write(Z_OFFSET_C, 0x20_0000, !0);
        r.write(Z_PITCH_C, 8, !0);
        r.write(Z_STEN_CNTL_C, 0x14, !0);
        r.write(TEX_CNTL_C, Z_ENABLE | Z_WRITE_ENABLE, !0);
        r.write(MISC_3D_STATE_CNTL, 0x0051_0200, !0);
        r.write(PLANE_3D_MASK_C, !0, !0);
        r.write(PM4_VC_FPU_SETUP, 0x415E, !0);
        r.write(SETUP_CNTL, 0x220, !0);
        // The depth buffer cleared to the far plane.
        r.vram[0x20_0000..0x20_0000 + 64 * 4 * 64].fill(0xFF);
        r
    }

    fn px(r: &Rage128, x: usize, y: usize) -> u32 {
        let i = 0x10_0000 + (y * 64 + x) * 4;
        u32::from_le_bytes([r.vram[i], r.vram[i + 1], r.vram[i + 2], r.vram[i + 3]])
    }

    /// A triangle list of float colours, blue first.
    fn tris(corners: &[(f32, f32, f32)], bgra: [f32; 4]) -> Vec<u32> {
        let mut d = vec![6, 4 | 3 << 4 | (corners.len() as u32) << 16];
        for &(x, y, z) in corners {
            d.extend([x, y, z].map(f));
            d.extend(bgra.map(f));
        }
        d
    }

    const QUAD: [(f32, f32); 6] = [
        (4.0, 4.0),
        (20.0, 4.0),
        (4.0, 12.0),
        (20.0, 4.0),
        (20.0, 12.0),
        (4.0, 12.0),
    ];

    fn quad(z: f32) -> Vec<(f32, f32, f32)> {
        QUAD.map(|(x, y)| (x, y, z)).to_vec()
    }

    /// The state the registers give, as the RAVE engine's draw was seen.
    #[test]
    fn the_context_registers_make_the_state() {
        let r = chip();
        let s = r.r128_3d_state().expect("a state");
        assert_eq!(s.target.offset, 0x10_0000);
        assert_eq!((s.target.width, s.target.pitch), (64, 256));
        assert_eq!(s.target.format, Format::Argb8888);
        assert_eq!(s.scissor, (0, 0, 48, 32));
        let d = s.depth.expect("a depth buffer");
        assert_eq!((d.offset, d.pitch, d.bits), (0x20_0000, 256, 32));
        assert_eq!(d.func, crate::anubus_gfx::raster3d::Compare::Less);
        assert!(d.write && s.blend.is_none() && s.cull.is_none() && !s.flat);
        assert!(!s.project && s.viewport.is_none() && s.stages.is_empty());
        // A 16-bit target and depth buffer, blending, one face culled.
        let mut r = chip();
        r.write(DP_GUI_MASTER_CNTL_C, 0x28CC_34DB, !0);
        r.write(Z_STEN_CNTL_C, 0x70, !0);
        r.write(TEX_CNTL_C, Z_ENABLE | ALPHA_ENABLE, !0);
        r.write(PM4_VC_FPU_SETUP, 0x4158, !0);
        let s = r.r128_3d_state().expect("a state");
        assert_eq!((s.target.format, s.target.pitch), (Format::Rgb565, 128));
        let d = s.depth.expect("a depth buffer");
        assert_eq!((d.bits, d.pitch, d.write), (16, 128, false));
        assert_eq!(s.blend, Some(Blend::PREMULTIPLIED));
        assert_eq!(s.cull, Some(true));
    }

    /// `3D_RNDR_GEN_PRIM` as the RAVE engine sends it (format 6: x, y, z
    /// and a float colour blue first with its alpha): drawn in the
    /// vertex's colour inside the scissor, under the depth test.
    #[test]
    fn a_triangle_list_draws_under_the_depth_test() {
        let mut r = chip();
        let near = tris(&quad(0.25), [0.0, 0.5, 1.0, 1.0]);
        assert!(r.r128_packet3_3d(RNDR_GEN_PRIM, &near, &mut Ram(&mut [])));
        assert_eq!(px(&r, 4, 4) & 0xFF_FFFF, 0xFF_8000, "orange");
        assert_eq!(px(&r, 19, 11) & 0xFF_FFFF, 0xFF_8000);
        assert_eq!(px(&r, 20, 11), 0);
        assert_eq!(px(&r, 19, 12), 0);
        // Behind it: nothing changes. In front: drawn.
        let far = tris(&quad(0.5), [1.0, 0.0, 0.0, 1.0]);
        r.r128_packet3_3d(RNDR_GEN_PRIM, &far, &mut Ram(&mut []));
        assert_eq!(px(&r, 10, 8) & 0xFF_FFFF, 0xFF_8000);
        let nearer = tris(&quad(0.125), [1.0, 0.0, 0.0, 1.0]);
        r.r128_packet3_3d(RNDR_GEN_PRIM, &nearer, &mut Ram(&mut []));
        assert_eq!(px(&r, 10, 8) & 0xFF_FFFF, 0x00_00FF, "blue");
        // The scissor cuts a wider one.
        let wide: Vec<_> = QUAD.map(|(x, y)| (x * 3.0, y * 3.0, 0.0625)).to_vec();
        r.r128_packet3_3d(
            RNDR_GEN_PRIM,
            &tris(&wide, [0.0, 1.0, 0.0, 1.0]),
            &mut Ram(&mut []),
        );
        assert_eq!(px(&r, 47, 31) & 0xFF_FFFF, 0x00_FF00);
        assert_eq!(px(&r, 48, 31), 0);
        assert_eq!(px(&r, 47, 32), 0);
        assert!(r.cce_unknown.is_empty());
        // A Radeon does not take the packet this way.
        assert_eq!(r.cp.draws_skipped, 0);
    }

    /// A textured, blended fan with packed colours: the texture's texels
    /// times the vertex colour, over what is there by the source alpha.
    #[test]
    fn a_textured_fan_modulates_and_blends() {
        let mut r = chip();
        // A 2x2 ARGB8888 texture at 3 MB: white, red, green, blue.
        let texels = [0xFFFF_FFFFu32, 0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF];
        for (k, t) in texels.iter().enumerate() {
            r.vram[0x30_0000 + 4 * k..][..4].copy_from_slice(&t.to_le_bytes());
        }
        r.write(PRIM_TEX_0_OFFSET_C, 0x30_0000, !0);
        r.write(TEX_SIZE_PITCH_C, 1 | 1 << 4 | 1 << 8, !0);
        // Nearest, clamped, ARGB8888; colour and alpha modulate.
        r.write(PRIM_TEX_CNTL_C, 6 << 16 | 2 << 8 | 2 << 11, !0);
        r.write(
            PRIM_TEXTURE_COMBINE_CNTL_C,
            3 | 4 << 4 | 4 << 10 | 3 << 14 | 6 << 18 | 2 << 25,
            !0,
        );
        r.write(TEX_CNTL_C, TEXMAP_ENABLE | ALPHA_ENABLE, !0);
        // Source alpha, one minus source alpha.
        r.write(MISC_3D_STATE_CNTL, 4 << 16 | 5 << 20, !0);
        // x, y, z, 1/w, packed ARGB, s, t: a fan over (0, 0)-(16, 16).
        let fmt = 1 | 8 | 0x80;
        let mut d = vec![fmt, 5 | 3 << 4 | 4 << 16];
        for (x, y) in [(0.0, 0.0), (16.0, 0.0), (16.0, 16.0), (0.0, 16.0)] {
            d.extend([x, y, 0.5, 1.0].map(f));
            d.push(0x80FF_FFFF);
            d.extend([x / 16.0, y / 16.0].map(f));
        }
        // Over white.
        for y in 0..16 {
            let row = 0x10_0000 + y * 256;
            r.vram[row..row + 64].fill(0xFF);
        }
        assert!(r.r128_packet3_3d(RNDR_GEN_PRIM, &d, &mut Ram(&mut [])));
        let near = |p: u32, want: [u32; 3]| {
            let got = [p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF];
            got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2)
        };
        // Half the texel over white.
        assert!(near(px(&r, 2, 2), [255, 255, 255]), "{:08X}", px(&r, 2, 2));
        assert!(
            near(px(&r, 12, 2), [255, 127, 127]),
            "{:08X}",
            px(&r, 12, 2)
        );
        assert!(
            near(px(&r, 2, 12), [127, 255, 127]),
            "{:08X}",
            px(&r, 2, 12)
        );
        assert!(
            near(px(&r, 12, 12), [127, 127, 255]),
            "{:08X}",
            px(&r, 12, 12)
        );
        let s = r.r128_3d_state().expect("a state");
        assert_eq!(s.stages.len(), 1);
        assert_eq!(s.blend, Some(Blend::ALPHA));
    }

    /// Where the tests' vertex array is: in video RAM, or in system memory
    /// at this bus address behind the GART.
    const ARRAY: usize = 0x30_0000;
    /// The GART's table in system memory, and the page the array is on.
    const GART_TABLE: usize = 0x1000;
    const GART_PAGE: usize = 0x8000;

    /// Twelve vertices of format 6 on a 4x3 grid over the 48x32 scissor,
    /// each at its own depth and colour (and one a little off the grid, so
    /// the triangles are not all alike).
    fn grid() -> Vec<[u32; 7]> {
        (0..12)
            .map(|i| {
                let (gx, gy) = ((i % 4) as f32, (i / 4) as f32);
                let wobble = if i == 5 { 3.0 } else { 0.0 };
                [
                    f(1.0 + gx * 15.0 + wobble),
                    f(1.0 + gy * 14.5),
                    f(0.2 + 0.05 * i as f32),
                    f(gx / 3.0),
                    f(gy / 2.0),
                    f(1.0 - gx / 3.0),
                    f(1.0),
                ]
            })
            .collect()
    }

    fn put_grid(mem: &mut [u8], at: usize) {
        for (k, w) in grid().iter().flatten().enumerate() {
            mem[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
        }
    }

    /// The 16-bit indices two a dword, the first in the low half; an odd
    /// count's last high half is `pad`.
    fn pack(idx: &[u32], pad: u32) -> Vec<u32> {
        idx.chunks(2)
            .map(|p| p[0] | p.get(1).copied().unwrap_or(pad) << 16)
            .collect()
    }

    /// `3D_RNDR_GEN_INDX_PRIM` of primitive `prim` over the array at
    /// `addr` of `max` vertices.
    fn indexed(addr: u32, max: u32, prim: u32, idx: &[u32], pad: u32) -> Vec<u32> {
        let mut d = vec![
            addr,
            max,
            6,
            prim | WALK_INDICES << 4 | (idx.len() as u32) << 16,
        ];
        d.extend(pack(idx, pad));
        d
    }

    /// `3D_RNDR_GEN_PRIM` of the same vertices, in the indices' order.
    fn in_order(prim: u32, idx: &[u32]) -> Vec<u32> {
        let g = grid();
        let mut d = vec![6, prim | 3 << 4 | (idx.len() as u32) << 16];
        for &i in idx {
            d.extend(g[i as usize]);
        }
        d
    }

    /// The target and the depth buffer.
    fn picture(r: &Rage128) -> Vec<u8> {
        let n = 64 * 4 * 33;
        let mut p = r.vram[0x10_0000..0x10_0000 + n].to_vec();
        p.extend_from_slice(&r.vram[0x20_0000..0x20_0000 + n]);
        p
    }

    /// The pixels of the target a draw changed.
    fn drawn(r: &Rage128) -> usize {
        (0..33)
            .flat_map(|y| (0..64).map(move |x| (x, y)))
            .filter(|&(x, y)| px(r, x, y) != 0)
            .count()
    }

    /// The draws compared: a list (nine indices), a strip of an odd count
    /// whose padding half names a real vertex, an even strip, a fan, a
    /// line strip and a line list.
    fn cases() -> Vec<(&'static str, u32, Vec<u32>)> {
        vec![
            ("list", 4, vec![0, 1, 4, 5, 4, 1, 2, 7, 6]),
            ("odd strip", 6, vec![4, 0, 5, 1, 6, 2, 7]),
            ("strip", 6, vec![8, 4, 9, 5, 10, 6, 11, 7]),
            ("fan", 5, vec![5, 0, 1, 2, 6, 10, 9, 8, 4, 0]),
            ("line strip", 3, vec![0, 5, 10, 11, 3]),
            ("line list", 2, vec![0, 11, 3, 8, 1, 9]),
        ]
    }

    /// Indexed primitives from a vertex array in video RAM draw, pixel for
    /// pixel and depth for depth, what the same vertices sent in the
    /// indices' order draw: lists, strips, fans and lines, an odd count's
    /// padding left alone. A list walk draws the array's vertices in
    /// order.
    #[test]
    fn indexed_primitives_draw_what_the_vertices_in_order_draw() {
        for (what, prim, idx) in cases() {
            let mut a = chip();
            let mut b = chip();
            put_grid(&mut a.vram, ARRAY);
            put_grid(&mut b.vram, ARRAY);
            // (The padding names vertex 3: read, it would add a triangle.)
            let d = indexed(ARRAY as u32, 12, prim, &idx, 3);
            assert!(a.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut [])));
            assert!(b.r128_packet3_3d(RNDR_GEN_PRIM, &in_order(prim, &idx), &mut Ram(&mut [])));
            // (Lines a pixel wide cover less.)
            let least = if prim <= 3 { 40 } else { 100 };
            assert!(drawn(&a) > least, "{what}: {} pixels drawn", drawn(&a));
            assert!(picture(&a) == picture(&b), "{what}: the pictures differ");
            assert_eq!(a.cp.draws_skipped, 0, "{what}");
            assert_eq!(a.cp.prims_3d, b.cp.prims_3d, "{what}");
        }
        // The list walk: the array's first six vertices as a strip.
        let mut a = chip();
        let mut b = chip();
        put_grid(&mut a.vram, ARRAY);
        let d = [ARRAY as u32, 12, 6, 6 | WALK_LIST << 4 | 6 << 16];
        assert!(a.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut [])));
        let all: Vec<u32> = (0..6).collect();
        b.r128_packet3_3d(RNDR_GEN_PRIM, &in_order(6, &all), &mut Ram(&mut []));
        assert!(drawn(&a) > 100);
        assert!(picture(&a) == picture(&b), "the list walk");
    }

    /// Indices at or past the array's count leave out the primitives that
    /// name them (and only those), counted as skipped; counts past the
    /// packet's end, an array past video RAM, points, the ring walk and
    /// short packets draw nothing wrong and do not panic.
    #[test]
    fn indices_out_of_range_leave_their_primitives_out() {
        let mut a = chip();
        let mut b = chip();
        put_grid(&mut a.vram, ARRAY);
        // Triangles 2 and 4 of the list name vertices 12 and 0xFFFF.
        let idx = [0, 1, 4, 1, 12, 5, 2, 7, 6, 0xFFFF, 3, 7];
        let d = indexed(ARRAY as u32, 12, 4, &idx, 0);
        assert!(a.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut [])));
        assert_eq!(a.cp.draws_skipped, 2);
        b.r128_packet3_3d(
            RNDR_GEN_PRIM,
            &in_order(4, &[0, 1, 4, 2, 7, 6]),
            &mut Ram(&mut []),
        );
        assert!(picture(&a) == picture(&b), "only the good triangles");
        // A strip: the triangles around the bad vertex go, the rest stay.
        let mut a = chip();
        let mut b = chip();
        put_grid(&mut a.vram, ARRAY);
        let d = indexed(ARRAY as u32, 12, 6, &[4, 0, 5, 40, 6, 2, 7, 3], 0);
        a.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut []));
        assert_eq!(a.cp.draws_skipped, 3);
        // (The strip's triangles 0, 4 and 5: 4 0 5, then 6 2 7 and 7 2 3
        // reversed as the strip reverses every other one.)
        let kept = [4, 0, 5, 6, 2, 7, 7, 2, 3];
        b.r128_packet3_3d(RNDR_GEN_PRIM, &in_order(4, &kept), &mut Ram(&mut []));
        assert!(picture(&a) == picture(&b), "the strip's good triangles");
        // Nothing to draw with a count of 0.
        let mut a = chip();
        put_grid(&mut a.vram, ARRAY);
        let d = indexed(ARRAY as u32, 0, 4, &[0, 1, 2], 0);
        a.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut []));
        assert_eq!(drawn(&a), 0);
        // More indices claimed than sent: those sent are drawn.
        let mut d = indexed(ARRAY as u32, 12, 4, &[0, 1, 4], 0);
        d[3] = 4 | WALK_INDICES << 4 | 3000 << 16;
        a.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut []));
        assert!(drawn(&a) > 100);
        // An array past the end of video RAM reads zeros; points, the
        // ring walk and short packets are taken and draw nothing.
        let mut c = chip();
        let far = indexed(0xFFFF_FFF0, 0xFFFF, 4, &[0, 1, 2, 65535, 2, 1], 0);
        assert!(c.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &far, &mut Ram(&mut [])));
        let points = indexed(ARRAY as u32, 12, 1, &[0, 1, 2], 0);
        assert!(c.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &points, &mut Ram(&mut [])));
        let ring = [ARRAY as u32, 12, 6, 4 | 3 << 4 | 3 << 16];
        assert!(c.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &ring, &mut Ram(&mut [])));
        for n in 0..4 {
            assert!(c.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &far[..n], &mut Ram(&mut [])));
        }
        assert_eq!(drawn(&c), 0);
    }

    /// Through the command stream: an indirect buffer's packet reads its
    /// vertex array from system memory through the PCI GART, and draws
    /// what the same array in video RAM draws.
    #[test]
    fn an_indexed_packet_reads_its_array_through_the_gart() {
        let idx = [4, 0, 5, 1, 6, 2, 7];
        let header = |d: &[u32]| 0xC000_0000 | RNDR_GEN_INDX_PRIM << 8 | (d.len() as u32 - 1) << 16;
        // In video RAM.
        let mut a = chip();
        put_grid(&mut a.vram, ARRAY);
        let d = indexed(ARRAY as u32, 12, 6, &idx, 0);
        let mut ib = vec![header(&d)];
        ib.extend(&d);
        a.execute_buffer(&ib);
        // In system memory: GART offset 0x5_0000 (page 0x50) is the bus
        // page GART_PAGE.
        let mut b = chip();
        let mut ram = vec![0u8; 0x1_0000];
        put_grid(&mut ram, GART_PAGE);
        let entry = GART_TABLE + 0x50 * 4;
        ram[entry..entry + 4].copy_from_slice(&(GART_PAGE as u32).to_le_bytes());
        b.write(crate::rage128::reg::PCI_GART_PAGE, GART_TABLE as u32, !0);
        let d = indexed(0x5_0000, 12, 6, &idx, 0);
        let mut ib = vec![header(&d)];
        ib.extend(&d);
        b.execute_buffer_with(&ib, &mut crate::radeon_cp::SystemRam(&ram));
        assert!(drawn(&a) > 100);
        assert!(picture(&a) == picture(&b), "the array behind the GART");
        assert!(a.cce_unknown.is_empty() && b.cce_unknown.is_empty());
    }

    /// On the host GPU: each case drawn indexed on one card and in order
    /// on another, both through the GPU, gives the same picture to the
    /// byte; and close to the CPU's. Skipped without an adapter.
    #[cfg(feature = "gpu")]
    #[test]
    fn indexed_primitives_on_the_gpu_draw_what_the_vertices_in_order_draw() {
        use crate::radeon_raster::Radeon3dBackend;
        let on_gpu = |r: &mut Rage128| -> Result<(), String> {
            let mut tries = 0;
            loop {
                r.choose_3d(Radeon3dBackend::Gpu);
                match r.gpu3d_note.clone() {
                    None => return Ok(()),
                    Some(e) if e.starts_with("no GPU") && tries < 4 => {
                        tries += 1;
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    Some(e) => return Err(e),
                }
            }
        };
        for (what, prim, idx) in cases() {
            let mut a = chip();
            let mut b = chip();
            let mut cpu = chip();
            for r in [&mut a, &mut b, &mut cpu] {
                put_grid(&mut r.vram, ARRAY);
            }
            for r in [&mut a, &mut b] {
                match on_gpu(r) {
                    Ok(()) => {}
                    Err(e) if e.starts_with("no GPU") => {
                        mac_core::fixtures::skip(&format!("the Rage 128's GPU path: {e}"));
                        return;
                    }
                    Err(e) => panic!("{e}"),
                }
            }
            let d = indexed(ARRAY as u32, 12, prim, &idx, 3);
            assert!(a.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut [])));
            assert!(cpu.r128_packet3_3d(RNDR_GEN_INDX_PRIM, &d, &mut Ram(&mut [])));
            b.r128_packet3_3d(RNDR_GEN_PRIM, &in_order(prim, &idx), &mut Ram(&mut []));
            assert_eq!(a.backend_3d(), Radeon3dBackend::Gpu);
            assert!(
                a.gpu3d.as_ref().is_some_and(|m| m.gpu_pages() != 0),
                "{what}: drawn on the GPU"
            );
            a.sync_3d();
            b.sync_3d();
            // (Lines a pixel wide cover less.)
            let least = if prim <= 3 { 40 } else { 100 };
            assert!(drawn(&a) > least, "{what}: {} pixels drawn", drawn(&a));
            assert!(
                picture(&a) == picture(&b),
                "{what}: the GPU's pictures differ"
            );
            // Against the CPU: the same pixels but at triangles' edges,
            // within a level or two.
            let off = (0..33)
                .flat_map(|y| (0..64).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let (p, q) = (px(&a, x, y), px(&cpu, x, y));
                    (0..4).any(|k| (p >> (8 * k) & 0xFF).abs_diff(q >> (8 * k) & 0xFF) > 3)
                })
                .count();
            assert!(off < 64 * 33 / 10, "{what}: {off} pixels off the CPU's");
        }
    }
}
