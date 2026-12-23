// The Radeon's compute passes (after `radeon.wgsl`): the render targets
// packed back into video RAM, and fills. Pixels narrower than a word are
// stored with atomic AND and OR, so neighbours in one word do not race.

@group(0) @binding(0) var<storage, read_write> mem: array<atomic<u32>>;
@group(0) @binding(1) var<storage, read> states: array<u32>;
@group(1) @binding(0) var<uniform> params: Params;

fn mem_word(i: u32) -> u32 {
    return atomicLoad(&mem[i]);
}

fn mem_put(a: u32, bytes: u32, v: u32) {
    if a + bytes > VRAM_BYTES {
        return;
    }
    if bytes == 4u && (a & 3u) == 0u {
        atomicStore(&mem[a >> 2u], v);
        return;
    }
    if bytes == 2u && (a & 1u) == 0u {
        let sh = (a & 2u) * 8u;
        atomicAnd(&mem[a >> 2u], ~(0xFFFFu << sh));
        atomicOr(&mem[a >> 2u], (v & 0xFFFFu) << sh);
        return;
    }
    for (var k = 0u; k < bytes; k++) {
        let c = a + k;
        let sh = (c & 3u) * 8u;
        atomicAnd(&mem[c >> 2u], ~(0xFFu << sh));
        atomicOr(&mem[c >> 2u], ((v >> (8u * k)) & 0xFFu) << sh);
    }
}

@group(2) @binding(0) var color_tex: texture_2d<f32>;
@group(2) @binding(1) var depth_tex: texture_depth_2d;

// The rectangle of the render targets back into the target (flags bit
// 0) and the depth buffer (bit 1), in their formats.
@compute @workgroup_size(8, 8)
fn pack(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = params.x0 + id.x;
    let y = params.y0 + id.y;
    if x >= params.x1 || y >= params.y1 {
        return;
    }
    let s = params.state;
    let p = vec2<i32>(i32(x), i32(y));
    if (params.flags & 1u) != 0u {
        let f = sw(s, S_TARGET + 2u);
        let n = fmt_bytes(f);
        let a = sw(s, S_TARGET) + y * sw(s, S_TARGET + 1u) + x * n;
        let v = pack_pixel(textureLoad(color_tex, p, 0), f);
        if v != mem_get(a, n) {
            mem_put(a, n, v);
        }
    }
    let bits = sw(s, S_DEPTH + 2u);
    if (params.flags & 2u) != 0u && bits != 0u {
        let n = bits / 8u;
        let a = sw(s, S_DEPTH) + y * sw(s, S_DEPTH + 1u) + x * n;
        let old = mem_get(a, n);
        let z = u32(textureLoad(depth_tex, p, 0) / depth_scale(bits));
        // A 32-bit buffer's top byte is the stencil's: kept.
        let v = (old & ~depth_mask(bits)) | (z & depth_mask(bits));
        if v != old {
            mem_put(a, n, v);
        }
    }
}

// The rectangle of a surface (`params.offset`, `pitch`, `bytes` a pixel)
// filled with `value`.
@compute @workgroup_size(8, 8)
fn fill(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = params.x0 + id.x;
    let y = params.y0 + id.y;
    if x >= params.x1 || y >= params.y1 {
        return;
    }
    mem_put(params.offset + y * params.pitch + x * params.bytes, params.bytes, params.value);
}

// A copy between rectangles of video RAM goes through `scratch`, one
// word a pixel, so that a source and destination that overlap read the
// source as it was: `copy_out` takes the source rectangle (`x0..x1`,
// `y0..y1` of the surface at `offset`, `pitch`), `copy_in` writes it to
// the destination rectangle, the same size, from word `value` of the
// buffer (a host-data blit's pixels are put this way, from their own).
@group(2) @binding(2) var<storage, read_write> scratch: array<u32>;

@compute @workgroup_size(8, 8)
fn copy_out(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = params.x0 + id.x;
    let y = params.y0 + id.y;
    if x >= params.x1 || y >= params.y1 {
        return;
    }
    let a = params.offset + y * params.pitch + x * params.bytes;
    scratch[id.y * (params.x1 - params.x0) + id.x] = mem_get(a, params.bytes);
}

@compute @workgroup_size(8, 8)
fn copy_in(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = params.x0 + id.x;
    let y = params.y0 + id.y;
    if x >= params.x1 || y >= params.y1 {
        return;
    }
    let v = scratch[params.value + id.y * (params.x1 - params.x0) + id.x];
    mem_put(params.offset + y * params.pitch + x * params.bytes, params.bytes, v);
}
