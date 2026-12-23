// The VSA-100's frame buffers in its card memory, for both of its
// modules (`vsa.wgsl`, `vsa_render.wgsl`; each declares `mem_get`). A
// port of `voodoo2.rs`'s `vsa_addr`, `color_at` and `put_color`.

const VSA: bool = true;

struct Params {
    // Triangles `start..end`, or the state of a fill.
    start: u32,
    end: u32,
    // The pixels: x0..x1, y0..y1 (ends exclusive).
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    state: u32,
    // Packing: bit 0 the colour buffer, bit 1 the auxiliary buffer.
    flags: u32,
}

// Bytes a pixel.
fn bpp_of(sb: u32) -> u32 {
    if deep(sb) {
        return 4u;
    }
    return 2u;
}

// A buffer's byte address of pixel (x, y): the address register's bits
// 25-0; the stride register's bits 13-0 the bytes a line, or with bit 15
// tiles (128 bytes by 32 lines, 4 KB each) with bits 6-0 tiles a row.
fn vsa_addr(addr: u32, stride: u32, x: u32, y: u32, bytes: u32) -> u32 {
    let base = addr & 0x3FFFFFFu;
    let xb = x * bytes;
    if (stride & 0x8000u) != 0u {
        let tiles = stride & 0x7Fu;
        return base + ((y >> 5u) * tiles + (xb >> 7u)) * 4096u + (y & 31u) * 128u + (xb & 127u);
    }
    return base + y * (stride & 0x3FFFu) + xb;
}

fn col_addr(sb: u32, x: u32, y: u32) -> u32 {
    return vsa_addr(sw(sb, S_COL_ADDR), sw(sb, S_COL_STRIDE), x, y, bpp_of(sb));
}

fn aux_addr(sb: u32, x: u32, y: u32) -> u32 {
    return vsa_addr(sw(sb, S_AUX_ADDR), sw(sb, S_AUX_STRIDE), x, y, bpp_of(sb));
}

// Scan-line interleaving (`sliCtrl`, see `voodoo2.rs`'s `Sli`): the chip
// draws the picture's lines y with (y & render) == compare and keeps
// only those, one after the other.
fn sli_on(sb: u32) -> bool {
    return (sw(sb, S_SLI) & (1u << 26u)) != 0u;
}

fn sli_owns(sb: u32, y: u32) -> bool {
    let s = sw(sb, S_SLI);
    return (y & (s & 0xFFu)) == ((s >> 8u) & 0xFFu);
}

fn flips(sb: u32) -> bool {
    return (sw(sb, S_FBZ) & (1u << 17u)) != 0u;
}

// The line of the picture that lands on buffer row `yd` (-2: none).
fn src_row(sb: u32, yd: u32) -> i32 {
    var r = i32(yd);
    if flips(sb) {
        r = i32(sw(sb, S_FLIP_H)) - r;
    }
    if sli_on(sb) {
        if r < 0 {
            return -2;
        }
        let s = sw(sb, S_SLI);
        let scan = (s >> 16u) & 0xFFu;
        let band = countOneBits(scan);
        let u = u32(r);
        return i32(((u >> band) << (band + ((s >> 24u) & 3u))) | ((s >> 8u) & 0xFFu) | (u & scan));
    }
    return r;
}

// The buffer row line `ys` of the picture lands on (negative: none, or
// with interleaving another chip's line).
fn dst_row(sb: u32, ys: u32) -> i32 {
    var r = i32(ys);
    if sli_on(sb) {
        if !sli_owns(sb, ys) {
            return -1;
        }
        let s = sw(sb, S_SLI);
        let scan = (s >> 16u) & 0xFFu;
        let band = countOneBits(scan);
        r = i32(((ys >> (band + ((s >> 24u) & 3u))) << band) | (ys & scan));
    }
    if flips(sb) {
        r = i32(sw(sb, S_FLIP_H)) - r;
    }
    return r;
}

// A colour buffer word as (r, g, b, a): alpha 255 where it has none.
fn word_rgba(sb: u32, v: u32) -> vec4<i32> {
    switch sw(sb, S_RENDER) & 3u {
        case 2u: {
            return argb(v);
        }
        case 1u: {
            let r = (v >> 10u) & 31u;
            let g = (v >> 5u) & 31u;
            let b = v & 31u;
            return vec4<i32>(i32((r << 3u) | (r >> 2u)), i32((g << 3u) | (g >> 2u)), i32((b << 3u) | (b >> 2u)), 255);
        }
        default: {
            return rgb565(v & 0xFFFFu);
        }
    }
}

// A clamped colour as a colour buffer word, dithered to 16 bits when
// `fbz` asks.
fn rgba_word(sb: u32, c: vec4<i32>, x: u32, y: u32, fbz: u32) -> u32 {
    let mode = sw(sb, S_RENDER) & 3u;
    if mode == 2u {
        return (u32(c.a) << 24u) | (u32(c.r) << 16u) | (u32(c.g) << 8u) | u32(c.b);
    }
    var p = to565(c);
    if (fbz & 0x100u) != 0u {
        p = dither565(c, x, y, (fbz & (1u << 11u)) != 0u);
    }
    if mode == 1u {
        // RGB565 to 555: green loses its lowest bit.
        return ((p >> 11u) << 10u) | (((p >> 6u) & 31u) << 5u) | (p & 31u);
    }
    return p;
}

// The depth an auxiliary buffer word holds.
fn aux_depth(sb: u32, v: u32) -> i32 {
    if deep(sb) {
        return i32(v & 0xFFFFFFu);
    }
    return i32(v & 0xFFFFu);
}

// The depth as the render backend's Depth32Float holds it (exact).
fn depth_unit(sb: u32, d: i32) -> f32 {
    if deep(sb) {
        return f32(d) / 16777216.0;
    }
    return f32(d) / 65536.0;
}
