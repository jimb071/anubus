// The VSA-100's render-pipeline backend. A run of triangles drawing into
// one pair of buffers is drawn into a 2048x2048 RGBA8 colour target and a
// Depth32Float depth target: `vs_rect`/`fs_unpack` first copy the run's
// rectangle of the card's buffers in (depth exactly, as depth / 2^16 or
// / 2^24), then the host's rasteriser covers each triangle, the fragment
// shader runs the model's shading, alpha test and fog and writes the
// depth value, and the pipeline's depth test and blender (chosen per
// state) do the rest; `vsa_pack` (in `vsa.wgsl`) writes the rectangle
// back into the card's memory. With scan-line interleaving (`sliCtrl`)
// the targets hold the picture's lines unflipped instead of the buffers'
// rows: unpacking and packing map each of the chip's lines to its row,
// and the other chips' lines are left out.

@group(0) @binding(0) var<storage, read> mem: array<u32>;
@group(0) @binding(1) var<storage, read> pal: array<u32>;
@group(0) @binding(2) var<storage, read> states: array<u32>;
@group(0) @binding(3) var<storage, read> tris: array<f32>;
@group(1) @binding(0) var<uniform> params: Params;

fn tex_byte(n: u32, a: u32) -> u32 {
    let b = a % VRAM_BYTES;
    return (mem[b >> 2u] >> ((b & 3u) * 8u)) & 0xFFu;
}

fn mem_get(a: u32, bytes: u32) -> u32 {
    var v = 0u;
    for (var k = 0u; k < bytes; k++) {
        v |= tex_byte(0u, a + k) << (8u * k);
    }
    return v;
}

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) tri: u32,
}

struct FOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// Whether the triangles are flipped into the targets.
fn flipped(sb: u32) -> bool {
    return flips(sb) && !sli_on(sb);
}

fn ndc(x: f32, y: f32) -> vec4<f32> {
    return vec4<f32>(x / 1024.0 - 1.0, 1.0 - y / 1024.0, 0.5, 1.0);
}

@vertex
fn vs_tri(@builtin(vertex_index) vi: u32) -> VOut {
    let t = vi / 3u;
    let k = vi % 3u;
    let sb = bitcast<u32>(tf(t, 42u));
    let x = tf(t, k * 2u);
    var y = tf(t, k * 2u + 1u);
    // Source row y (centre y + 0.5) lands on row flip_h - y.
    if flipped(sb) {
        y = f32(sw(sb, S_FLIP_H)) + 1.0 - y;
    }
    var out: VOut;
    out.pos = ndc(x, y);
    out.tri = t;
    return out;
}

@fragment
fn fs_tri(v: VOut) -> FOut {
    let t = v.tri;
    let sb = bitcast<u32>(tf(t, 42u));
    let fbz = sw(sb, S_FBZ);
    let px = v.pos.x;
    var py = v.pos.y;
    if flipped(sb) {
        py = f32(sw(sb, S_FLIP_H)) + 1.0 - v.pos.y;
    }
    let xs = i32(floor(px));
    let ys = i32(floor(py));
    // The buffer row (the dither's).
    var row = u32(floor(v.pos.y));
    if sli_on(sb) {
        let d = dst_row(sb, u32(ys));
        if d < 0 {
            discard;
        }
        row = u32(d);
    }
    if xs < i32(tf(t, 44u)) || xs >= i32(tf(t, 45u)) || ys < i32(tf(t, 46u)) || ys >= i32(tf(t, 47u)) {
        discard;
    }
    let s = shade(t, sb, px - tf(t, 0u), py - tf(t, 1u));
    if !s.keep {
        discard;
    }
    var c = s.c;
    let alpha = sw(sb, S_ALPHA);
    if (alpha & 1u) != 0u && !compare_fn((alpha >> 1u) & 7u, c.a, i32(alpha >> 24u)) {
        discard;
    }
    let depth = depth_of(sb, s.z, s.w);
    c = clamp_rgba(apply_fog(sb, c, s.z, s.w, s.iter_a));
    var out: FOut;
    out.depth = depth_unit(sb, depth);
    if deep(sb) || (alpha & 0x10u) != 0u {
        // 8 bits a channel, or blended (the blender works on 8 bits a
        // channel and the packing truncates).
        out.color = vec4<f32>(c) / 255.0;
    } else {
        // The 16-bit value the model writes, at 8 bits a channel.
        let w = rgba_word(sb, c, u32(floor(v.pos.x)), row, fbz);
        out.color = vec4<f32>(vec3<f32>(word_rgba(sb, w).rgb) / 255.0, 1.0);
    }
    return out;
}

@vertex
fn vs_rect(@builtin(vertex_index) vi: u32) -> VOut {
    // Two triangles of the corners (bit 0 right, bit 1 bottom): 0 1 2,
    // 2 1 3.
    var c = 0u;
    switch vi {
        case 1u, 4u: { c = 1u; }
        case 2u, 3u: { c = 2u; }
        case 5u: { c = 3u; }
        default: { c = 0u; }
    }
    var x = f32(params.x0);
    var y = f32(params.y0);
    if (c & 1u) != 0u {
        x = f32(params.x1);
    }
    if (c & 2u) != 0u {
        y = f32(params.y1);
    }
    var out: VOut;
    out.pos = ndc(x, y);
    out.tri = 0u;
    return out;
}

// The card's buffers into the targets, at a pixel of the run's rectangle.
@fragment
fn fs_unpack(v: VOut) -> FOut {
    let sb = params.state;
    let x = u32(floor(v.pos.x));
    var y = u32(floor(v.pos.y));
    let bytes = bpp_of(sb);
    var out: FOut;
    if sli_on(sb) {
        let d = dst_row(sb, y);
        if d < 0 {
            out.color = vec4<f32>(0.0);
            out.depth = 0.0;
            return out;
        }
        y = u32(d);
    }
    out.color = vec4<f32>(word_rgba(sb, mem_get(col_addr(sb, x, y), bytes))) / 255.0;
    out.depth = depth_unit(sb, aux_depth(sb, mem_get(aux_addr(sb, x, y), bytes)));
    return out;
}
