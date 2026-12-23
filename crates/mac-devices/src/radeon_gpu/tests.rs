use super::*;
use crate::anubus_gfx::raster3d::{
    self, Blend, Compare, Depth, Factor, Filter, Stage, Surface, Texture, Vertex, Viewport, Wrap,
};
use crate::radeon_raster::RadeonMirror;

const W: u32 = 160;
const H: u32 = 120;
const DEPTH_AT: usize = 0x2_0000;
const TEX_AT: usize = 0x4_0000;
const TEX2_AT: usize = 0x5_0000;
const MEM: usize = 1 << 20;

/// `make`, tried again a few times while it finds no adapter: the
/// Vulkan loader can fail to find one while other tests in the
/// process are opening theirs.
fn retried<T>(mut make: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut tries = 0;
    loop {
        match make() {
            Err(e) if e.starts_with("no GPU") && tries < 4 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

/// A GPU backend, or the reason the test is skipped.
fn gpu() -> Option<Box<dyn Radeon3dGpu>> {
    match retried(|| RadeonGpu::new(MEM)) {
        Ok(g) => Some(Box::new(g)),
        // Only a host without a GPU skips; a shader or validation
        // error is a failure.
        Err(e) if e.starts_with("no GPU") => {
            mac_core::fixtures::skip(&format!("the Radeon's GPU path: {e}"));
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Video RAM with a cleared target and depth buffer and two textures:
/// an ARGB4444 checker with an alpha ramp and an RGBA8888 gradient.
fn memory(target: Format) -> Vec<u8> {
    let mut m = vec![0u8; MEM];
    let bpp = target.bytes();
    for p in m[..(W * H) as usize * bpp].chunks_exact_mut(bpp) {
        p.copy_from_slice(&[0x40, 0x30, 0x20, 0x80][..bpp]);
    }
    for p in m[DEPTH_AT..DEPTH_AT + (W * H) as usize * 4]
        .as_chunks_mut::<4>()
        .0
    {
        *p = 0xAB_FF_FF_FFu32.to_le_bytes();
    }
    for y in 0..32usize {
        for x in 0..32usize {
            let c: u16 = if (x / 4 + y / 4) % 2 == 0 {
                0x0F80
            } else {
                0x00F8
            };
            let a = (x as u16 / 2) << 12;
            m[TEX_AT + (y * 32 + x) * 2..][..2].copy_from_slice(&(c | a).to_le_bytes());
            let v = (x as u32 * 8) << 24 | (y as u32 * 8) << 16 | 0x80 << 8 | 0xFF;
            m[TEX2_AT + (y * 32 + x) * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
    }
    m
}

fn state(target: Format) -> State {
    let mut s = State::new(Surface {
        offset: 0,
        pitch: W as usize * target.bytes(),
        width: W,
        height: H,
        format: target,
    });
    s.viewport = Some(Viewport::window(0.0, 0.0, W as f32, H as f32));
    s.depth = Some(Depth {
        offset: DEPTH_AT,
        pitch: W as usize * 4,
        bits: 32,
        func: Compare::LessEqual,
        write: true,
    });
    s
}

fn texture(at: usize, format: Format, filter: Filter) -> Option<Texture> {
    Some(Texture {
        surface: Surface {
            offset: at,
            pitch: 32 * format.bytes(),
            width: 32,
            height: 32,
            format,
        },
        filter,
        wrap_s: Wrap::Repeat,
        wrap_t: Wrap::Mirror,
    })
}

/// A vertex in clip coordinates: (x, y) in -1..1, depth z, w.
fn v(x: f32, y: f32, z: f32, w: f32, color: [f32; 4], uv: [f32; 2]) -> Vertex {
    Vertex {
        pos: [x * w, y * w, z * w, w],
        color,
        specular: [0.0; 4],
        uv: [uv, [uv[1], uv[0]]],
    }
}

/// The draws of a scene: each with its state.
fn scene(target: Format) -> Vec<(State, Vec<[Vertex; 3]>)> {
    let base = state(target);
    let red = [1.0, 0.2, 0.1, 1.0];
    let blue = [0.1, 0.3, 1.0, 0.6];
    // Shaded and depth tested, one through the other.
    let shaded = (
        base.clone(),
        vec![
            [
                v(-0.9, -0.9, 0.2, 1.0, red, [0.0; 2]),
                v(0.9, -0.7, 0.6, 1.0, blue, [0.0; 2]),
                v(-0.6, 0.9, 0.4, 1.0, [0.2, 1.0, 0.2, 1.0], [0.0; 2]),
            ],
            [
                v(-0.8, 0.8, 0.1, 1.0, blue, [0.0; 2]),
                v(0.8, 0.9, 0.7, 1.0, red, [0.0; 2]),
                v(0.2, -0.9, 0.5, 1.0, blue, [0.0; 2]),
            ],
        ],
    );
    // Textured in perspective (w from 1 to 4), bilinear, modulated.
    let mut tex = base.clone();
    tex.textures[0] = texture(TEX_AT, Format::Argb4444, Filter::Bilinear);
    tex.stages.push(Stage::modulate_texture(0));
    let textured = (
        tex.clone(),
        vec![[
            v(-1.0, -0.2, 0.3, 1.0, [1.0; 4], [0.0, 0.0]),
            v(1.0, -0.2, 0.3, 4.0, [1.0; 4], [3.0, 0.0]),
            v(0.0, 1.0, 0.3, 2.0, [1.0; 4], [1.5, 2.5]),
        ]],
    );
    // The same again where it was drawn (depth equal), a second
    // texture blended over it with an alpha test: the multipass of a
    // lightmap.
    let mut pass2 = tex;
    pass2.depth = pass2.depth.map(|d| Depth {
        func: Compare::Equal,
        write: false,
        ..d
    });
    pass2.textures[1] = texture(TEX2_AT, Format::Rgba8888, Filter::Nearest);
    pass2.stages = vec![Stage::modulate_texture(0), Stage::modulate_texture(1)];
    pass2.blend = Some(Blend {
        src: Factor::DstColor,
        dst: Factor::SrcAlpha,
    });
    pass2.alpha_test = Some((Compare::Greater, 0.2));
    let second = (pass2, textured.1.clone());
    // Straight alpha over everything, no depth.
    let mut over = base;
    over.depth = None;
    over.blend = Some(Blend::ALPHA);
    let glass = (
        over,
        vec![[
            v(-0.5, -0.5, 0.0, 1.0, [0.0, 1.0, 1.0, 0.5], [0.0; 2]),
            v(0.7, -0.3, 0.0, 1.0, [1.0, 1.0, 0.0, 0.25], [0.0; 2]),
            v(0.1, 0.6, 0.0, 1.0, [1.0, 0.0, 1.0, 0.75], [0.0; 2]),
        ]],
    );
    vec![shaded, textured, second, glass]
}

/// The scene drawn on the CPU and on the GPU, compared: no pixel of
/// the target off by more than 2 in a channel but at triangles' edges
/// (where the two rasterisers' coverage may differ by a pixel), and
/// the depth buffer alike there too.
fn compare_scene(target: Format) {
    let Some(g) = gpu() else { return };
    let mut cpu = memory(target);
    let mut on_gpu = cpu.clone();
    let mut mirror = RadeonMirror::new(g, &on_gpu);
    let mut wins = Vec::new();
    for (s, tris) in scene(target) {
        wins.clear();
        for t in &tris {
            raster3d::triangle(&mut cpu, &s, t);
            raster3d::window_triangles(&s, t, &mut wins);
        }
        mirror.draw(&on_gpu, &s, &wins);
    }
    mirror.pull_all(&mut on_gpu);
    let bpp = target.bytes();
    let px = |m: &[u8], x: u32, y: u32| {
        let at = (y * W + x) as usize * bpp;
        raster3d::unpack(
            {
                let mut b = [0u8; 4];
                b[..bpp].copy_from_slice(&m[at..at + bpp]);
                u32::from_le_bytes(b)
            },
            target,
        )
    };
    let depth = |m: &[u8], x: u32, y: u32| {
        let at = DEPTH_AT + (y * W + x) as usize * 4;
        u32::from_le_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]])
    };
    let (mut off, mut far_off, mut depth_off) = (0, 0, 0);
    let step = 1.0 / f32::from(if bpp == 2 { 31u8 } else { 255 });
    for y in 0..H {
        for x in 0..W {
            let (a, b) = (px(&cpu, x, y), px(&on_gpu, x, y));
            let d = (0..4).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max);
            if d > 2.5 * step {
                off += 1;
                if d > 0.25 {
                    far_off += 1;
                }
            }
            // The GPU interpolates z in its own rounding: a unit or
            // two of 24 bits either way is not a difference.
            let (dc, dg) = (depth(&cpu, x, y), depth(&on_gpu, x, y));
            if dc >> 24 != dg >> 24 || (dc & 0xFF_FFFF).abs_diff(dg & 0xFF_FFFF) > 4 {
                depth_off += 1;
            }
        }
    }
    let all = W * H;
    eprintln!("{target:?}: {off} pixels off ({far_off} far), depth {depth_off} of {all}");
    // Edges: a pixel's centre on a triangle's edge can fall either
    // side in the two rasterisers.
    assert!(off < all / 50, "{off} pixels off of {all}");
    assert!(depth_off < all / 50, "{depth_off} depths off of {all}");
    // The stencil byte of the depth buffer is kept.
    assert_eq!(on_gpu[DEPTH_AT + 3], 0xAB);
    // A pixel well inside the textured triangle matches closely.
    let (a, b) = (px(&cpu, 80, 50), px(&on_gpu, 80, 50));
    for k in 0..4 {
        assert!((a[k] - b[k]).abs() <= 2.5 * step, "{a:?} {b:?}");
    }
}

#[test]
fn the_gpu_draws_what_the_cpu_draws_in_argb8888() {
    compare_scene(Format::Argb8888);
}

#[test]
fn the_gpu_draws_what_the_cpu_draws_in_rgb565() {
    compare_scene(Format::Rgb565);
}

/// A fill lands in video RAM, over what the targets hold: a depth
/// clear between two frames' draws.
#[test]
fn a_fill_after_draws_clears_what_they_drew() {
    let Some(g) = gpu() else { return };
    let mut mem = memory(Format::Argb8888);
    let mut mirror = RadeonMirror::new(g, &mem);
    let s = state(Format::Argb8888);
    let mut wins = Vec::new();
    for t in &scene(Format::Argb8888)[0].1 {
        raster3d::window_triangles(&s, t, &mut wins);
    }
    mirror.draw(&mem, &s, &wins);
    mirror.fill(
        &mem,
        (DEPTH_AT, W as usize * 4, 4),
        [0, 0, W, H / 2],
        0x00_12_34_56,
    );
    mirror.pull_all(&mut mem);
    let depth = |x: u32, y: u32| {
        let at = DEPTH_AT + (y * W + x) as usize * 4;
        u32::from_le_bytes([mem[at], mem[at + 1], mem[at + 2], mem[at + 3]])
    };
    assert_eq!(depth(80, 10), 0x00_12_34_56, "cleared");
    assert_ne!(
        depth(80, 100) & 0xFF_FFFF,
        0xFF_FFFF,
        "drawn, below the clear"
    );
    // The colour the draw made is there.
    let at = (60 * W + 80) as usize * 4;
    assert_ne!(mem[at..at + 4], [0x40, 0x30, 0x20, 0x80]);
}

/// The card's own paths around the GPU, against the CPU drawing the
/// same into a card without one: a host write through the frame
/// buffer before a draw reaches the GPU; what the GPU drew is seen by
/// the host's reads and by a 2D packet; the 2D engine's fill is seen
/// by the next draw; and a state saved and loaded between draws
/// carries the GPU's work and goes on drawing on it.
#[test]
fn the_card_keeps_video_ram_coherent_around_the_gpu() {
    use crate::radeon_raster::Radeon3dBackend;
    use crate::rage128::Rage128;
    let target = Format::Argb8888;
    let mut gpu_card = Rage128::radeon7500();
    let mut cpu_card = Rage128::radeon7500();
    let start = memory(target);
    gpu_card.vram[..MEM].copy_from_slice(&start);
    cpu_card.vram[..MEM].copy_from_slice(&start);
    let chosen = retried(|| {
        gpu_card.choose_3d(Radeon3dBackend::Gpu);
        gpu_card.gpu3d_note.clone().map_or(Ok(()), Err)
    });
    match chosen.err() {
        Some(e) if e.starts_with("no GPU") => {
            mac_core::fixtures::skip(&format!("the Radeon's GPU path: {e}"));
            return;
        }
        Some(e) => panic!("{e}"),
        None => assert_eq!(gpu_card.backend_3d(), Radeon3dBackend::Gpu),
    }
    let pitch = W * 4;
    // A band of colour written by the host before anything is drawn,
    // under the glass the last draw blends over it.
    for card in [&mut gpu_card, &mut cpu_card] {
        for y in 40..50 {
            for x in 0..W {
                card.fb_write(y * pitch + x * 4, 0x11_EE_22_FF, 4);
            }
        }
    }
    let draw = |gpu_card: &mut Rage128, cpu_card: &mut Rage128, which: &[usize]| {
        let scene = scene(target);
        for &k in which {
            let (s, tris) = &scene[k];
            assert!(gpu_card.gpu_draw_3d(s, tris), "draw {k} on the GPU");
            for t in tris {
                raster3d::triangle(&mut cpu_card.vram, s, t);
            }
        }
    };
    let same = |gpu_card: &mut Rage128, cpu_card: &mut Rage128, what: &str| {
        let mut off = 0;
        for y in 0..H {
            for x in 0..W {
                let o = y * pitch + x * 4;
                let (a, b) = (gpu_card.fb_read(o, 4), cpu_card.fb_read(o, 4));
                let d = (0..4)
                    .map(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF))
                    .max()
                    .unwrap_or(0);
                if d > 3 {
                    off += 1;
                }
            }
        }
        assert!(off < W * H / 50, "{what}: {off} pixels off");
    };
    draw(&mut gpu_card, &mut cpu_card, &[0, 1, 2]);
    same(&mut gpu_card, &mut cpu_card, "the first draws");
    // The 2D engine paints over part of what the GPU drew (PAINT, a
    // solid brush, 32 bits a pixel).
    let defaults = crate::r128_engine::Defaults {
        pitch8: W / 8,
        sc_bottom_right: H << 16 | W,
        write_mask: !0,
        ..Default::default()
    };
    let paint = [
        0x7000_0000 | 0xF0 << 16 | 3 << 12 | 6 << 8 | 13 << 4,
        0x00AB_CDEF,
        60 << 16 | 20,
        90 << 16 | 70,
    ];
    assert!(gpu_card.engine_packet(0x91, &paint, &defaults));
    let mut n = 0;
    crate::r128_engine::packet(0x91, &paint, &defaults, &mut cpu_card.vram, &mut n);
    same(&mut gpu_card, &mut cpu_card, "after the 2D paint");
    // A screen-to-screen copy over what the GPU drew and the paint,
    // overlapping itself (BITBLT: xs<<16|ys, xd<<16|yd, w<<16|h), on
    // the GPU with nothing brought down.
    let blt = [
        0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4,
        10 << 16 | 20,
        25 << 16 | 30,
        70 << 16 | 50,
    ];
    let before = gpu_card.gpu3d.as_ref().map(|m| m.engine_ops);
    assert!(gpu_card.engine_packet(0x92, &blt, &defaults));
    assert_eq!(
        gpu_card.gpu3d.as_ref().map(|m| m.engine_ops),
        before.map(|n| n + 1),
        "the copy was the GPU's"
    );
    crate::r128_engine::packet(0x92, &blt, &defaults, &mut cpu_card.vram, &mut n);
    same(&mut gpu_card, &mut cpu_card, "after the 2D copy");
    // Host data, 4x3 pixels of colour at (40,50), and a one-bit
    // picture with its background, 16x2 at (100,10).
    let colour = 0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4;
    let mut host = vec![colour, 0, 0, 50 << 16 | 40, 3 << 16 | 4, 12];
    host.extend((0..12).map(|k| 0x0010_2030 * (k + 1)));
    let mono = 0x7000_0000 | 0xCC << 16 | 6 << 8 | 15 << 4;
    let bits = [
        mono,
        0x00FF_FF00,
        0x0000_00FF,
        10 << 16 | 100,
        2 << 16 | 16,
        1,
        0xF0F0_A55A,
    ];
    for d in [&host[..], &bits[..]] {
        assert!(gpu_card.engine_packet(0x94, d, &defaults));
        crate::r128_engine::packet(0x94, d, &defaults, &mut cpu_card.vram, &mut n);
    }
    assert_eq!(
        gpu_card.gpu3d.as_ref().map(|m| m.engine_ops),
        before.map(|n| n + 3),
        "the host data was the GPU's"
    );
    same(&mut gpu_card, &mut cpu_card, "after the host data");
    assert_eq!(
        gpu_card.fb_read(50 * pitch + 40 * 4, 4).swap_bytes(),
        0x0010_2030
    );
    // The pixels the paint left alone keep what the GPU drew.
    assert_ne!(gpu_card.fb_read(55 * pitch + 30 * 4, 4), 0);
    // A copy from AGP memory, staged past the end of video RAM as
    // `radeon_agp_source` stages it (Mac OS X's window server uploads
    // window contents so): the GPU does not mirror those bytes, so the
    // host copies them. (Mac OS X's desktop was black after Warcraft
    // III quit: the copies had been the GPU's and brought black.)
    // (The Radeon's pitch/offset dwords: 64-byte pitch units, 1 KB
    // offset units; a staged row of 16 pixels.)
    let len = gpu_card.vram.len();
    gpu_card.vram.resize(len + 64 * 4, 0);
    for k in 0..16 * 4 {
        let at = len + 4 * k;
        gpu_card.vram[at..at + 4].copy_from_slice(&0x0012_3456u32.to_le_bytes());
    }
    let radeon = crate::r128_engine::Defaults {
        radeon_fb: Some(0),
        ..defaults
    };
    let staged = [
        0x7000_0000 | 0xCC << 16 | 3 << 12 | 6 << 8 | 15 << 4 | 3,
        1 << 22 | (len as u32) >> 10,
        (W * 4 / 64) << 22,
        0,
        120 << 16 | 100,
        8 << 16 | 4,
    ];
    let before = gpu_card.gpu3d.as_ref().map(|m| m.engine_ops);
    assert!(gpu_card.engine_packet(0x92, &staged, &radeon));
    gpu_card.vram.truncate(len);
    assert_eq!(
        gpu_card.gpu3d.as_ref().map(|m| m.engine_ops),
        before,
        "a copy from past the mirror is the host's"
    );
    assert_eq!(
        gpu_card.fb_read(100 * pitch + 120 * 4, 4).swap_bytes(),
        0x0012_3456,
        "the staged pixels arrived"
    );
    crate::r128_engine::packet(
        0x94,
        &[colour, 0, 0, 100 << 16 | 120, 4 << 16 | 8, 32]
            .into_iter()
            .chain(std::iter::repeat_n(0x0012_3456, 32))
            .collect::<Vec<u32>>(),
        &defaults,
        &mut cpu_card.vram,
        &mut n,
    );
    same(&mut gpu_card, &mut cpu_card, "after the staged copy");
    // Saved and loaded: the loaded card takes the GPU over and the
    // glass blends over the paint there.
    gpu_card.sync_3d();
    let bytes = postcard::to_stdvec(&gpu_card).unwrap();
    let mut loaded: Rage128 = postcard::from_bytes(&bytes).unwrap();
    loaded.adopt_3d(&mut gpu_card);
    assert_eq!(loaded.backend_3d(), Radeon3dBackend::Gpu);
    draw(&mut loaded, &mut cpu_card, &[3]);
    same(&mut loaded, &mut cpu_card, "the glass after the load");
    // And back to the CPU: video RAM holds all the GPU drew.
    loaded.choose_3d(Radeon3dBackend::Cpu);
    assert!(loaded.gpu3d.is_none());
    same(&mut loaded, &mut cpu_card, "on the CPU again");
}

/// The picture made on the GPU is the host's to the bit: every depth
/// (8 bits through the palette, 1-5-5-5, 5-6-5, 24 and 32), the video
/// overlay in each of its formats under both keys, and both kinds of
/// cursor hanging off the left and top edges, over video RAM of
/// noise.
#[test]
fn the_gpu_presents_the_picture_the_host_makes() {
    use crate::radeon_raster::Radeon3dBackend;
    use crate::rage128::{ov0, radeon, reg, Rage128};
    let mut r = Rage128::radeon7500();
    let mut seed = 0x1234_5678u32;
    for b in r.vram.iter_mut().take(0x30_0000) {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *b = (seed >> 24) as u8;
    }
    for (i, p) in r.palette.iter_mut().enumerate() {
        *p = [i as u8, (i * 3) as u8, 255 - i as u8];
    }
    let chosen = retried(|| {
        r.choose_3d(Radeon3dBackend::Gpu);
        r.gpu3d_note.clone().map_or(Ok(()), Err)
    });
    match chosen.err() {
        Some(e) if e.starts_with("no GPU") => {
            mac_core::fixtures::skip(&format!("the Radeon's GPU path: {e}"));
            return;
        }
        Some(e) => panic!("{e}"),
        None => {}
    }
    let fb = (r.reg(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
    r.write(radeon::DISPLAY_BASE_ADDR, fb + 0x1_0000, !0);
    r.write(reg::CRTC_H_TOTAL_DISP, 15 << 16, !0);
    r.write(reg::CRTC_V_TOTAL_DISP, 95 << 16, !0);
    r.write(reg::CRTC_PITCH, 18, !0);
    r.write(reg::CUR_OFFSET, 0x2_0000, !0);
    r.write(reg::CUR_HORZ_VERT_POSN, 3 << 16 | 2, !0);
    r.write(reg::CUR_HORZ_VERT_OFF, 5 << 16 | 4, !0);
    r.write(reg::CUR_CLR0, 0x0012_3456, !0);
    r.write(reg::CUR_CLR1, 0x00AB_CDEF, !0);
    r.write(ov0::Y_X_START, 10 << 16 | (20 + 8), !0);
    r.write(ov0::Y_X_END, 70 << 16 | (110 + 8), !0);
    r.write(ov0::P1_X_START_END, 2 << 16 | 41, !0);
    r.write(ov0::V_INC, (1 << 20) * 3 / 4, !0);
    r.write(ov0::VID_BUF0_BASE_ADRS, 0x18_0000, !0);
    r.write(ov0::VID_BUF1_BASE_ADRS, 0x1A_0000, !0);
    r.write(ov0::VID_BUF2_BASE_ADRS, 0x1B_0000, !0);
    r.write(ov0::VID_BUF_PITCH0_VALUE, 200, !0);
    r.write(ov0::VID_BUF_PITCH1_VALUE, 100, !0);
    r.write(ov0::GRPH_KEY_CLR_LOW, 0x0000_0000, !0);
    r.write(ov0::GRPH_KEY_CLR_HIGH, 0x0080_FF80, !0);
    let mut checked = 0;
    for depth in [2u32, 3, 4, 5, 6] {
        for overlay in [
            None,
            Some(3u32),
            Some(4),
            Some(6),
            Some(10),
            Some(11),
            Some(12),
        ] {
            for cursor in [None, Some(0u32), Some(1), Some(3)] {
                let key = if overlay == Some(10) { 1 << 4 } else { 4 << 4 };
                r.write(ov0::KEY_CNTL, key, !0);
                let ov = overlay.map_or(0, |f| ov0::SCALER_ENABLE | f << 8);
                r.write(ov0::SCALE_CNTL, ov, !0);
                let cur = cursor.map_or(0, |m| 1 << 16 | m << radeon::CUR_MODE_SHIFT);
                r.write(reg::CRTC_GEN_CNTL, 1 << 25 | depth << 8 | cur, !0);
                let mut host = Vec::new();
                let size = r.render_xrgb(&mut host).expect("a mode");
                let words = r.present_words().expect("a mode");
                let mut gpu = Vec::new();
                let m = r.gpu3d.as_mut().expect("the GPU");
                assert!(m.present(&r.vram, &words, &mut gpu));
                gpu.truncate(host.len());
                let what = format!("depth {depth}, overlay {overlay:?}, cursor {cursor:?}");
                assert_eq!(size, (128, 96), "{what}");
                if let Some(i) = (0..host.len()).find(|&i| host[i] != gpu[i]) {
                    panic!(
                        "{what}: pixel ({}, {}) is {:06X} on the GPU, {:06X} on the host",
                        i % 128,
                        i / 128,
                        gpu[i],
                        host[i]
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 5 * 7 * 4);
    assert_eq!(r.gpu3d.as_ref().map(|m| m.presents), Some(140));
}

/// `r` drawing on the GPU: false (and the test skipped) on a host
/// without one.
fn take_gpu(r: &mut crate::rage128::Rage128) -> bool {
    use crate::radeon_raster::Radeon3dBackend;
    let chosen = retried(|| {
        r.choose_3d(Radeon3dBackend::Gpu);
        r.gpu3d_note.clone().map_or(Ok(()), Err)
    });
    match chosen.err() {
        Some(e) if e.starts_with("no GPU") => {
            mac_core::fixtures::skip(&format!("the Radeon's GPU path: {e}"));
            false
        }
        Some(e) => panic!("{e}"),
        None => true,
    }
}

/// Video RAM's first `n` bytes of noise, from `seed`.
fn noise(vram: &mut [u8], n: usize, mut seed: u32) {
    for b in vram.iter_mut().take(n) {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *b = (seed >> 24) as u8;
    }
}

/// A 128x96 picture of depth `depth` (the CRTC's pixel width code)
/// at video RAM offset `at`, on a Radeon.
fn show(r: &mut crate::rage128::Rage128, depth: u32, at: u32, more: u32) {
    use crate::rage128::{radeon, reg};
    let fb = (r.reg(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
    r.write(radeon::DISPLAY_BASE_ADDR, fb + at, !0);
    r.write(reg::CRTC_H_TOTAL_DISP, 15 << 16, !0);
    r.write(reg::CRTC_V_TOTAL_DISP, 95 << 16, !0);
    r.write(reg::CRTC_PITCH, 16, !0);
    r.write(reg::CRTC_GEN_CNTL, 1 << 25 | depth << 8 | more, !0);
}

/// The picture the GPU presents from its copy of `gpu`'s video RAM,
/// against the one the host makes from `cpu`'s: the same to the bit.
fn same_picture(gpu: &mut crate::rage128::Rage128, cpu: &crate::rage128::Rage128, what: &str) {
    let mut host = Vec::new();
    let size = cpu.render_xrgb(&mut host).expect("a mode");
    assert_eq!(size, (128, 96), "{what}");
    let words = gpu.present_words().expect("a mode");
    let mut out = Vec::new();
    let m = gpu.gpu3d.as_mut().expect("the GPU");
    assert!(m.present(&gpu.vram, &words, &mut out), "{what}");
    out.truncate(host.len());
    if let Some(i) = (0..host.len()).find(|&i| host[i] != out[i]) {
        panic!(
            "{what}: pixel ({}, {}) is {:06X} on the GPU, {:06X} on the host",
            i % 128,
            i / 128,
            out[i],
            host[i]
        );
    }
}

/// The 2D engine on a card drawing on the GPU against a card drawing
/// on the CPU, from the same video RAM, at each depth of the frame
/// (8 bits through the palette, 1-5-5-5, 5-6-5, 24 and 32): solid
/// fills and the ROPs that fill, PAINT_MULTI past the edges, BITBLT
/// copies overlapping themselves in each direction and along a row,
/// cut by the scissor, BITBLT_MULTI, host data in colour and one bit a
/// pixel (with its background, and leaving it) at odd widths, a
/// destination scissor in the packet, and the operations the GPU does
/// not take (a pattern brush, an XOR copy), done on the host between
/// the GPU's. After every packet the presented pictures are the same to
/// the bit; at the end, so is video RAM.
#[test]
fn the_2d_engine_on_the_gpu_draws_what_the_cpu_draws_at_every_depth() {
    use crate::r128_engine::{bytes_per_pixel, Defaults};
    use crate::rage128::Rage128;
    const SURF: u32 = 0x1_0000;
    const SPAN: usize = 0x8_0000;
    for depth in [2u32, 3, 4, 5, 6] {
        let mut gpu = Rage128::radeon7500();
        let mut cpu = Rage128::radeon7500();
        for r in [&mut gpu, &mut cpu] {
            noise(&mut r.vram, SPAN, 0x0BAD_5EED ^ depth);
            for (i, p) in r.palette.iter_mut().enumerate() {
                *p = [i as u8, (i * 7) as u8, 255 - i as u8];
            }
            show(r, depth, SURF, 0);
        }
        if !take_gpu(&mut gpu) {
            return;
        }
        let defaults = Defaults {
            offset: SURF,
            pitch8: 128 / 8,
            sc_bottom_right: 96 << 16 | 128,
            write_mask: !0,
            ..Default::default()
        };
        // GMC: the flags, brush, source and ROP at this depth.
        let gmc = |flags: u32, brush: u32, src: u32, rop: u32| {
            0x7000_0000 | rop << 16 | src << 12 | depth << 8 | brush << 4 | flags
        };
        let colour = 0x00C3_5A96 ^ depth.wrapping_mul(0x0101_0101);
        let host: Vec<u32> = (0..64u32)
            .map(|k| k.wrapping_mul(0x2F1B_3C4D) ^ colour)
            .collect();
        let packets: Vec<(&str, u32, Vec<u32>)> = vec![
            (
                "paint",
                0x91,
                vec![gmc(0, 13, 3, 0xF0), colour, 5 << 16 | 3, 70 << 16 | 90],
            ),
            (
                "paint 0x00",
                0x91,
                vec![gmc(0, 15, 3, 0x00), 10 << 16 | 100, 20 << 16 | 127],
            ),
            (
                "paint 0xFF",
                0x91,
                vec![gmc(0, 15, 3, 0xFF), 80 << 16, 96 << 16 | 33],
            ),
            (
                "paint multi past the edges",
                0x9A,
                vec![
                    gmc(0, 13, 3, 0xF0),
                    !colour,
                    120 << 16 | 2,
                    20 << 16 | 9,
                    7 << 16 | 90,
                    5 << 16 | 30,
                    60 << 16 | 60,
                    1 << 16 | 1,
                ],
            ),
            (
                "copy down and right over itself",
                0x92,
                vec![
                    gmc(0, 15, 3, 0xCC),
                    10 << 16 | 10,
                    14 << 16 | 13,
                    60 << 16 | 40,
                ],
            ),
            (
                "copy up and left over itself",
                0x92,
                vec![
                    gmc(0, 15, 3, 0xCC),
                    40 << 16 | 40,
                    35 << 16 | 37,
                    50 << 16 | 30,
                ],
            ),
            (
                "copy a pixel right along its rows",
                0x92,
                vec![
                    gmc(0, 15, 3, 0xCC),
                    20 << 16 | 50,
                    21 << 16 | 50,
                    71 << 16 | 8,
                ],
            ),
            (
                "copy a pixel left along its rows",
                0x92,
                vec![
                    gmc(0, 15, 3, 0xCC),
                    31 << 16 | 60,
                    30 << 16 | 60,
                    67 << 16 | 5,
                ],
            ),
            (
                "copy cut at the edges",
                0x92,
                vec![
                    gmc(0, 15, 3, 0xCC),
                    3 << 16 | 2,
                    100 << 16 | 80,
                    61 << 16 | 33,
                ],
            ),
            (
                "copies",
                0x9B,
                vec![
                    gmc(0, 15, 3, 0xCC),
                    0,
                    64 << 16 | 48,
                    17 << 16 | 11,
                    64 << 16 | 48,
                    66 << 16 | 49,
                    17 << 16 | 11,
                ],
            ),
            ("host colour, 7 wide", 0x94, {
                let mut d = vec![gmc(0, 15, 3, 0xCC), 0, 0, 61 << 16 | 33, 5 << 16 | 7, 40];
                d.extend(&host[..40]);
                d
            }),
            ("host bits with background, 13 wide", 0x94, {
                let mut d = vec![
                    gmc(0, 15, 0, 0xCC),
                    colour,
                    !colour,
                    3 << 16 | 77,
                    4 << 16 | 13,
                    4,
                ];
                d.extend(&host[..4]);
                d
            }),
            ("host bits alone, 13 wide", 0x94, {
                let mut d = vec![
                    gmc(0, 15, 1, 0xCC),
                    !colour,
                    0,
                    9 << 16 | 101,
                    4 << 16 | 13,
                    4,
                ];
                d.extend(&host[4..8]);
                d
            }),
            (
                "paint under the packet's scissor",
                0x91,
                vec![
                    gmc(8, 13, 3, 0xF0),
                    20 << 16 | 30,
                    50 << 16 | 60,
                    colour >> 3,
                    0,
                    96 << 16 | 128,
                ],
            ),
            (
                "paint with a pattern (the host's)",
                0x91,
                vec![
                    gmc(0, 0, 3, 0xF0),
                    colour,
                    !colour,
                    0xAA55_AA55,
                    0x0F0F_F0F0,
                    30 << 16 | 40,
                    60 << 16 | 80,
                ],
            ),
            (
                "copy by XOR (the host's)",
                0x92,
                vec![
                    gmc(0, 15, 3, 0x66),
                    5 << 16 | 5,
                    50 << 16 | 20,
                    40 << 16 | 40,
                ],
            ),
            (
                "copy over what the host drew",
                0x92,
                vec![
                    gmc(0, 15, 3, 0xCC),
                    45 << 16 | 25,
                    47 << 16 | 27,
                    40 << 16 | 40,
                ],
            ),
        ];
        let before = gpu.gpu3d.as_ref().map_or(0, |m| m.engine_ops);
        for (what, op, d) in &packets {
            let what = format!("depth {depth}: {what}");
            let (a, b) = (
                gpu.engine_packet(*op, d, &defaults),
                cpu.engine_packet(*op, d, &defaults),
            );
            assert!(a && b, "{what}: taken");
            same_picture(&mut gpu, &cpu, &what);
        }
        let ops = gpu.gpu3d.as_ref().map_or(0, |m| m.engine_ops) - before;
        // At 8, 16 and 32 bits all but the pattern, the XOR copy and
        // the host bits without background are the GPU's; at 24 none.
        let bytes = bytes_per_pixel(depth);
        let want = if bytes == 3 {
            0
        } else {
            packets.len() as u64 - 3
        };
        assert_eq!(ops, want, "depth {depth}: packets on the GPU");
        gpu.sync_3d();
        if let Some(i) = (0..SPAN).find(|&i| gpu.vram[i] != cpu.vram[i]) {
            panic!(
                "depth {depth}: video RAM differs at {i:#X}: {:02X} on the GPU, {:02X} on the host",
                gpu.vram[i], cpu.vram[i]
            );
        }
    }
}

/// The presentation pass against the host's picture where the first
/// test does not reach: the overlay hanging off the left, right and
/// bottom edges, scaled down as well as up, an odd first column and
/// odd widths of source and window (the 4:2:2 and 4:2:0 formats share
/// their chroma across a pair), and the keys' other functions; the
/// mono cursor and the ARGB cursor in each mode hanging off the right
/// and bottom edges, with all but one row or column hidden at the top
/// left, and wholly off the screen. Every depth.
#[test]
fn the_gpu_presents_overlays_and_cursors_at_the_edges() {
    use crate::rage128::{ov0, radeon, reg, Rage128};
    let mut r = Rage128::radeon7500();
    noise(&mut r.vram, 0x30_0000, 0x5EED_1234);
    for (i, p) in r.palette.iter_mut().enumerate() {
        *p = [255 - i as u8, i as u8, (i * 5) as u8];
    }
    if !take_gpu(&mut r) {
        return;
    }
    r.write(reg::CUR_OFFSET, 0x2_0000, !0);
    r.write(reg::CUR_CLR0, 0x0055_AA33, !0);
    r.write(reg::CUR_CLR1, 0x00EE_1177, !0);
    r.write(ov0::VID_BUF0_BASE_ADRS, 0x18_0000, !0);
    r.write(ov0::VID_BUF1_BASE_ADRS, 0x1A_0000, !0);
    r.write(ov0::VID_BUF2_BASE_ADRS, 0x1B_0000, !0);
    r.write(ov0::VID_BUF_PITCH0_VALUE, 264, !0);
    r.write(ov0::VID_BUF_PITCH1_VALUE, 136, !0);
    r.write(ov0::GRPH_KEY_CLR_LOW, 0x0020_0000, !0);
    r.write(ov0::GRPH_KEY_CLR_HIGH, 0x00C0_FFA0, !0);
    let inc = |num: u32, den: u32| (1u32 << 20) * num / den;
    // (Format; window start and end as the registers hold them, x
    // counted from 8 left of the picture; first and last source
    // columns; source lines a screen line; key control.)
    let overlays = [
        // Off the left edge and past the right, an odd first column.
        (11, (3, 5), (140, 40), (3, 39), inc(1, 2), 1),
        // Past the bottom edge, scaled down both ways.
        (12, (20, 60), (51, 130), (0, 99), inc(5, 2), 1),
        // An odd window width and an odd source width, 4:2:0.
        (10, (17, 9), (54, 70), (5, 41), inc(3, 4), 1),
        // The same in 4:2:2 the other way round, under the key's
        // "outside" function.
        (11, (17, 9), (54, 70), (5, 41), inc(3, 4), 5 << 4),
        // RGB formats scaled down, past the right and bottom.
        (3, (90, 50), (200, 120), (1, 200), inc(2, 1), 4 << 4),
        (4, (8, 0), (136, 96), (0, 63), inc(1, 3), 1),
        (6, (100, 2), (141, 95), (7, 47), inc(7, 5), 4 << 4),
        // Both keys must hold: the video's always, the graphics key's
        // inside.
        (
            12,
            (0, 0),
            (77, 33),
            (9, 60),
            inc(1, 1),
            1 << 8 | 4 << 4 | 1,
        ),
    ];
    // (Mode; x, y; hidden columns and rows.)
    let cursors = [
        (0, (100, 70), (0, 0)),
        (1, (100, 70), (0, 0)),
        (2, (127, 3), (0, 0)),
        (3, (5, 95), (0, 0)),
        (0, (0, 0), (63, 63)),
        (3, (0, 0), (63, 0)),
        (1, (0, 40), (0, 63)),
        (2, (200, 20), (0, 0)),
        (0, (64, 500), (0, 0)),
    ];
    let mut checked = 0;
    for depth in [2u32, 3, 4, 5, 6] {
        for &(format, start, end, cols, v_inc, key) in &overlays {
            for &(mode, (x, y), (ox, oy)) in &cursors {
                r.write(ov0::Y_X_START, start.1 << 16 | start.0, !0);
                r.write(ov0::Y_X_END, end.1 << 16 | end.0, !0);
                r.write(ov0::P1_X_START_END, cols.0 << 16 | cols.1, !0);
                r.write(ov0::V_INC, v_inc, !0);
                r.write(ov0::KEY_CNTL, key, !0);
                r.write(ov0::SCALE_CNTL, ov0::SCALER_ENABLE | format << 8, !0);
                r.write(reg::CUR_HORZ_VERT_POSN, x << 16 | y, !0);
                r.write(reg::CUR_HORZ_VERT_OFF, ox << 16 | oy, !0);
                show(
                    &mut r,
                    depth,
                    0x1_0000,
                    1 << 16 | mode << radeon::CUR_MODE_SHIFT,
                );
                let what = format!(
                    "depth {depth}, overlay {format} at {start:?}-{end:?} of columns \
                         {cols:?}, cursor {mode} at ({x}, {y}) less {ox}, {oy}"
                );
                // (The picture the host makes is from the same card.)
                let mut host = Vec::new();
                r.render_xrgb(&mut host).expect("a mode");
                let words = r.present_words().expect("a mode");
                let mut out = Vec::new();
                let m = r.gpu3d.as_mut().expect("the GPU");
                assert!(m.present(&r.vram, &words, &mut out), "{what}");
                out.truncate(host.len());
                if let Some(i) = (0..host.len()).find(|&i| host[i] != out[i]) {
                    panic!(
                        "{what}: pixel ({}, {}) is {:06X} on the GPU, {:06X} on the host",
                        i % 128,
                        i / 128,
                        out[i],
                        host[i]
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 5 * 8 * 9);
}
