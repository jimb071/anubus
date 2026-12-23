// The Radeon's 3D on the host GPU (`radeon_gpu.rs`). The GPU holds a copy
// of all of video RAM (`mem`); a run of triangles drawing into one target
// (and depth buffer) is drawn into a 2048x2048 RGBA8 colour target and a
// Depth32Float depth target: `vs_rect`/`fs_unpack` first copy the run's
// rectangle of the target and depth buffer in, the host's rasteriser
// covers each triangle, `fs_tri` runs `raster3d`'s texturing, combining
// and alpha test and writes the depth the chip would compare, and the
// pipeline's depth test and blender (chosen per state) do the rest;
// `pack` writes the rectangle back into video RAM in the target's
// format, keeping a 32-bit depth buffer's stencil byte. `fill` writes a
// value into a rectangle of video RAM (`3D_CLEAR_ZMASK`'s depth clear).
//
// Depth is held as the chip's integer over 2^bits (16 or 24), exact in an
// f32 both ways, so the depth test compares what `raster3d` compares.
//
// The module is made of this file after a header that declares `mem` and
// `mem_word` (read-only for drawing, atomic for packing and filling) and
// `VRAM_BYTES`.

const STATE_WORDS: u32 = 72u;
const TRI_FLOATS: u32 = 56u;
const S_TARGET: u32 = 0u;
const S_DEPTH: u32 = 4u;
const S_DEPTH_WRITE: u32 = 8u;
const S_ALPHA_TEST: u32 = 9u;
const S_STAGES: u32 = 11u;
const S_TEX: u32 = 12u;
const S_STAGE: u32 = 28u;
const STAGE_WORDS: u32 = 14u;
const EXTENT: f32 = 2048.0;

struct Params {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    state: u32,
    flags: u32,
    value: u32,
    bytes: u32,
    offset: u32,
    pitch: u32,
    pad0: u32,
    pad1: u32,
}

fn sw(s: u32, k: u32) -> u32 {
    return states[s * STATE_WORDS + k];
}

fn swf(s: u32, k: u32) -> f32 {
    return bitcast<f32>(sw(s, k));
}

fn byte_at(a: u32) -> u32 {
    if a >= VRAM_BYTES {
        return 0u;
    }
    return (mem_word(a >> 2u) >> ((a & 3u) * 8u)) & 0xFFu;
}

// `n` bytes from `a`, little-endian.
fn mem_get(a: u32, n: u32) -> u32 {
    if n == 4u && (a & 3u) == 0u {
        if a + 4u > VRAM_BYTES {
            return 0u;
        }
        return mem_word(a >> 2u);
    }
    var v = 0u;
    for (var k = 0u; k < n; k++) {
        v |= byte_at(a + k) << (8u * k);
    }
    return v;
}

fn unit(v: u32, bits: u32) -> f32 {
    return f32(v) / f32((1u << bits) - 1u);
}

// Bytes a pixel of a format (`radeon_raster::format_code`).
fn fmt_bytes(f: u32) -> u32 {
    switch f {
        case 0u, 1u, 2u: {
            return 4u;
        }
        case 3u, 4u, 5u, 6u, 7u: {
            return 2u;
        }
        default: {
            return 1u;
        }
    }
}

// A stored pixel as RGBA from 0 to 1 (`raster3d::unpack`).
fn unpack(v: u32, f: u32) -> vec4<f32> {
    switch f {
        case 0u: {
            return vec4<f32>(unit((v >> 16u) & 0xFFu, 8u), unit((v >> 8u) & 0xFFu, 8u), unit(v & 0xFFu, 8u), unit(v >> 24u, 8u));
        }
        case 1u: {
            return vec4<f32>(unit((v >> 16u) & 0xFFu, 8u), unit((v >> 8u) & 0xFFu, 8u), unit(v & 0xFFu, 8u), 1.0);
        }
        case 2u: {
            return vec4<f32>(unit(v >> 24u, 8u), unit((v >> 16u) & 0xFFu, 8u), unit((v >> 8u) & 0xFFu, 8u), unit(v & 0xFFu, 8u));
        }
        case 3u: {
            return vec4<f32>(unit((v >> 11u) & 0x1Fu, 5u), unit((v >> 5u) & 0x3Fu, 6u), unit(v & 0x1Fu, 5u), 1.0);
        }
        case 4u: {
            return vec4<f32>(unit((v >> 10u) & 0x1Fu, 5u), unit((v >> 5u) & 0x1Fu, 5u), unit(v & 0x1Fu, 5u), f32((v >> 15u) & 1u));
        }
        case 5u: {
            return vec4<f32>(unit((v >> 8u) & 0xFu, 4u), unit((v >> 4u) & 0xFu, 4u), unit(v & 0xFu, 4u), unit((v >> 12u) & 0xFu, 4u));
        }
        case 8u: {
            return vec4<f32>(0.0, 0.0, 0.0, unit(v & 0xFFu, 8u));
        }
        case 9u: {
            let l = unit(v & 0xFFu, 8u);
            return vec4<f32>(l, l, l, 1.0);
        }
        default: {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
    }
}

// BT.601 video-range Y'CbCr as RGBA, opaque (`raster3d::yuv`).
fn yuv(y: u32, u: u32, v: u32) -> vec4<f32> {
    let c = 1.164 * (f32(y) - 16.0);
    let d = f32(u) - 128.0;
    let e = f32(v) - 128.0;
    let rgb = vec3<f32>(c + 1.596 * e, c - 0.392 * d - 0.813 * e, c + 2.017 * d) / 255.0;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// The colour at (x, y) of a surface (`raster3d::Surface::read`): black
// past the end of video RAM.
fn surface_read(off: u32, pitch: u32, f: u32, x: u32, y: u32) -> vec4<f32> {
    if f == 6u || f == 7u {
        let a = off + y * pitch + (x & ~1u) * 2u;
        if a + 4u > VRAM_BYTES {
            return vec4<f32>(0.0);
        }
        let w = mem_get(a, 4u);
        let b0 = w & 0xFFu;
        let b1 = (w >> 8u) & 0xFFu;
        let b2 = (w >> 16u) & 0xFFu;
        let b3 = w >> 24u;
        var u = b0;
        var y0 = b1;
        var v = b2;
        var y1 = b3;
        if f == 7u {
            u = b1;
            y0 = b0;
            v = b3;
            y1 = b2;
        }
        if (x & 1u) == 0u {
            return yuv(y0, u, v);
        }
        return yuv(y1, u, v);
    }
    let n = fmt_bytes(f);
    let a = off + y * pitch + x * n;
    if a + n > VRAM_BYTES {
        return vec4<f32>(0.0);
    }
    return unpack(mem_get(a, n), f);
}

fn quant(c: f32, bits: u32) -> u32 {
    let m = f32((1u << bits) - 1u);
    return u32(clamp(c, 0.0, 1.0) * m + 0.5);
}

// RGBA as a stored pixel of a target format (`raster3d::pack`).
fn pack_pixel(c: vec4<f32>, f: u32) -> u32 {
    switch f {
        case 0u: {
            return (quant(c.a, 8u) << 24u) | (quant(c.r, 8u) << 16u) | (quant(c.g, 8u) << 8u) | quant(c.b, 8u);
        }
        case 1u: {
            return 0xFF000000u | (quant(c.r, 8u) << 16u) | (quant(c.g, 8u) << 8u) | quant(c.b, 8u);
        }
        case 3u: {
            return (quant(c.r, 5u) << 11u) | (quant(c.g, 6u) << 5u) | quant(c.b, 5u);
        }
        case 4u: {
            return (select(0u, 1u, c.a >= 0.5) << 15u) | (quant(c.r, 5u) << 10u) | (quant(c.g, 5u) << 5u) | quant(c.b, 5u);
        }
        default: {
            return 0u;
        }
    }
}

fn wrap_texel(i: i32, n: u32, w: u32) -> u32 {
    let nn = i32(max(n, 1u));
    switch w {
        case 2u: {
            return u32(clamp(i, 0, nn - 1));
        }
        case 1u: {
            let m = 2 * nn;
            let p = ((i % m) + m) % m;
            if p < nn {
                return u32(p);
            }
            return u32(m - 1 - p);
        }
        default: {
            return u32(((i % nn) + nn) % nn);
        }
    }
}

// Texture unit `n`'s colour at (s, t) (`raster3d::Texture::sample`);
// white when the unit is off.
fn sample(s: u32, n: u32, st: vec2<f32>) -> vec4<f32> {
    let b = S_TEX + 8u * n;
    if sw(s, b) == 0u {
        return vec4<f32>(1.0);
    }
    let off = sw(s, b + 1u);
    let pitch = sw(s, b + 2u);
    let w = sw(s, b + 3u);
    let h = sw(s, b + 4u);
    let f = sw(s, b + 5u);
    let bilinear = sw(s, b + 6u) != 0u;
    let ws = sw(s, b + 7u) & 15u;
    let wt = (sw(s, b + 7u) >> 4u) & 15u;
    let x = st.x * f32(w) - 0.5;
    let y = st.y * f32(h) - 0.5;
    if !bilinear {
        let i = wrap_texel(i32(floor(x + 0.5)), w, ws);
        let j = wrap_texel(i32(floor(y + 0.5)), h, wt);
        return surface_read(off, pitch, f, i, j);
    }
    let fx0 = floor(x);
    let fy0 = floor(y);
    let fx = x - fx0;
    let fy = y - fy0;
    let i = i32(fx0);
    let j = i32(fy0);
    let i0 = wrap_texel(i, w, ws);
    let i1 = wrap_texel(i + 1, w, ws);
    let j0 = wrap_texel(j, h, wt);
    let j1 = wrap_texel(j + 1, h, wt);
    let a = surface_read(off, pitch, f, i0, j0);
    let bb = surface_read(off, pitch, f, i1, j0);
    let c = surface_read(off, pitch, f, i0, j1);
    let d = surface_read(off, pitch, f, i1, j1);
    let top = a + (bb - a) * fx;
    let bottom = c + (d - c) * fx;
    return top + (bottom - top) * fy;
}

// An input of a stage (`radeon_raster::input_code`): the argument, then
// its alpha in every channel (bit 5), then inverted (bit 4).
fn input(code: u32, diffuse: vec4<f32>, specular: vec4<f32>, prev: vec4<f32>, constant: vec4<f32>, t0: vec4<f32>, t1: vec4<f32>) -> vec4<f32> {
    var c: vec4<f32>;
    switch code & 15u {
        case 0u: {
            c = diffuse;
        }
        case 1u: {
            c = specular;
        }
        case 2u: {
            c = t0;
        }
        case 3u: {
            c = t1;
        }
        case 4u: {
            c = prev;
        }
        case 5u: {
            c = constant;
        }
        case 6u: {
            c = vec4<f32>(0.0);
        }
        default: {
            c = vec4<f32>(1.0);
        }
    }
    if (code & 32u) != 0u {
        c = vec4<f32>(c.a);
    }
    if (code & 16u) != 0u {
        c = vec4<f32>(1.0) - c;
    }
    return c;
}

fn apply(op: u32, a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, scale: f32) -> vec4<f32> {
    var v: vec4<f32>;
    switch op {
        case 0u: {
            v = a;
        }
        case 1u: {
            v = a * b;
        }
        case 2u: {
            v = a + b;
        }
        case 3u: {
            v = a + b - vec4<f32>(0.5);
        }
        case 4u: {
            v = a - b;
        }
        case 5u: {
            v = a * c + b * (vec4<f32>(1.0) - c);
        }
        case 6u: {
            v = a * b + c;
        }
        case 7u: {
            v = a * b - c;
        }
        default: {
            v = a * b + c - vec4<f32>(0.5);
        }
    }
    return clamp(v * scale, vec4<f32>(0.0), vec4<f32>(1.0));
}

// The colour the stages make (`raster3d::combine`).
fn combine(s: u32, diffuse: vec4<f32>, specular: vec4<f32>, uv: vec4<f32>) -> vec4<f32> {
    let stages = sw(s, S_STAGES);
    if stages == 0u {
        return diffuse;
    }
    let t0 = sample(s, 0u, uv.xy);
    let t1 = sample(s, 1u, uv.zw);
    var prev = diffuse;
    for (var k = 0u; k < stages; k++) {
        let b = S_STAGE + STAGE_WORDS * k;
        let constant = vec4<f32>(swf(s, b + 10u), swf(s, b + 11u), swf(s, b + 12u), swf(s, b + 13u));
        let ca = input(sw(s, b + 1u), diffuse, specular, prev, constant, t0, t1);
        let cb = input(sw(s, b + 2u), diffuse, specular, prev, constant, t0, t1);
        let cc = input(sw(s, b + 3u), diffuse, specular, prev, constant, t0, t1);
        let color = apply(sw(s, b), ca, cb, cc, swf(s, b + 4u));
        let aa = input(sw(s, b + 6u), diffuse, specular, prev, constant, t0, t1);
        let ab = input(sw(s, b + 7u), diffuse, specular, prev, constant, t0, t1);
        let ac = input(sw(s, b + 8u), diffuse, specular, prev, constant, t0, t1);
        let alpha = apply(sw(s, b + 5u), aa, ab, ac, swf(s, b + 9u));
        prev = vec4<f32>(color.rgb, alpha.a);
    }
    return prev;
}

// `raster3d::Compare::test` by `radeon_raster`'s codes.
fn compare_fn(func: u32, new_v: f32, old_v: f32) -> bool {
    switch func {
        case 0u: {
            return false;
        }
        case 1u: {
            return new_v < old_v;
        }
        case 2u: {
            return new_v <= old_v;
        }
        case 3u: {
            return new_v == old_v;
        }
        case 4u: {
            return new_v >= old_v;
        }
        case 5u: {
            return new_v > old_v;
        }
        case 6u: {
            return new_v != old_v;
        }
        default: {
            return true;
        }
    }
}

// 2^-bits of a depth buffer (16 or 24 bits of depth).
fn depth_scale(bits: u32) -> f32 {
    if bits == 16u {
        return 1.0 / 65536.0;
    }
    return 1.0 / 16777216.0;
}

fn depth_max(bits: u32) -> f32 {
    if bits == 16u {
        return 65535.0;
    }
    return 16777215.0;
}

fn depth_mask(bits: u32) -> u32 {
    if bits == 16u {
        return 0xFFFFu;
    }
    return 0xFFFFFFu;
}
