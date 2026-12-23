// The card's picture as the display shows it, from the GPU's copy of
// video RAM: the frame in its depth (8 bits through the palette, 1-5-5-5,
// 5-6-5, 24 and 32 bits), the video overlay over it where its keys let
// it show, and the hardware cursor over both, as 0x00RRGGBB words. The
// same arithmetic as `Rage128::render_xrgb`, `draw_overlay` and
// `draw_cursor`, so the two agree to the bit. (`VRAM_BYTES` comes first.)

@group(0) @binding(0) var<storage, read> mem: array<u32>;
@group(0) @binding(1) var<storage, read_write> out: array<u32>;
// The words `Rage128::present_words` gives: see there.
@group(0) @binding(2) var<storage, read> p: array<u32>;

const P_W: u32 = 0u;
const P_H: u32 = 1u;
const P_BPP: u32 = 2u;
const P_OFFSET: u32 = 3u;
const P_PITCH: u32 = 4u;
const P_OV: u32 = 5u;
const P_CUR: u32 = 22u;
const P_CLUT: u32 = 32u;

fn byte_at(a: u32) -> u32 {
    if a >= VRAM_BYTES {
        return 0u;
    }
    return (mem[a >> 2u] >> ((a & 3u) * 8u)) & 0xFFu;
}

// `n` bytes from `a`, little-endian.
fn word_at(a: u32, n: u32) -> u32 {
    var v = 0u;
    for (var k = 0u; k < n; k++) {
        v |= byte_at(a + k) << (8u * k);
    }
    return v;
}

fn expand5(c: u32) -> u32 {
    return c * 255u / 31u;
}

fn expand6(c: u32) -> u32 {
    return c * 255u / 63u;
}

fn rgb555(v: u32) -> u32 {
    return expand5((v >> 10u) & 31u) << 16u | expand5((v >> 5u) & 31u) << 8u | expand5(v & 31u);
}

fn rgb565(v: u32) -> u32 {
    return expand5((v >> 11u) & 31u) << 16u | expand6((v >> 5u) & 63u) << 8u | expand5(v & 31u);
}

fn yuv(y: u32, u: u32, v: u32) -> u32 {
    let c = 298 * (i32(y) - 16) + 128;
    let d = i32(u) - 128;
    let e = i32(v) - 128;
    let r = u32(clamp((c + 409 * e) >> 8u, 0, 255));
    let g = u32(clamp((c - 100 * d - 208 * e) >> 8u, 0, 255));
    let b = u32(clamp((c + 516 * d) >> 8u, 0, 255));
    return r << 16u | g << 8u | b;
}

// The frame's pixel at (x, y).
fn frame(x: u32, y: u32) -> u32 {
    let bpp = p[P_BPP];
    let bytes = (bpp + 7u) / 8u;
    let a = p[P_OFFSET] + y * p[P_PITCH] + x * bytes;
    if a + bytes > VRAM_BYTES {
        return 0u;
    }
    let v = word_at(a, bytes);
    switch bpp {
        case 8u: {
            return p[P_CLUT + v];
        }
        case 15u: {
            return rgb555(v);
        }
        case 16u: {
            return rgb565(v);
        }
        default: {
            return v & 0xFFFFFFu;
        }
    }
}

// Whether the colour `c` is inside the graphics key's range, in the
// bits of a channel the frame's depth holds.
fn inside(c: u32) -> bool {
    let low = p[P_OV + 15u];
    let high = p[P_OV + 16u];
    let bpp = p[P_BPP];
    for (var k = 0u; k < 3u; k++) {
        let shift = 16u - 8u * k;
        var m = 0xFFu;
        if bpp == 15u || (bpp == 16u && k != 1u) {
            m = 0xF8u;
        } else if bpp == 16u {
            m = 0xFCu;
        }
        let v = (c >> shift) & m;
        if v < ((low >> shift) & m) || v > ((high >> shift) & m) {
            return false;
        }
    }
    return true;
}

fn key_test(f: u32, c: u32) -> bool {
    switch f & 7u {
        case 1u: {
            return true;
        }
        case 4u: {
            return inside(c);
        }
        case 5u: {
            return !inside(c);
        }
        default: {
            return false;
        }
    }
}

// The overlay over pixel (x, y) holding `c`.
fn overlay(x: i32, y: i32, c: u32) -> u32 {
    let o = P_OV;
    if p[o] == 0u {
        return c;
    }
    let x0 = bitcast<i32>(p[o + 1u]);
    let y0 = bitcast<i32>(p[o + 2u]);
    let x1 = bitcast<i32>(p[o + 3u]);
    let y1 = bitcast<i32>(p[o + 4u]);
    if x < x0 || x >= x1 || y < y0 || y >= y1 {
        return c;
    }
    let key = p[o + 14u];
    let video = (key & 7u) == 1u;
    let graphics = key_test(key >> 4u, c);
    var shows = video || graphics;
    if (key & (1u << 8u)) != 0u {
        shows = video && graphics;
    }
    if !shows {
        return c;
    }
    let format = p[o + 5u];
    let sw = p[o + 6u];
    let sh = p[o + 7u];
    let sy = u32(y - y0) * sh / u32(y1 - y0);
    let sx = p[o + 8u] + u32(x - x0) * sw / u32(x1 - x0);
    let plane0 = p[o + 9u];
    let row = plane0 + sy * p[o + 12u];
    switch format {
        case 3u: {
            return rgb555(word_at(row + 2u * sx, 2u));
        }
        case 4u: {
            return rgb565(word_at(row + 2u * sx, 2u));
        }
        case 6u: {
            return word_at(row + 4u * sx, 4u) & 0xFFFFFFu;
        }
        case 10u: {
            let ci = (sy / 2u) * p[o + 13u] + sx / 2u;
            return yuv(byte_at(row + sx), byte_at(p[o + 10u] + ci), byte_at(p[o + 11u] + ci));
        }
        case 11u, 12u: {
            let at = row + 4u * (sx / 2u);
            let b0 = byte_at(at);
            let b1 = byte_at(at + 1u);
            let b2 = byte_at(at + 2u);
            let b3 = byte_at(at + 3u);
            if format == 11u {
                return yuv(select(b0, b2, (sx & 1u) == 1u), b1, b3);
            }
            return yuv(select(b1, b3, (sx & 1u) == 1u), b0, b2);
        }
        default: {
            return c;
        }
    }
}

// The cursor over pixel (x, y) holding `c`.
fn cursor(x: i32, y: i32, c: u32) -> u32 {
    let q = P_CUR;
    if p[q] == 0u {
        return c;
    }
    let base = p[q + 1u];
    let px = bitcast<i32>(p[q + 2u]);
    let py = bitcast<i32>(p[q + 3u]);
    let ox = bitcast<i32>(p[q + 4u]);
    let oy = bitcast<i32>(p[q + 5u]);
    let mode = p[q + 6u];
    let col = x - px + ox;
    let row = y - py;
    if row < 0 || row >= 64 - oy || col < ox || col >= 64 {
        return c;
    }
    if mode != 0u {
        let argb = word_at(base + (u32(row) * 64u + u32(col)) * 4u, 4u);
        let a = argb >> 24u;
        if a == 0u {
            return c;
        }
        var v = 0u;
        for (var k = 0u; k < 3u; k++) {
            let shift = 8u * k;
            var s = (argb >> shift) & 0xFFu;
            let d = (c >> shift) & 0xFFu;
            if mode != 3u {
                s = s * a / 255u;
            }
            v |= min(s + d * (255u - a) / 255u, 255u) << shift;
        }
        return v;
    }
    let line = base + u32(row) * 16u;
    let shift = 7u - u32(col) % 8u;
    let and = ((byte_at(line + u32(col) / 8u) >> shift) & 1u) != 0u;
    let xor = ((byte_at(line + 8u + u32(col) / 8u) >> shift) & 1u) != 0u;
    if and {
        if xor {
            return ~c & 0xFFFFFFu;
        }
        return c;
    }
    if xor {
        return p[q + 8u];
    }
    return p[q + 7u];
}

@compute @workgroup_size(8, 8)
fn present(@builtin(global_invocation_id) id: vec3<u32>) {
    let w = p[P_W];
    if id.x >= w || id.y >= p[P_H] {
        return;
    }
    var c = frame(id.x, id.y);
    c = overlay(i32(id.x), i32(id.y), c);
    c = cursor(i32(id.x), i32(id.y), c);
    out[id.y * w + id.x] = c;
}
