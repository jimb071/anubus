use super::*;
use crate::radeon_cp::Ram;

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// A Radeon set up as a 2D window server leaves it: a 32-bit target
/// at the start of video RAM, 64 pixels a row, no scissor, every face
/// drawn.
fn radeon() -> Rage128 {
    let mut r = Rage128::radeon7500();
    r.write(cp::MC_FB_LOCATION, 0x03FF_0000, !0);
    r.write(RB3D_CNTL, 6 << 10, !0);
    r.write(RB3D_COLOROFFSET, 0, !0);
    r.write(RB3D_COLORPITCH, 64, !0);
    r.write(RE_TOP_LEFT, 0, !0);
    r.write(RE_WIDTH_HEIGHT, 63 | 63 << 16, !0);
    r.write(SE_CNTL, 3 << 1 | 3 << 3 | 2 << 8, !0);
    r
}

fn px(r: &Rage128, x: usize, y: usize) -> u32 {
    let i = (y * 64 + x) * 4;
    u32::from_le_bytes([r.vram[i], r.vram[i + 1], r.vram[i + 2], r.vram[i + 3]])
}

/// The lists a draw works in (`CpState::draw_buffers`) as
/// (address, capacity), to see whether a draw reallocated them.
fn lists(r: &Rage128) -> [(usize, usize); 4] {
    let b = &r.cp.draw_buffers;
    [
        (b.lit.as_ptr() as usize, b.lit.capacity()),
        (b.verts.as_ptr() as usize, b.verts.capacity()),
        (b.tris.as_ptr() as usize, b.tris.capacity()),
        (b.stages.as_ptr() as usize, b.stages.capacity()),
    ]
}

/// Immediate triangles, a line strip with culling on (lines are drawn
/// unculled), a draw from a vertex array and an indexed one, repeated:
/// after the first round the draws reuse the same lists (no
/// reallocation), and every round draws the same pixels.
#[test]
fn repeated_draws_reuse_their_lists() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x1000];
    let red = 0xFFFF_0000;
    let tris = [
        VF_PKCOLOR,
        4 | 2 << 4 | 6 << 16,
        f(2.0),
        f(2.0),
        red,
        f(20.0),
        f(2.0),
        red,
        f(2.0),
        f(20.0),
        red,
        f(30.0),
        f(30.0),
        red,
        f(40.0),
        f(30.0),
        red,
        f(30.0),
        f(40.0),
        red,
    ];
    let strip = [
        VF_PKCOLOR,
        3 | 2 << 4 | 3 << 16,
        f(1.0),
        f(50.0),
        red,
        f(30.0),
        f(52.0),
        red,
        f(60.0),
        f(50.0),
        red,
    ];
    // A vertex array of four vertices (x, y, colour) at 0x100, drawn
    // whole as a fan and by index as a triangle list.
    let corners = [(44.0, 2.0), (60.0, 2.0), (60.0, 18.0), (44.0, 18.0)];
    for (k, (x, y)) in corners.iter().enumerate() {
        let at = 0x100 + 12 * k;
        ram[at..at + 4].copy_from_slice(&f(*x).to_le_bytes());
        ram[at + 4..at + 8].copy_from_slice(&f(*y).to_le_bytes());
        ram[at + 8..at + 12].copy_from_slice(&red.to_le_bytes());
    }
    let vbpntr = [1, 3 | 3 << 8, 0x100];
    let fan = [VF_PKCOLOR, 5 | 2 << 4 | 4 << 16];
    let indexed = [
        VF_PKCOLOR,
        4 | 1 << 4 | 6 << 16,
        1 << 16, // indices 0, 1
        2 | 2 << 16,
        3,
    ];
    let round = |r: &mut Rage128, ram: &mut [u8]| {
        r.write(SE_CNTL, 3 << 1 | 3 << 3 | 2 << 8 | 1, !0);
        assert!(r.radeon_packet3_3d(DRAW_IMMD, &tris, &mut Ram(ram)));
        assert!(r.radeon_packet3_3d(DRAW_IMMD, &strip, &mut Ram(ram)));
        r.write(SE_CNTL, 3 << 1 | 3 << 3 | 2 << 8, !0);
        assert!(r.radeon_packet3_3d(LOAD_VBPNTR, &vbpntr, &mut Ram(ram)));
        assert!(r.radeon_packet3_3d(DRAW_VBUF, &fan, &mut Ram(ram)));
        assert!(r.radeon_packet3_3d(DRAW_INDX, &indexed, &mut Ram(ram)));
    };
    round(&mut r, &mut ram);
    let (first, pixels, prims) = (r.vram.clone(), r.cp.pixels_3d, r.cp.prims_3d);
    assert!(pixels > 0 && r.cp.draws_skipped == 0);
    let kept = lists(&r);
    assert!(kept[..3].iter().all(|&(_, cap)| cap > 0));
    for n in 2..=20 {
        r.vram.fill(0);
        round(&mut r, &mut ram);
        assert_eq!(lists(&r), kept, "round {n} reallocated a list");
        assert!(r.vram == first, "round {n} drew other pixels");
        assert_eq!(r.cp.prims_3d, prims * n);
        assert_eq!(r.cp.pixels_3d, pixels * n);
    }
}

/// `3D_DRAW_IMMD` of a rectangle list with packed colours (window
/// coordinates): the fourth corner is made, the scissor clips.
#[test]
fn an_immediate_rectangle_fills_and_clips() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x1000];
    let fmt = VF_PKCOLOR;
    let c = 8 | 2 << 4 | 3 << 16;
    let red = 0xFFFF_0000;
    let data = [
        fmt,
        c,
        f(4.0),
        f(4.0),
        red,
        f(4.0),
        f(12.0),
        red,
        f(20.0),
        f(12.0),
        red,
    ];
    assert!(r.radeon_packet3_3d(DRAW_IMMD, &data, &mut Ram(&mut ram)));
    assert_eq!(px(&r, 4, 4), 0xFFFF_0000);
    assert_eq!(px(&r, 19, 11), 0xFFFF_0000);
    assert_eq!(px(&r, 20, 11), 0);
    assert_eq!(px(&r, 4, 12), 0);
    assert_eq!(r.cp.pixels_3d, 16 * 8);
    r.write(RE_WIDTH_HEIGHT, 7 | 7 << 16, !0);
    r.vram.fill(0);
    r.radeon_packet3_3d(DRAW_IMMD, &data, &mut Ram(&mut ram));
    assert_eq!(px(&r, 7, 7), 0xFFFF_0000);
    assert_eq!(px(&r, 8, 7), 0, "scissored");
}

/// A float colour comes blue first unless the control word's bit 6
/// (RGBA order) is set, as packed colours do: ATI's RAVE engine sends
/// a red face's colour as (0.1, 0.2, 0.9) with the bit clear.
#[test]
fn float_colours_follow_the_colour_order_bit() {
    let d = [0, 0, f(0.1), f(0.2), f(0.9), f(1.0)];
    let fmt = VF_FPCOLOR | VF_FPALPHA;
    assert_eq!(
        decode_vertex(&d, fmt, false, false).color,
        [0.9, 0.2, 0.1, 1.0]
    );
    assert_eq!(
        decode_vertex(&d, fmt, true, false).color,
        [0.1, 0.2, 0.9, 1.0]
    );
}

/// Mac OS X 10.2's immediate draws (opcode `0x25`): a triangle list
/// of two triangles making a rectangle, each vertex x, y, z, w and a
/// colour of four floats (format `0x8000_0007`).
#[test]
fn mac_os_x_draws_a_rectangle_of_two_triangles() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x1000];
    // Orange, blue first (the control word's bit 6, RGBA order, is clear).
    let corner = |x: f32, y: f32| [f(x), f(y), 0, f(1.0), 0, f(0.5), f(1.0), f(1.0)];
    let mut data = vec![
        VF_Z | VF_W0 | VF_FPCOLOR | VF_FPALPHA,
        4 | 3 << 4 | 1 << 8 | 6 << 16,
    ];
    for (x, y) in [
        (2.0, 2.0),
        (10.0, 2.0),
        (2.0, 6.0),
        (10.0, 2.0),
        (10.0, 6.0),
        (2.0, 6.0),
    ] {
        data.extend(corner(x, y));
    }
    assert_eq!(vertex_dwords(data[0]), 8);
    assert!(r.radeon_packet3_3d(DRAW_IMMD_MAC, &data, &mut Ram(&mut ram)));
    assert_eq!(px(&r, 2, 2) & 0xFF_FFFF, 0xFF_8000);
    assert_eq!(px(&r, 9, 5) & 0xFF_FFFF, 0xFF_8000);
    assert_eq!(px(&r, 10, 5), 0);
    assert_eq!(px(&r, 9, 6), 0);
    assert_eq!(r.cp.pixels_3d, 8 * 4, "each pixel once");
}

/// The same rectangle through the TCL unit, as Mac OS X sends its
/// draws: an orthographic matrix uploaded through the vector registers
/// (matrix 4 at vector 16, rows of four floats, as Mac OS X puts its
/// own), `VF_CNTL` bit 9, and the viewport
/// taking clip coordinates to pixels (y up in clip space).
#[test]
fn the_tcl_unit_takes_vertices_through_the_selected_matrix() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x1000];
    let rows: [[f32; 4]; 4] = [
        [2.0 / 64.0, 0.0, 0.0, -1.0],
        [0.0, -2.0 / 64.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    r.write(SE_TCL_VECTOR_INDX, 16 | 1 << 16, !0);
    for v in rows.as_flattened() {
        r.write(SE_TCL_VECTOR_DATA, f(*v), !0);
    }
    r.write(SE_TCL_MATRIX_SELECT_1, 0x3210_DA74, !0);
    assert_eq!(r.tcl_matrix(4), rows);
    r.write(SE_CNTL, 3 << 1 | 3 << 3 | 2 << 8 | 3 << 24, !0);
    for (k, v) in [32.0, 32.0, -32.0, 32.0, 1.0, 0.0].iter().enumerate() {
        r.write(SE_VPORT_XSCALE + 4 * k as u32, f(*v), !0);
    }
    // Orange, blue first (the control word's bit 6, RGBA order, is clear).
    let corner = |x: f32, y: f32| [f(x), f(y), 0, f(1.0), 0, f(0.5), f(1.0), f(1.0)];
    let mut data = vec![
        VF_Z | VF_W0 | VF_FPCOLOR | VF_FPALPHA,
        4 | 3 << 4 | 1 << 8 | VF_TCL | 6 << 16,
    ];
    for (x, y) in [
        (2.0, 2.0),
        (10.0, 2.0),
        (2.0, 6.0),
        (10.0, 2.0),
        (10.0, 6.0),
        (2.0, 6.0),
    ] {
        data.extend(corner(x, y));
    }
    r.write(SE_COORD_FMT, 1 << 16, !0);
    r.radeon_packet3_3d(DRAW_IMMD_MAC, &data, &mut Ram(&mut ram));
    assert_eq!(px(&r, 2, 2) & 0xFF_FFFF, 0xFF_8000);
    assert_eq!(px(&r, 9, 5) & 0xFF_FFFF, 0xFF_8000);
    assert_eq!(px(&r, 10, 5), 0);
    assert_eq!(px(&r, 9, 6), 0);
    // The vector memory is in a save state.
    let saved = postcard::to_stdvec(&r).unwrap();
    let back: Rage128 = postcard::from_bytes(&saved).unwrap();
    assert_eq!(back.tcl_matrix(4), rows);
}

/// A textured quad from a vertex array in system memory (swapped as a
/// big-endian host writes it), its texture an RGB565 image of 3x2
/// texels (not a power of two) composited with premultiplied alpha
/// over what is there.
#[test]
fn a_textured_quad_from_a_vertex_array() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x10000];
    // The texture at 0x8000: texel (x, y) = x * 0x0800 (red ramp).
    for y in 0..2u32 {
        for x in 0..3u32 {
            let i = 0x8000 + (y * 32 + x * 2) as usize;
            r.vram[i..i + 2].copy_from_slice(&((x * 0x5000) as u16).to_le_bytes());
        }
    }
    r.write(PP_CNTL, 1 << 4 | 1 << 12, !0);
    r.write(PP_TXFORMAT_0, 4 | 1 << 7, !0);
    r.write(PP_TEX_SIZE_0, 2 | 1 << 16, !0);
    r.write(PP_TEX_PITCH_0, 0, !0);
    r.write(PP_TXOFFSET_0, 0x8000, !0);
    // Colour = C = T0, alpha = C = T0 (one).
    r.write(PP_TXCBLEND_0, 10 << 10, !0);
    r.write(PP_TXABLEND_0, 5 << 8, !0);
    r.write(RB3D_CNTL, 6 << 10 | 1, !0);
    r.write(RB3D_BLENDCNTL, 33 << 16 | 39 << 24, !0);
    r.write(SE_CNTL_STATUS, 2, !0);
    let fmt = VF_ST0;
    let verts: [[f32; 4]; 4] = [
        [0.0, 0.0, 0.0, 0.0],
        [6.0, 0.0, 1.0, 0.0],
        [6.0, 4.0, 1.0, 1.0],
        [0.0, 4.0, 0.0, 1.0],
    ];
    for (k, v) in verts.iter().enumerate() {
        for (j, x) in v.iter().enumerate() {
            let i = 0x100 + 16 * k + 4 * j;
            ram[i..i + 4].copy_from_slice(&x.to_bits().to_be_bytes());
        }
    }
    // The array at bus address 0x100 (outside video RAM), 4 dwords a
    // vertex.
    r.write(cp::MC_FB_LOCATION, 0x9BFF_9800, !0);
    r.write(RB3D_COLOROFFSET, 0x9800_0000, !0);
    r.write(PP_TXOFFSET_0, 0x9800_8000, !0);
    assert!(r.radeon_packet3_3d(LOAD_VBPNTR, &[1, 4 | 4 << 8, 0x100], &mut Ram(&mut ram)));
    assert!(r.radeon_packet3_3d(DRAW_VBUF, &[fmt, 13 | 2 << 4 | 4 << 16], &mut Ram(&mut ram)));
    assert_eq!(px(&r, 0, 0), 0xFF00_0000, "texel 0: black");
    assert_eq!(px(&r, 2, 1) >> 16 & 0xFF, 0x52, "texel 1");
    assert_eq!(px(&r, 5, 3) >> 16 & 0xFF, 0xA5, "texel 2");
    assert_eq!(px(&r, 6, 0), 0);
    // The same through indices: a strip of two triangles, reversed.
    r.vram[..64 * 4 * 8].fill(0);
    let idx = [3 | 2 << 16, 1 << 16];
    let mut d = vec![fmt, 6 | 1 << 4 | 4 << 16];
    d.extend(idx);
    r.radeon_packet3_3d(DRAW_INDX, &d, &mut Ram(&mut ram));
    assert_eq!(px(&r, 5, 3) >> 16 & 0xFF, 0xA5);
    assert_eq!(px(&r, 0, 0), 0xFF00_0000);
}

/// A texture in AGP space (Warcraft III's films under Mac OS X: the
/// frames stay in the application's memory) is read through the bus
/// master for the draw, and video RAM is as long afterwards as before.
#[test]
fn a_texture_in_agp_memory_is_fetched_for_the_draw() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x10000];
    // The texture at bus 0x8000: texel (x, y) = x * 0x5000 (red ramp).
    for y in 0..2u32 {
        for x in 0..3u32 {
            let i = 0x8000 + (y * 32 + x * 2) as usize;
            ram[i..i + 2].copy_from_slice(&((x * 0x5000) as u16).to_le_bytes());
        }
    }
    r.write(cp::MC_AGP_LOCATION, 0x05FF_0400, !0);
    r.write(cp::AGP_BASE, 0, !0);
    r.write(PP_CNTL, 1 << 4 | 1 << 12, !0);
    r.write(PP_TXFORMAT_0, 4 | 1 << 7, !0);
    r.write(PP_TEX_SIZE_0, 2 | 1 << 16, !0);
    r.write(PP_TEX_PITCH_0, 0, !0);
    r.write(PP_TXOFFSET_0, 0x0400_8000, !0);
    r.write(PP_TXCBLEND_0, 10 << 10, !0);
    r.write(PP_TXABLEND_0, 5 << 8, !0);
    r.write(RB3D_CNTL, 6 << 10 | 1, !0);
    r.write(RB3D_BLENDCNTL, 33 << 16 | 39 << 24, !0);
    r.write(SE_CNTL_STATUS, 2, !0);
    let verts: [[f32; 4]; 4] = [
        [0.0, 0.0, 0.0, 0.0],
        [6.0, 0.0, 1.0, 0.0],
        [6.0, 4.0, 1.0, 1.0],
        [0.0, 4.0, 0.0, 1.0],
    ];
    for (k, v) in verts.iter().enumerate() {
        for (j, x) in v.iter().enumerate() {
            let i = 0x100 + 16 * k + 4 * j;
            ram[i..i + 4].copy_from_slice(&x.to_bits().to_be_bytes());
        }
    }
    let len = r.vram.len();
    assert!(r.radeon_packet3_3d(
        LOAD_VBPNTR,
        &[1, 4 | 4 << 8, 0x0400_0100],
        &mut Ram(&mut ram)
    ));
    assert!(r.radeon_packet3_3d(
        DRAW_VBUF,
        &[VF_ST0, 13 | 2 << 4 | 4 << 16],
        &mut Ram(&mut ram)
    ));
    assert_eq!(px(&r, 0, 0), 0xFF00_0000, "texel 0: black");
    assert_eq!(px(&r, 2, 1) >> 16 & 0xFF, 0x52, "texel 1");
    assert_eq!(px(&r, 5, 3) >> 16 & 0xFF, 0xA5, "texel 2");
    assert_eq!(r.vram.len(), len);
    assert_eq!(r.cp.agp_textures, [None; 2]);
    assert_eq!(r.cp.agp_texture_draws, 1);
    assert!(r.cp.textures_missing.is_empty());
}

/// `3D_CLEAR_ZMASK` clears the depth buffer to `RB3D_DEPTHCLEARVALUE`
/// (ATI's RAVE engine clears this way before drawing with the depth
/// test LESS, so a buffer left as it was hid every triangle), a unit of
/// the count 16 pixels of a band of 8 rows; with no depth buffer set
/// it does nothing.
#[test]
fn clear_zmask_clears_the_depth_buffer_to_its_clear_value() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x100];
    assert!(r.radeon_packet3_3d(CLEAR_ZMASK, &[0, 4, 0], &mut Ram(&mut ram)));
    assert!(r.vram.iter().all(|b| *b == 0), "no depth buffer: nothing");
    r.write(RB3D_DEPTHOFFSET, 0x10_0000, !0);
    r.write(RB3D_DEPTHPITCH, 32, !0);
    r.write(RB3D_ZSTENCILCNTL, 0xD000_0012, !0);
    r.write(RB3D_DEPTHCLEARVALUE, 0x00FF_FFFF, !0);
    // Two bands of two units: a 32x16 buffer.
    assert!(r.radeon_packet3_3d(CLEAR_ZMASK, &[0, 3, 0x3FC0_3FC0], &mut Ram(&mut ram)));
    let z = |r: &Rage128, x: usize, y: usize| {
        let i = 0x10_0000 + (y * 32 + x) * 4;
        u32::from_le_bytes([r.vram[i], r.vram[i + 1], r.vram[i + 2], r.vram[i + 3]])
    };
    assert_eq!(z(&r, 0, 0), 0x00FF_FFFF);
    assert_eq!(z(&r, 31, 7), 0x00FF_FFFF);
    assert_eq!(z(&r, 15, 15), 0x00FF_FFFF, "the third unit");
    assert_eq!(z(&r, 16, 8), 0, "past the count");
}

/// Texture format 5 is ARGB4444 (Quake III Arena's 16-bit textures
/// under Mac OS 9, `PP_TXFORMAT` `0x8000_8845`: 256x256, alpha in the
/// map); format 7 is not read.
#[test]
fn texture_formats_5_and_7_are_argb4444_and_rgba8888() {
    let mut r = radeon();
    r.write(PP_TXOFFSET_0, 0x10_0000, !0);
    r.write(PP_TXFORMAT_0, 0x8000_8845, !0);
    let t = r.texture_unit(0).expect("format 5 is read");
    assert_eq!(t.surface.format, Format::Argb4444);
    assert_eq!(
        (t.surface.width, t.surface.height, t.surface.pitch),
        (256, 256, 512)
    );
    // Format 7, RGBA8888: a 512x256 film frame of Return to Castle
    // Wolfenstein's, its offset's tiling bits (2-3) left out.
    r.write(PP_TXOFFSET_0, 0x10_000C, !0);
    r.write(PP_TXFORMAT_0, 0x8000_8947, !0);
    let t = r.texture_unit(0).expect("format 7 is read");
    assert_eq!(t.surface.format, Format::Rgba8888);
    assert_eq!(
        (
            t.surface.offset,
            t.surface.width,
            t.surface.height,
            t.surface.pitch
        ),
        (0x10_0000, 512, 256, 2048)
    );
    // DXT1 (12), DXT3 (14) and DXT5 (15): blocks, a row of 64 of them.
    for (code, format, pitch) in [
        (12, Format::Dxt1, 512),
        (14, Format::Dxt3, 1024),
        (15, Format::Dxt5, 1024),
    ] {
        r.write(PP_TXFORMAT_0, 0x8000_8840 | code, !0);
        let t = r.texture_unit(0).expect("S3TC is read");
        assert_eq!((t.surface.format, t.surface.pitch), (format, pitch));
    }
    // Format 13 is none of them.
    r.write(PP_TXFORMAT_0, 0x8000_884D, !0);
    assert!(r.texture_unit(0).is_none());
}

/// `WAIT_FOR_IDLE` is taken (not refused) and changes nothing.
#[test]
fn wait_for_idle_is_taken_and_does_nothing() {
    let mut r = radeon();
    let before = r.vram.clone();
    let mut ram = vec![0u8; 0x100];
    assert!(r.radeon_packet3_3d(WAIT_FOR_IDLE, &[0x1111_1111], &mut Ram(&mut ram)));
    assert!(r.vram == before);
    assert!(r.cce_unknown.is_empty());
}

/// The depth test through `RB3D_ZSTENCILCNTL`, the viewport through
/// `SE_VPORT_*`, and a state round trip through a save keeps all of it.
#[test]
fn depth_viewport_and_saved_state() {
    let mut r = radeon();
    let mut ram = vec![0u8; 0x100];
    r.write(RB3D_CNTL, 6 << 10 | 1 << 8, !0);
    r.write(RB3D_DEPTHOFFSET, 0x10_0000, !0);
    r.write(RB3D_DEPTHPITCH, 64, !0);
    r.write(RB3D_ZSTENCILCNTL, 1 << 4 | 1 << 30, !0);
    r.vram[0x10_0000..0x10_0000 + 64 * 64 * 2].fill(0xFF);
    r.write(SE_CNTL, 3 << 1 | 3 << 3 | 2 << 8 | 3 << 24, !0);
    for (k, v) in [32.0f32, 32.0, -32.0, 32.0, 1.0, 0.0].iter().enumerate() {
        r.write(SE_VPORT_XSCALE + 4 * k as u32, v.to_bits(), !0);
    }
    let quad = |z: f32, c: u32| {
        let mut d = vec![VF_Z | VF_PKCOLOR, 13 | 2 << 4 | 4 << 16];
        for (x, y) in [(-1.0f32, 1.0f32), (0.0, 1.0), (0.0, 0.0), (-1.0, 0.0)] {
            d.extend([x.to_bits(), y.to_bits(), z.to_bits(), c]);
        }
        d
    };
    r.radeon_packet3_3d(DRAW_IMMD, &quad(0.25, 0xFFFF_0000), &mut Ram(&mut ram));
    r.radeon_packet3_3d(DRAW_IMMD, &quad(0.5, 0xFF00_00FF), &mut Ram(&mut ram));
    assert_eq!(
        px(&r, 0, 0),
        0xFFFF_0000,
        "the top left quarter, the nearer"
    );
    assert_eq!(px(&r, 31, 31), 0xFFFF_0000);
    assert_eq!(px(&r, 32, 32), 0);
    let saved = postcard::to_stdvec(&r).unwrap();
    let mut back: Rage128 = postcard::from_bytes(&saved).unwrap();
    back.chip = r.chip;
    assert_eq!(back.radeon_3d_state(), r.radeon_3d_state());
}

/// The vertices Warcraft III sends under Mac OS X (format
/// `0x8004_4087`): the normal comes after w and before the colours,
/// and the texture coordinates end with their q.
#[test]
fn a_vertex_holds_its_normal_before_its_colours() {
    let fmt = 0x8004_4087;
    assert_eq!(
        fmt,
        VF_Z | VF_W0 | VF_N0 | VF_FPCOLOR | VF_FPALPHA | VF_ST0 | VF_Q0
    );
    let d = [
        1.0, 2.0, 3.0, 1.0, 0.0, 0.6, 0.8, 0.25, 0.5, 0.75, 1.0, 0.5, 0.25, 1.0,
    ]
    .map(f);
    let (v, n) = decode_lit_vertex(&d, fmt, true, true);
    assert_eq!(v.pos, [1.0, 2.0, 3.0, 1.0]);
    assert_eq!(n, [0.0, 0.6, 0.8]);
    assert_eq!(v.color, [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(v.uv[0], [0.5, 0.25]);
    // A blend weight comes before the normal.
    let mut d = d.to_vec();
    d.insert(4, f(9.0));
    let (v, n) = decode_lit_vertex(&d, fmt | 1 << 15, true, true);
    assert_eq!(n, [0.0, 0.6, 0.8]);
    assert_eq!(v.color, [0.25, 0.5, 0.75, 1.0]);
}

/// Load `rows` as matrix `n` of the vector memory.
fn load_matrix(r: &mut Rage128, n: u32, rows: [[f32; 4]; 4]) {
    r.write(SE_TCL_VECTOR_INDX, (n * 4) | 1 << 16, !0);
    for v in rows.as_flattened() {
        r.write(SE_TCL_VECTOR_DATA, f(*v), !0);
    }
}

fn load_vector(r: &mut Rage128, n: u32, v: [f32; 4]) {
    r.write(SE_TCL_VECTOR_INDX, n | 1 << 16, !0);
    for x in v {
        r.write(SE_TCL_VECTOR_DATA, f(x), !0);
    }
}

const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// A Radeon whose TCL unit maps x and y of 0 to 64 onto the target
/// (matrix 4), with identity matrices 0 and 1.
fn tcl_radeon() -> Rage128 {
    let mut r = radeon();
    load_matrix(&mut r, 0, IDENTITY);
    load_matrix(&mut r, 1, IDENTITY);
    load_matrix(
        &mut r,
        4,
        [
            [2.0 / 64.0, 0.0, 0.0, -1.0],
            [0.0, -2.0 / 64.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    );
    r.write(SE_TCL_MATRIX_SELECT_0, 1 << 16, !0);
    r.write(SE_TCL_MATRIX_SELECT_1, 4 | 5 << 16, !0);
    r.write(SE_CNTL, 3 << 1 | 3 << 3 | 2 << 8 | 3 << 24, !0);
    for (k, v) in [32.0, 32.0, -32.0, 32.0, 1.0, 0.0].iter().enumerate() {
        r.write(SE_VPORT_XSCALE + 4 * k as u32, f(*v), !0);
    }
    r.write(SE_COORD_FMT, 1 << 16, !0);
    r
}

/// Two triangles covering (x0, y0) to (x1, y1), each corner `rest`
/// after its x, y, z and w.
fn quad(x0: f32, y0: f32, x1: f32, y1: f32, rest: &[f32]) -> Vec<u32> {
    let mut d = Vec::new();
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y0), (x1, y1), (x0, y1)] {
        d.extend([x, y, 0.0, 1.0].map(f));
        d.extend(rest.iter().map(|v| f(*v)));
    }
    d
}

/// What the TCL unit draws stays inside the viewport: a quad over the
/// whole of clip space, and past it, fills a viewport of 16x8 pixels
/// at (8, 4) and nothing around it. Pre-transformed vertices do not
/// pass the viewport and are not held to it.
#[test]
fn the_tcl_unit_clips_to_the_viewport() {
    let mut r = tcl_radeon();
    let mut ram = vec![0u8; 0x1000];
    for (k, v) in [8.0, 16.0, -4.0, 8.0, 1.0, 0.0].iter().enumerate() {
        r.write(SE_VPORT_XSCALE + 4 * k as u32, f(*v), !0);
    }
    let mut data = vec![
        VF_Z | VF_W0 | VF_FPCOLOR | VF_FPALPHA,
        4 | 3 << 4 | 1 << 8 | VF_TCL | 6 << 16,
    ];
    // Matrix 4 takes 0 to 64 to clip space's -1 to 1.
    data.extend(quad(-64.0, -64.0, 128.0, 128.0, &[1.0, 1.0, 1.0, 1.0]));
    r.radeon_packet3_3d(DRAW_IMMD_MAC, &data, &mut Ram(&mut ram));
    for (x, y, inside) in [
        (8, 4, true),
        (23, 11, true),
        (7, 4, false),
        (8, 3, false),
        (24, 11, false),
        (23, 12, false),
        (40, 40, false),
    ] {
        assert_eq!(px(&r, x, y) != 0, inside, "({x}, {y})");
    }
    // The same registers, the vertices in pixels: the scissor alone.
    let mut data = vec![
        VF_Z | VF_W0 | VF_FPCOLOR | VF_FPALPHA,
        4 | 3 << 4 | 1 << 8 | 6 << 16,
    ];
    data.extend(quad(30.0, 30.0, 40.0, 40.0, &[1.0, 1.0, 1.0, 1.0]));
    r.write(SE_CNTL, 3 << 1 | 3 << 3 | 2 << 8, !0);
    r.write(SE_COORD_FMT, 0, !0);
    r.radeon_packet3_3d(DRAW_IMMD_MAC, &data, &mut Ram(&mut ram));
    assert_ne!(px(&r, 35, 35), 0);
}

/// A line strip through the TCL unit is drawn a pixel wide along its
/// path, culling or not, and nothing beside it: Warcraft III's
/// selection box.
#[test]
fn a_line_strip_is_drawn_a_pixel_wide() {
    let mut r = tcl_radeon();
    let mut ram = vec![0u8; 0x1000];
    // Back faces culled (SE_CNTL bits 2-1 clear): a line's quad faces
    // either way.
    r.write(SE_CNTL, 3 << 3 | 2 << 8 | 3 << 24, !0);
    let mut data = vec![
        VF_Z | VF_W0 | VF_FPCOLOR | VF_FPALPHA,
        3 | 3 << 4 | 1 << 8 | VF_TCL | 3 << 16,
    ];
    // Through the centres of pixels (10, 10), (40, 10) and (40, 30)
    // (matrix 4 maps 0 to 64 onto the pixels' edges).
    for (x, y) in [(10.5, 10.5), (40.5, 10.5), (40.5, 30.5)] {
        data.extend([x, y, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0].map(f));
    }
    r.radeon_packet3_3d(DRAW_IMMD_MAC, &data, &mut Ram(&mut ram));
    for (x, y) in [(10, 10), (25, 10), (40, 10), (40, 20), (40, 30)] {
        assert_ne!(px(&r, x, y) & 0xFF_FFFF, 0, "on the line at ({x}, {y})");
    }
    for (x, y) in [(25, 9), (25, 11), (39, 20), (41, 20), (25, 20), (40, 32)] {
        assert_eq!(px(&r, x, y) & 0xFF_FFFF, 0, "off the line at ({x}, {y})");
    }
}

/// Lighting as Mac OS X's OpenGL driver sets it for Warcraft III: the
/// colour sources 0, so a vertex's own colour is not used and its
/// colour is the scene's ambient light and each light's diffuse colour
/// by how far its normal faces the light.
#[test]
fn the_tcl_unit_lights_a_vertex_by_its_normal() {
    let mut r = tcl_radeon();
    let mut ram = vec![0u8; 0x1000];
    assert_eq!(r.tcl_lighting(), None);
    // Light 0 from +z, red and half green; the scene's ambient a
    // quarter blue. The second light is loaded and off.
    load_vector(&mut r, 72, [1.0, 0.5, 0.0, 1.0]);
    load_vector(&mut r, 88, [0.0, 0.0, 2.0, 0.0]);
    load_vector(&mut r, 73, [1.0, 1.0, 1.0, 1.0]);
    load_vector(&mut r, 89, [0.0, 0.0, 1.0, 0.0]);
    load_vector(&mut r, 122, [0.0, 0.0, 0.25, 1.0]);
    r.write(SE_TCL_PER_LIGHT_CTL_0, 1, !0);
    r.write(SE_TCL_MATERIAL_EMISSIVE + 0x2C, f(1.0), !0);
    r.write(SE_TCL_LIGHT_MODEL_CTL, 0x141, !0);
    let l = r.tcl_lighting().expect("lighting is on");
    assert_eq!(l.lights.iter().flatten().count(), 1);
    assert_eq!(l.sources, [0; 3]);
    assert_eq!(l.global_ambient, [0.0, 0.0, 0.25]);
    let fmt = VF_Z | VF_W0 | VF_N0 | VF_FPCOLOR | VF_FPALPHA;
    let ctl = 4 | 3 << 4 | 1 << 6 | 1 << 8 | VF_TCL | 6 << 16;
    // Facing the light, green as a vertex colour: not used.
    let mut d = vec![fmt, ctl];
    d.extend(quad(
        2.0,
        2.0,
        10.0,
        6.0,
        &[0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0],
    ));
    r.radeon_packet3_3d(DRAW_IMMD_MAC, &d, &mut Ram(&mut ram));
    // Facing away: the ambient light alone.
    let mut d = vec![fmt, ctl];
    d.extend(quad(
        20.0,
        2.0,
        28.0,
        6.0,
        &[0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 1.0],
    ));
    r.radeon_packet3_3d(DRAW_IMMD_MAC, &d, &mut Ram(&mut ram));
    let near = |p: u32, want: [u32; 3]| {
        let got = [p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF];
        got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 1)
    };
    assert!(
        near(px(&r, 5, 4), [0xFF, 0x80, 0x40]),
        "{:08X}",
        px(&r, 5, 4)
    );
    assert!(near(px(&r, 24, 4), [0, 0, 0x40]), "{:08X}", px(&r, 24, 4));
    // With lighting off the vertex's colour is drawn.
    r.write(SE_TCL_LIGHT_MODEL_CTL, 0x140, !0);
    let mut d = vec![fmt, ctl];
    d.extend(quad(
        40.0,
        2.0,
        48.0,
        6.0,
        &[0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0],
    ));
    r.radeon_packet3_3d(DRAW_IMMD_MAC, &d, &mut Ram(&mut ram));
    assert_eq!(px(&r, 44, 4) & 0xFF_FFFF, 0x00_FF00);
}

/// A unit's texture matrix moves its coordinates when the output takes
/// the computed ones (`SE_TCL_OUTPUT_VTX_SEL`) and
/// `SE_TCL_TEXTURE_PROC_CTL` turns the matrix on: Warcraft III picks
/// its pointer's picture out of a sheet of them this way.
#[test]
fn the_tcl_unit_moves_texture_coordinates_by_the_texture_matrix() {
    let mut r = tcl_radeon();
    let mut ram = vec![0u8; 0x1000];
    // An RGB565 texture of 4x1 texels at 0x8000: black, red, green,
    // blue.
    for (x, t) in [0u16, 0xF800, 0x07E0, 0x001F].iter().enumerate() {
        let i = 0x8000 + x * 2;
        r.vram[i..i + 2].copy_from_slice(&t.to_le_bytes());
    }
    r.write(PP_CNTL, 1 << 4 | 1 << 12, !0);
    r.write(PP_TXFORMAT_0, 4 | 2 << 8, !0);
    r.write(PP_TXOFFSET_0, 0x8000, !0);
    r.write(PP_TXCBLEND_0, 10 << 10, !0);
    r.write(PP_TXABLEND_0, 5 << 8, !0);
    // Matrix 5: s moved half the texture along.
    let mut m = IDENTITY;
    m[0][3] = 0.5;
    m[2] = [0.0, 0.0, 0.0, 1.0];
    m[3] = [0.0, 0.0, 1.0, 0.0];
    load_matrix(&mut r, 5, m);
    let fmt = VF_Z | VF_W0 | VF_ST0;
    let ctl = 4 | 3 << 4 | 1 << 8 | VF_TCL | 6 << 16;
    let draw = |r: &mut Rage128, ram: &mut Vec<u8>, x: f32| {
        let mut d = vec![fmt, ctl];
        d.extend(quad(x, 2.0, x + 8.0, 6.0, &[0.375, 0.5]));
        r.radeon_packet3_3d(DRAW_IMMD_MAC, &d, &mut Ram(ram));
    };
    // Off: texel 1, red.
    draw(&mut r, &mut ram, 2.0);
    assert_eq!(px(&r, 5, 4) & 0xFF_FFFF, 0xFF_0000);
    // On: texel 3, blue.
    r.write(SE_TCL_OUTPUT_VTX_SEL, 8 << 16, !0);
    r.write(SE_TCL_TEXTURE_PROC_CTL, 1 << 4, !0);
    draw(&mut r, &mut ram, 20.0);
    assert_eq!(px(&r, 24, 4) & 0xFF_FFFF, 0x00_00FF);
    // The output taking the vertex's own coordinates: red again.
    r.write(SE_TCL_OUTPUT_VTX_SEL, 0, !0);
    draw(&mut r, &mut ram, 40.0);
    assert_eq!(px(&r, 44, 4) & 0xFF_FFFF, 0xFF_0000);
}
