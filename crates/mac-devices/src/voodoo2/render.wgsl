// The render-pipeline backend: the host's rasteriser covers the triangle
// (its own top-left rule), the fragment shader runs the model's shading,
// alpha test and fog and writes the depth value, and the pipeline's depth
// test and blender (chosen per state) do the rest into an RGBA8 colour
// buffer and a 16-bit unorm depth buffer.

@group(0) @binding(0) var<storage, read> tex: array<u32>;

// The Voodoo2's paths of `common.wgsl`: each TMU has its own 4 MB.
const VSA: bool = false;
const VRAM_BYTES: u32 = 4u;

fn tex_byte(n: u32, a: u32) -> u32 {
    let w = tex[n * TEX_WORDS + ((a >> 2u) & (TEX_WORDS - 1u))];
    return (w >> ((a & 3u) * 8u)) & 0xFFu;
}
@group(0) @binding(1) var<storage, read> pal: array<u32>;
@group(0) @binding(2) var<storage, read> states: array<u32>;
@group(0) @binding(3) var<storage, read> tris: array<f32>;
// Fills: x0, x1, y0, y1, value (5 words, padded to 8).
@group(0) @binding(4) var<storage, read> fills: array<u32>;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) tri: u32,
}

struct FOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

fn flip_h(sb: u32) -> f32 {
    return f32(sw(sb, S_FLIP_H));
}

fn flipped(sb: u32) -> bool {
    return (sw(sb, S_FBZ) & (1u << 17u)) != 0u;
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
        y = flip_h(sb) + 1.0 - y;
    }
    var out: VOut;
    out.pos = vec4<f32>(x / 512.0 - 1.0, 1.0 - y / 512.0, 0.5, 1.0);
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
        py = flip_h(sb) + 1.0 - v.pos.y;
    }
    let xs = i32(floor(px));
    let ys = i32(floor(py));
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
    out.depth = f32(depth) / 65535.0;
    if (alpha & 0x10u) != 0u || (fbz & 0x100u) == 0u {
        // Blended (the blender works on 8 bits a channel), or undithered.
        out.color = vec4<f32>(c) / 255.0;
        if (alpha & 0x10u) == 0u {
            out.color = vec4<f32>(vec3<f32>(rgb565(to565(c)).rgb) / 255.0, f32(c.a) / 255.0);
        }
    } else {
        let d = rgb565(dither565(c, u32(floor(v.pos.x)), u32(floor(v.pos.y)), (fbz & (1u << 11u)) != 0u));
        out.color = vec4<f32>(vec3<f32>(d.rgb) / 255.0, f32(c.a) / 255.0);
    }
    return out;
}

@vertex
fn vs_fill(@builtin(vertex_index) vi: u32, @builtin(instance_index) f: u32) -> VOut {
    let x0 = f32(fills[f * 8u]);
    let x1 = f32(fills[f * 8u + 1u]);
    let y0 = f32(fills[f * 8u + 2u]);
    let y1 = f32(fills[f * 8u + 3u]);
    var x = x0;
    var y = y0;
    // Two triangles of the corners (bit 0 right, bit 1 bottom): 0 1 2,
    // 2 1 3.
    var c = 0u;
    switch vi {
        case 1u, 4u: { c = 1u; }
        case 2u, 3u: { c = 2u; }
        case 5u: { c = 3u; }
        default: { c = 0u; }
    }
    if (c & 1u) != 0u {
        x = x1;
    }
    if (c & 2u) != 0u {
        y = y1;
    }
    var out: VOut;
    out.pos = vec4<f32>(x / 512.0 - 1.0, 1.0 - y / 512.0, 0.5, 1.0);
    out.tri = f;
    return out;
}

@fragment
fn fs_fill(v: VOut) -> FOut {
    let value = fills[v.tri * 8u + 4u];
    var out: FOut;
    out.color = vec4<f32>(vec3<f32>(rgb565(value).rgb) / 255.0, 1.0);
    out.depth = f32(value & 0xFFFFu) / 65535.0;
    return out;
}
