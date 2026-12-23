// The compute backend: one invocation a destination pixel walks the
// batch's triangles in order (so overlapping triangles land as the chip
// draws them, without atomics), and runs the whole of `pixel_out` on
// RGB565 colour and 16-bit depth kept a pixel to a u32.

struct Params {
    start: u32,
    end: u32,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    // Fills: the buffer (0-2 colour, 3 aux) and the value.
    buffer: u32,
    value: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> color: array<u32>;
@group(0) @binding(2) var<storage, read_write> aux: array<u32>;
@group(0) @binding(3) var<storage, read> tex: array<u32>;

// The Voodoo2's paths of `common.wgsl`: each TMU has its own 4 MB.
const VSA: bool = false;
const VRAM_BYTES: u32 = 4u;

fn tex_byte(n: u32, a: u32) -> u32 {
    let w = tex[n * TEX_WORDS + ((a >> 2u) & (TEX_WORDS - 1u))];
    return (w >> ((a & 3u) * 8u)) & 0xFFu;
}
@group(0) @binding(4) var<storage, read> pal: array<u32>;
@group(0) @binding(5) var<storage, read> states: array<u32>;
@group(0) @binding(6) var<storage, read> tris: array<f32>;

@compute @workgroup_size(8, 8)
fn raster(@builtin(global_invocation_id) id: vec3<u32>) {
    let xd = params.x0 + id.x;
    let yd = params.y0 + id.y;
    if xd >= params.x1 || yd >= params.y1 {
        return;
    }
    let i = yd * BUF + xd;
    for (var t = params.start; t < params.end; t++) {
        let sb = bitcast<u32>(tf(t, 42u));
        let fbz = sw(sb, S_FBZ);
        // The source row: the flip maps it to this one.
        var ys = i32(yd);
        if (fbz & (1u << 17u)) != 0u {
            ys = i32(sw(sb, S_FLIP_H)) - i32(yd);
        }
        let xs = i32(xd);
        if xs < i32(tf(t, 44u)) || xs >= i32(tf(t, 45u)) || ys < i32(tf(t, 46u)) || ys >= i32(tf(t, 47u)) {
            continue;
        }
        let px = f32(xs) + 0.5;
        let py = f32(ys) + 0.5;
        if !covers(t, px, py) {
            continue;
        }
        let s = shade(t, sb, px - tf(t, 0u), py - tf(t, 1u));
        if !s.keep {
            continue;
        }
        var c = s.c;
        let alpha = sw(sb, S_ALPHA);
        if (alpha & 1u) != 0u && !compare_fn((alpha >> 1u) & 7u, c.a, i32(alpha >> 24u)) {
            continue;
        }
        let depth = depth_of(sb, s.z, s.w);
        let alpha_planes = (fbz & (1u << 18u)) != 0u;
        if (fbz & 0x10u) != 0u && !alpha_planes {
            var source = depth;
            if (fbz & (1u << 20u)) != 0u {
                source = i32(sw(sb, S_ZA) & 0xFFFFu);
            }
            if !compare_fn((fbz >> 5u) & 7u, source, i32(aux[i])) {
                continue;
            }
        }
        c = apply_fog(sb, c, s.z, s.w, s.iter_a);
        let ci = sw(sb, S_BUFFER) * BUF * BUF + i;
        if (alpha & 0x10u) != 0u {
            var d = rgb565(color[ci]);
            if alpha_planes {
                d.a = i32(aux[i] & 0xFFu);
            }
            c = blend(alpha, c, d);
        }
        if (fbz & 0x200u) != 0u {
            let cc = clamp_rgba(c);
            if (fbz & 0x100u) != 0u {
                color[ci] = dither565(cc, xd, yd, (fbz & (1u << 11u)) != 0u);
            } else {
                color[ci] = to565(cc);
            }
        }
        if (fbz & 0x400u) != 0u {
            if alpha_planes {
                aux[i] = u32(c.a) & 0xFFFFu;
            } else {
                aux[i] = u32(depth);
            }
        }
    }
}

@compute @workgroup_size(8, 8)
fn fill(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = params.x0 + id.x;
    let y = params.y0 + id.y;
    if x >= params.x1 || y >= params.y1 {
        return;
    }
    if params.buffer == 3u {
        aux[y * BUF + x] = params.value;
    } else {
        color[params.buffer * BUF * BUF + y * BUF + x] = params.value;
    }
}
