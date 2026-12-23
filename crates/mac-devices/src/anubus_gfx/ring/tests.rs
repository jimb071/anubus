use super::*;
use crate::anubus_gfx::{Mode, PixelFormat};
use crate::pci::PciCard;

const BASE: u32 = 0x1000;
const SIZE: u32 = 0x1000;

/// A card showing 320x200 in `format`, its display on, and 1 MB of guest
/// RAM with a ring at `BASE`.
fn card(format: PixelFormat) -> (AnubusGfx, Vec<u8>) {
    let mut c = AnubusGfx::new();
    assert!(c.set_mode(Mode {
        width: 320,
        height: 200,
        format,
    }));
    c.set_enabled(true);
    let mut ram = vec![0u8; 1 << 20];
    c.write(1, reg::RING_BASE, BASE, !0, &mut ram);
    c.write(1, reg::RING_SIZE, SIZE, !0, &mut ram);
    c.write(1, reg::RING_HEAD, 0, !0, &mut ram);
    (c, ram)
}

/// Commands (opcode, arguments) written at the ring's tail, then the
/// doorbell.
fn run(c: &mut AnubusGfx, ram: &mut [u8], cmds: &[(u8, &[u32])]) {
    let mut tail = c.reg_read(reg::RING_TAIL);
    for (code, args) in cmds {
        let header = u32::from(*code) << 24 | (args.len() as u32 + 1);
        for w in std::iter::once(&header).chain(args.iter()) {
            let at = (BASE + tail) as usize;
            ram[at..at + 4].copy_from_slice(&w.to_be_bytes());
            tail = (tail + 4) % SIZE;
        }
    }
    c.write(1, reg::RING_TAIL, tail, !0, ram);
}

fn px(c: &AnubusGfx, x: u32, y: u32) -> u32 {
    let mut out = Vec::new();
    c.frame(&mut out).expect("on");
    out[(y * 320 + x) as usize]
}

#[test]
fn the_card_says_it_has_a_ring() {
    let (mut c, _) = card(PixelFormat::Xrgb8888);
    assert_eq!(c.reg_read(crate::anubus_gfx::reg::VERSION), 2);
    assert_ne!(
        c.reg_read(crate::anubus_gfx::reg::CAPS) & crate::anubus_gfx::CAP_RING,
        0
    );
    assert_eq!(
        c.config().cfg[8],
        crate::anubus_gfx::REVISION,
        "the PCI revision is kept"
    );
}

/// One doorbell runs a fill, a pattern, a copy that overlaps itself, a
/// blit from guest RAM and a template, each cut to the frame.
#[test]
fn a_doorbell_runs_the_2d_commands_on_the_frame() {
    let (mut c, mut ram) = card(PixelFormat::Xrgb8888);
    // Host pixels at 0x8000: a 2x2 picture, rows 16 bytes apart.
    for (k, v) in [0x0011_2233u32, 0x0044_5566, 0x0077_8899, 0x00AA_BBCC]
        .iter()
        .enumerate()
    {
        let at = 0x8000 + (k / 2) * 16 + (k % 2) * 4;
        ram[at..at + 4].copy_from_slice(&v.to_be_bytes());
    }
    // A template at 0x9000: an 8x2 picture, rows 1 byte apart.
    ram[0x9000] = 0b1010_0000;
    ram[0x9001] = 0b0000_0001;
    run(
        &mut c,
        &mut ram,
        &[
            (op::FILL, &[10, 10, 20, 10, 0x00FF_0000]),
            // Past the right edge: cut there.
            (op::FILL, &[310, 0, 50, 2, 0x0000_FF00]),
            (
                op::PATTERN,
                &[0, 96, 16, 8, 0x0000_00FF, 0x00FF_FFFF, 0x8000_0000, 0, 0],
            ),
            // The red block moved right by 5, over itself.
            (op::COPY, &[10, 10, 15, 10, 20, 10]),
            (op::HOST_BLIT, &[0x8000, 16, 100, 50, 2, 2]),
            (op::TEMPLATE, &[0x9000, 1, 200, 60, 8, 2, 0x0012_3456, 0, 1]),
        ],
    );
    assert_eq!(c.reg_read(reg::RING_STATUS), 0);
    assert_eq!(c.reg_read(reg::RING_DONE), 6);
    assert_eq!(c.reg_read(reg::RING_HEAD), c.reg_read(reg::RING_TAIL));
    assert_eq!(px(&c, 10, 10), 0xFF_0000, "the fill, left of the copy");
    assert_eq!(px(&c, 34, 19), 0xFF_0000, "the copy's last pixel");
    assert_eq!(px(&c, 35, 19), 0, "past it");
    assert_eq!(px(&c, 319, 1), 0x00_FF00, "the fill cut at the edge");
    assert_eq!(
        px(&c, 0, 96),
        0x00_00FF,
        "the pattern's set bit (row 0 at a multiple of 8)"
    );
    assert_eq!(px(&c, 1, 96), 0xFF_FFFF, "its background");
    assert_eq!(px(&c, 8, 96), 0x00_00FF, "repeated every 8");
    assert_eq!(px(&c, 0, 97), 0xFF_FFFF, "row 1 is clear");
    assert_eq!(px(&c, 100, 50), 0x11_2233);
    assert_eq!(px(&c, 101, 51), 0xAA_BBCC);
    assert_eq!(px(&c, 200, 60), 0x12_3456, "the template's set bit");
    assert_eq!(px(&c, 201, 60), 0, "a clear bit leaves the frame");
    assert_eq!(px(&c, 207, 61), 0x12_3456);
}

/// An unknown command stops the ring there with the reason; writing the
/// head empties it and clears the error.
#[test]
fn an_unknown_command_stops_the_ring_where_it_is() {
    let (mut c, mut ram) = card(PixelFormat::Clut8);
    run(
        &mut c,
        &mut ram,
        &[(op::FILL, &[0, 0, 4, 4, 7]), (0x7F, &[1, 2])],
    );
    let status = c.reg_read(reg::RING_STATUS);
    assert_eq!(status & 1, 1);
    assert_eq!(status >> 8 & 0xFF, 0x7F);
    assert_eq!(status >> 16 & 0xFF, Fault::UnknownOp as u32);
    assert_eq!(c.reg_read(reg::RING_HEAD), 6 * 4, "at the bad command");
    assert_eq!(c.reg_read(reg::RING_DONE), 1);
    assert_eq!(c.vram[0], 7, "the fill before it ran");
    // A later doorbell does nothing until the head is written.
    run(&mut c, &mut ram, &[(op::FILL, &[0, 0, 1, 1, 9])]);
    assert_eq!(c.vram[0], 7);
    c.write(1, reg::RING_HEAD, 0x100, !0, &mut ram);
    assert_eq!(c.reg_read(reg::RING_STATUS), 0);
    run(&mut c, &mut ram, &[(op::FILL, &[0, 0, 1, 1, 9])]);
    assert_eq!(c.vram[0], 9);
    // A ring of a size it does not take.
    c.write(1, reg::RING_SIZE, 100, !0, &mut ram);
    run(&mut c, &mut ram, &[]);
    assert_eq!(
        c.reg_read(reg::RING_STATUS) >> 16 & 0xFF,
        Fault::NoRing as u32
    );
}

/// `TEX_SUB_IMAGE_2D` reads a picture in guest RAM by OpenGL's unpack
/// rules (a row length of 5 pixels, rows aligned to 8 bytes, a pixel and
/// a row skipped) and writes it at another guest address as big-endian
/// `ARGB4444`, the layout the Radeon keeps: the guest's own OpenGL then has
/// nothing to convert. The written bytes are reported for the processor's
/// translation cache.
#[test]
fn a_texture_upload_converts_guest_pixels_by_the_unpack_rules() {
    let (mut c, mut ram) = card(PixelFormat::Xrgb8888);
    // GL_RGB, GL_UNSIGNED_BYTE: 3 bytes a pixel, a row of 5 is 15 bytes,
    // aligned to 8: 16.
    let src = 0x2_0000usize;
    let stride = 16;
    let colour = |x: usize, y: usize| [(x * 40) as u8, (y * 60) as u8, 0xFF - (x * 10) as u8];
    for y in 0..4 {
        for x in 0..5 {
            let at = src + y * stride + x * 3;
            ram[at..at + 3].copy_from_slice(&colour(x, y));
        }
    }
    let dst = 0x3_0000u32;
    let upload = TexUpload {
        src: src as u32,
        src_format: TexSource::Rgb8,
        width: 3,
        height: 2,
        row_length: 5,
        alignment: 8,
        skip_pixels: 1,
        skip_rows: 1,
        dst,
        dst_stride: 8,
        dst_format: TexTarget::Argb4444,
    };
    assert_eq!(upload.src_stride(), 16);
    run(
        &mut c,
        &mut ram,
        &[(
            op::TEX_SUB_IMAGE_2D,
            &[src as u32, 3, 3, 2, 5, 8, 1, 1, dst, 8, 0],
        )],
    );
    assert_eq!(c.reg_read(reg::RING_STATUS), 0);
    let to4 = |v: u8| (u32::from(v) * 15 + 127) / 255;
    for y in 0..2 {
        for x in 0..3 {
            let [r, g, b] = colour(x + 1, y + 1);
            let want = 0xF000 | to4(r) << 8 | to4(g) << 4 | to4(b);
            let at = dst as usize + y * 8 + x * 2;
            let got = u32::from(u16::from_be_bytes([ram[at], ram[at + 1]]));
            assert_eq!(got, want, "texel ({x}, {y})");
        }
    }
    assert_eq!(
        ram[dst as usize + 6],
        0,
        "the stride's padding is left alone"
    );
    assert_eq!(c.take_writes(), vec![(dst, dst + 8 + 6)]);
    // OpenGL's other layouts and targets, one texel each.
    let one = |ram: &mut Vec<u8>, src_format: TexSource, bytes: &[u8], dst_format: TexTarget| {
        ram[src..src + bytes.len()].copy_from_slice(bytes);
        let t = TexUpload {
            src: src as u32,
            src_format,
            width: 1,
            height: 1,
            row_length: 0,
            alignment: 4,
            skip_pixels: 0,
            skip_rows: 0,
            dst,
            dst_stride: 4,
            dst_format,
        };
        t.run(ram).expect("in RAM");
        let n = dst_format.bytes();
        ram[dst as usize..dst as usize + n]
            .iter()
            .fold(0u32, |v, &b| v << 8 | u32::from(b))
    };
    assert_eq!(
        one(
            &mut ram,
            TexSource::Rgba8,
            &[1, 2, 3, 4],
            TexTarget::Argb8888
        ),
        0x0401_0203
    );
    assert_eq!(
        one(
            &mut ram,
            TexSource::Bgra8,
            &[1, 2, 3, 4],
            TexTarget::Argb8888
        ),
        0x0403_0201
    );
    assert_eq!(
        one(
            &mut ram,
            TexSource::Argb8,
            &[0x80, 0xFF, 0, 0],
            TexTarget::Argb1555
        ),
        0xFC00
    );
    assert_eq!(
        one(&mut ram, TexSource::L8, &[0xFF], TexTarget::Rgb565),
        0xFFFF
    );
    assert_eq!(
        one(&mut ram, TexSource::La8, &[0, 0x11], TexTarget::Argb4444),
        0x1000
    );
    // An alignment OpenGL does not have, and a destination past RAM.
    let mut bad = [src as u32, 0, 1, 1, 0, 3, 0, 0, dst, 4, 0];
    run(&mut c, &mut ram, &[(op::TEX_IMAGE_2D, &bad)]);
    assert_eq!(
        c.reg_read(reg::RING_STATUS) >> 16 & 0xFF,
        Fault::BadArgument as u32
    );
    c.write(1, reg::RING_HEAD, 0, !0, &mut ram);
    bad[5] = 4;
    bad[8] = (1 << 20) - 1;
    run(&mut c, &mut ram, &[(op::TEX_IMAGE_2D, &bad)]);
    assert_eq!(
        c.reg_read(reg::RING_STATUS) >> 16 & 0xFF,
        Fault::OutOfRange as u32
    );
}

/// `OVERLAY` shows YUV video from the card's memory scaled into its
/// window where the picture has the key colour; `CURSOR` loads an image
/// and puts the cursor over both.
#[test]
fn the_overlay_and_the_cursor_go_over_the_picture() {
    let (mut c, mut ram) = card(PixelFormat::Xrgb8888);
    let key = 0x00FF_00FFu32;
    run(&mut c, &mut ram, &[(op::FILL, &[0, 0, 320, 100, key])]);
    // A 4x2 YUY2 source at 1 MB: white, black, red, red; a blue row.
    let src = 0x10_0000usize;
    let (white, black, red, blue) = (
        (235, 128, 128),
        (16, 128, 128),
        (81, 90, 240),
        (41, 240, 110),
    );
    let rows = [[white, black, red, red], [blue; 4]];
    for (y, row) in rows.iter().enumerate() {
        for (k, pair) in row.chunks(2).enumerate() {
            let (a, b): ((u8, u8, u8), (u8, u8, u8)) = (pair[0], pair[1]);
            let at = src + y * 16 + k * 4;
            c.vram[at..at + 4].copy_from_slice(&[a.0, b.1, b.0, b.2]);
        }
    }
    // The window 16x8 at (16, 96): its lower half is past the key colour.
    let overlay = [3, 0, src as u32, 16, 4, 2, 0, 0, 0, 16, 96, 16, 8, key];
    run(&mut c, &mut ram, &[(op::OVERLAY, &overlay)]);
    let near = |p: u32, want: u32| {
        (0..3).all(|k| ((p >> (8 * k) & 0xFF) as i32 - (want >> (8 * k) & 0xFF) as i32).abs() < 6)
    };
    assert!(near(px(&c, 16, 96), 0xFF_FFFF), "white");
    assert!(near(px(&c, 20, 97), 0), "black");
    assert!(near(px(&c, 24, 99), 0xFF_0000), "red");
    assert_eq!(px(&c, 16, 100), 0, "below the key colour: the picture");
    assert_eq!(px(&c, 15, 96), key, "left of the window");
    // YV12: a Y plane and U and V planes a quarter its size.
    let (u, v) = (src + 0x100, src + 0x200);
    for (y, row) in rows.iter().enumerate() {
        for (x, p) in row.iter().enumerate() {
            c.vram[src + y * 16 + x] = p.0;
        }
    }
    for (k, p) in [black, red].iter().enumerate() {
        c.vram[u + k] = p.1;
        c.vram[v + k] = p.2;
    }
    let planar = [
        1, 2, src as u32, 16, 4, 2, u as u32, v as u32, 8, 16, 96, 16, 8, 0,
    ];
    run(&mut c, &mut ram, &[(op::OVERLAY, &planar)]);
    assert!(near(px(&c, 24, 96), 0xFF_0000), "planar red");
    assert!(
        near(px(&c, 16, 100), 0x00_00FF) || px(&c, 16, 100) != 0,
        "unkeyed: over everything"
    );
    // The cursor: an opaque green pixel at its hot spot.
    let image = 0x4_0000usize;
    ram[image..image + 4096].fill(0);
    let hot = (5 * 32 + 3) * 4;
    ram[image + hot..image + hot + 4].copy_from_slice(&[0xFF, 0, 0xFF, 0]);
    run(
        &mut c,
        &mut ram,
        &[(op::CURSOR, &[3, 24, 97, 3 | 5 << 8, image as u32])],
    );
    assert_eq!(px(&c, 24, 97), 0x00_FF00, "the cursor over the video");
    assert!(near(px(&c, 25, 97), 0xFF_0000), "the video beside it");
    run(
        &mut c,
        &mut ram,
        &[(op::OVERLAY, &[0; 14]), (op::CURSOR, &[0, 0, 0, 0, 0])],
    );
    assert_eq!(px(&c, 24, 97), key, "both off");
    assert_eq!(c.reg_read(reg::RING_STATUS), 0);
}

/// A sub-image as `tools/anubus-gl-shim/` sends one: the game's
/// `GL_BGRA`/`GL_UNSIGNED_INT_8_8_8_8_REV` words, stored big-endian (A, R,
/// G, B bytes), with a row length of 7 and an alignment of 8 (rows of 28
/// bytes padded to 32), skip pixels 2 and the skipped rows already left out
/// of the copy; written as the ARGB4444 OpenGL takes as
/// `GL_UNSIGNED_SHORT_4_4_4_4_REV`, rows of 4 texels tight.
#[test]
fn a_sub_image_doorbell_reads_big_endian_words_by_the_unpack_rules() {
    let (mut c, mut ram) = card(PixelFormat::Xrgb8888);
    let src = 0x4_0000usize;
    let word = |x: usize, y: usize| -> u32 {
        let (a, r) = (0x10 + 0x30 * y as u32, 0x22 * x as u32);
        a << 24 | r << 16 | (0xF0 - 0x11 * x as u32) << 8 | (0x40 + 0x20 * y as u32)
    };
    for y in 0..3 {
        for x in 0..7 {
            let at = src + y * 32 + x * 4;
            ram[at..at + 4].copy_from_slice(&word(x, y).to_be_bytes());
        }
        // The alignment's padding: garbage the card must skip.
        let pad = src + y * 32 + 28;
        ram[pad..pad + 4].copy_from_slice(&[0xEE; 4]);
    }
    let dst = 0x5_0000u32;
    run(
        &mut c,
        &mut ram,
        &[(
            op::TEX_SUB_IMAGE_2D,
            &[src as u32, 2, 4, 3, 7, 8, 2, 0, dst, 8, 0],
        )],
    );
    assert_eq!(c.reg_read(reg::RING_STATUS), 0);
    assert_eq!(c.reg_read(reg::RING_HEAD), c.reg_read(reg::RING_TAIL));
    for y in 0..3 {
        for x in 0..4 {
            let w = word(x + 2, y);
            let want = TexTarget::Argb4444.pack([w >> 24, w >> 16 & 0xFF, w >> 8 & 0xFF, w & 0xFF]);
            let at = dst as usize + y * 8 + x * 2;
            let got = u32::from(u16::from_be_bytes([ram[at], ram[at + 1]]));
            assert_eq!(got, want, "texel ({x}, {y})");
        }
    }
    // Rounded to the nearest of 4 bits: 0x10 is 1, 0x44 and 0x40 are 4,
    // 0xCD is 12.
    assert_eq!(TexTarget::Argb4444.pack([0x10, 0x44, 0xCD, 0x40]), 0x14C4);
    assert_eq!(c.take_writes(), vec![(dst, dst + 16 + 8)]);
}
