use super::*;

fn wio(c: &mut Vsa100, off: u32, v: u32) {
    c.write(0, off, v, !0, &mut []);
}

// ---- the 3D engine ----------------------------------------------------

/// A 3D register (byte offset from `0200000`, chip field included).
fn w3d(c: &mut Vsa100, off: u32, v: u32) {
    c.write(0, 0x20_0000 + off, v, !0, &mut []);
}

fn f3d(c: &mut Vsa100, off: u32, v: f32) {
    w3d(c, off, v.to_bits());
}

/// Where a test draws: a 640x480 colour buffer at 1 MB and a depth
/// buffer at 3 MB, linear, `bytes` a pixel; clipped to the screen,
/// cleared to black and far.
fn setup_3d(c: &mut Vsa100, bytes: u32) {
    w3d(c, 0x1E0, if bytes == 4 { 2 } else { 0 });
    w3d(c, 0x1EC, 0x10_0000);
    w3d(c, 0x1F0, 640 * bytes);
    w3d(c, 0x1F4, 0x30_0000);
    w3d(c, 0x1F8, 640 * bytes);
    w3d(c, 0x118, 640);
    w3d(c, 0x11C, 480);
    w3d(c, 0x148, 0);
    w3d(c, 0x130, if bytes == 4 { 0xFF_FFFF } else { 0xFFFF });
    w3d(c, 0x110, 0x601);
    w3d(c, 0x124, 0);
}

/// A triangle through the setup unit, one colour, at depth `z`.
fn tri_3d(c: &mut Vsa100, v: [(f32, f32); 3], argb: u32, z: f32) {
    // Parameters: RGB, alpha, Z, and S0/T0 with W0.
    w3d(c, 0x260, 0x37);
    for (k, (x, y)) in v.into_iter().enumerate() {
        f3d(c, 0x264, x);
        f3d(c, 0x268, y);
        w3d(c, 0x26C, argb);
        f3d(c, 0x280, z);
        w3d(c, if k == 0 { 0x2A4 } else { 0x2A0 }, 0);
    }
}

/// The 3D engine draws a Gouraud-free triangle into the colour buffer
/// the registers give: RGB565 at 16 bits a pixel, ARGB8888 at 32; the
/// fast fill clears colour and depth in either format.
#[test]
fn the_3d_engine_draws_into_card_memory_at_16_and_32_bits() {
    for bytes in [2u32, 4] {
        let mut c = Vsa100::new(Model::Voodoo4);
        setup_3d(&mut c, bytes);
        // Iterated colour straight through; depth test LESS, writes.
        w3d(&mut c, 0x104, 0);
        w3d(&mut c, 0x110, 0x601 | 0x10 | 1 << 5);
        tri_3d(
            &mut c,
            [(10.0, 10.0), (100.0, 10.0), (10.0, 100.0)],
            0xFF_FF0000,
            0.0,
        );
        c.pull_for_2d();
        let at = |c: &Vsa100, x: u32, y: u32, base: u32| {
            let a = base + y * 640 * bytes + x * bytes;
            if bytes == 4 {
                c.mem_word(a)
            } else {
                c.mem_word(a & !3) >> (8 * (a & 2)) & 0xFFFF
            }
        };
        let red = if bytes == 4 { 0xFF_FF0000 } else { 0xF800 };
        assert_eq!(at(&c, 20, 20, 0x10_0000), red, "{bytes} bytes: inside");
        assert_eq!(at(&c, 90, 90, 0x10_0000), 0, "{bytes} bytes: outside");
        assert_eq!(at(&c, 20, 20, 0x30_0000), 0, "{bytes} bytes: its depth");
        assert_eq!(c.engine().triangles, 1);
        // Behind what is there: nothing changes.
        tri_3d(
            &mut c,
            [(10.0, 10.0), (100.0, 10.0), (10.0, 100.0)],
            0xFF_00FF00,
            100.0,
        );
        c.pull_for_2d();
        assert_eq!(at(&c, 20, 20, 0x10_0000), red, "{bytes} bytes: depth test");
    }
}

/// An ARGB8888 texture in the card's memory, drawn with the extended
/// combine as Quake II's renderer sets it (the FBI's `combineMode`
/// 80950831, TMU0's 80810802: the texel straight through).
#[test]
fn a_texture_in_card_memory_through_the_extended_combine() {
    let mut c = Vsa100::new(Model::Voodoo4);
    setup_3d(&mut c, 4);
    // An 8x8 texture at 2 MB: left half blue, right half white.
    for y in 0..8u32 {
        for x in 0..8u32 {
            let v = if x < 4 { 0xFF00_00FF } else { 0xFFFF_FFFF };
            c.write(1, 0x20_0000 + (y * 8 + x) * 4, v, !0, &mut []);
        }
    }
    // textureMode: ARGB8888 (15), point sampled, clamped; tLOD: 8x8
    // (levels 5 to 5, as 4.2: 20) square; texBaseAddr a byte address,
    // of level 0 (256x256): level 5 is past levels 0-4, as Glide
    // works the base out backwards.
    let tmu0 = 0x800;
    let before: u32 = (0..5).map(|l| (256u32 >> l).pow(2) * 4).sum();
    w3d(&mut c, tmu0 | 0x300, 15 << 8 | 0xC0);
    w3d(&mut c, tmu0 | 0x304, 20 << 6 | 20);
    w3d(&mut c, tmu0 | 0x30C, 0x20_0000 - before);
    w3d(&mut c, tmu0 | 0x208, 0x8081_0802);
    w3d(&mut c, 0x400 | 0x208, 0x8095_0831);
    // fbzColorPath as the renderer sends it, texturing on.
    w3d(&mut c, 0x104, 0x4C04_020A);
    // S and T in level-0 texels (256 across): level 5's 8 texels
    // across the triangle; W 1.
    w3d(&mut c, 0x260, 0x37 | 0x20 | 0x10);
    let v = [
        (0.0f32, 0.0f32, 0.0f32),
        (64.0, 0.0, 256.0),
        (0.0, 64.0, 0.0),
    ];
    for (k, (x, y, s)) in v.into_iter().enumerate() {
        f3d(&mut c, 0x264, x);
        f3d(&mut c, 0x268, y);
        w3d(&mut c, 0x26C, 0xFF80_8080);
        f3d(&mut c, 0x280, 0.0);
        f3d(&mut c, 0x288, 1.0);
        f3d(&mut c, 0x28C, s);
        f3d(&mut c, 0x290, 0.0);
        w3d(&mut c, if k == 0 { 0x2A4 } else { 0x2A0 }, 0);
    }
    c.pull_for_2d();
    let px = |c: &Vsa100, x: u32, y: u32| c.mem_word(0x10_0000 + (y * 640 + x) * 4) & 0xFF_FFFF;
    assert_eq!(px(&c, 4, 2), 0x00_00FF, "the texture's left (blue)");
    assert_eq!(px(&c, 50, 2), 0xFF_FFFF, "its right (white)");
}

// ---- the 3D engine on the GPU rasterisers --------------------------

use crate::voodoo2::raster::RasterBackend;

/// What a scene draws: Gouraud-shaded triangles with depth (dithered
/// at 16 bits), the same blended, textured from the card's memory
/// (ARGB8888 through the extended combine, as Quake II's renderer
/// sets it, or RGB565 through the Voodoo2's combine), or shaded with
/// the Y origin at the bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    Shaded,
    Blended,
    Textured,
    Textured565,
    Flipped,
}

fn mode_bytes(mode: u32) -> u32 {
    if mode == 2 {
        4
    } else {
        2
    }
}

/// A 640-pixel buffer's stride register, linear or tiled.
fn stride_of(mode: u32, tiled: bool) -> u32 {
    let line = 640 * mode_bytes(mode);
    if tiled {
        0x8000 | (line / 128)
    } else {
        line
    }
}

/// The card's `vsa_addr`, for reading a buffer back.
fn pixel_addr(base: u32, mode: u32, tiled: bool, x: u32, y: u32) -> u32 {
    let xb = x * mode_bytes(mode);
    let off = if tiled {
        let tiles = stride_of(mode, true) & 0x7F;
        ((y >> 5) * tiles + (xb >> 7)) * 4096 + (y & 31) * 128 + (xb & 127)
    } else {
        y * stride_of(mode, false) + xb
    };
    base + off
}

fn pixel_word(c: &Vsa100, a: u32, bytes: u32) -> u32 {
    if bytes == 4 {
        c.mem_word(a)
    } else {
        c.mem_word(a & !3) >> (8 * (a & 2)) & 0xFFFF
    }
}

/// A colour buffer word as (r, g, b, a) at 8 bits a channel.
fn decode(mode: u32, v: u32) -> [i32; 4] {
    let e5 = |c: u32| (c << 3 | c >> 2) as i32;
    match mode {
        2 => [
            (v >> 16 & 0xFF) as i32,
            (v >> 8 & 0xFF) as i32,
            (v & 0xFF) as i32,
            (v >> 24) as i32,
        ],
        1 => [e5(v >> 10 & 31), e5(v >> 5 & 31), e5(v & 31), 255],
        _ => {
            let g = v >> 5 & 63;
            [e5(v >> 11 & 31), (g << 2 | g >> 4) as i32, e5(v & 31), 255]
        }
    }
}

/// Small deterministic numbers for the scenes' triangles.
struct Lcg(u32);

impl Lcg {
    fn next(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % n
    }
}

/// A Voodoo4 that drew `scene` into a 640x480 colour buffer at 1 MB
/// and a depth buffer at 3 MB in renderMode format `mode` (0 RGB565,
/// 1 ARGB1555, 2 ARGB8888 with 24-bit depth and the stencil), linear
/// or tiled, on `backend`, with the card's memory brought up to date;
/// `None` when this machine has no such rasteriser.
fn draw_scene(backend: RasterBackend, scene: Scene, mode: u32, tiled: bool) -> Option<Vsa100> {
    draw_card(false, backend, scene, mode, tiled)
}

/// Both chips of a Voodoo5 set to draw 16-line bands in turn, as
/// Glide sets them: the second chip snooping the master's windows,
/// `sliCtrl` written to each through `chipMask` (the chips' bands the
/// other way round when the picture is flipped), and the two video
/// outputs combined.
fn sli_setup(c: &mut Vsa100, flipped: bool) {
    let s = c.function_mut(1).expect("a second chip");
    s.write(
        cfg::INIT_ENABLE,
        cfg::SNOOP | cfg::SNOOP_MEMBASE0 | cfg::SNOOP_MEMBASE1 | cfg::SNOOP_INIT,
    );
    s.write(cfg::VIDEO_CTRL1, 0x1010);
    let m = c.config_mut();
    m.write(cfg::VIDEO_CTRL0, 1 | 2 << 4);
    m.write(cfg::VIDEO_CTRL1, 0x10);
    m.write(cfg::VIDEO_CTRL2, 0x1010);
    for chip in 0..2u32 {
        let band = if flipped { 1 - chip } else { chip };
        w3d(c, 0x214, 1 << chip);
        w3d(c, 0x20C, 1 << 26 | 1 << 24 | 0x0F << 16 | band << 12 | 0x10);
    }
    w3d(c, 0x214, !0);
}

/// The picture a scene's card shows with its colour buffer as the
/// desktop.
fn shown_picture(c: &mut Vsa100, mode: u32, tiled: bool) -> Vec<u32> {
    let format = match mode {
        2 => 3,
        1 => 4,
        _ => 1,
    };
    wio(c, io::VID_SCREEN_SIZE, 480 << 12 | 640);
    wio(c, io::VID_DESKTOP_START_ADDR, 0x10_0000);
    wio(
        c,
        io::VID_DESKTOP_OVERLAY_STRIDE,
        stride_of(mode, tiled) & 0x7FFF,
    );
    wio(
        c,
        io::VID_PROC_CFG,
        1 | 1 << 7 | format << 18 | u32::from(tiled) << 24,
    );
    let mut out = Vec::new();
    assert_eq!(c.frame(&mut out), Some((640, 480)));
    out
}

/// [`draw_scene`]'s card, or with `sli` a Voodoo5 whose two chips
/// draw the scene between them ([`sli_setup`]).
fn draw_card(
    sli: bool,
    backend: RasterBackend,
    scene: Scene,
    mode: u32,
    tiled: bool,
) -> Option<Vsa100> {
    let mut c = Vsa100::new(if sli { Model::Voodoo5 } else { Model::Voodoo4 });
    // (Whatever `VOODOO2_RASTER` says: the reference is the CPU.)
    c.choose_raster(backend);
    if c.raster_backend() != backend {
        let note = c.raster_note().unwrap_or_default();
        mac_core::fixtures::skip(&format!("{}: {note}", backend.name()));
        return None;
    }
    let c = &mut c;
    let bytes = mode_bytes(mode);
    if sli {
        sli_setup(c, scene == Scene::Flipped);
    }
    // The Y origin's top: the last row of a chip's own lines.
    let top = if sli { 239 } else { 479 };
    let flip = if scene == Scene::Flipped { top << 3 } else { 0 };
    w3d(c, 0x1E0, mode | flip);
    w3d(c, 0x1EC, 0x10_0000);
    w3d(c, 0x1F0, stride_of(mode, tiled));
    w3d(c, 0x1F4, 0x30_0000);
    w3d(c, 0x1F8, stride_of(mode, tiled));
    w3d(c, 0x118, 640);
    w3d(c, 0x11C, 480);
    // Cleared: a dark blue, depth far, at 32 bits the stencil 0xAB.
    w3d(c, 0x148, 0x8020_3040);
    w3d(c, 0x130, if bytes == 4 { 0xABFF_FFFF } else { 0xFFFF });
    w3d(c, 0x110, 0x601);
    w3d(c, 0x124, 0);
    // Clip, colour and depth writes, depth test LESS.
    let mut fbz = 0x601 | 0x10 | 1 << 5;
    let textured = matches!(scene, Scene::Textured | Scene::Textured565);
    if bytes == 2 && scene != Scene::Blended {
        fbz |= 0x100;
    }
    if scene == Scene::Flipped {
        fbz |= 1 << 17;
    }
    w3d(c, 0x104, 0);
    if scene == Scene::Blended {
        // Source alpha over one less it, alpha the same.
        w3d(c, 0x10C, 1 << 4 | 1 << 8 | 5 << 12 | 1 << 16 | 5 << 20);
    }
    let tmu0 = 0x800;
    if textured {
        // A 32x32 texture at 8 MB (level 3 of a 256x256 chain): a
        // gradient with a checker in it.
        let wide = scene == Scene::Textured;
        let tb = if wide { 4 } else { 2 };
        for y in 0..32u32 {
            for x in 0..32u32 {
                let on = (x / 4 + y / 4) % 2 == 0;
                let (r, g, b) = (x * 8, y * 8, if on { 255 } else { 32 });
                let a = 0x80_0000 + (y * 32 + x) * tb;
                let v = if wide {
                    0xFF00_0000 | r << 16 | g << 8 | b
                } else {
                    (r >> 3) << 11 | (g >> 2) << 5 | b >> 3
                };
                if wide {
                    c.write(1, a, v, !0, &mut []);
                } else {
                    let old = c.mem_word(a & !3);
                    let sh = 8 * (a & 2);
                    c.write(1, a & !3, old & !(0xFFFF << sh) | v << sh, !0, &mut []);
                }
            }
        }
        let before: u32 = (0..3).map(|l| (256u32 >> l).pow(2) * tb).sum();
        w3d(c, tmu0 | 0x304, 12 << 6 | 12);
        w3d(c, tmu0 | 0x30C, 0x80_0000 - before);
        if wide {
            w3d(c, tmu0 | 0x300, 15 << 8 | 0xC0);
            w3d(c, tmu0 | 0x208, 0x8081_0802);
            w3d(c, 0x400 | 0x208, 0x8095_0831);
            w3d(c, 0x104, 0x4C04_020A);
        } else {
            // The TMU's texel straight through; the FBI takes it.
            w3d(
                c,
                tmu0 | 0x300,
                10 << 8 | 0xC0 | 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27,
            );
            w3d(c, 0x104, 1 | 1 << 27);
        }
    }
    w3d(c, 0x110, fbz);
    w3d(c, 0x260, 0x37 | if textured { 0x30 } else { 0 });
    let mut rng = Lcg(0x5EED + mode * 7 + u32::from(tiled));
    for _ in 0..14 {
        for k in 0..3 {
            let (x, y) = (rng.next(700) as f32 - 30.0, rng.next(540) as f32 - 30.0);
            let alpha = if scene == Scene::Blended {
                0x40 + rng.next(0x80)
            } else {
                0xFF
            };
            let argb = alpha << 24 | rng.next(0x100_0000);
            let z = rng.next(60000) as f32 + 0.25;
            f3d(c, 0x264, x);
            f3d(c, 0x268, y);
            w3d(c, 0x26C, argb);
            f3d(c, 0x280, z);
            if textured {
                f3d(c, 0x288, 1.0);
                f3d(c, 0x28C, x.clamp(0.0, 640.0) * 256.0 / 640.0);
                f3d(c, 0x290, y.clamp(0.0, 480.0) * 256.0 / 480.0);
            }
            w3d(c, if k == 0 { 0x2A4 } else { 0x2A0 }, 0);
        }
    }
    c.pull_for_2d();
    if let Some(s) = c.slave.as_deref_mut() {
        s.pull_for_2d();
    }
    Some(std::mem::replace(c, Vsa100::new(Model::Voodoo4)))
}

/// Two cards' buffers after a scene: colour within a step of the
/// format, depth within a few units, the stencil exact, at all but a
/// few pixels (edges and texel boundaries, where `f32` and `f64` may
/// fall on either side); `steps` the steps of the format colour may
/// be off by. Returns the pixels the scene drew.
fn same_within(
    cpu: &Vsa100,
    gpu: &Vsa100,
    mode: u32,
    tiled: bool,
    steps: i32,
    what: &str,
) -> usize {
    let bytes = mode_bytes(mode);
    let clear = pixel_word(cpu, pixel_addr(0x10_0000, mode, tiled, 639, 479), bytes);
    let (tol, ztol) = if bytes == 4 {
        (3 * steps, 600)
    } else {
        (8 * steps, 3)
    };
    let (mut drawn, mut bad) = (0, 0);
    let mut first = None;
    for y in 0..480 {
        for x in 0..640 {
            let ca = pixel_addr(0x10_0000, mode, tiled, x, y);
            let (a, b) = (pixel_word(cpu, ca, bytes), pixel_word(gpu, ca, bytes));
            if a != clear {
                drawn += 1;
            }
            let (da, db) = (decode(mode, a), decode(mode, b));
            let colour = (0..4).all(|k| (da[k] - db[k]).abs() <= tol);
            let za = pixel_addr(0x30_0000, mode, tiled, x, y);
            let (a, b) = (pixel_word(cpu, za, bytes), pixel_word(gpu, za, bytes));
            let m = if bytes == 4 { 0xFF_FFFF } else { 0xFFFF };
            let depth = ((a & m) as i32 - (b & m) as i32).abs() <= ztol;
            let stencil = bytes == 2 || a >> 24 == b >> 24;
            if !(colour && depth && stencil) {
                bad += 1;
                first.get_or_insert((x, y, da, db, a, b));
            }
        }
    }
    assert!(
        bad <= 640 * 480 / 200,
        "{what}: {bad} pixels differ, the first {first:?} (x, y, colours, aux words)"
    );
    drawn
}

/// The render backend keeps its targets from one batch to the next
/// while the batches draw into the same buffers: host writes elsewhere
/// in the memory (a texture going up, by a write or by the 2D
/// engine's fill as MacVoodoo's blits do) end a batch but copy nothing.
/// The targets go back into the memory when it is read, and before the
/// host's own pixels in those buffers go up, which then survive.
#[test]
fn the_render_backend_copies_its_targets_back_only_when_needed() {
    let mut gpu = Vsa100::new(Model::Voodoo4);
    gpu.choose_raster(RasterBackend::GpuRender);
    if gpu.raster_backend() != RasterBackend::GpuRender {
        let note = gpu.raster_note().unwrap_or_default();
        mac_core::fixtures::skip(&format!("gpu-render: {note}"));
        return;
    }
    let mut cpu = Vsa100::new(Model::Voodoo4);
    cpu.choose_raster(RasterBackend::Cpu);
    let copies = |c: &Vsa100| {
        let (unpacks, packs, _) = c.engine().raster_copies();
        Some((unpacks, packs))
    };
    // A pixel of the colour buffer (1 MB) or the depth buffer (3 MB).
    let px = |c: &mut Vsa100, base: u32, x: u32, y: u32| {
        let a = base + y * 1280 + x * 2;
        c.mem_read(a & !3) >> (8 * (a & 2)) & 0xFFFF
    };
    let (col, aux) = (0x10_0000, 0x30_0000);
    // A 4x4 fill by the 2D engine, 16 bits a pixel, 1280 bytes a line.
    let fill_2d = |c: &mut Vsa100, base: u32, (x, y): (u32, u32), colour: u32| {
        let mut w2 = |off: u32, v: u32| c.write(0, 0x10_0000 + off, v, !0, &mut []);
        w2(r2d::DST_BASE_ADDR, base);
        w2(r2d::DST_FORMAT, 3 << 16 | 1280);
        w2(r2d::COLOR_FORE, colour);
        w2(r2d::DST_SIZE, 4 << 16 | 4);
        w2(r2d::DST_XY, y << 16 | x);
        w2(r2d::COMMAND, 0xF0 << 24 | 0x100 | 5);
    };
    // The largest triangle first, then three inside its box, nearer
    // each time; a word of "texture" memory written before each.
    let tris = [
        (
            [(20.0, 20.0), (200.0, 20.0), (20.0, 200.0)],
            0xFF_FF0000,
            40.0,
        ),
        (
            [(30.0, 30.0), (120.0, 30.0), (30.0, 120.0)],
            0xFF_00FF00,
            30.0,
        ),
        (
            [(40.0, 40.0), (90.0, 40.0), (40.0, 90.0)],
            0xFF_0000FF,
            20.0,
        ),
        (
            [(45.0, 45.0), (60.0, 45.0), (45.0, 60.0)],
            0xFF_FFFFFF,
            10.0,
        ),
    ];
    let points = [(190, 22), (110, 35), (80, 45), (48, 48), (150, 150), (5, 5)];
    for c in [&mut gpu, &mut cpu] {
        setup_3d(c, 2);
        w3d(c, 0x104, 0);
        w3d(c, 0x110, 0x601 | 0x10 | 1 << 5);
        for (n, (v, argb, z)) in tris.into_iter().enumerate() {
            c.mem_write(0x60_0000 + 4 * n as u32, 0x1234_5678, !0);
            fill_2d(c, 0x61_0000, (n as u32, 0), 0x5555);
            tri_3d(c, v, argb, z);
        }
    }
    // Three batches sent (the fourth triangle waits): one rectangle
    // into the targets for all of them, nothing back yet.
    assert_eq!(copies(&gpu), Some((1, 0)));
    for (x, y) in points {
        for base in [col, aux] {
            let want = px(&mut cpu, base, x, y);
            assert_eq!(px(&mut gpu, base, x, y), want, "({x}, {y}) of {base:x}");
        }
    }
    assert_eq!(px(&mut gpu, col, 48, 48), 0xFFFF, "the nearest triangle");
    // Reading brought the targets back, once.
    assert_eq!(copies(&gpu), Some((1, 1)));
    // The host writes two pixels of the colour buffer inside the
    // targets' rectangle; a triangle beside them follows.
    for c in [&mut gpu, &mut cpu] {
        c.mem_write(col + 180 * 1280 + 180 * 2, 0x07E0_07E0, !0);
        tri_3d(
            c,
            [(100.0, 100.0), (110.0, 100.0), (100.0, 110.0)],
            0xFF_FFFF00,
            5.0,
        );
    }
    for (x, y) in [(180, 180), (181, 180), (102, 102), (48, 48), (190, 22)] {
        let want = px(&mut cpu, col, x, y);
        assert_eq!(px(&mut gpu, col, x, y), want, "({x}, {y}) after the host's");
    }
    assert_eq!(
        px(&mut gpu, col, 180, 180),
        0x07E0,
        "the host's pixel is kept"
    );
    assert_eq!(px(&mut gpu, col, 102, 102), 0xFFE0, "the last triangle");
    // The buffers went into the targets again for that triangle, and
    // came back for the read.
    assert_eq!(copies(&gpu), Some((2, 2)));
    // The 2D engine fills pixels of the colour buffer: only then does
    // it bring the 3D engine's pixels up, and its own are kept.
    for c in [&mut gpu, &mut cpu] {
        tri_3d(c, [(60.0, 150.0), (70.0, 150.0), (60.0, 160.0)], !0, 1.0);
        fill_2d(c, col, (150, 150), 0x001F);
        tri_3d(c, [(80.0, 150.0), (90.0, 150.0), (80.0, 160.0)], !0, 1.0);
    }
    for (x, y) in [(150, 150), (153, 153), (154, 154), (62, 152), (82, 152)] {
        let want = px(&mut cpu, col, x, y);
        assert_eq!(px(&mut gpu, col, x, y), want, "({x}, {y}) after the fill");
    }
    assert_eq!(px(&mut gpu, col, 151, 151), 0x001F, "the 2D engine's pixel");
    assert_eq!(px(&mut gpu, col, 62, 152), 0xFFFF, "the triangle before it");
    assert_eq!(px(&mut gpu, col, 82, 152), 0xFFFF, "the triangle after it");
}

/// The compute and render rasterisers draw what the CPU draws, into
/// RGB565, ARGB1555 and ARGB8888 buffers, linear and tiled, shaded,
/// blended, textured from the card's memory through both combines and
/// flipped; the stencil above 24-bit depth stays. Skipped (saying so)
/// without a GPU.
#[test]
fn the_gpu_rasterisers_draw_what_the_cpu_draws() {
    let scenes = [
        (Scene::Shaded, 0, false),
        (Scene::Shaded, 0, true),
        (Scene::Shaded, 1, false),
        (Scene::Shaded, 2, false),
        (Scene::Shaded, 2, true),
        (Scene::Blended, 0, false),
        (Scene::Blended, 2, true),
        (Scene::Textured, 0, true),
        (Scene::Textured, 2, false),
        (Scene::Textured565, 1, true),
        (Scene::Flipped, 0, false),
        (Scene::Flipped, 2, true),
    ];
    for backend in [RasterBackend::GpuCompute, RasterBackend::GpuRender] {
        for &(scene, mode, tiled) in &scenes {
            let what = format!("{} {scene:?} mode {mode} tiled {tiled}", backend.name());
            let Some(gpu) = draw_scene(backend, scene, mode, tiled) else {
                return;
            };
            let cpu = draw_scene(RasterBackend::Cpu, scene, mode, tiled).unwrap();
            // The render backend blends a run of triangles at 8 bits a
            // channel and narrows once, where the chip narrows to 16
            // bits after each: a few steps apart where they pile up.
            let blended = backend == RasterBackend::GpuRender && scene == Scene::Blended;
            let steps = if blended { 4 } else { 1 };
            let drawn = same_within(&cpu, &gpu, mode, tiled, steps, &what);
            assert!(drawn > 20_000, "{what}: only {drawn} pixels drawn");
        }
    }
}

/// Glide's command FIFO by hole counting: words written straight into
/// the FIFO's memory run as they arrive. A packet 1 (fbzColorPath),
/// then a packet 3 (a triangle of XY and packed colour) draw.
#[test]
fn a_hole_counting_fifo_runs_a_triangle_packet() {
    let mut c = Vsa100::new(Model::Voodoo4);
    setup_3d(&mut c, 2);
    let reg =
        |c: &mut Vsa100, i: usize, v: u32| c.write(0, 0x8_0000 + 4 * i as u32, v, !0, &mut []);
    reg(&mut c, cmd::BASE_ADDR0, 0x100);
    reg(&mut c, cmd::RD_PTR_L0, 0x10_0000);
    // Enabled, 16 pages, hole counting (bit 10 clear).
    reg(&mut c, cmd::BASE_SIZE0, 0x10F);
    let words = [
        // Packet 1: one word to fbzColorPath (word 0x41), FBI chip.
        1 << 16 | (0x41 | 1 << 8) << 3 | 1,
        0,
        // Packet 3: independent triangles, 3 vertices, RGB+alpha
        // packed (bit 28, mask bits 0-1).
        1 << 28 | 3 << 10 | 3 << 6 | 3,
    ];
    let mut all = words.to_vec();
    for (x, y) in [(5.0f32, 5.0f32), (60.0, 5.0), (5.0, 60.0)] {
        all.extend([x.to_bits(), y.to_bits(), 0xFF00_FF00]);
    }
    // The colour buffer is elsewhere (1 MB is the FIFO here).
    w3d(&mut c, 0x1EC, 0x40_0000);
    for (k, w) in all.into_iter().enumerate() {
        c.write(1, 0x10_0000 + 4 * k as u32, w, !0, &mut []);
    }
    assert_eq!(c.engine().triangles, 1, "the packet ran");
    let a = 0x40_0000 + (10 * 640 + 10) * 2;
    c.pull_for_2d();
    assert_eq!(c.mem_word(a) & 0xFFFF, 0x07E0, "green, RGB565");
    assert_eq!(c.cmd[cmd::DEPTH0], 0, "nothing left to run");
}

/// A hole-counting FIFO only counts a word that leaves the packet at
/// its read pointer short, without reading the packet again; the
/// header is still looked at each time, so one rewritten while its
/// packet waits is taken as it now reads, and a write to the FIFO's
/// registers starts over.
#[test]
fn a_waiting_packet_is_read_again_when_its_header_or_the_fifo_changes() {
    let mut c = Vsa100::new(Model::Voodoo4);
    setup_3d(&mut c, 2);
    let reg =
        |c: &mut Vsa100, i: usize, v: u32| c.write(0, 0x8_0000 + 4 * i as u32, v, !0, &mut []);
    reg(&mut c, cmd::BASE_ADDR0, 0x100);
    reg(&mut c, cmd::RD_PTR_L0, 0x10_0000);
    reg(&mut c, cmd::BASE_SIZE0, 0x10F);
    let lfb = |c: &mut Vsa100, k: u32, v: u32| c.write(1, 0x10_0000 + 4 * k, v, !0, &mut []);
    // Packet 1, three words to fbzColorPath: the header and one word.
    let header = |n: u32| n << 16 | (0x41 | 1 << 8) << 3 | 1;
    lfb(&mut c, 0, header(3));
    assert_eq!(c.fifo_wait[0].need, 4);
    lfb(&mut c, 1, 0x11);
    assert_eq!((c.cmd_packets, c.cmd[cmd::DEPTH0]), (0, 2), "counted");
    assert_eq!(c.traffic.fifo_area_writes[0], 2);
    // The header written again, now for one word: that is a third
    // word by the count, and the packet (two words) runs; the word
    // after it (zero, a NOP) is the third.
    lfb(&mut c, 0, header(1));
    assert_eq!((c.cmd_packets, c.cmd[cmd::DEPTH0]), (2, 0));
    assert_eq!(c.cmd[cmd::RD_PTR_L0], 0x10_000C);
    // A packet waits again; the read pointer written drops what was
    // counted and what was remembered.
    lfb(&mut c, 3, header(3));
    lfb(&mut c, 4, 0x22);
    assert_eq!(c.fifo_wait[0].need, 4);
    reg(&mut c, cmd::RD_PTR_L0, 0x10_0000);
    assert_eq!(c.fifo_wait[0].need, 0);
    // From the start: the one-word packet there, with its word.
    lfb(&mut c, 0, header(1));
    assert_eq!(c.cmd_packets, 2, "one word of two");
    lfb(&mut c, 1, 0x33);
    assert_eq!((c.cmd_packets, c.cmd[cmd::DEPTH0]), (3, 0));
    // Each word of a whole packet is counted on the way.
    lfb(&mut c, 2, header(3));
    for k in 0..2 {
        lfb(&mut c, 3 + k, 0x44);
        assert_eq!(c.cmd[cmd::DEPTH0], 2 + k);
        assert_eq!(c.cmd[cmd::A_MAX0], 0x10_000C + 4 * k);
    }
    lfb(&mut c, 5, 0x55);
    assert_eq!((c.cmd_packets, c.cmd[cmd::DEPTH0]), (4, 0));
    assert_eq!(c.cmd[cmd::RD_PTR_L0], 0x10_0018);
}

/// As MacVoodoo's OpenGL shows Quake II: the desktop off, the overlay
/// on (`vidProcCfg` 02110101: RGB1555, tiled, its stride 10 tiles in
/// the upper half of the stride register). A swap shows the buffer in
/// `leftOverlayBuf`, read tile by tile (128 bytes by 32 lines). With
/// the desktop on again the desktop shows, unmoved.
#[test]
fn a_swap_shows_the_overlay_buffer_tiled() {
    let mut c = Vsa100::new(Model::Voodoo4);
    wio(&mut c, io::VID_SCREEN_SIZE, 64 << 12 | 128);
    wio(&mut c, io::VID_DESKTOP_START_ADDR, 0x1000);
    wio(&mut c, io::VID_PROC_CFG, 0x0211_0101);
    wio(&mut c, io::VID_DESKTOP_OVERLAY_STRIDE, 2 << 16 | 0x100);
    // In the tiled buffer at 2 MB: pixel (64, 33) is in tile 3 (row
    // 1, column 1), line 1, byte 0 of it; RGB1555 red.
    let a = 0x20_0000 + 3 * 4096 + 128;
    c.write(1, a, 0x7C00, 0xFFFF, &mut []);
    w3d(&mut c, 0x250, 0x20_0000);
    w3d(&mut c, 0x128, 0);
    assert_eq!(c.engine().swaps, 1);
    let mut out = Vec::new();
    assert_eq!(c.frame(&mut out), Some((128, 64)));
    assert_eq!(out[33 * 128 + 64], 0xFF_0000);
    assert_eq!(out[33 * 128 + 63], 0);
    assert_eq!(
        c.io(io::VID_DESKTOP_START_ADDR),
        0x1000,
        "the desktop unmoved"
    );
}

/// A 64x2 desktop at 8 bits a pixel through the colour table.
#[test]
fn the_desktop_is_shown_through_the_colour_table_with_the_cursor() {
    let mut c = Vsa100::new(Model::Voodoo4);
    wio(&mut c, io::VID_SCREEN_SIZE, 2 << 12 | 64);
    wio(&mut c, io::VID_DESKTOP_START_ADDR, 0x1000);
    wio(&mut c, io::VID_DESKTOP_OVERLAY_STRIDE, 64);
    wio(&mut c, io::VID_PROC_CFG, 1);
    wio(&mut c, io::DAC_ADDR, 7);
    wio(&mut c, io::DAC_DATA, 0x0012_3456);
    assert_eq!(c.read(0, io::DAC_DATA), 0x0012_3456);
    for x in (0..64).step_by(4) {
        c.write(1, 0x1000 + x, 0x0707_0707, !0, &mut []);
    }
    let mut out = Vec::new();
    assert_eq!(c.frame(&mut out), Some((64, 2)));
    assert_eq!(out[0], 0x12_3456);
    // The cursor: its first pixel colour 1 (AND 0, XOR 1), placed at
    // (5, 0): location (5 + 63, 0 + 63).
    wio(&mut c, io::HW_CUR_PAT_ADDR, 0x8000);
    wio(&mut c, io::HW_CUR_C1, 0x00AB_CDEF);
    wio(&mut c, io::HW_CUR_LOC, 63 << 16 | 68);
    for row in 0..64u32 {
        c.write(1, 0x8000 + row * 16, !0, !0, &mut []);
        c.write(1, 0x8004 + row * 16, !0, !0, &mut []);
        c.write(1, 0x8008 + row * 16, 0, !0, &mut []);
        c.write(1, 0x800C + row * 16, 0, !0, &mut []);
    }
    c.write(1, 0x8000, 0xFFFF_FF7F, !0, &mut []);
    c.write(1, 0x8008, 0x80, !0, &mut []);
    wio(&mut c, io::VID_PROC_CFG, 1 | 1 << 27);
    c.frame(&mut out);
    assert_eq!(out[5], 0xAB_CDEF);
    assert_eq!(out[6], 0x12_3456);
}

/// MacVoodoo's QuickDraw fills through command FIFO 0, as seen: the
/// FIFO at page 1, 64 pages, enabled without hole counting; a type 2
/// packet (2D registers by mask: dstBaseAddr, dstFormat, colorFore,
/// dstSize, dstXY, command) and a NOP, bumped in by 7 and 1. The fill
/// lands in the 32-bit desktop and the read pointer moves past both.
#[test]
fn the_command_fifo_runs_macvoodoos_fills() {
    let mut c = Vsa100::new(Model::Voodoo4);
    let reg =
        |c: &mut Vsa100, i: usize, v: u32| c.write(0, 0x8_0000 + 4 * i as u32, v, !0, &mut []);
    reg(&mut c, cmd::BASE_ADDR0, 1);
    reg(&mut c, cmd::RD_PTR_L0, 0x1000);
    reg(&mut c, cmd::BASE_SIZE0, 0x53F);
    let packet = [
        0x3C00_0062u32,
        0x0010_0000,
        0x0005_0A00,
        0x00AA_BBCC,
        0x0002_0003,
        0x0001_0004,
        0xCC00_0105,
        0,
    ];
    for (k, &w) in packet.iter().enumerate() {
        c.write(1, 0x1000 + 4 * k as u32, w, !0, &mut []);
    }
    reg(&mut c, cmd::BUMP0, 7);
    reg(&mut c, cmd::BUMP0, 1);
    assert_eq!(c.cmd_packets, 2);
    assert_eq!(c.read(0, 0x8_0000 + 4 * cmd::RD_PTR_L0 as u32), 0x1020);
    // A 3x2 fill at (4, 1), stride 0xA00, four bytes a pixel.
    let at = |x: u32, y: u32| c.mem_word(0x10_0000 + y * 0xA00 + 4 * x);
    assert_eq!(at(4, 1), 0x00AA_BBCC);
    assert_eq!(at(6, 2), 0x00AA_BBCC);
    assert_eq!(at(7, 1), 0, "past the fill");
    assert_eq!(at(4, 0), 0, "above it");
}

/// The master's frame buffer window: its second 32 MB reaches the
/// same memory as the first (MacVoodoo puts its command FIFO's words
/// there while the FIFO's base says page 1).
#[test]
fn the_voodoo5_reaches_one_chips_memory_through_both_halves() {
    let mut c = Vsa100::new(Model::Voodoo5);
    c.write(1, (32 << 20) + 0x1000, 0x1234_5678, !0, &mut []);
    assert_eq!(c.mem_word(0x1000), 0x1234_5678);
    assert_eq!(c.read(1, 0x1000), 0x1234_5678);
}

/// The Voodoo5's two chips: two PCI functions, each with its own
/// registers and 32 MB (64 MB on the card); the Voodoo4 has one.
/// Function 1's windows are the card's windows 8 and up.
#[test]
fn the_voodoo5s_second_chip_is_function_1_with_its_own_registers_and_memory() {
    let mut four = Vsa100::new(Model::Voodoo4);
    assert_eq!(four.functions(), 1);
    assert!(four.function(1).is_none() && four.slave().is_none());
    assert_eq!(four.mem.len(), 32 << 20);

    let mut c = Vsa100::new(Model::Voodoo5);
    assert_eq!(c.functions(), 2);
    let f1 = c.function(1).expect("function 1").clone();
    assert_eq!(f1.read(0), u32::from(DEVICE) << 16 | u32::from(VENDOR));
    assert_eq!(f1.read(0x2C), VOODOO5_SUBSYSTEM);
    assert_eq!(c.config().read(0x2C), VOODOO5_SUBSYSTEM);
    assert_eq!(
        c.mem.len() + c.slave().unwrap().mem.len(),
        Model::Voodoo5.memory(),
        "32 MB a chip"
    );
    // The header says multi-function once cfgInitEnable asks.
    assert_eq!(c.config_mut().read(0x0C) >> 16 & 0x80, 0);
    c.config_mut().write(cfg::INIT_ENABLE, cfg::MULTI_FUNCTION);
    assert_eq!(c.config_mut().read(0x0C) >> 16 & 0x80, 0x80);

    // Memory: each chip's own.
    c.write(1, 0x2000, 0x1111_1111, !0, &mut []);
    c.write(8 + 1, 0x2000, 0x2222_2222, !0, &mut []);
    assert_eq!(c.read(1, 0x2000), 0x1111_1111);
    assert_eq!(c.read(8 + 1, 0x2000), 0x2222_2222);
    assert_eq!(c.mem_word(0x2000), 0x1111_1111);
    assert_eq!(c.slave().unwrap().mem_word(0x2000), 0x2222_2222);
    // Registers: each chip's own (an I/O register, a 3D one).
    wio(&mut c, io::MISC_INIT1, 0x0060_0001);
    c.write(8, io::MISC_INIT1, 0x0060_0000, !0, &mut []);
    c.write(8, 0x20_0000 + 0x1E0, 2, !0, &mut []);
    assert_eq!(c.read(0, io::MISC_INIT1), 0x0060_0001);
    assert_eq!(c.read(8, io::MISC_INIT1), 0x0060_0000);
    assert_eq!(c.read(8, 0x20_0000 + 0x1E0), 2);
    assert_eq!(c.read(0, 0x20_0000 + 0x1E0), 0);
    // The second chip reads idle, as the driver waits for.
    assert_eq!(c.read(8, 0x20_0000) & 0x1F, 0x1F);
    // A Voodoo4 has nothing there.
    four.write(8 + 1, 0x2000, 0x3333_3333, !0, &mut []);
    assert_eq!(four.read(8 + 1, 0x2000), 0);
    assert_eq!(four.mem_word(0x2000), 0);
}

/// Writes to the master's windows reach the second chip only while
/// it snoops them (`cfgInitEnable`, with the windows' addresses the
/// master's); the I/O registers need their own bit; `chipMask`
/// chooses which chips take 3D register writes.
#[test]
fn the_second_chip_snoops_the_masters_windows_when_told_to() {
    let mut c = Vsa100::new(Model::Voodoo5);
    // As firmware places the master: registers A0000000, memory
    // 90000000.
    c.config_mut().write(0x10, 0xA000_0000);
    c.config_mut().write(0x14, 0x9000_0000);
    let slave_word = |c: &Vsa100, a: u32| c.slave().unwrap().mem_word(a);
    c.write(1, 0x3000, 0xAAAA_0001, !0, &mut []);
    w3d(&mut c, 0x1EC, 0x12_3000);
    assert_eq!(slave_word(&c, 0x3000), 0, "not snooping");
    assert_eq!(c.read(8, 0x20_0000 + 0x1EC), 0);

    // Snooping on, but for windows somewhere else.
    let on = cfg::SNOOP | cfg::SNOOP_MEMBASE0 | cfg::SNOOP_MEMBASE1;
    let f1 = c.function_mut(1).unwrap();
    f1.write(cfg::INIT_ENABLE, on | 0x100 << cfg::SNOOP_BASE0_SHIFT);
    f1.write(cfg::PCI_DECODE, 0x100 << cfg::SNOOP_BASE1_SHIFT);
    c.write(1, 0x3000, 0xAAAA_0002, !0, &mut []);
    w3d(&mut c, 0x1EC, 0x12_4000);
    assert_eq!(slave_word(&c, 0x3000), 0, "another window's writes");
    assert_eq!(c.read(8, 0x20_0000 + 0x1EC), 0);

    // The master's windows (MacVoodoo's values: 280 and 240).
    let f1 = c.function_mut(1).unwrap();
    f1.write(cfg::INIT_ENABLE, on | 0x280 << cfg::SNOOP_BASE0_SHIFT);
    f1.write(cfg::PCI_DECODE, 0x0900_5445);
    c.write(1, 0x3000, 0xAAAA_0003, !0, &mut []);
    w3d(&mut c, 0x1EC, 0x12_5000);
    wio(&mut c, io::MISC_INIT1, 0x77);
    assert_eq!(slave_word(&c, 0x3000), 0xAAAA_0003, "broadcast");
    assert_eq!(c.mem_word(0x3000), 0xAAAA_0003);
    assert_eq!(c.read(8, 0x20_0000 + 0x1EC), 0x12_5000);
    assert_eq!(c.read(8, io::MISC_INIT1), 0, "I/O registers not yet");
    let f1 = c.function_mut(1).unwrap();
    let e = f1.read(cfg::INIT_ENABLE);
    f1.write(cfg::INIT_ENABLE, e | cfg::SNOOP_INIT);
    wio(&mut c, io::MISC_INIT1, 0x78);
    assert_eq!(c.read(8, io::MISC_INIT1), 0x78);
    // The second chip's own windows stay its own.
    c.write(8 + 1, 0x3000, 0xBBBB_0001, !0, &mut []);
    assert_eq!(c.mem_word(0x3000), 0xAAAA_0003);

    // chipMask: the master alone, the second chip alone, both.
    w3d(&mut c, 0x214, 1);
    w3d(&mut c, 0x20C, 0x050F_0010);
    w3d(&mut c, 0x214, 2);
    w3d(&mut c, 0x20C, 0x050F_1010);
    w3d(&mut c, 0x214, !0);
    w3d(&mut c, 0x1F0, 0x500);
    assert_eq!(c.read(0, 0x20_0000 + 0x20C), 0x050F_0010);
    assert_eq!(c.read(8, 0x20_0000 + 0x20C), 0x050F_1010);
    assert_eq!(c.read(0, 0x20_0000 + 0x1F0), 0x500);
    assert_eq!(c.read(8, 0x20_0000 + 0x1F0), 0x500);
}

/// A saved state holds both chips' memory and 3D engines. Loaded in
/// place of a card that has drawn on since, the card shows the saved
/// picture and draws on from it as the first did: on a GPU rasteriser
/// that is the GPU's copy of the memory made anew from the loaded
/// one, with nothing of the card it replaces.
#[test]
fn a_loaded_state_brings_back_both_chips_memory_and_the_gpus_copy() {
    let (mode, tiled) = (2, false);
    // A fill of the left half, by both chips.
    let fill = |c: &mut Vsa100| {
        w3d(c, 0x118, 320);
        w3d(c, 0x148, 0x80F0_C010);
        w3d(c, 0x124, 0);
    };
    // The picture, with what a GPU drew brought into the memory.
    let shown = |c: &mut Vsa100| {
        c.sync_raster();
        shown_picture(c, mode, tiled)
    };
    for backend in [
        RasterBackend::Cpu,
        RasterBackend::GpuCompute,
        RasterBackend::GpuRender,
    ] {
        let what = backend.name();
        let Some(mut c) = draw_card(true, backend, Scene::Textured, mode, tiled) else {
            continue;
        };
        let saved = shown(&mut c);
        let state = postcard::to_stdvec(&c).expect("saved");
        assert!(state.len() > 64 << 20, "{what}: both chips' 32 MB");
        fill(&mut c);
        let filled = shown(&mut c);
        assert!(filled != saved, "{what}: the card drew on");

        // As a machine loads it: the state's card, then the
        // rasteriser of the card it replaces.
        let mut back: Vsa100 = postcard::from_bytes(&state).expect("restored");
        assert_eq!(back.raster_backend(), RasterBackend::Cpu, "as loaded");
        back.choose_raster(c.raster_backend());
        drop(c);
        assert_eq!(back.raster_backend(), backend, "{what}");
        assert!(
            shown(&mut back) == saved,
            "{what}: the saved picture, not the later one"
        );
        fill(&mut back);
        assert!(
            shown(&mut back) == filled,
            "{what}: drawn on from the loaded memory"
        );
        // And saved again from the GPU, the same state.
        let mut again: Vsa100 = postcard::from_bytes(&state).expect("restored");
        again.choose_raster(backend);
        again.sync_raster();
        assert!(
            postcard::to_stdvec(&again).expect("saved") == state,
            "{what}"
        );
    }
}

/// Scan-line interleaving: the Voodoo5's chips draw 16-line bands in
/// turn, each keeping only its own lines (half the picture's rows),
/// and the combined video shows what one chip alone would have
/// drawn, exactly, on the CPU; the GPU rasterisers draw each chip's
/// buffers as the CPU does.
#[test]
fn two_chips_interleave_their_bands_into_one_picture() {
    let scenes = [
        (Scene::Shaded, 0, false),
        (Scene::Shaded, 2, true),
        (Scene::Blended, 0, true),
        (Scene::Textured, 2, false),
        (Scene::Textured565, 1, true),
        (Scene::Flipped, 0, false),
        (Scene::Flipped, 2, true),
    ];
    for &(scene, mode, tiled) in &scenes {
        let what = format!("{scene:?} mode {mode} tiled {tiled}");
        let mut one = draw_card(false, RasterBackend::Cpu, scene, mode, tiled).unwrap();
        let mut two = draw_card(true, RasterBackend::Cpu, scene, mode, tiled).unwrap();
        let single = shown_picture(&mut one, mode, tiled);
        let combined = shown_picture(&mut two, mode, tiled);
        let off = single
            .iter()
            .zip(&combined)
            .position(|(a, b)| a != b)
            .map(|i| (i % 640, i / 640));
        assert_eq!(off, None, "{what}: the pictures differ first at (x, y)");
        assert!(
            single.iter().filter(|&&p| p != single[0]).count() > 20_000,
            "{what}: a picture was drawn"
        );
        // Each chip holds 240 rows; the master's video alone shows
        // its bands doubled up, not the picture.
        let bytes = mode_bytes(mode);
        for chip in [&two, two.slave().unwrap()] {
            for y in [240, 300, 479] {
                for x in [0, 320, 639] {
                    let a = pixel_addr(0x10_0000, mode, tiled, x, y);
                    assert_eq!(pixel_word(chip, a, bytes), 0, "{what}: row {y} untouched");
                }
            }
        }
        two.config_mut().write(cfg::VIDEO_CTRL0, 0);
        assert_ne!(shown_picture(&mut two, mode, tiled), single, "{what}");

        for backend in [RasterBackend::GpuCompute, RasterBackend::GpuRender] {
            let what = format!("{} {what}", backend.name());
            let Some(mut gpu) = draw_card(true, backend, scene, mode, tiled) else {
                return;
            };
            let cpu = draw_card(true, RasterBackend::Cpu, scene, mode, tiled).unwrap();
            let blended = backend == RasterBackend::GpuRender && scene == Scene::Blended;
            let steps = if blended { 4 } else { 1 };
            let mut drawn = same_within(&cpu, &gpu, mode, tiled, steps, &what);
            drawn += same_within(
                cpu.slave().unwrap(),
                gpu.slave().unwrap(),
                mode,
                tiled,
                steps,
                &format!("{what} (second chip)"),
            );
            assert!(drawn > 20_000, "{what}: only {drawn} pixels drawn");
            // And the combined picture, within the same steps.
            let picture = shown_picture(&mut gpu, mode, tiled);
            let tol = if mode == 2 { 3 * steps } else { 8 * steps } as u32;
            let far = picture
                .iter()
                .zip(&combined)
                .filter(|&(&a, &b)| {
                    (0..3).any(|k| (a >> (8 * k) & 0xFF).abs_diff(b >> (8 * k) & 0xFF) > tol)
                })
                .count();
            assert!(
                far * 200 < picture.len(),
                "{what}: {far} pixels of the picture differ"
            );
        }
    }
}

/// A host-to-screen blit (command 3) as MacVoodoo draws its desktop
/// pattern's tile: a 32-bit source, the pixels written one a word
/// through the launch area, left to right and down the rectangle.
#[test]
fn a_host_blit_places_its_pixels() {
    let mut c = Vsa100::new(Model::Voodoo4);
    let w2 = |c: &mut Vsa100, off: u32, v: u32| c.write(0, 0x10_0000 + off, v, !0, &mut []);
    w2(&mut c, r2d::DST_BASE_ADDR, 0x4_1000);
    w2(&mut c, r2d::DST_FORMAT, 5 << 16 | 0x200);
    // A line of data is two pixels (the source's stride).
    w2(&mut c, r2d::SRC_FORMAT, 5 << 16 | 8);
    w2(&mut c, r2d::DST_SIZE, 2 << 16 | 2);
    w2(&mut c, r2d::COMMAND, 0xCC00_0003);
    w2(&mut c, r2d::DST_XY, 1 << 16 | 3);
    for p in [0x11_1111u32, 0x22_2222, 0x33_3333, 0x44_4444] {
        w2(&mut c, 0x80, p);
    }
    let at = |x: u32, y: u32| c.mem_word(0x4_1000 + y * 0x200 + 4 * x);
    assert_eq!(
        [at(3, 1), at(4, 1), at(3, 2), at(4, 2)],
        [0x11_1111, 0x22_2222, 0x33_3333, 0x44_4444]
    );
    assert_eq!(at(5, 1), 0, "past the rectangle");
}

/// MacVoodoo's text on the desktop, as the Finder's icon names draw:
/// a glyph loaded into a one-bit cache in card memory by an eight-bit
/// host blit (`srcFormat` byte swizzle, a line of the glyph a word
/// though only two bytes are used), then expanded onto the 32-bit
/// screen white, its 0s transparent (`command` bit 16), cut by clip
/// rectangle 1 (bit 23).
#[test]
fn a_glyph_loaded_by_host_blit_draws_transparent_text() {
    let mut c = Vsa100::new(Model::Voodoo4);
    let w2 = |c: &mut Vsa100, off: u32, v: u32| c.write(0, 0x10_0000 + off, v, !0, &mut []);
    // The cache: 8 bytes a line at 0x8000. Two lines of a glyph at
    // byte 1, line 2: 1000_0001 0100_0000 and 0110_0000 0000_0000
    // (a big-endian word each, the first byte on top).
    w2(&mut c, r2d::DST_BASE_ADDR, 0x8000);
    w2(&mut c, r2d::DST_FORMAT, 1 << 16 | 8);
    w2(&mut c, r2d::SRC_FORMAT, 1 << 20 | 1 << 16 | 4);
    w2(&mut c, r2d::DST_SIZE, 2 << 16 | 2);
    w2(&mut c, r2d::DST_XY, 2 << 16 | 1);
    w2(&mut c, r2d::COMMAND, 0xEE00_0003);
    w2(&mut c, 0x80, 0x8140_DEAD);
    w2(&mut c, 0x80, 0x6000_BEEF);
    let cache = |c: &Vsa100, x: u32, y: u32| c.mem[(0x8000 + y * 8 + x) as usize];
    assert_eq!(
        [cache(&c, 1, 2), cache(&c, 2, 2), cache(&c, 3, 2)],
        [0x81, 0x40, 0],
        "the line's padding is skipped"
    );
    assert_eq!([cache(&c, 1, 3), cache(&c, 2, 3)], [0x60, 0]);
    // The screen: 32-bit, blue, 64 bytes a line.
    let px = |c: &Vsa100, x: u32, y: u32| c.mem_word(y * 64 + 4 * x);
    w2(&mut c, r2d::DST_BASE_ADDR, 0);
    w2(&mut c, r2d::DST_FORMAT, 5 << 16 | 64);
    w2(&mut c, r2d::COLOR_FORE, 0xFF);
    w2(&mut c, r2d::DST_SIZE, 4 << 16 | 16);
    w2(&mut c, r2d::DST_XY, 0);
    w2(&mut c, r2d::COMMAND, 0xCC00_0105);
    // Expand ten pixels from bit 8 of the cache's line 2 at (2, 1),
    // white with colorBack black, clipped to x < 10.
    w2(&mut c, r2d::SRC_BASE_ADDR, 0x8000);
    w2(&mut c, r2d::SRC_FORMAT, 8);
    w2(&mut c, r2d::SRC_XY, 2 << 16 | 8);
    w2(&mut c, r2d::COLOR_FORE, 0xFF_FFFF);
    w2(&mut c, r2d::COLOR_BACK, 0);
    w2(&mut c, r2d::CLIP0_MAX, 0xFFFF_FFFF);
    w2(&mut c, r2d::CLIP1_MIN, 0);
    w2(&mut c, r2d::CLIP1_MAX, 3 << 16 | 10);
    w2(&mut c, r2d::DST_SIZE, 2 << 16 | 10);
    w2(&mut c, r2d::DST_XY, 1 << 16 | 2);
    w2(&mut c, r2d::COMMAND, 0xCC81_0101);
    let line = |c: &Vsa100, y: u32| -> String {
        (0..12)
            .map(|x| match px(c, x, y) {
                0xFF_FFFF => '#',
                0xFF => '.',
                _ => '?',
            })
            .collect()
    };
    assert_eq!(line(&c, 1), "..#......#..", "1000_0001 from x 2, cut at 10");
    assert_eq!(line(&c, 2), "...##.......");
    assert_eq!(line(&c, 3), "............", "below the rectangle");
    // Without bit 16 the 0s are colorBack, the black boxes the
    // Finder's names had when the bit was not modelled.
    w2(&mut c, r2d::COMMAND, 0xCC80_0101);
    assert_eq!(line(&c, 2), "..?##?????..");
}

/// The frame buffer's window from 64 MB up is the memory byte-swapped:
/// a big-endian store of `00RRGGBB` there leaves a little-endian pixel
/// that the 32-bit desktop shows as that colour (MacVoodoo's QuickDraw
/// draws the desktop this way); the plain view reads it back reversed.
#[test]
fn the_upper_frame_buffer_view_is_byte_swapped() {
    let mut c = Vsa100::new(Model::Voodoo4);
    wio(&mut c, io::VID_SCREEN_SIZE, 1 << 12 | 4);
    wio(&mut c, io::VID_DESKTOP_START_ADDR, 0x2000);
    wio(&mut c, io::VID_DESKTOP_OVERLAY_STRIDE, 16);
    wio(&mut c, io::VID_PROC_CFG, 1 | 3 << 18);
    // `stw 0x00123456`: the bytes 00 12 34 56 in address order, which
    // the bus hands on as the little-endian word 0x56341200.
    c.write(1, LFB_SWAPPED + 0x2000, 0x5634_1200, !0, &mut []);
    let mut out = Vec::new();
    assert_eq!(c.frame(&mut out), Some((4, 1)));
    assert_eq!(out[0], 0x12_3456);
    assert_eq!(c.read(1, 0x2000), 0x0012_3456);
    assert_eq!(c.read(1, LFB_SWAPPED + 0x2000), 0x5634_1200);
}

/// MacVoodoo's monitor detection (its driver at `708c` and `70cc`):
/// wait for VGA input status 1's blank bit to rise and fall, fill the
/// colour table with a level of red (then green) and read input status
/// 0's sense bit; the first level where it reads 0 is the threshold.
/// Both at 0x60 or above: a colour monitor (the driver's result 2).
#[test]
fn the_dac_sense_finds_a_monitor_the_way_macvoodoo_looks() {
    let mut c = Vsa100::new(Model::Voodoo4);
    wio(&mut c, io::VID_SCREEN_SIZE, 480 << 12 | 640);
    wio(&mut c, io::VID_PROC_CFG, 1);
    let byte = |c: &mut Vsa100, port: u32| (c.read(2, port & !3) >> (8 * (port & 3))) as u8;
    // The blank bit goes on and off as the beam moves.
    let mut seen = (false, false);
    for _ in 0..2000 {
        c.advance(37, &mut []);
        let b = byte(&mut c, 0xDA) & 1 != 0;
        seen = (seen.0 || b, seen.1 || !b);
    }
    assert_eq!(seen, (true, true), "the blank bit toggles");
    let threshold = |c: &mut Vsa100, shift: u32| {
        (0..256u32)
            .find(|&level| {
                for i in 0..512 {
                    wio(c, io::DAC_ADDR, i);
                    wio(c, io::DAC_DATA, level << shift);
                }
                byte(c, 0xC2) & 0x10 == 0
            })
            .unwrap_or(256)
    };
    let (red, green) = (threshold(&mut c, 16), threshold(&mut c, 8));
    assert_eq!((red, green), (SENSE_LEVEL, SENSE_LEVEL));
    let result = if green < 0x60 {
        0
    } else if red < 0x60 {
        1
    } else {
        2
    };
    assert_eq!(result, 2, "a colour monitor");
}

/// MacVoodoo's driver writes 1 to register 38 and fails the open unless
/// bit 22 reads back set.
#[test]
fn register_38_reads_back_bit_22_for_the_mac_os_driver() {
    let mut c = Vsa100::new(Model::Voodoo5);
    wio(&mut c, io::REG_38, 1);
    let v = c.read(0, io::REG_38);
    assert_ne!(v & io::REG_38_READY, 0);
    assert_eq!(v & 1, 1, "what was written stays");
}

/// The VGA DAC (3C8 index, 3C9 red, green, blue) loads the colour
/// table: 6-bit components scaled up, 8-bit with vgaInit0 bit 2.
#[test]
fn the_vga_dac_loads_the_colour_table() {
    let mut c = Vsa100::new(Model::Voodoo4);
    let port = |c: &mut Vsa100, p: u32, v: u8| {
        c.write(
            2,
            p & !3,
            u32::from(v) << (8 * (p & 3)),
            0xFF << (8 * (p & 3)),
            &mut [],
        );
    };
    port(&mut c, 0xC8, 5);
    for v in [63, 0, 32] {
        port(&mut c, 0xC9, v);
    }
    assert_eq!(c.clut[5], 0xFF_0082);
    c.write(2, io::VGA_INIT0, 4, !0, &mut []);
    port(&mut c, 0xC8, 6);
    for v in [0x12, 0x34, 0x56] {
        port(&mut c, 0xC9, v);
    }
    assert_eq!(c.clut[6], 0x12_3456);
}

#[test]
fn deep_desktops_and_the_host_swizzle() {
    let mut c = Vsa100::new(Model::Voodoo5);
    assert_eq!(c.mem.len(), CHIP_MEMORY);
    assert_eq!(Model::Voodoo5.memory(), 64 << 20);
    wio(&mut c, io::VID_SCREEN_SIZE, 1 << 12 | 2);
    wio(&mut c, io::VID_PROC_CFG, 1 | 3 << 18);
    // A big-endian host's xRGB word: bytes swizzled into place.
    wio(&mut c, io::MISC_INIT0, 1 << 31);
    c.write(1, 0, 0x0011_2233u32.swap_bytes(), !0, &mut []);
    let mut out = Vec::new();
    c.frame(&mut out);
    assert_eq!(out[0], 0x11_2233);
    // RGB565.
    wio(&mut c, io::MISC_INIT0, 0);
    wio(&mut c, io::VID_PROC_CFG, 1 | 1 << 18);
    c.write(1, 0, 0xF800, !0, &mut []);
    c.frame(&mut out);
    assert_eq!(out[0], 0xFF_0000);
}

#[test]
fn the_2d_engine_fills_and_copies_rectangles() {
    let mut c = Vsa100::new(Model::Voodoo4);
    let w2 = |c: &mut Vsa100, off: u32, v: u32| c.write(0, 0x10_0000 + off, v, !0, &mut []);
    // 32-bit pixels, 256 bytes a line.
    w2(&mut c, r2d::DST_BASE_ADDR, 0);
    w2(&mut c, r2d::DST_FORMAT, 5 << 16 | 256);
    w2(&mut c, r2d::COLOR_FORE, 0x00FF_0000);
    w2(&mut c, r2d::DST_SIZE, 4 << 16 | 4);
    w2(&mut c, r2d::DST_XY, 2 << 16 | 2);
    w2(&mut c, r2d::COMMAND, 0xF0 << 24 | 0x100 | 5);
    let px = |c: &Vsa100, x: usize, y: usize| {
        let a = y * 256 + x * 4;
        u32::from_le_bytes([c.mem[a], c.mem[a + 1], c.mem[a + 2], c.mem[a + 3]])
    };
    assert_eq!(px(&c, 2, 2), 0xFF_0000);
    assert_eq!(px(&c, 5, 5), 0xFF_0000);
    assert_eq!(px(&c, 6, 6), 0);
    // Copy it 10 pixels right (SRCCOPY), launched by dstXY.
    w2(&mut c, r2d::SRC_BASE_ADDR, 0);
    w2(&mut c, r2d::SRC_FORMAT, 5 << 16 | 256);
    w2(&mut c, r2d::SRC_XY, 2 << 16 | 2);
    w2(&mut c, r2d::COMMAND, 0xCC << 24 | 1);
    w2(&mut c, r2d::DST_XY, 2 << 16 | 12);
    assert_eq!(px(&c, 12, 2), 0xFF_0000);
    assert_eq!(px(&c, 15, 5), 0xFF_0000);
    assert_eq!(c.blits, 2);
    // ROP3: DSTINVERT.
    assert_eq!(rop3(0x55, 0, 0, 0x0F0F), !0x0F0F);
}

/// The vertical sync interrupts on the edge intrCtrl enables, pulling
/// the pin (bit 31) low; software acknowledges by writing the status
/// clear and the pin high. MacVoodoo's driver uses the falling edge
/// (`80000008`) and waits for it.
#[test]
fn the_vertical_sync_interrupts_on_the_enabled_edge() {
    const INTR_CTRL: u32 = 0x20_0004;
    let mut c = Vsa100::new(Model::Voodoo4);
    c.write(
        0,
        INTR_CTRL,
        intr::PIN_INACTIVE | intr::VSYNC_RISE,
        !0,
        &mut [],
    );
    c.advance(FRAME_CYCLES - 1, &mut []);
    assert!(c.irq(), "the rising edge");
    assert_ne!(c.read(0, io::STATUS) & 0x40, 0, "in the retrace");
    c.write(
        0,
        INTR_CTRL,
        intr::PIN_INACTIVE | intr::VSYNC_RISE,
        !0,
        &mut [],
    );
    assert!(!c.irq(), "acknowledged");
    // The falling edge only: an interrupt when the retrace ends, none
    // when the next one starts.
    c.write(
        0,
        INTR_CTRL,
        intr::PIN_INACTIVE | intr::VSYNC_FALL,
        !0,
        &mut [],
    );
    c.advance(2, &mut []);
    assert!(c.irq(), "the retrace ended");
    let r = c.r3d[1];
    assert_ne!(r & intr::VSYNC_FALL_SEEN, 0);
    assert_eq!(r & intr::PIN_INACTIVE, 0, "the pin pulled low");
    c.write(
        0,
        INTR_CTRL,
        intr::PIN_INACTIVE | intr::VSYNC_FALL,
        !0,
        &mut [],
    );
    c.advance(FRAME_CYCLES - 4, &mut []);
    assert_ne!(c.read(0, io::STATUS) & 0x40, 0, "in the retrace again");
    assert!(!c.irq(), "no interrupt at its start");
}
