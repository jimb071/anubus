// The Voodoo2's pixel pipeline in WGSL, shared by the render-pipeline and
// compute backends of the Voodoo2 and of the VSA-100. A port of
// `voodoo2.rs` (`shade`, `texture`, `sample`, `texel`, `ncc`, `combine`,
// `tmu_combine`, `fbi_combine_ext`, `tmu_combine_ext`, `pixel_out`'s fog,
// `blend`, `dither565`) in f32 where the model uses f64. Each module that
// includes it declares `pal`, `states` and `tris`, `const VSA: bool`
// (the VSA-100's paths: textures in the card's memory, ARGB8888 texels,
// 2048-texel levels, the extended combines, 24-bit depth),
// `const VRAM_BYTES: u32` and `fn tex_byte(n: u32, a: u32) -> u32` (a
// byte of TMU `n`'s texture memory, or of the card's on a VSA-100).

const BUF: u32 = 1024u;
const STATE_WORDS: u32 = 184u;
const TRI_FLOATS: u32 = 48u;
const S_FCP: u32 = 0u;
const S_FBZ: u32 = 1u;
const S_ALPHA: u32 = 2u;
const S_FOG: u32 = 3u;
const S_FOG_COLOR: u32 = 4u;
const S_COLOR0: u32 = 5u;
const S_COLOR1: u32 = 6u;
const S_CHROMA: u32 = 7u;
const S_ZA: u32 = 8u;
const S_BUFFER: u32 = 9u;
const S_FLIP_H: u32 = 10u;
const S_COMBINE: u32 = 11u;
const S_RENDER: u32 = 12u;
const S_COL_ADDR: u32 = 13u;
const S_COL_STRIDE: u32 = 14u;
const S_AUX_ADDR: u32 = 15u;
const S_FOG_TABLE: u32 = 16u;
const S_TMU0: u32 = 48u;
const S_AUX_STRIDE: u32 = 176u;
const S_TMU_VSA: u32 = 177u;
const S_SLI: u32 = 183u;
// TMU registers from textureMode.
const R_T_LOD: u32 = 1u;
const R_TEX_BASE: u32 = 3u;
const R_TREX_INIT1: u32 = 8u;
const R_NCC0: u32 = 9u;
const TMU_CONFIG: u32 = 0x51u;
const TEX_WORDS: u32 = 1048576u;

var<private> DITHER_4X4: array<i32, 16> = array<i32, 16>(0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5);
var<private> DITHER_2X2: array<i32, 16> = array<i32, 16>(8, 10, 8, 10, 11, 9, 11, 9, 8, 10, 8, 10, 11, 9, 11, 9);

fn sw(sb: u32, k: u32) -> u32 {
    return states[sb * STATE_WORDS + k];
}

fn tmu_reg(n: u32, sb: u32, k: u32) -> u32 {
    return states[sb * STATE_WORDS + S_TMU0 + n * 64u + k];
}

fn tf(t: u32, k: u32) -> f32 {
    return tris[t * TRI_FLOATS + k];
}

// Plane `k` (R G B Z A W, TMU0 S T W, TMU1 S T W) at (dx, dy) from A.
fn plane(t: u32, k: u32, dx: f32, dy: f32) -> f32 {
    let b = 6u + k * 3u;
    return tf(t, b) + tf(t, b + 1u) * dx + tf(t, b + 2u) * dy;
}

// 0xAARRGGBB as (r, g, b, a).
fn argb(v: u32) -> vec4<i32> {
    return vec4<i32>(i32((v >> 16u) & 0xFFu), i32((v >> 8u) & 0xFFu), i32(v & 0xFFu), i32(v >> 24u));
}

fn clamp_rgba(c: vec4<i32>) -> vec4<i32> {
    return clamp(c, vec4<i32>(0), vec4<i32>(255));
}

fn rgb565(c: u32) -> vec4<i32> {
    let r = (c >> 11u) & 31u;
    let g = (c >> 5u) & 63u;
    let b = c & 31u;
    return vec4<i32>(i32((r << 3u) | (r >> 2u)), i32((g << 2u) | (g >> 4u)), i32((b << 3u) | (b >> 2u)), 255);
}

fn to565(c: vec4<i32>) -> u32 {
    return ((u32(c.r) >> 3u) << 11u) | ((u32(c.g) >> 2u) << 5u) | (u32(c.b) >> 3u);
}

fn dither565(c: vec4<i32>, x: u32, y: u32, two: bool) -> u32 {
    let i = (y & 3u) * 4u + (x & 3u);
    var d = DITHER_4X4[i];
    if two {
        d = DITHER_2X2[i];
    }
    let r = ((((c.r << 1u) - (c.r >> 4u) + (c.r >> 7u) + d) >> 1u) >> 3u);
    let g = ((((c.g << 2u) - (c.g >> 4u) + (c.g >> 6u) + d) >> 2u) >> 2u);
    let b = ((((c.b << 1u) - (c.b >> 4u) + (c.b >> 7u) + d) >> 1u) >> 3u);
    return (u32(r) << 11u) | (u32(g) << 5u) | u32(b);
}

fn compare_fn(f: u32, a: i32, b: i32) -> bool {
    switch f {
        case 0u: { return false; }
        case 1u: { return a < b; }
        case 2u: { return a == b; }
        case 3u: { return a <= b; }
        case 4u: { return a > b; }
        case 5u: { return a != b; }
        case 6u: { return a >= b; }
        default: { return true; }
    }
}

// W as the chip's 16-bit depth float.
fn w_float(w: f32) -> i32 {
    if !(w > -2.3283064e-10 && w < 1.0) {
        if w != w {
            return 0xFFFF;
        }
        return 0;
    }
    let t = u32(clamp(w * 4294967296.0, 0.0, 4294967040.0));
    if (t & 0xFFFF0000u) == 0u {
        return 0xFFFF;
    }
    let e = countLeadingZeros(t);
    return min(i32(((e << 12u) | ((~t >> (19u - e)) & 0xFFFu)) + 1u), 0xFFFF);
}

// A VSA-100 drawing 32 bits a pixel (ARGB8888, 24-bit depth).
fn deep(sb: u32) -> bool {
    return VSA && (sw(sb, S_RENDER) & 3u) == 2u;
}

// TMU `n`'s levels go to 2048 a side (a VSA-100's `tLOD` bit 30).
fn big_tex(n: u32, sb: u32) -> bool {
    return VSA && (tmu_reg(n, sb, R_T_LOD) & (1u << 30u)) != 0u;
}

fn level_size(lod_reg: u32, lod: u32, big: bool) -> vec2<u32> {
    let aspect = (lod_reg >> 21u) & 3u;
    var top = 256u;
    if big {
        top = 2048u;
    }
    let wide = max(top >> lod, 1u);
    let narrow = max(wide >> aspect, 1u);
    if (lod_reg & (1u << 20u)) != 0u {
        return vec2<u32>(wide, narrow);
    }
    return vec2<u32>(narrow, wide);
}

fn ext(v: u32, bits: u32) -> i32 {
    return i32(v * 255u / ((1u << bits) - 1u));
}

fn ncc(n: u32, sb: u32, v: u32, a: i32) -> vec4<i32> {
    var base = R_NCC0;
    if (tmu_reg(n, sb, 0u) & 0x20u) != 0u {
        base += 12u;
    }
    let yi = v >> 4u;
    let y = i32((tmu_reg(n, sb, base + yi / 4u) >> (8u * (yi % 4u))) & 0xFFu);
    let ie = tmu_reg(n, sb, base + 4u + ((v >> 2u) & 3u));
    let qe = tmu_reg(n, sb, base + 8u + (v & 3u));
    let i = vec3<i32>(
        (i32((ie >> 18u) & 0x1FFu) << 23u) >> 23u,
        (i32((ie >> 9u) & 0x1FFu) << 23u) >> 23u,
        (i32(ie & 0x1FFu) << 23u) >> 23u,
    );
    let q = vec3<i32>(
        (i32((qe >> 18u) & 0x1FFu) << 23u) >> 23u,
        (i32((qe >> 9u) & 0x1FFu) << 23u) >> 23u,
        (i32(qe & 0x1FFu) << 23u) >> 23u,
    );
    let c = clamp(vec3<i32>(y) + i + q, vec3<i32>(0), vec3<i32>(255));
    return vec4<i32>(c, a);
}

// A VSA-100's `texBaseAddr` as a byte address (bits 24-4, and bit 1
// standing for address bit 25).
fn tex_base_vsa(v: u32) -> u32 {
    return (v & 0x1FFFFF0u) | ((v & 2u) << 24u);
}

// Where level `lod` of TMU `n`'s texture starts: the levels follow one
// another from the base, or on a VSA-100 with `tLOD` bit 24 levels 1-3
// start at their own bases (texBaseAddr1, 2, 38).
fn level_start(n: u32, sb: u32, lod: u32, bpp: u32) -> u32 {
    let lod_reg = tmu_reg(n, sb, R_T_LOD);
    let big = big_tex(n, sb);
    if !VSA {
        var offset = 0u;
        for (var l = 0u; l < lod; l++) {
            let s = level_size(lod_reg, l, false);
            offset += s.x * s.y * bpp;
        }
        return (tmu_reg(n, sb, R_TEX_BASE) & 0x3FFFFFu) * 8u + offset;
    }
    let multi = (lod_reg & (1u << 24u)) != 0u;
    var addr = tex_base_vsa(tmu_reg(n, sb, R_TEX_BASE));
    for (var l = 0u; l <= lod; l++) {
        if multi && l >= 1u && l <= 3u {
            addr = tex_base_vsa(tmu_reg(n, sb, R_TEX_BASE + l));
        }
        if l == lod {
            break;
        }
        let s = level_size(lod_reg, l, big);
        addr += s.x * s.y * bpp;
    }
    return addr;
}

fn texel(n: u32, sb: u32, lod: u32, x: u32, y: u32) -> vec4<i32> {
    let mode = tmu_reg(n, sb, 0u);
    let lod_reg = tmu_reg(n, sb, R_T_LOD);
    let format = (mode >> 8u) & 0xFu;
    var bpp = 1u;
    if VSA && format == 15u {
        bpp = 4u;
    } else if format >= 8u {
        bpp = 2u;
    }
    let w = level_size(lod_reg, lod, big_tex(n, sb)).x;
    var addr = level_start(n, sb, lod, bpp) + (y * w + x) * bpp;
    if VSA {
        addr = addr % VRAM_BYTES;
    } else {
        addr = addr & (TEX_WORDS * 4u - 1u);
    }
    var v = 0u;
    for (var k = 0u; k < bpp; k++) {
        v |= tex_byte(n, addr + k) << (8u * k);
    }
    if VSA && format == 15u {
        return argb(v);
    }
    switch format {
        case 0u: { return vec4<i32>(ext(v >> 5u, 3u), ext((v >> 2u) & 7u, 3u), ext(v & 3u, 2u), 255); }
        case 1u: { return ncc(n, sb, v & 0xFFu, 255); }
        case 9u: { return ncc(n, sb, v & 0xFFu, i32(v >> 8u)); }
        case 2u: { return vec4<i32>(i32(v)); }
        case 3u: { return vec4<i32>(i32(v), i32(v), i32(v), 255); }
        case 4u: {
            let i = ext(v & 15u, 4u);
            return vec4<i32>(i, i, i, ext(v >> 4u, 4u));
        }
        case 5u: {
            let c = argb(pal[n * 256u + (v & 0xFFu)]);
            return vec4<i32>(c.rgb, 255);
        }
        case 6u: {
            let e = pal[n * 256u + (v & 0xFFu)];
            return vec4<i32>(ext((e >> 12u) & 63u, 6u), ext((e >> 6u) & 63u, 6u), ext(e & 63u, 6u), ext((e >> 18u) & 63u, 6u));
        }
        case 8u: { return vec4<i32>(ext((v >> 5u) & 7u, 3u), ext((v >> 2u) & 7u, 3u), ext(v & 3u, 2u), i32(v >> 8u)); }
        case 10u: { return rgb565(v); }
        case 11u: {
            var a = 0;
            if (v & 0x8000u) != 0u {
                a = 255;
            }
            return vec4<i32>(ext((v >> 10u) & 31u, 5u), ext((v >> 5u) & 31u, 5u), ext(v & 31u, 5u), a);
        }
        case 12u: { return vec4<i32>(ext((v >> 8u) & 15u, 4u), ext((v >> 4u) & 15u, 4u), ext(v & 15u, 4u), ext(v >> 12u, 4u)); }
        case 13u: { return vec4<i32>(i32(v & 0xFFu), i32(v & 0xFFu), i32(v & 0xFFu), i32(v >> 8u)); }
        case 14u: {
            let c = argb(pal[n * 256u + (v & 0xFFu)]);
            return vec4<i32>(c.rgb, i32(v >> 8u));
        }
        default: { return vec4<i32>(0); }
    }
}

fn wrap(v: i32, size: u32, clamp_it: bool) -> u32 {
    if clamp_it {
        return u32(clamp(v, 0, i32(size) - 1));
    }
    return u32(v) & (size - 1u);
}

fn sample(n: u32, sb: u32, lod: u32, s_in: f32, t_in: f32, bilinear: bool) -> vec4<i32> {
    let mode = tmu_reg(n, sb, 0u);
    let size = level_size(tmu_reg(n, sb, R_T_LOD), lod, big_tex(n, sb));
    let scale = f32(1u << lod);
    let s = s_in / scale;
    let t = t_in / scale;
    let cs = (mode & 0x40u) != 0u;
    let ct = (mode & 0x80u) != 0u;
    if !bilinear {
        return texel(n, sb, lod, wrap(i32(floor(s)), size.x, cs), wrap(i32(floor(t)), size.y, ct));
    }
    let fs = s - 0.5;
    let ft = t - 0.5;
    let x0 = floor(fs);
    let y0 = floor(ft);
    let ax = fs - x0;
    let ay = ft - y0;
    let xi = i32(x0);
    let yi = i32(y0);
    let p00 = vec4<f32>(texel(n, sb, lod, wrap(xi, size.x, cs), wrap(yi, size.y, ct)));
    let p10 = vec4<f32>(texel(n, sb, lod, wrap(xi + 1, size.x, cs), wrap(yi, size.y, ct)));
    let p01 = vec4<f32>(texel(n, sb, lod, wrap(xi, size.x, cs), wrap(yi + 1, size.y, ct)));
    let p11 = vec4<f32>(texel(n, sb, lod, wrap(xi + 1, size.x, cs), wrap(yi + 1, size.y, ct)));
    let top = p00 * (1.0 - ax) + p10 * ax;
    let bot = p01 * (1.0 - ax) + p11 * ax;
    return vec4<i32>(round(top * (1.0 - ay) + bot * ay));
}

// One channel of a TMU's combine unit (base 12 colour, 21 alpha).
fn tmu_part(mode: u32, base: u32, o: i32, l: i32, oa: i32, la: i32) -> i32 {
    var v = o;
    if ((mode >> base) & 1u) != 0u {
        v = 0;
    }
    if ((mode >> (base + 1u)) & 1u) != 0u {
        v -= l;
    }
    var f = 0;
    switch (mode >> (base + 2u)) & 7u {
        case 1u: { f = l; }
        case 2u: { f = oa; }
        case 3u: { f = la; }
        default: { f = 0; }
    }
    if ((mode >> (base + 5u)) & 1u) == 0u {
        f ^= 0xFF;
    }
    v = (v * (f + 1)) >> 8u;
    if ((mode >> (base + 6u)) & 1u) != 0u {
        v += l;
    }
    if ((mode >> (base + 7u)) & 1u) != 0u {
        v += la;
    }
    v = clamp(v, 0, 255);
    if ((mode >> (base + 8u)) & 1u) != 0u {
        v ^= 0xFF;
    }
    return v;
}

fn tmu_combine(mode: u32, other: vec4<i32>, local: vec4<i32>) -> vec4<i32> {
    return vec4<i32>(
        tmu_part(mode, 12u, other.r, local.r, other.a, local.a),
        tmu_part(mode, 12u, other.g, local.g, other.a, local.a),
        tmu_part(mode, 12u, other.b, local.b, other.a, local.a),
        tmu_part(mode, 21u, other.a, local.a, other.a, local.a),
    );
}

// A VSA-100 TMU's extended combine (`combineMode` with bit 31), or 0.
fn tmu_ext_mode(n: u32, sb: u32) -> u32 {
    if !VSA {
        return 0u;
    }
    let cm = sw(sb, S_TMU_VSA + n * 3u + 2u);
    if (cm & 0x80000000u) != 0u {
        return cm;
    }
    return 0u;
}

// TMU `n`'s output at (dx, dy) from vertex A, `other` the TMU upstream's,
// `iter` the iterated colour (an input of a VSA-100's extended combine).
fn texture(n: u32, sb: u32, t: u32, dx: f32, dy: f32, other: vec4<i32>, iter: vec4<i32>) -> vec4<i32> {
    let mode = tmu_reg(n, sb, 0u);
    if n == 0u && (tmu_reg(n, sb, R_TREX_INIT1) & (1u << 18u)) != 0u {
        return vec4<i32>(i32((TMU_CONFIG >> 16u) & 0xFFu), i32((TMU_CONFIG >> 8u) & 0xFFu), i32(TMU_CONFIG & 0xFFu), 255);
    }
    let k = 6u + n * 3u;
    let persp = (mode & 1u) != 0u;
    let st0 = st_at(t, k, dx, dy, persp);
    let st1 = st_at(t, k, dx + 1.0, dy, persp);
    let st2 = st_at(t, k, dx, dy + 1.0, persp);
    let rate = max(max(abs(st1.x - st0.x), abs(st1.y - st0.y)), max(abs(st2.x - st0.x), abs(st2.y - st0.y)));
    let lod_reg = tmu_reg(n, sb, R_T_LOD);
    let lodmin = f32(lod_reg & 0x3Fu) / 4.0;
    let lodmax = f32((lod_reg >> 6u) & 0x3Fu) / 4.0;
    let bias = f32((i32((lod_reg >> 12u) & 0x3Fu) << 26u) >> 26u) / 4.0;
    var lod_f = -8.0 + bias;
    if rate > 0.0 {
        lod_f = log2(rate) + bias;
    }
    let minify = lod_f > 0.0;
    var top = 8u;
    if big_tex(n, sb) {
        top = 11u;
    }
    let lod = min(u32(floor(clamp(lod_f, lodmin, max(lodmax, lodmin)))), top);
    var bilinear = (mode & 4u) != 0u;
    if minify {
        bilinear = (mode & 2u) != 0u;
    }
    var local = vec4<i32>(0);
    // Compressed texels (a VSA-100's textureMode bit 31) are not drawn.
    if !(VSA && (mode & 0x80000000u) != 0u) {
        local = sample(n, sb, lod, st0.x, st0.y, bilinear);
    }
    let ext = tmu_ext_mode(n, sb);
    if ext != 0u {
        let ck = argb(sw(sb, S_TMU_VSA + n * 3u));
        let cr = argb(sw(sb, S_TMU_VSA + n * 3u + 1u));
        return tmu_combine_ext(ext, mode, other, local, iter, ck, cr);
    }
    return tmu_combine(mode, other, local);
}

// S and T of a TMU (planes from `k`) at (dx, dy), divided by W with
// perspective correction.
fn st_at(t: u32, k: u32, dx: f32, dy: f32, persp: bool) -> vec2<f32> {
    let s = plane(t, k, dx, dy);
    let tt = plane(t, k + 1u, dx, dy);
    let w = plane(t, k + 2u, dx, dy);
    if persp && w != 0.0 {
        return vec2<f32>(s / w, tt / w);
    }
    return vec2<f32>(s, tt);
}

// Whether TMU0's combine reads TMU1's output.
fn tmu0_uses_other(sb: u32) -> bool {
    // (The extended combine can select it anywhere: taken as read.)
    if tmu_ext_mode(0u, sb) != 0u {
        return true;
    }
    let mode = tmu_reg(0u, sb, 0u);
    if (tmu_reg(0u, sb, R_TREX_INIT1) & (1u << 18u)) != 0u {
        return false;
    }
    let c = ((mode >> 12u) & 1u) == 0u || ((mode >> 14u) & 7u) == 2u;
    let a = ((mode >> 21u) & 1u) == 0u || ((mode >> 23u) & 7u) == 2u;
    return c || a;
}

fn fbi_part(fcp: u32, base: u32, o: i32, l: i32, oa: i32, la: i32, ta: i32, tc: i32) -> i32 {
    var v = o;
    if ((fcp >> base) & 1u) != 0u {
        v = 0;
    }
    if ((fcp >> (base + 1u)) & 1u) != 0u {
        v -= l;
    }
    var f = 0;
    switch (fcp >> (base + 2u)) & 7u {
        case 1u: { f = l; }
        case 2u: { f = oa; }
        case 3u: { f = la; }
        case 4u: { f = ta; }
        case 5u: { f = tc; }
        default: { f = 0; }
    }
    if ((fcp >> (base + 5u)) & 1u) == 0u {
        f ^= 0xFF;
    }
    v = (v * (f + 1)) >> 8u;
    switch (fcp >> (base + 6u)) & 3u {
        case 1u: { v += l; }
        case 2u: { v += la; }
        default: {}
    }
    v = clamp(v, 0, 255);
    if ((fcp >> (base + 8u)) & 1u) != 0u {
        v ^= 0xFF;
    }
    return v;
}

fn combine(fcp: u32, other: vec4<i32>, local: vec4<i32>, tx: vec4<i32>) -> vec4<i32> {
    return vec4<i32>(
        fbi_part(fcp, 8u, other.r, local.r, other.a, local.a, tx.a, tx.r),
        fbi_part(fcp, 8u, other.g, local.g, other.a, local.a, tx.a, tx.g),
        fbi_part(fcp, 8u, other.b, local.b, other.a, local.a, tx.a, tx.b),
        fbi_part(fcp, 17u, other.a, local.a, other.a, local.a, tx.a, tx.a),
    );
}

struct Shaded {
    c: vec4<i32>,
    z: f32,
    w: f32,
    iter_a: i32,
    // false: the chroma key threw it away.
    keep: bool,
}

// A pixel of triangle `t` at (dx, dy) from vertex A, up to the FBI's
// combine (`shade` in the model).
fn shade(t: u32, sb: u32, dx: f32, dy: f32) -> Shaded {
    let fcp = sw(sb, S_FCP);
    let iterated = clamp_rgba(vec4<i32>(
        i32(plane(t, 0u, dx, dy)),
        i32(plane(t, 1u, dx, dy)),
        i32(plane(t, 2u, dx, dy)),
        i32(plane(t, 4u, dx, dy)),
    ));
    let z = plane(t, 3u, dx, dy);
    let w = plane(t, 5u, dx, dy);
    var tx = vec4<i32>(0);
    if (fcp & (1u << 27u)) != 0u {
        var up = vec4<i32>(0);
        if tmu0_uses_other(sb) {
            up = texture(1u, sb, t, dx, dy, vec4<i32>(0), iterated);
        }
        tx = texture(0u, sb, t, dx, dy, up, iterated);
    }
    let c0 = argb(sw(sb, S_COLOR0));
    let c1 = argb(sw(sb, S_COLOR1));
    // A VSA-100's extended combine, when on; the chroma key against what
    // it takes as "other".
    let cm = sw(sb, S_COMBINE);
    if VSA && (cm & 0x80000000u) != 0u {
        var out: Shaded;
        out.z = z;
        out.w = w;
        out.iter_a = iterated.a;
        out.keep = true;
        if (sw(sb, S_FBZ) & 2u) != 0u {
            var other = iterated;
            switch cm & 7u {
                case 1u: { other = tx; }
                case 2u: { other = c1; }
                default: {}
            }
            if all(other.rgb == argb(sw(sb, S_CHROMA)).rgb) {
                out.keep = false;
            }
        }
        out.c = fbi_combine_ext(cm, fcp, iterated, tx, c0, c1, z, w);
        return out;
    }
    var other = iterated;
    switch fcp & 3u {
        case 1u: { other = tx; }
        case 2u: { other = c1; }
        default: {}
    }
    var other_a = iterated.a;
    switch (fcp >> 2u) & 3u {
        case 1u: { other_a = tx.a; }
        case 2u: { other_a = c1.a; }
        default: {}
    }
    var local = iterated;
    let sel = (fcp >> 7u) & 1u;
    if (sel != 0u && (tx.a & 0x80) != 0) || (sel == 0u && ((fcp >> 4u) & 1u) != 0u) {
        local = c0;
    }
    var local_a = iterated.a;
    switch (fcp >> 5u) & 3u {
        case 1u: { local_a = c0.a; }
        case 2u: { local_a = (i32(clamp(z, -2147483648.0, 2147483520.0)) >> 4u) & 0xFF; }
        default: {}
    }
    other.a = other_a;
    local.a = local_a;
    var out: Shaded;
    out.z = z;
    out.w = w;
    out.iter_a = iterated.a;
    out.keep = true;
    let fbz = sw(sb, S_FBZ);
    if (fbz & 2u) != 0u {
        let key = argb(sw(sb, S_CHROMA));
        if all(other.rgb == key.rgb) {
            out.keep = false;
        }
    }
    out.c = combine(fcp, other, local, tx);
    return out;
}

// The pixel's depth value (Z, or W as the depth float; plus the bias). At
// 32 bits a pixel (a VSA-100) 24 bits: Z's eight fraction bits below, W's
// float and the bias moved up as far.
fn depth_of(sb: u32, z: f32, w: f32) -> i32 {
    let fbz = sw(sb, S_FBZ);
    var shift = 0u;
    var top = 0xFFFF;
    if deep(sb) {
        shift = 8u;
        top = 0xFFFFFF;
    }
    var d = 0;
    if (fbz & 8u) != 0u {
        d = w_float(w) << shift;
    } else if deep(sb) {
        d = clamp(i32(clamp(z * 256.0, -1.0, 16777216.0)), 0, 0xFFFFFF);
    } else {
        d = clamp(i32(clamp(z, -1.0, 65536.0)), 0, 0xFFFF);
    }
    if (fbz & (1u << 16u)) != 0u {
        let bias = (i32(sw(sb, S_ZA) & 0xFFFFu) << 16u) >> 16u;
        d = clamp(d + (bias << shift), 0, top);
    }
    return d;
}

fn fog_table(sb: u32, w: f32) -> i32 {
    let wf = u32(w_float(w));
    let idx = wf >> 10u;
    let r = sw(sb, S_FOG_TABLE + idx / 2u);
    var fog = i32((r >> 8u) & 0xFFu);
    var delta = i32(r & 0xFFu);
    if (idx & 1u) != 0u {
        fog = i32(r >> 24u);
        delta = i32((r >> 16u) & 0xFFu);
    }
    return fog + ((delta * i32((wf >> 2u) & 0xFFu)) >> 8u);
}

// Fog (`pixel_out` between the depth test and blending).
fn apply_fog(sb: u32, c_in: vec4<i32>, z: f32, w: f32, iter_a: i32) -> vec4<i32> {
    let fog = sw(sb, S_FOG);
    if (fog & 1u) == 0u {
        return c_in;
    }
    let fc = argb(sw(sb, S_FOG_COLOR));
    if (fog & 0x20u) != 0u {
        return clamp_rgba(vec4<i32>(c_in.rgb + fc.rgb, c_in.a));
    }
    var f = 0;
    switch (fog >> 3u) & 3u {
        case 1u: { f = iter_a; }
        case 2u: { f = (i32(clamp(z, -2147483648.0, 2147483520.0)) >> 8u) & 0xFF; }
        case 3u: { f = w_float(w) >> 8u; }
        default: { f = fog_table(sb, w); }
    }
    var c = c_in;
    for (var k = 0; k < 3; k++) {
        let cv = c_in[k];
        if (fog & 4u) != 0u {
            c[k] = (cv * (f + 1)) >> 8u;
        } else {
            var delta = fc[k] - cv;
            if (fog & 2u) != 0u {
                delta = fc[k];
            }
            c[k] = cv + ((delta * (f + 1)) >> 8u);
        }
    }
    return clamp_rgba(c);
}

fn blend_factor(f: u32, src: bool, cs: i32, cd: i32, sa: i32, da: i32) -> i32 {
    switch f {
        case 1u: { return sa; }
        case 2u: { if src { return cd; } return cs; }
        case 3u: { return da; }
        case 4u: { return 255; }
        case 5u: { return 255 - sa; }
        case 6u: { if src { return 255 - cd; } return 255 - cs; }
        case 7u: { return 255 - da; }
        case 15u: { if src { return min(sa, 255 - da); } return cs; }
        default: { return 0; }
    }
}

fn alpha_factor(k: u32, sa: i32, da: i32) -> i32 {
    switch k {
        case 1u: { return sa; }
        case 3u: { return da; }
        case 4u: { return 255; }
        case 5u: { return 255 - sa; }
        case 7u: { return 255 - da; }
        default: { return 0; }
    }
}

fn blend(mode: u32, s: vec4<i32>, d: vec4<i32>) -> vec4<i32> {
    let sf = (mode >> 8u) & 0xFu;
    let df = (mode >> 12u) & 0xFu;
    let saf = (mode >> 16u) & 0xFu;
    let daf = (mode >> 20u) & 0xFu;
    var c = vec4<i32>(0);
    for (var k = 0; k < 3; k++) {
        c[k] = ((s[k] * (blend_factor(sf, true, s[k], d[k], s.a, d.a) + 1)) >> 8u)
            + ((d[k] * (blend_factor(df, false, s[k], d[k], s.a, d.a) + 1)) >> 8u);
    }
    c.a = ((s.a * (alpha_factor(saf, s.a, d.a) + 1)) >> 8u) + ((d.a * (alpha_factor(daf, s.a, d.a) + 1)) >> 8u);
    return clamp_rgba(c);
}

// Whether the pixel at (px, py) (pixel centres, before the Y flip) is in
// triangle `t` by its edge functions and the top-left rule.
fn covers(t: u32, px: f32, py: f32) -> bool {
    let s = tf(t, 43u);
    for (var k = 0u; k < 3u; k++) {
        let p = vec2<f32>(tf(t, k * 2u), tf(t, k * 2u + 1u));
        let j = (k + 1u) % 3u;
        let q = vec2<f32>(tf(t, j * 2u), tf(t, j * 2u + 1u));
        let e = ((q.x - p.x) * (py - p.y) - (q.y - p.y) * (px - p.x)) * s;
        let ex = (q.x - p.x) * s;
        let ey = (q.y - p.y) * s;
        let tl = ey < 0.0 || (ey == 0.0 && ex > 0.0);
        if !(e > 0.0 || (e == 0.0 && tl)) {
            return false;
        }
    }
    return true;
}

// One part of a VSA-100's extended combine (`ExtPart::eval`):
// `(A' + B') * C + D`, A' and B' the inputs transformed by their codes.
fn ext_t(x: i32, code: u32) -> i32 {
    switch code {
        case 0u: { return x; }
        case 1u: { return -x; }
        case 2u: { return 255 - x; }
        default: { return x - 128; }
    }
}

fn ext_eval(a: i32, a_code: u32, zero_a: bool, b: i32, b_code: u32, add_b: bool, c: i32, reverse: bool, d: i32, d_invert: bool, shift: u32, invert: bool) -> i32 {
    var v = 0;
    if !zero_a {
        v = ext_t(a, a_code);
    }
    if add_b {
        var code = b_code;
        if b_code < 2u {
            code = b_code ^ 1u;
        }
        v += ext_t(b, code);
    }
    var f = c ^ 0xFF;
    if reverse {
        f = c;
    }
    v = (v * ((f & 0xFF) + 1)) >> 8u;
    if d_invert {
        v += 255 - d;
    } else {
        v += d;
    }
    v = v << min(shift, 2u);
    v = clamp(v, 0, 255);
    if invert {
        v ^= 0xFF;
    }
    return v;
}

fn bit(v: u32, k: u32) -> bool {
    return ((v >> k) & 1u) != 0u;
}

// The FBI's extended combine (`fbi_combine_ext`).
fn fbi_combine_ext(cm: u32, fcp: u32, it: vec4<i32>, tx: vec4<i32>, c0: vec4<i32>, c1: vec4<i32>, z: f32, w: f32) -> vec4<i32> {
    var a_alpha = 0;
    switch (cm >> 16u) & 3u {
        case 0u: { a_alpha = it.a; }
        case 1u: { a_alpha = tx.a; }
        case 2u: { a_alpha = c1.a; }
        default: {}
    }
    var b_alpha = 0;
    switch (cm >> 18u) & 7u {
        case 0u: { b_alpha = it.a; }
        case 1u: { b_alpha = c0.a; }
        case 2u: { b_alpha = (i32(clamp(z, -2147483648.0, 2147483520.0)) >> 12u) & 0xFF; }
        case 3u: { b_alpha = w_float(w) >> 8u; }
        case 4u: { b_alpha = tx.a; }
        default: {}
    }
    var out = vec4<i32>(0);
    for (var k = 0; k < 3; k++) {
        var a = 0;
        switch cm & 7u {
            case 0u: { a = it[k]; }
            case 1u: { a = tx[k]; }
            case 2u: { a = c1[k]; }
            case 4u: { a = it.a; }
            case 5u: { a = tx.a; }
            case 6u: { a = c1.a; }
            default: {}
        }
        var b = 0;
        switch (cm >> 3u) & 7u {
            case 0u: { b = it[k]; }
            case 1u: { b = c0[k]; }
            case 2u: { b = tx[k]; }
            case 3u: { b = it.a; }
            case 4u: { b = c0.a; }
            case 5u: { b = tx.a; }
            default: {}
        }
        var c = 0;
        switch (fcp >> 10u) & 7u {
            case 1u: { c = b; }
            case 2u: { c = a_alpha; }
            case 3u: { c = b_alpha; }
            case 4u: { c = tx.a; }
            case 5u: { c = tx[k]; }
            case 7u: {
                switch (cm >> 6u) & 3u {
                    case 0u: { c = it[k]; }
                    case 1u: { c = c1[k]; }
                    case 2u: { c = it.a; }
                    default: { c = c1.a; }
                }
            }
            default: {}
        }
        var d = 0;
        switch (fcp >> 14u) & 3u {
            case 1u: { d = b; }
            case 2u: { d = b_alpha; }
            case 3u: { d = tx[k]; }
            default: {}
        }
        out[k] = ext_eval(a, (cm >> 9u) & 3u, bit(fcp, 8u), b, (cm >> 11u) & 3u, bit(fcp, 9u), c, bit(fcp, 13u), d, bit(cm, 13u), (cm >> 14u) & 3u, bit(fcp, 16u));
    }
    var c = 0;
    switch (fcp >> 19u) & 7u {
        case 1u, 3u: { c = b_alpha; }
        case 2u: { c = a_alpha; }
        case 4u: { c = tx.a; }
        case 5u: { c = it.a; }
        case 6u: { c = c1.a; }
        default: {}
    }
    var d = 0;
    switch (fcp >> 23u) & 3u {
        case 1u, 2u: { d = b_alpha; }
        case 3u: { d = tx.a; }
        default: {}
    }
    out.a = ext_eval(a_alpha, (cm >> 21u) & 3u, bit(fcp, 17u), b_alpha, (cm >> 23u) & 3u, bit(fcp, 18u), c, bit(fcp, 22u), d, bit(cm, 25u), (cm >> 26u) & 3u, bit(fcp, 25u));
    return out;
}

// A TMU's extended combine's "add" (`tmu_combine_ext`'s `add`).
fn ext_add(c: bool, a: bool, b: i32, local_a: i32, both: i32) -> i32 {
    if c && !a {
        return b;
    }
    if !c && a {
        return local_a;
    }
    if c && a {
        return both;
    }
    return 0;
}

// A VSA-100 TMU's extended combine (`tmu_combine_ext`).
fn tmu_combine_ext(cm: u32, mode: u32, other: vec4<i32>, local: vec4<i32>, it: vec4<i32>, ck: vec4<i32>, cr: vec4<i32>) -> vec4<i32> {
    var a_alpha = 0;
    switch (cm >> 16u) & 3u {
        case 0u: { a_alpha = other.a; }
        case 1u: { a_alpha = local.a; }
        case 2u: { a_alpha = it.a; }
        default: { a_alpha = cr.a; }
    }
    var b_alpha = 0;
    switch (cm >> 18u) & 3u {
        case 0u: { b_alpha = local.a; }
        case 1u: { b_alpha = other.a; }
        case 2u: { b_alpha = it.a; }
        default: { b_alpha = ck.a; }
    }
    var out = vec4<i32>(0);
    for (var k = 0; k < 3; k++) {
        var a = 0;
        switch cm & 7u {
            case 0u: { a = other[k]; }
            case 1u: { a = other.a; }
            case 2u: { a = local[k]; }
            case 3u: { a = local.a; }
            case 4u: { a = it[k]; }
            case 5u: { a = it.a; }
            case 6u: { a = cr[k]; }
            default: { a = cr.a; }
        }
        var b = 0;
        switch (cm >> 3u) & 7u {
            case 0u: { b = local[k]; }
            case 1u: { b = local.a; }
            case 2u: { b = other[k]; }
            case 3u: { b = other.a; }
            case 4u: { b = it[k]; }
            case 5u: { b = it.a; }
            case 6u: { b = ck[k]; }
            default: { b = ck.a; }
        }
        var c = 0;
        switch (mode >> 14u) & 7u {
            case 1u: { c = b; }
            case 2u: { c = other.a; }
            case 3u: { c = local.a; }
            case 6u, 7u: {
                switch (cm >> 6u) & 7u {
                    case 0u: { c = local[k]; }
                    case 2u: { c = other[k]; }
                    case 4u: { c = it[k]; }
                    case 5u: { c = it.a; }
                    case 6u: { c = cr[k]; }
                    case 7u: { c = cr.a; }
                    default: {}
                }
            }
            default: {}
        }
        let d = ext_add(bit(mode, 18u), bit(mode, 19u), b, local.a, it[k]);
        out[k] = ext_eval(a, (cm >> 9u) & 3u, bit(mode, 12u), b, (cm >> 11u) & 3u, bit(mode, 13u), c, bit(mode, 17u), d, bit(cm, 13u), (cm >> 14u) & 3u, bit(mode, 20u));
    }
    var c = 0;
    switch (mode >> 23u) & 7u {
        case 1u: { c = b_alpha; }
        case 2u: { c = other.a; }
        case 3u: { c = local.a; }
        case 6u: { c = it.a; }
        case 7u: { c = cr.a; }
        default: {}
    }
    let d = ext_add(bit(mode, 27u), bit(mode, 28u), b_alpha, local.a, it.a);
    out.a = ext_eval(a_alpha, (cm >> 21u) & 3u, bit(mode, 21u), b_alpha, (cm >> 23u) & 3u, bit(mode, 22u), c, bit(mode, 26u), d, bit(cm, 25u), (cm >> 26u) & 3u, bit(mode, 29u));
    return out;
}
