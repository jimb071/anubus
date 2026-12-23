// The Radeon's drawing passes (after `radeon.wgsl`): triangles, and the
// unpacking of a rectangle of the target and depth buffer into the
// render targets.

@group(0) @binding(0) var<storage, read> mem: array<u32>;
@group(0) @binding(1) var<storage, read> states: array<u32>;
@group(0) @binding(2) var<storage, read> tris: array<f32>;
@group(1) @binding(0) var<uniform> params: Params;

fn mem_word(i: u32) -> u32 {
    return mem[i];
}

fn tf(t: u32, k: u32) -> f32 {
    return tris[t * TRI_FLOATS + k];
}

fn ndc(x: f32, y: f32) -> vec4<f32> {
    return vec4<f32>(x / EXTENT * 2.0 - 1.0, 1.0 - y / EXTENT * 2.0, 0.5, 1.0);
}

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) tri: u32,
    // z and q, then colour, specular and both texture coordinates times
    // q: interpolated in screen space and divided by q's, as `raster3d`
    // weights perspective.
    @location(1) @interpolate(linear) zq: vec2<f32>,
    @location(2) @interpolate(linear) col: vec4<f32>,
    @location(3) @interpolate(linear) spec: vec4<f32>,
    @location(4) @interpolate(linear) uv: vec4<f32>,
}

struct FOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@vertex
fn vs_tri(@builtin(vertex_index) vi: u32) -> VOut {
    let t = vi / 3u;
    let at = (vi % 3u) * 16u;
    let q = tf(t, at + 3u);
    var out: VOut;
    out.pos = ndc(tf(t, at), tf(t, at + 1u));
    out.tri = t;
    out.zq = vec2<f32>(tf(t, at + 2u), q);
    out.col = vec4<f32>(tf(t, at + 4u), tf(t, at + 5u), tf(t, at + 6u), tf(t, at + 7u)) * q;
    out.spec = vec4<f32>(tf(t, at + 8u), tf(t, at + 9u), tf(t, at + 10u), tf(t, at + 11u)) * q;
    out.uv = vec4<f32>(tf(t, at + 12u), tf(t, at + 13u), tf(t, at + 14u), tf(t, at + 15u)) * q;
    return out;
}

@fragment
fn fs_tri(v: VOut) -> FOut {
    let t = v.tri;
    let x = floor(v.pos.x);
    let y = floor(v.pos.y);
    // The triangle's pixels within the scissor and the target.
    if x < tf(t, 52u) || y < tf(t, 53u) || x >= tf(t, 54u) || y >= tf(t, 55u) {
        discard;
    }
    let s = bitcast<u32>(tf(t, 48u));
    let r = 1.0 / v.zq.y;
    let src = combine(s, v.col * r, v.spec * r, v.uv * r);
    if !compare_fn(sw(s, S_ALPHA_TEST), src.a, swf(s, S_ALPHA_TEST + 1u)) {
        discard;
    }
    var out: FOut;
    out.color = src;
    let bits = sw(s, S_DEPTH + 2u);
    if bits != 0u {
        // The chip's integer depth (`raster3d`: z clamped, times the
        // largest value, truncated), over 2^bits.
        out.depth = floor(clamp(v.zq.x, 0.0, 1.0) * depth_max(bits)) * depth_scale(bits);
    } else {
        out.depth = 0.0;
    }
    return out;
}

@vertex
fn vs_rect(@builtin(vertex_index) vi: u32) -> VOut {
    // Two triangles of the corners (bit 0 right, bit 1 bottom).
    var c = 0u;
    switch vi {
        case 1u, 4u: {
            c = 1u;
        }
        case 2u, 3u: {
            c = 2u;
        }
        case 5u: {
            c = 3u;
        }
        default: {
            c = 0u;
        }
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
    out.zq = vec2<f32>(0.0, 1.0);
    out.col = vec4<f32>(0.0);
    out.spec = vec4<f32>(0.0);
    out.uv = vec4<f32>(0.0);
    return out;
}

// The target and depth buffer into the render targets at a pixel of the
// rectangle (depth 0 where there is no depth buffer).
@fragment
fn fs_unpack(v: VOut) -> FOut {
    let s = params.state;
    let x = u32(floor(v.pos.x));
    let y = u32(floor(v.pos.y));
    var out: FOut;
    out.color = surface_read(sw(s, S_TARGET), sw(s, S_TARGET + 1u), sw(s, S_TARGET + 2u), x, y);
    let bits = sw(s, S_DEPTH + 2u);
    if bits != 0u {
        let n = bits / 8u;
        let a = sw(s, S_DEPTH) + y * sw(s, S_DEPTH + 1u) + x * n;
        out.depth = f32(mem_get(a, n) & depth_mask(bits)) * depth_scale(bits);
    } else {
        out.depth = 0.0;
    }
    return out;
}
