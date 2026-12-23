// The VSA-100's compute shaders: one invocation a destination pixel
// walks the batch's triangles in order and runs the whole of
// `pixel_out` against the card's memory (RGB565, ARGB1555 or ARGB8888,
// 16-bit or 24-bit depth and the stencil above it, linear or tiled);
// `vsa_fill` is `fastfillCMD`, and `vsa_pack` brings the render
// backend's targets back into the card's memory. Pixels of different
// invocations can share a word, so it is written with atomics.

@group(0) @binding(0) var<storage, read_write> mem: array<atomic<u32>>;
@group(0) @binding(1) var<storage, read> pal: array<u32>;
@group(0) @binding(2) var<storage, read> states: array<u32>;
@group(0) @binding(3) var<storage, read> tris: array<f32>;
@group(1) @binding(0) var<uniform> params: Params;
@group(2) @binding(0) var color_tex: texture_2d<f32>;
@group(2) @binding(1) var depth_tex: texture_depth_2d;

fn tex_byte(n: u32, a: u32) -> u32 {
    let b = a % VRAM_BYTES;
    return (atomicLoad(&mem[b >> 2u]) >> ((b & 3u) * 8u)) & 0xFFu;
}

fn mem_get(a: u32, bytes: u32) -> u32 {
    let b = a % VRAM_BYTES;
    if bytes == 4u && (b & 3u) == 0u {
        return atomicLoad(&mem[b >> 2u]);
    }
    if bytes == 2u && (b & 1u) == 0u {
        return (atomicLoad(&mem[b >> 2u]) >> ((b & 2u) * 8u)) & 0xFFFFu;
    }
    var v = 0u;
    for (var k = 0u; k < bytes; k++) {
        v |= tex_byte(0u, a + k) << (8u * k);
    }
    return v;
}

fn mem_put(a: u32, bytes: u32, v: u32) {
    let b = a % VRAM_BYTES;
    if bytes == 4u && (b & 3u) == 0u {
        atomicStore(&mem[b >> 2u], v);
        return;
    }
    if bytes == 2u && (b & 1u) == 0u {
        let sh = (b & 2u) * 8u;
        atomicAnd(&mem[b >> 2u], ~(0xFFFFu << sh));
        atomicOr(&mem[b >> 2u], (v & 0xFFFFu) << sh);
        return;
    }
    for (var k = 0u; k < bytes; k++) {
        let c = (a + k) % VRAM_BYTES;
        let sh = (c & 3u) * 8u;
        atomicAnd(&mem[c >> 2u], ~(0xFFu << sh));
        atomicOr(&mem[c >> 2u], ((v >> (8u * k)) & 0xFFu) << sh);
    }
}

@compute @workgroup_size(8, 8)
fn vsa_raster(@builtin(global_invocation_id) id: vec3<u32>) {
    let xd = params.x0 + id.x;
    let yd = params.y0 + id.y;
    if xd >= params.x1 || yd >= params.y1 {
        return;
    }
    for (var t = params.start; t < params.end; t++) {
        let sb = bitcast<u32>(tf(t, 42u));
        let fbz = sw(sb, S_FBZ);
        // The picture's line that lands on this row (the flip, and with
        // scan-line interleaving the chip's own lines only).
        let ys = src_row(sb, yd);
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
        let bytes = bpp_of(sb);
        let depth = depth_of(sb, s.z, s.w);
        let alpha_planes = (fbz & (1u << 18u)) != 0u;
        let aa = aux_addr(sb, xd, yd);
        let held = mem_get(aa, bytes);
        if (fbz & 0x10u) != 0u && !alpha_planes {
            var source = depth;
            if (fbz & (1u << 20u)) != 0u {
                source = aux_depth(sb, sw(sb, S_ZA));
            }
            if !compare_fn((fbz >> 5u) & 7u, source, aux_depth(sb, held)) {
                continue;
            }
        }
        c = apply_fog(sb, c, s.z, s.w, s.iter_a);
        let ca = col_addr(sb, xd, yd);
        if (alpha & 0x10u) != 0u {
            var d = word_rgba(sb, mem_get(ca, bytes));
            if alpha_planes {
                d.a = i32(held & 0xFFu);
            } else if !deep(sb) {
                d.a = 255;
            }
            c = blend(alpha, c, d);
        }
        if (fbz & 0x200u) != 0u {
            mem_put(ca, bytes, rgba_word(sb, clamp_rgba(c), xd, yd, fbz));
        }
        if (fbz & 0x400u) != 0u {
            var v = u32(depth);
            if alpha_planes {
                v = u32(c.a) & 0xFFFFu;
            } else if deep(sb) {
                // The stencil (the top byte) stays.
                v = (held & 0xFF000000u) | u32(depth);
            }
            mem_put(aa, bytes, v);
        }
    }
}

// `fastfillCMD` over the rectangle: color1 (undithered) and zaColor (all
// 32 bits, stencil too, at 32 bits a pixel).
@compute @workgroup_size(8, 8)
fn vsa_fill(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = params.x0 + id.x;
    let y = params.y0 + id.y;
    if x >= params.x1 || y >= params.y1 {
        return;
    }
    let sb = params.state;
    let fbz = sw(sb, S_FBZ);
    let bytes = bpp_of(sb);
    if (fbz & 0x200u) != 0u {
        mem_put(col_addr(sb, x, y), bytes, rgba_word(sb, argb(sw(sb, S_COLOR1)), x, y, 0u));
    }
    if (fbz & 0x400u) != 0u {
        var za = sw(sb, S_ZA);
        if !deep(sb) {
            za &= 0xFFFFu;
        }
        mem_put(aux_addr(sb, x, y), bytes, za);
    }
}

// The render backend's colour and depth targets back into the card's
// memory, where they differ from it (a pixel no triangle wrote comes
// back as it was, but for what the target cannot hold).
@compute @workgroup_size(8, 8)
fn vsa_pack(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = params.x0 + id.x;
    let y = params.y0 + id.y;
    if x >= params.x1 || y >= params.y1 {
        return;
    }
    let sb = params.state;
    let bytes = bpp_of(sb);
    let p = vec2<i32>(i32(x), i32(y));
    // With scan-line interleaving the targets hold the picture's lines:
    // the chip's own go to its rows.
    var row = y;
    if sli_on(sb) {
        let d = dst_row(sb, y);
        if d < 0 {
            return;
        }
        row = u32(d);
    }
    if (params.flags & 1u) != 0u {
        let f = textureLoad(color_tex, p, 0);
        let c = vec4<i32>(round(f * 255.0));
        let ca = col_addr(sb, x, row);
        let old = mem_get(ca, bytes);
        var v = 0u;
        switch sw(sb, S_RENDER) & 3u {
            case 2u: {
                v = (u32(c.a) << 24u) | (u32(c.r) << 16u) | (u32(c.g) << 8u) | u32(c.b);
            }
            case 1u: {
                v = ((u32(c.r) >> 3u) << 10u) | ((u32(c.g) >> 3u) << 5u) | (u32(c.b) >> 3u);
                if v == (old & 0x7FFFu) {
                    v = old;
                }
            }
            default: {
                v = to565(c);
            }
        }
        if v != old {
            mem_put(ca, bytes, v);
        }
    }
    if (params.flags & 2u) != 0u {
        let aa = aux_addr(sb, x, row);
        let old = mem_get(aa, bytes);
        var scale = 65536.0;
        var v = 0u;
        if deep(sb) {
            scale = 16777216.0;
        }
        let d = u32(textureLoad(depth_tex, p, 0) * scale);
        if deep(sb) {
            v = (old & 0xFF000000u) | (d & 0xFFFFFFu);
        } else {
            v = d & 0xFFFFu;
        }
        if v != old {
            mem_put(aa, bytes, v);
        }
    }
}
